//! Feature-gated UI-test catalog fixtures and injectors for `VistoraView`.

use gpui_kit::Context;

use super::super::app::VistoraView;
use super::super::services::{MediaKind, MediaRef};
use super::super::state::search_state::SearchState;

/// Kind tag for catalog rows injected by UI integration tests.
#[cfg(feature = "vistora-tests")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestCatalogKind {
    /// Movie catalog row.
    Movie,
    /// Series catalog row.
    Series,
}

/// One catalog row supplied by UI tests in place of a TMDB fetch.
#[cfg(feature = "vistora-tests")]
#[derive(Debug, Clone)]
pub struct TestCatalogRow {
    /// Stable media id.
    pub id: String,
    /// Display title.
    pub title: String,
    /// Structured kind.
    pub kind: TestCatalogKind,
    /// Release year, when known.
    pub year: Option<i64>,
    /// Community rating, when known.
    pub rating: Option<f64>,
    /// Genre names.
    pub genres: Vec<String>,
}

#[cfg(feature = "vistora-tests")]
impl TestCatalogRow {
    /// Build one injected catalog row.
    #[must_use]
    pub fn new(id: &str, title: &str, kind: TestCatalogKind) -> Self {
        Self {
            id: id.to_string(),
            title: title.to_string(),
            kind,
            year: None,
            rating: None,
            genres: Vec::new(),
        }
    }

    /// Attach a release year.
    #[must_use]
    pub const fn with_year(mut self, year: i64) -> Self {
        self.year = Some(year);
        self
    }

    /// Attach a community rating.
    #[must_use]
    pub const fn with_rating(mut self, rating: f64) -> Self {
        self.rating = Some(rating);
        self
    }

    /// Attach genre names.
    #[must_use]
    pub fn with_genres(mut self, genres: &[&str]) -> Self {
        self.genres = genres.iter().map(ToString::to_string).collect();
        self
    }
}

/// Catalog pools injected by UI tests (no network): trending movies/TV,
/// popular movies (recommendation pool only) and popular TV.
#[cfg(feature = "vistora-tests")]
#[derive(Debug, Clone, Default)]
pub struct TestCatalogSeed {
    /// Trending movie rows.
    pub trending_movies: Vec<TestCatalogRow>,
    /// Trending TV rows.
    pub trending_tv: Vec<TestCatalogRow>,
    /// Popular movie rows (feeds Home's recommendation pool).
    pub popular_movies: Vec<TestCatalogRow>,
    /// Popular TV rows.
    pub popular_tv: Vec<TestCatalogRow>,
}

/// Remote Movies source selected by a UI test fixture.
#[cfg(feature = "vistora-tests")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TestExploreSource {
    /// TMDB trending titles.
    #[default]
    Trending,
    /// TMDB popular titles.
    Popular,
}

/// Injected remote Explore state for UI tests (no network request).
#[cfg(feature = "vistora-tests")]
#[derive(Debug, Clone, Default)]
pub struct TestExploreRemoteSeed {
    /// Remote source to show.
    pub source: TestExploreSource,
    /// Accumulated rows for the source.
    pub rows: Vec<TestCatalogRow>,
    /// Highest loaded 1-based page (zero with no rows).
    pub page: u32,
    /// Server-reported total pages.
    pub total_pages: u32,
    /// Whether the initial/next fetch should render loading.
    pub loading: bool,
    /// Optional fetch failure note.
    pub error: Option<String>,
}

#[cfg(feature = "vistora-tests")]
fn test_catalog_media(row: TestCatalogRow) -> MediaRef {
    MediaRef {
        id: row.id,
        title: row.title,
        kind: match row.kind {
            TestCatalogKind::Movie => MediaKind::Movie,
            TestCatalogKind::Series => MediaKind::Series,
        },
        source_label: "TMDB".to_string(),
        year: row.year,
        rating: row.rating,
        genres: row.genres,
        available: true,
        ..MediaRef::default()
    }
}

/// Counts of Home's derived rows (test/UI-state access).
#[cfg(feature = "vistora-tests")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestHomeCounts {
    /// Derived hero slides.
    pub hero_slides: usize,
    /// Derived Continue Watching items.
    pub continue_items: usize,
    /// Derived Recently added movie items.
    pub recently_added_movies: usize,
    /// Derived Recently added episode items.
    pub recently_added_episodes: usize,
    /// Derived Recommended items.
    pub recommended_items: usize,
    /// Seeded collections.
    pub collections: usize,
}

