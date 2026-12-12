//! `playr-gui`: a minimal egui front-end over the `playr` CLI (Shape B).
//!
//! Searching shells out to `playr find <query> --list --json` and
//! playback to `playr find <query> --pick <index>`, so all engine,
//! VPN-gate and VLC behaviour stays in the `playr` binary itself.
//! Optional quality/season/episode controls are only forwarded when
//! set, and the history panel shells out to `playr history --json`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};

/// One search match, per the `find --json` schema (Task A).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Match {
    index: u32,
    title: String,
    describe: String,
    episode_title: Option<String>,
    year: Option<i64>,
    season: Option<u32>,
    episode: Option<u32>,
    episode_end: Option<u32>,
    is_pack: bool,
    quality: Option<u32>,
    seeds: i64,
    downloads: i64,
    source: String,
    engine: Option<String>,
    magnet: Option<String>,
    page_url: Option<String>,
    identifier: Option<String>,
}

/// The top-level `find --json` response object.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SearchResponse {
    query: String,
    season: Option<u32>,
    episode: Option<u32>,
    matches: Vec<Match>,
}

/// Quality presets offered by the GUI combo, `Auto` (`None`) first.
const QUALITY_PRESETS: [Option<u32>; 10] = [
    None,
    Some(144),
    Some(240),
    Some(360),
    Some(480),
    Some(720),
    Some(1080),
    Some(1440),
    Some(2160),
    Some(4320),
];

/// Optional search/play controls forwarded to `playr` only when set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct SearchParams {
    quality: Option<u32>,
    season: Option<u32>,
    episode: Option<u32>,
}

/// One `history --json` entry (Task A2 schema), most-recent-first.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HistoryEntry {
    title: String,
    kind: String,
    season: Option<u32>,
    episode: Option<u32>,
    played_at: u64,
    position_secs: Option<u64>,
}

// ---------------------------------------------------------------------------
// JSON parsing (serde_json::Value; no new derive dependency)
// ---------------------------------------------------------------------------

/// String field of a JSON object, if present and a string.
fn field_str<'a>(value: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(serde_json::Value::as_str)
}

/// Owned string field of a JSON object, if present and a string.
fn opt_string(value: &serde_json::Value, key: &str) -> Option<String> {
    field_str(value, key).map(str::to_owned)
}

/// Non-empty optional string field (empty strings count as absent).
fn opt_nonempty_string(value: &serde_json::Value, key: &str) -> Option<String> {
    opt_string(value, key).filter(|s| !s.is_empty())
}

/// `u32` field of a JSON object, if present and in range.
fn opt_u32(value: &serde_json::Value, key: &str) -> Option<u32> {
    value
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
}

/// `i64` field of a JSON object, if present.
fn opt_i64(value: &serde_json::Value, key: &str) -> Option<i64> {
    value.get(key).and_then(serde_json::Value::as_i64)
}

/// `u64` field of a JSON object, if present.
fn opt_u64(value: &serde_json::Value, key: &str) -> Option<u64> {
    value.get(key).and_then(serde_json::Value::as_u64)
}

/// Parse one match object; missing optional fields become `None`/defaults.
fn parse_match(value: &serde_json::Value) -> Match {
    let title = opt_string(value, "title").unwrap_or_default();
    Match {
        index: opt_u32(value, "index").unwrap_or(0),
        // `describe` is always emitted by the backend; fall back to the
        // title so a schema-skewed payload still renders something sane.
        describe: opt_nonempty_string(value, "describe").unwrap_or_else(|| title.clone()),
        title,
        episode_title: opt_nonempty_string(value, "episode_title"),
        year: opt_i64(value, "year"),
        season: opt_u32(value, "season"),
        episode: opt_u32(value, "episode"),
        episode_end: opt_u32(value, "episode_end"),
        is_pack: value
            .get("is_pack")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        quality: opt_u32(value, "quality"),
        seeds: opt_i64(value, "seeds").unwrap_or(0),
        downloads: opt_i64(value, "downloads").unwrap_or(0),
        source: opt_string(value, "source").unwrap_or_default(),
        engine: opt_nonempty_string(value, "engine"),
        magnet: opt_nonempty_string(value, "magnet"),
        page_url: opt_nonempty_string(value, "page_url"),
        identifier: opt_nonempty_string(value, "identifier"),
    }
}

/// Parse the `find --json` stdout payload into typed structs.
///
/// # Errors
/// Returns an error message when the payload is not valid JSON, is not
/// an object, or has no `matches` array. Missing optional fields inside
/// a match are tolerated (see [`parse_match`]).
fn parse_search_output(text: &str) -> Result<SearchResponse, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("invalid JSON from playr: {e}"))?;
    let matches = value
        .get("matches")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "playr JSON has no \"matches\" array".to_string())?;
    Ok(SearchResponse {
        query: opt_string(&value, "query").unwrap_or_default(),
        season: opt_u32(&value, "season"),
        episode: opt_u32(&value, "episode"),
        matches: matches.iter().map(parse_match).collect(),
    })
}

/// Parse one history entry; missing/null optionals become `None`/defaults.
fn parse_history_entry(value: &serde_json::Value) -> HistoryEntry {
    HistoryEntry {
        title: opt_string(value, "title").unwrap_or_default(),
        kind: opt_nonempty_string(value, "kind").unwrap_or_default(),
        season: opt_u32(value, "season"),
        episode: opt_u32(value, "episode"),
        played_at: opt_u64(value, "played_at").unwrap_or(0),
        position_secs: opt_u64(value, "position_secs"),
    }
}

/// Parse the `history --json` stdout payload (`{"entries":[...]}`).
///
/// # Errors
/// Returns an error message when the payload is not valid JSON, is not
/// an object, or has no `entries` array. Missing/null optional fields
/// inside an entry are tolerated (see [`parse_history_entry`]).
fn parse_history_output(text: &str) -> Result<Vec<HistoryEntry>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("invalid JSON from playr: {e}"))?;
    let entries = value
        .get("entries")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "playr JSON has no \"entries\" array".to_string())?;
    Ok(entries.iter().map(parse_history_entry).collect())
}

