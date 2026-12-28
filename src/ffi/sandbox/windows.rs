//! Windows `AppContainer` + Job Object sandbox for untrusted Nova plugins.
//!
//! The safe API in this module hides every Win32 handle, SID and pointer:
//!
//! 1. create or derive a deterministic `AppContainer` profile/SID for the plugin
//!    identity (`profile`);
//! 2. derive the single allowed `internetClient` capability SID;
//! 3. add explicit DACL entries for the `AppContainer` SID on the Python runtime
//!    (read/execute), the Nova runtime and plugin sources (read), and the
//!    plugin home + per-run work directory (modify) (`acl`);
//! 4. create a Job Object with process-count, committed-memory and
//!    kill-on-close limits (`job`);
//! 5. create the child suspended with `STARTUPINFOEXW`, an explicit handle
//!    whitelist and a sanitized environment block;
//! 6. assign it to the job, verify the assignment, and only then resume it.
//!
//! Any failure after the process is created terminates it before returning, so
//! no uncontained plugin process can survive a failed launch. There is no
//! unsandboxed fallback.

mod acl;
mod job;
mod profile;

pub mod diag;

use std::ffi::{OsStr, OsString, c_void};
use std::fs::File;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{
    GENERIC_READ, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::SECURITY_CAPABILITIES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
    PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

/// Maximum number of simultaneous processes in one plugin's Job Object.
///
/// Nova plugins use `multiprocessing` for a handful of workers, so this leaves
/// room for legitimate fan-out while stopping a fork bomb. It mirrors the
/// bounded concurrency policy of the search runner.
pub const MAX_PROCESSES_PER_PLUGIN: u32 = 32;

/// A sandbox launch request. The caller supplies the already-quoted-free
/// logical program and argument list; no shell or command string is involved.
pub struct SandboxRequest<'a> {
    /// Absolute path to the executable (the Python interpreter or a test
    /// helper). It must be reachable through `readable_paths`.
    pub program: &'a Path,
    /// Individual arguments, never a command line.
    pub args: &'a [OsString],
    /// Sanitized environment entries (name, value).
    pub env: &'a [(String, String)],
    /// Per-run working directory; created if missing and granted modify access.
    pub workdir: &'a Path,
    /// Stable plugin identity: the Nova engine name, or `runtime` for
    /// runtime-wide Nova commands.
    pub plugin_identity: &'a str,
    /// Per-plugin persistent home; granted modify access.
    pub home: &'a Path,
    /// Read-only paths the child needs (Python prefix, stdlib, site-packages,
    /// Nova runtime/plugin sources). Every path is granted read/execute only.
    pub readable_paths: &'a [PathBuf],
    /// Committed-memory cap (per process and for the whole job).
    pub memory_bytes: Option<u64>,
    /// Maximum processes allowed in the job.
    pub max_processes: u32,
}

/// A failure-injection point for the fail-closed security tests.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxFailurePoint {
    Profile,
    Sid,
    Capability,
    Acl,
    JobCreate,
    JobConfigure,
    ProcessCreate,
    JobAssign,
    ThreadResume,
}

/// A running sandboxed child process plus its job, pipes and handles.
pub struct SandboxChild {
    process: OwnedHandle,
    job: job::JobObject,
    stdout: Option<File>,
    stderr: Option<File>,
    pid: u32,
    exited: bool,
    exit_code: Option<i32>,
}

impl SandboxChild {
    /// Process id of the child (diagnostics and tests).
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Take the stdout pipe as a blocking reader.
    pub fn take_stdout(&mut self) -> Option<File> {
        self.stdout.take()
    }

    /// Take the stderr pipe as a blocking reader.
    pub fn take_stderr(&mut self) -> Option<File> {
        self.stderr.take()
    }

