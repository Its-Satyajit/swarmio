//! libmpv entry points.
//!
//! Linux and Windows load libmpv at runtime so a missing library cannot stop
//! Swarmio from starting. The app can then show the package or exact file path
//! needed to fix playback instead of failing in the OS dynamic loader.

pub use libmpv_sys::*;

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn ensure_loaded() -> Result<(), String> {
    Ok(())
}

#[cfg(any(target_os = "windows", test))]
fn missing_dll_message(expected: &std::path::Path) -> String {
    format!(
        "libmpv-2.dll is missing. Put libmpv-2.dll in {} so it sits beside swarmio.exe, then restart Swarmio. Re-run the Swarmio installer to repair an installed copy, or extract the whole portable ZIP again and run swarmio.exe from that folder.",
        expected.display()
    )
}

#[cfg(any(target_os = "linux", test))]
fn missing_libmpv_message() -> String {
    "libmpv.so.2 is not installed. Install mpv/libmpv with your package manager, then restart Swarmio. Debian/Ubuntu: sudo apt install libmpv2. Fedora: sudo dnf install mpv-libs. Arch: sudo pacman -S mpv. If libmpv is installed in a non-standard folder, add that folder to LD_LIBRARY_PATH before restarting Swarmio.".to_owned()
}

#[cfg(target_os = "windows")]
mod dll {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::sync::OnceLock;

    #[link(name = "kernel32")]
    // SAFETY: direct Win32 kernel32 FFI declarations used to load libmpv at runtime.
    unsafe extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    static LIBRARY: OnceLock<Result<usize, String>> = OnceLock::new();

    pub fn expected_dll_path() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("libmpv-2.dll")))
            .unwrap_or_else(|| PathBuf::from("libmpv-2.dll"))
    }

    fn load_library_inner() -> Result<usize, String> {
        let expected = expected_dll_path();
        let mut candidates = vec![expected.clone(), expected.with_file_name("mpv-2.dll")];
        // Cargo places test executables under `build/<pkg>/<hash>/out`, while
        // the build script stages `libmpv-2.dll` in the profile directory
        // beside the normal binaries. Fall back to that profile directory when
        // the executable lives under a Cargo `build` tree.
        if let Ok(exe) = std::env::current_exe()
            && let Some(profile_dir) = exe
                .ancestors()
                .find(|path| path.file_name().is_some_and(|name| name == "build"))
                .and_then(|path| path.parent())
        {
            candidates.push(profile_dir.join("libmpv-2.dll"));
            candidates.push(profile_dir.join("mpv-2.dll"));
        }
        let mut found_any = false;
        let mut last_error = 0u32;
        for path in candidates {
            if !path.is_file() {
                continue;
            }
            found_any = true;
            let wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: the wide path is NUL-terminated and the returned handle is null-checked.
            let handle = unsafe { LoadLibraryW(wide.as_ptr()) };
            if !handle.is_null() {
                return Ok(handle as usize);
            }
            // SAFETY: read immediately after a failed LoadLibraryW call on the same thread.
            last_error = unsafe { GetLastError() };
        }
        if found_any {
            Err(format!(
                "libmpv-2.dll was found next to swarmio.exe but Windows could not load it (error {last_error}). Copy the matching libmpv-2.dll from the Swarmio release ZIP into {} and restart Swarmio.",
                expected.display()
            ))
        } else {
            Err(super::missing_dll_message(&expected))
        }
    }

    pub fn load_library() -> Result<usize, String> {
        LIBRARY.get_or_init(load_library_inner).clone()
    }

    pub fn load_symbol(name: &[u8]) -> Option<*const c_void> {
        let handle = load_library().ok()? as *mut c_void;
        // SAFETY: the module handle came from a successful LoadLibraryW and `name` is NUL-terminated.
        let proc = unsafe { GetProcAddress(handle, name.as_ptr()) };
        if proc.is_null() {
            None
        } else {
            Some(proc.cast_const())
        }
    }
}

#[cfg(target_os = "linux")]
mod unix_dll {
    use std::ffi::{CStr, CString, c_void};
    use std::sync::OnceLock;

    static LIBRARY: OnceLock<Result<usize, String>> = OnceLock::new();