// ---------------------------------------------------------------------------
// playr binary resolution and command construction
// ---------------------------------------------------------------------------

/// Resolve `playr` relative to `dir`: a sibling binary named `playr`
/// wins when it exists, otherwise fall back to `playr` on `PATH`.
fn resolve_playr_in(dir: &Path) -> PathBuf {
    let candidate = dir.join("playr");
    if candidate.is_file() {
        candidate
    } else {
        PathBuf::from("playr")
    }
}

/// Resolve `playr` as a sibling of the current executable, else `PATH`.
fn resolve_playr() -> PathBuf {
    std::env::current_exe().map_or_else(
        |_| PathBuf::from("playr"),
        |exe| {
            exe.parent()
                .map_or_else(|| PathBuf::from("playr"), resolve_playr_in)
        },
    )
}

/// Quality preset at `index` (`None` for Auto / out of range).
const fn quality_preset(index: usize) -> Option<u32> {
    match index {
        1 => Some(144),
        2 => Some(240),
        3 => Some(360),
        4 => Some(480),
        5 => Some(720),
        6 => Some(1080),
        7 => Some(1440),
        8 => Some(2160),
        9 => Some(4320),
        _ => None,
    }
}

/// Combo label for a quality preset: `Auto` or e.g. `720p`.
fn quality_label(quality: Option<u32>) -> String {
    quality.map_or_else(|| "Auto".to_owned(), |height| format!("{height}p"))
}

/// Parse one numeric control field: empty/`0` means unset (`None`).
///
/// # Errors
/// Returns an error message for non-numeric input (or values that do
/// not fit in `u32`).
fn parse_optional_field(text: &str, field: &str) -> Result<Option<u32>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let value: u32 = trimmed
        .parse()
        .map_err(|_| format!("{field} must be a number (0 or empty = unset)."))?;
    Ok(if value == 0 { None } else { Some(value) })
}

/// Validate search params: an episode without a season is an error.
///
/// # Errors
/// Returns an error message when `episode` is set but `season` is not,
/// mirroring the CLI's `requires = "season"` constraint.
fn validate_params(params: &SearchParams) -> Result<(), String> {
    if params.episode.is_some() && params.season.is_none() {
        return Err("Episode needs a season: set Season first (0/empty = unset).".to_owned());
    }
    Ok(())
}

/// Build [`SearchParams`] from the GUI control fields and validate them.
///
/// # Errors
/// Non-numeric season/episode text, or an episode without a season.
fn params_from_fields(
    quality: Option<u32>,
    season_text: &str,
    episode_text: &str,
) -> Result<SearchParams, String> {
    let params = SearchParams {
        quality,
        season: parse_optional_field(season_text, "Season")?,
        episode: parse_optional_field(episode_text, "Episode")?,
    };
    validate_params(&params)?;
    Ok(params)
}

/// Append `--quality/--season/--episode` args for whichever are set.
fn push_param_args(args: &mut Vec<String>, params: &SearchParams) {
    if let Some(quality) = params.quality {
        args.push("--quality".to_owned());
        args.push(quality.to_string());
    }
    if let Some(season) = params.season {
        args.push("--season".to_owned());
        args.push(season.to_string());
    }
    if let Some(episode) = params.episode {
        args.push("--episode".to_owned());
        args.push(episode.to_string());
    }
}

/// Arguments for a search: `find <query> --list --json` (the whole query
/// is one argument; playr itself parses any `SxxExx` tokens).
#[cfg(test)]
fn search_args(query: &str) -> Vec<String> {
    search_args_with_params(query, &SearchParams::default())
}

/// Search args plus any set quality/season/episode controls.
fn search_args_with_params(query: &str, params: &SearchParams) -> Vec<String> {
    let mut args = vec![
        "find".to_owned(),
        query.to_owned(),
        "--list".to_owned(),
        "--json".to_owned(),
    ];
    push_param_args(&mut args, params);
    args
}

/// Arguments for playback: `find <query> --pick <index>`.
#[cfg(test)]
fn play_args(query: &str, index: u32) -> Vec<String> {
    play_args_with_params(query, index, &SearchParams::default())
}

/// Play args plus any set quality/season/episode controls.
fn play_args_with_params(query: &str, index: u32, params: &SearchParams) -> Vec<String> {
    let mut args = vec![
        "find".to_owned(),
        query.to_owned(),
        "--pick".to_owned(),
        index.to_string(),
    ];
    push_param_args(&mut args, params);
    args
}

/// Arguments for "Next episode": `playr --next`.
fn next_args() -> Vec<String> {
    vec!["--next".to_owned()]
}

/// Arguments for "Continue": `playr --continue`.
fn continue_args() -> Vec<String> {
    vec!["--continue".to_owned()]
}

/// Arguments for the history panel: `history --json`.
fn history_args() -> Vec<String> {
    vec!["history".to_owned(), "--json".to_owned()]
}

/// Arguments to replay a history entry: a movie plays its title
/// directly (`playr "<title>"`); an episode searches `find` with its
/// season/episode (best match, no `--pick`). An episode entry missing
/// its season/episode falls back to playing the title directly.
fn history_play_args(entry: &HistoryEntry) -> Vec<String> {
    if entry.kind == "episode" {
        if let (Some(season), Some(episode)) = (entry.season, entry.episode) {
            return vec![
                "find".to_owned(),
                entry.title.clone(),
                "--season".to_owned(),
                season.to_string(),
                "--episode".to_owned(),
                episode.to_string(),
            ];
        }
    }
    vec![entry.title.clone()]
}

