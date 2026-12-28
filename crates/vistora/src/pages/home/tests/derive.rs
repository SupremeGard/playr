use super::*;

#[test]
fn hero_prefers_the_newest_unfinished_title() {
    let history = vec![
        completed_item("Finished Film"),
        in_progress_item("Watching Now", Some(120), Some(600)),
    ];
    assert_eq!(hero_item(&history).unwrap().title, "Watching Now");
    let all_done = vec![completed_item("A"), completed_item("B")];
    assert_eq!(hero_item(&all_done).unwrap().title, "A");
    assert!(hero_item(&[]).is_none());
}

#[test]
fn hero_slides_are_newest_first_deduped_and_capped() {
    let mut history = vec![
        completed_item("Finished Film"),
        in_progress_item("Watching Now", Some(120), Some(600)),
    ];
    for title in ["Show A", "Show A", "Show B", "Show C", "Show D", "Show E"] {
        history.push(in_progress_item(title, Some(30), Some(300)));
    }
    let slides = hero_slides(&history, &[] as &[MediaRef]);
    assert_eq!(slides.len(), MAX_HERO_SLIDES);
    assert_eq!(slides[0].media.title, "Watching Now");
    assert_eq!(slides[0].eyebrow, "Continue watching");
    assert_eq!(slides[0].media.resume_position_secs, Some(120));
    assert_eq!(slides[0].media.progress, Some(0.2));
    let titles: Vec<&str> = slides.iter().map(|s| s.media.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Watching Now",
            "Finished Film",
            "Show A",
            "Show B",
            "Show C"
        ]
    );
}

#[test]
fn hero_slide_uses_real_enrichment_and_honest_eyebrows() {
    let mut latest = in_progress_item("Pool Title", Some(54), Some(600));
    latest.kind = MediaKind::Episode;
    latest.episode_label = Some("S01E02".to_string());
    let enriched = MediaRef {
        id: "pool".to_string(),
        title: "Pool Title".to_string(),
        year: Some(2014),
        rating: Some(8.2),
        genres: vec!["Drama".to_string()],
        overview: "A real overview.".to_string(),
        poster_path: Some(std::path::PathBuf::from("/poster.jpg")),
        play_target: Some("pool-target".to_string()),
        ..MediaRef::default()
    };
    let slide = hero_slide(&latest, Some(&enriched));
    assert_eq!(slide.eyebrow, "Continue watching");
    assert_eq!(slide.media.title, "Pool Title");
    assert_eq!(slide.media.year, Some(2014));
    assert_eq!(slide.media.rating, Some(8.2));
    assert_eq!(slide.media.genres, ["Drama"]);
    assert_eq!(slide.media.overview, "A real overview.");
    assert_eq!(slide.media.play_target.as_deref(), Some("Pool Title"));
    assert_eq!(slide.media.episode_label.as_deref(), Some("S01E02"));
    assert_eq!(slide.media.progress, Some(0.09));
    assert_eq!(slide.media.resume_position_secs, Some(54));

    let mut finished_series = completed_item("Show");
    finished_series.kind = MediaKind::Episode;
    finished_series.position_secs = Some(1200);
    finished_series.duration_secs = Some(3600);
    let finished_slide = hero_slide(&finished_series, None);
    assert_eq!(finished_slide.eyebrow, "Series");
    assert_eq!(finished_slide.media.resume_position_secs, None);
    assert_eq!(finished_slide.media.progress, None);
    assert_eq!(
        hero_slide(&completed_item("Film"), None).eyebrow,
        "Featured"
    );
    let mut history_genres = history_item("Genre Fallback");
    history_genres.genres = vec!["Comedy".to_string()];
    assert_eq!(hero_slide(&history_genres, None).media.genres, ["Comedy"]);
}

#[test]
fn continue_watching_excludes_completed_and_keeps_episodes() {
    let history = vec![
        in_progress_item("Resumable", Some(60), Some(600)),
        completed_item("Finished"),
        in_progress_item("Untouched", None, Some(600)),
        HistoryItem {
            kind: MediaKind::Episode,
            episode_label: Some("S01E03".to_string()),
            ..history_item("Started Episode")
        },
    ];
    let items = continue_watching_items(&history, &[] as &[MediaRef]);
    let titles: Vec<&str> = items.iter().map(|m| m.title.as_str()).collect();
    assert_eq!(titles, ["Resumable", "Started Episode"]);
    assert_eq!(items[0].progress, Some(0.1));
    assert_eq!(items[0].resume_position_secs, Some(60));
    assert_eq!(items[1].progress, None);
    assert_eq!(items[1].resume_position_secs, None);
    assert_eq!(items[1].episode_label.as_deref(), Some("S01E03"));
    assert_eq!(items[1].kind, MediaKind::Episode);
}

