//! `AppContainer` profile, `AppContainer` SID and capability SID management.
//!
//! Every Nova plugin runs in an `AppContainer` whose identity is derived from a
//! deterministic, collision-resistant name built from the plugin's stable
//! identifier. The name never contains raw plugin text: only a SHA-256 prefix
//! over a fixed namespace plus the identifier, which keeps it inside the
//! documented `AppContainer` naming rules (ASCII alphanumerics and `.`, well
//! under the 64-character limit).

use sha2::{Digest, Sha256};
use std::ffi::c_void;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    DeriveCapabilitySidsFromName, FreeSid, PSID, SID_AND_ATTRIBUTES,
};

/// `SE_GROUP_ENABLED` from `winnt.h`; the capability is active on the token.
const SE_GROUP_ENABLED: u32 = 0x0000_0004;
/// `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)` as a signed `HRESULT`.
const HRESULT_ALREADY_EXISTS: i32 = 0x8007_00B7_u32 as i32;

/// The only network capability granted to a Nova plugin: outbound public
/// internet access. `privateNetworkClientServer`, `internetClientServer` and
/// loopback access are deliberately never requested.
pub const INTERNET_CLIENT_CAPABILITY: &str = "internetClient";

/// Encode a Rust string as a NUL-terminated UTF-16 buffer for Win32 APIs.
pub fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Encode an OS string as a NUL-terminated UTF-16 buffer.
pub fn os_to_wide(value: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    value.encode_wide().chain(std::iter::once(0)).collect()
}

/// Deterministic `AppContainer` profile name for one plugin sandbox identity.
///
/// `identity` is a stable, validated plugin identifier (the Nova engine name,
/// or `runtime` for runtime-wide Nova commands). The result contains only
/// lowercase hex digits and dots, so no untrusted text or path component can
/// reach the Windows profile namespace.
#[must_use]
pub fn profile_name(identity: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"swarmio.nova.plugin.v1:");
    hasher.update(identity.as_bytes());
    let digest = hasher.finalize();
    let mut hash = String::with_capacity(20);
    for byte in digest.iter().take(10) {
        use std::fmt::Write as _;
        if write!(&mut hash, "{byte:02x}").is_err() {
            break;
        }
    }
    // 11 + 2 + 20 = 33 characters, within the 64-character limit.
    format!("swarmio.nova.p.{hash}")
}

/// An `AppContainer` or capability SID owned by this module.
///
/// SIDs from the `AppContainer` profile APIs (`CreateAppContainerProfile`,
/// `DeriveAppContainerSidFromAppContainerName`) and `FreeSid`-compatible
/// allocators must be released with `FreeSid`.
pub struct OwnedSid {
    ptr: PSID,
}

impl OwnedSid {
    /// Borrow the raw SID pointer for the duration of a Win32 call.
    #[must_use]
    pub fn as_ptr(&self) -> PSID {
        self.ptr
    }

    /// Release a SID with `FreeSid`.
    ///
    /// # Safety
    /// `ptr` must be a SID obtained from an API documented to be released with
    /// `FreeSid` (an `AppContainer` SID from `CreateAppContainerProfile` or
    /// `DeriveAppContainerSidFromAppContainerName`) and must not be freed
    /// elsewhere.
    unsafe fn from_free_sid(ptr: PSID) -> Self {
        debug_assert!(!ptr.is_null());
        Self { ptr }
    }
}

impl Drop for OwnedSid {
    fn drop(&mut self) {
        // SAFETY: the pointer came from an AppContainer API and this `OwnedSid`
        // is its unique owner; it is freed exactly once here.
        unsafe {
            let _ = FreeSid(self.ptr);
        }
    }
}

impl std::fmt::Debug for OwnedSid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnedSid").finish_non_exhaustive()
    }
}

