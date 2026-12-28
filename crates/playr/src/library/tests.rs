use std::fs;

use super::*;

fn touch(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(&path, b"x").expect("write file");
    path
}

#[test]
fn ranks_names_by_how_much_they_match() {
    assert_eq!(rank("sintel", "sintel"), 4);
    assert_eq!(rank("sintel 2010", "sintel"), 3);
    assert_eq!(rank("the sintel movie", "sintel"), 2);
    assert_eq!(
        rank("living dead night of the", "night of the living dead"),
        1
    );
    assert_eq!(rank("something else", "sintel"), 0);
}

#[test]
fn finds_a_file_by_name_and_by_folder() {
    let dir = tempfile::tempdir().expect("tempdir");
    let by_name = touch(dir.path(), "Sintel (2010).mkv");
    let by_folder = touch(dir.path(), "DC League of Super-Pets (2022)/video.mkv");
    touch(dir.path(), "notes.txt");

    let dirs = vec![dir.path().to_path_buf()];
    assert_eq!(search(&dirs, "sintel"), Some(by_name));
    assert_eq!(search(&dirs, "DC League of Super-Pets"), Some(by_folder));
    assert_eq!(search(&dirs, "not here"), None);
}

#[test]
fn list_skips_previews_but_keeps_title_start_series() {
    let dir = tempfile::tempdir().expect("tempdir");
    let film = touch(dir.path(), "Sintel (2010).mkv");
    touch(dir.path(), "Sintel.Trailer.mkv");
    touch(dir.path(), "Sintel.sample.mkv");
    touch(dir.path(), "Sintel.teaser.mkv");
    touch(dir.path(), "Sintel.proof.mkv");
    touch(dir.path(), "Sintel.preview.mp4");
    touch(dir.path(), "notes.txt");
    let episode = touch(dir.path(), "Trailer Park Boys S01E01.mkv");

    let dirs = vec![dir.path().to_path_buf()];
    let mut expected = vec![film, episode];
    expected.sort();
    assert_eq!(list(&dirs), expected);
}

#[test]
fn search_demotes_previews_below_the_real_film() {
    let dir = tempfile::tempdir().expect("tempdir");
    let film = touch(dir.path(), "Sintel (2010).mkv");
    touch(dir.path(), "Sintel Trailer.mkv");

    let dirs = vec![dir.path().to_path_buf()];
    assert_eq!(search(&dirs, "sintel"), Some(film));
}

#[test]
fn search_still_finds_a_preview_when_it_is_the_only_match() {
    let dir = tempfile::tempdir().expect("tempdir");
    let trailer = touch(dir.path(), "Sintel Trailer.mkv");

    let dirs = vec![dir.path().to_path_buf()];
    assert_eq!(search(&dirs, "sintel"), Some(trailer.clone()));
    assert_eq!(search(&dirs, "sintel trailer"), Some(trailer));
}

#[test]
fn search_clamps_a_weak_preview_match_to_zero_but_still_returns_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let trailer = touch(dir.path(), "The Sintel Trailer Cut.mkv");

    let dirs = vec![dir.path().to_path_buf()];
    assert_eq!(search(&dirs, "sintel the"), Some(trailer));
}

#[test]
fn is_preview_stem_handles_title_start_markers() {
    assert!(is_preview_stem("Movie Trailer"));
    assert!(is_preview_stem("Sample"));
    assert!(is_preview_stem("Trailer 2024 1080p"));
    assert!(!is_preview_stem("Trailer Park Boys S01E01"));
    assert!(!is_preview_stem("Trailer Park Boys"));
    assert!(!is_preview_stem("Sintel 2010"));
}

#[test]
fn list_dedups_overlapping_directories_and_stays_sorted() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root_film = touch(dir.path(), "Alpha (2001).mkv");
    let sub_film = touch(dir.path(), "sub/Bravo (2002).mkv");
    let nested_film = touch(dir.path(), "sub/deep/Charlie (2003).mkv");

    let dirs = vec![
        dir.path().to_path_buf(),
        dir.path().join("sub"),
        dir.path().join("sub"),
    ];
    let mut expected = vec![root_film, sub_film, nested_film];
    expected.sort();
    assert_eq!(list(&dirs), expected);
}