#[cfg(feature = "vistora-tests")]
impl VistoraView {
    /// Current counts of Home's derived rows (test/UI-state access).
    #[must_use]
    pub fn home_section_counts(&self) -> TestHomeCounts {
        let derivations = self.home_derivations();
        TestHomeCounts {
            hero_slides: derivations.hero_slides.len(),
            continue_items: derivations.continue_items.len(),
            recently_added_movies: derivations.recently_added_movies.len(),
            recently_added_episodes: derivations.recently_added_episodes.len(),
            recommended_items: derivations.recommended_items.len(),
            collections: self.collections_ctl.collections.len(),
        }
    }

    /// Details page's selected media title (test/UI-state access).
    #[must_use]
    pub fn details_media_title(&self) -> Option<&str> {
        self.details_ctl
            .selected
            .as_ref()
            .map(|media| media.title.as_str())
    }

    /// Whether the selected series' episode load finished (ready or
    /// failed; test/UI-state access).
    #[must_use]
    pub const fn details_episodes_finished(&self) -> bool {
        !matches!(
            self.details_ctl.episodes_state,
            super::super::state::details_state::EpisodesState::Idle
                | super::super::state::details_state::EpisodesState::Loading
        )
    }

    /// Install one catalog search result built from a raw release name
    /// (through the real parser + `to_media_ref` path) as the ready search
    /// state for `query`; returns the result id for element lookup.
    pub fn inject_search_release(
        &mut self,
        query: &str,
        release: &str,
        cx: &mut Context<Self>,
    ) -> String {
        let media = super::super::services::search_service::test_media_ref_from_release(
            release,
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=fixture",
        );
        let media_id = media.id.clone();
        self.search_ctl.results = vec![media];
        self.search_ctl.state = SearchState::Ready {
            query: query.to_string(),
            kind: "Title search · Local Library first, then catalog".to_string(),
        };
        self.search_ctl.bump_revision();
        self.library_ctl.bump_pool_rev();
        cx.notify();
        media_id
    }

    /// Apply a deterministic loaded episode list to the selected series
    /// (test-only; no `TVMaze` request). Returns whether it applied.
    pub fn inject_details_episodes(
        &mut self,
        episodes: &[(&str, u32, u32)],
        watched: &[(u32, u32)],
        cx: &mut Context<Self>,
    ) -> bool {
        use std::collections::{BTreeMap, HashMap};

        use super::super::services::episode_service::{
            EpisodeView, SeasonEpisodes, SeriesEpisodes,
        };

        let Some(selected) = self.details_ctl.selected.clone() else {
            return false;
        };
        let mut grouped: BTreeMap<u32, Vec<(u32, EpisodeView)>> = BTreeMap::new();
        for (title, season, episode) in episodes {
            grouped.entry(*season).or_default().push((
                *episode,
                EpisodeView {
                    season: *season,
                    episode: *episode,
                    title: Some((*title).to_string()),
                    watched: watched.contains(&(*season, *episode)),
                    image: None,
                    runtime: None,
                },
            ));
        }
        let seasons = grouped
            .into_iter()
            .map(|(season, mut rows)| {
                rows.sort_by_key(|(number, _)| *number);
                SeasonEpisodes {
                    season,
                    episodes: rows.into_iter().map(|(_, row)| row).collect(),
                }
            })
            .collect();
        let series = SeriesEpisodes {
            show_name: selected.title.clone(),
            show_id: 1,
            poster_url: None,
            seasons,
        };
        let applied = self.details_ctl.apply_episodes_result(
            &selected.title,
            Ok(series),
            None,
            HashMap::new(),
        );
        if applied {
            cx.notify();
        }
        applied
    }

    /// Whether the shell's memory-only TMDB-key snapshot is set (test access).
    #[must_use]
    pub fn test_has_tmdb_key(&self) -> bool {
        self.has_tmdb_key_snapshot()
    }

    /// Number of retained replaceable task handles (debounce/status slots;
    /// fire-and-forget tasks are detached, never accumulated). Test access.
    #[must_use]
    pub fn test_retained_task_slots(&self) -> usize {
        usize::from(self.search_debounce_task.is_some()) + usize::from(self.status_task.is_some())
    }

    /// Whether the search debounce timer is currently armed (test access).
    #[must_use]
    pub const fn test_search_debounce_armed(&self) -> bool {
        self.search_debounce_task.is_some()
    }

    /// Drive the Explore "load more" event handler directly (test seam).
    pub fn test_trigger_explore_load_more(&mut self, cx: &mut Context<Self>) {
        self.load_more_explore(cx);
    }

