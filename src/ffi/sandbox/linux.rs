//! Linux Bubblewrap sandbox for untrusted Nova plugin processes.
//!
//! The sandbox has a read-only root, a private `/tmp`, new PID/IPC/UTS/cgroup
//! namespaces, no capabilities, no access to the user's real home directory,
//! and writable binds only for the per-run workdir and the plugin home.
//! Network stays shared because search plugins fetch sites. When `bwrap` is
//! missing or refuses to start, or `SWARMIO_DISABLE_BWRAP_SANDBOX` is set,
//! the caller falls back to a plain process (the documented pre-sandbox
//! behaviour).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

static BWRAP: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Resolved `bwrap` path, probed once per process.
pub fn bwrap_path() -> Option<&'static Path> {
    BWRAP.get_or_init(probe).as_deref()
}

fn probe() -> Option<PathBuf> {
    if std::env::var_os("SWARMIO_DISABLE_BWRAP_SANDBOX").is_some() {
        return None;
    }
    let path = find_bwrap()?;
    let usable = Command::new(&path)
        .args([
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--unshare-pid",
            "--unshare-ipc",
            "--unshare-uts",
            "--unshare-cgroup-try",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
            "--",
            "/bin/true",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if usable {
        tracing::info!(path = %path.display(), "search plugins run under bubblewrap");
        Some(path)
    } else {
        tracing::warn!(
            path = %path.display(),
            "bubblewrap is unusable (unprivileged user namespaces disabled?); running plugin processes unsandboxed"
        );
        None
    }
}

fn find_bwrap() -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join("bwrap"))
        .find(|candidate| candidate.is_file())
}

/// Arguments placed before `--` and the Python program. `ro_paths` are paths
/// the plugin must be able to read (the Nova runtime, or a Python install
/// living under the hidden real home).
pub fn args(python: &Path, workdir: &Path, home: &Path, ro_paths: &[&Path]) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--proc",
        "/proc",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
        "--unshare-cgroup-try",
        "--die-with-parent",
        "--new-session",
        "--cap-drop",
        "ALL",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();

    // Private /tmp, then hide the user's real home behind an empty tmpfs.
    push_one(&mut args, "--tmpfs", Path::new("/tmp"));
    if let Some(real_home) = real_home_dir() {
        let hides = real_home.is_absolute() && real_home != Path::new("/") && real_home.is_dir();
        if hides {
            push_one(&mut args, "--tmpfs", &real_home);
        }
    }

    // Writable workspace and plugin home come after the tmpfs so binds
    // nested under /tmp or the real home stay visible.
    push_bind(&mut args, "--bind", workdir);
    push_bind(&mut args, "--bind", home);
    push_one(&mut args, "--chdir", workdir);

    // Runtime and interpreter stay readable even if they live under the
    // hidden home (e.g. a pyenv install).
    for path in ro_paths {
        if path.is_absolute() && path.exists() {
            push_bind(&mut args, "--ro-bind", path);
        }
    }
    if let Some(prefix) = python_readonly_prefix(python) {
        push_bind(&mut args, "--ro-bind", &prefix);
    }

    args
}

fn push_one(args: &mut Vec<OsString>, flag: &str, path: &Path) {
    args.push(OsString::from(flag));
    args.push(path.as_os_str().to_os_string());
}

/// `--bind` / `--ro-bind` take a source and a destination (the same path).
fn push_bind(args: &mut Vec<OsString>, flag: &str, path: &Path) {
    args.push(OsString::from(flag));
    args.push(path.as_os_str().to_os_string());
    args.push(path.as_os_str().to_os_string());
}

fn real_home_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    if home.is_empty() {
        None
    } else {
        Some(PathBuf::from(home))
    }
}

/// When the interpreter is installed below the real home (pyenv, venv), its
/// prefix must be re-bound read-only after the home is hidden.
fn python_readonly_prefix(python: &Path) -> Option<PathBuf> {
    let real_home = real_home_dir()?;
    let canonical = std::fs::canonicalize(python).ok()?;
    if !canonical.starts_with(&real_home) {
        return None;
    }
    // .../<prefix>/bin/python3 -> <prefix>
    let bin_dir = canonical.parent()?;
    if bin_dir.file_name().is_some_and(|name| name == "bin") {
        Some(bin_dir.parent().map(Path::to_path_buf)?)
    } else {
        Some(canonical)
    }
}

/// Wrap `python` in a Bubblewrap command when `bwrap` is available.
#[must_use]
pub fn sandboxed_command(
    python: &Path,
    workdir: &Path,
    home: &Path,
    ro_paths: &[&Path],
) -> Option<Command> {
    let bwrap = bwrap_path()?;
    let mut command = Command::new(bwrap);
    command.args(args(python, workdir, home, ro_paths));
    command.arg("--").arg(python);
    Some(command)
}

