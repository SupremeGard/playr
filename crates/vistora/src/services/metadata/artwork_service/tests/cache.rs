use super::*;

#[test]
fn local_path_for_is_stable_and_url_keyed() {
    let url = "https://image.tmdb.org/t/p/w500/abc.jpg";
    let first = local_path_for(url);
    let second = local_path_for(url);
    assert_eq!(first, second, "same URL must map to the same path");

    let other = local_path_for("https://image.tmdb.org/t/p/w500/other.jpg");
    assert_ne!(first, other, "different URLs must not collide");

    let stem = file_name(&first).trim_end_matches(".jpg").to_string();
    assert_eq!(stem.len(), 64);
    assert!(
        stem.chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
    );

    let parent = first.parent().expect("cache path has a parent");
    assert_eq!(
        parent.file_name().expect("parent name").to_string_lossy(),
        "artwork"
    );
    assert_eq!(
        parent
            .parent()
            .expect("grandparent")
            .file_name()
            .expect("grandparent name")
            .to_string_lossy(),
        "playr"
    );
}

#[test]
fn extension_handling() {
    let cases = [
        ("https://img.example.com/p/poster.jpg", "jpg"),
        ("https://img.example.com/p/poster.JPG", "jpg"),
        ("https://img.example.com/p/poster.jpeg", "jpg"),
        ("https://img.example.com/p/poster.png", "png"),
        ("https://img.example.com/p/poster.PNG", "png"),
        ("https://img.example.com/p/poster.webp", "webp"),
        ("https://img.example.com/p/poster.png?w=500", "png"),
        ("https://img.example.com/p/poster.webp#frag", "webp"),
        ("https://img.example.com/p/poster.gif", "jpg"),
        ("https://img.example.com/p/poster", "jpg"),
        ("https://img.example.com/poster", "jpg"),
        ("https://img.example.com/", "jpg"),
        ("", "jpg"),
    ];
    for (url, expected) in cases {
        let name = file_name(&local_path_for(url));
        assert!(
            name.ends_with(&format!(".{expected}")),
            "{url} -> {name}, expected .{expected}"
        );
    }
}

#[test]
fn resolve_cache_dir_precedence() {
    let fallback = PathBuf::from("fallback-temp");
    let home = Some(PathBuf::from("home-dir"));

    let xdg = std::env::temp_dir().join("xdg-cache");
    let resolved = resolve_cache_dir(Some(xdg.clone()), home.clone(), &fallback);
    assert_eq!(resolved, xdg.join("playr").join("artwork"));

    let resolved = resolve_cache_dir(
        Some(PathBuf::from("relative-cache")),
        home.clone(),
        &fallback,
    );
    let expected = PathBuf::from("home-dir")
        .join(".local")
        .join("cache")
        .join("playr")
        .join("artwork");
    assert_eq!(resolved, expected);

    let resolved = resolve_cache_dir(None, Some(PathBuf::new()), &fallback);
    assert_eq!(resolved, fallback.join("playr").join("artwork"));
    let resolved = resolve_cache_dir(None, None, &fallback);
    assert_eq!(resolved, fallback.join("playr").join("artwork"));
}

#[test]
fn cached_misses_for_never_fetched_url() {
    let url = "https://img.example.com/artwork-service-test/never-fetched.jpg";
    assert_eq!(cached(url), None);
}

fn fixed_now() -> std::time::SystemTime {
    std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)
}

fn cache_entry(
    name: &str,
    len: u64,
    modified: std::time::SystemTime,
) -> (PathBuf, u64, std::time::SystemTime) {
    (PathBuf::from(name), len, modified)
}

#[test]
fn cap_bytes_for_mib_sanitizes_and_scales() {
    assert_eq!(cap_bytes_for_mib(512), CAP_BYTES);
    assert_eq!(cap_bytes_for_mib(0), 16 * 1024 * 1024);
    assert_eq!(cap_bytes_for_mib(999_999), 8192 * 1024 * 1024);
    assert_eq!(cap_bytes_for_mib(1024), 1024 * 1024 * 1024);
}

#[test]
fn cache_cap_and_age_floor_constants_match_issue() {
    assert_eq!(CAP_BYTES, 512 * 1024 * 1024);
    assert_eq!(MIN_EVICTION_AGE, std::time::Duration::from_hours(24));
}

#[test]
fn eviction_candidates_none_at_or_under_cap() {
    let now = fixed_now();
    let old = now - std::time::Duration::from_hours(48);
    let files = vec![
        cache_entry("a.jpg", 100, old),
        cache_entry("b.jpg", 100, old),
    ];
    assert_eq!(eviction_candidates(&files, 200, now), Vec::<PathBuf>::new());
    assert_eq!(eviction_candidates(&files, 201, now), Vec::<PathBuf>::new());
    assert_eq!(eviction_candidates(&[], 0, now), Vec::<PathBuf>::new());
}

