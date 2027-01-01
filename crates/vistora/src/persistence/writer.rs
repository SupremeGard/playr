use gpui_kit::AppContext as _;

use super::super::services::downloads_service;
use super::super::services::error::Result;
use super::super::services::profile::settings_service;
use super::super::services::ratings_service;
use super::super::services::watchlist_service;
use super::super::services::{ProfileContext, command_palette, history_service, search_recents};
use super::payload::{FlushMode, PersistPayload};
use super::queue::PersistQueue;

pub(super) fn default_write(ctx: &ProfileContext, payload: &PersistPayload) -> Result<()> {
    match payload {
        PersistPayload::Settings(settings) => settings_service::save(ctx, settings.as_ref()),
        PersistPayload::SearchRecents(recents) => search_recents::save(ctx, recents),
        PersistPayload::CommandRecents(recents) => command_palette::save(ctx, recents),
        PersistPayload::Watchlist(changes) => watchlist_service::apply_changes(ctx, changes),
        PersistPayload::Ratings(changes) => ratings_service::apply_changes(ctx, changes),
        PersistPayload::History(entries) => history_service::apply_plays(ctx, entries),
        PersistPayload::ViewingResume(updates) => {
            history_service::apply_viewing_resume_updates(ctx, updates)
        }
        PersistPayload::Downloads(entries) => downloads_service::save(ctx, entries),
    }
}

pub(crate) fn register_quit_flush(
    queue: PersistQueue,
    cx: &mut gpui_kit::Context<'_, super::super::app::VistoraView>,
) -> gpui_kit::Subscription {
    cx.on_app_quit(move |_view, cx| {
        let queue = queue.clone();
        let flush = cx.background_spawn(async move {
            if let Some((report, message)) = queue.flush_pending(FlushMode::Write) {
                tracing::warn!(?report, "pending state flush on quit failed: {message}");
            }
        });
        async move {
            flush.await;
        }
    })
}
