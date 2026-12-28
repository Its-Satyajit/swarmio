use super::libmpv as sys;
use super::stream_protocol::{StreamProtocolGuard, StreamRegistry, register_stream_protocol};
use crate::core::errors::{AppError, Result};
use crate::playback::events::{EndFileReason, PlayerEvent, PropertyValue};
use crate::playback::wake::Waker;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Thin, safe-ish wrapper over a libmpv instance.
///
/// Video output embeds into the host window via mpv's `wid` option (X11 on
/// Linux). No separate mpv process is ever launched.
/// Owns the raw libmpv handle and its stream-protocol guard.
///
/// Kept behind an `Arc` so a render context created from this handle keeps
/// libmpv alive until the render context itself is freed, regardless of which
/// wrapper the caller drops first.
pub(in crate::ffi) struct MpvInner {
    ctx: *mut sys::mpv_handle,
    /// Dropped after `Drop::drop` destroys the mpv handle.
    _protocol_guard: Option<StreamProtocolGuard>,
}

impl Drop for MpvInner {
    fn drop(&mut self) {
        // SAFETY: ctx was created by mpv_create, is non-null, and the event
        // thread has been joined; protocol_guard drops after the handle.
        unsafe {
            if !self.ctx.is_null() {
                sys::mpv_terminate_destroy(self.ctx);
                self.ctx = std::ptr::null_mut();
            }
        }
    }
}

/// Temporary RAII owner for a freshly created libmpv handle.
///
/// Initialization errors destroy the handle before the stream-protocol guard
/// is released; successful initialization transfers the handle into
/// [`MpvInner`] without destroying it.
struct PendingMpvInit {
    ctx: *mut sys::mpv_handle,
    protocol_guard: Option<StreamProtocolGuard>,
}

impl PendingMpvInit {
    fn new(ctx: *mut sys::mpv_handle) -> Self {
        Self {
            ctx,
            protocol_guard: None,
        }
    }

    fn handle(&self) -> *mut sys::mpv_handle {
        self.ctx
    }

    fn attach_protocol_guard(&mut self, guard: Option<StreamProtocolGuard>) {
        self.protocol_guard = guard;
    }

    fn finish(mut self) -> (*mut sys::mpv_handle, Option<StreamProtocolGuard>) {
        let ctx = self.ctx;
        let guard = self.protocol_guard.take();
        self.ctx = std::ptr::null_mut();
        (ctx, guard)
    }
}

impl Drop for PendingMpvInit {
    fn drop(&mut self) {
        if !self.ctx.is_null() {
            // SAFETY: ctx came from mpv_create and ownership has not been
            // transferred; the event thread has not started yet (or failed to
            // start), so destroying the handle here is valid.
            unsafe {
                sys::mpv_terminate_destroy(self.ctx);
            }
            self.ctx = std::ptr::null_mut();
        }
        // Release the stream protocol registry only after the handle is gone.
        self.protocol_guard.take();
    }
}

pub struct Mpv {
    inner: Rc<MpvInner>,
    event_rx: Receiver<PlayerEvent>,
    event_thread: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    /// Optional foreground wakeup called after each event is queued.
    event_waker: Arc<Mutex<Option<Waker>>>,
}

impl Mpv {
    pub fn new(
        window: Option<&dyn HasWindowHandle>,
        registry: Option<Arc<StreamRegistry>>,
        options: &[(&str, &str)],
    ) -> Result<Self> {
        let wid = match window {
            Some(window) => Some(window_handle_to_wid(window)?),
            None => None,
        };
        Self::new_with_wid(wid, registry, options)
    }

