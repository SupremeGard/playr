use std::collections::{BTreeMap, BTreeSet};

use crate::components::poster_card::{OpenHandler, PlayHandler, WatchlistHandler};
use crate::components::sidebar::SelectHandler;
use crate::components::states::LoadState;
use crate::services::MediaRef;
use crate::services::library_service::ScanReport;

pub(crate) struct TvShowsRenderInputs<'a> {
    pub(crate) library: &'a [MediaRef],
    pub(crate) library_state: &'a LoadState,
    pub(crate) scan_report: &'a ScanReport,
    pub(crate) watched_episodes: &'a BTreeMap<String, BTreeSet<(u32, u32)>>,
    pub(crate) trending_tv: &'a [MediaRef],
    pub(crate) popular_tv: &'a [MediaRef],
    pub(crate) trending_loading: bool,
    pub(crate) has_tmdb_key: bool,
    pub(crate) viewport_width: f32,
    pub(crate) columns: usize,
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) on_open: OpenHandler,
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    pub(crate) on_play: PlayHandler,
    pub(crate) on_navigate: SelectHandler,
}

pub(super) struct TvCardHandlers<'a> {
    pub(super) columns: usize,
    pub(super) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(super) on_open: &'a OpenHandler,
    pub(super) on_toggle_watchlist: &'a WatchlistHandler,
    pub(super) on_play: &'a PlayHandler,
}