/// Build (but do not run) a `playr` command from an argument list.
fn build_command(playr: &Path, args: &[String]) -> Command {
    let mut cmd = Command::new(playr);
    cmd.args(args);
    cmd
}

/// Build (but do not run) the search command.
#[cfg(test)]
fn build_search_command(playr: &Path, query: &str) -> Command {
    build_search_command_with_params(playr, query, &SearchParams::default())
}

/// Build (but do not run) the search command with control params.
fn build_search_command_with_params(playr: &Path, query: &str, params: &SearchParams) -> Command {
    build_command(playr, &search_args_with_params(query, params))
}

/// Build (but do not run) the playback command.
#[cfg(test)]
fn build_play_command(playr: &Path, query: &str, index: u32) -> Command {
    build_play_command_with_params(playr, query, index, &SearchParams::default())
}

/// Build (but do not run) the playback command with control params.
fn build_play_command_with_params(
    playr: &Path,
    query: &str,
    index: u32,
    params: &SearchParams,
) -> Command {
    build_command(playr, &play_args_with_params(query, index, params))
}

/// Build (but do not run) the "Next episode" command.
fn build_next_command(playr: &Path) -> Command {
    build_command(playr, &next_args())
}

/// Build (but do not run) the "Continue" command.
fn build_continue_command(playr: &Path) -> Command {
    build_command(playr, &continue_args())
}

/// Build (but do not run) the history command.
fn build_history_command(playr: &Path) -> Command {
    build_command(playr, &history_args())
}

/// Build (but do not run) the command replaying a history entry.
fn build_history_play_command(playr: &Path, entry: &HistoryEntry) -> Command {
    build_command(playr, &history_play_args(entry))
}

/// Run a search with control params synchronously and parse `--json`.
///
/// # Errors
/// Spawn failure, a non-zero exit from playr (its stderr is surfaced),
/// or an unparsable payload.
fn run_search_with_params(
    playr: &Path,
    query: &str,
    params: &SearchParams,
) -> Result<SearchResponse, String> {
    let output = build_search_command_with_params(playr, query, params)
        .output()
        .map_err(|e| format!("failed to run {}: {e}", playr.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        return Err(if stderr.is_empty() {
            format!("playr exited with {}", output.status)
        } else {
            stderr.to_owned()
        });
    }
    parse_search_output(&String::from_utf8_lossy(&output.stdout))
}

/// Run `history --json` synchronously and parse its payload.
///
/// # Errors
/// Spawn failure, a non-zero exit from playr (its stderr is surfaced),
/// or an unparsable payload.
fn run_history(playr: &Path) -> Result<Vec<HistoryEntry>, String> {
    let output = build_history_command(playr)
        .output()
        .map_err(|e| format!("failed to run {}: {e}", playr.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        return Err(if stderr.is_empty() {
            format!("playr exited with {}", output.status)
        } else {
            stderr.to_owned()
        });
    }
    parse_history_output(&String::from_utf8_lossy(&output.stdout))
}

/// Spawn a `playr` command detached: the child is not waited on
/// (dropping a `Child` handle does not kill it), so VLC/playr outlive
/// the click.
///
/// # Errors
/// Returns an error message if the spawn itself fails.
/// Spawn an already-built `playr` command detached.
///
/// # Errors
/// Returns an error message if the spawn itself fails.
fn spawn_command(mut cmd: Command, playr: &Path) -> Result<(), String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to launch {}: {e}", playr.display()))
}

/// Spawn playback detached with the params that produced the results.
///
/// # Errors
/// Returns an error message if the spawn itself fails.
fn spawn_play_with_params(
    playr: &Path,
    query: &str,
    index: u32,
    params: &SearchParams,
) -> Result<(), String> {
    spawn_command(
        build_play_command_with_params(playr, query, index, params),
        playr,
    )
}

/// Spawn `playr --next` detached.
///
/// # Errors
/// Returns an error message if the spawn itself fails.
fn spawn_next(playr: &Path) -> Result<(), String> {
    spawn_command(build_next_command(playr), playr)
}

/// Spawn `playr --continue` detached.
///
/// # Errors
/// Returns an error message if the spawn itself fails.
fn spawn_continue(playr: &Path) -> Result<(), String> {
    spawn_command(build_continue_command(playr), playr)
}

/// Spawn the replay command for a history entry, detached.
///
/// # Errors
/// Returns an error message if the spawn itself fails.
fn spawn_history_entry(playr: &Path, entry: &HistoryEntry) -> Result<(), String> {
    spawn_command(build_history_play_command(playr, entry), playr)
}

// ---------------------------------------------------------------------------
// Row text helpers
// ---------------------------------------------------------------------------

/// Primary row text: `describe`, plus `— "<episode_title>"` when present.
fn primary_text(m: &Match) -> String {
    match &m.episode_title {
        Some(title) if !title.is_empty() => format!("{} — \"{title}\"", m.describe),
        _ => m.describe.clone(),
    }
}

/// Secondary row text: engine, quality and seeds, omitting absent parts.
fn secondary_text(m: &Match) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(engine) = &m.engine {
        if !engine.is_empty() {
            parts.push(engine.clone());
        }
    }
    if let Some(quality) = m.quality {
        parts.push(format!("{quality}p"));
    }
    if let Some(identifier) = &m.identifier {
        if m.source == "archive" && !identifier.is_empty() {
            parts.push(identifier.clone());
        }
    }
    parts.push(format!("seeds {}", m.seeds));
    parts.join(" · ")
}

/// Format a resume position as `h:mm:ss` (e.g. `0` → `0:00:00`).
fn format_position(position_secs: u64) -> String {
    let hours = position_secs / 3600;
    let minutes = (position_secs % 3600) / 60;
    let seconds = position_secs % 60;
    format!("{hours}:{minutes:02}:{seconds:02}")
}

/// Format an optional resume position, `—` when there is none.
fn format_position_opt(position_secs: Option<u64>) -> String {
    position_secs.map_or_else(|| "—".to_owned(), format_position)
}

