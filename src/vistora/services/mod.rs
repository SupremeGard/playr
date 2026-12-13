//! Application services: the only layer allowed to touch the playr backend.
//!
//! UI components receive the DTOs defined here and never see backend types
//! (`Hit`, `HistoryEntry`, …). Every blocking backend call (network, walks,
//! subprocesses) runs behind these functions so views can dispatch it to a
//! background executor and stay responsive.

pub mod artwork_service;
pub mod catalog_service;
pub mod diagnostics_service;
pub mod episode_service;
pub mod history_service;
pub mod library_service;
pub mod metadata_service;
pub mod playback_decision;
pub mod playback_service;
pub mod remux_service;
pub mod report_service;
pub mod search_service;
pub mod settings_service;
pub mod stream_format_service;
pub mod watchlist_service;

use std::path::PathBuf;

use gpui_kit::Global;

/// App-wide service handles, stored as a GPUI global at bootstrap.
#[derive(Clone, Default)]
pub struct AppServices {
    /// Quality cap (vertical pixels) applied to catalog searches.
    pub quality_cap: Option<u32>,
    /// Preferred subtitle language tag (`en`, `pt-BR`, …), when configured.
    pub subtitle_lang: Option<String>,
}

impl Global for AppServices {}

/// One playable-or-discoverable title as the UI sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaRef {
    /// Stable identity for element ids and watchlist keys (never a row index).
    pub id: String,
    /// Display title.
    pub title: String,
    /// Release year, when the source knows it.
    pub year: Option<i64>,
    /// `movie` or `series` as far as the source can tell.
    pub kind_label: String,
    /// Where this came from: `Local Library`, `Stream` or `Catalog`.
    pub source_label: String,
    /// Advertised height in pixels (`1080p` → `1080`), when known.
    pub quality: Option<u32>,
    /// Seed count for torrent-backed hits, when known.
    pub seeds: i64,
    /// Season/episode parsed from the release name, when present.
    pub episode_label: Option<String>,
    /// A target the playback service can hand to `run()` verbatim: a local
    /// path, a URL, a magnet, or a plain title. `None` means metadata only —
    /// the UI must not offer Play for it until playback confirms a source.
    pub play_target: Option<String>,
    /// Cached poster artwork on disk, resolved by artwork services.
    pub poster_path: Option<PathBuf>,
    /// Cached backdrop artwork on disk, when known.
    pub backdrop_path: Option<PathBuf>,
    /// Synopsis from metadata services (empty when unknown).
    pub overview: String,
    /// Community rating (TMDB `vote_average`), when known.
    pub rating: Option<f64>,
    /// Genre names from metadata services, when known.
    pub genres: Vec<String>,
    /// Top-billed cast names from metadata services, when known.
    pub cast: Vec<String>,
}

impl MediaRef {
    /// Convert a TMDB title into a UI reference. `play_target` is the
    /// plain title: metadata hits resolve through the same title path at
    /// play time (local library / `serve_title`, else external `run`
    /// title search), so the details page can offer Play immediately.
    #[must_use]
    pub fn from_tmdb(
        title: &metadata_service::TmdbTitle,
        poster_path: Option<PathBuf>,
        backdrop_path: Option<PathBuf>,
    ) -> Self {
        Self {
            id: format!("tmdb-{}-{}", title.media_type, title.id),
            title: title.title.clone(),
            year: title.year,
            kind_label: if title.media_type == "tv" {
                "series".to_string()
            } else {
                "movie".to_string()
            },
            source_label: "Catalog".to_string(),
            quality: None,
            seeds: 0,
            episode_label: None,
            play_target: Some(title.title.clone()),
            poster_path,
            backdrop_path,
            overview: title.overview.clone(),
            rating: if title.rating > 0.0 {
                Some(title.rating)
            } else {
                None
            },
            genres: title
                .genre_ids
                .iter()
                .filter_map(|id| metadata_service::genre_name(*id, &title.media_type))
                .map(ToString::to_string)
                .collect(),
            cast: title.cast.clone(),
        }
    }
}
