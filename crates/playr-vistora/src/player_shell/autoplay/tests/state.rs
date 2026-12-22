use super::*;

#[test]
fn begin_autoplay_attempt_gates_without_consuming_and_consumes_once() {
    use crate::navigation::Page;
    let mut state = player_shell_state_fixture();
    state.serve_generation = 3;
    state.player_media = Some(autoplay_series_ref(Some("S01E02")));

    assert!(
        state
            .begin_autoplay_attempt(false, true, Page::Player)
            .is_none(),
        "autoplay setting off never begins"
    );
    assert!(
        state
            .begin_autoplay_attempt(true, false, Page::Player)
            .is_none(),
        "a re-polled latched ended is not a transition"
    );
    assert!(
        state
            .begin_autoplay_attempt(true, true, Page::Home)
            .is_none(),
        "mini-player completion never begins an attempt"
    );
    assert_eq!(
        state.autoplay_consumed_generation, None,
        "refused gates consume nothing"
    );

    state.player_media = Some(MediaRef {
        play_target: None,
        ..autoplay_series_ref(Some("S01E02"))
    });
    assert!(
        state
            .begin_autoplay_attempt(true, true, Page::Player)
            .is_none(),
        "no playable source never begins"
    );
    assert_eq!(
        state.autoplay_consumed_generation, None,
        "unplayable refusal consumes nothing"
    );

    state.player_media = Some(autoplay_series_ref(Some("S01E02")));
    let attempt = state
        .begin_autoplay_attempt(true, true, Page::Player)
        .expect("all gates pass begins the attempt");
    assert_eq!(attempt.generation, 3, "attempt carries the live generation");
    assert_eq!(attempt.coords, (1, 2), "attempt carries the episode coords");
    assert_eq!(
        attempt.media.title, "Dark",
        "attempt carries the live media"
    );
    assert_eq!(
        state.autoplay_consumed_generation,
        Some(3),
        "begin consumes the generation before resolution"
    );
    assert!(
        state
            .begin_autoplay_attempt(true, true, Page::Player)
            .is_none(),
        "one attempt per session generation"
    );
}

#[test]
fn should_autoplay_requires_setting_transition_verified_next_and_source() {
    assert!(should_autoplay_next_episode(true, true, true, true));
    for (setting, transition, verified, source) in [
        (false, true, true, true),
        (true, false, true, true),
        (true, true, false, true),
        (true, true, true, false),
        (false, false, false, false),
    ] {
        assert!(
            !should_autoplay_next_episode(setting, transition, verified, source),
            "setting={setting} transition={transition} verified={verified} source={source}"
        );
    }
}

#[test]
fn autoplay_generation_consumed_only_for_the_same_generation() {
    assert!(!autoplay_generation_consumed(None, 3));
    assert!(autoplay_generation_consumed(Some(3), 3));
    assert!(!autoplay_generation_consumed(Some(3), 4));
}

#[test]
fn consume_autoplay_attempt_is_one_shot_per_generation() {
    let mut state = player_shell_state_fixture();
    assert!(
        state.consume_autoplay_attempt(3),
        "first attempt consumes generation 3"
    );
    assert_eq!(state.autoplay_consumed_generation, Some(3));
    assert!(
        !state.consume_autoplay_attempt(3),
        "same generation cannot consume twice"
    );
    assert_eq!(state.autoplay_consumed_generation, Some(3));
    assert!(
        state.consume_autoplay_attempt(4),
        "a new generation may consume again"
    );
    assert_eq!(state.autoplay_consumed_generation, Some(4));
}

#[test]
fn player_ctl_nav_completion_media_guards_generation_title_and_coords() {
    let mut ctl = player_shell_state_fixture();
    ctl.serve_generation = 7;
    let media = autoplay_series_ref(Some("S01E02"));
    ctl.player_media = Some(media.clone());
    assert_eq!(
        ctl.nav_completion_media(7, "Dark", (1, 2)),
        Some(media),
        "current generation with matching title and coords returns the current media"
    );
    assert_eq!(
        ctl.nav_completion_media(8, "Dark", (1, 2)),
        None,
        "stale generation never resolves to the current media"
    );
    assert_eq!(
        ctl.nav_completion_media(7, "Other", (1, 2)),
        None,
        "title mismatch never resolves to the current media"
    );
    assert_eq!(
        ctl.nav_completion_media(7, "Dark", (1, 3)),
        None,
        "coords mismatch never resolves to the current media"
    );
    assert_eq!(
        ctl.nav_completion_media(7, "Dark", (2, 2)),
        None,
        "a different season also mismatches the coords"
    );
    ctl.player_media = None;
    assert_eq!(
        ctl.nav_completion_media(7, "Dark", (1, 2)),
        None,
        "no current media resolves to nothing"
    );
}