/// History row text: title, plus `SxxExx` for episode entries with
/// both numbers, plus the resume position (or `—`).
fn history_row_text(entry: &HistoryEntry) -> String {
    let episode = if entry.kind == "episode" {
        match (entry.season, entry.episode) {
            (Some(season), Some(episode)) => format!(" S{season:02}E{episode:02}"),
            _ => String::new(),
        }
    } else {
        String::new()
    };
    format!(
        "{}{episode} · {}",
        entry.title,
        format_position_opt(entry.position_secs)
    )
}

/// Move a selection by one row, clamped to `0..len` (empty list → 0).
fn move_selection(current: usize, down: bool, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let moved = if down {
        current.saturating_add(1)
    } else {
        current.saturating_sub(1)
    };
    moved.min(len - 1)
}

// ---------------------------------------------------------------------------
// egui application
// ---------------------------------------------------------------------------

const SEARCH_ID: &str = "playr-search";

struct PlayrGui {
    query: String,
    searched_query: String,
    searched_params: SearchParams,
    quality_index: usize,
    season_text: String,
    episode_text: String,
    matches: Vec<Match>,
    selected: usize,
    status: String,
    playr: PathBuf,
    pending: Option<Receiver<Result<SearchResponse, String>>>,
    history_entries: Vec<HistoryEntry>,
    pending_history: Option<Receiver<Result<Vec<HistoryEntry>, String>>>,
    search_focused: bool,
    initial_focus_done: bool,
}

/// Widget outcomes collected while rendering, acted on after the
/// panel closure so the UI code never borrows `self` twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UiAction {
    Search,
    Next,
    Continue,
    RefreshHistory,
}

#[derive(Debug, Default)]
struct UiFlags {
    action: Option<UiAction>,
    focused: bool,
    play_at: Option<usize>,
    history_play_at: Option<usize>,
}

impl PlayrGui {
    fn new() -> Self {
        let mut gui = Self {
            query: String::new(),
            searched_query: String::new(),
            searched_params: SearchParams::default(),
            quality_index: 0,
            season_text: String::new(),
            episode_text: String::new(),
            matches: Vec::new(),
            selected: 0,
            status: "Type a search and press Enter.".to_owned(),
            playr: resolve_playr(),
            pending: None,
            history_entries: Vec::new(),
            pending_history: None,
            search_focused: false,
            initial_focus_done: false,
        };
        gui.trigger_history();
        gui
    }

