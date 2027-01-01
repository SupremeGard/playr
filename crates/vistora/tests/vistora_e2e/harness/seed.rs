use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use vistora::test_api::profile_service::{self, Avatar};
use vistora::test_api::{TestCatalogKind, TestCatalogRow, TestCatalogSeed};

pub const HARBOR_URL: &str = "https://example.com/harbor.mp4";
pub const SECOND_SLIDE_TITLE: &str = "Second Slide";
pub const HARBOR_FILE: &str = "Harbor.Light.2024.mp4";
pub const COZY_FILE: &str = "Cozy.Film.2023.mp4";
pub const EPISODE_FILE: &str = "Signal.Lost.S01E02.mkv";
pub const COLLECTION_ID: &str = "collection-fav";
pub const COMEDY_PICK_ID: &str = "tmdb-movie-501";
pub const TV_EPISODE_ONE: &str = "Signal.Lost.S01E01.mkv";
pub const TV_EPISODE_TWO: &str = "Signal.Lost.S01E02.mkv";
pub const TV_MOVIE_FILE: &str = "Plain.Film.2024.mp4";
pub const TV_SERIES_TITLE: &str = "Signal Lost";
pub const CORE_TV_EPISODE_ONE: &str = "Signal.Lost.S01E01.mp4";
pub const CORE_TV_EPISODE_TWO: &str = "Signal.Lost.S01E02.mp4";
pub const CORE_MOVIES_TMDB_KEY: &str = "core-movies-key";
pub const CORE_TV_TMDB_KEY: &str = "core-tv-key";
pub const CORE_SEARCH_TMDB_KEY: &str = "core-search-key";
pub const MOVIES_HARBOR_FILE: &str = "Harbor.Light.2024.1080p.mp4";
pub const MOVIES_COZY_FILE: &str = "Cozy.Film.2023.720p.mp4";
pub const MOVIES_OLD_FILE: &str = "Old.Thriller.2015.1080p.mp4";
pub const MOVIES_EPISODE_FILE: &str = "Signal.Lost.S01E01.mkv";

pub fn create_profile(root: &Path, slug: &str, name: &str) {
    profile_service::create(Some(root), slug, name, Avatar::Orbit)
        .unwrap_or_else(|error| panic!("create profile {slug}: {error}"));
}

pub fn select_profile(root: &Path, slug: &str) {
    profile_service::set_default(Some(root), slug)
        .unwrap_or_else(|error| panic!("select profile {slug}: {error}"));
}

pub fn profile_dir(root: &Path, slug: &str) -> PathBuf {
    root.join("playr").join("profiles").join(slug)
}

pub fn media_path(library_dir: &Path, file_name: &str) -> String {
    library_dir.join(file_name).display().to_string()
}

fn write_json(path: &Path, value: &Value) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .unwrap_or_else(|error| panic!("create {}: {error}", parent.display()));
    }
    let text = serde_json::to_string_pretty(value).expect("serialize test fixture");
    fs::write(path, format!("{text}\n"))
        .unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
}

const PIXEL_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

fn write_library_file(path: &Path, modified_secs: u64) {
    fs::write(path, b"fixture video").unwrap_or_else(|error| panic!("write library: {error}"));
    let file = fs::File::options()
        .write(true)
        .open(path)
        .unwrap_or_else(|error| panic!("open library file: {error}"));
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(modified_secs))
        .unwrap_or_else(|error| panic!("set mtime: {error}"));
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("poster");
    let sidecar = path.with_file_name(format!("{stem}-poster.png"));
    fs::write(&sidecar, PIXEL_PNG).unwrap_or_else(|error| panic!("write poster sidecar: {error}"));
}

pub fn seed_shell_profile(root: &Path) {
    let dir = profile_dir(root, "shell");
    write_json(
        &dir.join("vistora-search-recents.json"),
        &json!(["Harbor Light", "Dune"]),
    );
}

pub const DOWNLOADS_PROFILE: &str = "downloads";
pub const DOWNLOADS_COMPLETED_ID: &str = "done1234";
pub const DOWNLOADS_FAILED_ID: &str = "fail5678";
pub const DOWNLOADS_PAUSED_ID: &str = "paus9012";