#[test]
fn eviction_candidates_oldest_first_until_fits() {
    let now = fixed_now();
    let oldest = cache_entry("oldest.jpg", 100, now - std::time::Duration::from_hours(72));
    let middle = cache_entry("middle.jpg", 100, now - std::time::Duration::from_hours(48));
    let newest_eligible = cache_entry("newest.jpg", 100, now - std::time::Duration::from_hours(25));
    let files = vec![newest_eligible.clone(), oldest.clone(), middle.clone()];
    let path = |entry: &(PathBuf, u64, std::time::SystemTime)| entry.0.clone();
    assert_eq!(
        eviction_candidates(&files, 200, now),
        vec![path(&oldest)],
        "one notch over: only the oldest goes"
    );
    assert_eq!(eviction_candidates(&files, 299, now), vec![path(&oldest)]);
    assert_eq!(
        eviction_candidates(&files, 100, now),
        vec![path(&oldest), path(&middle)],
        "evict oldest-first until the remainder fits"
    );
    assert_eq!(
        eviction_candidates(&files, 0, now),
        vec![path(&oldest), path(&middle), path(&newest_eligible)]
    );
}

#[test]
fn eviction_age_floor_protects_recent_even_when_over_cap() {
    let now = fixed_now();
    let day = std::time::Duration::from_hours(24);
    let old = cache_entry("old.jpg", 100, now - 2 * day);
    let exactly_a_day = cache_entry("exact.jpg", 100, now - day);
    let just_inside_floor = cache_entry(
        "recent.jpg",
        100,
        now - day + std::time::Duration::from_secs(1),
    );
    let recent = cache_entry("fresh.jpg", 100, now - std::time::Duration::from_secs(3600));
    let files = vec![
        recent.clone(),
        just_inside_floor.clone(),
        exactly_a_day.clone(),
        old.clone(),
    ];
    assert_eq!(
        eviction_candidates(&files, 50, now),
        vec![old.0.clone(), exactly_a_day.0.clone()]
    );
    let protected_only = vec![recent, just_inside_floor];
    assert_eq!(
        eviction_candidates(&protected_only, 10, now),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn sweep_evicts_old_artwork_and_spares_recent_and_foreign_entries() {
    use std::time::Duration;

    let dir = tempfile::tempdir().expect("tempdir");
    let now = std::time::SystemTime::now();
    let write_file = |name: &str, len: usize, modified: std::time::SystemTime| {
        let path = dir.path().join(name);
        fs::write(&path, vec![0xABu8; len]).expect("write cache file");
        let file = fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open cache file");
        file.set_times(std::fs::FileTimes::new().set_modified(modified))
            .expect("backdate cache file");
        path
    };
    let artwork_name = |ch: char| format!("{}.jpg", ch.to_string().repeat(64));

    let oldest = write_file(&artwork_name('a'), 100, now - Duration::from_hours(72));
    let middle = write_file(&artwork_name('b'), 100, now - Duration::from_hours(48));
    let surviving_old = write_file(&artwork_name('c'), 100, now - Duration::from_hours(25));
    let recent = write_file(&artwork_name('d'), 100, now - Duration::from_secs(3600));
    let foreign = write_file("notes.txt", 100, now - Duration::from_hours(96));
    let dir_entry = dir.path().join(artwork_name('f'));
    fs::create_dir(&dir_entry).expect("create dir entry");
    #[cfg(unix)]
    let link_entry = {
        let link = dir.path().join(artwork_name('e'));
        std::os::unix::fs::symlink(&recent, &link).expect("create symlink");
        link
    };

    sweep_cache_at(dir.path(), 200, now);

    assert!(!oldest.exists(), "oldest artwork evicted");
    assert!(!middle.exists(), "second-oldest artwork evicted");
    assert!(
        surviving_old.exists(),
        "third-oldest survives once under cap"
    );
    assert!(recent.exists(), "recent artwork survives (age floor)");
    assert!(foreign.exists(), "non-artwork file untouched");
    assert!(dir_entry.is_dir(), "directory untouched");
    #[cfg(unix)]
    assert!(
        link_entry
            .symlink_metadata()
            .expect("symlink metadata")
            .file_type()
            .is_symlink(),
        "symlink not followed or removed"
    );
    let remaining: u64 = cache_files(dir.path()).iter().map(|(_, len, _)| *len).sum();
    assert_eq!(remaining, 200, "artwork total back at cap");
}