#[test]
fn player_ctl_apply_episode_nav_flags_only_on_match() {
    let mut ctl = player_shell_state_fixture();
    ctl.serve_generation = 7;
    ctl.player_media = Some(autoplay_series_ref(Some("S01E02")));
    ctl.ui = PlayerUiState {
        has_next_episode: false,
        has_prev_episode: true,
        ..PlayerUiState::default()
    };
    for (generation, title, coords, why) in [
        (8_u64, "Dark", (1_u32, 2_u32), "stale generation"),
        (7, "Other", (1, 2), "title mismatch"),
        (7, "Dark", (1, 3), "coords mismatch"),
    ] {
        assert!(
            !ctl.apply_episode_nav_flags(generation, title, coords, (true, false)),
            "{why} does not apply"
        );
        assert_eq!(
            (ctl.ui.has_next_episode, ctl.ui.has_prev_episode),
            (false, true),
            "{why} leaves the ui flags unchanged"
        );
    }
    ctl.player_media = None;
    assert!(
        !ctl.apply_episode_nav_flags(7, "Dark", (1, 2), (true, false)),
        "no current media does not apply"
    );
    assert_eq!(
        (ctl.ui.has_next_episode, ctl.ui.has_prev_episode),
        (false, true),
        "no current media leaves the ui flags unchanged"
    );
    ctl.player_media = Some(autoplay_series_ref(Some("S01E02")));
    assert!(
        ctl.apply_episode_nav_flags(7, "Dark", (1, 2), (true, false)),
        "matching generation, title and coords applies"
    );
    assert_eq!(
        (ctl.ui.has_next_episode, ctl.ui.has_prev_episode),
        (true, false),
        "flags are written verbatim on a match"
    );
    assert!(
        ctl.apply_episode_nav_flags(7, "Dark", (1, 2), (false, true)),
        "a second match applies again"
    );
    assert_eq!(
        (ctl.ui.has_next_episode, ctl.ui.has_prev_episode),
        (false, true),
        "flags are replaced, not OR-ed, on each apply"
    );
}

#[test]
fn autoplay_episode_coords_need_a_series_episode_label() {
    assert_eq!(
        autoplay_episode_coords(&autoplay_series_ref(Some("S01E02"))),
        Some((1, 2))
    );
    assert_eq!(
        autoplay_episode_coords(&autoplay_series_ref(Some("S02E10"))),
        Some((2, 10))
    );
    assert_eq!(autoplay_episode_coords(&autoplay_series_ref(None)), None);
    assert_eq!(
        autoplay_episode_coords(&autoplay_series_ref(Some("S01"))),
        None
    );
    let mut movie = autoplay_series_ref(Some("S01E02"));
    movie.kind = MediaKind::Movie;
    assert_eq!(autoplay_episode_coords(&movie), None);
}

#[test]
fn episode_media_ref_mirrors_details_next_up_construction() {
    let base = autoplay_series_ref(Some("S01E02"));
    let next = episode_service::episode_media_ref(&base, 2, 1);
    assert_eq!(next.title, "Dark", "clean series title is kept");
    assert_eq!(next.episode_label.as_deref(), Some("S02E01"));
    assert_eq!(next.play_target.as_deref(), Some("Dark s02e01"));
    assert_eq!(next.id, base.id, "same series identity as details rows");
}

#[test]
fn episode_media_ref_preserves_punctuation_in_serve_query() {
    let mut base = autoplay_series_ref(Some("S01E01"));
    base.title = "The O.C.".to_string();
    let next = episode_service::episode_media_ref(&base, 2, 1);
    let target = next
        .play_target
        .as_deref()
        .expect("autoplay ref carries a title target");
    assert_eq!(target, "The O.C. s02e01");
    let (query, season, episode) = playr::backend::release::query_episode(target);
    assert_eq!(query, "The O.C.", "punctuation survives the serve query");
    assert_eq!((season, episode), (Some(2), Some(1)));
}

#[test]
fn episode_nav_flags_from_loaded_list_only() {
    use crate::services::episode_service::{EpisodeView, SeasonEpisodes, SeriesEpisodes};
    let view = |season: u32, episode: u32| EpisodeView {
        season,
        episode,
        title: None,
        watched: false,
        image: None,
        runtime: None,
    };
    let series = SeriesEpisodes {
        show_name: "Dark".to_string(),
        show_id: 1,
        poster_url: None,
        seasons: vec![
            SeasonEpisodes {
                season: 1,
                episodes: vec![view(1, 1), view(1, 2)],
            },
            SeasonEpisodes {
                season: 2,
                episodes: vec![view(2, 1)],
            },
        ],
    };
    assert_eq!(episode_nav_flags_from_list(&series, 1, 1), (true, false));
    assert_eq!(episode_nav_flags_from_list(&series, 1, 2), (true, true));
    assert_eq!(episode_nav_flags_from_list(&series, 2, 1), (false, true));
    let empty = SeriesEpisodes {
        seasons: vec![],
        ..series.clone()
    };
    assert_eq!(episode_nav_flags_from_list(&empty, 1, 1), (false, false));
}
