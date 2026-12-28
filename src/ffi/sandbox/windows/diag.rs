//! Read-only token diagnostics used by the Windows sandbox tests.
//!
//! These helpers report what the Windows kernel actually put in the current
//! process token, so a test can prove the child process is a real `AppContainer`
//! with the expected SID and capability set rather than trusting the spawn
//! parameters.

use super::profile::sid_to_string;
use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::{
    GetTokenInformation, SID_AND_ATTRIBUTES, TOKEN_APPCONTAINER_INFORMATION, TOKEN_GROUPS,
    TOKEN_QUERY, TokenAppContainerSid, TokenCapabilities, TokenIsAppContainer,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// What the current process token reports about `AppContainer` isolation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenFacts {
    pub is_app_container: bool,
    pub app_container_sid: Option<String>,
    pub capabilities: Vec<String>,
}

/// Query the current process token for `AppContainer` facts.
pub fn current_token_facts() -> Result<TokenFacts, String> {
    // SAFETY: GetCurrentProcess returns a pseudo-handle that is always valid
    // for this process and must not be closed.
    let process = unsafe { GetCurrentProcess() };
    let mut raw_token: HANDLE = std::ptr::null_mut();
    // SAFETY: `process` is the current-process pseudo-handle and `raw_token`
    // is a valid out pointer; the returned handle is owned below.
    let ok = unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut raw_token) };
    if ok == 0 || raw_token.is_null() {
        return Err(format!(
            "OpenProcessToken failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: `raw_token` is a valid token handle just returned by the API.
    let token = unsafe { OwnedHandle::from_raw_handle(raw_token as RawHandle) };
    let token_handle: HANDLE = token.as_raw_handle().cast::<c_void>();

    let is_app_container = read_u32(token_handle, TokenIsAppContainer)? != 0;

    let appcontainer_buffer = token_info(token_handle, TokenAppContainerSid)?;
    let app_container_sid = read_appcontainer_sid(&appcontainer_buffer)?;

    let capabilities_buffer = token_info(token_handle, TokenCapabilities)?;
    let capabilities = read_capabilities(&capabilities_buffer)?;

    Ok(TokenFacts {
        is_app_container,
        app_container_sid,
        capabilities,
    })
}

/// Read a `u32` token information class.
fn read_u32(token: HANDLE, class: i32) -> Result<u32, String> {
    let buffer = token_info(token, class)?;
    if buffer.len() < size_of::<u32>() {
        return Err(format!(
            "token information class {class} returned too few bytes"
        ));
    }
    // SAFETY: the buffer holds a DWORD value at an aligned-enough address; use
    // an unaligned read so any Vec allocation works.
    Ok(unsafe { std::ptr::read_unaligned(buffer.as_ptr().cast::<u32>()) })
}

/// Fetch arbitrary token information, growing the buffer to the required size.
fn token_info(token: HANDLE, class: i32) -> Result<Vec<u8>, String> {
    let mut required: u32 = 0;
    // SAFETY: a null buffer with length 0 is the documented way to query the
    // required size; `required` is a valid out pointer.
    let _ =
        unsafe { GetTokenInformation(token, class, std::ptr::null_mut(), 0, &raw mut required) };
    if required == 0 {
        return Err(format!(
            "GetTokenInformation could not size class {class}: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut buffer = vec![0u8; usize::try_from(required).unwrap_or(0)];
    let capacity = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
    // SAFETY: `buffer` is writable for `capacity` bytes and `required` is a
    // valid out pointer.
    let ok = unsafe {
        GetTokenInformation(
            token,
            class,
            buffer.as_mut_ptr().cast::<c_void>(),
            capacity,
            &raw mut required,
        )
    };
    if ok == 0 {
        return Err(format!(
            "GetTokenInformation failed for class {class}: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(buffer)
}

fn read_appcontainer_sid(buffer: &[u8]) -> Result<Option<String>, String> {
    if buffer.len() < size_of::<TOKEN_APPCONTAINER_INFORMATION>() {
        return Ok(None);
    }
    // SAFETY: the buffer holds a TOKEN_APPCONTAINER_INFORMATION; an unaligned
    // read tolerates the Vec allocation alignment.
    let info = unsafe {
        std::ptr::read_unaligned(buffer.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>())
    };
    if info.TokenAppContainer.is_null() {
        return Ok(None);
    }
    sid_to_string(info.TokenAppContainer)
        .map(Some)
        .map_err(|error| format!("cannot format AppContainer SID: {error}"))
}

fn read_capabilities(buffer: &[u8]) -> Result<Vec<String>, String> {
    let header_size = size_of::<u32>();
    if buffer.len() < header_size {
        return Ok(Vec::new());
    }
    // TOKEN_GROUPS starts with a DWORD count; entries follow at the offset of
    // the Groups member (aligned for SID_AND_ATTRIBUTES).
    // SAFETY: the buffer is at least a DWORD long; unaligned read is safe.
    let count = unsafe { std::ptr::read_unaligned(buffer.as_ptr().cast::<u32>()) };
    let entries_offset = std::mem::offset_of!(TOKEN_GROUPS, Groups);
    let entry_size = size_of::<SID_AND_ATTRIBUTES>();
    let mut capabilities = Vec::new();
    for index in 0..usize::try_from(count).unwrap_or(0) {
        let start = entries_offset + index * entry_size;
        if start + entry_size > buffer.len() {
            break;
        }
        // SAFETY: the slice bounds were checked above; unaligned read tolerates
        // the Vec allocation alignment.
        let entry = unsafe {
            std::ptr::read_unaligned(buffer.as_ptr().add(start).cast::<SID_AND_ATTRIBUTES>())
        };
        if entry.Sid.is_null() {
            continue;
        }
        if let Ok(text) = sid_to_string(entry.Sid) {
            capabilities.push(text);
        }
    }
    Ok(capabilities)
}
