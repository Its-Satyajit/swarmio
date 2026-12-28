#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)] // test code uses unwrap/expect/panic for concise assertions
#![allow(
    missing_docs,
    clippy::too_many_lines,
    clippy::match_same_arms,
    clippy::needless_borrow,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::similar_names,
    clippy::items_after_statements,
    clippy::case_sensitive_file_extension_comparisons,
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::ignore_without_reason,
    clippy::many_single_char_names,
    clippy::needless_continue,
    clippy::float_cmp,
    clippy::redundant_clone,
    clippy::manual_let_else
)] // integration tests are diagnostic harnesses; console output and test-style shapes are intentional
use swarmio::torrent::TorrentSession;
use swarmio::torrent::session::SessionConfig;

#[test]
fn mpv_library_and_torrent_session_smoke() {
    let api = swarmio::mpv::Mpv::client_api_version();
    assert!(api > 0, "libmpv client API version must be positive");

    let tmp = tempfile::tempdir().unwrap();
    // Same offline session the other torrent tests use: no DHT, LSD or
    // trackers, so a running app instance cannot hold the socket first.
    let session =
        TorrentSession::new(&SessionConfig::local_test(tmp.path().to_path_buf(), None)).unwrap();
    session.block_on(session.session().stop());
}
