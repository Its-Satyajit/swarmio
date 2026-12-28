#![allow(
    missing_docs,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::doc_markdown,
    clippy::items_after_statements,
    clippy::cast_possible_truncation,
    clippy::used_underscore_binding,
    clippy::needless_raw_string_hashes
)] // same lint posture as the other integration test harnesses
#![cfg(windows)]
//! Windows `AppContainer` + Job Object sandbox security tests.
//!
//! These tests compile `src/ffi/sandbox/windows/probe_helper.rs` into a small
//! dependency-free helper executable and run it inside the real production
//! sandbox launcher. The helper reports the `AppContainer` token facts Windows
//! actually granted and performs filesystem / process-tree actions from a list.

use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use swarmio::ffi::sandbox::windows::{
    SandboxChild, SandboxFailurePoint, SandboxRequest, appcontainer_sid_for, capability_sids_for,
    profile_name_for, spawn, spawn_with_failure_point,
};

const PROBE_SOURCE: &str = include_str!("../src/ffi/sandbox/windows/probe_helper.rs");
const INTERNET_CLIENT: &str = "internetClient";
const PRIVATE_NETWORK: &str = "privateNetworkClientServer";
const INTERNET_CLIENT_SERVER: &str = "internetClientServer";

struct ProbeProgram {
    _dir: tempfile::TempDir,
    root: PathBuf,
    exe: PathBuf,
    readable_file: PathBuf,
}

fn probe() -> &'static ProbeProgram {
    static PROBE: OnceLock<ProbeProgram> = OnceLock::new();
    PROBE.get_or_init(|| {
        let dir = tempfile::tempdir().expect("tempdir for probe");
        let root = dir.path().join("runtime");
        fs::create_dir_all(&root).expect("runtime dir");
        let source = root.join("probe.rs");
        fs::write(&source, PROBE_SOURCE).expect("write probe source");
        let exe = root.join("probe.exe");
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
        let output = Command::new(&rustc)
            .arg("--edition")
            .arg("2024")
            .arg("-O")
            .arg("-o")
            .arg(&exe)
            .arg(&source)
            .output()
            .expect("run rustc for probe helper");
        assert!(
            output.status.success(),
            "probe helper failed to compile:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let readable_file = root.join("runtime-data.txt");
        fs::write(&readable_file, b"readable runtime data").expect("write runtime fixture");
        ProbeProgram {
            _dir: dir,
            root,
            exe,
            readable_file,
        }
    })
}

fn probe_env(workdir: &Path, home: &Path) -> Vec<(String, String)> {
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
    let system32 = Path::new(&system_root).join("System32");
    vec![
        ("SystemRoot".to_owned(), system_root.clone()),
        ("windir".to_owned(), system_root),
        ("SystemDrive".to_owned(), "C:".to_owned()),
        ("PATH".to_owned(), system32.to_string_lossy().into_owned()),
        ("TEMP".to_owned(), workdir.to_string_lossy().into_owned()),
        ("TMP".to_owned(), workdir.to_string_lossy().into_owned()),
        (
            "USERPROFILE".to_owned(),
            home.to_string_lossy().into_owned(),
        ),
        ("HOME".to_owned(), home.to_string_lossy().into_owned()),
        (
            "XDG_DATA_HOME".to_owned(),
            home.join(".local/share").to_string_lossy().into_owned(),
        ),
        (
            "XDG_CACHE_HOME".to_owned(),
            home.join(".cache").to_string_lossy().into_owned(),
        ),
        ("TMPDIR".to_owned(), workdir.to_string_lossy().into_owned()),
        ("LANG".to_owned(), "C.UTF-8".to_owned()),
        ("LC_ALL".to_owned(), "C.UTF-8".to_owned()),
        ("MALLOC_ARENA_MAX".to_owned(), "2".to_owned()),
        (
            "APPDATA".to_owned(),
            home.join("AppData")
                .join("Roaming")
                .to_string_lossy()
                .into_owned(),
        ),
        (
            "LOCALAPPDATA".to_owned(),
            home.join("AppData")
                .join("Local")
                .to_string_lossy()
                .into_owned(),
        ),
    ]
}

