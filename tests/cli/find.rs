//! `find` listing and ranking tests: list/JSON output, quality
//! caps, `--pick` errors, torrent fallthrough, Knaben and episode
//! listings, and the find-list snapshot. `find_plays_*` plays live
//! in `play`; history-driven `find_*` tests live in `history`.

use super::common::{
    SINTEL_FILES, TVMAZE_EPISODES, TVMAZE_SHOW, TWO_MATCHES, X1337_DETAIL, X1337_LISTING, YTS_DEAD,
    YTS_EMPTY, YTS_SINTEL, assert_cli_snapshot, fake_catalog, fake_search_server, fixture_server,
    knaben_server, logging_player, playr, stdout_of,
};
use predicates::prelude::*;
use std::fs;

#[test]
fn find_lists_matches_best_first() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1. Sintel (2010)"))
        .stdout(predicate::str::contains("2. Sintel Trailer"));
}

#[test]
fn find_json_emits_structured_matches() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .args(["find", "Sintel", "--list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"query\":\"Sintel\""))
        .stdout(predicate::str::contains("\"index\":1"))
        .stdout(predicate::str::contains("\"source\":\"archive\""))
        .stdout(predicate::str::contains("\"engine\":\"Archive\""))
        .stdout(predicate::str::contains("\"identifier\":\"sintel\""))
        .stdout(predicate::str::contains(
            "\"identifier\":\"sintel-trailer\"",
        ))
        .stdout(predicate::str::contains("\"season\":null"))
        .stdout(predicate::str::contains("\"episode\":null"))
        .stdout(predicate::str::contains("\"magnet\":null"))
        .stdout(predicate::str::contains("\"page_url\":null"))
        .stdout(predicate::str::contains("\"episode_title\":null"))
        .stdout(predicate::str::ends_with("\n"))
        .stdout(predicate::str::contains("\n").count(1))
        .stdout(predicate::str::contains("(library)").not())
        .stdout(predicate::str::contains(" 1. Sintel").not());
}

#[test]
fn find_json_without_list_behaves_as_list() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"source\":\"archive\""))
        .stdout(predicate::str::contains("\"identifier\":\"sintel\""));

    assert!(
        !log.exists(),
        "--json without --list must list, not play; player log: {}",
        fs::read_to_string(&log).unwrap_or_default()
    );
}

#[test]
fn find_respects_the_quality_cap() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("--player")
        .arg(&player)
        .args(["--quality", "720", "find", "Sintel"])
        .assert()
        .success();

    let logged = fs::read_to_string(log).expect("player log");
    assert!(
        logged.contains("sintel-240.mp4"),
        "expected the file under the cap, got: {logged}"
    );
}

#[test]
fn find_without_matches_exits_3() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(
        dir.path(),
        r#"{"response":{"numFound":0,"docs":[]}}"#,
        SINTEL_FILES,
    );

    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .args(["find", "nothing at all"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("no playable match"));
}

#[test]
fn out_of_range_pick_is_a_usage_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .args(["find", "Sintel", "--pick", "9"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("only 2 match"));
}

#[test]
fn find_lists_yts_matches_best_first() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_search_server(dir.path(), YTS_SINTEL, "", "");

    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "1. Sintel (2010) [1080p · YTS · 120 seeds]",
        ))
        .stdout(predicate::str::contains(
            "2. Sintel (2010) [720p · YTS · 39 seeds]",
        ));
}

#[test]
fn a_dead_torrent_copy_falls_through_to_the_next_match() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Both YTS variants carry unusable hashes, so their magnets are
    // rejected offline — the same Err path a metadata timeout takes —
    // and `find` must move on instead of failing.
    let server_base = fake_search_server(dir.path(), YTS_DEAD, "", "");
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("--allow-no-vpn")
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .success()
        .stderr(predicate::str::contains("trying the next match"));
}

#[test]
fn when_every_torrent_copy_is_dead_the_archive_copy_plays() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_search_server(dir.path(), YTS_DEAD, "", "");
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("--allow-no-vpn")
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .success();

    let logged = fs::read_to_string(log).expect("player log");
    assert!(
        logged.contains("https://archive.org/download/sintel/sintel-1080.mp4"),
        "expected the Archive copy after all torrent copies failed, got: {logged}"
    );
}

#[test]
fn find_respects_the_quality_cap_on_torrent_matches() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_search_server(dir.path(), YTS_SINTEL, "", "");

    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .args(["-q", "720", "find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[720p · YTS · 39 seeds]"))
        .stdout(predicate::str::contains("1080p").not());
}