    /// Poll for exit without blocking.
    pub fn try_wait(&mut self) -> Result<Option<i32>, String> {
        if self.exited {
            return Ok(self.exit_code);
        }
        // SAFETY: `process` is a valid process handle for the lifetime of self;
        // a zero timeout only polls the signal state.
        let result =
            unsafe { WaitForSingleObject(self.process.as_raw_handle().cast::<c_void>(), 0) };
        if result == WAIT_OBJECT_0 {
            let code = self.exit_code()?;
            self.exited = true;
            self.exit_code = Some(code);
            Ok(Some(code))
        } else if result == WAIT_TIMEOUT {
            Ok(None)
        } else {
            Err(format!(
                "WaitForSingleObject failed: {}",
                std::io::Error::last_os_error()
            ))
        }
    }

    /// Block until the child exits and return its exit code.
    pub fn wait(&mut self) -> Option<i32> {
        if self.exited {
            return self.exit_code;
        }
        // SAFETY: `process` is a valid process handle; INFINITE waits until the
        // process is signaled.
        let result =
            unsafe { WaitForSingleObject(self.process.as_raw_handle().cast::<c_void>(), u32::MAX) };
        if result != WAIT_OBJECT_0 {
            return None;
        }
        match self.exit_code() {
            Ok(code) => {
                self.exited = true;
                self.exit_code = Some(code);
                Some(code)
            }
            Err(_) => None,
        }
    }

    /// Terminate the plugin and every descendant by terminating the job.
    pub fn terminate_tree(&self) {
        self.job.terminate();
    }

    /// Read back the Job Object limits Windows has configured (sandbox tests).
    pub fn job_limits(&self) -> Result<job::JobLimits, String> {
        self.job.limits()
    }

