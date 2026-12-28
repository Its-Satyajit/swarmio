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
///
/// The limit bounds an untrusted search plugin's memory use (defence in depth
/// alongside the bubblewrap sandbox), so failing to apply it fails the spawn
/// instead of launching an unrestricted plugin.
///
/// # Safety of the `pre_exec` closure
///
/// `std::os::unix::process::CommandExt::pre_exec` runs the closure in the
/// forked child between `fork(2)` and `exec(2)`. Its contract requires only
/// async-signal-safe operations: at `fork` time another thread may hold
/// malloc or stdio locks, so the closure must not allocate, lock, log, or
/// unwind, and must not call functions that do.
///
/// POSIX does **not** guarantee `setrlimit` (or raw syscalls) to be
/// async-signal-safe; this is a Linux-specific syscall assumption, not a
/// portable POSIX guarantee.
///
/// The closure issues the Linux `prlimit64(2)` syscall directly through
/// `libc::syscall` with `libc::SYS_prlimit64`, passing `pid = 0` (the current
/// process), `resource = RLIMIT_AS`, a stack-local `libc::rlimit64` as the
/// new limit, and a null old-limit pointer. Both supported Linux
/// architectures (x86_64 and aarch64, and any other Linux architecture where
/// the `libc` crate defines `SYS_prlimit64` and `rlimit64`) use the libc
/// crate's architecture-correct syscall number and the shared `rlimit64`
/// layout (two 64-bit fields). This deliberately avoids `libc::setrlimit`:
/// musl's `setrlimit` can fall back to `__synccall` thread coordination on
/// `ENOSYS`, which is not safe after `fork`. `libc::syscall` on glibc/musl is
/// a direct syscall wrapper with no allocation, locking, or thread
/// coordination; `last_os_error()` only reads the thread-local `errno` into a
/// raw OS error.
///
/// Any failure (including `ENOSYS`) returns an error from `pre_exec`, making
/// the spawn fail closed. There is no `setrlimit` fallback. Other targets
/// install no `pre_exec` hook at all.
#[cfg(target_os = "linux")]
pub fn limit_memory(command: &mut Command, memory_bytes: Option<u64>) {
    use std::os::unix::process::CommandExt;
    if let Some(bytes) = memory_bytes {
        // SAFETY: runs in the single-threaded forked child before `exec`.
        // The closure only reads the captured `Copy` value, builds a
        // stack-local `rlimit64`, and invokes the `prlimit64` kernel syscall
        // through libc's direct syscall wrapper. It does not allocate, lock,
        // log, coordinate threads, or fall back to libc `setrlimit`.
        unsafe {
            command.pre_exec(move || {
                let limit = libc::rlimit64 {
                    rlim_cur: bytes as libc::rlim64_t,
                    rlim_max: bytes as libc::rlim64_t,
                };
                let rc = libc::syscall(
                    libc::SYS_prlimit64 as libc::c_long,
                    0 as libc::c_long,
                    libc::RLIMIT_AS as libc::c_long,
                    &raw const limit,
                    std::ptr::null::<libc::rlimit64>(),
                );
                if rc != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn limit_memory(_command: &mut Command, _memory_bytes: Option<u64>) {}