struct RunDirs {
    tmp: tempfile::TempDir,
    workdir: PathBuf,
    home: PathBuf,
}

fn run_dirs() -> RunDirs {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().to_path_buf();
    let workdir = root.join("work");
    let home = root.join("home");
    fs::create_dir_all(&workdir).expect("workdir");
    fs::create_dir_all(&home).expect("home");
    RunDirs { tmp, workdir, home }
}

fn spawn_probe(
    identity: &str,
    dirs: &RunDirs,
    actions: &[String],
    memory_bytes: Option<u64>,
    max_processes: u32,
) -> Result<SandboxChild, String> {
    fs::write(
        dirs.workdir.join("swarmio_probe_actions.txt"),
        actions.join("\n"),
    )
    .expect("write probe actions");
    let env = probe_env(&dirs.workdir, &dirs.home);
    let readable = vec![probe().root.clone()];
    let request = SandboxRequest {
        program: &probe().exe,
        args: &[],
        env: &env,
        workdir: &dirs.workdir,
        plugin_identity: identity,
        home: &dirs.home,
        readable_paths: &readable,
        memory_bytes,
        max_processes,
    };
    spawn(&request)
}

fn wait_collect(mut child: SandboxChild, timeout: Duration) -> (Option<i32>, String, String) {
    let mut stdout = child.take_stdout().expect("stdout pipe");
    let mut stderr = child.take_stderr().expect("stderr pipe");
    let stdout_thread = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let started = Instant::now();
    let mut status = None;
    loop {
        match child.try_wait() {
            Ok(Some(code)) => {
                status = Some(code);
                break;
            }
            Ok(None) => {}
            Err(_) => break,
        }
        if started.elapsed() >= timeout {
            child.terminate_tree();
            status = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();
    (status, stdout, stderr)
}

fn run_probe(
    identity: &str,
    dirs: &RunDirs,
    actions: &[String],
    memory_bytes: Option<u64>,
    max_processes: u32,
) -> (Option<i32>, String, String) {
    let child = spawn_probe(identity, dirs, actions, memory_bytes, max_processes)
        .unwrap_or_else(|error| panic!("sandbox spawn failed: {error}"));
    wait_collect(child, Duration::from_secs(30))
}

fn action_result<'a>(stdout: &'a str, verb: &str, argument: &str) -> &'a str {
    for line in stdout.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 4 && parts[0] == "action" && parts[1] == verb && parts[2] == argument {
            return parts[3];
        }
    }
    panic!("no result for action {verb} {argument} in output:\n{stdout}");
}

fn output_value<'a>(stdout: &'a str, key: &str) -> Option<&'a str> {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
}

#[test]
fn probe_is_a_real_appcontainer_with_only_internet_client() {
    let dirs = run_dirs();
    let (code, stdout, stderr) = run_probe(
        "probe-identity-one",
        &dirs,
        &["sleep|1".to_owned()],
        None,
        16,
    );
    assert_eq!(code, Some(0), "stderr: {stderr}\nstdout: {stdout}");
    assert_eq!(output_value(&stdout, "is_app_container"), Some("true"));

    let sid = output_value(&stdout, "app_container_sid").expect("app container SID");
    let expected = appcontainer_sid_for("probe-identity-one").expect("expected sid");
    assert_eq!(
        sid, expected,
        "child AppContainer SID must match the profile"
    );
    let other = appcontainer_sid_for("probe-identity-two").expect("other sid");
    assert_ne!(sid, other, "different plugins must get different SIDs");
    assert_ne!(
        profile_name_for("probe-identity-one"),
        profile_name_for("probe-identity-two")
    );

    let internet = capability_sids_for(INTERNET_CLIENT)
        .expect("internetClient SID")
        .remove(0);
    let private = capability_sids_for(PRIVATE_NETWORK)
        .expect("privateNetworkClientServer SID")
        .remove(0);
    let server = capability_sids_for(INTERNET_CLIENT_SERVER)
        .expect("internetClientServer SID")
        .remove(0);
    let capabilities: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("capability="))
        .collect();
    assert!(
        capabilities.iter().any(|cap| *cap == internet),
        "internetClient capability missing: {capabilities:?}"
    );
    assert!(
        !capabilities.iter().any(|cap| *cap == private),
        "privateNetworkClientServer must not be granted: {capabilities:?}"
    );
    assert!(
        !capabilities.iter().any(|cap| *cap == server),
        "internetClientServer must not be granted: {capabilities:?}"
    );
}