pub fn seed_downloads_profile(root: &Path, downloads_root: &Path) -> PathBuf {
    fs::create_dir_all(downloads_root).expect("create downloads root");
    let completed_folder = downloads_root.join("Downloaded.Film.2024-done1234");
    fs::create_dir_all(&completed_folder).expect("create completed folder");
    let completed_file = completed_folder.join("Downloaded.Film.2024.mp4");
    fs::write(&completed_file, b"fixture video").expect("write completed download");
    let completed_poster = downloads_root.join("Downloaded.Film.2024-poster.png");
    fs::write(&completed_poster, PIXEL_PNG).expect("write completed download poster");
    let paused_folder = downloads_root.join("Paused.Movie-paus9012");
    fs::create_dir_all(&paused_folder).expect("create paused folder");
    let failed_folder = downloads_root.join("Failed.Episode-fail5678");
    let dir = profile_dir(root, DOWNLOADS_PROFILE);
    write_json(
        &dir.join("vistora-downloads.json"),
        &json!([
            {
                "id": DOWNLOADS_COMPLETED_ID,
                "title": "Downloaded Film",
                "origin": {
                    "type": "magnet",
                    "value": format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
                },
                "kind": "torrent",
                "season": null,
                "episode": null,
                "episode_label": null,
                "poster_path": completed_poster.display().to_string(),
                "folder": completed_folder.display().to_string(),
                "outcome": {
                    "state": "completed",
                    "path": completed_file.display().to_string(),
                },
            },
            {
                "id": DOWNLOADS_FAILED_ID,
                "title": "Failed Episode",
                "origin": {
                    "type": "title",
                    "value": "Failed Episode S01E02",
                },
                "kind": "torrent",
                "season": 1,
                "episode": 2,
                "episode_label": "S01E02",
                "poster_path": null,
                "folder": failed_folder.display().to_string(),
                "outcome": {
                    "state": "failed",
                    "message": "VPN not detected",
                },
            },
            {
                "id": DOWNLOADS_PAUSED_ID,
                "title": "Paused Movie",
                "origin": {
                    "type": "link",
                    "value": "https://example.com/paused.mp4",
                },
                "kind": "link",
                "season": null,
                "episode": null,
                "episode_label": null,
                "poster_path": null,
                "folder": paused_folder.display().to_string(),
                "outcome": null,
            },
        ]),
    );
    completed_file
}

pub struct DownloadsFeaturesSeed {
    pub prompt_file: PathBuf,
    pub remove_file: PathBuf,
    pub remove_unrelated: PathBuf,
    pub delete_file: PathBuf,
    pub delete_unrelated: PathBuf,
    pub delete_symlink: Option<PathBuf>,
    pub share_source_folder: PathBuf,
    pub share_source_file: PathBuf,
}

pub const DOWNLOADS_FEATURES_PROFILE: &str = "downloads-features";
pub const DOWNLOADS_PROMPT_ID: &str = "prompt01";
pub const DOWNLOADS_REMOVE_ID: &str = "remove01";
pub const DOWNLOADS_DELETE_ID: &str = "remove02";

fn write_feature_torrent(profile_dir: &Path, entry_id: &str, source: &Path) -> PathBuf {
    let plan = playr::backend::download::build_share_plan(
        source,
        &playr::backend::download::ShareOptions {
            piece_length: Some(16 * 1024),
            trackers: Vec::new(),
        },
    )
    .expect("build feature torrent");
    let path = profile_dir.join(format!("vistora-torrent-{entry_id}.torrent"));
    fs::write(&path, plan.torrent_bytes()).expect("write feature torrent");
    path
}

pub const DOWNLOADS_RESTORE_PROFILE: &str = "downloads-restore";
pub const DOWNLOADS_RESTORE_ASK_PROFILE: &str = "downloads-restore-ask";
pub const DOWNLOADS_RESTORE_ALWAYS_ID: &str = "restore1";
pub const DOWNLOADS_RESTORE_ASK_ID: &str = "restore2";

#[derive(Clone, Copy)]
pub struct DownloadsRestoreSeed<'a> {
    pub profile: &'a str,
    pub entry_id: &'a str,
    pub policy: &'a str,
    pub outcome_state: &'a str,
}

