//! Platform sandbox backends for untrusted Nova plugin processes.

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(windows)]
pub mod windows;

#[cfg(windows)]
pub use windows::{
    MAX_PROCESSES_PER_PLUGIN, SandboxChild, SandboxFailurePoint, SandboxRequest, spawn,
    spawn_with_failure_point,
};

/// Copy the Nova runtime and fetched plugin engines into the per-run working
/// directory so plugins that (incorrectly) write logs or icons next to their
/// own source file can do so inside the disposable workspace instead of
/// failing on a read-only runtime bind/directory. Changes never touch the
/// persistent runtime directory.
pub fn stage_runtime_dir(
    nova_dir: &std::path::Path,
    workdir: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    fn copy_tree(src: &std::path::Path, dst: &std::path::Path) -> Result<(), String> {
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