#[test]
fn season_episode_flags_prefer_the_requested_episode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = knaben_server(dir.path());

    // Without the flags the 1080p E02 ranks first; --episode 3 must move
    // the E03 hit ahead of it, and playing uses its (hash-built) magnet.
    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .env("PLAYR_TVMAZE_API", &server_base)
        .env("PLAYR_TVMAZE_CACHE_DIR", dir.path().join("tvmaze-cache"))
        .args([
            "--season",
            "1",
            "--episode",
            "3",
            "find",
            "Breaking Bad",
            "--list",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "1. Breaking Bad S01E03 720p [720p · Knaben · 7 seeds] — \"…And the Bag's in the River\"",
        ));

    // Dry-run shows the chosen E03 hit's display name reaching the
    // embedded engine.
    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("-n")
        .args(["--season", "1", "--episode", "3", "find", "Breaking Bad"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Breaking Bad S01E03 720p"))
        .stdout(predicate::str::contains("http://127.0.0.1:0/"));
}

/// Pack-dominated Knaben response for the episode-token query: the
/// wrong-season 2160p pack out-seeds everything, the S01 pack is
/// second, and the S01E02 episode file is last.
const KNABEN_SERIES_PACKS: &str = r#"{"hits":[{"title":"Breaking Bad S05 2160p WEBRip","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","magnetUrl":"magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&dn=Breaking+Bad+S05","seeders":999},{"title":"Breaking Bad S01 1080p WEBRip","hash":"BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB","magnetUrl":"magnet:?xt=urn:btih:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB&dn=Breaking+Bad+S01","seeders":500},{"title":"Breaking Bad S01E02 720p WEBRip","hash":"CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC","magnetUrl":"magnet:?xt=urn:btih:CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC&dn=Breaking+Bad+S01E02","seeders":10}]}"#;

#[test]
fn episode_token_query_surfaces_the_episode_hit_over_packs() {
    let dir = tempfile::tempdir().expect("tempdir");
    // The token-specific route is listed first and matches only when
    // the s01e02 token reaches Knaben's query string; a tokenless
    // query falls through to the empty v2/search answer.
    let server_base = fixture_server(vec![
        ("s01e02", KNABEN_SERIES_PACKS.to_string()),
        ("v2/search", "{}".to_string()),
        ("list_movies", YTS_EMPTY.to_string()),
        ("category-search", String::new()),
        ("advancedsearch.php", TWO_MATCHES.to_string()),
        ("/metadata/", SINTEL_FILES.to_string()),
        ("/search/shows", TVMAZE_SHOW.to_string()),
        ("/episodes", TVMAZE_EPISODES.to_string()),
    ]);

    let output = playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .env("PLAYR_TVMAZE_API", &server_base)
        .env("PLAYR_TVMAZE_CACHE_DIR", dir.path().join("tvmaze-cache"))
        .args(["find", "breaking bad s01e02", "--list"])
        .output()
        .expect("run playr find with an episode token");
    assert!(output.status.success(), "exit: {:?}", output.status);
    let stdout = String::from_utf8(output.stdout).expect("stdout is utf8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        lines[0].contains("1. Breaking Bad S01E02 720p"),
        "first line is the S01E02 hit: {stdout:?}"
    );
    let pos = |needle: &str| {
        lines
            .iter()
            .position(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("{needle:?} in listing: {stdout:?}"))
    };
    assert!(
        pos("Breaking Bad S01 1080p") < pos("Breaking Bad S05 2160p"),
        "S01 pack ranks above the S05 pack: {stdout:?}"
    );
}

#[test]
fn find_lists_and_plays_knaben_matches() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Knaben answers; YTS/1337x have nothing, so the Knaben hits are the
    // matches (the magnet for the second is built from its bare hash).
    let server_base = knaben_server(dir.path());

    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .env("PLAYR_TVMAZE_API", &server_base)
        .env("PLAYR_TVMAZE_CACHE_DIR", dir.path().join("tvmaze-cache"))
        .args(["find", "Breaking Bad", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "1. Breaking Bad S01E02 1080p WEBRip [1080p · Knaben · 42 seeds] — \"Cat's in the Bag…\"",
        ))
        .stdout(predicate::str::contains(
            "2. Breaking Bad S01E03 720p [720p · Knaben · 7 seeds] — \"…And the Bag's in the River\"",
        ));

    // Dry-run: the Knaben magnetUrl (dn "Breaking Bad") reached the
    // embedded engine.
    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("-n")
        .args(["find", "Breaking Bad"])
        .assert()
        .success()
        .stdout(predicate::str::contains("embedded torrent (librqbit)"))
        .stdout(predicate::str::contains("Breaking Bad"))
        .stdout(predicate::str::contains("http://127.0.0.1:0/"));
}

#[test]
fn find_list_shows_tvmaze_episode_titles() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = knaben_server(dir.path());

    // Episode hits get their TVMaze title appended (exact fixture
    // spelling, ellipsis included); the fixture server also serves
    // the TVMaze routes, so this never touches the real API.
    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .env("PLAYR_TVMAZE_API", &server_base)
        .env("PLAYR_TVMAZE_CACHE_DIR", dir.path().join("tvmaze-cache"))
        .args(["find", "Breaking Bad", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Breaking Bad S01E02 1080p WEBRip [1080p · Knaben · 42 seeds] — \"Cat's in the Bag…\"",
        ));
}

#[test]
fn no_torrent_searches_only_the_archive() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_search_server(dir.path(), YTS_SINTEL, X1337_LISTING, X1337_DETAIL);

    playr()
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("--no-torrent")
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1. Sintel (2010)"))
        .stdout(predicate::str::contains("2. Sintel Trailer"))
        .stdout(predicate::str::contains("YTS").not());
}

#[test]
fn snapshot_find_list_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    let stdout = stdout_of(
        playr()
            .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
            .env(
                "PLAYR_YTS_URL",
                format!("{server_base}/api/v2/list_movies.json"),
            )
            .env(
                "PLAYR_ARCHIVE_API",
                format!("{server_base}/advancedsearch.php"),
            )
            .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
            .env("PLAYR_X1337_BASE", &server_base)
            .args(["find", "Sintel", "--list"]),
    );
    assert_cli_snapshot("cli__find_list_output", &stdout);
}
