#[cfg(unix)]
#[test]
fn write_player_html_is_owner_only_and_keeps_create_new_semantics() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-player-test.html");
    let html = "<!doctype html><title>token=secret</title>";
    super::write_player_html(&path, html).expect("write player html");
    let mode = std::fs::metadata(&path)
        .expect("player html metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(
        mode, 0o600,
        "player HTML carries a loopback capability token and must be owner-only"
    );
    assert!(super::write_player_html(&path, "overwrite").is_err());
    assert_eq!(
        std::fs::read_to_string(&path).expect("read player html"),
        html,
        "create_new failure must not truncate the existing file"
    );
}

#[test]
fn cleanup_player_html_file_only_removes_process_temp_files() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let temp_path = std::env::temp_dir().join(format!(
        "playr-player-html-cleanup-helper-{}-{stamp}.html",
        std::process::id()
    ));
    super::write_player_html(&temp_path, "<html></html>").expect("write temp html");
    super::cleanup_player_html_file(&temp_path);
    assert!(!temp_path.exists(), "temp player html removed");
    super::cleanup_player_html_file(&temp_path);

    let dir = tempfile::tempdir().expect("tempdir");
    let outside = dir.path().join("player.html");
    std::fs::write(&outside, b"<html></html>").expect("write outside file");
    super::cleanup_player_html_file(&outside);
    assert!(
        outside.exists(),
        "cleanup refuses files outside the process temp dir"
    );
}