/// Copy the Nova runtime and fetched plugin engines into the per-run working
/// directory so plugins that (incorrectly) write logs or icons next to their
/// own source file can do so inside the disposable workspace instead of
/// failing with EROFS on the read-only sandbox bind. Changes never touch the
/// persistent runtime directory.
pub fn stage_runtime_dir(nova_dir: &Path, workdir: &Path) -> Result<PathBuf, String> {
    fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dst)
            .map_err(|e| format!("cannot create staged runtime {}: {e}", dst.display()))?;
        let entries = std::fs::read_dir(src)
            .map_err(|e| format!("cannot read runtime directory {}: {e}", src.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("cannot read runtime entry: {e}"))?;
            let source = entry.path();
            let target = dst.join(entry.file_name());
            let file_type = entry
                .file_type()
                .map_err(|e| format!("cannot stat runtime entry {}: {e}", source.display()))?;
            if file_type.is_dir() {
                copy_tree(&source, &target)?;
            } else if file_type.is_file() {
                std::fs::copy(&source, &target)
                    .map_err(|e| format!("cannot stage runtime file {}: {e}", source.display()))?;
            }
        }
        Ok(())
    }
    std::fs::create_dir_all(workdir)
        .map_err(|e| format!("cannot create working directory {}: {e}", workdir.display()))?;
    let staged = workdir.join("nova3");
    copy_tree(nova_dir, &staged)?;
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::{bwrap_path, stage_runtime_dir};
    use crate::search::nova::{Limits, Workspace, detect_python, run_python_code};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    fn python() -> Option<PathBuf> {
        detect_python().ok().map(|runtime| runtime.path)
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn bubblewrap_confines_plugin_filesystem_access() {
        let Some(python) = python() else { return };
        if bwrap_path().is_none() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("work");
        let home = tmp.path().join("plugin-home");
        std::fs::create_dir_all(&home).unwrap();
        let marker = format!("/tmp/swarmio-sandbox-probe-{}", std::process::id());
        let _ = std::fs::remove_file(&marker);
        let code = format!(
            "import os, pathlib; pathlib.Path('inside.txt').write_text('ok'); pathlib.Path(os.environ['HOME'], 'cache.txt').write_text('ok'); pathlib.Path({marker:?}).write_text('escaped'); print('inside', pathlib.Path('inside.txt').exists()); print('home', pathlib.Path(os.environ['HOME'], 'cache.txt').exists())"
        );
        let outcome = run_python_code(
            &python,
            &code,
            &[],
            Workspace {
                workdir: &work,
                home: &home,
            },
            &[],
            Limits::new(Duration::from_secs(15)),
            None,
        )
        .unwrap();
        assert!(outcome.success(), "stderr: {}", outcome.stderr);
        assert!(outcome.stdout.contains("inside True"));
        assert!(outcome.stdout.contains("home True"));
        assert!(work.join("inside.txt").exists());
        assert!(home.join("cache.txt").exists());
        assert!(
            !Path::new(&marker).exists(),
            "sandbox /tmp must not leak to the host filesystem"
        );

        // The user's real home is hidden behind an empty tmpfs.
        let real_home = std::env::var("HOME").unwrap_or_default();
        if !real_home.is_empty()
            && real_home != "/"
            && Path::new(&real_home).is_dir()
            && real_home != home.to_string_lossy()
        {
            let code = format!("import os; print('entries', len(os.listdir({real_home:?})))");
            let outcome = run_python_code(
                &python,
                &code,
                &[],
                Workspace {
                    workdir: &work,
                    home: &home,
                },
                &[],
                Limits::new(Duration::from_secs(15)),
                None,
            )
            .unwrap();
            assert!(outcome.success(), "stderr: {}", outcome.stderr);
            assert!(
                outcome.stdout.contains("entries 0"),
                "real home must be empty inside the sandbox: {}",
                outcome.stdout
            );
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn staged_runtime_is_writable_and_leaves_source_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("nova3");
        std::fs::create_dir_all(source.join("engines")).unwrap();
        std::fs::write(source.join("nova2.py"), b"print('runtime')").unwrap();
        std::fs::write(source.join("engines/engine.py"), b"print('engine')").unwrap();
        let workdir = tmp.path().join("work");
        let staged = stage_runtime_dir(&source, &workdir).unwrap();
        assert_eq!(
            std::fs::read_to_string(staged.join("nova2.py")).unwrap(),
            "print('runtime')"
        );
        std::fs::write(staged.join("engines/engine.log"), b"log").unwrap();
        assert!(!source.join("engines/engine.log").exists());
    }
}
