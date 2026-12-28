use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::super::nfo::MAX_NFO_BYTES;
use super::super::recently_added::recently_added;
use super::{kind_for, local_artwork_for, media_ref_for, parse_year};
use crate::services::MediaKind;

fn at_secs(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

#[test]
fn media_ref_for_captures_file_mtime_and_recently_added_prefers_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let old = dir.path().join("A-old.mkv");
    let new = dir.path().join("Z-new.mkv");
    std::fs::write(&old, b"x").expect("old file");
    std::fs::write(&new, b"x").expect("new file");
    let backdate = |path: &Path, secs: u64| {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open for set_times");
        file.set_times(
            std::fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(secs)),
        )
        .expect("set mtime");
    };
    backdate(&old, 1_000);
    backdate(&new, 2_000);

    let old_ref = media_ref_for(&old);
    let new_ref = media_ref_for(&new);
    assert_eq!(old_ref.added_at, Some(at_secs(1_000)));
    assert_eq!(new_ref.added_at, Some(at_secs(2_000)));

    let items = vec![old_ref, new_ref];
    let ordered: Vec<&str> = recently_added(&items)
        .iter()
        .map(|media| media.id.as_str())
        .collect();
    assert!(
        ordered[0].ends_with("Z-new.mkv"),
        "most recent mtime first, got {ordered:?}"
    );
}

#[test]
fn media_ref_for_missing_file_has_no_added_at() {
    let media = media_ref_for(Path::new("/definitely/not/here-Nope.mkv"));
    assert_eq!(media.added_at, None);
}

#[test]
fn parse_year_finds_parenthesised_bracketed_and_bare_years() {
    assert_eq!(parse_year("Sintel (2010)"), Some(2010));
    assert_eq!(parse_year("Movie [2019] 1080p"), Some(2019));
    assert_eq!(parse_year("Movie 2005"), Some(2005));
    assert_eq!(parse_year("No Year Here"), None);
    assert_eq!(parse_year("Studio 1899 Tales"), None);
}

#[test]
fn kind_detects_episode_season_and_local_video_from_stem_or_parent() {
    assert_eq!(
        kind_for(Path::new("Show.S02E03.1080p.mkv"), "Show.S02E03.1080p"),
        MediaKind::Episode
    );
    assert_eq!(
        kind_for(Path::new("Sintel (2010).mkv"), "Sintel (2010)"),
        MediaKind::LocalVideo
    );
    assert_eq!(
        kind_for(Path::new("Breaking Bad S01/video.mkv"), "video"),
        MediaKind::Season
    );
    assert_eq!(
        kind_for(
            Path::new("Show Season 2 Episode 5.mkv"),
            "Show Season 2 Episode 5"
        ),
        MediaKind::Episode
    );
    assert_eq!(
        kind_for(Path::new("Movies/Sintel (2010).mkv"), "Sintel (2010)"),
        MediaKind::LocalVideo
    );
}

#[test]
fn media_ref_for_episode_files_are_episode_kind() {
    let media = media_ref_for(Path::new("Show.S01E01.mkv"));
    assert_eq!(media.kind, MediaKind::Episode);
    let film = media_ref_for(Path::new("Sintel (2010).mkv"));
    assert_eq!(film.kind, MediaKind::LocalVideo);
    assert_eq!(film.year, Some(2010));
}

#[test]
fn media_ref_for_populates_kind() {
    use crate::services::{ExternalIds, MediaKind};

    let episode = media_ref_for(Path::new("Show.S01E01.mkv"));
    assert_eq!(episode.kind, MediaKind::Episode);
    assert_eq!(episode.external_ids, ExternalIds::default());

    let film = media_ref_for(Path::new("Sintel (2010).mkv"));
    assert_eq!(film.kind, MediaKind::LocalVideo);
    assert_eq!(film.external_ids, ExternalIds::default());

    let in_season_folder = media_ref_for(Path::new("Breaking Bad S01/video.mkv"));
    assert_eq!(in_season_folder.kind, MediaKind::Season);
}