/// Ensure the `AppContainer` profile exists and return its SID.
///
/// A profile that already exists is not an error: its SID is derived from the
/// same deterministic name. Any other failure is returned to the caller, which
/// must refuse to launch the plugin (there is no unsandboxed fallback).
pub fn ensure_profile(identity: &str) -> Result<(String, OwnedSid), String> {
    // CreateAppContainerProfile is not safe to call concurrently for the same
    // profile name (racing callers can observe transient HRESULTs), so profile
    // creation/derivation is serialised for the whole process.
    static PROFILE_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    let lock = PROFILE_LOCK.get_or_init(|| std::sync::Mutex::new(()));
    let _guard = lock
        .lock()
        .map_err(|_| "AppContainer profile lock is poisoned".to_owned())?;
    let name = profile_name(identity);
    let wide = to_wide(&name);
    // The profile's capability list is recorded here as well as on the
    // process token: Windows' network isolation policy consults the profile
    // capabilities for AppContainer traffic.
    let capabilities = CapabilitySet::internet_client()?;
    let mut sid: PSID = std::ptr::null_mut();
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call;
    // the capability list is valid for the duration of the call and `sid` is a
    // valid out pointer.
    let hr = unsafe {
        CreateAppContainerProfile(
            wide.as_ptr(),
            wide.as_ptr(),
            wide.as_ptr(),
            capabilities.as_ptr(),
            capabilities.len(),
            &raw mut sid,
        )
    };
    if hr >= 0 {
        if sid.is_null() {
            return Err(format!(
                "CreateAppContainerProfile returned success with a null SID for profile {name}"
            ));
        }
        // SAFETY: `sid` was just allocated by CreateAppContainerProfile and is
        // uniquely owned here.
        let owned = unsafe { OwnedSid::from_free_sid(sid) };
        return Ok((name, owned));
    }
    if hr != HRESULT_ALREADY_EXISTS {
        return Err(format!(
            "CreateAppContainerProfile failed for profile {name} (HRESULT 0x{:08X}); the plugin \
             sandbox cannot be initialised",
            hr as u32
        ));
    }
    // The profile already exists: derive its SID from the same name.
    let mut derived: PSID = std::ptr::null_mut();
    // SAFETY: `wide` is a NUL-terminated UTF-16 string and `derived` is a valid
    // out pointer; the API allocates a SID that is released with FreeSid.
    let hr = unsafe { DeriveAppContainerSidFromAppContainerName(wide.as_ptr(), &raw mut derived) };
    if hr < 0 || derived.is_null() {
        return Err(format!(
            "DeriveAppContainerSidFromAppContainerName failed for existing profile {name} \
             (HRESULT 0x{:08X})",
            hr as u32
        ));
    }
    // SAFETY: `derived` was just allocated by DeriveAppContainerSidFromAppContainerName.
    let owned = unsafe { OwnedSid::from_free_sid(derived) };
    Ok((name, owned))
}

/// A `LocalFree`-allocated array of SIDs returned by
/// `DeriveCapabilitySidsFromName`.
struct LocalSidArray {
    ptr: *mut PSID,
    count: u32,
}

impl LocalSidArray {
    /// Take ownership of an array of `count` SID pointers that must be freed
    /// with `LocalFree`, along with the array itself.
    ///
    /// # Safety
    /// `ptr` must be null or an array of `count` SIDs allocated with the
    /// `LocalAlloc` family by `DeriveCapabilitySidsFromName`.
    unsafe fn from_local(ptr: *mut PSID, count: u32) -> Self {
        Self { ptr, count }
    }

    /// Raw SID pointers, in array order.
    fn sids(&self) -> impl Iterator<Item = PSID> + '_ {
        let count = if self.ptr.is_null() {
            0
        } else {
            self.count as usize
        };
        (0..count).map(move |index| {
            // SAFETY: the array has `count` elements allocated by the API; the
            // index stays inside that range.
            unsafe { *self.ptr.add(index) }
        })
    }
}

impl Drop for LocalSidArray {
    fn drop(&mut self) {
        if self.ptr.is_null() {
            return;
        }
        for sid in self.sids() {
            if !sid.is_null() {
                // SAFETY: each SID was allocated by DeriveCapabilitySidsFromName
                // and is released with LocalFree (the documented allocator).
                unsafe {
                    let _ = LocalFree(sid.cast::<c_void>());
                }
            }
        }
        // SAFETY: the array itself was allocated by the same API and is freed
        // once here.
        unsafe {
            let _ = LocalFree(self.ptr.cast::<c_void>());
        }
    }
}