    /// Install injected catalog rows in place of a TMDB fetch (test-only;
    /// no network request is made).
    pub fn inject_catalog_rows(&mut self, seed: TestCatalogSeed, cx: &mut Context<Self>) {
        let convert =
            |rows: Vec<TestCatalogRow>| rows.into_iter().map(test_catalog_media).collect();
        self.trending_ctl.apply_trending(
            convert(seed.trending_movies),
            convert(seed.trending_tv),
            convert(seed.popular_movies),
            convert(seed.popular_tv),
        );
        self.library_ctl.bump_pool_rev();
        cx.notify();
    }

    /// Whether the Movies filters popover is open (test access).
    #[must_use]
    pub const fn explore_filters_visible(&self) -> bool {
        self.explore_ctl.explore_filters_visible
    }

    /// Current search-within filter text (test access).
    #[must_use]
    pub fn explore_query_text(&self) -> &str {
        &self.explore_ctl.catalog_filters.query
    }

    /// Retained search-within field value (test access).
    #[must_use]
    pub fn explore_query_field_value(&self, cx: &gpui_kit::App) -> String {
        self.explore_ctl.explore_query.read(cx).value().to_string()
    }

    /// Install an injected remote-source state (test-only; no network
    /// request is made): source, accumulated rows/pages, loading/error.
    pub fn inject_explore_remote(&mut self, seed: TestExploreRemoteSeed, cx: &mut Context<Self>) {
        use super::super::services::catalog_service::ExploreSource;

        self.explore_ctl.explore_source = match seed.source {
            TestExploreSource::Trending => ExploreSource::Trending,
            TestExploreSource::Popular => ExploreSource::Popular,
        };
        self.explore_ctl.explore_generation = self.explore_ctl.explore_generation.wrapping_add(1);
        self.explore_ctl.explore_loading_more = false;
        self.explore_ctl.explore_catalog.reset();
        let rows: Vec<MediaRef> = seed.rows.into_iter().map(test_catalog_media).collect();
        if !rows.is_empty() {
            let page = seed.page.max(1);
            let total_pages = seed.total_pages.max(page);
            self.explore_ctl
                .explore_catalog
                .append_page(page, total_pages, rows);
        }
        self.explore_ctl.explore_remote_state = if seed.loading {
            super::super::components::states::LoadState::Loading
        } else {
            super::super::components::states::LoadState::Ready
        };
        self.explore_ctl.explore_load_error = seed.error;
        self.library_ctl.bump_pool_rev();
        cx.notify();
    }

    /// Current text-scale percentage from the saved accessibility settings.
    #[must_use]
    pub const fn test_text_scale_percent(&self) -> u32 {
        self.settings_ctl.settings.accessibility.text_scale_percent
    }

    /// Whether high contrast is enabled in the accessibility settings.
    #[must_use]
    pub const fn test_high_contrast(&self) -> bool {
        self.settings_ctl.settings.accessibility.high_contrast
    }

