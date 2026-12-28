//! Platform-specific sandbox backends for untrusted Nova plugin processes.

#[cfg(target_os = "linux")]
pub mod linux;