    pub fn new_with_wid(
        wid: Option<String>,
        registry: Option<Arc<StreamRegistry>>,
        options: &[(&str, &str)],
    ) -> Result<Self> {
        sys::ensure_loaded().map_err(AppError::Player)?;
        // SAFETY: `mpv_create` takes no pointers and returns either a fresh
        // libmpv handle or null, which is checked below.
        let initial_ctx = unsafe { sys::mpv_create() };
        if initial_ctx.is_null() {
            return Err(AppError::Player("mpv_create returned null".into()));
        }
        let mut init = PendingMpvInit::new(initial_ctx);
        let ctx = init.handle();

        let defaults: Vec<(&str, &str)> = vec![
            ("config", "no"),
            ("terminal", "no"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("idle", "yes"),
            // Keep the last frame (and the file seekable) after playback
            // reaches its end, so the player can replay without re-opening
            // the source and the video area does not go blank.
            ("keep-open", "yes"),
            ("osd-level", "0"),
        ];
        for (name, value) in defaults {
            set_option(ctx, name, value)?;
        }

        if let Some(wid) = wid {
            set_option(ctx, "wid", &wid)?;
        }

        for (name, value) in options {
            set_option(ctx, name, value)?;
        }

        let protocol_guard = if let Some(registry) = registry {
            // SAFETY: `ctx` is a freshly created valid mpv_handle owned by
            // `init` and remains alive until the guard is released.
            Some(unsafe { register_stream_protocol(ctx, registry) }?)
        } else {
            None
        };
        init.attach_protocol_guard(protocol_guard);

        // SAFETY: `ctx` is a valid, initialized-option handle owned by `init`.
        let rc = unsafe { sys::mpv_initialize(ctx) };
        if rc < 0 {
            let err = mpv_error_string(rc);
            return Err(AppError::Player(format!("mpv_initialize failed: {err}")));
        }

        // SAFETY: `ctx` is initialized; the log level string is a static C literal.
        let _ = call_raw(ctx, |p| unsafe {
            sys::mpv_request_log_messages(p, c"warn".as_ptr())
        });

        for (name, format) in [
            ("pause", sys::mpv_format_MPV_FORMAT_FLAG),
            ("time-pos", sys::mpv_format_MPV_FORMAT_DOUBLE),
            ("duration", sys::mpv_format_MPV_FORMAT_DOUBLE),
            ("volume", sys::mpv_format_MPV_FORMAT_DOUBLE),
            ("mute", sys::mpv_format_MPV_FORMAT_FLAG),
            ("seeking", sys::mpv_format_MPV_FORMAT_FLAG),
            ("paused-for-cache", sys::mpv_format_MPV_FORMAT_FLAG),
            ("core-idle", sys::mpv_format_MPV_FORMAT_FLAG),
            ("eof-reached", sys::mpv_format_MPV_FORMAT_FLAG),
        ] {
            let c_name = CString::new(name).map_err(|e| AppError::Player(e.to_string()))?;
            // SAFETY: `ctx` is initialized and `c_name` is a live
            // NUL-terminated string for the duration of the call.
            let rc = unsafe { sys::mpv_observe_property(ctx, 0, c_name.as_ptr(), format) };
            if rc < 0 {
                let err = mpv_error_string(rc);
                return Err(AppError::Player(format!(
                    "failed to observe property {name}: {err}"
                )));
            }
        }

        let (tx, event_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let event_waker: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
        let thread_waker = Arc::clone(&event_waker);
        let ctx_addr = ctx as usize;
        let event_thread = std::thread::Builder::new()
            .name("swarmio-mpv-events".into())
            .spawn(move || {
                let ctx = ctx_addr as *mut sys::mpv_handle;
                // Queue one player event and wake the foreground task.
                let send = |event: PlayerEvent| {
                    let _ = tx.send(event);
                    if let Some(waker) = thread_waker.lock().ok().and_then(|w| w.clone()) {
                        waker.wake();
                    }
                };
                loop {
                    if stop_thread.load(Ordering::Relaxed) {
                        break;
                    }
                    // SAFETY: `ctx` is valid for the lifetime of the thread
                    // because `Mpv::drop` joins this thread before `MpvInner`
                    // can destroy the handle.
                    let event = unsafe { sys::mpv_wait_event(ctx, 0.05) };
                    if event.is_null() {
                        continue;
                    }
                    // SAFETY: libmpv returns a valid event pointer until the
                    // next `mpv_wait_event` call on this thread.
                    let event = unsafe { &*event };
                    match event.event_id {
                        sys::mpv_event_id_MPV_EVENT_NONE => {}
                        sys::mpv_event_id_MPV_EVENT_SHUTDOWN => break,
                        sys::mpv_event_id_MPV_EVENT_START_FILE => {
                            send(PlayerEvent::StartFile);
                        }
                        sys::mpv_event_id_MPV_EVENT_FILE_LOADED => {
                            send(PlayerEvent::FileLoaded);
                        }
                        sys::mpv_event_id_MPV_EVENT_PLAYBACK_RESTART => {
                            send(PlayerEvent::PlaybackRestart);
                        }
                        sys::mpv_event_id_MPV_EVENT_END_FILE => {
                            // SAFETY: for END_FILE events `event.data` points to
                            // an mpv_event_end_file valid for this event.
                            let end = unsafe { &*(event.data as *const sys::mpv_event_end_file) };
                            let reason = match end.reason as u32 {
                                sys::mpv_end_file_reason_MPV_END_FILE_REASON_EOF => {
                                    EndFileReason::Eof
                                }
                                sys::mpv_end_file_reason_MPV_END_FILE_REASON_STOP => {
                                    EndFileReason::Stop
                                }
                                sys::mpv_end_file_reason_MPV_END_FILE_REASON_QUIT => {
                                    EndFileReason::Quit
                                }
                                sys::mpv_end_file_reason_MPV_END_FILE_REASON_ERROR => {
                                    EndFileReason::Error
                                }
                                sys::mpv_end_file_reason_MPV_END_FILE_REASON_REDIRECT => {
                                    EndFileReason::Redirect
                                }
                                other => EndFileReason::Other(other as i32),
                            };
                            let error = if end.error != 0 {
                                Some(mpv_error_string(end.error))
                            } else {
                                None
                            };
                            send(PlayerEvent::EndFile { reason, error });
                        }
                        sys::mpv_event_id_MPV_EVENT_PROPERTY_CHANGE => {
                            // SAFETY: for PROPERTY_CHANGE events `event.data`
                            // points to an mpv_event_property valid for this event.
                            let prop = unsafe { &*(event.data as *const sys::mpv_event_property) };
                            if let Some(name) = cptr_to_string(prop.name) {
                                // SAFETY: `prop` is valid and parsed according to its format tag.
                                let value = unsafe { parse_property(prop) };
                                send(PlayerEvent::PropertyChanged { name, value });
                            }
                        }
                        sys::mpv_event_id_MPV_EVENT_LOG_MESSAGE => {
                            // SAFETY: for LOG_MESSAGE events `event.data` points
                            // to an mpv_event_log_message valid for this event.
                            let log =
                                unsafe { &*(event.data as *const sys::mpv_event_log_message) };
                            let level = cptr_to_string(log.level).unwrap_or_default();
                            let text = cptr_to_string(log.text).unwrap_or_default();
                            send(PlayerEvent::Log { level, text });
                        }
                        _ => {}
                    }
                }
            })
            .map_err(|e| AppError::Player(format!("failed to spawn mpv event thread: {e}")))?;

        let (ctx, protocol_guard) = init.finish();
        Ok(Self {
            inner: Rc::new(MpvInner {
                ctx,
                _protocol_guard: protocol_guard,
            }),
            event_rx,
            event_thread: Some(event_thread),
            stop,
            event_waker,
        })
    }

    pub fn new_headless(options: &[(&str, &str)]) -> Result<Self> {
        let mut all: Vec<(&str, &str)> = vec![("vo", "null"), ("ao", "null")];
        all.extend_from_slice(options);
        Self::new(None, None, &all)
    }

    pub fn new_headless_with_protocol(
        registry: Arc<StreamRegistry>,
        options: &[(&str, &str)],
    ) -> Result<Self> {
        let mut all: Vec<(&str, &str)> = vec![("vo", "null"), ("ao", "null")];
        all.extend_from_slice(options);
        Self::new(None, Some(registry), &all)
    }

    pub fn loadfile(&self, target: &str) -> Result<()> {
        self.command(&["loadfile", target, "replace"])
    }

    pub fn load_path(&self, path: &Path) -> Result<()> {
        self.loadfile(&path.to_string_lossy())
    }

    pub fn play(&self) -> Result<()> {
        self.set_property_flag("pause", false)
    }

    pub fn pause(&self) -> Result<()> {
        self.set_property_flag("pause", true)
    }

    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.get_property_flag("pause").unwrap_or(false)
    }

    pub fn toggle_pause(&self) -> Result<()> {
        let paused = self.is_paused();
        self.set_property_flag("pause", !paused)
    }

    pub fn stop(&self) -> Result<()> {
        self.command(&["stop"])
    }

    pub fn seek_absolute(&self, seconds: f64) -> Result<()> {
        let target = format!("{:.3}", seconds.max(0.0));
        self.command(&["seek", &target, "absolute"])
    }

    pub fn seek_relative(&self, delta: f64) -> Result<()> {
        let target = format!("{delta:.3}");
        self.command(&["seek", &target, "relative"])
    }

    pub fn set_volume(&self, volume: f64) -> Result<()> {
        self.set_property_double("volume", volume.clamp(0.0, 100.0))
    }

    pub fn set_mute(&self, muted: bool) -> Result<()> {
        self.set_property_flag("mute", muted)
    }

    pub fn toggle_mute(&self) -> Result<()> {
        let muted = self.get_property_flag("mute").unwrap_or(false);
        self.set_mute(!muted)
    }

    #[must_use]
    pub fn time_pos(&self) -> Option<f64> {
        self.get_property_double("time-pos")
    }

    #[must_use]
    pub fn duration(&self) -> Option<f64> {
        self.get_property_double("duration")
    }

    #[must_use]
    pub fn volume(&self) -> Option<f64> {
        self.get_property_double("volume")
    }

    #[must_use]
    pub fn paused_for_cache(&self) -> bool {
        self.get_property_flag("paused-for-cache").unwrap_or(false)
    }

    #[must_use]
    pub fn is_seeking(&self) -> bool {
        self.get_property_flag("seeking").unwrap_or(false)
    }

    /// Install a wakeup called after the event thread queues a player event.
    pub fn set_event_waker(&self, waker: Waker) {
        if let Ok(mut guard) = self.event_waker.lock() {
            *guard = Some(waker);
        }
    }

    #[must_use]
    pub fn poll_events(&self) -> Vec<PlayerEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.event_rx.try_recv() {
            events.push(event);
        }
        events
    }

