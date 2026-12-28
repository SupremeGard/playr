use super::super::common::{
    SINTEL_FILES, TVMAZE_EPISODES, TVMAZE_SHOW, TWO_MATCHES, YTS_EMPTY, fixture_server,
    knaben_server, playr,
};
use predicates::prelude::*;

#[test]
fn season_episode_flags_prefer_the_requested_episode() {
    let dir = tempfile::tempdir().expect("tempdir");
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
        .arg("-n")
        .args(["--season", "1", "--episode", "3", "find", "Breaking Bad"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Breaking Bad S01E03 720p"))
        .stdout(predicate::str::contains("http://127.0.0.1:0/"));
}

const KNABEN_SERIES_PACKS: &str = r#"{"hits":[{"title":"Breaking Bad S05 2160p WEBRip","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","magnetUrl":"magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&dn=Breaking+Bad+S05","seeders":999},{"title":"Breaking Bad S01 1080p WEBRip","hash":"BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB","magnetUrl":"magnet:?xt=urn:btih:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB&dn=Breaking+Bad+S01","seeders":500},{"title":"Breaking Bad S01E02 720p WEBRip","hash":"CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC","magnetUrl":"magnet:?xt=urn:btih:CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC&dn=Breaking+Bad+S01E02","seeders":10}]}"#;

#[test]
fn episode_token_query_surfaces_the_episode_hit_over_packs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fixture_server(vec![
        ("s01e02", KNABEN_SERIES_PACKS.to_string()),
        ("v2/search", "{}".to_string()),
        ("list_movies", YTS_EMPTY.to_string()),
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
        .env("PLAYR_TVMAZE_API", &server_base)
        .env("PLAYR_TVMAZE_CACHE_DIR", dir.path().join("tvmaze-cache"))
        .args(["find", "Breaking Bad", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Breaking Bad S01E02 1080p WEBRip [1080p · Knaben · 42 seeds] — \"Cat's in the Bag…\"",
        ));
}