    fn load_library_inner() -> Result<usize, String> {
        let mut candidates: Vec<String> = Vec::new();
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            for name in ["libmpv.so.2", "libmpv.so.1", "libmpv.so"] {
                let path = dir.join(name);
                if path.is_file() {
                    candidates.push(path.to_string_lossy().into_owned());
                }
            }
        }
        for name in ["libmpv.so.2", "libmpv.so.1", "libmpv.so"] {
            candidates.push(name.to_owned());
        }
        let mut first_error: Option<String> = None;
        for candidate in candidates {
            let Ok(c_name) = CString::new(candidate) else {
                continue;
            };
            let handle =
                // SAFETY: the candidate name is a live NUL-terminated CString.
                unsafe { libc::dlopen(c_name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            if !handle.is_null() {
                return Ok(handle as usize);
            }
            if first_error.is_none() {
                // SAFETY: returns a thread-local error string or null; null is checked before CStr.
                let err = unsafe { libc::dlerror() };
                if !err.is_null() {
                    first_error = Some(
                        // SAFETY: dlerror returned a non-null NUL-terminated error string valid until the next dl call.
                        unsafe { CStr::from_ptr(err) }
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
        }
        if let Some(error) = first_error
            && !error.contains("No such file or directory")
        {
            return Err(format!(
                "libmpv could not be loaded ({error}). Install or repair mpv/libmpv for your distribution (Debian/Ubuntu: sudo apt install libmpv2; Fedora: sudo dnf install mpv-libs; Arch: sudo pacman -S mpv), then restart Swarmio."
            ));
        }
        Err(super::missing_libmpv_message())
    }

    pub fn load_library() -> Result<usize, String> {
        LIBRARY.get_or_init(load_library_inner).clone()
    }

    pub fn load_symbol(name: &[u8]) -> Option<*const c_void> {
        let handle = load_library().ok()? as *mut c_void;
        // SAFETY: handle came from dlopen and the symbol name is NUL-terminated.
        let ptr = unsafe { libc::dlsym(handle, name.as_ptr().cast::<std::os::raw::c_char>()) };
        if ptr.is_null() { None } else { Some(ptr) }
    }
}

#[cfg(target_os = "windows")]
pub fn ensure_loaded() -> Result<(), String> {
    dll::load_library().map(|_| ())
}

#[cfg(target_os = "linux")]
pub fn ensure_loaded() -> Result<(), String> {
    unix_dll::load_library().map(|_| ())
}

#[cfg(target_os = "windows")]
fn raw_load_symbol(name: &[u8]) -> Option<*const std::ffi::c_void> {
    dll::load_symbol(name)
}

#[cfg(target_os = "linux")]
fn raw_load_symbol(name: &[u8]) -> Option<*const std::ffi::c_void> {
    unix_dll::load_symbol(name)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
macro_rules! define_mpv_fn {
    ($name:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty, $fallback:expr) => {
        /// # Safety
        /// Arguments must satisfy libmpv's C API contract for this function.
        // SAFETY: the caller upholds the documented libmpv C contract for this symbol.
        pub unsafe fn $name($($arg: $ty),*) -> $ret {
            // SAFETY: runtime-loaded libmpv symbol FFI; pointers and argument contracts follow the libmpv client API.
            unsafe {
                match raw_load_symbol(concat!(stringify!($name), "\0").as_bytes()) {
                    Some(ptr) => {
                        // SAFETY: the pointer came from dlsym/GetProcAddress for the declared symbol signature.
                        let function: unsafe extern "C" fn($($ty),*) -> $ret =
                            std::mem::transmute::<
                                *const std::ffi::c_void,
                                // SAFETY: runtime-loaded libmpv symbol FFI; pointers and argument contracts follow the libmpv client API.
                                unsafe extern "C" fn($($ty),*) -> $ret,
                            >(ptr);
                        function($($arg),*)
                    }
                    None => $fallback,
                }
            }
        }
    };
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
macro_rules! define_all_mpv_fns {
    () => {
        define_mpv_fn!(
            mpv_client_api_version() -> std::os::raw::c_ulong,
            0
        );
        define_mpv_fn!(
            mpv_create() -> *mut mpv_handle,
            std::ptr::null_mut()
        );
        define_mpv_fn!(
            mpv_initialize(ctx: *mut mpv_handle) -> std::os::raw::c_int,
            -1
        );
        define_mpv_fn!(
            mpv_terminate_destroy(ctx: *mut mpv_handle) -> (),
            ()
        );
        define_mpv_fn!(
            mpv_set_option_string(
                ctx: *mut mpv_handle,
                name: *const std::os::raw::c_char,
                data: *const std::os::raw::c_char,
            ) -> std::os::raw::c_int,
            -1
        );
        define_mpv_fn!(
            mpv_command(
                ctx: *mut mpv_handle,
                args: *mut *const std::os::raw::c_char,
            ) -> std::os::raw::c_int,
            -1
        );
        define_mpv_fn!(
            mpv_set_property(
                ctx: *mut mpv_handle,
                name: *const std::os::raw::c_char,
                format: mpv_format,
                data: *mut std::ffi::c_void,
            ) -> std::os::raw::c_int,
            -1
        );
        define_mpv_fn!(
            mpv_set_property_string(
                ctx: *mut mpv_handle,
                name: *const std::os::raw::c_char,
                data: *const std::os::raw::c_char,
            ) -> std::os::raw::c_int,
            -1
        );
        define_mpv_fn!(
            mpv_get_property(
                ctx: *mut mpv_handle,
                name: *const std::os::raw::c_char,
                format: mpv_format,
                data: *mut std::ffi::c_void,
            ) -> std::os::raw::c_int,
            -1
        );
        define_mpv_fn!(
            mpv_get_property_string(
                ctx: *mut mpv_handle,
                name: *const std::os::raw::c_char,
            ) -> *mut std::os::raw::c_char,
            std::ptr::null_mut()
        );
        define_mpv_fn!(
            mpv_free(data: *mut std::ffi::c_void) -> (),
            ()
        );
        define_mpv_fn!(
            mpv_error_string(error: std::os::raw::c_int) -> *const std::os::raw::c_char,
            std::ptr::null()
        );
        define_mpv_fn!(
            mpv_observe_property(
                mpv: *mut mpv_handle,
                reply_userdata: u64,
                name: *const std::os::raw::c_char,
                format: mpv_format,
            ) -> std::os::raw::c_int,
            -1
        );
        define_mpv_fn!(
            mpv_request_log_messages(
                ctx: *mut mpv_handle,
                min_level: *const std::os::raw::c_char,
            ) -> std::os::raw::c_int,
            -1
        );
        define_mpv_fn!(
            mpv_wait_event(
                ctx: *mut mpv_handle,
                timeout: f64,
            ) -> *mut mpv_event,
            std::ptr::null_mut()
        );
        define_mpv_fn!(
            mpv_stream_cb_add_ro(
                ctx: *mut mpv_handle,
                protocol: *const std::os::raw::c_char,
                user_data: *mut std::ffi::c_void,
                open_fn: mpv_stream_cb_open_ro_fn,
            ) -> std::os::raw::c_int,
            -1
        );
        define_mpv_fn!(
            mpv_render_context_create(
                res: *mut *mut mpv_render_context,
                mpv: *mut mpv_handle,
                params: *mut mpv_render_param,
            ) -> std::os::raw::c_int,
            -1
        );
        define_mpv_fn!(
            mpv_render_context_set_update_callback(
                ctx: *mut mpv_render_context,
                callback: mpv_render_update_fn,
                callback_ctx: *mut std::ffi::c_void,
            ) -> (),
            ()
        );
        define_mpv_fn!(
            mpv_render_context_render(
                ctx: *mut mpv_render_context,
                params: *mut mpv_render_param,
            ) -> std::os::raw::c_int,
            -1
        );
        define_mpv_fn!(
            mpv_render_context_free(ctx: *mut mpv_render_context) -> (),
            ()
        );
    };
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
define_all_mpv_fns!();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_dll_message_names_the_exact_target_folder() {
        let path =
            std::path::Path::new(r"C:\Users\alice\AppData\Local\Programs\Swarmio\libmpv-2.dll");
        let message = missing_dll_message(path);
        assert!(message.contains("libmpv-2.dll is missing"));
        assert!(message.contains(&path.display().to_string()));
        assert!(message.contains("restart Swarmio"));
        assert!(message.contains("portable ZIP"));
    }

    #[test]
    fn missing_linux_libmpv_message_lists_install_commands() {
        let message = missing_libmpv_message();
        assert!(message.contains("libmpv.so.2 is not installed"));
        assert!(message.contains("libmpv2"));
        assert!(message.contains("mpv-libs"));
        assert!(message.contains("pacman -S mpv"));
        assert!(message.contains("LD_LIBRARY_PATH"));
    }
}