pub fn seed_downloads_restore_profile(
    root: &Path,
    downloads_root: &Path,
    seed: DownloadsRestoreSeed<'_>,
) -> PathBuf {
    let DownloadsRestoreSeed {
        profile,
        entry_id,
        policy,
        outcome_state,
    } = seed;
    let folder = downloads_root.join(format!("Restore.Movie-{entry_id}"));
    fs::create_dir_all(&folder).expect("create restore folder");
    let video = folder.join("Restore.Movie.mkv");
    fs::write(&video, b"restore video bytes").expect("write restore video");
    let dir = profile_dir(root, profile);
    write_json(
        &dir.join("vistora-settings.json"),
        &json!({
            "profile": profile,
            "seeding_policy": policy,
            "allow_torrents_without_vpn": true,
        }),
    );
    let torrent = write_feature_torrent(&dir, entry_id, &video);
    write_json(
        &dir.join("vistora-downloads.json"),
        &json!([{
            "id": entry_id,
            "title": "Restore Movie",
            "origin": {
                "type": "magnet",
                "value": format!("magnet:?xt=urn:btih:{}", "e".repeat(40)),
            },
            "kind": "torrent",
            "poster_path": null,
            "folder": folder.display().to_string(),
            "torrent_path": torrent.display().to_string(),
            "completed_path": video.display().to_string(),
            "seeding_prompt": false,
            "outcome": {
                "state": outcome_state,
                "path": video.display().to_string(),
            },
        }]),
    );
    video
}

pub fn seed_downloads_features_profile(
    root: &Path,
    downloads_root: &Path,
) -> DownloadsFeaturesSeed {
    let media = write_downloads_features_media(downloads_root);
    let dir = profile_dir(root, DOWNLOADS_FEATURES_PROFILE);
    write_json(
        &dir.join("vistora-settings.json"),
        &json!({
            "profile": DOWNLOADS_FEATURES_PROFILE,
            "allow_torrents_without_vpn": true,
        }),
    );
    let prompt_torrent = write_feature_torrent(&dir, DOWNLOADS_PROMPT_ID, &media.prompt_file);
    let remove_torrent = write_feature_torrent(&dir, DOWNLOADS_REMOVE_ID, &media.remove_file);
    let delete_torrent = write_feature_torrent(&dir, DOWNLOADS_DELETE_ID, &media.delete_file);
    write_json(
        &dir.join("vistora-downloads.json"),
        &json!([
            {
                "id": DOWNLOADS_PROMPT_ID,
                "title": "Prompt Movie",
                "origin": {
                    "type": "magnet",
                    "value": format!("magnet:?xt=urn:btih:{}", "b".repeat(40)),
                },
                "kind": "torrent",
                "poster_path": null,
                "folder": media.prompt_folder.display().to_string(),
                "torrent_path": prompt_torrent.display().to_string(),
                "completed_path": media.prompt_file.display().to_string(),
                "seeding_prompt": true,
                "outcome": {
                    "state": "completed",
                    "path": media.prompt_file.display().to_string(),
                },
            },
            {
                "id": DOWNLOADS_REMOVE_ID,
                "title": "Remove Movie",
                "origin": {
                    "type": "magnet",
                    "value": format!("magnet:?xt=urn:btih:{}", "c".repeat(40)),
                },
                "kind": "torrent",
                "poster_path": null,
                "folder": media.remove_folder.display().to_string(),
                "torrent_path": remove_torrent.display().to_string(),
                "completed_path": media.remove_file.display().to_string(),
                "seeding_prompt": false,
                "outcome": {
                    "state": "completed",
                    "path": media.remove_file.display().to_string(),
                },
            },
            {
                "id": DOWNLOADS_DELETE_ID,
                "title": "Delete Movie",
                "origin": {
                    "type": "magnet",
                    "value": format!("magnet:?xt=urn:btih:{}", "d".repeat(40)),
                },
                "kind": "torrent",
                "poster_path": null,
                "folder": media.delete_folder.display().to_string(),
                "torrent_path": delete_torrent.display().to_string(),
                "completed_path": media.delete_file.display().to_string(),
                "seeding_prompt": false,
                "outcome": {
                    "state": "completed",
                    "path": media.delete_file.display().to_string(),
                },
            },
        ]),
    );
    DownloadsFeaturesSeed {
        prompt_file: media.prompt_file,
        remove_file: media.remove_file,
        remove_unrelated: media.remove_unrelated,
        delete_file: media.delete_file,
        delete_unrelated: media.delete_unrelated,
        delete_symlink: media.delete_symlink,
        share_source_folder: media.share_source_folder,
        share_source_file: media.share_source_file,
    }
}

struct DownloadsFeaturesMedia {
    prompt_folder: PathBuf,
    prompt_file: PathBuf,
    remove_folder: PathBuf,
    remove_file: PathBuf,
    remove_unrelated: PathBuf,
    delete_folder: PathBuf,
    delete_file: PathBuf,
    delete_unrelated: PathBuf,
    delete_symlink: Option<PathBuf>,
    share_source_folder: PathBuf,
    share_source_file: PathBuf,
}

