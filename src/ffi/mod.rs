//! Native FFI boundary for Swarmio.
//!
//! All application-level `unsafe` Rust lives in this module tree: the
//! dynamic libmpv loader and its safe `Mpv` wrapper, the libmpv custom stream
//! protocol callbacks, the X11/software render surfaces, the Unix process
//! primitives used to reap plugin process groups and cap memory, and the
//! Windows `AppContainer` + Job Object plugin sandbox. Everything outside `ffi`
//! uses the safe wrapper APIs exposed here.
#![allow(unsafe_code)] // SAFETY: this is the single FFI boundary; each unsafe block inside documents its own invariants.

pub mod backend;
pub(crate) mod libmpv;
pub mod platform;
pub mod process;
pub mod sandbox;
pub mod stream_protocol;
