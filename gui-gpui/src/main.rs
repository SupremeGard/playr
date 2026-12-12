//! playr GPUI frontend (Phase 1 vertical slice, docs/gpui-gui-plan.md).
//!
//! Detached frontend: every action delegates to the `playr` CLI binary
//! (resolved via `PLAYR_BIN` → sibling of this exe → `PATH`, see
//! `contract.rs`). Search/history run blocking subprocess capture on the
//! GPUI background executor behind generation counters; playback/next/
//! continue/replay spawn detached and are never waited on.
//!
//! UI: search `Input` + quality/season/episode/sub text controls, results
//! `List` (↑/↓ + Enter plays), history sidebar `List` (Enter/click
//! replays), gpui-component `Command` palette on Ctrl-K / Ctrl-Shift-P,
//! bottom `StatusBar`.
//!
//! Entry-point incantations (`gpui_kit::init`, `open_window`,
//! `with_assets`, `gpui_kit::actions!`, stored subscriptions) follow the
//! proven Phase-0 spike (`gpui-spike/src/main.rs`, SPIKE-NOTES.md).

mod contract;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use contract::{
    DoctorReport, FindMatch, HistoryEntry, PaletteAction, SearchParams, SearchResponse,
};
use gpui_kit::InteractiveElement;
use gpui_kit::component::IndexPath;
use gpui_kit::component::StyledExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::theme::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::component::{Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

gpui_kit::actions!([
    SelectNext,
    SelectPrevious,
    ConfirmPlay,
    TogglePalette,
    CloseOverlay
]);

// ---------------------------------------------------------------------------
// List delegates
// ---------------------------------------------------------------------------

fn badge(text: &str, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .h(px(20.0))
        .flex()
        .items_center()
        .border_1()
        .border_color(theme.status_bar_border)
        .bg(theme.muted)
        .rounded(px(4.0))
        .px_1p5()
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(text.to_string())
}

struct ResultsDelegate {
    all: Vec<FindMatch>,
    visible: Vec<FindMatch>,
    selected: Option<IndexPath>,
    /// `primary_text` of the last played match (bold title treatment).
    last_played_title: String,
}

impl ResultsDelegate {
    fn new() -> Self {
        Self {
            all: Vec::new(),
            visible: Vec::new(),
            selected: None,
            last_played_title: String::new(),
        }
    }

    fn set_matches(&mut self, matches: Vec<FindMatch>) {
        self.selected = (!matches.is_empty()).then(|| IndexPath::new(0));
        self.visible = matches.clone();
        self.all = matches;
    }

    fn apply_filter(&mut self, query: &str) {
        let q = query.trim().to_lowercase();
        self.visible = if q.is_empty() {
            self.all.clone()
        } else {
            self.all
                .iter()
                .filter(|m| {
                    m.describe.to_lowercase().contains(&q) || m.title.to_lowercase().contains(&q)
                })
                .cloned()
                .collect()
        };
        self.selected = (!self.visible.is_empty()).then(|| IndexPath::new(0));
    }

    fn selected_match(&self) -> Option<&FindMatch> {
        self.selected.and_then(|ix| self.visible.get(ix.row))
    }
}

impl ListDelegate for ResultsDelegate {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.apply_filter(query);
        Task::ready(())
    }

    fn items_count(&self, _section: usize, _cx: &App) -> usize {
        self.visible.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let m = self.visible.get(ix.row)?.clone();
        let selected = self.selected == Some(ix);
        let accent = cx.theme().accent;
        let muted_fg = cx.theme().muted_foreground;
        let mono_font = cx.theme().mono_font_family.clone();
        let ep = contract::episode_badge(&m);
        let playing = contract::primary_text(&m) == self.last_played_title;

        let mut meta_parts: Vec<String> = Vec::new();
        if let Some(engine) = &m.engine {
            if !engine.is_empty() {
                meta_parts.push(engine.clone());
            }
        }
        if m.seeds > 0 {
            meta_parts.push(format!("\u{25b2}{} seeds", m.seeds));
        }
        let meta = meta_parts.join(" \u{b7} ");

        let mut row = div()
            .flex()
            .flex_row()
            .h(px(28.0))
            .gap_2()
            .items_center()
            .when(selected, |row| row.border_l_2().border_color(accent).pl_2())
            .child(
                div()
                    .w(px(24.0))
                    .flex_none()
                    .text_xs()
                    .font_family(mono_font)
                    .text_color(if selected { accent } else { muted_fg })
                    .child(format!("#{}", m.index)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(playing, |title| title.font_semibold())
                    .child(contract::primary_text(&m)),
            );
        if !meta.is_empty() {
            row = row.child(div().flex_none().text_xs().text_color(muted_fg).child(meta));
        }
        if let Some(quality) = m.quality {
            row = row.child(badge(&format!("{quality}p"), cx));
        }
        if !ep.is_empty() {
            row = row.child(badge(&ep, cx));
        }
        if m.is_pack {
            row = row.child(badge("PACK", cx));
        }
        if let Some(year) = m.year {
            row = row.child(badge(&year.to_string(), cx));
        }
        Some(
            ListItem::new(format!("result-{}", ix.row))
                .selected(selected)
                .child(row),
        )
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }
}

struct HistoryDelegate {
    all: Vec<HistoryEntry>,
    visible: Vec<HistoryEntry>,
    selected: Option<IndexPath>,
}

impl HistoryDelegate {
    fn new() -> Self {
        Self {
            all: Vec::new(),
            visible: Vec::new(),
            selected: None,
        }
    }

    fn set_entries(&mut self, entries: Vec<HistoryEntry>) {
        self.selected = (!entries.is_empty()).then(|| IndexPath::new(0));
        self.visible = entries.clone();
        self.all = entries;
    }

    fn apply_filter(&mut self, query: &str) {
        let q = query.trim().to_lowercase();
        self.visible = if q.is_empty() {
            self.all.clone()
        } else {
            self.all
                .iter()
                .filter(|e| e.title.to_lowercase().contains(&q))
                .cloned()
                .collect()
        };
        self.selected = (!self.visible.is_empty()).then(|| IndexPath::new(0));
    }
}

impl ListDelegate for HistoryDelegate {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.apply_filter(query);
        Task::ready(())
    }

    fn items_count(&self, _section: usize, _cx: &App) -> usize {
        self.visible.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let entry = self.visible.get(ix.row)?.clone();
        let selected = self.selected == Some(ix);
        let muted_fg = cx.theme().muted_foreground;
        let ep = if entry.kind == "episode" {
            match (entry.season, entry.episode) {
                (Some(season), Some(episode)) => format!("S{season:02}E{episode:02} \u{b7} "),
                _ => String::new(),
            }
        } else {
            String::new()
        };
        let meta = format!("{ep}{}", contract::format_position_opt(entry.position_secs));
        Some(
            ListItem::new(format!("history-{}", ix.row))
                .selected(selected)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .h(px(36.0))
                        .min_w_0()
                        .child(div().truncate().child(entry.title.clone()))
                        .child(div().text_xs().text_color(muted_fg).child(meta)),
                ),
        )
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }
}