#[test]
fn filesystem_access_is_limited_to_granted_paths() {
    let probe = probe();
    let dirs = run_dirs();
    let protected_dir = dirs.tmp.path().join("protected");
    fs::create_dir_all(&protected_dir).unwrap();
    let protected_db = protected_dir.join("library.sqlite3");
    fs::write(&protected_db, b"secret swarmio database").unwrap();
    let protected_user = protected_dir.join("user-secret.txt");
    fs::write(&protected_user, b"secret user data").unwrap();
    let other_home = dirs.tmp.path().join("other-plugin-home");
    fs::create_dir_all(&other_home).unwrap();
    let other_secret = other_home.join("cache.txt");
    fs::write(&other_secret, b"other plugin data").unwrap();

    let home_write = dirs.home.join("plugin-cache.txt");
    let work_write = dirs.workdir.join("work-output.txt");
    let runtime_write = probe.readable_file.clone();
    let actions = vec![
        format!("read|{}", probe.readable_file.display()),
        format!("write|{}", runtime_write.display()),
        format!("read|{}", protected_db.display()),
        format!("write|{}", protected_db.display()),
        format!("read|{}", protected_user.display()),
        format!("read|{}", other_secret.display()),
        format!("write|{}", other_secret.display()),
        format!("list|{}", other_home.display()),
        format!("write|{}", home_write.display()),
        format!("write|{}", work_write.display()),
    ];
    let (code, stdout, stderr) = run_probe("probe-filesystem", &dirs, &actions, None, 16);
    assert_eq!(code, Some(0), "stderr: {stderr}\nstdout: {stdout}");

    assert!(
        action_result(&stdout, "read", &probe.readable_file.to_string_lossy()).starts_with("ok"),
        "granted runtime file must be readable"
    );
    assert!(
        action_result(&stdout, "write", &runtime_write.to_string_lossy()).starts_with("err"),
        "read-only runtime must not be writable"
    );
    assert!(
        action_result(&stdout, "read", &protected_db.to_string_lossy()).starts_with("err"),
        "protected Swarmio database must not be readable"
    );
    assert!(
        action_result(&stdout, "write", &protected_db.to_string_lossy()).starts_with("err"),
        "protected Swarmio database must not be writable"
    );
    assert!(
        action_result(&stdout, "read", &protected_user.to_string_lossy()).starts_with("err"),
        "protected user-home file must not be readable"
    );
    assert!(
        action_result(&stdout, "read", &other_secret.to_string_lossy()).starts_with("err"),
        "another plugin's home must not be readable"
    );
    assert!(
        action_result(&stdout, "write", &other_secret.to_string_lossy()).starts_with("err"),
        "another plugin's home must not be writable"
    );
    assert!(
        action_result(&stdout, "list", &other_home.to_string_lossy()).starts_with("err"),
        "another plugin's home must not be listable"
    );
    assert!(
        action_result(&stdout, "write", &home_write.to_string_lossy()).starts_with("ok"),
        "plugin home must be writable"
    );
    assert!(
        action_result(&stdout, "write", &work_write.to_string_lossy()).starts_with("ok"),
        "per-run workdir must be writable"
    );
    assert!(home_write.exists(), "plugin home write must land on disk");
    assert!(work_write.exists(), "workdir write must land on disk");

    // The same plugin identity retains its persistent home across runs.
    let persistent = dirs.home.join("persisted.txt");
    fs::write(&persistent, b"kept").unwrap();
    let read_actions = vec![format!("read|{}", persistent.display())];
    let (code, stdout, stderr) = run_probe("probe-filesystem", &dirs, &read_actions, None, 16);
    assert_eq!(code, Some(0), "stderr: {stderr}");
    assert!(
        action_result(&stdout, "read", &persistent.to_string_lossy()).starts_with("ok"),
        "the same plugin must keep access to its persistent home"
    );
}