/// The capability SIDs granted to one plugin process.
pub struct CapabilitySet {
    // Free order matters only for the Vec of pointers: it is declared first so
    // it is dropped before the SID arrays it points into.
    attributes: Vec<SID_AND_ATTRIBUTES>,
    _groups: LocalSidArray,
    _sids: LocalSidArray,
}

impl CapabilitySet {
    /// Derive the SID for [`INTERNET_CLIENT_CAPABILITY`] and prepare the
    /// `SID_AND_ATTRIBUTES` entry passed to `SECURITY_CAPABILITIES`.
    pub fn internet_client() -> Result<Self, String> {
        let wide = to_wide(INTERNET_CLIENT_CAPABILITY);
        let mut groups: *mut PSID = std::ptr::null_mut();
        let mut group_count: u32 = 0;
        let mut capabilities: *mut PSID = std::ptr::null_mut();
        let mut capability_count: u32 = 0;
        // SAFETY: `wide` is a NUL-terminated UTF-16 name and all four out
        // pointers are valid; the API allocates the returned arrays.
        let ok = unsafe {
            DeriveCapabilitySidsFromName(
                wide.as_ptr(),
                &raw mut groups,
                &raw mut group_count,
                &raw mut capabilities,
                &raw mut capability_count,
            )
        };
        if ok == 0 {
            return Err(format!(
                "DeriveCapabilitySidsFromName failed for capability {INTERNET_CLIENT_CAPABILITY}: {}",
                std::io::Error::last_os_error()
            ));
        }
        // SAFETY: both arrays were just allocated by the API.
        let groups = unsafe { LocalSidArray::from_local(groups, group_count) };
        let sids = unsafe { LocalSidArray::from_local(capabilities, capability_count) };
        let attributes: Vec<SID_AND_ATTRIBUTES> = sids
            .sids()
            .filter(|sid| !sid.is_null())
            .map(|sid| SID_AND_ATTRIBUTES {
                Sid: sid,
                Attributes: SE_GROUP_ENABLED,
            })
            .collect();
        if attributes.is_empty() {
            return Err(format!(
                "DeriveCapabilitySidsFromName returned no SID for capability \
                 {INTERNET_CLIENT_CAPABILITY}"
            ));
        }
        Ok(Self {
            attributes,
            _groups: groups,
            _sids: sids,
        })
    }

    /// Pointer to the `SID_AND_ATTRIBUTES` array for `SECURITY_CAPABILITIES`.
    #[must_use]
    pub fn as_ptr(&self) -> *mut SID_AND_ATTRIBUTES {
        self.attributes.as_ptr().cast_mut()
    }

    /// Number of capability entries.
    #[must_use]
    pub fn len(&self) -> u32 {
        u32::try_from(self.attributes.len()).unwrap_or(u32::MAX)
    }
}

/// Render a SID in `S-1-...` string form using `ConvertSidToStringSidW`.
pub fn sid_to_string(sid: PSID) -> Result<String, String> {
    use windows_sys::Win32::Security::Authorization as auth;
    use windows_sys::core::PWSTR;
    if sid.is_null() {
        return Err("cannot format a null SID".to_owned());
    }
    let mut buffer: PWSTR = std::ptr::null_mut();
    // SAFETY: `sid` is a valid SID pointer and `buffer` is a valid out pointer;
    // the API allocates the string with LocalAlloc.
    let ok = unsafe { auth::ConvertSidToStringSidW(sid, &raw mut buffer) };
    if ok == 0 || buffer.is_null() {
        return Err(format!(
            "ConvertSidToStringSidW failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: the API returned a NUL-terminated UTF-16 string that stays valid
    // until it is freed below; scan for the terminating NUL.
    let mut length = 0usize;
    loop {
        // SAFETY: reading up to and including the NUL terminator of the
        // returned string.
        let unit = unsafe { *buffer.add(length) };
        if unit == 0 {
            break;
        }
        length += 1;
    }
    // SAFETY: `length` counts the units before the NUL terminator.
    let slice = unsafe { std::slice::from_raw_parts(buffer, length) };
    let rendered = String::from_utf16_lossy(slice);
    // SAFETY: the string was allocated by ConvertSidToStringSidW and is freed
    // once here with its documented deallocator.
    unsafe {
        let _ = LocalFree(buffer.cast::<c_void>());
    }
    Ok(rendered)
}