fn write_downloads_features_media(downloads_root: &Path) -> DownloadsFeaturesMedia {
    fs::create_dir_all(downloads_root).expect("create downloads root");
    let prompt_folder = downloads_root.join("Prompt.Movie-prompt01");
    fs::create_dir_all(&prompt_folder).expect("prompt folder");
    let prompt_file = prompt_folder.join("Prompt.Movie.mkv");
    fs::write(&prompt_file, b"prompt video").expect("write prompt video");

    let remove_folder = downloads_root.join("Remove.Movie-remove01");
    fs::create_dir_all(&remove_folder).expect("remove folder");
    let remove_file = remove_folder.join("Remove.Movie.mkv");
    fs::write(&remove_file, b"keep video").expect("write keep video");
    let remove_unrelated = remove_folder.join("notes.txt");
    fs::write(&remove_unrelated, b"keep notes").expect("write keep notes");

    let delete_folder = downloads_root.join("Delete.Movie-remove02");
    fs::create_dir_all(&delete_folder).expect("delete folder");
    let delete_file = delete_folder.join("Delete.Movie.mkv");
    fs::write(&delete_file, b"delete video").expect("write delete video");
    let delete_unrelated = delete_folder.join("notes.txt");
    fs::write(&delete_unrelated, b"delete notes").expect("write delete notes");
    #[cfg(unix)]
    let delete_symlink = {
        let link = delete_folder.join("linked.mkv");
        std::os::unix::fs::symlink(&delete_file, &link).expect("create symlink");
        Some(link)
    };
    #[cfg(not(unix))]
    let delete_symlink = None;

    let share_source_folder = downloads_root.join("share-source");
    fs::create_dir_all(&share_source_folder).expect("share source folder");
    let share_source_file = share_source_folder.join("Shared.Clip.mkv");
    fs::write(&share_source_file, b"shared clip data").expect("write share source");
    DownloadsFeaturesMedia {
        prompt_folder,
        prompt_file,
        remove_folder,
        remove_file,
        remove_unrelated,
        delete_folder,
        delete_file,
        delete_unrelated,
        delete_symlink,
        share_source_folder,
        share_source_file,
    }
}

pub fn seed_finished_profile(root: &Path) {
    let dir = profile_dir(root, "finished");
    write_json(
        &dir.join("history.json"),
        &json!({
            "version": 1,
            "entries": [{
                "title": "Finished Film",
                "kind": "movie",
                "played_at": 1_700_000_000u64,
                "position_secs": 6u64,
                "duration_secs": 6u64,
                "completed": true,
            }],
        }),
    );
}

pub fn seed_seeded_profile(root: &Path, library_dir: &Path) {
    seed_home_profile(root, "seeded", library_dir);
}

pub fn seed_home_profile(root: &Path, slug: &str, library_dir: &Path) {
    fs::create_dir_all(library_dir).expect("create seeded library dir");
    let harbor = library_dir.join(HARBOR_FILE);
    let cozy = library_dir.join(COZY_FILE);
    let episode = library_dir.join(EPISODE_FILE);
    write_library_file(&harbor, 1_600_000_300);
    write_library_file(&cozy, 1_600_000_100);
    write_library_file(&episode, 1_600_000_200);

    let dir = profile_dir(root, slug);
    write_json(
        &dir.join("vistora-settings.json"),
        &json!({
            "profile": slug,
            "library_dirs": [library_dir.display().to_string()],
        }),
    );
    write_json(
        &dir.join("history.json"),
        &json!({
            "version": 1,
            "entries": [
                {
                    "title": HARBOR_URL,
                    "kind": "movie",
                    "played_at": 1_700_000_500u64,
                    "position_secs": 120u64,
                    "duration_secs": 600u64,
                    "genres": ["Drama"],
                },
                {
                    "title": SECOND_SLIDE_TITLE,
                    "kind": "movie",
                    "played_at": 1_700_000_400u64,
                    "duration_secs": 3600u64,
                    "genres": ["Thriller"],
                },
                {
                    "title": "Signal Lost",
                    "kind": "episode",
                    "season": 1,
                    "episode": 2,
                    "played_at": 1_700_000_300u64,
                    "position_secs": 60u64,
                    "duration_secs": 1200u64,
                    "genres": ["Sci-Fi"],
                },
            ],
        }),
    );
    write_json(
        &dir.join("vistora-ratings.json"),
        &json!([{
            "id": "tmdb-movie-101",
            "title": "Liked Comedy",
            "kind_label": "movie",
            "year": 2020,
            "genres": ["Comedy"],
            "value": "like",
        }]),
    );
    write_json(
        &dir.join("vistora-collections.json"),
        &json!([{
            "id": COLLECTION_ID,
            "name": "Weekend Picks",
            "member_ids": ["tmdb-movie-101"],
            "members": [{
                "id": "tmdb-movie-101",
                "title": "Liked Comedy",
                "kind_label": "movie",
                "year": 2020,
            }],
            "created_at": 1_700_000_000u64,
        }]),
    );
}

