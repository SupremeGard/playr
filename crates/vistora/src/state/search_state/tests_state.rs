use super::*;

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_bump_revision_increments_returns_new_and_saturates(cx: &mut gpui_kit::TestAppContext) {
    let mut state = search_state_fixture(cx);
    assert_eq!(
        state.bump_revision(),
        1,
        "first bump returns the new revision"
    );
    assert_eq!(
        state.revision, 1,
        "state revision matches the returned value"
    );
    assert_eq!(state.bump_revision(), 2, "second bump increments again");
    assert_eq!(state.revision, 2, "state revision matches the second bump");

    state.revision = u64::MAX;
    assert_eq!(
        state.bump_revision(),
        u64::MAX,
        "bumping at u64::MAX saturates instead of wrapping"
    );
    assert_eq!(
        state.revision,
        u64::MAX,
        "saturated revision stays at u64::MAX"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_reset_to_idle_and_begin_loading_transition(cx: &mut gpui_kit::TestAppContext) {
    let mut state = search_state_fixture(cx);
    state.results = vec![explore_test_media("a", "A")];
    state.state = super::SearchState::Ready {
        query: "dune".to_string(),
        kind: "Title search".to_string(),
    };

    state.reset_to_idle();
    assert_eq!(
        state.state,
        super::SearchState::Idle,
        "reset_to_idle states Idle"
    );
    assert!(state.results.is_empty(), "reset_to_idle clears results");

    state.results = vec![explore_test_media("a", "A")];
    state.begin_loading("dune".to_string());
    assert_eq!(
        state.state,
        super::SearchState::Loading {
            query: "dune".to_string()
        },
        "begin_loading states Loading for the query"
    );
    assert!(state.results.is_empty(), "begin_loading clears results");
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_apply_direct_result_sets_hit_and_ready(cx: &mut gpui_kit::TestAppContext) {
    let mut state = search_state_fixture(cx);
    let query = "magnet:?xt=urn:btih:abc";
    state.apply_direct_result(query.to_string(), "Stream", MediaKind::ExternalRef);

    assert_eq!(state.results.len(), 1, "a direct result is a single hit");
    let hit = &state.results[0];
    assert_eq!(hit.id, query, "direct hit id is the query");
    assert_eq!(
        hit.title, "Magnet link",
        "magnet without dn uses the placeholder title"
    );
    assert_eq!(
        hit.play_target.as_deref(),
        Some(query),
        "direct hit play_target is the query"
    );
    assert_eq!(
        hit.source_label, "Stream",
        "direct hit source_label is the label"
    );
    assert_eq!(
        hit.kind,
        MediaKind::ExternalRef,
        "direct hit kind is the structured item kind"
    );
    assert_eq!(
        state.state,
        super::SearchState::Ready {
            query: query.to_string(),
            kind: "Direct target".to_string(),
        },
        "a direct result states Ready with the Direct target kind"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_apply_direct_result_magnet_dn_cleans_title_only(cx: &mut gpui_kit::TestAppContext) {
    let mut state = search_state_fixture(cx);
    let query = "magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=The.Odyssey.2026.1080p.WEB-DL&tr=udp%3A%2F%2Ftracker.example";
    state.apply_direct_result(query.to_string(), "Stream", MediaKind::ExternalRef);

    let hit = &state.results[0];
    assert_eq!(hit.title, "The Odyssey", "magnet dn is cleaned for display");
    assert_eq!(hit.id, query, "id keeps the raw magnet");
    assert_eq!(
        hit.play_target.as_deref(),
        Some(query),
        "play_target keeps the raw magnet"
    );
    assert_eq!(
        state.state,
        super::SearchState::Ready {
            query: query.to_string(),
            kind: "Direct target".to_string(),
        },
        "direct magnet state keeps the raw query"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_apply_direct_result_non_magnet_keeps_title(cx: &mut gpui_kit::TestAppContext) {
    let mut state = search_state_fixture(cx);
    let query = "https://example.com/watch?v=123";
    state.apply_direct_result(query.to_string(), "Stream", MediaKind::Generic);

    let hit = &state.results[0];
    assert_eq!(hit.title, query, "non-magnet title stays the query");
    assert_eq!(hit.id, query, "non-magnet id stays the query");
    assert_eq!(hit.play_target.as_deref(), Some(query));
    assert_eq!(
        state.state,
        super::SearchState::Ready {
            query: query.to_string(),
            kind: "Direct target".to_string(),
        }
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_apply_search_result_stale_ok_and_failed(cx: &mut gpui_kit::TestAppContext) {
    let mut state = search_state_fixture(cx);
    state.revision = 1;
    state.results = vec![explore_test_media("keep", "Keep")];
    state.state = super::SearchState::Loading {
        query: "dune".to_string(),
    };

    let applied = state.apply_search_result(
        0,
        "dune".to_string(),
        "Title search".to_string(),
        Ok(vec![explore_test_media("stale", "Stale")]),
    );
    assert_eq!(
        applied,
        super::SearchApplied::Stale,
        "a superseded revision applies as Stale"
    );
    assert_eq!(
        state.revision, 1,
        "a stale outcome leaves the revision alone"
    );
    assert_eq!(
        state.state,
        super::SearchState::Loading {
            query: "dune".to_string()
        },
        "a stale outcome leaves the loading state alone"
    );
    assert_eq!(
        state.results.len(),
        1,
        "a stale outcome keeps the prior results"
    );
    assert_eq!(
        state.results[0].id, "keep",
        "a stale outcome mutates nothing"
    );

    let applied = state.apply_search_result(
        1,
        "dune".to_string(),
        "Title search".to_string(),
        Ok(vec![explore_test_media("hit", "Hit")]),
    );
    assert_eq!(
        applied,
        super::SearchApplied::Ready,
        "a current Ok applies as Ready"
    );
    assert_eq!(state.results.len(), 1, "a Ready outcome installs the hits");
    assert_eq!(
        state.results[0].id, "hit",
        "a Ready outcome installs the fetched hit"
    );
    assert_eq!(
        state.state,
        super::SearchState::Ready {
            query: "dune".to_string(),
            kind: "Title search".to_string(),
        },
        "a Ready outcome states Ready with query and kind"
    );

    state.results = vec![explore_test_media("keep", "Keep")];
    state.state = super::SearchState::Loading {
        query: "dune".to_string(),
    };
    let applied = state.apply_search_result(
        1,
        "dune".to_string(),
        "Title search".to_string(),
        Err(crate::services::error::ServiceError::External(
            "boom".to_string(),
        )),
    );
    assert_eq!(
        applied,
        super::SearchApplied::Failed,
        "a current Err applies as Failed"
    );
    assert_eq!(
        state.state,
        super::SearchState::Failed {
            query: "dune".to_string(),
            message: "boom".to_string(),
        },
        "a Failed outcome states the error message"
    );
    assert_eq!(
        state.results.len(),
        1,
        "a Failed outcome keeps the prior results"
    );
    assert_eq!(
        state.results[0].id, "keep",
        "a Failed outcome mutates no results"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_recents_delegation_records_and_clears(cx: &mut gpui_kit::TestAppContext) {
    let mut state = search_state_fixture(cx);
    assert!(
        !state.record_explicit("dune", false),
        "a non-explicit submit records nothing"
    );
    assert!(
        state.recent.is_empty(),
        "non-explicit recording leaves recents empty"
    );

    assert!(
        state.record_explicit("dune", true),
        "an explicit submit records the query"
    );
    assert_eq!(
        state.recent,
        vec!["dune".to_string()],
        "the explicit query lands in recents"
    );

    assert!(
        state.clear_recents(),
        "clearing a non-empty list reports a change"
    );
    assert!(state.recent.is_empty(), "clear_recents empties the list");
    assert!(
        !state.clear_recents(),
        "clearing an empty list reports no change"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_set_recents_replaces_preset(cx: &mut gpui_kit::TestAppContext) {
    let mut state = search_state_fixture(cx);
    state.recent = vec!["stale".to_string()];

    state.set_recents(vec!["dune".to_string(), "arrival".to_string()]);

    assert_eq!(
        state.recent,
        vec!["dune".to_string(), "arrival".to_string()],
        "set_recents replaces the preset recents"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_apply_enrichment_merges_without_clearing_and_stale_is_ignored(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = search_state_fixture(cx);
    state.revision = 3;
    state.results = vec![MediaRef {
        id: "core".to_string(),
        title: "Alpha One".to_string(),
        year: Some(2001),
        kind: MediaKind::ExternalRef,
        play_target: Some("magnet:?xt=urn:btih:core".to_string()),
        ..MediaRef::default()
    }];
    state.state = super::SearchState::Ready {
        query: "alpha".to_string(),
        kind: "Title search".to_string(),
    };
    let enrichment = super::SearchEnrichment {
        tmdb_rows: vec![
            MediaRef {
                id: "tmdb-movie-1".to_string(),
                title: "Alpha One".to_string(),
                year: Some(2001),
                kind: MediaKind::Movie,
                play_target: Some("magnet:?xt=urn:btih:duplicate".to_string()),
                ..MediaRef::default()
            },
            MediaRef {
                id: "tmdb-movie-2".to_string(),
                title: "Beta".to_string(),
                year: Some(2002),
                kind: MediaKind::Movie,
                play_target: Some("magnet:?xt=urn:btih:two".to_string()),
                ..MediaRef::default()
            },
        ],
        poster_updates: HashMap::from([(
            "core".to_string(),
            super::SearchPosterUpdate {
                poster_path: Some(PathBuf::from("/tmp/core.jpg")),
                rating: Some(8.0),
            },
        )]),
    };

    assert_eq!(
        state.apply_search_enrichment(2, enrichment.clone()),
        super::SearchApplied::Stale,
        "stale enrichment is ignored"
    );
    assert_eq!(state.results.len(), 1, "stale enrichment adds nothing");
    assert!(state.results[0].poster_path.is_none());

    assert_eq!(
        state.apply_search_enrichment(3, enrichment),
        super::SearchApplied::Ready,
        "current enrichment applies"
    );
    assert!(
        matches!(&state.state, super::SearchState::Ready { query, .. } if query == "alpha"),
        "enrichment never clears or replaces the Ready state"
    );
    assert_eq!(state.results.len(), 2, "unique playable row appended");
    assert_eq!(state.results[0].id, "core", "core result stays first");
    assert_eq!(
        state.results[0].poster_path,
        Some(PathBuf::from("/tmp/core.jpg")),
        "core poster merged"
    );
    assert_eq!(state.results[0].rating, Some(8.0), "core rating merged");
    assert_eq!(state.results[1].id, "tmdb-movie-2");

    let overwrite = super::SearchEnrichment {
        tmdb_rows: Vec::new(),
        poster_updates: HashMap::from([(
            "core".to_string(),
            super::SearchPosterUpdate {
                poster_path: Some(PathBuf::from("/tmp/other.jpg")),
                rating: Some(9.9),
            },
        )]),
    };
    assert_eq!(
        state.apply_search_enrichment(3, overwrite),
        super::SearchApplied::Ready
    );
    assert_eq!(
        state.results[0].poster_path,
        Some(PathBuf::from("/tmp/core.jpg")),
        "existing poster is not overwritten"
    );
    assert_eq!(
        state.results[0].rating,
        Some(8.0),
        "existing rating is not overwritten"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_apply_enrichment_never_publishes_targetless_rows(cx: &mut gpui_kit::TestAppContext) {
    let mut state = search_state_fixture(cx);
    state.revision = 4;
    state.results = vec![MediaRef {
        id: "core".to_string(),
        title: "Alpha One".to_string(),
        year: Some(2001),
        kind: MediaKind::ExternalRef,
        play_target: Some("magnet:?xt=urn:btih:core".to_string()),
        ..MediaRef::default()
    }];
    state.state = super::SearchState::Ready {
        query: "alpha".to_string(),
        kind: "Title search".to_string(),
    };
    let enrichment = super::SearchEnrichment {
        tmdb_rows: vec![MediaRef {
            id: "tmdb-movie-3".to_string(),
            title: "Gamma".to_string(),
            year: Some(2003),
            kind: MediaKind::Movie,
            play_target: None,
            ..MediaRef::default()
        }],
        ..super::SearchEnrichment::default()
    };
    assert_eq!(
        state.apply_search_enrichment(4, enrichment),
        super::SearchApplied::Ready,
        "enrichment still applies poster updates and ready state"
    );
    assert_eq!(state.results.len(), 1, "targetless row is dropped");
    assert_eq!(state.results[0].id, "core", "only playable core stays");
    assert!(
        state
            .results
            .iter()
            .all(|media| media.play_target.is_some()),
        "targetless metadata rows are never published"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_bump_revision_cancels_previous_token(cx: &mut gpui_kit::TestAppContext) {
    let mut state = search_state_fixture(cx);
    let first = state.cancel_token();
    let rev = state.bump_revision();
    assert!(first.load(Ordering::Relaxed), "previous token cancelled");
    state.begin_loading("next".to_string());
    let second = state.cancel_token();
    assert!(
        !second.load(Ordering::Relaxed),
        "new search gets fresh token"
    );
    state.reset_to_idle();
    assert!(second.load(Ordering::Relaxed), "reset cancels active token");
    assert_eq!(rev, 1);
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_enrichment_recovers_failed_state_only_with_playable_rows(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = search_state_fixture(cx);
    state.revision = 5;
    state.results.clear();
    state.state = super::SearchState::Failed {
        query: "alpha".to_string(),
        message: "catalog backend failed".to_string(),
    };
    assert_eq!(
        state.apply_search_enrichment(5, super::SearchEnrichment::default()),
        super::SearchApplied::Stale,
        "empty enrichment leaves Failed honest"
    );
    assert!(
        matches!(&state.state, super::SearchState::Failed { message, .. } if message == "catalog backend failed"),
        "empty enrichment never converts Failed to blank Ready"
    );
    let targetless = super::SearchEnrichment {
        tmdb_rows: vec![MediaRef {
            id: "tmdb-movie-8".to_string(),
            title: "Metadata Only".to_string(),
            kind: MediaKind::Movie,
            play_target: None,
            ..MediaRef::default()
        }],
        ..super::SearchEnrichment::default()
    };
    assert_eq!(
        state.apply_search_enrichment(5, targetless),
        super::SearchApplied::Stale,
        "targetless-only enrichment leaves Failed honest"
    );
    assert!(
        matches!(&state.state, super::SearchState::Failed { message, .. } if message == "catalog backend failed"),
        "targetless enrichment never converts Failed to blank Ready"
    );
    assert!(
        state.results.is_empty(),
        "targetless enrichment publishes no rows"
    );
    let recovered = super::SearchEnrichment {
        tmdb_rows: vec![MediaRef {
            id: "playable-9".to_string(),
            title: "Recovered".to_string(),
            kind: MediaKind::ExternalRef,
            play_target: Some("magnet:?xt=urn:btih:recovered".to_string()),
            ..MediaRef::default()
        }],
        ..super::SearchEnrichment::default()
    };
    assert_eq!(
        state.apply_search_enrichment(5, recovered),
        super::SearchApplied::Ready,
        "playable enrichment rows clear Failed into Ready"
    );
    assert!(
        matches!(&state.state, super::SearchState::Ready { query, .. } if query == "alpha"),
        "recovered Ready keeps the query"
    );
    assert_eq!(state.results.len(), 1);
    assert_eq!(state.results[0].id, "playable-9");
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn search_apply_catalog_failure_surfaces_error_and_stale_is_ignored(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = search_state_fixture(cx);
    state.revision = 3;
    state.results.clear();
    assert_eq!(
        state.apply_search_failure(2, "dune".to_string(), "stale".to_string()),
        super::SearchApplied::Stale,
        "stale catalog failure is ignored"
    );
    assert_eq!(
        state.apply_search_failure(3, "dune".to_string(), "archive unavailable".to_string()),
        super::SearchApplied::Failed,
        "current catalog failure becomes Failed"
    );
    assert_eq!(
        state.state,
        super::SearchState::Failed {
            query: "dune".to_string(),
            message: "archive unavailable".to_string(),
        },
        "backend error text is preserved"
    );
}