    /// Persisted reduce-motion mode label (`system`, `reduced`, or `full`).
    #[must_use]
    pub const fn test_reduce_motion_mode(&self) -> &'static str {
        self.settings_ctl
            .settings
            .accessibility
            .reduce_motion
            .as_str()
    }

    /// Shortcut preset id (`default`, `mpv`, or `vlc`).
    #[must_use]
    pub const fn test_shortcut_preset(&self) -> &'static str {
        self.settings_ctl.settings.shortcuts.preset().as_str()
    }

    /// Display labels for one action's active bindings.
    #[must_use]
    pub fn test_shortcut_binding_labels(&self, action_id: &str) -> Vec<String> {
        use crate::services::playback::player_keymap::{KeyChord, ShortcutAction};

        let Some(action) = ShortcutAction::from_id(action_id) else {
            return Vec::new();
        };
        self.settings_ctl
            .settings
            .shortcuts
            .bindings_for(action)
            .iter()
            .map(KeyChord::label)
            .collect()
    }

    /// Action id currently waiting for a key capture, if any.
    #[must_use]
    pub fn test_shortcut_capture(&self) -> Option<String> {
        self.settings_ctl
            .shortcuts_editing
            .capture_action()
            .map(crate::services::playback::player_keymap::ShortcutAction::id)
    }

    /// Feedback kind label and message shown in the shortcuts settings panel.
    #[must_use]
    pub fn test_shortcut_feedback(&self) -> Option<(&'static str, String)> {
        self.settings_ctl
            .shortcuts_editing
            .feedback()
            .map(|feedback| {
                let kind = match feedback.kind {
                    crate::state::player_shortcuts::ShortcutFeedbackKind::Info => "info",
                    crate::state::player_shortcuts::ShortcutFeedbackKind::Conflict => "conflict",
                    crate::state::player_shortcuts::ShortcutFeedbackKind::Error => "error",
                };
                (kind, feedback.text.clone())
            })
    }

    /// Whether the player shortcuts overlay is open.
    #[must_use]
    pub const fn test_shortcuts_overlay_open(&self) -> bool {
        self.shortcuts_overlay_open
    }

    /// Retained share-dialog path input (test access).
    #[must_use]
    pub fn downloads_share_input(
        &self,
    ) -> gpui_kit::Entity<gpui_kit::component::input::InputState> {
        self.downloads_ctl.share_input.clone()
    }

    /// Retained export-dialog path input (test access).
    #[must_use]
    pub fn downloads_export_input(
        &self,
    ) -> gpui_kit::Entity<gpui_kit::component::input::InputState> {
        self.downloads_ctl.export_input.clone()
    }

    /// Download entry ids in display order (test/UI-state access).
    #[must_use]
    pub fn downloads_entry_ids(&self) -> Vec<String> {
        self.downloads_ctl
            .entries
            .iter()
            .map(|entry| entry.id.clone())
            .collect()
    }

    /// Active share ids in display order (test/UI-state access).
    #[must_use]
    pub fn downloads_share_ids(&self) -> Vec<String> {
        self.downloads_ctl
            .shares
            .iter()
            .map(|share| share.id.clone())
            .collect()
    }

    /// Persisted transfer limit preferences (test/UI-state access).
    #[must_use]
    pub const fn downloads_transfer_limits(&self) -> (u32, u32) {
        (
            self.settings_ctl.settings.download_limit_bps,
            self.settings_ctl.settings.upload_limit_bps,
        )
    }

    /// Seeding policy as its persisted label (test/UI-state access).
    #[must_use]
    pub const fn downloads_seeding_policy_label(&self) -> &'static str {
        self.settings_ctl.settings.seeding_policy.as_str()
    }

    /// Ids of downloads with an active stored-torrent seed (test/UI-state access).
    #[must_use]
    pub fn downloads_active_seed_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.downloads_ctl.active_seeds.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// Ids of downloads currently showing a seeding prompt (test/UI-state access).
    #[must_use]
    pub fn downloads_prompt_ids(&self) -> Vec<String> {
        self.downloads_ctl
            .entries
            .iter()
            .filter(|entry| entry.seeding_prompt)
            .map(|entry| entry.id.clone())
            .collect()
    }

    /// Inject checking and seeding download rows for headless rendering tests.
    pub fn test_inject_transfer_rows(&mut self, folder: &std::path::Path, cx: &mut Context<Self>) {
        use super::super::services::downloads_service::TorrentSessionMeta;
        use super::super::state::downloads_state::{
            DownloadEntry, DownloadKind, DownloadOrigin, DownloadStatus,
        };
        if self
            .downloads_ctl
            .entries
            .iter()
            .any(|entry| entry.id == "checkrow")
        {
            return;
        }
        let magnet = format!("magnet:?xt=urn:btih:{}", "c".repeat(40));
        let seeding_path = folder.join("Seeding.Film.mkv");
        self.downloads_ctl.entries.push(DownloadEntry {
            id: "checkrow".to_string(),
            title: "Checking Film".to_string(),
            origin: DownloadOrigin::Magnet {
                magnet: magnet.clone(),
            },
            kind: DownloadKind::Torrent,
            season: None,
            episode: None,
            episode_label: None,
            poster_path: None,
            folder: folder.to_path_buf(),
            status: DownloadStatus::Checking {
                progress_bytes: 4 * 1024 * 1024,
                total_bytes: 10 * 1024 * 1024,
            },
            session: TorrentSessionMeta::default(),
            seeding_prompt: false,
        });
        self.downloads_ctl.entries.push(DownloadEntry {
            id: "seedrow".to_string(),
            title: "Seeding Film".to_string(),
            origin: DownloadOrigin::Magnet { magnet },
            kind: DownloadKind::Torrent,
            season: None,
            episode: None,
            episode_label: None,
            poster_path: None,
            folder: folder.to_path_buf(),
            status: DownloadStatus::Seeding {
                path: seeding_path.clone(),
                total_bytes: 20 * 1024 * 1024,
                uploaded_bytes: 5 * 1024 * 1024,
                upload_bps: 512 * 1024,
                peers: Some(2),
            },
            session: TorrentSessionMeta {
                completed_path: Some(seeding_path),
                ..TorrentSessionMeta::default()
            },
            seeding_prompt: false,
        });
        cx.notify();
    }

    /// Vertical scroll offset of the shortcuts overlay body.
    #[must_use]
    pub fn test_shortcuts_overlay_scroll_y(&self) -> f32 {
        self.shortcuts_overlay_scroll.offset().y.as_f32()
    }
}
