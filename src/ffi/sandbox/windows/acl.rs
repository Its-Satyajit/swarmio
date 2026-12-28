//! Explicit Windows ACL grants for `AppContainer` plugin sandboxes.
//!
//! `AppContainer` access checks combine the user's normal access check with the
//! `AppContainer` (and capability) SIDs, so access granted to the user alone is
//! not enough for a sandboxed plugin. We therefore add explicit DACL entries
//! for the plugin's `AppContainer` SID on exactly the resources the plugin may
//! use:
//!
//! * read/execute: the Python runtime, its standard library and site-packages,
//!   and the Nova runtime/plugin sources;
//! * read/write: the per-plugin persistent home and the per-run working
//!   directory.
//!
//! Nothing else is touched: the user's home directory, Swarmio's data and
//! database files, download directories and sibling plugin homes keep their
//! original ACLs and are unreachable by the `AppContainer` SID. `Everyone` and
//! `ALL APPLICATION PACKAGES` are never granted by this module.

use super::profile::sid_to_string;
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree};
use windows_sys::Win32::Security::Authorization as auth;
use windows_sys::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, SE_FILE_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce, NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_APPEND_DATA, FILE_DELETE_CHILD, FILE_EXECUTE, FILE_READ_ATTRIBUTES,
    FILE_READ_DATA, FILE_READ_EA, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA,
    READ_CONTROL, SYNCHRONIZE,
};

/// Read and execute rights: enough to run the interpreter and import modules,
/// never enough to modify the Python installation.
pub const READ_EXECUTE: u32 = FILE_READ_DATA
    | FILE_READ_ATTRIBUTES
    | FILE_READ_EA
    | FILE_EXECUTE
    | READ_CONTROL
    | SYNCHRONIZE;

/// Modify rights for the plugin's own home and per-run working directory.
pub const MODIFY: u32 = READ_EXECUTE
    | FILE_WRITE_DATA
    | FILE_APPEND_DATA
    | FILE_WRITE_ATTRIBUTES
    | FILE_WRITE_EA
    | DELETE
    | FILE_DELETE_CHILD;

/// `ACCESS_ALLOWED_ACE_TYPE` from `winnt.h`.
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
/// Byte offset of the SID inside an `ACCESS_ALLOWED_ACE` (`ACE_HEADER` is 4
/// bytes, Mask is 4 bytes, `SidStart` begins at offset 8).
const ACCESS_ALLOWED_ACE_SID_OFFSET: usize = 8;

fn granted_cache() -> &'static Mutex<HashSet<String>> {
    static CACHE: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Serialises read-modify-write DACL updates so concurrent plugin launches
/// cannot lose each other's `AppContainer` ACEs (which would make a running
/// interpreter lose access to its DLLs).
fn acl_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Grant `mask` on `path` (recursively when it is a directory) to the
/// `AppContainer` SID `sid`.
///
/// Returns `Ok` when the SID has the requested access afterwards, either
/// because the DACL was updated or because the object's existing DACL already
/// grants it (for example a locked-down Program Files Python installation
/// whose ACL includes `ALL APPLICATION PACKAGES`, both of which are in an
/// `AppContainer` token). Any other outcome is an error and the caller must
/// refuse to launch the plugin.
pub fn grant_path_access(path: &Path, sid: PSID, mask: u32) -> Result<(), String> {
    grant_path_access_with_cache(path, sid, mask, true)
}

/// Like [`grant_path_access`] but never uses the in-process cache. Used for
/// per-run working directories and plugin homes that can be recreated between
/// runs while keeping the same path (a cached "already granted" answer would
/// then refer to a different directory object).
pub fn grant_path_access_fresh(path: &Path, sid: PSID, mask: u32) -> Result<(), String> {
    grant_path_access_with_cache(path, sid, mask, false)
}

