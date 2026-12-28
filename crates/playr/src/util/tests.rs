use proptest::prelude::*;

use super::*;

#[test]
fn quotes_only_when_needed() {
    assert_eq!(shell_quote("mp4"), "mp4");
    assert_eq!(
        shell_quote("https://a.b/c?d=1&e=2"),
        "'https://a.b/c?d=1&e=2'"
    );
    assert_eq!(shell_quote("it's"), "'it'\\''s'");
}

#[test]
fn picks_the_error_line() {
    let report = "WARNING: noise\nERROR: Unsupported URL: https://x\n";
    assert_eq!(error_line(report), "Unsupported URL: https://x");

    let report = "ERROR: [generic] Unable to extract data\nsee docs\nDO NOT open issues for it";
    assert_eq!(error_line(report), "[generic] Unable to extract data");
}

#[test]
fn classifies_unsupported_reports() {
    assert!(is_unsupported("ERROR: Unsupported URL: https://x/y"));
    assert!(is_unsupported("ERROR: [generic] no video formats found"));
    assert!(is_unsupported("... DO NOT open issues for it"));
    assert!(!is_unsupported(
        "ERROR: unable to download video data: HTTP Error 403"
    ));
}

#[test]
fn scores_titles_exact_prefix_substring() {
    assert_eq!(title_score("Sintel", "sintel", PreviewPolicy::Allow), 3);
    assert_eq!(
        title_score("Sintel 2010", "sintel", PreviewPolicy::Allow),
        2
    );
    assert_eq!(
        title_score("The Sintel Cut", "sintel", PreviewPolicy::Allow),
        1
    );
    assert_eq!(title_score("Other Film", "sintel", PreviewPolicy::Allow), 0);
    assert_eq!(
        title_score("Sintel Trailer", "sintel", PreviewPolicy::Reject),
        0
    );
    assert_eq!(
        title_score("Sintel Trailer", "sintel", PreviewPolicy::Allow),
        2
    );
    assert_eq!(
        title_score("Sintel Trailer", "sintel trailer", PreviewPolicy::Reject),
        3
    );
}

#[test]
fn finds_programs_on_path() {
    assert!(command_exists("sh"));
    assert!(!command_exists("definitely-not-a-real-program-xyz"));
}

proptest::proptest! {
    #[test]
    fn normalize_is_idempotent_and_canonical(text in ".*") {
        let normalized = normalize(&text);
        prop_assert_eq!(&normalized, &normalize(&normalized));
        prop_assert!(!normalized.starts_with(' '));
        prop_assert!(!normalized.ends_with(' '));
        prop_assert!(!normalized.contains("  "));
        prop_assert!(
            normalized.chars().all(|c| c == ' ' || c.is_alphanumeric())
        );
    }

    #[test]
    fn shell_quote_always_roundtrips(value in ".*") {
        let quoted = shell_quote(&value);
        if let Some(inner) = quoted.strip_prefix('\'').and_then(|q| q.strip_suffix('\'')) {
            let unescaped = inner.replace("'\\''", "'");
            prop_assert_eq!(unescaped, value);
        } else {
            prop_assert_eq!(&quoted, &value);
            prop_assert!(!value.is_empty());
        }
    }

    #[test]
    fn error_line_is_never_empty(text in ".*") {
        prop_assert!(!error_line(&text).is_empty());
    }

    #[test]
    fn title_score_is_bounded(title in ".*", needle in ".*", reject in any::<bool>()) {
        let normalized_needle = normalize(&needle);
        let previews = if reject {
            PreviewPolicy::Reject
        } else {
            PreviewPolicy::Allow
        };
        prop_assert!(title_score(&title, &normalized_needle, previews) <= 3);
    }
}

#[test]
fn unique_temp_path_varies_with_seq_and_nanos() {
    let target = std::path::Path::new("/state/playr/history.json");
    let first = unique_temp_path(target, 42, 100, 0);
    let second = unique_temp_path(target, 42, 100, 1);
    let third = unique_temp_path(target, 42, 101, 0);
    assert_ne!(first, second);
    assert_ne!(first, third);
    assert_eq!(
        first.parent(),
        target.parent(),
        "temp stays a sibling of the target"
    );
}

fn temp_leftovers(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "tmp"))
        .collect()
}

#[test]
fn atomic_write_unique_roundtrips_and_replaces() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("state.json");
    atomic_write_unique(&target, b"one", FileMode::User).expect("first write");
    atomic_write_unique(&target, b"two", FileMode::User).expect("second write");
    assert_eq!(std::fs::read(&target).expect("read"), b"two");
    let leftovers = temp_leftovers(dir.path());
    assert!(leftovers.is_empty(), "temp leftovers: {leftovers:?}");
}

#[test]
fn atomic_write_unique_replaces_longer_content_with_shorter() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("state.json");
    atomic_write_unique(
        &target,
        b"{\"value\":\"a much longer state payload\"}",
        FileMode::User,
    )
    .expect("long write");
    atomic_write_unique(&target, b"{}", FileMode::User).expect("short write");
    assert_eq!(std::fs::read(&target).expect("read"), b"{}");
    let leftovers = temp_leftovers(dir.path());
    assert!(leftovers.is_empty(), "temp leftovers: {leftovers:?}");
}

#[test]
fn atomic_write_unique_cleans_temp_when_target_rename_fails() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("state.json");
    std::fs::create_dir(&target).expect("blocking directory target");
    let result = atomic_write_unique(&target, b"payload", FileMode::User);
    assert!(result.is_err(), "renaming over a directory must fail");
    assert!(target.is_dir(), "blocking target directory remains");
    let leftovers = temp_leftovers(dir.path());
    assert!(leftovers.is_empty(), "temp leftovers: {leftovers:?}");
}

#[test]
fn sync_parent_dir_succeeds_for_temporary_parent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("state.json");
    sync_parent_dir(&target).expect("sync existing parent directory");
}

#[test]
fn sync_parent_dir_treats_empty_parent_as_current_directory() {
    sync_parent_dir(Path::new("state.json")).expect("sync current directory");
}

#[cfg(unix)]
#[test]
fn sync_parent_dir_errors_when_parent_is_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("missing").join("state.json");
    assert!(
        sync_parent_dir(&target).is_err(),
        "unix parent sync reports missing parent errors"
    );
}

#[cfg(not(unix))]
#[test]
fn sync_parent_dir_is_noop_when_parent_is_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("missing").join("state.json");
    assert!(
        sync_parent_dir(&target).is_ok(),
        "non-unix parent sync is a documented no-op"
    );
}

#[cfg(unix)]
#[test]
fn atomic_write_unique_owner_only_is_0600_from_creation() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("vistora-settings.json");
    atomic_write_unique(&target, b"{}", FileMode::OwnerOnly).expect("write");
    let mode = std::fs::metadata(&target)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
}

#[cfg(windows)]
#[test]
fn windows_path_search_finds_pathexe_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("vlc.exe"), b"").expect("fake exe");
    std::fs::write(dir.path().join("tool.cmd"), b"").expect("fake cmd");
    let dirs = vec![dir.path().to_path_buf()];
    let exts = vec![".exe".to_string(), ".cmd".to_string()];
    assert!(path_has_command(&dirs, &exts, "vlc"));
    assert!(path_has_command(&dirs, &exts, "tool"));
    assert!(!path_has_command(&dirs, &exts, "missing"));
    assert!(path_has_command(
        &[],
        &exts,
        &dir.path().join("vlc.exe").to_string_lossy()
    ));
}