// ---------------------------------------------------------------------------
// View
// ---------------------------------------------------------------------------

/// A playr playback subprocess currently believed alive: its pid,
/// start instant, per-play log, and generation. `settled` flips once
/// the status has moved from "Launching…" to "Playing …".
struct PlayingPlay {
    pid: u32,
    generation: u64,
    settled: bool,
}

/// Exit outcome handed back by the background watcher thread (which
/// owns the `Child` and waits on it), applied at the top of `render`.
struct PlayOutcome {
    generation: u64,
    title: String,
    success: bool,
    status_text: String,
    elapsed_secs: f64,
    log_text: String,
    log_path: PathBuf,
}

struct PlayrView {
    // Held so the input/list subscriptions stay alive (dropping unsubscribes).
    _subscriptions: Vec<Subscription>,
    input: Entity<InputState>,
    quality_input: Entity<InputState>,
    season_input: Entity<InputState>,
    episode_input: Entity<InputState>,
    sub_lang_input: Entity<InputState>,
    sub_pick_input: Entity<InputState>,
    list: Entity<ListState<ResultsDelegate>>,
    history_list: Entity<ListState<HistoryDelegate>>,
    command_state: Entity<CommandState>,
    playr: PathBuf,
    status: SharedString,
    last_played: SharedString,
    searched_query: String,
    searched_params: SearchParams,
    search_task: Option<Task<()>>,
    history_task: Option<Task<()>>,
    search_gen: u64,
    history_gen: u64,
    history_started: bool,
    palette_open: bool,
    // Set by the Command widget callbacks (which have no Window handle for
    // the view); executed at the top of `render`, where a Window exists.
    pending_palette_action: Option<PaletteAction>,
    palette_cancelled: bool,
    // Background results handed back by the executor tasks; applied at the
    // top of `render` (where a Window exists for ListState selection),
    // generation-checked there.
    pending_search_result: Option<(u64, Result<SearchResponse, String>, String)>,
    pending_history_result: Option<(u64, Result<Vec<HistoryEntry>, String>)>,
    // Doctor preflight (`playr doctor --json`), cached at startup and
    // refreshed with history refreshes — never spawned per frame/click.
    doctor: Option<DoctorReport>,
    doctor_error: Option<String>,
    doctor_task: Option<Task<()>>,
    doctor_gen: u64,
    doctor_started: bool,
    pending_doctor_result: Option<(u64, Result<DoctorReport, String>)>,
    // Playback launch feedback: the exit watcher owns the Child on a
    // background thread and hands the outcome back here; the settle
    // task flips "Launching…" to "Playing …" after ~10s if still alive.
    play_task: Option<Task<()>>,
    play_settle_task: Option<Task<()>>,
    play_gen: u64,
    playing: Option<PlayingPlay>,
    pending_play_result: Option<PlayOutcome>,
}