    pub fn wait_for_event(
        &self,
        timeout: Duration,
        predicate: impl Fn(&PlayerEvent) -> bool,
    ) -> Option<PlayerEvent> {
        let deadline = std::time::Instant::now() + timeout;
        while std::time::Instant::now() < deadline {
            for event in self.poll_events() {
                if predicate(&event) {
                    return Some(event);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    pub fn command(&self, args: &[&str]) -> Result<()> {
        let c_args: Vec<CString> = args
            .iter()
            .map(|a| CString::new(*a).map_err(|e| AppError::Player(e.to_string())))
            .collect::<Result<_>>()?;
        let mut ptrs: Vec<*const c_char> = c_args.iter().map(|a| a.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: `self.inner.ctx` is a valid mpv_handle; `ptrs` is a NULL-terminated array of pointers into live `c_args` for this call.
        let rc = unsafe { sys::mpv_command(self.inner.ctx, ptrs.as_mut_ptr()) };
        self.check(rc, "mpv_command")
    }

    pub fn set_property_string(&self, name: &str, value: &str) -> Result<()> {
        let c_name = CString::new(name).map_err(|e| AppError::Player(e.to_string()))?;
        let c_value = CString::new(value).map_err(|e| AppError::Player(e.to_string()))?;
        let rc =
            // SAFETY: `self.inner.ctx` is valid and both names/values are live NUL-terminated strings.
            unsafe { sys::mpv_set_property_string(self.inner.ctx, c_name.as_ptr(), c_value.as_ptr()) };
        self.check(rc, "set_property_string")
    }

    pub fn set_property_flag(&self, name: &str, value: bool) -> Result<()> {
        let c_name = CString::new(name).map_err(|e| AppError::Player(e.to_string()))?;
        let mut flag: std::os::raw::c_int = i32::from(value);
        // SAFETY: the libmpv handle is valid for the lifetime of `Mpv` and all pointers passed match the requested format.
        let rc = unsafe {
            sys::mpv_set_property(
                self.inner.ctx,
                c_name.as_ptr(),
                sys::mpv_format_MPV_FORMAT_FLAG,
                (&raw mut flag).cast::<c_void>(),
            )
        };
        self.check(rc, "set_property_flag")
    }

    pub fn set_property_double(&self, name: &str, value: f64) -> Result<()> {
        let c_name = CString::new(name).map_err(|e| AppError::Player(e.to_string()))?;
        let mut val = value;
        // SAFETY: the libmpv handle is valid for the lifetime of `Mpv` and all pointers passed match the requested format.
        let rc = unsafe {
            sys::mpv_set_property(
                self.inner.ctx,
                c_name.as_ptr(),
                sys::mpv_format_MPV_FORMAT_DOUBLE,
                (&raw mut val).cast::<c_void>(),
            )
        };
        self.check(rc, "set_property_double")
    }

    #[must_use]
    pub fn get_property_string(&self, name: &str) -> Option<String> {
        let c_name = CString::new(name).ok()?;
        // SAFETY: `self.inner.ctx` is valid and the data pointer points to a live local matching the requested MPV_FORMAT.
        let ptr = unsafe { sys::mpv_get_property_string(self.inner.ctx, c_name.as_ptr()) };
        if ptr.is_null() {
            return None;
        }
        // SAFETY: non-null pointer returned by libmpv is valid NUL-terminated UTF-8-ish data; copied immediately.
        let value = unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: pointer came from mpv_get_property_string and is freed exactly once.
        unsafe { sys::mpv_free(ptr.cast::<c_void>()) };
        Some(value)
    }

    #[must_use]
    pub fn get_property_flag(&self, name: &str) -> Option<bool> {
        let c_name = CString::new(name).ok()?;
        let mut val: std::os::raw::c_int = 0;
        // SAFETY: the libmpv handle is valid for the lifetime of `Mpv` and all pointers passed match the requested format.
        let rc = unsafe {
            sys::mpv_get_property(
                self.inner.ctx,
                c_name.as_ptr(),
                sys::mpv_format_MPV_FORMAT_FLAG,
                (&raw mut val).cast::<c_void>(),
            )
        };
        if rc < 0 { None } else { Some(val != 0) }
    }

    #[must_use]
    pub fn get_property_double(&self, name: &str) -> Option<f64> {
        let c_name = CString::new(name).ok()?;
        let mut val: f64 = 0.0;
        // SAFETY: the libmpv handle is valid for the lifetime of `Mpv` and all pointers passed match the requested format.
        let rc = unsafe {
            sys::mpv_get_property(
                self.inner.ctx,
                c_name.as_ptr(),
                sys::mpv_format_MPV_FORMAT_DOUBLE,
                (&raw mut val).cast::<c_void>(),
            )
        };
        if rc < 0 { None } else { Some(val) }
    }

    fn check(&self, rc: std::os::raw::c_int, what: &str) -> Result<()> {
        if rc < 0 {
            Err(AppError::Player(format!(
                "{what} failed: {}",
                mpv_error_string(rc)
            )))
        } else {
            Ok(())
        }
    }

    // c_ulong is u32 on Windows and u64 on Linux, so the conversion only widens on Windows.
    #[allow(clippy::useless_conversion)]
    #[must_use]
    pub fn client_api_version() -> u64 {
        // SAFETY: no arguments; pure version query into libmpv.
        u64::from(unsafe { sys::mpv_client_api_version() })
    }

    /// Borrow the raw libmpv handle together with an ownership guard that
    /// keeps libmpv alive for as long as the returned `Arc` is held.
    #[must_use]
    pub(in crate::ffi) fn handle_with_guard(&self) -> (*mut sys::mpv_handle, Rc<MpvInner>) {
        (self.inner.ctx, Rc::clone(&self.inner))
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.event_thread.take() {
            let _ = thread.join();
        }
        // The libmpv handle is destroyed by `MpvInner::drop` once no render
        // context guard holds it any more.
    }
}

fn call_raw(ctx: *mut sys::mpv_handle, f: impl FnOnce(*mut sys::mpv_handle) -> i32) -> i32 {
    f(ctx)
}

fn mpv_error_string(rc: std::os::raw::c_int) -> String {
    // SAFETY: the libmpv handle is valid for the lifetime of `Mpv` and all pointers passed match the requested format.
    unsafe {
        let ptr = sys::mpv_error_string(rc);
        if ptr.is_null() {
            format!("mpv error {rc}")
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    }
}

fn set_option(ctx: *mut sys::mpv_handle, name: &str, value: &str) -> Result<()> {
    let c_name = CString::new(name).map_err(|e| AppError::Player(e.to_string()))?;
    let c_value = CString::new(value).map_err(|e| AppError::Player(e.to_string()))?;
    // SAFETY: ctx is valid and both strings are live NUL-terminated C strings.
    let rc = unsafe { sys::mpv_set_option_string(ctx, c_name.as_ptr(), c_value.as_ptr()) };
    if rc < 0 {
        return Err(AppError::Player(format!(
            "failed to set mpv option {name}: {}",
            mpv_error_string(rc)
        )));
    }
    Ok(())
}

fn cptr_to_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        Some(
            // SAFETY: non-null pointer returned by libmpv is valid NUL-terminated UTF-8-ish data; copied immediately.
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    }
}

// SAFETY: called on the mpv event thread with a property payload matching `prop.format`; string pointers are null-checked and copied immediately.
unsafe fn parse_property(prop: &sys::mpv_event_property) -> PropertyValue {
    if prop.data.is_null() {
        return PropertyValue::None;
    }
    match prop.format {
        sys::mpv_format_MPV_FORMAT_FLAG => {
            // SAFETY: prop.data points to the type indicated by `prop.format` in the libmpv event payload.
            let v = unsafe { *(prop.data as *const std::os::raw::c_int) };
            PropertyValue::Flag(v != 0)
        }
        sys::mpv_format_MPV_FORMAT_DOUBLE => {
            // SAFETY: prop.data points to the type indicated by `prop.format` in the libmpv event payload.
            let v = unsafe { *(prop.data as *const f64) };
            PropertyValue::Double(v)
        }
        sys::mpv_format_MPV_FORMAT_INT64 => {
            // SAFETY: prop.data points to the type indicated by `prop.format` in the libmpv event payload.
            let v = unsafe { *(prop.data as *const i64) };
            PropertyValue::Int(v)
        }
        sys::mpv_format_MPV_FORMAT_STRING => {
            // SAFETY: prop.data points to the type indicated by `prop.format` in the libmpv event payload.
            let p = unsafe { *(prop.data as *const *const c_char) };
            if p.is_null() {
                PropertyValue::None
            } else {
                // SAFETY: the libmpv handle is valid for the lifetime of `Mpv` and all pointers passed match the requested format.
                PropertyValue::String(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
            }
        }
        _ => PropertyValue::None,
    }
}

/// Extract an mpv-compatible `wid` string from a window handle.
fn window_handle_to_wid(window: &dyn HasWindowHandle) -> Result<String> {
    let handle = window
        .window_handle()
        .map_err(|e| AppError::Player(format!("no window handle: {e}")))?;
    let raw = handle.as_raw();
    match raw {
        RawWindowHandle::Xlib(xlib) => Ok(xlib.window.to_string()),
        RawWindowHandle::Xcb(xcb) => Ok(xcb.window.to_string()),
        RawWindowHandle::Wayland(wayland) => Ok((wayland.surface.as_ptr() as usize).to_string()),
        RawWindowHandle::Win32(_) => Err(AppError::Player(
            "Windows window embedding not implemented".into(),
        )),
        RawWindowHandle::AppKit(_) => Err(AppError::Player(
            "macOS window embedding not implemented".into(),
        )),
        _ => Err(AppError::Player("unsupported window handle".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_api_version_positive() {
        assert!(Mpv::client_api_version() > 0);
    }

    #[test]
    fn headless_instance_starts_and_queries_properties() {
        let mpv = Mpv::new_headless(&[]).unwrap();
        assert!(mpv.duration().is_none() || mpv.duration().is_some());
        mpv.set_volume(50.0).unwrap();
        assert!((mpv.volume().unwrap() - 50.0).abs() < 1.0);
        mpv.set_mute(true).unwrap();
        assert!(mpv.get_property_flag("mute").unwrap());
    }
}
