# Nova plugin sandbox

Nova search plugins are third-party Python code. Swarmio runs every plugin
process (`nova2.py`, `nova2dl.py`, the import check and test queries) inside an
OS-level sandbox. The implementation lives in `src/ffi/sandbox/`; the runner in
`src/search/nova.rs` chooses the platform backend and never constructs a shell
or a command string.

## Platform summary

| Platform | Backend | Status |
|---|---|---|
| Linux | Bubblewrap (`src/ffi/sandbox/linux.rs`) | Implemented, fail-closed |
| Windows | AppContainer + Job Object (`src/ffi/sandbox/windows*.rs`) | Implemented, fail-closed |
| macOS | none | Not implemented (plugins run unsandboxed) |

All Win32 `unsafe` code lives under `src/ffi/`; the crate keeps
`unsafe_code = "deny"` and the single `#![allow(unsafe_code)]` in
`src/ffi/mod.rs` (verified by `scripts/check_unsafe_boundary.py`).

## Linux Bubblewrap

Every plugin run is wrapped in `bwrap` with:

- a read-only root (`--ro-bind / /`),
- a private `/tmp` and an empty tmpfs over the user's real home directory,
- new PID, IPC, UTS and cgroup namespaces,
- all capabilities dropped (`--cap-drop ALL`),
- `--die-with-parent` and `--new-session`,
- writable binds only for the per-run work directory and the plugin home,
- a read-only re-bind of the Nova runtime and, when Python lives under the
  hidden home (pyenv/venv), its interpreter prefix.

The Nova runtime is staged into the disposable work directory so plugins that
write logs/icons next to their source file can do so without touching the
persistent runtime.

**Fail-closed.** If `bwrap` is missing or unusable (for example unprivileged
user namespaces are disabled), plugin execution is refused with a diagnostic
error. The only way to run plugins unsandboxed on Linux is the explicit,
user-controlled `SWARMIO_DISABLE_BWRAP_SANDBOX=1` environment variable, which
logs a warning. It is never enabled by default and there is no silent fallback.

## Windows AppContainer architecture

The Windows backend combines two independent mechanisms:

1. **AppContainer process isolation** (token-level restrictions + explicit
   ACLs) for filesystem and network access.
2. **Job Objects** for process-tree containment, process count and memory
   limits.

### AppContainer profile and SID

Each plugin has a deterministic, stable AppContainer identity derived from its
validated Nova engine name (or the literal `runtime` for runtime-wide Nova
commands):

```
Swarmio profile name: swarmio.nova.p.<20 hex chars of SHA-256("swarmio.nova.plugin.v1:" + identity)>
```

The name contains only lowercase ASCII letters, digits and `.`, is 33
characters long (under the 64-character Windows limit), and never includes raw
plugin text or path components. The profile carries the same `internetClient`
capability list as the process.

`CreateAppContainerProfile` creates the profile; when it already exists
(`HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)`) the SID is derived with
`DeriveAppContainerSidFromAppContainerName`. Any other failure refuses the
launch. Profile creation is serialised inside the process because concurrent
calls for the same name are not safe. SIDs are owned by an RAII wrapper that
calls `FreeSid`.

Different plugin identities produce different profile names and SIDs.

### Filesystem permission model

Windows AppContainer access checks combine the user's normal access check with
the AppContainer/capability SIDs, so the sandbox adds explicit DACL entries for
the plugin's AppContainer SID and relies on the existing user ACLs for the
other half. Only these grants are made:

| Resource | Access | Notes |
|---|---|---|
| Python executable, prefix, stdlib and `sys.path` entries | read/execute | resolved by probing the trusted interpreter; the real home directory, its ancestors and drive roots are rejected |
| Nova runtime/plugin sources | read/execute | staged into the per-run work directory, so the persistent runtime stays read-only |
| Per-plugin persistent home (`<data_dir>/search/plugin-home/<identity>`) | modify | separate directory per plugin identity |
| Per-run work directory | modify | freshly created, removed after the run |

No write access is ever granted to the Python installation. The implementation
never grants access to `Everyone`, never grants `ALL APPLICATION PACKAGES`
itself, and never touches the ACLs of the user's real home directory,
Swarmio's data/database files, download directories or sibling plugin homes.
New ACL entries are placed with `SetEntriesInAclW` / `SetNamedSecurityInfoW`
(additive, preserving existing entries) and applied recursively to existing
children, because Windows does not reliably propagate a new inheritable ACE to
files that already exist. If a required grant cannot be established, the
plugin is not launched.

