//! Unix process primitives for search plugin workers.

use std::process::Command;

/// Kill a process and every child it spawned (Nova uses `multiprocessing`,
/// which starts children in the same process group).
#[cfg(unix)]
pub fn kill_process_tree(pid: u32) {
    // SAFETY: `kill` with a negative pid signals the process group; the group
    // exists because the child was spawned with `process_group(0)`.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

/// Kill a process and every child it spawned on Windows.
#[cfg(windows)]
pub fn kill_process_tree(pid: u32) {
    // `multiprocessing` children survive TerminateProcess on the parent and
    // keep the stdout/stderr pipes open, so the reader threads would block
    // until the children finish on their own. `/T` kills the whole tree.
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = std::process::Command::new("taskkill");
    command
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    let _ = command.status();
}

#[cfg(not(any(unix, windows)))]
pub fn kill_process_tree(_pid: u32) {}

/// Apply the Linux virtual address-space cap to a plugin child process.
#[cfg(target_os = "linux")]
pub fn limit_memory(command: &mut Command, memory_bytes: Option<u64>) {
    use std::os::unix::process::CommandExt;
    if let Some(bytes) = memory_bytes {
        // SAFETY: only async-signal-safe `setrlimit` runs in the child.
        unsafe {
            command.pre_exec(move || {
                let limit = libc::rlimit {
                    rlim_cur: bytes as libc::rlim_t,
                    rlim_max: bytes as libc::rlim_t,
                };
                libc::setrlimit(libc::RLIMIT_AS, &raw const limit);
                Ok(())
            });
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn limit_memory(_command: &mut Command, _memory_bytes: Option<u64>) {}