#[cfg(unix)]
#[test]
fn list_dedups_symlinked_dir_alias_and_skips_broken_symlink() {
    let dir = tempfile::tempdir().expect("tempdir");
    let film = touch(dir.path(), "sub/Sintel (2010).mkv");
    let alias = dir.path().join("alias");
    std::os::unix::fs::symlink(dir.path().join("sub"), &alias).expect("symlink alias");
    std::os::unix::fs::symlink(
        dir.path().join("missing.mkv"),
        dir.path().join("Broken.mkv"),
    )
    .expect("broken symlink");

    let dirs = vec![dir.path().to_path_buf(), alias];
    assert_eq!(list(&dirs), vec![film]);
}

#[test]
fn search_all_ranks_every_match_best_first_then_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let film = touch(dir.path(), "Sintel (2010).mkv");
    let trailer = touch(dir.path(), "Sintel Trailer.mkv");
    touch(dir.path(), "Other Film (2020).mkv");

    let dirs = vec![dir.path().to_path_buf()];
    assert_eq!(search_all(&dirs, "sintel"), vec![film.clone(), trailer]);
    assert_eq!(search(&dirs, "sintel"), Some(film));
    assert_eq!(search_all(&dirs, ""), Vec::<PathBuf>::new());
    assert_eq!(search_all(&dirs, "not here"), Vec::<PathBuf>::new());
}

#[test]
fn search_over_overlapping_directories_still_finds_the_film_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let film = touch(dir.path(), "sub/Sintel (2010).mkv");

    let dirs = vec![dir.path().to_path_buf(), dir.path().join("sub")];
    assert_eq!(search(&dirs, "sintel"), Some(film));
}

#[test]
fn skips_hidden_and_non_video_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    touch(dir.path(), ".hidden/Sintel.mkv");
    touch(dir.path(), "Sintel.srt");

    let dirs = vec![dir.path().to_path_buf()];
    assert_eq!(search(&dirs, "sintel"), None);
}

#[test]
fn list_with_report_reports_missing_configured_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let film = touch(dir.path(), "Sintel (2010).mkv");
    let missing = dir.path().join("no-such-folder");

    let (files, report) = list_with_report(&[dir.path().to_path_buf(), missing.clone()]);
    assert_eq!(files, vec![film]);
    assert_eq!(report.missing_dirs, vec![missing]);
    assert_eq!(report.unreadable_count, 0);
    assert!(!report.depth_capped);
}

#[test]
fn directories_with_missing_partitions_explicit_dirs_and_keeps_directories() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("gone");
    let explicit = vec![missing.clone(), dir.path().to_path_buf()];

    let (existing, missing_dirs) = directories_with_missing(&explicit);
    assert_eq!(existing, vec![dir.path().to_path_buf()]);
    assert_eq!(missing_dirs, vec![missing]);
    assert_eq!(directories(&explicit), existing);
}

#[cfg(unix)]
#[test]
fn list_with_report_reports_unreadable_subdirectory() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().expect("tempdir");
    let film = touch(dir.path(), "Sintel (2010).mkv");
    let locked = dir.path().join("locked");
    touch(&locked, "Hidden Film (2020).mkv");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("lock dir");
    if fs::read_dir(&locked).is_ok() {
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).expect("unlock dir");
        return;
    }

    let (files, report) = list_with_report(&[dir.path().to_path_buf()]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).expect("unlock dir");
    assert_eq!(files, vec![film]);
    assert_eq!(report.unreadable_count, 1);
    assert_eq!(report.unreadable_paths, vec![locked]);
    assert_eq!(report.missing_dirs, Vec::<PathBuf>::new());
}

#[test]
fn list_scanned_with_progress_reports_missing_dirs_like_list_with_report() {
    let dir = tempfile::tempdir().expect("tempdir");
    let film = touch(dir.path(), "Sintel (2010).mkv");
    let missing = dir.path().join("no-such-folder");
    let dirs = vec![dir.path().to_path_buf(), missing.clone()];

    let (scanned, scanned_report) =
        list_scanned_with_progress(&dirs, &|| false, &|_| {}).expect("uncancelled scan completes");
    let (listed, listed_report) = list_with_report(&dirs);

    let scanned_paths: Vec<PathBuf> = scanned.iter().map(|file| file.path.clone()).collect();
    assert_eq!(scanned_paths, listed);
    assert_eq!(scanned_paths, vec![film]);
    assert_eq!(scanned_report, listed_report);
    assert_eq!(scanned_report.missing_dirs, vec![missing]);
}