impl PlayrView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search titles…"));
        let quality_input = cx.new(|cx| InputState::new(window, cx).placeholder("blank = Auto"));
        let season_input = cx.new(|cx| InputState::new(window, cx).placeholder("Any"));
        let episode_input = cx.new(|cx| InputState::new(window, cx).placeholder("Any"));
        let sub_lang_input = cx.new(|cx| InputState::new(window, cx).placeholder("en"));
        let sub_pick_input = cx.new(|cx| InputState::new(window, cx).placeholder("-"));
        let list = cx.new(|cx| ListState::new(ResultsDelegate::new(), window, cx));
        let history_list = cx.new(|cx| ListState::new(HistoryDelegate::new(), window, cx));
        let command_state = cx.new(|cx| CommandState::new(window, cx));

        // Every text input gets the same handler: Enter anywhere in the
        // controls searches (or plays, once results match the controls).
        let mut subscriptions = vec![
            cx.subscribe_in(&list, window, Self::on_list_event),
            cx.subscribe_in(&history_list, window, Self::on_history_list_event),
        ];
        for entity in [
            &input,
            &quality_input,
            &season_input,
            &episode_input,
            &sub_lang_input,
            &sub_pick_input,
        ] {
            subscriptions.push(cx.subscribe_in(entity, window, Self::on_input_event));
        }

        let playr = contract::resolve_playr();
        let playr_display = playr.display().to_string();

        // Focus the search input first, like a Zed search pane.
        let handle = input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);

        Self {
            _subscriptions: subscriptions,
            input,
            quality_input,
            season_input,
            episode_input,
            sub_lang_input,
            sub_pick_input,
            list,
            history_list,
            command_state,
            playr,
            status: format!("Ready — playr: {playr_display}. Type a query, Enter searches.").into(),
            last_played: SharedString::default(),
            searched_query: String::new(),
            searched_params: SearchParams::default(),
            search_task: None,
            history_task: None,
            search_gen: 0,
            history_gen: 0,
            history_started: false,
            palette_open: false,
            pending_palette_action: None,
            palette_cancelled: false,
            pending_search_result: None,
            pending_history_result: None,
            doctor: None,
            doctor_error: None,
            doctor_task: None,
            doctor_gen: 0,
            doctor_started: false,
            pending_doctor_result: None,
            play_task: None,
            play_settle_task: None,
            play_gen: 0,
            playing: None,
            pending_play_result: None,
        }
    }

    // -- focus helpers (guards keep Enter/arrow handling single-fire) ------

    fn any_input_focused(&self, window: &Window, cx: &App) -> bool {
        [
            &self.input,
            &self.quality_input,
            &self.season_input,
            &self.episode_input,
            &self.sub_lang_input,
            &self.sub_pick_input,
        ]
        .iter()
        .any(|entity| entity.read(cx).focus_handle(cx).is_focused(window))
    }

    fn any_list_focused(&self, window: &Window, cx: &App) -> bool {
        self.list.read(cx).focus_handle(cx).is_focused(window)
            || self
                .history_list
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    fn focus_search(&self, window: &mut Window, cx: &mut App) {
        let handle = self.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    // -- search --------------------------------------------------------------

    fn current_query_params(&self, cx: &App) -> Result<(String, SearchParams), String> {
        let query = self.input.read(cx).value().trim().to_owned();
        let params = contract::params_from_fields(
            &self.quality_input.read(cx).value(),
            &self.season_input.read(cx).value(),
            &self.episode_input.read(cx).value(),
            &self.sub_lang_input.read(cx).value(),
            &self.sub_pick_input.read(cx).value(),
        )?;
        Ok((query, params))
    }

    /// Segmented Quality buttons drive the same hidden text field the old
    /// Quality input fed, so `params_from_fields` argv semantics are intact
    /// (blank = Auto, otherwise "720"/"1080"/"2160").
    fn set_quality(&self, value: &str, window: &mut Window, cx: &mut App) {
        let value = value.to_owned();
        self.quality_input
            .update(cx, |state, cx| state.set_value(value, window, cx));
    }

    fn filters_active(&self, cx: &App) -> bool {
        [
            &self.quality_input,
            &self.season_input,
            &self.episode_input,
            &self.sub_lang_input,
            &self.sub_pick_input,
        ]
        .iter()
        .any(|entity| !entity.read(cx).value().trim().is_empty())
    }

    fn reset_filters(&self, window: &mut Window, cx: &mut App) {
        for entity in [
            &self.quality_input,
            &self.season_input,
            &self.episode_input,
            &self.sub_lang_input,
            &self.sub_pick_input,
        ] {
            entity.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    fn trigger_search(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let (query, params) = match self.current_query_params(cx) {
            Ok(pair) => pair,
            Err(e) => {
                self.status = e.into();
                cx.notify();
                return;
            }
        };
        if query.is_empty() {
            self.status = "Enter a search query first.".into();
            cx.notify();
            return;
        }
        self.searched_query.clone_from(&query);
        self.searched_params.clone_from(&params);
        self.search_gen += 1;
        let generation = self.search_gen;
        self.status = format!("Searching for \"{query}\"…").into();

        let playr = self.playr.clone();
        let status_query = query.clone();
        // Blocking capture ONLY on the background executor. The foreground
        // task hands the result back via weak.update(cx).ok() into
        // `pending_search_result`; `render` applies it (it has the Window
        // ListState selection needs). Replacing `search_task` cancels the
        // previous foreground future at its next await, and the generation
        // counter drops any result that still lands stale.
        self.search_task = Some(cx.spawn(async move |weak, async_cx| {
            let result = async_cx
                .background_executor()
                .spawn(async move { contract::run_search(&playr, &query, &params) })
                .await;
            if let Some(view) = weak.upgrade() {
                view.update(async_cx, |this, cx| {
                    this.pending_search_result = Some((generation, result, status_query.clone()));
                    cx.notify();
                });
            }
        }));
        cx.notify();
    }

    /// Apply a finished background search (called from `render`, where a
    /// Window exists). Stale generations are dropped silently.
    fn apply_pending_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((generation, result, query)) = self.pending_search_result.take() else {
            return;
        };
        if generation != self.search_gen {
            return;
        }
        match result {
            Ok(response) => {
                let count = response.matches.len();
                self.list.update(cx, |state, cx| {
                    state.delegate_mut().set_matches(response.matches);
                    let sel = state.delegate().selected;
                    state.set_selected_index(sel, window, cx);
                    cx.notify();
                });
                self.status = format!("{count} match(es) for \"{query}\"").into();
            }
            Err(e) => {
                self.list.update(cx, |state, cx| {
                    state.delegate_mut().set_matches(Vec::new());
                    state.set_selected_index(None, window, cx);
                    cx.notify();
                });
                self.status = format!("Search failed: {e}").into();
            }
        }
    }

    /// Apply a finished background history load (see `apply_pending_search`).
    fn apply_pending_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((generation, result)) = self.pending_history_result.take() else {
            return;
        };
        if generation != self.history_gen {
            return;
        }
        match result {
            Ok(entries) => {
                self.history_list.update(cx, |state, cx| {
                    state.delegate_mut().set_entries(entries);
                    let sel = state.delegate().selected;
                    state.set_selected_index(sel, window, cx);
                    cx.notify();
                });
            }
            Err(e) => {
                self.history_list.update(cx, |state, cx| {
                    state.delegate_mut().set_entries(Vec::new());
                    state.set_selected_index(None, window, cx);
                    cx.notify();
                });
                self.status = format!("History failed: {e}").into();
            }
        }
    }

    // -- doctor preflight ----------------------------------------------------

    /// Run `playr doctor --json` on the background executor (same
    /// handback pattern as search/history). Cached in `self.doctor`;
    /// triggered at startup and on history Refresh, never per frame.
    fn trigger_doctor(&mut self, cx: &mut Context<Self>) {
        self.doctor_gen += 1;
        let generation = self.doctor_gen;
        let playr = self.playr.clone();
        self.doctor_task = Some(cx.spawn(async move |weak, async_cx| {
            let result = async_cx
                .background_executor()
                .spawn(async move { contract::run_doctor(&playr) })
                .await;
            if let Some(view) = weak.upgrade() {
                view.update(async_cx, |this, cx| {
                    this.pending_doctor_result = Some((generation, result));
                    cx.notify();
                });
            }
        }));
    }

    /// Apply a finished doctor preflight (see `apply_pending_search`).
    fn apply_pending_doctor(&mut self, cx: &mut Context<Self>) {
        let Some((generation, result)) = self.pending_doctor_result.take() else {
            return;
        };
        if generation != self.doctor_gen {
            return;
        }
        match result {
            Ok(report) => {
                self.doctor = Some(report);
                self.doctor_error = None;
            }
            Err(e) => {
                self.doctor = None;
                self.doctor_error = Some(e);
            }
        }
        cx.notify();
    }

    // -- playback launch feedback -------------------------------------------

    /// Shared launch path for every play spawn (result/history/
    /// continue/next): the child launches detached with stdout+stderr
    /// in a per-play log, a background watcher thread owns the Child
    /// and waits on it, and a settle task flips Launching→Playing.
    /// Returns true when the spawn itself succeeded. This replaces the
    /// old `Stdio::null()` spawn, which made a playr refusal (e.g. the
    /// fail-closed VPN gate) completely invisible in the GUI.
    ///
    /// Note: no `push_notification` — `WindowExt` requires a `Root`
    /// layer this window does not have (it panics otherwise), so
    /// failures surface in the status bar only.
    fn launch_play(
        &mut self,
        spawned: Result<(std::process::Child, PathBuf), String>,
        title: &str,
        source: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        let (mut child, log_path) = match spawned {
            Ok(pair) => pair,
            Err(e) => {
                self.status = format!("Play failed: {e}").into();
                cx.notify();
                return false;
            }
        };
        let pid = child.id();
        let started = Instant::now();
        self.play_gen += 1;
        let generation = self.play_gen;
        let title_owned = title.to_owned();
        let log_for_watcher = log_path.clone();

        // Warn-and-spawn (never block): magnet hits without a detected
        // VPN will very likely be refused by playr's fail-closed gate.
        let warning = source.and_then(|src| {
            contract::play_vpn_warning(src, self.doctor.as_ref().map(|d| d.vpn.present))
        });
        self.status = match &warning {
            Some(w) => format!("{w} Launching {title}\u{2026}").into(),
            None => format!("Launching {title}\u{2026}").into(),
        };
        self.playing = Some(PlayingPlay {
            pid,
            generation,
            settled: false,
        });
        self.pending_play_result = None;

        // Exit watcher: the background thread owns the Child, waits on
        // it, then reads the play log. Replacing `play_task` cancels
        // the previous foreground future; the generation counter drops
        // any stale outcome that still lands.
        let watcher_title = title_owned.clone();
        let watcher_log = log_for_watcher.clone();
        let watcher_log_path = log_for_watcher.clone();
        self.play_task = Some(cx.spawn(async move |weak, async_cx| {
            let outcome = async_cx
                .background_executor()
                .spawn(async move {
                    let waited = child.wait();
                    let (success, status_text) = match &waited {
                        Ok(status) => (status.success(), status.to_string()),
                        Err(e) => (false, format!("could not wait for playr: {e}")),
                    };
                    let log_text = contract::read_play_log(&watcher_log);
                    (
                        success,
                        status_text,
                        started.elapsed().as_secs_f64(),
                        log_text,
                    )
                })
                .await;
            let (success, status_text, elapsed_secs, log_text) = outcome;
            if let Some(view) = weak.upgrade() {
                view.update(async_cx, |this, cx| {
                    this.pending_play_result = Some(PlayOutcome {
                        generation,
                        title: watcher_title,
                        success,
                        status_text,
                        elapsed_secs,
                        log_text,
                        log_path: watcher_log_path.clone(),
                    });
                    cx.notify();
                });
            }
        }));

        // Settle task: still alive after ~10s (and no exit outcome yet)
        // means playback launched — flip Launching→Playing. The log is
        // read on the background executor; a streaming line also
        // settles early in spirit (the outcome path), the timeout is
        // the guaranteed settle.
        let settle_title = title_owned.clone();
        let settle_log = log_path.clone();
        self.play_settle_task = Some(cx.spawn(async move |weak, async_cx| {
            async_cx
                .background_executor()
                .timer(Duration::from_secs(10))
                .await;
            let log_text = async_cx
                .background_executor()
                .spawn(async move { contract::read_play_log(&settle_log) })
                .await;
            let launched = contract::log_looks_launched(&log_text);
            if let Some(view) = weak.upgrade() {
                view.update(async_cx, |this, cx| {
                    if this.play_gen == generation
                        && this.pending_play_result.is_none()
                        && let Some(playing) = &mut this.playing
                        && playing.generation == generation
                        && !playing.settled
                    {
                        playing.settled = true;
                        this.status = if launched {
                            format!(
                                "Playing {} \u{2014} streaming via playr (pid {})",
                                settle_title, playing.pid
                            )
                        } else {
                            format!(
                                "Playing {} \u{2014} playr still running (pid {})",
                                settle_title, playing.pid
                            )
                        }
                        .into();
                        cx.notify();
                    }
                });
            }
        }));
        cx.notify();
        true
    }

    /// Apply a finished exit-watch outcome (see `apply_pending_search`).
    /// A non-zero exit surfaces the extracted error line in danger
    /// color (the status heuristic keys on "failed").
    fn apply_pending_play(&mut self, cx: &mut Context<Self>) {
        let Some(outcome) = self.pending_play_result.take() else {
            return;
        };
        if outcome.generation != self.play_gen {
            return;
        }
        if self
            .playing
            .as_ref()
            .is_some_and(|p| p.generation == outcome.generation)
        {
            self.playing = None;
        }
        if outcome.success {
            self.status = format!(
                "Finished playing \u{201c}{}\u{201d} \u{2014} playr exited 0 in {:.0}s",
                outcome.title, outcome.elapsed_secs
            )
            .into();
        } else {
            let detail = contract::extract_play_error(&outcome.log_text, false)
                .unwrap_or_else(|| format!("playr exited with {}", outcome.status_text));
            self.status = format!(
                "Playback failed for \u{201c}{}\u{201d}: {detail} [log: {}]",
                outcome.title,
                outcome.log_path.display()
            )
            .into();
        }
        cx.notify();
    }

    fn play_next(&mut self, cx: &mut Context<Self>) -> bool {
        let spawned = contract::spawn_next_logged(&self.playr);
        self.launch_play(spawned, "next episode", None, cx)
    }

    fn play_continue(&mut self, cx: &mut Context<Self>) -> bool {
        let spawned = contract::spawn_continue_logged(&self.playr);
        self.launch_play(spawned, "continued playback", None, cx)
    }

    fn play_selected(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.list.read(cx).delegate().selected_match().cloned() else {
            self.status = "No match selected — search first, then Enter plays.".into();
            cx.notify();
            return;
        };
        let spawned = contract::spawn_play_logged(
            &self.playr,
            &self.searched_query.clone(),
            m.index,
            &self.searched_params.clone(),
        );
        let title = contract::primary_text(&m);
        if self.launch_play(spawned, &title, Some(&m.source.clone()), cx) {
            self.last_played = title.clone().into();
            self.list.update(cx, |state, cx| {
                state.delegate_mut().last_played_title = title;
                cx.notify();
            });
        }
        cx.notify();
    }

    // -- history -------------------------------------------------------------

    fn trigger_history(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.history_gen += 1;
        let generation = self.history_gen;
        let playr = self.playr.clone();
        // Same handback pattern as search (see `trigger_search`).
        self.history_task = Some(cx.spawn(async move |weak, async_cx| {
            let result = async_cx
                .background_executor()
                .spawn(async move { contract::run_history(&playr) })
                .await;
            if let Some(view) = weak.upgrade() {
                view.update(async_cx, |this, cx| {
                    this.pending_history_result = Some((generation, result));
                    cx.notify();
                });
            }
        }));
    }

    fn play_history_entry(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(entry) = self
            .history_list
            .read(cx)
            .delegate()
            .visible
            .get(ix)
            .cloned()
        else {
            self.status = "No history entry selected.".into();
            cx.notify();
            return;
        };
        let spawned = contract::spawn_history_logged(&self.playr, &entry);
        if self.launch_play(spawned, &entry.title.clone(), None, cx) {
            self.last_played = contract::history_row_text(&entry).into();
        }
        cx.notify();
    }

    // -- palette -------------------------------------------------------------

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette_open = !self.palette_open;
        if self.palette_open {
            self.command_state
                .update(cx, |state, cx| state.set_query("", window, cx));
            let handle = self.command_state.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        } else {
            self.focus_search(window, cx);
        }
        cx.notify();
    }

    fn execute_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            PaletteAction::SearchTitles => {}
            PaletteAction::ContinueWatching => {
                self.play_continue(cx);
            }
            PaletteAction::NextEpisode => {
                self.play_next(cx);
            }
            PaletteAction::RefreshHistory => {
                self.trigger_history(window, cx);
                self.trigger_doctor(cx);
            }
            PaletteAction::Quit => {
                cx.quit();
                return;
            }
        }
        self.focus_search(window, cx);
        cx.notify();
    }

    // -- events --------------------------------------------------------------

    fn on_input_event(
        &mut self,
        _input: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let InputEvent::PressEnter { .. } = event {
            // Enter in a control: search when the controls changed (or
            // nothing is shown yet), otherwise play the selected match —
            // the egui GUI's focused-field Enter semantics.
            let current = self.current_query_params(cx);
            let has_results = !self.list.read(cx).delegate().visible.is_empty();
            let unchanged = matches!(&current, Ok((q, p)) if *q == self.searched_query && *p == self.searched_params);
            if unchanged && has_results {
                self.play_selected(cx);
            } else {
                // `trigger_search` re-reads params/window via cx; it needs
                // the Window, which this handler has as `_window` above.
                self.trigger_search(_window, cx);
            }
        }
    }

    fn on_list_event(
        &mut self,
        _list: &Entity<ListState<ResultsDelegate>>,
        event: &ListEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let ListEvent::Confirm(ix) = event {
            self.list.update(cx, |state, cx| {
                state.delegate_mut().selected = Some(*ix);
                cx.notify();
            });
            self.play_selected(cx);
        }
    }

    fn on_history_list_event(
        &mut self,
        _list: &Entity<ListState<HistoryDelegate>>,
        event: &ListEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let ListEvent::Confirm(ix) = event {
            self.play_history_entry(ix.row, cx);
        }
    }

    fn move_selection(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        // Palette keys are owned by the Command widget; list-focused keys
        // by the Lists' own bindings. Global arrows only drive the results
        // list while a text input (the common case) is focused.
        if self.palette_open || self.any_list_focused(window, cx) {
            return;
        }
        self.list.update(cx, |state, cx| {
            let len = state.delegate().visible.len();
            if len == 0 {
                return;
            }
            let cur = state
                .selected_index()
                .map(|ix| ix.row as isize)
                .unwrap_or(0);
            let next = (cur + delta).clamp(0, len as isize - 1) as usize;
            state.set_selected_index(Some(IndexPath::new(next)), window, cx);
            cx.notify();
        });
        cx.notify();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Single-fire policy: palette Enter → Command widget; list Enter →
        // ListEvent::Confirm; input Enter → InputEvent::PressEnter. This
        // action only plays when focus is on neither (e.g. root focus).
        if self.palette_open
            || self.any_list_focused(window, cx)
            || self.any_input_focused(window, cx)
        {
            return;
        }
        self.play_selected(cx);
    }
}

