use super::*;

#[test]
fn cached_episode_thumbnails_resolve_only_cache_hits_by_coords() {
    let url = "https://img.example.com/issue82-episodes-test/cached-thumb.jpg";
    let path = artwork_service::local_path_for(url);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("artwork cache dir");
    }
    std::fs::write(&path, b"fake-jpeg-bytes").expect("seed artwork cache");

    let series = SeriesEpisodes {
        show_name: "Dark".to_string(),
        show_id: 1,
        poster_url: None,
        seasons: vec![SeasonEpisodes {
            season: 1,
            episodes: vec![
                view_art(1, 1, None, false, Some(url), None),
                view_art(
                    1,
                    2,
                    None,
                    false,
                    Some("https://img.example.com/issue82-episodes-test/never-fetched.jpg"),
                    None,
                ),
                view_art(1, 3, None, false, None, None),
            ],
        }],
    };

    let thumbnails = cached_episode_thumbnails(&series);
    let _ = std::fs::remove_file(&path);

    assert_eq!(
        thumbnails.get(&(1, 1)),
        Some(&path),
        "a cached still resolves to its local path"
    );
    assert!(
        !thumbnails.contains_key(&(1, 2)),
        "a never-fetched still stays absent (gradient fallback)"
    );
    assert!(
        !thumbnails.contains_key(&(1, 3)),
        "an image-less episode stays absent"
    );
}