Note that `ALL APPLICATION PACKAGES` entries that already exist on Windows
system locations (for example `C:\Windows\System32` and `C:\Program Files`)
remain visible to an AppContainer. This is Windows' normal security model, not
something the sandbox grants.

### Network capability model

The plugin process receives exactly one capability:

- `internetClient` (`DeriveCapabilitySidsFromName("internetClient")`).

It does **not** receive `privateNetworkClientServer`, `internetClientServer`,
`runFullTrust` or any device capability. Loopback exemptions and machine-wide
firewall rules are never added.

Windows AppContainer network isolation is not the same as Linux shared
networking: with `internetClient` the plugin can reach public internet
endpoints but cannot reach private/LAN hosts or the host loopback address
unless a capability or loopback exemption is granted (neither is). Outbound
traffic is still subject to the host machine's firewall; a firewall policy can
deny even a correctly granted capability.

### Process creation and handle inheritance

1. Ensure the profile/SID and derive the `internetClient` capability SID.
2. Prepare filesystem grants.
3. Create and configure the Job Object.
4. Build `STARTUPINFOEXW` with a `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`
   attribute and a `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` naming only the child's
   stdin (`NUL`), stdout pipe and stderr pipe.
5. Create the child with `CreateProcessW` using
   `CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT |
   CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW`, `bInheritHandles = TRUE` and
   the handle whitelist above. The command line is assembled from the
   executable and argument array with Windows CRT quoting rules (no shell).
6. Assign the suspended process to the Job Object and verify with
   `IsProcessInJob`.
7. Resume the primary thread, then begin the existing stdout/stderr capture.

Every other handle stays non-inheritable. If Process creation, job assignment
or thread resumption fails, the suspended process is terminated, the job is
terminated and all handles are closed; no uncontained process is left and
there is no unsandboxed retry.

### Environment

The child gets only a sanitized environment built from scratch:
`SystemRoot`, `windir`, `SystemDrive`, `PATH` (System32), `TEMP`/`TMP`
(per-run work directory), `USERPROFILE`/`HOME`/`APPDATA`/`LOCALAPPDATA`/
`XDG_DATA_HOME`/`XDG_CACHE_HOME` (per-plugin home), `LANG`, `LC_ALL`,
`TMPDIR`, `MALLOC_ARENA_MAX`. Swarmio's own environment (API keys, tokens,
database paths, proxy credentials) is never inherited.

### Job Object configuration

`CreateJobObjectW` + `SetInformationJobObject(JobObjectExtendedLimitInformation)`
with:

- `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`
- `JOB_OBJECT_LIMIT_ACTIVE_PROCESS` (32 processes per plugin)
- `JOB_OBJECT_LIMIT_PROCESS_MEMORY` and `JOB_OBJECT_LIMIT_JOB_MEMORY` set to the
  configured memory budget (2 GiB by default, the same constant as the Linux
  `RLIMIT_AS` budget)

`JOB_OBJECT_LIMIT_BREAKAWAY_OK` and
`JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK` are never set and
`CREATE_BREAKAWAY_FROM_JOB` is never used. If the parent process already runs
in a job that forbids nested jobs, `AssignProcessToJobObject` fails and the
launch fails closed. The job handle lives for the whole plugin run.

**Memory semantics.** Windows job memory limits bound *committed* memory,
whereas Linux `RLIMIT_AS` bounds virtual address space. They are not
equivalent: a plugin can reserve large ranges of address space without
committing them on Windows, while the Linux limit also caps reservations. Both
platforms use the same 2 GiB budget constant.

### Timeout, cancellation and cleanup

The existing per-run timeout and cancellation flag are unchanged. When either
fires, Swarmio calls `TerminateJobObject`, which kills the Python process and
every descendant (including `multiprocessing` workers), then waits for the
process handle and closes all handles. Dropping a live child also terminates
the job and closing the job handle triggers `KILL_ON_JOB_CLOSE`. The work
directory is removed after each run; the per-plugin home is preserved.

### Python `multiprocessing` named pipes

