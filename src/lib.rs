#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented
    )
)]
// Test code uses unwrap/expect/panic freely for concise assertions.
#![allow(
    missing_docs, // application crate; user-facing docs live in docs/
    clippy::missing_errors_doc, // error contracts are documented in docs/
    clippy::too_many_lines, // UI render/setup functions are long by nature
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    clippy::cast_ptr_alignment, // media/render math and FFI pixel layouts
    clippy::assigning_clones,
    clippy::unused_self,
    clippy::match_same_arms,
    clippy::format_push_string,
    clippy::similar_names,
    clippy::struct_excessive_bools,
    clippy::case_sensitive_file_extension_comparisons,
    clippy::items_after_statements,
    clippy::unnecessary_wraps,
    clippy::missing_panics_doc,
    clippy::float_cmp,
    clippy::fn_params_excessive_bools,
    clippy::unnecessary_debug_formatting,
    clippy::naive_bytecount,
    clippy::map_unwrap_or,
    clippy::format_collect,
    clippy::implicit_hasher,
    clippy::nonminimal_bool,
    clippy::assertions_on_constants,
    clippy::redundant_locals,
    clippy::needless_borrow
)]
pub mod app;
pub mod assets;
pub mod backup;
pub mod coordinator;
pub mod core;
pub mod debug;
pub mod ffi;
pub mod github;
pub mod library;
pub mod logging;
pub mod media;
pub mod perf;
pub mod persistence;
pub mod playback;
pub mod search;
pub mod streaming;
pub mod torrent;
pub mod ui;
pub mod updater;

/// Backwards-compatible re-export of the libmpv wrapper.
pub mod mpv {
    pub use crate::ffi::backend::Mpv;
}
