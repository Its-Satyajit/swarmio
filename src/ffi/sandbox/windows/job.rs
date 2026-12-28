//! Windows Job Object ownership for a sandboxed plugin process tree.
//!
//! The job is configured with:
//!
//! * `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` so closing the last job handle kills
//!   every process still in the job (the plugin and all descendants);
//! * `JOB_OBJECT_LIMIT_ACTIVE_PROCESS` to bound the process tree size;
//! * `JOB_OBJECT_LIMIT_PROCESS_MEMORY` and `JOB_OBJECT_LIMIT_JOB_MEMORY` to cap
//!   committed memory per process and across the whole tree.
//!
//! `JOB_OBJECT_LIMIT_BREAKAWAY_OK` and `JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK`
//! are never set, and `CREATE_BREAKAWAY_FROM_JOB` is never used, so a plugin
//! cannot leave its job. If the parent process already runs in a restrictive
//! job, assignment fails and the caller fails closed.

use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};

/// Owned Job Object handle.
pub struct JobObject {
    handle: OwnedHandle,
}

impl JobObject {
    /// Create a job object and apply the sandbox limits.
    pub fn create(memory_bytes: Option<u64>, max_processes: u32) -> Result<Self, String> {
        // SAFETY: no security attributes or name are needed for an unnamed job;
        // the returned handle is checked and then owned by `OwnedHandle`.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err(format!(
                "CreateJobObjectW failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        // SAFETY: `raw` is a valid, uniquely owned kernel handle just returned
        // by CreateJobObjectW.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw as RawHandle) };

        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let mut flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        if memory_bytes.is_some() {
            flags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_JOB_MEMORY;
        }
        limits.BasicLimitInformation.LimitFlags = flags;
        limits.BasicLimitInformation.ActiveProcessLimit = max_processes;
        if let Some(bytes) = memory_bytes {
            let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
            limits.ProcessMemoryLimit = bytes;
            limits.JobMemoryLimit = bytes;
        }
        // SAFETY: `handle` is a valid job handle and `limits` is a fully
        // initialised JOBOBJECT_EXTENDED_LIMIT_INFORMATION whose size is
        // passed to the API.
        let ok = unsafe {
            SetInformationJobObject(
                handle.as_raw_handle().cast::<c_void>(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast::<c_void>(),
                u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                    .unwrap_or(u32::MAX),
            )
        };
        if ok == 0 {
            return Err(format!(
                "SetInformationJobObject failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self { handle })
    }

    /// Assign a (suspended) process to this job and verify the assignment.
    pub fn assign(&self, process: &OwnedHandle) -> Result<(), String> {
        let job = self.handle.as_raw_handle().cast::<c_void>();
        let process_handle = process.as_raw_handle().cast::<c_void>();
        // SAFETY: both handles are valid and owned by the caller for the
        // duration of the call.
        let ok = unsafe { AssignProcessToJobObject(job, process_handle) };
        if ok == 0 {
            return Err(format!(
                "AssignProcessToJobObject failed: {} (the parent process may already be in a job \
                 that forbids nested jobs)",
                std::io::Error::last_os_error()
            ));
        }
        let mut in_job: i32 = 0;
        // SAFETY: `process_handle` and `job` are valid and `in_job` is a valid
        // out pointer.
        let ok = unsafe { IsProcessInJob(process_handle, job, &raw mut in_job) };
        if ok == 0 || in_job == 0 {
            return Err(format!(
                "process was not assigned to the plugin Job Object (IsProcessInJob: {})",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    /// Terminate every process in the job (the plugin and all descendants).
    pub fn terminate(&self) {
        // SAFETY: the handle is valid for the lifetime of `self`.
        unsafe {
            let _ = TerminateJobObject(self.handle.as_raw_handle().cast::<c_void>(), 1);
        }
    }
}

/// The limits currently configured on a job object (for sandbox tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobLimits {
    pub flags: u32,
    pub active_process_limit: u32,
    pub process_memory_limit: usize,
    pub job_memory_limit: usize,
}

impl JobObject {
    /// Read the job's extended limit information back from Windows.
    pub fn limits(&self) -> Result<JobLimits, String> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let size =
            u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap_or(u32::MAX);
        // SAFETY: the job handle is valid and `info` is a writable structure of
        // the size passed to the API.
        let ok = unsafe {
            QueryInformationJobObject(
                self.handle.as_raw_handle().cast::<c_void>(),
                JobObjectExtendedLimitInformation,
                (&raw mut info).cast::<c_void>(),
                size,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(format!(
                "QueryInformationJobObject failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(JobLimits {
            flags: info.BasicLimitInformation.LimitFlags,
            active_process_limit: info.BasicLimitInformation.ActiveProcessLimit,
            process_memory_limit: info.ProcessMemoryLimit,
            job_memory_limit: info.JobMemoryLimit,
        })
    }
}

impl Drop for JobObject {
    fn drop(&mut self) {
        // `KILL_ON_JOB_CLOSE` terminates any remaining process as soon as the
        // handle is closed. Explicitly terminate first so descendants start
        // dying before the handle's own close happens.
        self.terminate();
        // OwnedHandle closes the handle after this method returns.
    }
}