fn grant_path_access_with_cache(
    path: &Path,
    sid: PSID,
    mask: u32,
    use_cache: bool,
) -> Result<(), String> {
    if sid.is_null() {
        return Err("cannot grant file access to a null AppContainer SID".to_owned());
    }
    if !path.is_absolute() {
        return Err(format!(
            "refusing to grant AppContainer access to non-absolute path {}",
            path.display()
        ));
    }
    let _guard = acl_lock()
        .lock()
        .map_err(|_| "AppContainer ACL lock is poisoned".to_owned())?;
    let sid_text = sid_to_string(sid).unwrap_or_else(|_| format!("{:p}", sid as *const u8));
    let cache_key = format!("{sid_text}|{:08x}|{}", mask, path.display());
    if use_cache
        && let Ok(cache) = granted_cache().lock()
        && cache.contains(&cache_key)
    {
        return Ok(());
    }
    grant_tree(path, sid, mask)?;
    if use_cache && let Ok(mut cache) = granted_cache().lock() {
        cache.insert(cache_key);
    }
    Ok(())
}

/// Apply the ACE to `path` and, for a directory, to every existing descendant.
///
/// `SetNamedSecurityInfoW` does not reliably propagate a new inheritable ACE
/// to children that already exist when the DACL is changed, so the tree is
/// walked explicitly. Files that already grant the required access through the
/// `AppContainer` SID (or `ALL APPLICATION PACKAGES`, which is also in the
/// token) are left untouched.
fn grant_tree(path: &Path, sid: PSID, mask: u32) -> Result<(), String> {
    grant_single(path, sid, mask)?;
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return Ok(());
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Ok(());
    }
    let entries = std::fs::read_dir(path)
        .map_err(|e| format!("cannot list {} for ACL setup: {e}", path.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read directory entry: {e}"))?;
        let child = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("cannot stat {}: {e}", child.display()))?;
        if file_type.is_symlink() {
            // Never follow a symlink while granting access; the AppContainer
            // SID is only granted on the real sandboxed resources.
            continue;
        }
        if file_type.is_dir() {
            grant_tree(&child, sid, mask)?;
        } else {
            grant_single(&child, sid, mask)?;
        }
    }
    Ok(())
}

fn grant_single(path: &Path, sid: PSID, mask: u32) -> Result<(), String> {
    let is_dir = std::fs::metadata(path).is_ok_and(|metadata| metadata.is_dir());
    let wide = super::profile::os_to_wide(path.as_os_str());
    let mut old_dacl: *mut ACL = std::ptr::null_mut();
    let mut security_descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `wide` is a NUL-terminated UTF-16 path; the out pointers are
    // valid and the function allocates the DACL and security descriptor.
    let error = unsafe {
        auth::GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut old_dacl,
            std::ptr::null_mut(),
            &raw mut security_descriptor,
        )
    };
    if error != ERROR_SUCCESS {
        return Err(format!(
            "cannot read the security descriptor of {}: {} (Win32 error {error})",
            path.display(),
            std::io::Error::from_raw_os_error(error as i32)
        ));
    }
    if dacl_grants(old_dacl, sid, mask) {
        free_security(security_descriptor, old_dacl, std::ptr::null_mut());
        return Ok(());
    }

    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: mask,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: if is_dir {
            SUB_CONTAINERS_AND_OBJECTS_INHERIT
        } else {
            NO_INHERITANCE
        },
        Trustee: TRUSTEE_W {
            pMultipleTrustee: std::ptr::null_mut(),
            MultipleTrusteeOperation: 0,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            // The trustee name field carries the SID pointer for
            // TRUSTEE_IS_SID; the SID stays alive in the caller for the whole
            // call.
            ptstrName: sid.cast::<u16>(),
        },
    };
    let mut new_dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: `entry.Trustee.ptstrName` holds a valid SID pointer, `old_dacl`
    // comes from GetNamedSecurityInfoW, and `new_dacl` is a valid out pointer.
    let error = unsafe { auth::SetEntriesInAclW(1, &raw const entry, old_dacl, &raw mut new_dacl) };
    if error != ERROR_SUCCESS {
        free_security(security_descriptor, old_dacl, new_dacl);
        return Err(format!(
            "SetEntriesInAclW failed for {}: {} (Win32 error {error})",
            path.display(),
            std::io::Error::from_raw_os_error(error as i32)
        ));
    }
    // SAFETY: all pointers are valid; the SID in the trustee entry outlives the
    // call; `new_dacl` is the ACL just built by SetEntriesInAclW.
    let error = unsafe {
        auth::SetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            new_dacl,
            std::ptr::null_mut(),
        )
    };
    free_security(security_descriptor, old_dacl, new_dacl);
    if error == ERROR_SUCCESS {
        return Ok(());
    }
    Err(format!(
        "cannot grant AppContainer access to {}: {} (Win32 error {error}); the plugin sandbox          cannot be initialised (grant the AppContainer SID read access to this path or install          Python in a location that allows it)",
        path.display(),
        std::io::Error::from_raw_os_error(error as i32)
    ))
}