#[test]
fn local_artwork_prefers_stem_specific_then_folder_cover_then_nfo() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("My Film (2020).mkv");
    std::fs::write(&video, b"").expect("video");
    assert_eq!(local_artwork_for(&video), None);

    std::fs::write(dir.path().join("cover.jpg"), b"x").expect("cover");
    assert_eq!(
        local_artwork_for(&video),
        Some(dir.path().join("cover.jpg"))
    );

    let stem_poster = dir.path().join("My Film (2020)-poster.png");
    std::fs::write(&stem_poster, b"x").expect("stem poster");
    assert_eq!(local_artwork_for(&video), Some(stem_poster.clone()));

    std::fs::remove_file(&stem_poster).expect("remove stem poster");
    std::fs::write(dir.path().join("Other Film (2021).mkv"), b"").expect("second video");
    assert_eq!(local_artwork_for(&video), None);

    let dir2 = tempfile::tempdir().expect("tempdir2");
    let video2 = dir2.path().join("Other (2021).mkv");
    std::fs::write(&video2, b"").expect("video2");
    std::fs::write(dir2.path().join("art.jpg"), b"x").expect("art");
    std::fs::write(
        dir2.path().join("Other (2021).nfo"),
        "<movie><poster>art.jpg</poster></movie>",
    )
    .expect("nfo");
    assert_eq!(
        local_artwork_for(&video2),
        Some(dir2.path().join("art.jpg"))
    );
}

#[test]
fn media_ref_for_nfo_fields_beat_filename_title_and_year() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Ugly-Filename-1999.mkv");
    std::fs::write(&video, b"x").expect("video");
    std::fs::write(
        dir.path().join("Ugly-Filename-1999.nfo"),
        "<movie><title>Pretty Title</title><year>2005</year>\
         <rating>7.25</rating><plot>From the .nfo.</plot>\
         <genre>Drama</genre><genre>Thriller</genre></movie>",
    )
    .expect("nfo");

    let media = media_ref_for(&video);
    assert_eq!(media.title, "Pretty Title");
    assert_eq!(media.year, Some(2005));
    assert_eq!(media.rating, Some(7.25));
    assert_eq!(media.overview, "From the .nfo.");
    assert_eq!(media.genres, ["Drama", "Thriller"]);
}

#[test]
fn media_ref_for_blank_or_malformed_nfo_keeps_filename_values() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Real Name (2010).mkv");
    std::fs::write(&video, b"x").expect("video");
    std::fs::write(
        dir.path().join("Real Name (2010).nfo"),
        "<movie><title>   </title><year>junk</movie>",
    )
    .expect("nfo");
    let media = media_ref_for(&video);
    assert_eq!(media.title, "Real Name");
    assert_eq!(media.year, Some(2010));
    assert_eq!(media.year, Some(2010));
    assert_eq!(media.rating, None);
    assert_eq!(media.genres, Vec::<String>::new());
    assert_eq!(media.overview, "");
}

