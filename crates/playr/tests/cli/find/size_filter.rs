use super::super::common::{
    SINTEL_FILES, TWO_MATCHES, YTS_EMPTY, YTS_MIXED_SIZE, fake_search_server, fixture_server, playr,
};
use predicates::prelude::*;

const KNABEN_MIXED_SIZE: &str = r#"{"hits":[{"title":"The Odyssey 2026 2160p","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","bytes":78300000000,"seeders":999},{"title":"Sintel 2010 1080p BluRay x264","hash":"CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC","bytes":1400000000,"seeders":1234}]}"#;

#[test]
fn find_list_hides_oversized_yts_movie_and_keeps_under_cap_movie() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_search_server(dir.path(), YTS_MIXED_SIZE);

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
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Sintel (2010) [1080p · YTS · 120 seeds]",
        ))
        .stdout(predicate::str::contains("The Odyssey").not());
}

#[test]
fn find_list_hides_oversized_knaben_movie_and_keeps_under_cap_movie() {
    let server_base = fixture_server(vec![
        ("v2/search", KNABEN_MIXED_SIZE.to_string()),
        ("list_movies", YTS_EMPTY.to_string()),
        ("advancedsearch.php", TWO_MATCHES.to_string()),
        ("/metadata/", SINTEL_FILES.to_string()),
    ]);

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
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Sintel 2010 1080p BluRay x264 [1080p · Knaben · 1234 seeds]",
        ))
        .stdout(predicate::str::contains("The Odyssey").not());
}
