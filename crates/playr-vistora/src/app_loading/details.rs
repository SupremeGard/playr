use gpui_kit::{AppContext as _, Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{details_tmdb_media_type, parse_tmdb_id};
use super::super::navigation::Page;
use super::super::services::{
    MediaKind, MediaRef, artwork_service, display_title::clean_display_title, episode_service,
    history_service, library_service, metadata_service,
};

impl VistoraView {
    fn enrich_from_tmdb(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        if !self.has_tmdb_key_snapshot() {
            return;
        }
        let selected_id = media.id.clone();
        let parsed_id = parse_tmdb_id(&media.id);
        let title_query = clean_display_title(&media.title);
        if parsed_id.is_none() && title_query.is_empty() {
            return;
        }
        let year = media.year;
        let media_type = details_tmdb_media_type(media.kind);
        let task = cx.spawn(async move |this, cx| {
            let enriched = cx
                .background_spawn(async move {
                    let title = match parsed_id {
                        Some((kind, tmdb_id)) => metadata_service::details(&ctx, &kind, tmdb_id)?,
                        None => metadata_service::details_for_title(
                            &ctx,
                            &title_query,
                            year,
                            media_type,
                        )?,
                    };
                    let poster = title
                        .poster_url
                        .as_deref()
                        .and_then(|url| artwork_service::fetch(&ctx, url));
                    let backdrop = title
                        .backdrop_url
                        .as_deref()
                        .and_then(|url| artwork_service::fetch(&ctx, url));
                    Some(MediaRef::from_tmdb(&title, poster, backdrop))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if let Some(enriched) = enriched
                    && view.details_ctl.apply_enrichment(&selected_id, enriched)
                {
                    cx.notify();
                }
            });
        });
        task.detach();
    }

    pub(crate) fn open_details(
        &mut self,
        media: &MediaRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remember_current_location();
        let resume_positions =
            history_service::resume_positions_from_items(&self.history_ctl.history, &media.title);
        self.details_ctl.open(media, resume_positions);
        self.page = Page::Details;
        self.details_back_focus.focus(window, cx);
        cx.notify();
        if matches!(
            media.kind,
            MediaKind::Series | MediaKind::Season | MediaKind::Episode
        ) {
            self.spawn_details_episodes_load(media, cx);
        }
        self.enrich_from_tmdb(media, cx);
        if media.source_label != "Local Library" {
            let title = media.title.clone();
            let query_title = clean_display_title(&title);
            let settings_dirs = self.settings_ctl.settings.library_dirs.clone();
            let task = cx.spawn(async move |this, cx| {
                let bg_dirs = settings_dirs.clone();
                let found = cx
                    .background_spawn(async move {
                        library_service::find_local_with(&bg_dirs, &query_title)
                            .and_then(|local| local.play_target)
                    })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.details_ctl.apply_local_copy(&title, found) {
                        cx.notify();
                    }
                });
            });
            task.detach();
        }
    }

    pub(crate) fn spawn_details_episodes_load(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let title = media.title.clone();
        let query_title = clean_display_title(&title);
        let task = cx.spawn(async move |this, cx| {
            let bg_query_title = query_title.clone();
            let (result, poster, thumbnails) = cx
                .background_spawn(async move {
                    let watched = history_service::watched_episodes(&ctx, &bg_query_title);
                    match episode_service::load_episodes(&ctx, &bg_query_title, &watched) {
                        Ok(series) => {
                            let poster = series
                                .poster_url
                                .as_deref()
                                .and_then(|url| artwork_service::fetch(&ctx, url));
                            let thumbnails = episode_service::cached_episode_thumbnails(&series);
                            (Ok(series), poster, thumbnails)
                        }
                        Err(error) => (Err(error), None, std::collections::HashMap::new()),
                    }
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view
                    .details_ctl
                    .apply_episodes_result(&title, result, poster, thumbnails)
                {
                    cx.notify();
                }
            });
        });
        task.detach();
    }
}