#[test]
fn media_ref_preserves_release_title_punctuation_and_raw_play_target() {
    let dir = tempfile::tempdir().expect("tempdir");
    let spider_dir = dir.path().join("Spider-Man No Way Home");
    std::fs::create_dir_all(&spider_dir).expect("spider dir");
    let spider = spider_dir.join("Spider.Man.No.Way.Home.2021.1080p.mp4");
    std::fs::write(&spider, b"x").expect("spider movie");
    let media = media_ref_for(&spider);
    assert_eq!(media.title, "Spider-Man No Way Home");
    assert_eq!(media.year, Some(2021));
    assert_eq!(media.quality, Some(1080));
    assert_eq!(media.kind, MediaKind::LocalVideo);
    assert_eq!(media.id, spider.display().to_string());
    assert_eq!(media.play_target, Some(spider.display().to_string()));

    let bare = media_ref_for(Path::new("Spider.Man.No.Way.Home.2021.1080p.mp4"));
    assert_eq!(bare.title, "Spider-Man No Way Home");

    let oc_dir = dir.path().join("The O.C.").join("Season 1");
    std::fs::create_dir_all(&oc_dir).expect("oc dir");
    let oc = oc_dir.join("The.O.C.S01E01.1080p.WEB-DL.x264-GRP.mkv");
    std::fs::write(&oc, b"x").expect("oc episode");
    let media = media_ref_for(&oc);
    assert_eq!(media.title, "The O.C.");
    assert_eq!(media.episode_label.as_deref(), Some("S01E01"));
    assert_eq!(media.kind, MediaKind::Episode);
    assert_eq!(media.play_target, Some(oc.display().to_string()));

    let dune = dir.path().join("Dune.Part.Two.2024.1080p.mkv");
    std::fs::write(&dune, b"x").expect("dune");
    let media = media_ref_for(&dune);
    assert_eq!(media.title, "Dune Part Two");
    assert_eq!(media.year, Some(2024));
    assert_eq!(media.play_target, Some(dune.display().to_string()));
}

#[test]
fn issue63_media_ref_carries_clean_title_quality_and_episode_label() {
    let dir = tempfile::tempdir().expect("tempdir");
    let episode = dir.path().join("Breaking Bad.S01E02.1080p.WEB-DL.mkv");
    std::fs::write(&episode, b"x").expect("episode");
    let media = media_ref_for(&episode);
    assert_eq!(
        media.title, "Breaking Bad",
        "release clean title, not raw stem"
    );
    assert_eq!(media.quality, Some(1080));
    assert_eq!(media.episode_label.as_deref(), Some("S01E02"));
    assert_eq!(media.kind, MediaKind::Episode);

    let movie = dir.path().join("Sintel.2010.1080p.mkv");
    std::fs::write(&movie, b"x").expect("movie");
    let media = media_ref_for(&movie);
    assert_eq!(media.title, "Sintel");
    assert_eq!(media.quality, Some(1080));
    assert_eq!(media.year, Some(2010));
    assert_eq!(media.episode_label, None);
    assert_eq!(media.kind, MediaKind::LocalVideo);
}

#[test]
fn issue63_episode_nfo_threads_cast_and_season_episode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Pilot.mkv");
    std::fs::write(&video, b"x").expect("video");
    std::fs::write(
        dir.path().join("Pilot.nfo"),
        "<episodedetails><title>Pilot</title><season>2</season><episode>5</episode>\
         <actor><name>Jane Doe</name><role>Lead</role></actor>\
         <actor>Tom &amp; Co</actor></episodedetails>",
    )
    .expect("nfo");
    let media = media_ref_for(&video);
    assert_eq!(media.title, "Pilot");
    assert_eq!(media.cast, ["Jane Doe", "Tom & Co"]);
    assert_eq!(media.episode_label.as_deref(), Some("S02E05"));
    assert_eq!(media.kind, MediaKind::Episode);
}

#[test]
fn issue63_nfo_season_episode_override_filename_per_field() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Show.S01E01.mkv");
    std::fs::write(&video, b"x").expect("video");
    std::fs::write(
        dir.path().join("Show.S01E01.nfo"),
        "<episodedetails><season>3</season><episode>4</episode></episodedetails>",
    )
    .expect("nfo");
    let media = media_ref_for(&video);
    assert_eq!(media.episode_label.as_deref(), Some("S03E04"));
    assert_eq!(media.title, "Show");
}

#[test]
fn issue63_originaltitle_is_title_fallback_when_title_absent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Ugly-1999.mkv");
    std::fs::write(&video, b"x").expect("video");
    std::fs::write(
        dir.path().join("Ugly-1999.nfo"),
        "<movie><originaltitle>Original Name</originaltitle></movie>",
    )
    .expect("nfo");
    let media = media_ref_for(&video);
    assert_eq!(media.title, "Original Name");
}

