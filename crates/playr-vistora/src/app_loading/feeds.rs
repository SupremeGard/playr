use gpui_kit::{AppContext as _, Context};

use super::super::app::VistoraView;
use super::super::components::states::LoadState;
use super::super::services::catalog_service::ExploreSource;
use super::super::services::diagnostics_service;
use super::super::services::{
    MediaRef, artwork_service, history_service, metadata_service, visibility_service,
};
use super::super::state::explore_state::{FetchApplied, FetchGate, LoadMorePlan};

impl VistoraView {
    pub(crate) fn load_trending(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        let visibility = self.profiles_ctl.visibility;
        let ctx = self.profiles_ctl.profile_ctx_or_fallback();
        let has_key = self.has_tmdb_key_snapshot();
        let task = cx.spawn(async move |this, cx| {
            let (movies, tv, popular_movies, popular_tv) = cx
                .background_spawn(async move {
                    if !has_key {
                        return (Vec::new(), Vec::new(), Vec::new(), Vec::new());
                    }
                    let convert = |titles: Vec<metadata_service::TmdbTitle>| {
                        titles
                            .into_iter()
                            .filter(|title| {
                                visibility_service::tmdb_title_is_visible(title, visibility)
                            })
                            .take(12)
                            .map(|title| {
                                let poster = title
                                    .poster_url
                                    .as_deref()
                                    .and_then(|url| artwork_service::fetch(&ctx, url));
                                MediaRef::from_tmdb(&title, poster, None)
                            })
                            .collect::<Vec<_>>()
                    };
                    (
                        convert(metadata_service::trending(&ctx, "movie")),
                        convert(metadata_service::trending(&ctx, "tv")),
                        convert(metadata_service::popular(&ctx, "movie")),
                        convert(metadata_service::popular(&ctx, "tv")),
                    )
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.trending_ctl
                    .apply_trending(movies, tv, popular_movies, popular_tv);
                view.library_ctl.bump_pool_rev();
                cx.notify();
            });
        });
        task.detach();
    }

    pub(crate) fn select_explore_source(&mut self, source: ExploreSource, cx: &mut Context<Self>) {
        self.explore_ctl.switch_source(source);
        if source.is_remote() {
            self.start_explore_fetch(1, false, cx);
        }
        cx.notify();
    }

    pub(crate) fn load_more_explore(&mut self, cx: &mut Context<Self>) {
        let has_key = self.has_tmdb_key_snapshot();
        match self.explore_ctl.load_more_plan(has_key) {
            Some(LoadMorePlan::FirstPage) => {
                self.start_explore_fetch(1, false, cx);
            }
            Some(LoadMorePlan::Next(page)) => {
                self.start_explore_fetch(page, true, cx);
            }
            None => {}
        }
    }

    pub(crate) fn start_explore_fetch(
        &mut self,
        page: u32,
        load_more: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(ctx) = self.profile_ctx().cloned() else {
            if matches!(
                self.explore_ctl.begin_remote_fetch(false, load_more),
                FetchGate::NoKey
            ) {
                cx.notify();
            }
            return;
        };
        let has_key = self.has_tmdb_key_snapshot();
        let (generation, reset) = match self.explore_ctl.begin_remote_fetch(has_key, load_more) {
            FetchGate::NotRemote => return,
            FetchGate::NoKey => {
                cx.notify();
                return;
            }
            FetchGate::Begin { generation, reset } => (generation, reset),
        };
        if reset {
            self.library_ctl.bump_pool_rev();
        }
        let source = self.explore_ctl.explore_source;
        let media_types = source.tmdb_media_types(self.explore_ctl.catalog_filters.kind);
        let visibility = self.profiles_ctl.visibility;
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let mut items: Vec<MediaRef> = Vec::new();
                    let mut total_pages = page;
                    let mut any_ok = false;
                    for media_type in media_types {
                        let fetched = match source {
                            ExploreSource::Trending => {
                                metadata_service::trending_page(&ctx, media_type, page)
                            }
                            ExploreSource::Popular => {
                                metadata_service::popular_page(&ctx, media_type, page)
                            }
                            ExploreSource::Library => None,
                        };
                        if let Some(fetched) = fetched {
                            any_ok = true;
                            total_pages = total_pages.max(fetched.total_pages);
                            for title in fetched.titles {
                                if !visibility_service::tmdb_title_is_visible(&title, visibility) {
                                    continue;
                                }
                                let poster = title
                                    .poster_url
                                    .as_deref()
                                    .and_then(|url| artwork_service::fetch(&ctx, url));
                                items.push(MediaRef::from_tmdb(&title, poster, None));
                            }
                        }
                    }
                    if any_ok {
                        Ok((items, total_pages, page))
                    } else {
                        Err(())
                    }
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                match view.explore_ctl.apply_fetch_outcome(generation, result) {
                    FetchApplied::Stale => return,
                    FetchApplied::Complete => view.library_ctl.bump_pool_rev(),
                    FetchApplied::Failed => {}
                }
                cx.notify();
            });
        });
        task.detach();
    }

    pub(crate) fn load_diagnostics(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        let player = self.settings_ctl.settings.player.clone();
        let ytdlp_bin = self
            .settings_ctl
            .settings
            .ytdlp_bin
            .clone()
            .unwrap_or_default();
        let library_dirs = self.settings_ctl.settings.library_dirs.clone();
        let vpn_iface = self.settings_ctl.settings.vpn_iface.clone();
        let webview_outcome = self.player_ctl.backend.build_outcome();
        let torrent_summary = self.player_ctl.served_live_stats.as_ref().and_then(|cell| {
            let snapshot = cell
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            snapshot.map(|stats| {
                diagnostics_service::torrent_live_summary(
                    stats.progress_bytes,
                    stats.total_bytes,
                    stats.live_peers,
                    stats.finished,
                )
            })
        });
        let ctx = self.profiles_ctl.profile_ctx_or_fallback();
        let task = cx.spawn(async move |this, cx| {
            let diag = cx
                .background_spawn(async move {
                    diagnostics_service::collect_with(
                        &diagnostics_service::DiagnosticsProbeInputs {
                            ctx: &ctx,
                            player: &player,
                            ytdlp_bin: &ytdlp_bin,
                            library_dirs: &library_dirs,
                            vpn_iface: vpn_iface.as_deref(),
                            webview_outcome: &webview_outcome,
                            torrent_summary: torrent_summary.as_deref(),
                        },
                    )
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.details_ctl.diagnostics = Some(diag);
                cx.notify();
            });
        });
        task.detach();
    }

    pub(crate) fn load_history(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            self.history_ctl.history_state = LoadState::Ready;
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let visibility = self.profiles_ctl.visibility;
        let task = cx.spawn(async move |this, cx| {
            let (items, viewing_resume) = cx
                .background_spawn(async move {
                    let mut items = history_service::list_recent(&ctx);
                    visibility_service::retain_visible_history_items(&mut items, visibility);
                    (items, history_service::load_viewing_resume(&ctx))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.history_ctl.apply_loaded_history(items);
                view.history_ctl.apply_loaded_viewing_resume(viewing_resume);
                let selected_title = view.details_ctl.selected.as_ref().map(|s| s.title.clone());
                let resume_positions = match selected_title {
                    Some(title) => history_service::resume_positions_from_items(
                        &view.history_ctl.history,
                        &title,
                    ),
                    None => std::collections::HashMap::new(),
                };
                view.details_ctl.selected_resume_positions = resume_positions;
                cx.notify();
            });
        });
        task.detach();
    }
}
