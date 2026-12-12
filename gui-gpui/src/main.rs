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

use contract::{FindMatch, HistoryEntry, PaletteAction, SearchParams, SearchResponse};
use gpui_kit::component::IndexPath;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use gpui_kit::{InteractiveElement, StatefulInteractiveElement};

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

fn badge(text: &str) -> impl IntoElement {
    div()
        .border_1()
        .border_color(rgb(0x888888))
        .rounded_sm()
        .px_1()
        .text_xs()
        .child(text.to_string())
}

struct ResultsDelegate {
    all: Vec<FindMatch>,
    visible: Vec<FindMatch>,
    selected: Option<IndexPath>,
}

impl ResultsDelegate {
    fn new() -> Self {
        Self {
            all: Vec::new(),
            visible: Vec::new(),
            selected: None,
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
        _cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let m = self.visible.get(ix.row)?;
        let selected = self.selected == Some(ix);
        let ep = contract::episode_badge(m);
        let mut row = div()
            .flex()
            .flex_row()
            .gap_2()
            .items_center()
            .child(contract::primary_text(m));
        if let Some(quality) = m.quality {
            row = row.child(badge(&format!("{quality}p")));
        }
        if !ep.is_empty() {
            row = row.child(badge(&ep));
        }
        if m.is_pack {
            row = row.child(badge("PACK"));
        }
        if let Some(year) = m.year {
            row = row.child(badge(&year.to_string()));
        }
        if let Some(engine) = &m.engine {
            if !engine.is_empty() {
                row = row.child(badge(engine));
            }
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
        _cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let entry = self.visible.get(ix.row)?;
        let selected = self.selected == Some(ix);
        Some(
            ListItem::new(format!("history-{}", ix.row))
                .selected(selected)
                .child(contract::history_row_text(entry)),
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
}

impl PlayrView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search titles…"));
        let quality_input = cx.new(|cx| InputState::new(window, cx).placeholder("blank = Auto"));
        let season_input = cx.new(|cx| InputState::new(window, cx).placeholder("0"));
        let episode_input = cx.new(|cx| InputState::new(window, cx).placeholder("0"));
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

    fn play_selected(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.list.read(cx).delegate().selected_match().cloned() else {
            self.status = "No match selected — search first, then Enter plays.".into();
            cx.notify();
            return;
        };
        match contract::spawn_play(
            &self.playr,
            &self.searched_query.clone(),
            m.index,
            &self.searched_params.clone(),
        ) {
            Ok(()) => {
                self.last_played = contract::primary_text(&m).into();
                self.status = format!("Playing #{} via playr…", m.index).into();
            }
            Err(e) => self.status = format!("Play failed: {e}").into(),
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
        match contract::spawn_history_entry(&self.playr, &entry) {
            Ok(()) => {
                self.last_played = contract::history_row_text(&entry).into();
                self.status = format!("Playing \"{}\" via playr…", entry.title).into();
            }
            Err(e) => self.status = format!("Play failed: {e}").into(),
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
            PaletteAction::ContinueWatching => match contract::spawn_continue(&self.playr) {
                Ok(()) => self.status = "Continuing via playr…".into(),
                Err(e) => self.status = format!("Continue failed: {e}").into(),
            },
            PaletteAction::NextEpisode => match contract::spawn_next(&self.playr) {
                Ok(()) => self.status = "Playing next episode via playr…".into(),
                Err(e) => self.status = format!("Next episode failed: {e}").into(),
            },
            PaletteAction::RefreshHistory => self.trigger_history(window, cx),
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

fn control_field<'a>(
    label: &'a str,
    input: &'a Entity<InputState>,
    width: f32,
) -> impl IntoElement + 'a {
    div()
        .flex()
        .flex_row()
        .gap_1()
        .items_center()
        .child(label.to_string())
        .child(div().w(px(width)).child(Input::new(input)))
}

impl Render for PlayrView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Deferred background/palette callbacks land here, where a
        // Window exists.
        self.apply_pending_search(window, cx);
        self.apply_pending_history(window, cx);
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

        let palette_query = self.command_state.read(cx).query(cx);
        let visible_actions = contract::palette_visible(&palette_query);
        let weak_confirm = cx.weak_entity();
        let visible_for_confirm = visible_actions.clone();
        let weak_cancel = cx.weak_entity();

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(0x1e1e2e))
            .text_color(rgb(0xcdd6f4))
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
            .child(div().text_xl().child("playr"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().child(Input::new(&self.input)))
                    .child(control_field("Quality", &self.quality_input, 110.0))
                    .child(control_field("Season", &self.season_input, 64.0))
                    .child(control_field("Episode", &self.episode_input, 64.0))
                    .child(control_field("Sub-lang", &self.sub_lang_input, 84.0))
                    .child(control_field("Sub-pick", &self.sub_pick_input, 64.0)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .border_1()
                            .border_color(rgb(0x888888))
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .cursor_pointer()
                            .id("search-btn")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.trigger_search(window, cx)
                            }))
                            .child("Search"),
                    )
                    .child(
                        div()
                            .border_1()
                            .border_color(rgb(0x888888))
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .cursor_pointer()
                            .id("next-btn")
                            .on_click(cx.listener(|this, _, _window, cx| {
                                match contract::spawn_next(&this.playr.clone()) {
                                    Ok(()) => {
                                        this.status = "Playing next episode via playr…".into()
                                    }
                                    Err(e) => {
                                        this.status = format!("Next episode failed: {e}").into()
                                    }
                                }
                                cx.notify();
                            }))
                            .child("Next episode"),
                    )
                    .child(
                        div()
                            .border_1()
                            .border_color(rgb(0x888888))
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .cursor_pointer()
                            .id("continue-btn")
                            .on_click(cx.listener(|this, _, _window, cx| {
                                match contract::spawn_continue(&this.playr.clone()) {
                                    Ok(()) => this.status = "Continuing via playr…".into(),
                                    Err(e) => {
                                        this.status = format!("Continue failed: {e}").into()
                                    }
                                }
                                cx.notify();
                            }))
                            .child("Continue"),
                    )
                    .child(
                        div().text_xs().text_color(rgb(0x8888aa)).child(
                            "Enter search/play · ↑/↓ select · Ctrl-K palette · click a row or Enter on it to play",
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_h_0().child(List::new(&self.list)))
                    .child(
                        div()
                            .w(px(280.0))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_sm().child("History"))
                                    .child(
                                        div()
                                            .border_1()
                                            .border_color(rgb(0x888888))
                                            .rounded_md()
                                            .px_2()
                                            .py_0()
                                            .cursor_pointer()
                                            .id("refresh-history-btn")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.trigger_history(window, cx)
                                            }))
                                            .child("Refresh"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .child(List::new(&self.history_list)),
                            ),
                    ),
            )
            .child(
                StatusBar::new()
                    .left(self.status.clone())
                    .right(self.last_played.clone()),
            )
            .when(self.palette_open, |root| {
                root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(rgb(0x000000))
                        .opacity(0.55)
                        .flex()
                        .items_start()
                        .justify_center()
                        .pt_16()
                        .child(
                            div().w(px(480.0)).child(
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