#[test]
fn issue63_media_ref_threads_director_runtime_and_subtitle_sidecars() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Film (2020).mkv");
    std::fs::write(&video, b"x").expect("video");
    std::fs::write(
        dir.path().join("Film (2020).nfo"),
        "<movie><title>Film</title><runtime>121</runtime>\
         <director>Dir One</director><director><name>Dir Two</name></director>\
         <actor><name>Jane Doe</name></actor></movie>",
    )
    .expect("nfo");
    for name in [
        "Film (2020).srt",
        "Film (2020).en.vtt",
        "Other.srt",
        "notes.txt",
    ] {
        std::fs::write(dir.path().join(name), b"x").expect("sidecar");
    }
    let media = media_ref_for(&video);
    assert_eq!(media.director, ["Dir One", "Dir Two"]);
    assert_eq!(media.runtime_secs, Some(121 * 60));
    assert_eq!(media.cast, ["Jane Doe"]);
    assert_eq!(
        media.subtitle_sidecars,
        [
            dir.path().join("Film (2020).en.vtt"),
            dir.path().join("Film (2020).srt"),
        ],
        "same-stem subtitle sidecars only, sorted"
    );
}

#[test]
fn media_ref_for_discovers_subtitles_in_sibling_subs_and_subtitles_folders() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Film (2020).mkv");
    std::fs::write(&video, b"x").expect("video");
    std::fs::write(dir.path().join("Film (2020).srt"), b"x").expect("same dir sidecar");
    std::fs::create_dir(dir.path().join("Subs")).expect("Subs dir");
    std::fs::write(dir.path().join("Subs").join("Film (2020).en.srt"), b"x").expect("Subs sidecar");
    std::fs::write(dir.path().join("Subs").join("Other.en.srt"), b"x").expect("Subs other");
    std::fs::create_dir(dir.path().join("Subtitles")).expect("Subtitles dir");
    std::fs::write(
        dir.path().join("Subtitles").join("film (2020).fr.vtt"),
        b"x",
    )
    .expect("Subtitles sidecar");

    let media = media_ref_for(&video);
    assert_eq!(
        media.subtitle_sidecars,
        [
            dir.path().join("Film (2020).srt"),
            dir.path().join("Subs").join("Film (2020).en.srt"),
            dir.path().join("Subtitles").join("film (2020).fr.vtt"),
        ]
    );
}

#[test]
fn issue63_malformed_episode_nfo_degrades_per_field_and_scan_survives() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Show.S01E02.mkv");
    std::fs::write(&video, b"x").expect("video");
    std::fs::write(
        dir.path().join("Show.S01E02.nfo"),
        "<episodedetails><title>Good</title><season>junk</season>\
         <actor><name>Unclosed</episodedetails>",
    )
    .expect("nfo");
    let media = media_ref_for(&video);
    assert_eq!(media.title, "Good");
    assert_eq!(media.cast, Vec::<String>::new(), "unclosed actor dropped");
    assert_eq!(media.director, Vec::<String>::new());
    assert_eq!(
        media.episode_label.as_deref(),
        Some("S01E02"),
        "junk NFO season degrades to the filename parse"
    );
}

#[test]
fn issue63_oversized_nfo_beyond_cap_falls_back_to_clean_title() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Real.2020.mkv");
    std::fs::write(&video, b"x").expect("video");
    let mut content = "<movie><!--".to_string();
    content.push_str(&"x".repeat(MAX_NFO_BYTES));
    content.push_str("--><title>Late Title</title></movie>");
    std::fs::write(dir.path().join("Real.2020.nfo"), content).expect("nfo");
    let media = media_ref_for(&video);
    assert_eq!(media.title, "Real", "fields past the 1 MiB cap are absent");
    assert_eq!(media.year, Some(2020));
}