    /// Dispatch a search on a background thread; results are polled
    /// in [`Self::poll_search`] so the UI stays responsive.
    fn trigger_search(&mut self) {
        let query = self.query.trim().to_owned();
        if query.is_empty() {
            "Enter a search query first.".clone_into(&mut self.status);
            return;
        }
        let params = match params_from_fields(
            quality_preset(self.quality_index),
            &self.season_text,
            &self.episode_text,
        ) {
            Ok(params) => params,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        self.searched_query.clone_from(&query);
        self.searched_params = params;
        self.status = format!("Searching for \"{query}\"…");
        let (tx, rx) = std::sync::mpsc::channel();
        self.pending = Some(rx);
        // The thread owns its copies; they are dropped when it finishes.
        let playr = self.playr.clone();
        std::thread::spawn(move || {
            let _ = tx.send(run_search_with_params(&playr, &query, &params));
        });
    }

    /// Dispatch a history load on a background thread (like search);
    /// results are polled in [`Self::poll_history`].
    fn trigger_history(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.pending_history = Some(rx);
        let playr = self.playr.clone();
        std::thread::spawn(move || {
            let _ = tx.send(run_history(&playr));
        });
    }

    /// Collect a finished background history load, if any. A parse or
    /// spawn failure surfaces in the status line and empties the panel.
    fn poll_history(&mut self, ctx: &eframe::egui::Context) {
        let mut finished = None;
        let mut disconnected = false;
        if let Some(rx) = &self.pending_history {
            match rx.try_recv() {
                Ok(result) => finished = Some(result),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => disconnected = true,
            }
        }
        if self.pending_history.is_some() && finished.is_none() && !disconnected {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if finished.is_some() || disconnected {
            self.pending_history = None;
        }
        if disconnected && finished.is_none() {
            self.history_entries.clear();
            "History failed: background load ended unexpectedly.".clone_into(&mut self.status);
        }
        if let Some(result) = finished {
            match result {
                Ok(entries) => {
                    self.history_entries = entries;
                }
                Err(e) => {
                    self.history_entries.clear();
                    self.status = format!("History failed: {e}");
                }
            }
        }
    }

    /// Collect a finished background search, if any.
    fn poll_search(&mut self, ctx: &eframe::egui::Context) {
        let mut finished = None;
        let mut disconnected = false;
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => finished = Some(result),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => disconnected = true,
            }
        }
        if self.pending.is_some() && finished.is_none() && !disconnected {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if finished.is_some() || disconnected {
            self.pending = None;
        }
        if let Some(result) = finished {
            match result {
                Ok(response) => {
                    self.matches = response.matches;
                    self.selected = 0;
                    self.status = format!(
                        "{} match(es) for \"{}\"",
                        self.matches.len(),
                        self.searched_query
                    );
                }
                Err(e) => {
                    self.matches.clear();
                    self.selected = 0;
                    self.status = format!("Search failed: {e}");
                }
            }
        }
    }

    /// Play the currently selected match via `playr find --pick`.
    fn trigger_play(&mut self) {
        let Some(m) = self.matches.get(self.selected) else {
            "No match selected.".clone_into(&mut self.status);
            return;
        };
        let index = m.index;
        match spawn_play_with_params(
            &self.playr,
            &self.searched_query,
            index,
            &self.searched_params,
        ) {
            Ok(()) => {
                self.status = format!("Playing #{index} in VLC via playr…");
            }
            Err(e) => {
                self.status = format!("Play failed: {e}");
            }
        }
    }

    /// Spawn `playr --next` detached; spawn failure goes to the status.
    fn trigger_next(&mut self) {
        match spawn_next(&self.playr) {
            Ok(()) => {
                "Playing next episode via playr…".clone_into(&mut self.status);
            }
            Err(e) => {
                self.status = format!("Next episode failed: {e}");
            }
        }
    }

    /// Spawn `playr --continue` detached; spawn failure goes to status.
    fn trigger_continue(&mut self) {
        match spawn_continue(&self.playr) {
            Ok(()) => {
                "Continuing via playr…".clone_into(&mut self.status);
            }
            Err(e) => {
                self.status = format!("Continue failed: {e}");
            }
        }
    }

    /// Replay the history entry at `index` via the `playr` binary.
    fn trigger_history_play(&mut self, index: usize) {
        let Some(entry) = self.history_entries.get(index) else {
            "No history entry selected.".clone_into(&mut self.status);
            return;
        };
        let title = entry.title.clone();
        match spawn_history_entry(&self.playr, entry) {
            Ok(()) => {
                self.status = format!("Playing \"{title}\" via playr…");
            }
            Err(e) => {
                self.status = format!("Play failed: {e}");
            }
        }
    }

    /// Search row: query field plus Search button.
    fn search_row(
        &mut self,
        ui: &mut eframe::egui::Ui,
        search_id: eframe::egui::Id,
        flags: &mut UiFlags,
    ) {
        ui.horizontal(|ui| {
            let response = ui.add(
                eframe::egui::TextEdit::singleline(&mut self.query)
                    .id(search_id)
                    .hint_text("Search playr…  (/ to focus)")
                    .desired_width(420.0),
            );
            flags.focused = response.has_focus();
            if ui.button("Search").clicked() {
                flags.action = Some(UiAction::Search);
            }
        });
    }

    /// Controls row: quality combo, season/episode fields, Next/Continue.
    fn controls_row(&mut self, ui: &mut eframe::egui::Ui, flags: &mut UiFlags) {
        ui.horizontal(|ui| {
            eframe::egui::ComboBox::from_label("Quality")
                .selected_text(quality_label(quality_preset(self.quality_index)))
                .show_ui(ui, |ui| {
                    for (i, preset) in QUALITY_PRESETS.iter().enumerate() {
                        let label = quality_label(*preset);
                        ui.selectable_value(&mut self.quality_index, i, label);
                    }
                });
            ui.label("Season:");
            let season_response = ui.add(
                eframe::egui::TextEdit::singleline(&mut self.season_text)
                    .hint_text("0 = unset")
                    .desired_width(60.0),
            );
            flags.focused = flags.focused || season_response.has_focus();
            ui.label("Episode:");
            let episode_response = ui.add(
                eframe::egui::TextEdit::singleline(&mut self.episode_text)
                    .hint_text("0 = unset")
                    .desired_width(60.0),
            );
            flags.focused = flags.focused || episode_response.has_focus();
            if ui.button("Next episode").clicked() {
                flags.action = Some(UiAction::Next);
            }
            if ui.button("Continue").clicked() {
                flags.action = Some(UiAction::Continue);
            }
        });
    }

    /// Results list; clicking a row records it for playback.
    fn results_list(&mut self, ui: &mut eframe::egui::Ui, flags: &mut UiFlags) {
        eframe::egui::ScrollArea::vertical()
            .max_height(200.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, m) in self.matches.iter().enumerate() {
                    let selected = i == self.selected;
                    ui.vertical(|ui| {
                        if ui.selectable_label(selected, primary_text(m)).clicked() {
                            flags.play_at = Some(i);
                            self.selected = i;
                        }
                        let secondary = secondary_text(m);
                        if !secondary.is_empty() {
                            ui.label(eframe::egui::RichText::new(secondary).small().weak());
                        }
                    });
                }
            });
    }

    /// History panel: heading + Refresh, then clickable entry rows.
    fn history_panel(&mut self, ui: &mut eframe::egui::Ui, flags: &mut UiFlags) {
        ui.horizontal(|ui| {
            ui.label(eframe::egui::RichText::new("History").strong());
            if ui.button("Refresh").clicked() {
                flags.action = Some(UiAction::RefreshHistory);
            }
        });
        eframe::egui::ScrollArea::vertical()
            .max_height(160.0)
            .auto_shrink([false, false])
            .id_salt("playr-history")
            .show(ui, |ui| {
                for (i, entry) in self.history_entries.iter().enumerate() {
                    if ui
                        .selectable_label(false, history_row_text(entry))
                        .clicked()
                    {
                        flags.history_play_at = Some(i);
                    }
                }
            });
    }
}