/// Release the DACL and security descriptor allocated by
/// `GetNamedSecurityInfoW` / `SetEntriesInAclW`.
fn free_security(
    security_descriptor: PSECURITY_DESCRIPTOR,
    old_dacl: *mut ACL,
    new_dacl: *mut ACL,
) {
    // SAFETY: all pointers came from the Windows allocator and are released
    // here exactly once with the matching deallocator.
    unsafe {
        if !new_dacl.is_null() {
            let _ = LocalFree(new_dacl.cast::<c_void>());
        }
        if !security_descriptor.is_null() {
            let _ = LocalFree(security_descriptor as HLOCAL);
        }
        let _ = old_dacl;
    }
}

/// Whether `dacl` already contains an allow ACE for `sid`, `ALL APPLICATION
/// PACKAGES` or `ALL RESTRICTED APPLICATION PACKAGES` that covers `mask`.
fn dacl_grants(dacl: *const ACL, sid: PSID, mask: u32) -> bool {
    if dacl.is_null() {
        return false;
    }
    let mut readers: Vec<PSID> = vec![sid];
    for well_known in ["S-1-15-2-1", "S-1-15-2-2"] {
        if let Some(well_known_sid) = string_to_sid(well_known) {
            readers.push(well_known_sid);
        }
    }
    let result = dacl_allows_any(dacl, &readers, mask);
    for reader in readers {
        if reader != sid {
            // SAFETY: this SID was allocated by ConvertStringSidToSidW, which
            // documents LocalFree as the deallocator.
            unsafe {
                let _ = LocalFree(reader.cast::<c_void>());
            }
        }
    }
    result
}

fn string_to_sid(text: &str) -> Option<PSID> {
    let wide = super::profile::to_wide(text);
    let mut sid: PSID = std::ptr::null_mut();
    // SAFETY: `wide` is a NUL-terminated UTF-16 SID string and `sid` is a valid
    // out pointer; the allocation is released with LocalFree by the caller.
    let ok = unsafe { auth::ConvertStringSidToSidW(wide.as_ptr(), &raw mut sid) };
    (ok != 0 && !sid.is_null()).then_some(sid)
}

fn dacl_allows_any(dacl: *const ACL, sids: &[PSID], mask: u32) -> bool {
    // SAFETY: `dacl` comes from GetNamedSecurityInfoW and stays alive for the
    // duration of this call; the ACL header has a valid AceCount.
    let count = unsafe { (*dacl).AceCount };
    for index in 0..u32::from(count) {
        let mut ace: *mut c_void = std::ptr::null_mut();
        // SAFETY: `dacl` is valid and `index` is below AceCount.
        let ok = unsafe { GetAce(dacl, index, &raw mut ace) };
        if ok == 0 || ace.is_null() {
            continue;
        }
        // SAFETY: GetAce returned a pointer to an ACE inside the ACL; the first
        // byte of every ACE is its ACE_HEADER.AceType.
        let ace_type = unsafe { *ace.cast::<u8>() };
        if ace_type != ACCESS_ALLOWED_ACE_TYPE {
            continue;
        }
        // ACCESS_ALLOWED_ACE: ACE_HEADER (4 bytes) + Mask (4 bytes) + SID.
        // SAFETY: for an ACCESS_ALLOWED_ACE this layout is guaranteed and the
        // ACE is large enough to hold the mask and SID.
        let ace_mask = unsafe { *ace.cast::<u8>().add(4).cast::<u32>() };
        if (ace_mask & mask) != mask {
            continue;
        }
        // SAFETY: the SID starts at the documented offset inside the ACE.
        let ace_sid = unsafe {
            ace.cast::<u8>()
                .add(ACCESS_ALLOWED_ACE_SID_OFFSET)
                .cast::<c_void>()
        };
        for target in sids {
            // SAFETY: both SIDs are valid; EqualSid only reads them.
            if unsafe { EqualSid(ace_sid, *target) } != 0 {
                return true;
            }
        }
    }
    false
}
