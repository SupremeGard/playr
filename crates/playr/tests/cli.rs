//! End-to-end tests against the compiled binary.
//!
//! yt-dlp and the player are replaced by tiny shell scripts, so these tests
//! exercise the real process plumbing (exit codes, stdout, stderr, env
//! overrides) without touching the network.
//!
//! Area modules: `classify` (surface, magnet and title
//! classification), `play` (direct play and pipe-to-mpv),
//! `find` (listing/ranking), `download` (`--download` and
//! `--list-formats`), `serve` (`--serve`), `history`
//! (`history`/`--next`/`--continue` and remembered prefs),
//! `setup_doctor` (`setup`/`doctor`), `moderation` (fail-closed
//! refusals), `library` (local-first matching), and `common`
//! (the shared fake-binary/loopback harness). All modules form
//! one integration-test binary, so each test keeps its exact
//! function name under its area module (`<area>::<name>` in
//! libtest output) and process-global env handling is unchanged
//! from the pre-split suite.

#[path = "cli/classify.rs"]
mod classify;
#[path = "cli/common.rs"]
mod common;
#[path = "cli/download.rs"]
mod download;
#[path = "cli/find.rs"]
mod find;
#[path = "cli/history.rs"]
mod history;
#[path = "cli/library.rs"]
mod library;
#[path = "cli/moderation.rs"]
mod moderation;
#[path = "cli/play.rs"]
mod play;
#[path = "cli/serve.rs"]
mod serve;
#[path = "cli/setup_doctor.rs"]
mod setup_doctor;