fn control_field(
    label: &str,
    input: &Entity<InputState>,
    width: f32,
    cx: &App,
) -> impl IntoElement {
    let muted_fg = cx.theme().muted_foreground;
    div()
        .flex()
        .flex_row()
        .gap_1p5()
        .items_center()
        .child(
            div()
                .text_xs()
                .text_color(muted_fg)
                .child(label.to_string()),
        )
        .child(div().w(px(width)).child(Input::new(input)))
}

fn history_meta(entry: &HistoryEntry) -> String {
    let ep = if entry.kind == "episode" {
        match (entry.season, entry.episode) {
            (Some(season), Some(episode)) => format!("S{season:02}E{episode:02} \u{b7} "),
            _ => String::new(),
        }
    } else {
        String::new()
    };
    match entry.position_secs {
        Some(pos) => format!("{ep}resume @ {}", contract::format_position(pos)),
        None => format!("{ep}\u{2014}"),
    }
}

impl Render for PlayrView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Deferred background/palette callbacks land here, where a
        // Window exists.
        self.apply_pending_search(window, cx);
        self.apply_pending_history(window, cx);
        self.apply_pending_doctor(cx);
        self.apply_pending_play(cx);
        if self.palette_cancelled {
            self.palette_cancelled = false;
            self.palette_open = false;
            self.focus_search(window, cx);
        }
        if let Some(action) = self.pending_palette_action.take() {
            self.execute_palette_action(action, window, cx);
        }
        if !self.history_started {
            self.history_started = true;
            self.trigger_history(window, cx);
        }
        if !self.doctor_started {
            self.doctor_started = true;
            self.trigger_doctor(cx);
        }

        let palette_query = self.command_state.read(cx).query(cx);
        let visible_actions = contract::palette_visible(&palette_query);
        let weak_confirm = cx.weak_entity();
        let visible_for_confirm = visible_actions.clone();
        let weak_cancel = cx.weak_entity();

        // Theme tokens (Zed One Dark via the Theme::update palette in main).
        let theme_bg = cx.theme().background;
        let theme_fg = cx.theme().foreground;
        let muted_fg = cx.theme().muted_foreground;
        let variant_border = cx.theme().status_bar_border;
        let title_bar_bg = cx.theme().title_bar;
        let title_bar_border = cx.theme().title_bar_border;
        // Toolbar rows use the `muted` token (#2e343e), the closest existing
        // field to the spec's #282c33 toolbar tint.
        let toolbar_bg = cx.theme().muted;
        let sidebar_bg = cx.theme().sidebar;
        let sidebar_border = cx.theme().sidebar_border;
        let danger_c = cx.theme().danger;
        let warning_c = cx.theme().warning;
        let danger_tint = danger_c.opacity(0.12);
        let overlay_c = cx.theme().overlay.opacity(0.55);

        let searching = self.status.starts_with("Searching for");
        let search_failed = self.status.starts_with("Search failed");
        let status_is_error = self.status.contains("failed");
        let status_is_warning = self.status.starts_with("Warning:");
        let launching = self.playing.as_ref().is_some_and(|p| !p.settled);
        let vpn_line = match (&self.doctor, &self.doctor_error) {
            (Some(report), _) => contract::vpn_status_line(report).into(),
            (None, Some(e)) => format!("VPN: unknown \u{2014} doctor failed: {e}").into(),
            (None, None) => SharedString::from("VPN: checking\u{2026}"),
        };
        let vpn_is_warning = self
            .doctor
            .as_ref()
            .is_none_or(|report| !report.vpn.present);
        let visible_count = self.list.read(cx).delegate().visible.len();
        let filters_on = self.filters_active(cx);
        let quality_value = self.quality_input.read(cx).value().to_string();
        // Below ~900px the sidebar collapses (results stay fully usable).
        let show_sidebar = window.viewport_size().width >= px(900.0);
        let hero_ix = self
            .history_list
            .read(cx)
            .delegate()
            .visible
            .iter()
            .position(|entry| entry.kind == "episode");
        let hero_entry =
            hero_ix.map(|ix| self.history_list.read(cx).delegate().visible[ix].clone());
        let hero_ix_val = hero_ix.unwrap_or(0);
        let history_empty = self.history_list.read(cx).delegate().visible.is_empty();

        // Segmented Quality control: drives the hidden quality text field
        // (blank = Auto), preserving the existing argv semantics.
        let mut quality_row = div().flex().flex_row().gap_1().items_center();
        for (label, value) in [
            ("Auto", ""),
            ("720p", "720"),
            ("1080p", "1080"),
            ("2160p", "2160"),
        ] {
            let active = quality_value == value;
            let mut button = Button::new(format!("quality-{label}"))
                .label(label)
                .small()
                .selected(active);
            if active {
                button = button.primary();
            }
            let value_static: &'static str = value;
            button = button.on_click(cx.listener(move |this, _, window, cx| {
                this.set_quality(value_static, window, cx);
                cx.notify();
            }));
            quality_row = quality_row.child(button);
        }

        let results_header_left = if self.searched_query.is_empty() {
            "Results".to_string()
        } else {
            format!("Results \u{2014} \"{}\"", self.searched_query)
        };
        let results_header_right = if searching {
            "Searching\u{2026}".to_string()
        } else {
            format!("{visible_count} matches")
        };
        let no_matches_text = format!("No matches for \"{}\"", self.searched_query);
        let searching_text = format!("Searching for \"{}\"…", self.searched_query);

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme_bg)
            .text_color(theme_fg)
            .key_context("PlayrRoot")
            .on_action(cx.listener(|this, _: &SelectNext, window, cx| {
                this.move_selection(1, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectPrevious, window, cx| {
                this.move_selection(-1, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ConfirmPlay, window, cx| {
                this.confirm(window, cx)
            }))
            .on_action(cx.listener(|this, _: &TogglePalette, window, cx| {
                this.toggle_palette(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseOverlay, window, cx| {
                if this.palette_open {
                    this.palette_open = false;
                    this.focus_search(window, cx);
                    cx.notify();
                }
            }))
            // Title bar.
            .child(
                div()
                    .h(px(32.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .bg(title_bar_bg)
                    .border_b_1()
                    .border_color(title_bar_border)
                    .child(div().text_sm().font_semibold().child("playr"))
                    .child(
                        Button::new("palette-btn")
                            .ghost()
                            .small()
                            .label("\u{2318}K Commands")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_palette(window, cx)
                            })),
                    ),
            )
            // Search row.
            .child(
                div()
                    .h(px(48.0))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .px_3()
                    .bg(toolbar_bg)
                    .border_b_1()
                    .border_color(variant_border)
                    .child(div().flex_1().min_w_0().child(Input::new(&self.input)))
                    .child(
                        Button::new("search-btn")
                            .primary()
                            .label("Search")
                            .w(px(88.0))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.trigger_search(window, cx)
                            })),
                    ),
            )
            // Filters row.
            .child(
                div()
                    .h(px(40.0))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .items_center()
                    .px_3()
                    .bg(toolbar_bg)
                    .border_b_1()
                    .border_color(variant_border)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_1p5()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child("Quality"),
                            )
                            .child(quality_row),
                    )
                    .child(control_field("Season", &self.season_input, 72.0, cx))
                    .child(control_field("Episode", &self.episode_input, 72.0, cx))
                    .child(control_field("Sub-lang", &self.sub_lang_input, 84.0, cx))
                    .child(control_field("Sub-pick", &self.sub_pick_input, 72.0, cx))
                    .when(filters_on, |row| {
                        row.child(
                            Button::new("reset-filters-btn")
                                .ghost()
                                .small()
                                .label("Reset")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reset_filters(window, cx);
                                    cx.notify();
                                })),
                        )
                    }),
            )
            // Body: sidebar + results.
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    // Left sidebar: history + Continue Watching hero.
                    .when(show_sidebar, |body| {
                        body.child(
                            div()
                                .w(px(260.0))
                                .flex_none()
                                .flex()
                                .flex_col()
                                .bg(sidebar_bg)
                                .border_r_1()
                                .border_color(sidebar_border)
                                .min_h_0()
                                .child(
                                    div()
                                        .h(px(32.0))
                                        .flex_none()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .px_3()
                                        .border_b_1()
                                        .border_color(variant_border)
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted_fg)
                                                .child("HISTORY"),
                                        )
                                        .child(
                                            Button::new("refresh-history-btn")
                                                .ghost()
                                                .small()
                                                .label("\u{21bb}")
                                                .on_click(cx.listener(
                                                    |this, _, window, cx| {
                                                        this.trigger_history(window, cx);
                                                        this.trigger_doctor(cx);
                                                    },
                                                )),
                                        ),
                                )
                                .when_some(hero_entry.clone(), |sidebar, entry| {
                                    let meta = history_meta(&entry);
                                    sidebar.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1p5()
                                            .p_3()
                                            .border_b_1()
                                            .border_color(variant_border)
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .truncate()
                                                    .child(entry.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(muted_fg)
                                                    .child(meta),
                                            )
                                            .child(
                                                Button::new("hero-resume-btn")
                                                    .primary()
                                                    .outline()
                                                    .label("Resume")
                                                    .w_full()
                                                    .on_click(cx.listener(
                                                        move |this, _, _window, cx| {
                                                            this.play_history_entry(
                                                                hero_ix_val, cx,
                                                            )
                                                        },
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .gap_2()
                                                    .child(
                                                        Button::new("next-btn")
                                                            .label("Next episode")
                                                            .flex_1()
                                                            .on_click(cx.listener(
                                                                |this, _, _window, cx| {
                                                                    this.play_next(cx);
                                                                },
                                                            )),
                                                    )
                                                    .child(
                                                        Button::new("continue-btn")
                                                            .label("Continue")
                                                            .flex_1()
                                                            .on_click(cx.listener(
                                                                |this, _, _window, cx| {
                                                                    this.play_continue(cx);
                                                                },
                                                            )),
                                                    ),
                                            ),
                                    )
                                })
                                .when(history_empty, |sidebar| {
                                    sidebar.child(
                                        div()
                                            .px_3()
                                            .py_2()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(
                                                "Nothing watched yet \u{2014} played titles show up here.",
                                            ),
                                    )
                                })
                                // Hide the List while empty: the kit paints
                                // its own large empty-state icon otherwise.
                                .when(!history_empty, |sidebar| {
                                    sidebar.child(
                                        div()
                                            .flex_1()
                                            .min_h_0()
                                            .child(List::new(&self.history_list)),
                                    )
                                }),
                        )
                    })
                    // Results pane.
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(28.0))
                                    .flex_none()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .px_3()
                                    .border_b_1()
                                    .border_color(variant_border)
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(results_header_left),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(results_header_right),
                                    ),
                            )
                            .when(search_failed && !searching, |pane| {
                                pane.child(
                                    div()
                                        .flex_none()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .px_3()
                                        .py_1()
                                        .bg(danger_tint)
                                        .text_color(danger_c)
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_xs()
                                                .child(self.status.clone()),
                                        )
                                        .child(
                                            Button::new("retry-search-btn")
                                                .ghost()
                                                .small()
                                                .label("Retry")
                                                .on_click(cx.listener(
                                                    |this, _, window, cx| {
                                                        this.trigger_search(window, cx)
                                                    },
                                                )),
                                        ),
                                )
                            })
                            .when(visible_count > 0, |pane| {
                                pane.child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .child(List::new(&self.list)),
                                )
                            })
                            .when(visible_count == 0 && searching, |pane| {
                                pane.child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap_2()
                                        .p_4()
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(muted_fg)
                                                .child(searching_text.clone()),
                                        ),
                                )
                            })
                            .when(
                                visible_count == 0 && !searching && search_failed,
                                |pane| {
                                    pane.child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .justify_center()
                                            .gap_2()
                                            .p_4()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .child("Something went wrong"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(muted_fg)
                                                    .child(
                                                        "Check the playr binary, then Retry from the banner above.",
                                                    ),
                                            ),
                                    )
                                },
                            )
                            .when(
                                visible_count == 0
                                    && !searching
                                    && !search_failed
                                    && self.searched_query.is_empty(),
                                |pane| {
                                    pane.child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .justify_center()
                                            .gap_2()
                                            .p_4()
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_semibold()
                                                    .child("Search titles to play"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(muted_fg)
                                                    .child(
                                                        "Type a title above and press Enter \u{2014} results will appear here.",
                                                    ),
                                            ),
                                    )
                                },
                            )
                            .when(
                                visible_count == 0
                                    && !searching
                                    && !search_failed
                                    && !self.searched_query.is_empty(),
                                |pane| {
                                    let mut empty = div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap_2()
                                        .p_4()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_semibold()
                                                .child(no_matches_text.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted_fg)
                                                .child(
                                                    "Try different keywords, or clear the filters.",
                                                ),
                                        );
                                    if filters_on {
                                        empty = empty.child(
                                            Button::new("clear-filters-btn")
                                                .ghost()
                                                .small()
                                                .label("Clear filters")
                                                .on_click(cx.listener(
                                                    |this, _, window, cx| {
                                                        this.reset_filters(window, cx);
                                                        cx.notify();
                                                    },
                                                )),
                                        );
                                    }
                                    pane.child(empty)
                                },
                            ),
                    ),
            )
            // Status bar.
            .child(
                StatusBar::new()
                    .h(px(28.0))
                    .left(
                        div()
                            .flex()
                            .flex_row()
                            .gap_1p5()
                            .items_center()
                            .when(launching, |row| row.child(Spinner::new().xsmall()))
                            .child(
                                div()
                                    .text_color(if status_is_error {
                                        danger_c
                                    } else if status_is_warning {
                                        warning_c
                                    } else {
                                        muted_fg
                                    })
                                    .child(self.status.clone()),
                            ),
                    )
                    .right(
                        div()
                            .w(px(320.0))
                            .truncate()
                            .text_color(if vpn_is_warning {
                                warning_c
                            } else {
                                muted_fg
                            })
                            .child(vpn_line),
                    )
                    .right(
                        div()
                            .text_color(muted_fg)
                            .child("\u{2191}\u{2193} select \u{b7} \u{23ce} play \u{b7} \u{2318}K commands"),
                    )
                    .right(
                        div()
                            .w(px(220.0))
                            .truncate()
                            .text_color(muted_fg)
                            .child(self.last_played.clone()),
                    ),
            )
            .when(self.palette_open, |root| {
                root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(overlay_c)
                        .flex()
                        .items_start()
                        .justify_center()
                        .pt_16()
                        .child(
                            div()
                                .w(px(560.0))
                                .rounded(px(6.0))
                                .overflow_hidden()
                                .border_1()
                                .border_color(variant_border)
                                .child(
                                    Command::new(&self.command_state)
                                        .group(
                                            CommandGroup::new().label("playr").items(
                                                visible_actions
                                                    .iter()
                                                    .map(|(label, _)| {
                                                        CommandItem::new().label(*label)
                                                    }),
                                            ),
                                        )
                                        // We pre-filter with `palette_visible`
                                        // (pure, tested), so the widget must not
                                        // re-filter and shift IndexPath rows.
                                        .filterable(false)
                                        .placeholder("Type a command…")
                                        .on_confirm(move |ix, _window, cx| {
                                            if let Some((_, action)) =
                                                visible_for_confirm.get(ix.row)
                                            {
                                                let action = *action;
                                                let _ = weak_confirm.update(cx, |this, cx| {
                                                    this.pending_palette_action = Some(action);
                                                    this.palette_open = false;
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .on_cancel(move |_window, cx| {
                                            let _ = weak_cancel.update(cx, |this, cx| {
                                                this.palette_cancelled = true;
                                                cx.notify();
                                            });
                                        }),
                                ),
                        ),
                )
            })
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            // Must be called before using any gpui-component features.
            gpui_kit::init(cx);
            // Always-dark: gpui_kit::init force-loads the Light theme, so
            // switch mode first (step 1), then apply the Zed One Dark
            // palette in a SEPARATE Theme::update closure (step 2) — a
            // same-closure edit would be clobbered by the mode load.
            // Never Theme::global_mut (desyncs tokens/scrollbars) and
            // never sync_system_appearance (would undo always-dark).
            Theme::change(ThemeMode::Dark, None, cx);
            Theme::update(cx, |theme| {
                theme.background = rgb(0x3b414d).into();
                theme.foreground = rgb(0xdce0e5).into();
                theme.muted_foreground = rgb(0xa9afbc).into();
                theme.border = rgb(0x464b57).into();
                theme.window_border = rgb(0x363c46).into();
                theme.title_bar = rgb(0x3b414d).into();
                theme.title_bar_border = rgb(0x363c46).into();
                theme.input = rgb(0x464b57).into();
                theme.caret = rgb(0x74ade8).into();
                theme.selection = rgb(0x454a56).into();
                theme.ring = rgb(0x47679e).into();
                theme.primary = rgb(0x74ade8).into();
                theme.primary_foreground = rgb(0x14171c).into();
                theme.primary_hover = rgb(0x8abbf0).into();
                theme.primary_active = rgb(0x5d97d6).into();
                theme.accent = rgb(0x74ade8).into();
                theme.accent_foreground = rgb(0x14171c).into();
                theme.secondary = rgb(0x2e343e).into();
                theme.secondary_foreground = rgb(0xdce0e5).into();
                theme.button = rgb(0x2e343e).into();
                theme.button_foreground = rgb(0xdce0e5).into();
                theme.button_hover = rgb(0x363c46).into();
                theme.button_active = rgb(0x454a56).into();
                theme.button_primary = rgb(0x74ade8).into();
                theme.button_primary_foreground = rgb(0x14171c).into();
                theme.button_primary_hover = rgb(0x8abbf0).into();
                theme.button_primary_active = rgb(0x5d97d6).into();
                // `theme.list` is the ListSettings field; the color lives on
                // ThemeColor, reached here via theme.colors.
                theme.colors.list = rgb(0x3b414d).into();
                theme.list_hover = rgb(0x363c46).into();
                theme.list_active = rgb(0x454a56).into();
                theme.list_active_border = rgb(0x74ade8).into();
                theme.list_even = rgb(0x414854).into();
                theme.list_head = rgb(0x2f343e).into();
                theme.list_highlight_foreground = rgb(0x74ade8).into();
                theme.list.active_highlight = true;
                theme.popover = rgb(0x2f343e).into();
                theme.popover_foreground = rgb(0xdce0e5).into();
                theme.overlay = rgb(0x000000).into();
                theme.status_bar = rgb(0x3b414d).into();
                theme.status_bar_border = rgb(0x363c46).into();
                theme.muted = rgb(0x2e343e).into();
                theme.sidebar = rgb(0x2f343e).into();
                theme.sidebar_foreground = rgb(0xdce0e5).into();
                theme.sidebar_border = rgb(0x363c46).into();
                theme.scrollbar_thumb = rgb(0x4a505c).into();
                // No `error`/`error_background` fields in 0.13.0; the
                // danger family carries the spec's #d07277 error tone.
                theme.danger = rgb(0xd07277).into();
            });
            cx.bind_keys([
                KeyBinding::new("down", SelectNext, None),
                KeyBinding::new("up", SelectPrevious, None),
                KeyBinding::new("enter", ConfirmPlay, None),
                KeyBinding::new("ctrl-k", TogglePalette, None),
                KeyBinding::new("ctrl-shift-p", TogglePalette, None),
                KeyBinding::new("escape", CloseOverlay, None),
            ]);
            let bounds = Bounds::centered(None, size(px(1100.0), px(720.0)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| PlayrView::new(window, cx)),
            )
            .detach_and_log_err(cx);
        });
}