    fn exit_code(&self) -> Result<i32, String> {
        let mut code: u32 = 0;
        // SAFETY: `process` is a valid process handle and `code` is a valid out
        // pointer.
        let ok = unsafe {
            GetExitCodeProcess(self.process.as_raw_handle().cast::<c_void>(), &raw mut code)
        };
        if ok == 0 {
            return Err(format!(
                "GetExitCodeProcess failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(i32::from_ne_bytes(code.to_ne_bytes()))
    }
}

impl Drop for SandboxChild {
    fn drop(&mut self) {
        // Belt and braces: if the caller drops a still-running child, the job
        // termination (and `KILL_ON_JOB_CLOSE` when the job handle closes)
        // stops the whole tree. `OwnedHandle` then closes both kernel handles.
        self.job.terminate();
    }
}

/// Spawn a plugin process inside an `AppContainer` and a Job Object.
pub fn spawn(request: &SandboxRequest<'_>) -> Result<SandboxChild, String> {
    spawn_inner(request, None)
}

/// Spawn with a deliberate failure injected at one step (security tests only).
#[doc(hidden)]
pub fn spawn_with_failure_point(
    request: &SandboxRequest<'_>,
    point: SandboxFailurePoint,
) -> Result<SandboxChild, String> {
    spawn_inner(request, Some(point))
}

fn injected(point: Option<SandboxFailurePoint>, candidate: SandboxFailurePoint) -> bool {
    point == Some(candidate)
}

fn spawn_inner(
    request: &SandboxRequest<'_>,
    fail_at: Option<SandboxFailurePoint>,
) -> Result<SandboxChild, String> {
    if request.program.as_os_str().is_empty() || !request.program.is_absolute() {
        return Err(format!(
            "sandbox program path must be absolute, got {}",
            request.program.display()
        ));
    }
    if request.plugin_identity.is_empty() {
        return Err("sandbox plugin identity must not be empty".to_owned());
    }

    // 1. AppContainer profile and SID.
    if injected(fail_at, SandboxFailurePoint::Profile) {
        return Err("injected failure: AppContainer profile creation".to_owned());
    }
    let (profile_name, sid) = profile::ensure_profile(request.plugin_identity)?;
    if injected(fail_at, SandboxFailurePoint::Sid) {
        return Err(format!(
            "injected failure: AppContainer SID derivation for {profile_name}"
        ));
    }

    // 2. Capability SIDs (outbound internet only).
    if injected(fail_at, SandboxFailurePoint::Capability) {
        return Err("injected failure: capability SID construction".to_owned());
    }
    let capabilities = profile::CapabilitySet::internet_client()?;

    // 3. Filesystem grants for the AppContainer SID.
    if injected(fail_at, SandboxFailurePoint::Acl) {
        return Err("injected failure: filesystem ACL setup".to_owned());
    }
    std::fs::create_dir_all(request.home)
        .map_err(|e| format!("cannot create plugin home {}: {e}", request.home.display()))?;
    std::fs::create_dir_all(request.workdir).map_err(|e| {
        format!(
            "cannot create working directory {}: {e}",
            request.workdir.display()
        )
    })?;
    for path in request.readable_paths {
        acl::grant_path_access(path, sid.as_ptr(), acl::READ_EXECUTE)?;
    }
    acl::grant_path_access_fresh(request.home, sid.as_ptr(), acl::MODIFY)?;
    acl::grant_path_access_fresh(request.workdir, sid.as_ptr(), acl::MODIFY)?;

    // 4. Job Object with limits.
    if injected(fail_at, SandboxFailurePoint::JobCreate) {
        return Err("injected failure: Job Object creation".to_owned());
    }
    let job = job::JobObject::create(request.memory_bytes, request.max_processes)?;
    if injected(fail_at, SandboxFailurePoint::JobConfigure) {
        return Err("injected failure: Job Object configuration".to_owned());
    }

    // 5. Pipes with an explicit inherit whitelist, then CreateProcessW.
    let (stdout_read, stdout_write) = inheritable_pipe()?;
    let (stderr_read, stderr_write) = inheritable_pipe()?;
    let stdin_nul = open_nul_for_stdin()?;

    let inherit_handles: [HANDLE; 3] = [
        stdin_nul.as_raw_handle().cast::<c_void>(),
        stdout_write.as_raw_handle().cast::<c_void>(),
        stderr_write.as_raw_handle().cast::<c_void>(),
    ];

    let mut attribute_list = AttributeList::new(2)?;
    let security_capabilities = SECURITY_CAPABILITIES {
        AppContainerSid: sid.as_ptr(),
        Capabilities: capabilities.as_ptr(),
        CapabilityCount: capabilities.len(),
        Reserved: 0,
    };
    // SAFETY: every pointer passed as an attribute value points to a local that
    // stays alive until after CreateProcessW returns.
    attribute_list.update(
        PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
        (&raw const security_capabilities).cast::<c_void>(),
        size_of::<SECURITY_CAPABILITIES>(),
    )?;
    attribute_list.update(
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
        inherit_handles.as_ptr().cast::<c_void>(),
        size_of::<[HANDLE; 3]>(),
    )?;

    if injected(fail_at, SandboxFailurePoint::ProcessCreate) {
        return Err("injected failure: CreateProcessW".to_owned());
    }
    let program_wide = profile::os_to_wide(request.program.as_os_str());
    let mut command_line = build_command_line(request.program, request.args);
    let env_block = build_environment_block(request.env);
    let workdir_wide = profile::os_to_wide(request.workdir.as_os_str());

    let mut startup: STARTUPINFOEXW = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or(u32::MAX);
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = inherit_handles[0];
    startup.StartupInfo.hStdOutput = inherit_handles[1];
    startup.StartupInfo.hStdError = inherit_handles[2];
    startup.lpAttributeList = attribute_list.raw();

    let mut process_info = PROCESS_INFORMATION::default();
    // SAFETY: all buffers are valid, NUL-terminated UTF-16 strings or writable
    // command-line storage that live until the call returns; the attribute list
    // is initialised; the handles in the whitelist are inheritable; the process
    // is created suspended so it cannot run before job assignment.
    let created = unsafe {
        CreateProcessW(
            program_wide.as_ptr(),
            command_line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // bInheritHandles = TRUE, restricted by PROC_THREAD_ATTRIBUTE_HANDLE_LIST
            CREATE_SUSPENDED
                | EXTENDED_STARTUPINFO_PRESENT
                | CREATE_UNICODE_ENVIRONMENT
                | CREATE_NO_WINDOW,
            env_block.as_ptr().cast::<c_void>(),
            workdir_wide.as_ptr(),
            (&raw const startup).cast(),
            &raw mut process_info,
        )
    };
    if created == 0 {
        return Err(format!(
            "CreateProcessW failed for {} in AppContainer {profile_name}: {}",
            request.program.display(),
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: CreateProcessW succeeded and returned valid, uniquely owned
    // process and thread handles.
    let process = unsafe { OwnedHandle::from_raw_handle(process_info.hProcess as RawHandle) };
    // SAFETY: same as above for the primary thread handle.
    let thread = unsafe { OwnedHandle::from_raw_handle(process_info.hThread as RawHandle) };

    // The child owns its copies of the child-side pipe and NUL handles now.
    drop(stdin_nul);
    drop(stdout_write);
    drop(stderr_write);

    // 6. Job assignment while the process is still suspended.
    if injected(fail_at, SandboxFailurePoint::JobAssign) {
        terminate_suspended(&process, "injected failure: Job Object assignment");
        return Err("injected failure: Job Object assignment".to_owned());
    }
    if let Err(error) = job.assign(&process) {
        terminate_suspended(&process, &error);
        return Err(error);
    }

    // 7. Resume only after the process is confirmed inside the job.
    if injected(fail_at, SandboxFailurePoint::ThreadResume) {
        job.terminate();
        terminate_suspended(&process, "injected failure: thread resumption");
        return Err("injected failure: thread resumption".to_owned());
    }
    // SAFETY: `thread` is the primary thread of the suspended child.
    let previous = unsafe { ResumeThread(thread.as_raw_handle().cast::<c_void>()) };
    if previous == u32::MAX {
        let error = format!("ResumeThread failed: {}", std::io::Error::last_os_error());
        job.terminate();
        terminate_suspended(&process, &error);
        return Err(error);
    }
    drop(thread);

    Ok(SandboxChild {
        process,
        job,
        stdout: Some(File::from(stdout_read)),
        stderr: Some(File::from(stderr_read)),
        pid: process_info.dwProcessId,
        exited: false,
        exit_code: None,
    })
}

/// Terminate a process that never received permission to run.
fn terminate_suspended(process: &OwnedHandle, context: &str) {
    use windows_sys::Win32::System::Threading::TerminateProcess;
    // SAFETY: `process` is a valid handle to the suspended child; the exit code
    // is arbitrary for a process that never ran.
    unsafe {
        let _ = TerminateProcess(process.as_raw_handle().cast::<c_void>(), 1);
        // Wait for termination so no process can be observed running after we
        // report the failure. Bounded poll to stay non-blocking on weird states.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if WaitForSingleObject(process.as_raw_handle().cast::<c_void>(), 10) == WAIT_OBJECT_0 {
                break;
            }
        }
    }
    let _ = context;
}

fn inheritable_pipe() -> Result<(OwnedHandle, OwnedHandle), String> {
    let attributes = windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<windows_sys::Win32::Security::SECURITY_ATTRIBUTES>())
            .unwrap_or(u32::MAX),
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 1,
    };
    let mut read: HANDLE = std::ptr::null_mut();
    let mut write: HANDLE = std::ptr::null_mut();
    // SAFETY: `attributes` is a valid SECURITY_ATTRIBUTES and both out pointers
    // are valid; on success the API returns two owned handles.
    let ok = unsafe { CreatePipe(&raw mut read, &raw mut write, &raw const attributes, 0) };
    if ok == 0 || read.is_null() || write.is_null() {
        return Err(format!(
            "CreatePipe failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: both handles came from CreatePipe and are uniquely owned now.
    let read = unsafe { OwnedHandle::from_raw_handle(read as RawHandle) };
    // SAFETY: same for the write end.
    let write = unsafe { OwnedHandle::from_raw_handle(write as RawHandle) };
    // The parent's read end must never be inherited by the child.
    // SAFETY: `read` is a valid handle and the flags value is valid.
    let ok = unsafe {
        windows_sys::Win32::Foundation::SetHandleInformation(
            read.as_raw_handle().cast::<c_void>(),
            HANDLE_FLAG_INHERIT,
            0,
        )
    };
    if ok == 0 {
        return Err(format!(
            "SetHandleInformation failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok((read, write))
}

fn open_nul_for_stdin() -> Result<OwnedHandle, String> {
    let attributes = windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<windows_sys::Win32::Security::SECURITY_ATTRIBUTES>())
            .unwrap_or(u32::MAX),
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 1,
    };
    let name = profile::to_wide("NUL");
    // SAFETY: `name` is a NUL-terminated UTF-16 device name, `attributes` is
    // valid and the returned handle is checked before ownership is taken.
    let raw = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            &raw const attributes,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return Err(format!(
            "cannot open NUL for child stdin: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: `raw` is a valid, uniquely owned file handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw as RawHandle) })
}

/// RAII wrapper around a `PROC_THREAD_ATTRIBUTE_LIST` buffer.
struct AttributeList {
    buffer: Vec<usize>,
    initialized: bool,
}

impl AttributeList {
    fn new(count: u32) -> Result<Self, String> {
        let mut size: usize = 0;
        // SAFETY: the documented way to query the required size is to pass a
        // null list; the call is expected to fail with ERROR_INSUFFICIENT_BUFFER.
        let _ = unsafe {
            InitializeProcThreadAttributeList(std::ptr::null_mut(), count, 0, &raw mut size)
        };
        if size == 0 {
            return Err("InitializeProcThreadAttributeList returned a zero size".to_owned());
        }
        let words = size.div_ceil(size_of::<usize>());
        let mut buffer = vec![0usize; words];
        // SAFETY: `buffer` is pointer-aligned and at least `size` bytes long;
        // the API initialises it as an attribute list.
        let ok = unsafe {
            InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), count, 0, &raw mut size)
        };
        if ok == 0 {
            return Err(format!(
                "InitializeProcThreadAttributeList failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self {
            buffer,
            initialized: true,
        })
    }

    fn raw(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buffer.as_mut_ptr().cast()
    }

    fn update(
        &mut self,
        attribute: usize,
        value: *const c_void,
        size: usize,
    ) -> Result<(), String> {
        // SAFETY: `self.buffer` is an initialised attribute list and the value
        // pointer/size describe a live local of the caller for the duration of
        // the list's use in CreateProcessW.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                self.buffer.as_mut_ptr().cast(),
                0,
                attribute,
                value,
                size,
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if ok == 0 {
            return Err(format!(
                "UpdateProcThreadAttribute failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: the list was initialised and is deleted exactly once.
            unsafe {
                DeleteProcThreadAttributeList(self.buffer.as_mut_ptr().cast());
            }
            self.initialized = false;
        }
    }
}

/// Quote one argument using the Windows C runtime parsing rules and append it
/// (plus a trailing space) to `out`.
fn append_argument(out: &mut Vec<u16>, arg: &OsStr) {
    let units: Vec<u16> = arg.encode_wide().collect();
    let needs_quotes =
        units.is_empty() || units.iter().any(|unit| matches!(*unit, 0x20 | 0x09 | 0x22));
    if !needs_quotes {
        out.extend_from_slice(&units);
        out.push(0x20);
        return;
    }
    out.push(b'"' as u16);
    let mut backslashes = 0usize;
    for unit in units {
        if unit == b'\\' as u16 {
            backslashes += 1;
        } else if unit == b'"' as u16 {
            for _ in 0..=backslashes {
                out.push(b'\\' as u16);
            }
            out.push(b'"' as u16);
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push(b'\\' as u16);
            }
            backslashes = 0;
            out.push(unit);
        }
    }
    for _ in 0..backslashes {
        out.push(b'\\' as u16);
    }
    out.push(b'"' as u16);
    out.push(0x20);
}

/// Build the NUL-terminated UTF-16 command line: program path first, then the
/// individual arguments with no shell interpretation.
fn build_command_line(program: &Path, args: &[OsString]) -> Vec<u16> {
    let mut line = Vec::new();
    append_argument(&mut line, program.as_os_str());
    for arg in args {
        append_argument(&mut line, arg.as_os_str());
    }
    if line.last() == Some(&(0x20)) {
        line.pop();
    }
    line.push(0);
    line
}

/// Build a sorted, double-NUL-terminated UTF-16 environment block.
fn build_environment_block(entries: &[(String, String)]) -> Vec<u16> {
    let mut sorted: Vec<&(String, String)> = entries.iter().collect();
    sorted.sort_by_key(|a| a.0.to_ascii_uppercase());
    let mut block: Vec<u16> = Vec::new();
    for (name, value) in sorted {
        if name.is_empty() || name.contains('=') {
            continue;
        }
        block.extend(name.encode_utf16());
        block.push(b'=' as u16);
        block.extend(value.encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

/// The deterministic `AppContainer` profile name for a plugin identity.
#[doc(hidden)]
#[must_use]
pub fn profile_name_for(identity: &str) -> String {
    profile::profile_name(identity)
}

/// Ensure the profile exists for `identity` and return its SID in string form.
#[doc(hidden)]
pub fn appcontainer_sid_for(identity: &str) -> Result<String, String> {
    let (_, sid) = profile::ensure_profile(identity)?;
    profile::sid_to_string(sid.as_ptr())
}

/// The capability SIDs `DeriveCapabilitySidsFromName` returns for `name`.
#[doc(hidden)]
pub fn capability_sids_for(name: &str) -> Result<Vec<String>, String> {
    let wide = profile::to_wide(name);
    let mut groups: *mut windows_sys::Win32::Security::PSID = std::ptr::null_mut();
    let mut group_count: u32 = 0;
    let mut capabilities: *mut windows_sys::Win32::Security::PSID = std::ptr::null_mut();
    let mut capability_count: u32 = 0;
    // SAFETY: `wide` is a NUL-terminated UTF-16 capability name and all out
    // pointers are valid; the API allocates both arrays.
    let ok = unsafe {
        windows_sys::Win32::Security::DeriveCapabilitySidsFromName(
            wide.as_ptr(),
            &raw mut groups,
            &raw mut group_count,
            &raw mut capabilities,
            &raw mut capability_count,
        )
    };
    if ok == 0 {
        return Err(format!(
            "DeriveCapabilitySidsFromName failed for {name}: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut result = Vec::new();
    let mut render_error: Option<String> = None;
    for index in 0..usize::try_from(capability_count).unwrap_or(0) {
        // SAFETY: index is within the array returned by the API.
        let sid = unsafe { *capabilities.add(index) };
        if !sid.is_null() && render_error.is_none() {
            // SAFETY: sid is a valid SID pointer for formatting only.
            match profile::sid_to_string(sid) {
                Ok(rendered) => result.push(rendered),
                Err(error) => render_error = Some(error),
            }
        }
    }
    // SAFETY: free the arrays and SIDs with their documented deallocator.
    unsafe {
        for index in 0..usize::try_from(capability_count).unwrap_or(0) {
            let sid = *capabilities.add(index);
            if !sid.is_null() {
                let _ = windows_sys::Win32::Foundation::LocalFree(sid.cast());
            }
        }
        if !capabilities.is_null() {
            let _ = windows_sys::Win32::Foundation::LocalFree(capabilities.cast());
        }
        if !groups.is_null() {
            for index in 0..usize::try_from(group_count).unwrap_or(0) {
                let sid = *groups.add(index);
                if !sid.is_null() {
                    let _ = windows_sys::Win32::Foundation::LocalFree(sid.cast());
                }
            }
            let _ = windows_sys::Win32::Foundation::LocalFree(groups.cast());
        }
    }
    if let Some(error) = render_error {
        return Err(error);
    }
    Ok(result)
}