fn write_nfo(path: &Path, body: &str) {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("movie");
    fs::write(path.with_file_name(format!("{stem}.nfo")), body)
        .unwrap_or_else(|error| panic!("write nfo: {error}"));
}

fn movie_nfo(title: &str, year: i64, rating: f64, genres: &[&str]) -> String {
    let mut genre_tags = String::new();
    for genre in genres {
        genre_tags.push_str("<genre>");
        genre_tags.push_str(genre);
        genre_tags.push_str("</genre>");
    }
    format!(
        "<movie><title>{title}</title><year>{year}</year><rating>{rating}</rating><plot>{title} plot.</plot>{genre_tags}</movie>"
    )
}

pub fn seed_movies_library(library_dir: &Path) {
    fs::create_dir_all(library_dir).expect("create movies library dir");
    let harbor = library_dir.join(MOVIES_HARBOR_FILE);
    let cozy = library_dir.join(MOVIES_COZY_FILE);
    let old = library_dir.join(MOVIES_OLD_FILE);
    let episode = library_dir.join(MOVIES_EPISODE_FILE);
    write_library_file(&harbor, 1_600_000_400);
    write_library_file(&cozy, 1_600_000_300);
    write_library_file(&old, 1_600_000_200);
    write_library_file(&episode, 1_600_000_100);
    write_nfo(
        &harbor,
        &movie_nfo("Harbor Light", 2024, 8.2, &["Drama", "Thriller"]),
    );
    write_nfo(&cozy, &movie_nfo("Cozy Film", 2023, 7.4, &["Comedy"]));
    write_nfo(&old, &movie_nfo("Old Thriller", 2015, 6.6, &["Thriller"]));
    write_nfo(
        &episode,
        "<episodedetails><title>Signal Lost</title><year>2022</year><rating>8.5</rating><genre>Sci-Fi</genre><season>1</season><episode>1</episode></episodedetails>",
    );
}

pub fn seed_movies_profile(root: &Path, slug: &str, library_dir: &Path) {
    let dir = profile_dir(root, slug);
    write_json(
        &dir.join("vistora-settings.json"),
        &json!({
            "profile": slug,
            "library_dirs": [library_dir.display().to_string()],
        }),
    );
}

pub fn seed_movies_tmdb_profile(root: &Path) {
    let dir = profile_dir(root, "movies-tmdb");
    write_json(
        &dir.join("vistora-settings.json"),
        &json!({
            "profile": "movies-tmdb",
            "tmdb_api_key": "fixture-tmdb-key",
        }),
    );
}

pub fn seed_core_movies_profile(root: &Path, slug: &str, library_dir: &Path) {
    let dir = profile_dir(root, slug);
    write_json(
        &dir.join("vistora-settings.json"),
        &json!({
            "profile": slug,
            "library_dirs": [library_dir.display().to_string()],
            "tmdb_api_key": CORE_MOVIES_TMDB_KEY,
        }),
    );
    write_json(
        &dir.join("history.json"),
        &json!({
            "version": 1,
            "entries": [{
                "title": "Harbor Light",
                "kind": "movie",
                "played_at": 1_700_000_100u64,
                "duration_secs": 3600u64,
                "completed": true,
            }],
        }),
    );
}

pub fn seed_core_tv_profile(root: &Path, slug: &str, library_dir: &Path) {
    fs::create_dir_all(library_dir).expect("create core tv library dir");
    write_library_file(&library_dir.join(CORE_TV_EPISODE_ONE), 1_600_000_100);
    write_library_file(&library_dir.join(CORE_TV_EPISODE_TWO), 1_600_000_200);
    let dir = profile_dir(root, slug);
    write_json(
        &dir.join("vistora-settings.json"),
        &json!({
            "profile": slug,
            "library_dirs": [library_dir.display().to_string()],
            "tmdb_api_key": CORE_TV_TMDB_KEY,
        }),
    );
}

