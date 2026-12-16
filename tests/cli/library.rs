//! Local-library tests: a local file match plays before any
//! catalog search is attempted.

use super::common::{logging_player, playr};
use predicates::prelude::*;
use std::fs;

#[test]
fn library_plays_a_local_file_before_searching() {
    let dir = tempfile::tempdir().expect("tempdir");
    let library = dir.path().join("Videos");
    fs::create_dir_all(&library).expect("create library");
    let film = library.join("DC League of Super-Pets (2022).mkv");
    fs::write(&film, b"x").expect("write film");

    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .env("PLAYR_LIBRARY", &library)
        .arg("--player")
        .arg(&player)
        .arg("DC League of Super-Pets")
        .assert()
        .success()
        .stderr(predicate::str::contains("(library)"));

    let logged = fs::read_to_string(log).expect("player log");
    assert!(
        logged.contains("DC League of Super-Pets (2022).mkv"),
        "expected the local file, got: {logged}"
    );
}