#[test]
fn continue_watching_enriches_a_matched_item_from_the_pool() {
    let pool = vec![MediaRef {
        id: "tmdb-movie-1".to_string(),
        title: "Pool Title".to_string(),
        year: Some(2014),
        rating: Some(4.5),
        poster_path: Some(std::path::PathBuf::from("/posters/pool.jpg")),
        play_target: Some("pool target".to_string()),
        progress: Some(0.99),
        quality: Some(1080),
        ..media("pool title", &["Comedy"])
    }];
    let mut history_row = in_progress_item("Pool Title", Some(54), Some(600));
    history_row.episode_label = None;
    let items = continue_watching_items(&[history_row], &pool);
    assert_eq!(items.len(), 1);
    let matched = &items[0];
    assert_eq!(matched.year, Some(2014));
    assert_eq!(matched.rating, Some(4.5));
    assert_eq!(matched.genres, ["Comedy"]);
    assert_eq!(
        matched.poster_path,
        Some(std::path::PathBuf::from("/posters/pool.jpg"))
    );
    assert_eq!(matched.quality, Some(1080));
    assert_eq!(matched.title, "Pool Title");
    assert_eq!(matched.source_label, "History");
    assert_eq!(matched.play_target.as_deref(), Some("Pool Title"));
    assert_eq!(matched.progress, Some(0.09));
    assert_eq!(matched.resume_position_secs, Some(54));
}

#[test]
fn continue_watching_unmatched_items_stay_bare() {
    let pool = vec![media("Some Other Film", &[])];
    let items = continue_watching_items(
        &[in_progress_item("Lonely Film", Some(60), Some(600))],
        &pool,
    );
    assert_eq!(items.len(), 1);
    let bare = &items[0];
    assert_eq!(bare.year, None);
    assert_eq!(bare.rating, None);
    assert_eq!(bare.poster_path, None);
    assert_eq!(bare.source_label, "History");
    assert_eq!(bare.play_target.as_deref(), Some("Lonely Film"));
    assert_eq!(bare.progress, Some(0.1));
    assert_eq!(bare.resume_position_secs, Some(60));
}

#[test]
fn hero_and_continue_treat_position_completion_and_near_end_as_finished() {
    let near_end = in_progress_item("Near End", Some(596), Some(600));
    let watching = in_progress_item("Watching", Some(54), Some(600));
    let history = vec![near_end.clone(), watching];
    assert_eq!(hero_item(&history).unwrap().title, "Watching");
    let near_slide = hero_slide(&near_end, None);
    assert_eq!(near_slide.eyebrow, "Featured");
    assert_eq!(near_slide.media.resume_position_secs, None);
    assert_eq!(near_slide.media.progress, None);
    let items = continue_watching_items(&history, &[] as &[MediaRef]);
    let titles: Vec<&str> = items.iter().map(|media| media.title.as_str()).collect();
    assert_eq!(titles, ["Watching"]);
}

#[test]
fn recently_added_rows_filter_real_kinds_and_preserve_mtime_order() {
    let epoch = SystemTime::UNIX_EPOCH;
    let local = |id: &str, kind: MediaKind, label: Option<&str>, secs: u64| MediaRef {
        id: id.to_string(),
        title: id.to_string(),
        kind,
        episode_label: label.map(ToString::to_string),
        added_at: Some(epoch + Duration::from_secs(secs)),
        ..MediaRef::default()
    };
    let library = vec![
        local("movie-old", MediaKind::LocalVideo, None, 10),
        local("movie-new", MediaKind::Movie, None, 50),
        local("ep-s02", MediaKind::Episode, Some("S01E02"), 40),
        local("season-only", MediaKind::Season, Some("S01"), 45),
        local("ep-s01", MediaKind::Episode, Some("S01E01"), 30),
        local("no-label", MediaKind::Episode, None, 60),
    ];
    let movies: Vec<String> = recently_added_movies(&library)
        .into_iter()
        .map(|media| media.id)
        .collect();
    assert_eq!(movies, ["movie-new", "movie-old"]);
    let episodes: Vec<String> = recently_added_episodes(&library)
        .into_iter()
        .map(|media| media.id)
        .collect();
    assert_eq!(episodes, ["ep-s02", "ep-s01"]);
}