#[test]
fn job_object_limits_are_configured() {
    let dirs = run_dirs();
    let bytes = 96 * 1024 * 1024;
    let child = spawn_probe(
        "probe-job-limits",
        &dirs,
        &["sleep|5000".to_owned()],
        Some(bytes),
        5,
    )
    .expect("spawn for job limit test");
    let limits = child.job_limits().expect("query job limits");
    const KILL_ON_JOB_CLOSE: u32 = 0x2000;
    const ACTIVE_PROCESS: u32 = 0x0008;
    const PROCESS_MEMORY: u32 = 0x0100;
    const JOB_MEMORY: u32 = 0x0200;
    const BREAKAWAY_OK: u32 = 0x0800;
    const SILENT_BREAKAWAY_OK: u32 = 0x1000;
    assert_ne!(limits.flags & KILL_ON_JOB_CLOSE, 0, "kill-on-close missing");
    assert_ne!(
        limits.flags & ACTIVE_PROCESS,
        0,
        "active-process limit missing"
    );
    assert_ne!(
        limits.flags & PROCESS_MEMORY,
        0,
        "process memory limit missing"
    );
    assert_ne!(limits.flags & JOB_MEMORY, 0, "job memory limit missing");
    assert_eq!(
        limits.flags & BREAKAWAY_OK,
        0,
        "breakaway must not be allowed"
    );
    assert_eq!(
        limits.flags & SILENT_BREAKAWAY_OK,
        0,
        "silent breakaway must not be allowed"
    );
    assert_eq!(limits.active_process_limit, 5);
    assert_eq!(limits.process_memory_limit, usize::try_from(bytes).unwrap());
    assert_eq!(limits.job_memory_limit, usize::try_from(bytes).unwrap());
    child.terminate_tree();
    let (_code, stdout, _stderr) = wait_collect(child, Duration::from_secs(10));
    assert!(
        !stdout.contains("done=1"),
        "the sleeping process should have been terminated by the job"
    );
}

#[test]
fn dropping_the_sandbox_kills_the_whole_process_tree() {
    let dirs = run_dirs();
    let heartbeat = dirs.workdir.join("heartbeat.txt");
    let actions = vec![
        format!("spawn_heartbeat|{}", heartbeat.display()),
        "sleep|30000".to_owned(),
    ];
    let child = spawn_probe("probe-tree", &dirs, &actions, None, 16).expect("spawn tree probe");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut first = String::new();
    while Instant::now() < deadline {
        if let Ok(text) = fs::read_to_string(&heartbeat)
            && !text.is_empty()
        {
            first = text;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!first.is_empty(), "grandchild heartbeat never started");
    std::thread::sleep(Duration::from_millis(120));
    drop(child);
    std::thread::sleep(Duration::from_millis(300));
    let after_one = fs::read_to_string(&heartbeat).unwrap_or_default();
    std::thread::sleep(Duration::from_millis(250));
    let after_two = fs::read_to_string(&heartbeat).unwrap_or_default();
    assert_eq!(
        after_one, after_two,
        "descendant process kept writing after the job was closed"
    );
    assert_ne!(after_two, "");
}

#[test]
fn process_count_limit_is_enforced() {
    let dirs = run_dirs();
    let (code, stdout, stderr) = run_probe(
        "probe-process-limit",
        &dirs,
        &["spawn_many|8".to_owned()],
        None,
        4,
    );
    assert_eq!(code, Some(0), "stderr: {stderr}\nstdout: {stdout}");
    let result = action_result(&stdout, "spawn_many", "8");
    let spawned: usize = result
        .strip_prefix("spawned=")
        .expect("spawned count")
        .parse()
        .unwrap();
    assert!(
        spawned < 8,
        "active process limit of 4 was not enforced (spawned {spawned})"
    );
    assert!(spawned >= 1, "at least one child should have been allowed");
}

#[test]
fn memory_limit_is_enforced() {
    let dirs = run_dirs();
    let limit = 64 * 1024 * 1024;
    let (code, stdout, stderr) = run_probe(
        "probe-memory-limit",
        &dirs,
        &["alloc|256".to_owned()],
        Some(limit),
        16,
    );
    assert!(
        !stdout.contains("alloc\t256\tok"),
        "256 MiB allocation must fail under a 64 MiB job limit (code {code:?}): {stdout}\n{stderr}"
    );
    assert!(
        stdout.contains("alloc=denied") || code != Some(0),
        "expected allocation failure: {stdout}\n{stderr}"
    );
}

#[test]
fn every_initialization_failure_refuses_to_launch() {
    let points = [
        SandboxFailurePoint::Profile,
        SandboxFailurePoint::Sid,
        SandboxFailurePoint::Capability,
        SandboxFailurePoint::Acl,
        SandboxFailurePoint::JobCreate,
        SandboxFailurePoint::JobConfigure,
        SandboxFailurePoint::ProcessCreate,
        SandboxFailurePoint::JobAssign,
        SandboxFailurePoint::ThreadResume,
    ];
    for point in points {
        let dirs = run_dirs();
        let marker = dirs.workdir.join("marker.txt");
        fs::write(
            dirs.workdir.join("swarmio_probe_actions.txt"),
            format!("write|{}", marker.display()),
        )
        .unwrap();
        let env = probe_env(&dirs.workdir, &dirs.home);
        let readable = vec![probe().root.clone()];
        let request = SandboxRequest {
            program: &probe().exe,
            args: &[],
            env: &env,
            workdir: &dirs.workdir,
            plugin_identity: "probe-failure",
            home: &dirs.home,
            readable_paths: &readable,
            memory_bytes: None,
            max_processes: 16,
        };
        let result = spawn_with_failure_point(&request, point);
        assert!(result.is_err(), "{point:?} must fail closed");
        let error = result.err().unwrap();
        assert!(
            error.contains("injected failure"),
            "unexpected error for {point:?}: {error}"
        );
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            !marker.exists(),
            "{point:?} launched a process that executed plugin instructions"
        );
    }
}

