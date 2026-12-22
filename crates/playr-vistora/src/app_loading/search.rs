use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{AppContext as _, AsyncApp, Context, WeakEntity};

use super::super::app::VistoraView;
use super::super::app_helpers::{SEARCH_DEBOUNCE, search_debounce_should_fire};
use super::super::services::{MediaRef, ProfileContext, error::Result};
use super::super::state::search_state::{
    CatalogResolution, SearchApplied, SearchEnrichment, SearchSubmitPlan, TITLE_SEARCH_KIND,
    TitleSearchJob, enrich_title_search, plan_search_submit, resolve_title_catalog,
    run_title_search_catalog, run_title_search_local_with_cancel,
};

impl VistoraView {
    pub(crate) fn on_search_text_changed(&mut self, raw: &str, cx: &mut Context<Self>) {
        let revision = self.search_ctl.bump_revision();
        let query = raw.trim().to_string();
        self.cancel_search_debounce();
        if query.is_empty() {
            self.search_ctl.reset_to_idle();
            self.library_ctl.bump_pool_rev();
            cx.notify();
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            let _ = this.update(cx, |view, cx| {
                if !search_debounce_should_fire(
                    revision,
                    view.search_ctl.revision,
                    query.is_empty(),
                ) {
                    return;
                }
                view.submit_search(&query, false, cx);
            });
        });
        self.search_debounce_task = Some(task);
    }

    pub(crate) fn cancel_search_debounce(&mut self) {
        self.search_debounce_task.take();
    }

    pub(crate) fn submit_search(&mut self, raw: &str, explicit: bool, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        if explicit {
            self.cancel_search_debounce();
        }
        let query = match plan_search_submit(raw) {
            SearchSubmitPlan::Empty => return,
            SearchSubmitPlan::Direct {
                query,
                label,
                kind: media_kind,
            } => {
                self.record_recent_search(&query, explicit, cx);
                self.search_ctl.bump_revision();
                self.search_ctl
                    .apply_direct_result(query, label, media_kind);
                self.library_ctl.bump_pool_rev();
                cx.notify();
                return;
            }
            SearchSubmitPlan::Title { query } => query,
        };
        self.record_recent_search(&query, explicit, cx);
        let revision = self.search_ctl.bump_revision();

        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        self.search_ctl.begin_loading(query.clone());
        let cancel = self.search_ctl.cancel_token();
        self.library_ctl.bump_pool_rev();
        cx.notify();

        let job = TitleSearchJob {
            query,
            ctx,
            revision,
            cancel,
            quality_cap: self.settings_ctl.settings.quality_cap,
            settings_dirs: self.settings_ctl.settings.library_dirs.clone(),
            safe_filter: self.profiles_ctl.visibility.safe_filter(),
        };
        Self::spawn_title_search(job, cx);
    }
}

#[derive(Debug)]
struct TitleCatalogStage {
    revision: u64,
    query: String,
    had_local: bool,
    local: Vec<MediaRef>,
    catalog: Result<Vec<MediaRef>>,
}

#[derive(Debug)]
struct TitleEnrichmentStage {
    ctx: ProfileContext,
    query: String,
    safe_filter: bool,
    core_hits: Vec<MediaRef>,
}