pub fn seed_core_search_profile(root: &Path, slug: &str, library_dir: &Path) {
    seed_home_profile(root, slug, library_dir);
    let dir = profile_dir(root, slug);
    write_json(
        &dir.join("vistora-settings.json"),
        &json!({
            "profile": slug,
            "library_dirs": [library_dir.display().to_string()],
            "tmdb_api_key": CORE_SEARCH_TMDB_KEY,
        }),
    );
    let _ = fs::remove_file(dir.join("vistora-search-recents.json"));
}

pub fn seed_tv_profile(root: &Path, library_dir: &Path) {
    seed_tv_profile_named(root, "tv", library_dir);
}

pub fn seed_tv_profile_named(root: &Path, slug: &str, library_dir: &Path) {
    fs::create_dir_all(library_dir).expect("create tv library dir");
    write_library_file(&library_dir.join(TV_EPISODE_ONE), 1_600_000_100);
    write_library_file(&library_dir.join(TV_EPISODE_TWO), 1_600_000_200);
    write_library_file(&library_dir.join(TV_MOVIE_FILE), 1_600_000_300);
    let dir = profile_dir(root, slug);
    write_json(
        &dir.join("vistora-settings.json"),
        &json!({
            "profile": slug,
            "library_dirs": [library_dir.display().to_string()],
        }),
    );
    write_json(
        &dir.join("history.json"),
        &json!({
            "version": 1,
            "entries": [{
                "title": TV_SERIES_TITLE,
                "kind": "episode",
                "season": 1,
                "episode": 1,
                "played_at": 1_700_000_100u64,
                "duration_secs": 1200u64,
                "completed": true,
            }],
        }),
    );
}

pub fn seed_watchlist_profile(root: &Path, slug: &str, library_dir: &Path) {
    let dir = profile_dir(root, slug);
    write_json(
        &dir.join("vistora-settings.json"),
        &json!({
            "profile": slug,
            "library_dirs": [library_dir.display().to_string()],
        }),
    );
    let items: Vec<Value> = (1..=12)
        .map(|index| {
            json!({
                "id": format!("Saved Film {index}"),
                "title": format!("Saved Film {index}"),
                "kind_label": "movie",
                "year": 2020,
                "added_at": 100u64 + index,
            })
        })
        .collect();
    write_json(&dir.join("vistora-watchlist.json"), &json!(items));
}

pub fn seed_scroll_profile(root: &Path) {
    let entries: Vec<Value> = (0..8)
        .map(|index| {
            json!({
                "title": format!("Scroll Title {index}"),
                "kind": "movie",
                "played_at": 1_700_000_000u64 + index,
                "position_secs": 120u64,
                "duration_secs": 600u64,
            })
        })
        .collect();
    write_json(
        &profile_dir(root, "scroll").join("history.json"),
        &json!({ "version": 1, "entries": entries }),
    );
}

pub fn seeded_catalog() -> TestCatalogSeed {
    TestCatalogSeed {
        trending_movies: vec![
            TestCatalogRow::new("tmdb-movie-201", "Drama Candidate", TestCatalogKind::Movie)
                .with_year(2022)
                .with_rating(8.1)
                .with_genres(&["Drama", "Thriller"]),
            TestCatalogRow::new(
                "tmdb-movie-202",
                "Thriller Candidate",
                TestCatalogKind::Movie,
            )
            .with_year(2021)
            .with_rating(7.5)
            .with_genres(&["Thriller"]),
        ],
        trending_tv: vec![
            TestCatalogRow::new("tmdb-tv-301", "Series One", TestCatalogKind::Series)
                .with_year(2023)
                .with_rating(8.7)
                .with_genres(&["Drama"]),
            TestCatalogRow::new("tmdb-tv-302", "Series Two", TestCatalogKind::Series)
                .with_year(2022)
                .with_rating(8.2)
                .with_genres(&["Drama"]),
        ],
        popular_movies: vec![
            TestCatalogRow::new(COMEDY_PICK_ID, "Comedy Pick", TestCatalogKind::Movie)
                .with_year(2020)
                .with_rating(7.9)
                .with_genres(&["Comedy"]),
        ],
        popular_tv: vec![
            TestCatalogRow::new("tmdb-tv-401", "Popular Series", TestCatalogKind::Series)
                .with_year(2024)
                .with_rating(8.9)
                .with_genres(&["Drama"]),
        ],
    }
}
