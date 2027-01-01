use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui_kit::{AppContext as _, Context};

use super::super::app::VistoraView;
use super::super::components::states::LoadState;
use super::super::services::library_service;
use super::super::state::library_state::{HashStart, HashStartGate, ScanApplied};
use super::super::state::search_state::visible_indexed_outcome;

impl VistoraView {
    pub(crate) fn start_library_rescan(&mut self, cx: &mut Context<Self>) -> bool {
        if self.profiles_ctl.writes_blocked()
            || self.library_ctl.library_state == LoadState::Loading
        {
            return false;
        }
        self.library_ctl.library_state = LoadState::Loading;
        self.load_library(cx);
        true
    }

    pub(crate) fn load_library(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            self.library_ctl.library_state = LoadState::Ready;
            return;
        }
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let (generation, cancel) = self.library_ctl.begin_scan();
        let settings_dirs = self.settings_ctl.settings.library_dirs.clone();
        let visibility = self.profiles_ctl.visibility;
        let ctx = self.profiles_ctl.profile_ctx_or_fallback();
        let shared_progress = std::sync::Arc::new(std::sync::Mutex::new(
            library_service::ScanProgress::default(),
        ));
        {
            let poll_progress = std::sync::Arc::clone(&shared_progress);
            let poll_task = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(150))
                        .await;
                    let keep_polling = this
                        .update(cx, |view, cx| {
                            if !view.library_ctl.is_scan_current(generation) {
                                return false;
                            }
                            let snapshot = *poll_progress
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            if view.library_ctl.note_scan_progress(snapshot) {
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or_default();
                    if !keep_polling {
                        break;
                    }
                }
            });
            poll_task.detach();
        }
        let task = cx.spawn(async move |this, cx| {
            let (dirs, outcome) = cx
                .background_spawn(async move {
                    let dirs: Vec<String> = library_service::directories_with(&settings_dirs)
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect();
                    let outcome = library_service::list_local_indexed_with_report(
                        &ctx,
                        &settings_dirs,
                        &cancel,
                        &move |progress| {
                            if let Ok(mut slot) = shared_progress.lock() {
                                *slot = progress;
                            }
                        },
                    );
                    let outcome = visible_indexed_outcome(&ctx, outcome, visibility);
                    (dirs, outcome)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                match view
                    .library_ctl
                    .apply_scan_outcome(generation, dirs, outcome)
                {
                    ScanApplied::Stale => return,
                    ScanApplied::Complete => view.library_ctl.bump_pool_rev(),
                    ScanApplied::Cancelled => {
                        view.set_status(
                            "Library scan cancelled — showing the previous results.",
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        });
        task.detach();
    }

    pub(crate) fn cancel_library_scan(&mut self, cx: &mut Context<Self>) {
        self.library_ctl.cancel_scan();
        cx.notify();
    }

    pub(crate) fn toggle_duplicate_view(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        self.library_ctl.toggle_duplicate_view();
        cx.notify();
    }

    pub(crate) fn toggle_hash_duplicates(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        self.settings_ctl.settings.hash_duplicates = !self.settings_ctl.settings.hash_duplicates;
        self.persist_hash_duplicates_setting(cx);
        if self.settings_ctl.settings.hash_duplicates {
            self.start_duplicate_hashing(cx);
        } else {
            self.library_ctl.stop_hashing();
        }
        cx.notify();
    }

    pub(crate) fn hash_duplicate_action(&mut self, cx: &mut Context<Self>) {
        if self.library_ctl.duplicate_hash_running {
            self.cancel_duplicate_hashing(cx);
        } else {
            self.start_duplicate_hashing(cx);
        }
    }

    fn cancel_duplicate_hashing(&mut self, cx: &mut Context<Self>) {
        self.library_ctl.cancel_hashing();
        cx.notify();
    }

    fn start_duplicate_hashing(&mut self, cx: &mut Context<Self>) {
        let targets = match self.library_ctl.hash_start(HashStartGate {
            locked: self.profiles_ctl.pin_locked() || self.profiles_ctl.boot_blocked(),
            opted_in: self.settings_ctl.settings.hash_duplicates,
            playback_active: self.player_ctl.backend.is_mounted(),
        }) {
            HashStart::RefusedSilently => return,
            HashStart::RefusedWithMessage => {
                cx.notify();
                return;
            }
            HashStart::Ready(targets) => targets,
        };
        let total = targets.len();
        let (generation, cancel) = self.library_ctl.begin_hashing(total);
        let shared_progress = std::sync::Arc::new(std::sync::Mutex::new(
            self.library_ctl.duplicate_hash_progress,
        ));
        let blocked = std::sync::Arc::clone(&self.library_ctl.duplicate_hash_playback_blocked);
        Self::spawn_duplicate_hash_progress_poller(cx, generation, shared_progress.clone());
        let task = cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let abort_flag = std::sync::Arc::clone(&blocked);
                    library_service::hash_candidate_files(
                        &targets,
                        &cancel,
                        &move || abort_flag.load(Ordering::Relaxed),
                        &move |progress| {
                            if let Ok(mut slot) = shared_progress.lock() {
                                *slot = progress;
                            }
                        },
                    )
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.library_ctl
                    .apply_duplicate_hash_outcome(generation, outcome, total);
                cx.notify();
            });
        });
        task.detach();
    }

    fn spawn_duplicate_hash_progress_poller(
        cx: &mut Context<Self>,
        generation: u64,
        shared_progress: std::sync::Arc<std::sync::Mutex<library_service::HashProgress>>,
    ) {
        let poll_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let keep_polling = this
                    .update(cx, |view, cx| {
                        if !view.library_ctl.hash_poll_active(generation) {
                            return false;
                        }
                        let snapshot = *shared_progress
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if view.library_ctl.note_hash_progress(snapshot) {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or_default();
                if !keep_polling {
                    break;
                }
            }
        });
        poll_task.detach();
    }
}