#[test]
fn python_runtime_is_readable_immutable_and_home_is_writable() {
    use swarmio::search::nova::{self, Limits, Workspace};

    let runtime = nova::detect_python().expect("tests require Python 3.13+ on Windows");
    let dirs = run_dirs();
    let protected = dirs.tmp.path().join("swarmio-secret.txt");
    fs::write(&protected, b"secret").unwrap();
    let code = r"import os, sys, pathlib
prefix = sys.prefix
print('read_prefix', os.path.isdir(prefix))
denied = False
try:
    target = pathlib.Path(prefix, 'swarmio_sandbox_probe.tmp')
    target.write_text('x')
    target.unlink()
except OSError:
    denied = True
print('denied_write', denied)
home = os.environ['HOME']
pathlib.Path(home, 'python-home.txt').write_text('ok')
print('home_ok', pathlib.Path(home, 'python-home.txt').exists())
blocked = False
try:
    open(sys.argv[1], 'rb').read()
except OSError:
    blocked = True
print('denied_read', blocked)
";
    let args = vec![protected.to_string_lossy().into_owned()];
    let outcome = nova::run_python_code(
        &runtime.path,
        code,
        &args,
        Workspace {
            workdir: &dirs.workdir,
            home: &dirs.home,
            identity: "probe-python",
        },
        &[],
        Limits::new(Duration::from_secs(30)),
        None,
    )
    .expect("python sandbox run");
    assert!(
        outcome.success(),
        "exit {:?}\nstdout: {}\nstderr: {}",
        outcome.exit_code,
        outcome.stdout,
        outcome.stderr
    );
    assert!(outcome.stdout.contains("read_prefix True"));
    assert!(outcome.stdout.contains("denied_write True"));
    assert!(outcome.stdout.contains("home_ok True"));
    assert!(outcome.stdout.contains("denied_read True"));
    assert!(dirs.home.join("python-home.txt").exists());
}

#[test]
#[ignore = "requires outbound internet access"]
fn outbound_internet_is_reachable_with_internet_client() {
    let dirs = run_dirs();
    let (code, stdout, stderr) = run_probe(
        "probe-network",
        &dirs,
        &["tcp|example.com:80".to_owned()],
        None,
        16,
    );
    assert_eq!(code, Some(0), "stderr: {stderr}\nstdout: {stdout}");
    assert!(
        action_result(&stdout, "tcp", "example.com:80").starts_with("ok"),
        "outbound internet connection failed: {stdout}\n{stderr}"
    );
}