impl VistoraView {
    pub(crate) fn spawn_title_search(job: TitleSearchJob, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            let TitleSearchJob {
                query,
                ctx,
                revision,
                cancel,
                quality_cap,
                settings_dirs,
                safe_filter,
            } = job;
            let local =
                run_title_search_local_stage(&query, &settings_dirs, safe_filter, &cancel, cx)
                    .await;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let Some((had_local, local_for_merge)) =
                apply_local_title_hits(&this, cx, revision, &query, local)
            else {
                return;
            };
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let catalog =
                run_title_search_catalog_stage(&query, quality_cap, safe_filter, &cancel, cx).await;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let stage = TitleCatalogStage {
                revision,
                query: query.clone(),
                had_local,
                local: local_for_merge,
                catalog,
            };
            let Some(merged) = this
                .update(cx, move |view, cx| {
                    view.apply_title_catalog_stage(stage, cx)
                })
                .ok()
                .flatten()
            else {
                return;
            };
            let stage = TitleEnrichmentStage {
                ctx,
                query: query.clone(),
                safe_filter,
                core_hits: merged,
            };
            let enrichment = run_title_enrichment_stage(stage, &cancel, cx).await;
            let Some(enrichment) = enrichment else {
                return;
            };
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let _ = this.update(cx, |view, cx| {
                view.apply_search_enrichment_update(revision, enrichment, cx);
            });
        });
        task.detach();
    }

    fn apply_search_ready(
        &mut self,
        revision: u64,
        query: String,
        hits: Vec<MediaRef>,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.search_ctl.apply_search_result(
            revision,
            query,
            TITLE_SEARCH_KIND.to_string(),
            Ok(hits),
        ) {
            SearchApplied::Stale => false,
            SearchApplied::Ready => {
                self.library_ctl.bump_pool_rev();
                cx.notify();
                true
            }
            SearchApplied::Failed => {
                cx.notify();
                false
            }
        }
    }

    fn apply_search_failure_update(
        &mut self,
        revision: u64,
        query: String,
        message: String,
        cx: &mut Context<Self>,
    ) -> bool {
        match self
            .search_ctl
            .apply_search_failure(revision, query, message)
        {
            SearchApplied::Stale => false,
            SearchApplied::Failed => {
                cx.notify();
                true
            }
            SearchApplied::Ready => true,
        }
    }

    fn apply_title_catalog_stage(
        &mut self,
        stage: TitleCatalogStage,
        cx: &mut Context<Self>,
    ) -> Option<Vec<MediaRef>> {
        let resolution = resolve_title_catalog(stage.local, stage.had_local, stage.catalog);
        if let CatalogResolution::PublishReady(hits) = &resolution
            && !self.apply_search_ready(stage.revision, stage.query.clone(), hits.clone(), cx)
        {
            return None;
        }
        match resolution {
            CatalogResolution::PublishReady(hits) | CatalogResolution::KeepLocal(hits) => {
                Some(hits)
            }
            CatalogResolution::Fail { message, core_hits } => {
                if self.apply_search_failure_update(stage.revision, stage.query, message, cx) {
                    Some(core_hits)
                } else {
                    None
                }
            }
        }
    }

    fn apply_search_enrichment_update(
        &mut self,
        revision: u64,
        enrichment: SearchEnrichment,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(
            self.search_ctl
                .apply_search_enrichment(revision, enrichment),
            SearchApplied::Ready
        ) {
            self.library_ctl.bump_pool_rev();
            cx.notify();
            true
        } else {
            false
        }
    }
}

async fn run_title_search_local_stage(
    query: &str,
    settings_dirs: &[String],
    safe_filter: bool,
    cancel: &Arc<AtomicBool>,
    cx: &AsyncApp,
) -> Vec<MediaRef> {
    let query_local = query.to_owned();
    let dirs_local = settings_dirs.to_vec();
    let cancel_local = Arc::clone(cancel);
    cx.background_spawn(async move {
        run_title_search_local_with_cancel(
            &query_local,
            safe_filter,
            &dirs_local,
            Some(cancel_local.as_ref()),
        )
    })
    .await
}

async fn run_title_search_catalog_stage(
    query: &str,
    quality_cap: Option<u32>,
    safe_filter: bool,
    cancel: &Arc<AtomicBool>,
    cx: &AsyncApp,
) -> Result<Vec<MediaRef>> {
    let query_catalog = query.to_owned();
    let cancel_catalog = Arc::clone(cancel);
    cx.background_spawn(async move {
        run_title_search_catalog(&query_catalog, quality_cap, safe_filter, &cancel_catalog)
    })
    .await
}

async fn run_title_enrichment_stage(
    stage: TitleEnrichmentStage,
    cancel: &Arc<AtomicBool>,
    cx: &AsyncApp,
) -> Option<SearchEnrichment> {
    let TitleEnrichmentStage {
        ctx,
        query,
        safe_filter,
        core_hits,
    } = stage;
    let cancel_enrich = Arc::clone(cancel);
    cx.background_spawn(async move {
        enrich_title_search(&ctx, &query, safe_filter, &core_hits, &cancel_enrich)
    })
    .await
}

fn apply_local_title_hits(
    this: &WeakEntity<VistoraView>,
    cx: &mut AsyncApp,
    revision: u64,
    query: &str,
    local: Vec<MediaRef>,
) -> Option<(bool, Vec<MediaRef>)> {
    let had_local = !local.is_empty();
    let local_for_merge = local.clone();
    if had_local {
        let applied = this
            .update(cx, |view, cx| {
                view.apply_search_ready(revision, query.to_owned(), local, cx)
            })
            .unwrap_or(false);
        if !applied {
            return None;
        }
    }
    Some((had_local, local_for_merge))
}