#[test]
fn list_with_report_flags_depth_cap_and_truncates_the_walk() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut deep = dir.path().to_path_buf();
    for _ in 0..(MAX_DEPTH + 2) {
        deep = deep.join("nested");
    }
    touch(&deep, "Deep Film (2020).mkv");

    let (files, report) = list_with_report(&[dir.path().to_path_buf()]);
    assert!(files.is_empty(), "film past the depth cap must be skipped");
    assert!(report.depth_capped);
}

#[test]
fn list_scanned_with_progress_reports_counts_and_matches_list() {
    use std::sync::{Arc, Mutex};

    let dir = tempfile::tempdir().expect("tempdir");
    let film = touch(dir.path(), "Alpha (2001).mkv");
    let nested = touch(dir.path(), "sub/Bravo (2002).mkv");
    let third = touch(dir.path(), "sub/Charlie (2003).mkv");
    touch(dir.path(), "Alpha.Trailer.mkv");
    touch(dir.path(), "notes.txt");

    let dirs = vec![dir.path().to_path_buf()];
    let progresses = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&progresses);
    let (scanned, report) = list_scanned_with_progress(&dirs, &|| false, &move |progress| {
        seen.lock().expect("lock").push(progress);
    })
    .expect("uncancelled scan completes");
    assert!(!report.depth_capped);

    let scanned_paths: Vec<PathBuf> = scanned.iter().map(|file| file.path.clone()).collect();
    assert_eq!(
        scanned_paths,
        list(&dirs),
        "scanned paths are exactly list()'s (previews filtered, sorted)"
    );
    assert_eq!(scanned_paths.len(), 3);
    for file in &scanned {
        assert_eq!(
            file.size,
            Some(1),
            "size captured for {}",
            file.path.display()
        );
        assert!(file.modified.is_some(), "mtime captured");
        assert_eq!(
            file.key,
            fs::canonicalize(&file.path).expect("canonicalize"),
            "index key is the canonical path"
        );
    }
    assert!(scanned_paths.contains(&film));
    assert!(scanned_paths.contains(&nested));
    assert!(scanned_paths.contains(&third));

    let progresses = progresses.lock().expect("lock");
    assert!(!progresses.is_empty(), "progress callback fired");
    let last = *progresses.last().expect("last progress");
    assert_eq!(last.files_seen, 4);
    assert!(
        last.dirs_seen >= 2,
        "root + sub scanned, got {}",
        last.dirs_seen
    );
    for window in progresses.windows(2) {
        assert!(
            window[1].files_seen >= window[0].files_seen,
            "files monotonic"
        );
        assert!(window[1].dirs_seen >= window[0].dirs_seen, "dirs monotonic");
    }
}

#[test]
fn list_scanned_with_progress_cancel_stops_walk_and_returns_none() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    let dir = tempfile::tempdir().expect("tempdir");
    for index in 0..12 {
        touch(
            &dir.path().join("sub"),
            &format!("Film {index:02} (2020).mkv"),
        );
    }

    let cancelled = Arc::new(AtomicBool::new(false));
    let progresses = Arc::new(Mutex::new(Vec::new()));
    let poll_flag = Arc::clone(&cancelled);
    let set_flag = Arc::clone(&cancelled);
    let seen = Arc::clone(&progresses);
    let result = list_scanned_with_progress(
        &[dir.path().to_path_buf()],
        &move || poll_flag.load(Ordering::Relaxed),
        &move |progress| {
            seen.lock().expect("lock").push(progress);
            if progress.files_seen >= 2 {
                set_flag.store(true, Ordering::Relaxed);
            }
        },
    );
    assert!(
        result.is_none(),
        "cancelled scan returns None (no partial results)"
    );
    assert!(cancelled.load(Ordering::Relaxed));
    let last = {
        let progresses = progresses.lock().expect("lock");
        *progresses.last().expect("progress fired before cancel")
    };
    assert!(
        last.files_seen < 12,
        "walk stopped promptly, saw {} of 12 files",
        last.files_seen
    );
}

#[test]
fn scan_report_caps_stored_unreadable_paths_but_counts_every_one() {
    let mut report = ScanReport::default();
    for index in 0..5 {
        report.note_unreadable(PathBuf::from(format!("/lib/bad-{index}")));
    }
    assert_eq!(report.unreadable_count, 5);
    assert_eq!(report.unreadable_paths.len(), MAX_SCAN_REPORT_PATHS);
    assert_eq!(
        report.unreadable_paths[0],
        PathBuf::from("/lib/bad-0"),
        "first paths are kept, in walk order"
    );
}