Windows requires named pipes created by an AppContainer process to use the
`\\.\pipe\LOCAL\` prefix (Windows expands `LOCAL` to the container's own pipe
namespace). Python's `multiprocessing.connection.arbitrary_address` still uses
bare `\\.\pipe\` names, which fail with `ERROR_ACCESS_DENIED` inside an
AppContainer. Before running Nova, Swarmio's runner prepends a small Python
prelude that rewrites those pipe names to `\\.\pipe\LOCAL\`. It does not change
plugin arguments, the Nova protocol, stdout/stderr handling or timeouts.

## Fail-closed behavior

The plugin is not started if any of these fail: profile creation/derivation,
capability SID derivation, filesystem ACL setup, Job Object creation or
configuration, `CreateProcessW`, job assignment, or thread resumption. The
sandbox has a deliberate failure-injection hook (used only by tests) covering
each step.

There is no unsandboxed fallback on Windows. On Linux the only override is the
explicit `SWARMIO_DISABLE_BWRAP_SANDBOX=1` opt-out described above.

## Platform requirements

- Windows 8 or newer (AppContainer support); nested Job Objects require
  Windows 8+.
- Windows 10 1709+ for AppContainer `LOCAL\` named pipes.
- A Python 3.13+ interpreter readable by the AppContainer SID. Python installed
  under the user's profile works because only the interpreter's prefix and
  import paths — never the whole home directory — are granted read/execute. A
  Python install whose DACL cannot be modified (for example Program Files
  without `ALL APPLICATION PACKAGES` read access) fails closed with a
  diagnostic.
- On Linux, a working `bubblewrap` binary and unprivileged user namespaces.

## Known limitations

- **Not equivalent to Linux namespaces.** AppContainer is not a mount, PID or
  IPC namespace implementation. There is no read-only root filesystem:
  filesystem restrictions are explicit ACLs plus Windows' default AppContainer
  restrictions. A plugin can read anything the AppContainer SID (or
  `ALL APPLICATION PACKAGES`) is allowed to read, including Windows system
  binaries and its own per-container storage under
  `%LOCALAPPDATA%\Packages\<profile>\AC`. It cannot read Swarmio's data
  directory, the user's real home files, protected fixtures or sibling plugin
  homes.
- **Network.** `internetClient` allows outbound public internet, not private
  LAN or loopback. Host firewall policy can still deny traffic. The sandbox
  does not claim an exact equivalent of Linux shared networking.
- **Named pipes and devices.** Inside an AppContainer, named pipes must use
  `\\.\pipe\LOCAL\`; plugin code that creates other pipes or opens `NUL`
  directly (`subprocess.DEVNULL`) may fail. Stdio for the plugin process itself
  is supplied through inherited anonymous pipes and a parent-opened `NUL`
  handle, so Nova's normal I/O works.
- **Memory limits** bound committed memory, not virtual address space.
- **macOS** has no sandbox backend; plugins run unsandboxed there.
- The Windows sandbox has no user-facing opt-out; plugins are always launched
  in an AppContainer.

## Diagnosing initialization failures

Sandbox failures surface as the operator-facing error string returned by
`nova::run_nova` / `run_python_code`:

- `CreateAppContainerProfile failed ... (HRESULT 0x...)` — profile service or
  permission problem; check the Windows Event Log and whether the identity was
  created by another user/session.
- `DeriveAppContainerSidFromAppContainerName failed` — existing profile is
  corrupt; delete the profile with `DeleteAppContainerProfile` (or
  `CheckNetIsolation`/`icacls` tooling) and retry.
- `cannot grant AppContainer access to <path> ... Win32 error 5` — the process
  cannot change that path's DACL (for example a Program Files Python install
  without `ALL APPLICATION PACKAGES` read access); install Python in a
  location the AppContainer can read or grant the AppContainer SID read/execute
  on the interpreter prefix.
- `AssignProcessToJobObject failed ...` — Swarmio is already inside a
  restrictive job (common under some CI runners); nested jobs are refused by
  policy and the plugin is not launched.
- `SetInformationJobObject failed` — invalid limit configuration.
- On Linux: `bubblewrap (bwrap) is required ...` — install `bubblewrap` /
  enable unprivileged user namespaces, or explicitly set
  `SWARMIO_DISABLE_BWRAP_SANDBOX=1` to accept unsandboxed execution.

Set `RUST_LOG=swarmio=debug` to see `tracing` messages from the runner.
