use super::super::super::services::MediaKind;
use super::*;

#[cfg(feature = "vistora-tests")]
use super::super::super::services::ratings_service::RatingValue;

#[cfg(feature = "vistora-tests")]
fn collections_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::CollectionsState {
    use gpui_kit::AppContext as _;

    struct FixtureView;
    impl gpui_kit::Render for FixtureView {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            gpui_kit::div()
        }
    }

    let mut created = None;
    let _handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
        |window, cx| {
            let view = cx.new(|_| FixtureView);
            created = Some((
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
            ));
            gpui_kit::base::Root::new(view, window, cx)
        },
    );
    let (collection_new_name_input, collection_rename_input) = created.expect("window builder ran");
    super::CollectionsState {
        collections: vec![Collection {
            id: "stale".to_string(),
            name: "Stale".to_string(),
            members: Vec::new(),
            created_at: None,
        }],
        collections_rev: 3,
        summaries_cache: std::cell::RefCell::new(None),
        members_cache: std::cell::RefCell::new(None),
        ratings: vec![RatingItem {
            id: "stale-1".to_string(),
            title: "Stale One".to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: Some(2001),
            play_target: Some("Stale One".to_string()),
            tmdb_id: None,
            genres: Vec::new(),
            episode_label: None,
            value: RatingValue::Like,
        }],
        ratings_rev: 7,
        selected_collection: None,
        collection_new_name_input,
        collection_rename_input,
        collection_rename_target: None,
        collection_delete_target: None,
        mutation_in_flight: false,
    }
}

mod caches;
mod state_updates;