impl eframe::App for PlayrGui {
    fn update(&mut self, ctx: &eframe::egui::Context, _frame: &mut eframe::Frame) {
        use eframe::egui::Key;

        self.poll_search(ctx);
        self.poll_history(ctx);

        let search_id = eframe::egui::Id::new(SEARCH_ID);
        if !self.initial_focus_done {
            self.initial_focus_done = true;
            ctx.memory_mut(|memory| memory.request_focus(search_id));
        }

        let focused_before = self.search_focused;
        let (slash, up, down, enter) = ctx.input(|i| {
            (
                i.key_pressed(Key::Slash),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
            )
        });
        if slash && !focused_before {
            ctx.memory_mut(|memory| memory.request_focus(search_id));
        }
        if down {
            self.selected = move_selection(self.selected, true, self.matches.len());
        }
        if up {
            self.selected = move_selection(self.selected, false, self.matches.len());
        }
        // Enter searches while the search field is focused; otherwise
        // it plays the selected row.
        let enter_search = enter && focused_before;
        let enter_play = enter && !focused_before && !self.matches.is_empty();

        let mut flags = UiFlags::default();

        eframe::egui::CentralPanel::default().show(ctx, |ui| {
            self.search_row(ui, search_id, &mut flags);
            self.controls_row(ui, &mut flags);

            ui.separator();
            self.results_list(ui, &mut flags);

            ui.separator();
            self.history_panel(ui, &mut flags);

            ui.separator();
            ui.label(&self.status);
        });

        self.search_focused = flags.focused;

        match flags.action {
            Some(UiAction::RefreshHistory) => self.trigger_history(),
            Some(UiAction::Next) => self.trigger_next(),
            Some(UiAction::Continue) => self.trigger_continue(),
            _ => {}
        }
        if let Some(index) = flags.history_play_at {
            self.trigger_history_play(index);
        }
        if enter_search || flags.action == Some(UiAction::Search) {
            self.trigger_search();
        } else if enter_play || flags.play_at.is_some() {
            self.trigger_play();
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([720.0, 560.0])
            .with_title("playr"),
        ..Default::default()
    };
    eframe::run_native(
        "playr",
        options,
        Box::new(|_cc| Ok(Box::new(PlayrGui::new()))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_JSON: &str = r#"{
        "query": "sintel",
        "season": null,
        "episode": null,
        "matches": [
            {
                "index": 1,
                "title": "Sintel 2010 1080p web-dl",
                "describe": "Sintel.2010.1080p.WEB-DL.x264 (library)",
                "episode_title": "Director's cut",
                "year": 2010,
                "season": null,
                "episode": null,
                "episode_end": null,
                "is_pack": false,
                "quality": 1080,
                "seeds": 42,
                "downloads": 7,
                "source": "magnet",
                "engine": "Knaben",
                "magnet": "magnet:?xt=urn:btih:abc",
                "page_url": null,
                "identifier": null
            },
            {
                "index": 2,
                "title": "Sintel archive copy",
                "describe": "Sintel (archive)",
                "episode_title": null,
                "year": null,
                "season": 1,
                "episode": 2,
                "episode_end": 3,
                "is_pack": true,
                "quality": null,
                "seeds": 0,
                "downloads": 0,
                "source": "archive",
                "engine": "Archive",
                "magnet": null,
                "page_url": null,
                "identifier": "sintel-2010"
            }
        ]
    }"#;

    #[test]
    fn parse_search_output_reads_full_sample_payload() {
        let response = parse_search_output(SAMPLE_JSON).expect("sample parses");
        assert_eq!(response.query, "sintel");
        assert_eq!(response.season, None);
        assert_eq!(response.episode, None);
        assert_eq!(response.matches.len(), 2);

        let first = &response.matches[0];
        assert_eq!(first.index, 1);
        assert_eq!(first.describe, "Sintel.2010.1080p.WEB-DL.x264 (library)");
        assert_eq!(first.episode_title.as_deref(), Some("Director's cut"));
        assert_eq!(first.year, Some(2010));
        assert_eq!(first.quality, Some(1080));
        assert_eq!(first.seeds, 42);
        assert_eq!(first.downloads, 7);
        assert!(!first.is_pack);
        assert_eq!(first.source, "magnet");
        assert_eq!(first.engine.as_deref(), Some("Knaben"));
        assert_eq!(first.magnet.as_deref(), Some("magnet:?xt=urn:btih:abc"));
        assert_eq!(first.page_url, None);
        assert_eq!(first.identifier, None);

        let second = &response.matches[1];
        assert_eq!(second.index, 2);
        assert_eq!(second.source, "archive");
        assert_eq!(second.identifier.as_deref(), Some("sintel-2010"));
        assert_eq!(second.season, Some(1));
        assert_eq!(second.episode_end, Some(3));
        assert!(second.is_pack);
    }

    #[test]
    fn parse_search_output_tolerates_missing_optional_fields() {
        let minimal = r#"{"query":"x","matches":[{"index":3,"source":"page"}]}"#;
        let response = parse_search_output(minimal).expect("minimal payload parses");
        let m = &response.matches[0];
        assert_eq!(m.index, 3);
        assert_eq!(m.source, "page");
        // Missing optionals default rather than failing the whole parse.
        assert_eq!(m.title, "");
        assert_eq!(m.episode_title, None);
        assert_eq!(m.year, None);
        assert_eq!(m.quality, None);
        assert_eq!(m.engine, None);
        assert_eq!(m.page_url, None);
        assert_eq!(m.seeds, 0);
        assert!(!m.is_pack);
    }

    #[test]
    fn parse_search_output_rejects_invalid_json_and_missing_matches() {
        assert!(parse_search_output("not json").is_err());
        assert!(parse_search_output(r#"{"query":"x"}"#).is_err());
        assert!(parse_search_output("[1,2]").is_err());
    }

    #[test]
    fn search_and_play_args_match_the_cli_contract() {
        assert_eq!(
            search_args("sintel S01E02"),
            vec!["find", "sintel S01E02", "--list", "--json"]
        );
        assert_eq!(
            play_args("sintel", 2),
            vec!["find", "sintel", "--pick", "2"]
        );
    }

    #[test]
    fn built_commands_carry_program_and_args() {
        let playr = Path::new("/some/dir/playr");
        let search = build_search_command(playr, "sintel");
        assert_eq!(search.get_program(), playr.as_os_str());
        let search_args: Vec<String> = search
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(search_args, vec!["find", "sintel", "--list", "--json"]);

        let play = build_play_command(playr, "sintel", 1);
        assert_eq!(play.get_program(), playr.as_os_str());
        let play_args: Vec<String> = play
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(play_args, vec!["find", "sintel", "--pick", "1"]);
    }

    fn temp_scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("playr-gui-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    #[test]
    fn resolve_playr_in_prefers_sibling_playr_binary() {
        let dir = temp_scratch_dir("sibling");
        std::fs::write(dir.join("playr"), b"fake").expect("write sibling playr");
        assert_eq!(resolve_playr_in(&dir), dir.join("playr"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_playr_in_falls_back_to_path_name_without_sibling() {
        let dir = temp_scratch_dir("no-sibling");
        assert_eq!(resolve_playr_in(&dir), PathBuf::from("playr"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn sample_match() -> Match {
        Match {
            index: 1,
            title: "Sintel".to_owned(),
            describe: "Sintel.2010.1080p (library)".to_owned(),
            episode_title: Some("Director's cut".to_owned()),
            year: Some(2010),
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            quality: Some(1080),
            seeds: 42,
            downloads: 7,
            source: "magnet".to_owned(),
            engine: Some("Knaben".to_owned()),
            magnet: Some("magnet:?xt=urn:btih:abc".to_owned()),
            page_url: None,
            identifier: None,
        }
    }

    #[test]
    fn primary_text_appends_episode_title_only_when_present() {
        let mut m = sample_match();
        assert_eq!(
            primary_text(&m),
            "Sintel.2010.1080p (library) — \"Director's cut\""
        );
        m.episode_title = None;
        assert_eq!(primary_text(&m), "Sintel.2010.1080p (library)");
    }

    #[test]
    fn secondary_text_includes_engine_quality_and_seeds() {
        let m = sample_match();
        assert_eq!(secondary_text(&m), "Knaben · 1080p · seeds 42");
        let bare = Match {
            engine: None,
            quality: None,
            ..m
        };
        assert_eq!(secondary_text(&bare), "seeds 42");
    }

    #[test]
    fn move_selection_clamps_to_list_bounds() {
        assert_eq!(move_selection(0, true, 3), 1);
        assert_eq!(move_selection(2, true, 3), 2);
        assert_eq!(move_selection(1, false, 3), 0);
        assert_eq!(move_selection(0, false, 3), 0);
        assert_eq!(move_selection(5, false, 3), 2);
        assert_eq!(move_selection(0, true, 0), 0);
    }

    fn sample_params() -> SearchParams {
        SearchParams {
            quality: Some(720),
            season: Some(1),
            episode: Some(2),
        }
    }

    fn sample_history_entry(kind: &str) -> HistoryEntry {
        HistoryEntry {
            title: "Some Show".to_owned(),
            kind: kind.to_owned(),
            season: Some(1),
            episode: Some(2),
            played_at: 1_700_000_000,
            position_secs: Some(3661),
        }
    }

    fn command_args(cmd: &Command) -> Vec<String> {
        cmd.get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn quality_presets_match_plan_list_with_auto_first() {
        assert_eq!(
            QUALITY_PRESETS,
            [
                None,
                Some(144),
                Some(240),
                Some(360),
                Some(480),
                Some(720),
                Some(1080),
                Some(1440),
                Some(2160),
                Some(4320)
            ]
        );
        assert_eq!(quality_preset(0), None);
        assert_eq!(quality_preset(9), Some(4320));
        assert_eq!(quality_preset(10), None);
        assert_eq!(quality_label(None), "Auto");
        assert_eq!(quality_label(Some(720)), "720p");
    }

    #[test]
    fn params_from_fields_treats_zero_and_empty_as_unset() {
        let params = params_from_fields(Some(1080), "", "0").expect("empty/0 are unset");
        assert_eq!(params.quality, Some(1080));
        assert_eq!(params.season, None);
        assert_eq!(params.episode, None);
        let params = params_from_fields(None, " 2 ", "5").expect("trimmed numbers parse");
        assert_eq!(params.season, Some(2));
        assert_eq!(params.episode, Some(5));
    }

    #[test]
    fn params_from_fields_rejects_episode_without_season() {
        assert!(params_from_fields(None, "", "2").is_err());
        assert!(params_from_fields(None, "0", "2").is_err());
        assert!(validate_params(&SearchParams {
            quality: None,
            season: None,
            episode: Some(2),
        })
        .is_err());
        assert!(validate_params(&sample_params()).is_ok());
        assert!(validate_params(&SearchParams::default()).is_ok());
    }

    #[test]
    fn params_from_fields_rejects_non_numeric_season_or_episode() {
        assert!(params_from_fields(None, "x", "").is_err());
        assert!(params_from_fields(None, "1", "two").is_err());
        assert!(params_from_fields(None, "-1", "").is_err());
    }

    #[test]
    fn search_args_with_params_includes_only_set_controls() {
        assert_eq!(
            search_args_with_params("show", &SearchParams::default()),
            vec!["find", "show", "--list", "--json"]
        );
        assert_eq!(
            search_args_with_params("show", &sample_params()),
            vec![
                "find",
                "show",
                "--list",
                "--json",
                "--quality",
                "720",
                "--season",
                "1",
                "--episode",
                "2"
            ]
        );
        assert_eq!(
            search_args_with_params(
                "show",
                &SearchParams {
                    quality: None,
                    season: Some(3),
                    episode: None,
                }
            ),
            vec!["find", "show", "--list", "--json", "--season", "3"]
        );
    }

    #[test]
    fn play_args_with_params_includes_only_set_controls() {
        assert_eq!(
            play_args_with_params("show", 4, &SearchParams::default()),
            vec!["find", "show", "--pick", "4"]
        );
        assert_eq!(
            play_args_with_params(
                "show",
                4,
                &SearchParams {
                    quality: Some(1080),
                    season: None,
                    episode: None,
                }
            ),
            vec!["find", "show", "--pick", "4", "--quality", "1080"]
        );
        assert_eq!(
            play_args_with_params("show", 4, &sample_params()),
            vec![
                "find",
                "show",
                "--pick",
                "4",
                "--quality",
                "720",
                "--season",
                "1",
                "--episode",
                "2"
            ]
        );
    }

    #[test]
    fn built_commands_with_params_carry_program_and_args() {
        let playr = Path::new("/some/dir/playr");
        let search = build_search_command_with_params(playr, "show", &sample_params());
        assert_eq!(search.get_program(), playr.as_os_str());
        assert_eq!(
            command_args(&search),
            vec![
                "find",
                "show",
                "--list",
                "--json",
                "--quality",
                "720",
                "--season",
                "1",
                "--episode",
                "2"
            ]
        );
        let play = build_play_command_with_params(playr, "show", 2, &sample_params());
        assert_eq!(play.get_program(), playr.as_os_str());
        assert_eq!(
            command_args(&play),
            vec![
                "find",
                "show",
                "--pick",
                "2",
                "--quality",
                "720",
                "--season",
                "1",
                "--episode",
                "2"
            ]
        );
    }

    #[test]
    fn next_continue_and_history_args_match_cli_contract() {
        assert_eq!(next_args(), vec!["--next"]);
        assert_eq!(continue_args(), vec!["--continue"]);
        assert_eq!(history_args(), vec!["history", "--json"]);
    }

    #[test]
    fn built_next_continue_and_history_commands_carry_program_and_args() {
        let playr = Path::new("/some/dir/playr");
        let next = build_next_command(playr);
        assert_eq!(next.get_program(), playr.as_os_str());
        assert_eq!(command_args(&next), vec!["--next"]);
        let cont = build_continue_command(playr);
        assert_eq!(cont.get_program(), playr.as_os_str());
        assert_eq!(command_args(&cont), vec!["--continue"]);
        let history = build_history_command(playr);
        assert_eq!(history.get_program(), playr.as_os_str());
        assert_eq!(command_args(&history), vec!["history", "--json"]);
    }

    const SAMPLE_HISTORY_JSON: &str = r#"{
        "entries": [
            {
                "title": "Some Show",
                "kind": "episode",
                "season": 1,
                "episode": 2,
                "played_at": 1700000100,
                "position_secs": 3661
            },
            {
                "title": "Sintel",
                "kind": "movie",
                "season": null,
                "episode": null,
                "played_at": 1700000000,
                "position_secs": null
            }
        ]
    }"#;

    #[test]
    fn parse_history_output_reads_movie_and_episode_entries() {
        let entries = parse_history_output(SAMPLE_HISTORY_JSON).expect("sample parses");
        assert_eq!(entries.len(), 2);
        let episode = &entries[0];
        assert_eq!(episode.title, "Some Show");
        assert_eq!(episode.kind, "episode");
        assert_eq!(episode.season, Some(1));
        assert_eq!(episode.episode, Some(2));
        assert_eq!(episode.played_at, 1_700_000_100);
        assert_eq!(episode.position_secs, Some(3661));
        let movie = &entries[1];
        assert_eq!(movie.title, "Sintel");
        assert_eq!(movie.kind, "movie");
        assert_eq!(movie.season, None);
        assert_eq!(movie.episode, None);
        assert_eq!(movie.position_secs, None);
    }

    #[test]
    fn parse_history_output_tolerates_missing_and_null_optionals() {
        let minimal = r#"{"entries":[{"title":"X","kind":"movie","played_at":7}]}"#;
        let entries = parse_history_output(minimal).expect("minimal payload parses");
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.title, "X");
        assert_eq!(entry.season, None);
        assert_eq!(entry.episode, None);
        assert_eq!(entry.played_at, 7);
        assert_eq!(entry.position_secs, None);
    }

    #[test]
    fn parse_history_output_empty_entries_is_empty_list() {
        let entries = parse_history_output(r#"{"entries":[]}"#).expect("empty parses");
        assert_eq!(entries, Vec::<HistoryEntry>::new());
    }

    #[test]
    fn parse_history_output_rejects_invalid_json_and_missing_entries() {
        assert!(parse_history_output("not json").is_err());
        assert!(parse_history_output(r#"{"entries":{}}"#).is_err());
        assert!(parse_history_output(r#"{"other":[]}"#).is_err());
        assert!(parse_history_output("[1,2]").is_err());
    }

    #[test]
    fn format_position_formats_h_mm_ss_boundaries() {
        assert_eq!(format_position(0), "0:00:00");
        assert_eq!(format_position(59), "0:00:59");
        assert_eq!(format_position(60), "0:01:00");
        assert_eq!(format_position(3599), "0:59:59");
        assert_eq!(format_position(3600), "1:00:00");
        assert_eq!(format_position(3661), "1:01:01");
    }

    #[test]
    fn format_position_opt_shows_dash_when_no_position_saved() {
        assert_eq!(format_position_opt(None), "—");
        assert_eq!(format_position_opt(Some(0)), "0:00:00");
        assert_eq!(format_position_opt(Some(3661)), "1:01:01");
    }

    #[test]
    fn history_row_text_includes_season_episode_and_position() {
        assert_eq!(
            history_row_text(&sample_history_entry("episode")),
            "Some Show S01E02 · 1:01:01"
        );
        let mut movie = sample_history_entry("movie");
        movie.title = "Sintel".to_owned();
        movie.season = None;
        movie.episode = None;
        movie.position_secs = None;
        assert_eq!(history_row_text(&movie), "Sintel · —");
    }

    #[test]
    fn history_play_args_movie_plays_title_directly() {
        let mut movie = sample_history_entry("movie");
        movie.title = "Sintel".to_owned();
        assert_eq!(history_play_args(&movie), vec!["Sintel"]);
        let cmd = build_history_play_command(Path::new("/some/dir/playr"), &movie);
        assert_eq!(command_args(&cmd), vec!["Sintel"]);
    }

    #[test]
    fn history_play_args_episode_uses_find_with_season_and_episode() {
        let episode = sample_history_entry("episode");
        assert_eq!(
            history_play_args(&episode),
            vec!["find", "Some Show", "--season", "1", "--episode", "2"]
        );
        let mut incomplete = sample_history_entry("episode");
        incomplete.season = None;
        assert_eq!(history_play_args(&incomplete), vec!["Some Show"]);
    }
}
