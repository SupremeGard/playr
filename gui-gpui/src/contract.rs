//! playr CLI delegation contract: binary resolution, argv construction,
//! `--json` payload parsing, blocking capture helpers and detached spawns.
//!
//! Mirrors the frozen egui GUI (`src/bin/playr-gui.rs` in the playr repo),
//! which proved this contract: search via `find --list --json`, playback
//! via `find --pick N`, history via `history --json`, plus detached
//! `playr --next` / `playr --continue`. Pure functions only here; all GPUI
//! async plumbing lives in `main.rs`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;

// ---------------------------------------------------------------------------
// `--json` payloads (serde structs; unknown fields ignored, missing
// optional fields tolerated — same tolerance the egui GUI's Value-based
// parser had, except `matches`/`entries` arrays which are required).
// ---------------------------------------------------------------------------

/// One `find --list --json` match (fields the GPUI renders).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct FindMatch {
    #[serde(default)]
    pub index: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default, deserialize_with = "default_describe")]
    pub describe: String,
    #[serde(default)]
    pub episode_title: Option<String>,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub episode: Option<u32>,
    #[serde(default)]
    pub episode_end: Option<u32>,
    #[serde(default)]
    pub is_pack: bool,
    #[serde(default)]
    pub quality: Option<u32>,
    #[serde(default)]
    pub seeds: i64,
    #[serde(default)]
    pub downloads: i64,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub engine: Option<String>,
}

/// `describe` falls back to empty here; [`parse_search_output`] substitutes
/// the title when `describe` is missing/empty, like the egui GUI.
fn default_describe<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

/// Top-level `find --json` response object.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SearchResponse {
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub episode: Option<u32>,
    pub matches: Vec<FindMatch>,
}

/// One `history --json` entry, most-recent-first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct HistoryEntry {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub episode: Option<u32>,
    #[serde(default)]
    pub played_at: u64,
    #[serde(default)]
    pub position_secs: Option<u64>,
    /// Captured opaquely if present (payload may carry a remembered
    /// subtitle preference); `Value` so an unexpected shape never fails
    /// the whole parse. Not rendered in Phase 1.
    #[serde(default)]
    pub subtitle_pref: Option<serde_json::Value>,
}

/// Top-level `history --json` response object.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HistoryResponse {
    pub entries: Vec<HistoryEntry>,
}

/// Parse the `find --list --json` stdout payload.
///
/// # Errors
/// Invalid JSON, or a payload without a `matches` array.
pub fn parse_search_output(text: &str) -> Result<SearchResponse, String> {
    let mut response: SearchResponse =
        serde_json::from_str(text).map_err(|e| format!("invalid JSON from playr: {e}"))?;
    for m in &mut response.matches {
        if m.describe.is_empty() {
            m.describe.clone_from(&m.title);
        }
    }
    Ok(response)
}

/// Parse the `history --json` stdout payload (`{"entries":[...]}`).
///
/// # Errors
/// Invalid JSON, or a payload without an `entries` array.
pub fn parse_history_output(text: &str) -> Result<Vec<HistoryEntry>, String> {
    let response: HistoryResponse =
        serde_json::from_str(text).map_err(|e| format!("invalid JSON from playr: {e}"))?;
    Ok(response.entries)
}

// ---------------------------------------------------------------------------
// `doctor --json` payload (preflight honesty). Schema mirrors
// `doctor_json` in the playr repo (`src/run.rs`): absent values are
// explicit nulls. Unknown/missing optional fields are tolerated.
// ---------------------------------------------------------------------------

/// One tool check in the `doctor --json` payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct DoctorTool {
    #[serde(default)]
    pub bin: Option<String>,
    #[serde(default)]
    pub found: bool,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
}

/// The `vpn` check in the `doctor --json` payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct DoctorVpn {
    #[serde(default)]
    pub present: bool,
    #[serde(default)]
    pub interface: Option<String>,
    #[serde(default)]
    pub configured: Option<String>,
}

/// The `history` check in the `doctor --json` payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct DoctorHistory {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub exists: bool,
}

/// The `features` check in the `doctor --json` payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct DoctorFeatures {
    #[serde(default)]
    pub embedded_torrent: bool,
}

/// Top-level `doctor --json` response object.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct DoctorReport {
    #[serde(default)]
    pub playr_version: String,
    #[serde(default)]
    pub player: DoctorTool,
    #[serde(default)]
    pub ytdlp: DoctorTool,
    #[serde(default)]
    pub ffmpeg: DoctorTool,
    #[serde(default)]
    pub vpn: DoctorVpn,
    #[serde(default)]
    pub history: DoctorHistory,
    #[serde(default)]
    pub features: DoctorFeatures,
}

/// Parse the `doctor --json` stdout payload.
///
/// # Errors
/// Invalid JSON.
pub fn parse_doctor_output(text: &str) -> Result<DoctorReport, String> {
    serde_json::from_str(text).map_err(|e| format!("invalid JSON from playr doctor: {e}"))
}

/// Status-bar model for the VPN check: `Some` warning line when no VPN
/// interface was detected, `Some` confirmation when one is present,
/// `None` only for a report that says nothing (never for a parsed one).
pub fn vpn_status_line(report: &DoctorReport) -> String {
    if report.vpn.present {
        match report.vpn.interface.as_deref() {
            Some(iface) if !iface.is_empty() => format!("VPN: {iface}"),
            _ => "VPN: present".to_owned(),
        }
    } else {
        "VPN: none detected \u{2014} torrent playback needs --allow-no-vpn or a tun interface"
            .to_owned()
    }
}

/// Whether playing a hit of this `source` goes through the torrent
/// engine (the only path gated on a VPN interface).
pub fn is_torrent_source(source: &str) -> bool {
    source.trim().eq_ignore_ascii_case("magnet")
}

/// Pre-spawn warning decision (pure): warn-and-spawn, never block.
/// `Some(warning)` only for a torrent/magnet hit while doctor said no
/// VPN interface is present. Direct/archive/page hits work fine
/// without a VPN, and an unknown doctor result (`None`) never warns.
pub fn play_vpn_warning(source: &str, vpn_present: Option<bool>) -> Option<String> {
    (is_torrent_source(source) && vpn_present == Some(false)).then(|| {
        "Warning: playr will refuse without VPN (Windows interface detection is Linux-only) \
         \u{2014} attempting anyway\u{2026}"
            .to_owned()
    })
}

// ---------------------------------------------------------------------------
// playr binary resolution: PLAYR_BIN env > sibling of current exe > PATH.
// (The egui GUI had env-less sibling-or-PATH; PLAYR_BIN is the spec'd
// Phase-1 addition, tried first so dev/testing can point at any build.)
// ---------------------------------------------------------------------------

/// Sibling binary names tried in `dir`, most specific first.
const SIBLING_NAMES: &[&str] = &["playr.exe", "playr"];

/// Resolve `playr` relative to `dir`: a sibling binary wins when it
/// exists, otherwise fall back to `playr` on `PATH`.
pub fn resolve_playr_in(dir: &Path) -> PathBuf {
    for name in SIBLING_NAMES {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from("playr")
}

/// Pure resolution core (testable without touching the environment):
/// non-empty `PLAYR_BIN` wins, then a sibling of the exe dir, then
/// the bare `"playr"` PATH name.
pub fn resolve_playr_from(env: Option<&OsStr>, exe_dir: Option<&Path>) -> PathBuf {
    if let Some(value) = env {
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    match exe_dir {
        Some(dir) => resolve_playr_in(dir),
        None => PathBuf::from("playr"),
    }
}

/// Resolve the `playr` binary for real (env var + current exe location).
pub fn resolve_playr() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    resolve_playr_from(std::env::var_os("PLAYR_BIN").as_deref(), exe_dir.as_deref())
}

// ---------------------------------------------------------------------------
// Search params + argv construction (arg order mirrors the egui GUI:
// `find <query> --list --json [flags]`, `find <query> --pick N [flags]`;
// the CLI's global flags parse in any position).
// ---------------------------------------------------------------------------

/// Optional search/play controls forwarded to `playr` only when set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchParams {
    pub quality: Option<u32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub sub_lang: Option<String>,
    pub sub_pick: Option<String>,
}

/// Parse one numeric control field: empty/`0` means unset (`None`).
///
/// # Errors
/// Non-numeric input (or a value that does not fit in `u32`).
pub fn parse_optional_field(text: &str, field: &str) -> Result<Option<u32>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let value: u32 = trimmed
        .parse()
        .map_err(|_| format!("{field} must be a number (0 or empty = unset)."))?;
    Ok(if value == 0 { None } else { Some(value) })
}

/// Non-empty trimmed optional string control (sub-lang / sub-pick).
pub fn parse_optional_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Validate search params: an episode without a season is an error,
/// mirroring the CLI's `requires = "season"` constraint.
///
/// # Errors
/// `episode` set but `season` unset.
pub fn validate_params(params: &SearchParams) -> Result<(), String> {
    if params.episode.is_some() && params.season.is_none() {
        return Err("Episode needs a season: set Season first (0/empty = unset).".to_owned());
    }
    Ok(())
}

/// Build [`SearchParams`] from the GUI text fields and validate them.
///
/// # Errors
/// Non-numeric quality/season/episode text, or episode without season.
pub fn params_from_fields(
    quality_text: &str,
    season_text: &str,
    episode_text: &str,
    sub_lang_text: &str,
    sub_pick_text: &str,
) -> Result<SearchParams, String> {
    let params = SearchParams {
        quality: parse_optional_field(quality_text, "Quality")?,
        season: parse_optional_field(season_text, "Season")?,
        episode: parse_optional_field(episode_text, "Episode")?,
        sub_lang: parse_optional_text(sub_lang_text),
        sub_pick: parse_optional_text(sub_pick_text),
    };
    validate_params(&params)?;
    Ok(params)
}

/// Append `--quality/--season/--episode/--sub-lang/--sub-pick` args for
/// whichever controls are set.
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
    if let Some(sub_lang) = &params.sub_lang {
        args.push("--sub-lang".to_owned());
        args.push(sub_lang.clone());
    }
    if let Some(sub_pick) = &params.sub_pick {
        args.push("--sub-pick".to_owned());
        args.push(sub_pick.clone());
    }
}

/// Search args: `find <query> --list --json [flags]` (the whole query is
/// one argument; playr itself parses any `SxxExx` tokens).
pub fn search_args(query: &str, params: &SearchParams) -> Vec<String> {
    let mut args = vec![
        "find".to_owned(),
        query.to_owned(),
        "--list".to_owned(),
        "--json".to_owned(),
    ];
    push_param_args(&mut args, params);
    args
}

/// Playback args: `find <query> --pick <index> [flags]`.
pub fn play_args(query: &str, index: u32, params: &SearchParams) -> Vec<String> {
    let mut args = vec![
        "find".to_owned(),
        query.to_owned(),
        "--pick".to_owned(),
        index.to_string(),
    ];
    push_param_args(&mut args, params);
    args
}

/// "Next episode" args: `--next`.
pub fn next_args() -> Vec<String> {
    vec!["--next".to_owned()]
}

/// "Continue watching" args: `--continue`.
pub fn continue_args() -> Vec<String> {
    vec!["--continue".to_owned()]
}

/// History panel args: `history --json`.
pub fn history_args() -> Vec<String> {
    vec!["history".to_owned(), "--json".to_owned()]
}

/// Doctor preflight args: `doctor --json`.
pub fn doctor_args() -> Vec<String> {
    vec!["doctor".to_owned(), "--json".to_owned()]
}

/// Replay a history entry: a movie plays its title directly
/// (`playr "<title>"`); an episode searches `find` with its
/// season/episode (best match, no `--pick`). An episode entry missing
/// its season/episode falls back to playing the title directly.
/// (Same rule as the egui GUI's history click-to-play.)
pub fn history_play_args(entry: &HistoryEntry) -> Vec<String> {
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

// ---------------------------------------------------------------------------
// Blocking capture (background executor only) and detached spawn.
// ---------------------------------------------------------------------------

/// Build (but do not run) a `playr` command from an argument list.
pub fn build_command(playr: &Path, args: &[String]) -> Command {
    let mut cmd = Command::new(playr);
    cmd.args(args);
    cmd
}

/// Run a command capturing output; parse stdout ONLY on success exit,
/// otherwise surface the trimmed stderr as the error message.
///
/// # Errors
/// Spawn failure, non-zero exit (stderr surfaced), or unparsable payload
/// (via the `parse` closure).
fn run_capture<T>(
    playr: &Path,
    args: &[String],
    parse: impl FnOnce(&str) -> Result<T, String>,
) -> Result<T, String> {
    let output = build_command(playr, args)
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
    parse(&String::from_utf8_lossy(&output.stdout))
}

/// Blocking search: `playr find <query> --list --json [flags]`.
/// Call ONLY from the background executor (blocks until playr exits).
///
/// # Errors
/// Spawn failure, non-zero exit (stderr surfaced), or unparsable payload.
pub fn run_search(
    playr: &Path,
    query: &str,
    params: &SearchParams,
) -> Result<SearchResponse, String> {
    run_capture(playr, &search_args(query, params), parse_search_output)
}

/// Blocking history load: `playr history --json`.
/// Call ONLY from the background executor.
///
/// # Errors
/// Spawn failure, non-zero exit (stderr surfaced), or unparsable payload.
pub fn run_history(playr: &Path) -> Result<Vec<HistoryEntry>, String> {
    run_capture(playr, &history_args(), parse_history_output)
}

/// Blocking doctor preflight: `playr doctor --json`.
/// Call ONLY from the background executor.
///
/// # Errors
/// Spawn failure, non-zero exit (stderr surfaced), or unparsable payload.
pub fn run_doctor(playr: &Path) -> Result<DoctorReport, String> {
    run_capture(playr, &doctor_args(), parse_doctor_output)
}

/// Per-play log counter (unique log names within one GUI process).
static PLAY_LOG_SEQ: AtomicU64 = AtomicU64::new(0);

/// Fresh per-play log path: `<temp>/playr-gui-play-<pid>-<seq>.log`.
pub fn play_log_path() -> PathBuf {
    let seq = PLAY_LOG_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("playr-gui-play-{}-{seq}.log", std::process::id()))
}

/// Spawn a `playr` command in the detached model — stdin null, the
/// child is not killed when its handle moves to a watcher thread —
/// but with stdout+stderr merged into `log_path` (created/truncated)
/// instead of `Stdio::null()`, so a playr that refuses to start
/// (e.g. the fail-closed VPN gate) leaves a readable trace instead of
/// failing silently. The caller owns the returned `Child`; dropping
/// it does not kill the process.
///
/// # Errors
/// Log creation failure, or spawn failure.
pub fn spawn_logged(playr: &Path, args: &[String], log_path: &Path) -> Result<Child, String> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(log_path)
        .map_err(|e| format!("could not create play log {}: {e}", log_path.display()))?;
    let log_err = log
        .try_clone()
        .map_err(|e| format!("could not clone play log {}: {e}", log_path.display()))?;
    build_command(playr, args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err))
        .spawn()
        .map_err(|e| format!("failed to launch {}: {e}", playr.display()))
}

/// Spawn with a fresh per-play log; returns the child and its log path.
///
/// # Errors
/// Log creation failure, or spawn failure.
pub fn spawn_logged_command(playr: &Path, args: &[String]) -> Result<(Child, PathBuf), String> {
    let log_path = play_log_path();
    let child = spawn_logged(playr, args, &log_path)?;
    Ok((child, log_path))
}

/// Detached playback with logging: `playr find <query> --pick <index> [flags]`.
///
/// # Errors
/// Log creation failure, or spawn failure.
pub fn spawn_play_logged(
    playr: &Path,
    query: &str,
    index: u32,
    params: &SearchParams,
) -> Result<(Child, PathBuf), String> {
    spawn_logged_command(playr, &play_args(query, index, params))
}

/// Detached `playr --next` with logging.
///
/// # Errors
/// Log creation failure, or spawn failure.
pub fn spawn_next_logged(playr: &Path) -> Result<(Child, PathBuf), String> {
    spawn_logged_command(playr, &next_args())
}

/// Detached `playr --continue` with logging.
///
/// # Errors
/// Log creation failure, or spawn failure.
pub fn spawn_continue_logged(playr: &Path) -> Result<(Child, PathBuf), String> {
    spawn_logged_command(playr, &continue_args())
}

/// Detached replay of a history entry, with logging.
///
/// # Errors
/// Log creation failure, or spawn failure.
pub fn spawn_history_logged(
    playr: &Path,
    entry: &HistoryEntry,
) -> Result<(Child, PathBuf), String> {
    spawn_logged_command(playr, &history_play_args(entry))
}

/// Read a play log file lossily; a missing/unreadable log reads empty.
pub fn read_play_log(log_path: &Path) -> String {
    std::fs::read(log_path).map_or_else(
        |_| String::new(),
        |bytes| String::from_utf8_lossy(&bytes).into_owned(),
    )
}

/// Extract the first meaningful error line from a play log (pure).
///
/// playr prints per-copy progress to stderr (`playr: skipping …`,
/// `playr: that copy failed (…); trying the next match`, the
/// `playr: streaming …` launch line) and the final fatal error as
/// `playr: <error>` from `main`, possibly with an indented
/// continuation line. Progress lines are never mistaken for the
/// failure: the LAST error-shaped line wins, with its indented
/// continuation(s) joined. On a successful exit there is no error.
pub fn extract_play_error(log: &str, success: bool) -> Option<String> {
    if success {
        return None;
    }
    let lines: Vec<&str> = log.lines().collect();
    let is_progress = |line: &str| {
        let t = line.trim_start();
        t.starts_with("playr: skipping") || t.contains("; trying the next")
    };
    let is_error_shaped = |line: &str| {
        let lower = line.to_lowercase();
        // Indented lines are error continuations, not candidates.
        !line.starts_with(|c: char| c.is_whitespace())
            && !line.trim().is_empty()
            && !lower.contains("streaming")
            && [
                "error",
                "failed",
                "vpn",
                "not connected",
                "refus",
                "timed out",
                "timeout",
                "no playable",
                "not found",
                "missing",
                "could not",
                "invalid",
                "no match",
                "nothing to play",
                "usage",
            ]
            .iter()
            .any(|marker| lower.contains(marker))
    };
    let mut found: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        if !is_progress(line) && is_error_shaped(line) {
            found = Some(i);
        }
    }
    let start = match found {
        Some(i) => i,
        None => {
            // Fallback: last non-empty, non-progress line.
            let mut fallback = None;
            for (i, line) in lines.iter().enumerate() {
                let t = line.trim();
                if !t.is_empty() && !is_progress(line) && !t.to_lowercase().contains("streaming") {
                    fallback = Some(i);
                }
            }
            fallback?
        }
    };
    let mut message = lines[start].trim().to_owned();
    for continuation in lines.iter().skip(start + 1) {
        let trimmed = continuation.trim();
        // Indented continuation of a multi-line error (e.g. the VPN
        // gate's "connect your VPN, pass --allow-no-vpn …" line).
        if !trimmed.is_empty()
            && continuation.starts_with(|c: char| c.is_whitespace())
            && !continuation.trim_start().starts_with("playr:")
        {
            message.push(' ');
            message.push_str(trimmed);
        } else {
            break;
        }
    }
    Some(truncate_line(&message, 240))
}

/// Whether a play log shows playback actually launching (the embedded
/// engine's streaming line, or the player command echo on stdout).
pub fn log_looks_launched(log: &str) -> bool {
    let lower = log.to_lowercase();
    lower.contains("streaming") || lower.contains("starting playback")
}

fn truncate_line(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_owned()
    } else {
        let mut truncated: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        truncated.push('\u{2026}');
        truncated
    }
}

// ---------------------------------------------------------------------------
// Row text helpers (same shapes as the egui GUI).
// ---------------------------------------------------------------------------

/// Primary result text: `describe`, plus episode title when present.
pub fn primary_text(m: &FindMatch) -> String {
    match &m.episode_title {
        Some(title) if !title.is_empty() => format!("{} — \"{title}\"", m.describe),
        _ => m.describe.clone(),
    }
}

/// `SxxExx` badge text (`S03` season-only, `S03E08`, `S01E02–E03` range),
/// empty when neither is set.
pub fn episode_badge(m: &FindMatch) -> String {
    match (m.season, m.episode) {
        (Some(season), Some(episode)) => match m.episode_end {
            Some(end) if end != episode => format!("S{season:02}E{episode:02}–E{end:02}"),
            _ => format!("S{season:02}E{episode:02}"),
        },
        (Some(season), None) => format!("S{season:02}"),
        (None, Some(episode)) => format!("E{episode:02}"),
        (None, None) => String::new(),
    }
}

/// Format a resume position as `h:mm:ss` (e.g. `0` → `0:00:00`).
pub fn format_position(position_secs: u64) -> String {
    let hours = position_secs / 3600;
    let minutes = (position_secs % 3600) / 60;
    let seconds = position_secs % 60;
    format!("{hours}:{minutes:02}:{seconds:02}")
}

/// Format an optional resume position, `—` when there is none.
pub fn format_position_opt(position_secs: Option<u64>) -> String {
    position_secs.map_or_else(|| "—".to_owned(), format_position)
}

/// History row text: title, plus `SxxExx` for episode entries with both
/// numbers, plus the resume position (or `—`).
pub fn history_row_text(entry: &HistoryEntry) -> String {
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

// ---------------------------------------------------------------------------
// Movies/TV partitioning + Home/Sheet pure helpers (client-side only: the
// `find --list --json` call always spans everything; order is preserved
// because `index` is the `--pick` identity and must never be sorted).
// ---------------------------------------------------------------------------

/// Whether a search match belongs to the TV partition: it carries a
/// season/episode, or it is a season pack.
pub fn is_tv_match(m: &FindMatch) -> bool {
    m.season.is_some() || m.episode.is_some() || m.is_pack
}

/// Partition matches into (movies, tv), preserving the original order
/// (and therefore every match's `index` identity) within each side.
pub fn partition_matches(matches: &[FindMatch]) -> (Vec<FindMatch>, Vec<FindMatch>) {
    let mut movies = Vec::new();
    let mut tv = Vec::new();
    for m in matches {
        if is_tv_match(m) {
            tv.push(m.clone());
        } else {
            movies.push(m.clone());
        }
    }
    (movies, tv)
}

/// Landing partition for a search submitted from Home: the partition of
/// the first hit (Movies when there are no hits at all).
pub fn search_landing_is_tv(matches: &[FindMatch]) -> bool {
    matches.first().is_some_and(is_tv_match)
}

/// Continue Watching hero: the most recent history entry with a real
/// resume position (entries are most-recent-first).
pub fn continue_watching_entry(entries: &[HistoryEntry]) -> Option<&HistoryEntry> {
    entries
        .iter()
        .find(|entry| entry.position_secs.is_some_and(|pos| pos > 0))
}

/// One- or two-letter monochrome tile initials from a title's first
/// alphanumeric words (`"Some Show"` → `"SS"`, `"Sintel"` → `"S"`).
pub fn initials(title: &str) -> String {
    let mut letters = String::new();
    for word in title.split_whitespace() {
        if let Some(ch) = word.chars().find(|c| c.is_alphanumeric()) {
            letters.push_str(&ch.to_uppercase().collect::<String>());
            if letters.chars().count() >= 2 {
                break;
            }
        }
    }
    if letters.is_empty() {
        "?".to_owned()
    } else {
        letters
    }
}

/// The single muted meta line for a history tile: `SxxExx` for episodes,
/// else a resume position, else empty.
pub fn history_tile_meta(entry: &HistoryEntry) -> String {
    if entry.kind == "episode" {
        if let (Some(season), Some(episode)) = (entry.season, entry.episode) {
            return format!("S{season:02}E{episode:02}");
        }
    }
    match entry.position_secs {
        Some(pos) if pos > 0 => format!("resume {}", format_position(pos)),
        _ => String::new(),
    }
}

/// A remembered subtitle preference decoded from the opaque
/// `subtitle_pref` JSON string (`"en"` = language, `"none"` = the
/// explicit no-subtitles choice; see `SubtitlePref` in playr core).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RememberedSubtitle {
    Lang(String),
    NoSubtitles,
    Absent,
}

/// Decode `HistoryEntry::subtitle_pref` into [`RememberedSubtitle`]:
/// a non-empty string other than `none` (case-insensitive) is a language;
/// anything else (absent, non-string, blank) is [`RememberedSubtitle::Absent`].
pub fn remembered_subtitle_pref(pref: &Option<serde_json::Value>) -> RememberedSubtitle {
    match pref {
        Some(serde_json::Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                RememberedSubtitle::Absent
            } else if trimmed.eq_ignore_ascii_case("none") {
                RememberedSubtitle::NoSubtitles
            } else {
                RememberedSubtitle::Lang(trimmed.to_owned())
            }
        }
        _ => RememberedSubtitle::Absent,
    }
}

/// Sheet subtitle-field prefill `(lang_text, pick_text)` from a remembered
/// preference: Lang fills the language field, the no-subtitles pref fills
/// pick `"0"`, and absent leaves both empty (placeholders show).
pub fn subtitle_prefill(pref: &RememberedSubtitle) -> (String, String) {
    match pref {
        RememberedSubtitle::Lang(lang) => (lang.clone(), String::new()),
        RememberedSubtitle::NoSubtitles => (String::new(), "0".to_owned()),
        RememberedSubtitle::Absent => (String::new(), String::new()),
    }
}

/// Display text for the remembered preference (`Subtitles en (remembered)`),
/// `None` when nothing is remembered.
pub fn subtitle_pref_display(pref: &RememberedSubtitle) -> Option<String> {
    match pref {
        RememberedSubtitle::Lang(lang) => Some(lang.clone()),
        RememberedSubtitle::NoSubtitles => Some("none".to_owned()),
        RememberedSubtitle::Absent => None,
    }
}

/// The history entry a search match was last watched as, if any: an exact
/// title + season/episode match wins, else any title match against the
/// match's `title` or `describe` (case-insensitive, trimmed).
pub fn find_history_match<'a>(
    entries: &'a [HistoryEntry],
    m: &FindMatch,
) -> Option<&'a HistoryEntry> {
    let title_eq = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    entries
        .iter()
        .find(|entry| {
            (title_eq(&entry.title, &m.title) || title_eq(&entry.title, &m.describe))
                && entry.season == m.season
                && entry.episode == m.episode
        })
        .or_else(|| {
            entries.iter().find(|entry| {
                title_eq(&entry.title, &m.title) || title_eq(&entry.title, &m.describe)
            })
        })
}

/// Compose play params for the detail Sheet: the search-time base params
/// (quality/season/episode captured when the search ran, so `--pick`
/// identity stays stable) with the Sheet's subtitle fields overriding
/// `sub_lang`/`sub_pick`, then re-validated.
pub fn sheet_play_params(
    base: &SearchParams,
    lang_text: &str,
    pick_text: &str,
) -> Result<SearchParams, String> {
    let params = SearchParams {
        sub_lang: parse_optional_text(lang_text),
        sub_pick: parse_optional_text(pick_text),
        ..base.clone()
    };
    validate_params(&params)?;
    Ok(params)
}

// ---------------------------------------------------------------------------
// Command palette model (pure filter logic; the gpui-component `Command`
// widget renders and keys-navigates, we pre-filter with these helpers and
// run it with `.filterable(false)` so our IndexPath mapping stays exact).
// ---------------------------------------------------------------------------

/// One command-palette action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteAction {
    SearchTitles,
    ContinueWatching,
    NextEpisode,
    RefreshHistory,
    Quit,
}

/// Palette entries in display order: (label, action).
pub const PALETTE_ACTIONS: &[(&str, PaletteAction)] = &[
    ("Search titles…", PaletteAction::SearchTitles),
    ("Continue watching", PaletteAction::ContinueWatching),
    ("Next episode", PaletteAction::NextEpisode),
    ("Refresh history", PaletteAction::RefreshHistory),
    ("Quit", PaletteAction::Quit),
];

/// Case-insensitive substring match of `query` against a palette label.
/// An empty query matches everything.
pub fn palette_matches(query: &str, label: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty() || label.to_lowercase().contains(&query)
}

/// Visible palette actions for `query`, in display order.
pub fn palette_visible(query: &str) -> Vec<(&'static str, PaletteAction)> {
    PALETTE_ACTIONS
        .iter()
        .copied()
        .filter(|(label, _)| palette_matches(query, label))
        .collect()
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

    fn sample_params() -> SearchParams {
        SearchParams {
            quality: Some(720),
            season: Some(1),
            episode: Some(2),
            sub_lang: Some("en".to_owned()),
            sub_pick: Some("1".to_owned()),
        }
    }

    fn sample_history_entry(kind: &str) -> HistoryEntry {
        HistoryEntry {
            title: "Some Show".to_owned(),
            kind: kind.to_owned(),
            season: Some(1),
            episode: Some(2),
            played_at: 1_700_000_100,
            position_secs: Some(3661),
            subtitle_pref: None,
        }
    }

    #[test]
    fn parse_search_output_reads_full_sample_payload() {
        let response = parse_search_output(SAMPLE_JSON).expect("sample parses");
        assert_eq!(response.query, "sintel");
        assert_eq!(response.season, None);
        assert_eq!(response.episode, None);
        assert_eq!(response.matches.len(), 2);

        let first = &response.matches[0];
        assert_eq!(first.index, 1);
        assert_eq!(first.title, "Sintel 2010 1080p web-dl");
        assert_eq!(first.describe, "Sintel.2010.1080p.WEB-DL.x264 (library)");
        assert_eq!(first.episode_title.as_deref(), Some("Director's cut"));
        assert_eq!(first.year, Some(2010));
        assert_eq!(first.quality, Some(1080));
        assert_eq!(first.seeds, 42);
        assert_eq!(first.downloads, 7);
        assert!(!first.is_pack);
        assert_eq!(first.source, "magnet");
        assert_eq!(first.engine.as_deref(), Some("Knaben"));

        let second = &response.matches[1];
        assert_eq!(second.index, 2);
        assert_eq!(second.source, "archive");
        assert_eq!(second.season, Some(1));
        assert_eq!(second.episode_end, Some(3));
        assert!(second.is_pack);
        assert_eq!(second.quality, None);
    }

    #[test]
    fn parse_search_output_tolerates_missing_optional_fields() {
        let minimal = r#"{"query":"x","matches":[{"index":3,"source":"page"}]}"#;
        let response = parse_search_output(minimal).expect("minimal payload parses");
        let m = &response.matches[0];
        assert_eq!(m.index, 3);
        assert_eq!(m.source, "page");
        assert_eq!(m.title, "");
        assert_eq!(m.describe, ""); // title also missing: falls back to ""
        assert_eq!(m.episode_title, None);
        assert_eq!(m.year, None);
        assert_eq!(m.quality, None);
        assert_eq!(m.engine, None);
        assert_eq!(m.seeds, 0);
        assert!(!m.is_pack);
    }

    #[test]
    fn parse_search_output_describe_falls_back_to_title() {
        let payload = r#"{"matches":[{"index":1,"title":"Only Title"}]}"#;
        let response = parse_search_output(payload).expect("parses");
        assert_eq!(response.matches[0].describe, "Only Title");
    }

    #[test]
    fn parse_search_output_rejects_malformed_and_missing_matches() {
        assert!(parse_search_output("not json").is_err());
        assert!(parse_search_output("").is_err());
        assert!(parse_search_output(r#"{"query":"x"}"#).is_err());
        assert!(parse_search_output("[1,2]").is_err());
        assert!(parse_search_output(r#"{"matches":{}}"#).is_err());
    }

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
        assert_eq!(movie.position_secs, None);
    }

    #[test]
    fn parse_history_output_tolerates_missing_optionals_and_subtitle_pref() {
        let payload =
            r#"{"entries":[{"title":"X","kind":"movie","played_at":7,"subtitle_pref":"en"}]}"#;
        let entries = parse_history_output(payload).expect("parses");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].played_at, 7);
        assert_eq!(entries[0].season, None);
        assert_eq!(
            entries[0].subtitle_pref,
            Some(serde_json::Value::String("en".to_owned()))
        );
        // An odd-shaped subtitle_pref must not fail the whole parse.
        let payload = r#"{"entries":[{"title":"X","kind":"movie","subtitle_pref":{"lang":"en"}}]}"#;
        assert!(parse_history_output(payload).is_ok());
        let empty = parse_history_output(r#"{"entries":[]}"#).expect("empty parses");
        assert!(empty.is_empty());
    }

    #[test]
    fn parse_history_output_rejects_malformed_and_missing_entries() {
        assert!(parse_history_output("not json").is_err());
        assert!(parse_history_output(r#"{"entries":{}}"#).is_err());
        assert!(parse_history_output(r#"{"other":[]}"#).is_err());
        assert!(parse_history_output("[1,2]").is_err());
    }

    #[test]
    fn search_and_play_args_match_cli_contract_with_params() {
        assert_eq!(
            search_args("sintel S01E02", &SearchParams::default()),
            vec!["find", "sintel S01E02", "--list", "--json"]
        );
        assert_eq!(
            search_args("show", &sample_params()),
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
                "2",
                "--sub-lang",
                "en",
                "--sub-pick",
                "1"
            ]
        );
        assert_eq!(
            play_args("sintel", 2, &SearchParams::default()),
            vec!["find", "sintel", "--pick", "2"]
        );
        assert_eq!(
            play_args("show", 4, &sample_params()),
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
                "2",
                "--sub-lang",
                "en",
                "--sub-pick",
                "1"
            ]
        );
    }

    #[test]
    fn search_args_include_only_set_controls() {
        let params = SearchParams {
            season: Some(3),
            ..SearchParams::default()
        };
        assert_eq!(
            search_args("show", &params),
            vec!["find", "show", "--list", "--json", "--season", "3"]
        );
    }

    #[test]
    fn params_from_fields_treats_zero_and_empty_as_unset() {
        let params = params_from_fields("1080", "", "0", "", " ").expect("empty/0 are unset");
        assert_eq!(params.quality, Some(1080));
        assert_eq!(params.season, None);
        assert_eq!(params.episode, None);
        assert_eq!(params.sub_lang, None);
        assert_eq!(params.sub_pick, None);

        let params = params_from_fields(" 720 ", " 2 ", "5", " pt-BR ", "0").expect("trims");
        assert_eq!(params.quality, Some(720));
        assert_eq!(params.season, Some(2));
        assert_eq!(params.episode, Some(5));
        assert_eq!(params.sub_lang.as_deref(), Some("pt-BR"));
        assert_eq!(params.sub_pick.as_deref(), Some("0"));
    }

    #[test]
    fn params_from_fields_rejects_episode_without_season() {
        assert!(params_from_fields("", "", "2", "", "").is_err());
        assert!(params_from_fields("", "0", "2", "", "").is_err());
        assert!(
            validate_params(&SearchParams {
                episode: Some(2),
                ..SearchParams::default()
            })
            .is_err()
        );
        assert!(validate_params(&sample_params()).is_ok());
        assert!(validate_params(&SearchParams::default()).is_ok());
    }

    #[test]
    fn params_from_fields_rejects_non_numeric_fields() {
        assert!(params_from_fields("x", "", "", "", "").is_err());
        assert!(params_from_fields("", "x", "", "", "").is_err());
        assert!(params_from_fields("", "1", "two", "", "").is_err());
        assert!(params_from_fields("", "-1", "", "", "").is_err());
    }

    #[test]
    fn next_continue_and_history_args_match_cli_contract() {
        assert_eq!(next_args(), vec!["--next"]);
        assert_eq!(continue_args(), vec!["--continue"]);
        assert_eq!(history_args(), vec!["history", "--json"]);
    }

    #[test]
    fn built_commands_carry_program_and_args() {
        let playr = Path::new("/some/dir/playr");
        let search = build_command(playr, &search_args("show", &sample_params()));
        assert_eq!(search.get_program(), playr.as_os_str());
        let args: Vec<String> = search
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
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
                "2",
                "--sub-lang",
                "en",
                "--sub-pick",
                "1"
            ]
        );
    }

    #[test]
    fn history_play_args_movie_plays_title_directly() {
        let mut movie = sample_history_entry("movie");
        movie.title = "Sintel".to_owned();
        assert_eq!(history_play_args(&movie), vec!["Sintel"]);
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

    fn temp_scratch_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("playr-gui-gpui-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    #[test]
    fn resolve_playr_from_env_wins_over_sibling_and_path() {
        let dir = temp_scratch_dir("env-wins");
        std::fs::write(dir.join("playr"), b"fake").expect("write sibling playr");
        let env = OsStr::new("/custom/playr-bin");
        assert_eq!(
            resolve_playr_from(Some(env), Some(&dir)),
            PathBuf::from("/custom/playr-bin")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_playr_from_empty_env_falls_through_to_sibling() {
        let dir = temp_scratch_dir("empty-env");
        std::fs::write(dir.join("playr"), b"fake").expect("write sibling playr");
        assert_eq!(
            resolve_playr_from(Some(OsStr::new("")), Some(&dir)),
            dir.join("playr")
        );
        assert_eq!(resolve_playr_from(None, Some(&dir)), dir.join("playr"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_playr_from_falls_back_to_path_name_without_sibling() {
        let dir = temp_scratch_dir("no-sibling");
        assert_eq!(resolve_playr_from(None, Some(&dir)), PathBuf::from("playr"));
        assert_eq!(resolve_playr_from(None, None), PathBuf::from("playr"));
        assert_eq!(
            resolve_playr_from(Some(OsStr::new("")), None),
            PathBuf::from("playr")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_playr_in_prefers_exe_sibling_on_windows_names() {
        let dir = temp_scratch_dir("exe-sibling");
        std::fs::write(dir.join("playr.exe"), b"fake").expect("write sibling playr.exe");
        assert_eq!(resolve_playr_in(&dir), dir.join("playr.exe"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn row_text_helpers_match_egui_gui_shapes() {
        let mut m = parse_search_output(SAMPLE_JSON).expect("parses").matches[0].clone();
        assert_eq!(
            primary_text(&m),
            "Sintel.2010.1080p.WEB-DL.x264 (library) — \"Director's cut\""
        );
        m.episode_title = None;
        assert_eq!(primary_text(&m), "Sintel.2010.1080p.WEB-DL.x264 (library)");

        assert_eq!(episode_badge(&m), "");
        m.season = Some(1);
        m.episode = Some(2);
        m.episode_end = Some(3);
        assert_eq!(episode_badge(&m), "S01E02–E03");
        m.episode_end = Some(2);
        assert_eq!(episode_badge(&m), "S01E02");
        m.episode = None;
        assert_eq!(episode_badge(&m), "S01");

        assert_eq!(format_position(0), "0:00:00");
        assert_eq!(format_position(3661), "1:01:01");
        assert_eq!(format_position_opt(None), "—");
        assert_eq!(format_position_opt(Some(0)), "0:00:00");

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
    fn is_tv_match_and_partition_preserve_order_and_index_identity() {
        let movie = FindMatch {
            index: 5,
            ..Default::default()
        };
        let season_only = FindMatch {
            index: 2,
            season: Some(1),
            ..Default::default()
        };
        let episode_only = FindMatch {
            index: 9,
            episode: Some(3),
            ..Default::default()
        };
        let pack = FindMatch {
            index: 4,
            is_pack: true,
            ..Default::default()
        };
        assert!(!is_tv_match(&movie));
        assert!(is_tv_match(&season_only));
        assert!(is_tv_match(&episode_only));
        assert!(is_tv_match(&pack));

        let all = vec![
            movie.clone(),
            season_only.clone(),
            episode_only.clone(),
            pack.clone(),
            FindMatch {
                index: 7,
                ..Default::default()
            },
        ];
        let (movies, tv) = partition_matches(&all);
        assert_eq!(
            movies.iter().map(|m| m.index).collect::<Vec<_>>(),
            vec![5, 7]
        );
        assert_eq!(
            tv.iter().map(|m| m.index).collect::<Vec<_>>(),
            vec![2, 9, 4]
        );
        assert!(partition_matches(&[]).0.is_empty());
        assert!(partition_matches(&[]).1.is_empty());
    }

    #[test]
    fn search_landing_uses_first_hit_partition() {
        let tv_first = vec![FindMatch {
            season: Some(2),
            ..Default::default()
        }];
        let movie_first = vec![
            FindMatch::default(),
            FindMatch {
                season: Some(2),
                ..Default::default()
            },
        ];
        assert!(search_landing_is_tv(&tv_first));
        assert!(!search_landing_is_tv(&movie_first));
        assert!(!search_landing_is_tv(&[]));
    }

    #[test]
    fn home_helpers_pick_hero_initials_and_tile_meta() {
        let mut entries = parse_history_output(SAMPLE_HISTORY_JSON).expect("parses");
        // Newest entry has a position; a newer position-less/zero entry
        // must not shadow it.
        let zero = HistoryEntry {
            title: "Zero Pos".to_owned(),
            position_secs: Some(0),
            ..entries[0].clone()
        };
        entries.insert(0, zero);
        assert_eq!(
            continue_watching_entry(&entries).map(|e| e.title.as_str()),
            Some("Some Show")
        );
        assert_eq!(continue_watching_entry(&[]), None);

        assert_eq!(initials("Some Show"), "SS");
        assert_eq!(initials("Sintel"), "S");
        assert_eq!(initials("  the   matrix "), "TM");
        assert_eq!(initials(""), "?");
        assert_eq!(initials("!!!"), "?");

        assert_eq!(history_tile_meta(&entries[1]), "S01E02");
        let mut movie = entries[2].clone();
        assert_eq!(history_tile_meta(&movie), "");
        movie.position_secs = Some(3661);
        assert_eq!(history_tile_meta(&movie), "resume 1:01:01");
        movie.position_secs = Some(0);
        assert_eq!(history_tile_meta(&movie), "");
    }

    #[test]
    fn remembered_subtitle_pref_decodes_prefill_and_display() {
        let lang = remembered_subtitle_pref(&Some(serde_json::json!("en")));
        assert_eq!(lang, RememberedSubtitle::Lang("en".to_owned()));
        assert_eq!(subtitle_prefill(&lang), ("en".to_owned(), String::new()));
        assert_eq!(subtitle_pref_display(&lang).as_deref(), Some("en"));

        let none = remembered_subtitle_pref(&Some(serde_json::json!(" NoNe ")));
        assert_eq!(none, RememberedSubtitle::NoSubtitles);
        assert_eq!(subtitle_prefill(&none), (String::new(), "0".to_owned()));
        assert_eq!(subtitle_pref_display(&none).as_deref(), Some("none"));

        for absent in [
            remembered_subtitle_pref(&None),
            remembered_subtitle_pref(&Some(serde_json::json!("  "))),
            remembered_subtitle_pref(&Some(serde_json::json!({"lang": "en"}))),
            remembered_subtitle_pref(&Some(serde_json::json!(42))),
        ] {
            assert_eq!(absent, RememberedSubtitle::Absent);
            assert_eq!(subtitle_prefill(&absent), (String::new(), String::new()));
            assert_eq!(subtitle_pref_display(&absent), None);
        }
    }

    #[test]
    fn find_history_match_prefers_exact_episode_then_title() {
        let entries = parse_history_output(SAMPLE_HISTORY_JSON).expect("parses");
        let exact = FindMatch {
            title: "Some Show".to_owned(),
            season: Some(1),
            episode: Some(2),
            ..Default::default()
        };
        assert_eq!(
            find_history_match(&entries, &exact).map(|e| e.title.as_str()),
            Some("Some Show")
        );
        let title_only = FindMatch {
            title: "sintel".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            find_history_match(&entries, &title_only).map(|e| e.title.as_str()),
            Some("Sintel")
        );
        let describe = FindMatch {
            describe: "Some Show".to_owned(),
            ..Default::default()
        };
        assert!(find_history_match(&entries, &describe).is_some());
        let miss = FindMatch {
            title: "Unknown".to_owned(),
            ..Default::default()
        };
        assert_eq!(find_history_match(&entries, &miss), None);
    }

    #[test]
    fn sheet_play_params_override_subtitles_on_search_base() {
        let base = SearchParams {
            quality: Some(1080),
            season: Some(1),
            episode: Some(2),
            sub_lang: Some("fr".to_owned()),
            sub_pick: None,
        };
        let params = sheet_play_params(&base, " en ", " 3 ").expect("composes");
        assert_eq!(params.quality, Some(1080));
        assert_eq!(params.season, Some(1));
        assert_eq!(params.episode, Some(2));
        assert_eq!(params.sub_lang.as_deref(), Some("en"));
        assert_eq!(params.sub_pick.as_deref(), Some("3"));
        assert_eq!(
            play_args("show", 4, &params),
            vec![
                "find",
                "show",
                "--pick",
                "4",
                "--quality",
                "1080",
                "--season",
                "1",
                "--episode",
                "2",
                "--sub-lang",
                "en",
                "--sub-pick",
                "3"
            ]
        );
        // Blank Sheet fields clear the base subtitle controls.
        let cleared = sheet_play_params(&base, "", "").expect("composes");
        assert_eq!(cleared.sub_lang, None);
        assert_eq!(cleared.sub_pick, None);
        // Episode-without-season in the base still fails validation.
        let bad_base = SearchParams {
            episode: Some(2),
            ..SearchParams::default()
        };
        assert!(sheet_play_params(&bad_base, "en", "").is_err());
    }

    #[test]
    fn palette_filter_is_case_insensitive_substring() {
        assert!(palette_matches("", "Quit"));
        assert!(palette_matches("  ", "Quit"));
        assert!(palette_matches("next", "Next episode"));
        assert!(palette_matches("NEXT", "Next episode"));
        assert!(palette_matches("his", "Refresh history"));
        assert!(!palette_matches("zzz", "Quit"));

        let visible = palette_visible("continue");
        assert_eq!(
            visible,
            vec![("Continue watching", PaletteAction::ContinueWatching)]
        );
        assert_eq!(palette_visible("").len(), PALETTE_ACTIONS.len());
        assert!(palette_visible("nope").is_empty());
    }

    const SAMPLE_DOCTOR_JSON: &str = r#"{
        "playr_version": "0.9.0",
        "player": {"bin": "mpv", "found": true, "version": null},
        "ytdlp": {"bin": null, "kind": null, "found": false, "version": null},
        "ffmpeg": {"bin": "ffmpeg", "kind": "system", "found": true, "version": "ffmpeg version 7.0"},
        "vpn": {"present": false, "interface": null, "configured": null},
        "history": {"path": "/home/u/.local/share/playr/history.json", "exists": true},
        "features": {"embedded_torrent": true}
    }"#;

    #[test]
    fn parse_doctor_output_reads_full_payload_into_status_model() {
        let report = parse_doctor_output(SAMPLE_DOCTOR_JSON).expect("doctor parses");
        assert_eq!(report.playr_version, "0.9.0");
        assert!(report.player.found);
        assert_eq!(report.player.bin.as_deref(), Some("mpv"));
        assert!(!report.ytdlp.found);
        assert!(report.ffmpeg.found);
        assert!(!report.vpn.present);
        assert_eq!(report.vpn.interface, None);
        assert!(report.history.exists);
        assert!(report.features.embedded_torrent);
        // Status model: absent VPN surfaces the honest warning line.
        assert_eq!(
            vpn_status_line(&report),
            "VPN: none detected \u{2014} torrent playback needs --allow-no-vpn or a tun interface"
        );
        assert_eq!(doctor_args(), vec!["doctor", "--json"]);

        let present =
            parse_doctor_output(r#"{"vpn":{"present":true,"interface":"wg0","configured":null}}"#)
                .expect("minimal doctor parses");
        assert_eq!(vpn_status_line(&present), "VPN: wg0");
        let unnamed =
            parse_doctor_output(r#"{"vpn":{"present":true,"interface":null,"configured":null}}"#)
                .expect("unnamed vpn parses");
        assert_eq!(vpn_status_line(&unnamed), "VPN: present");

        assert!(parse_doctor_output("not json").is_err());
        assert!(parse_doctor_output("").is_err());
    }

    #[test]
    fn play_vpn_warning_only_for_magnet_hits_without_vpn() {
        let warning = play_vpn_warning("magnet", Some(false)).expect("magnet + no vpn warns");
        assert!(warning.contains("will refuse without VPN"), "{warning}");
        assert!(warning.contains("Linux-only"), "{warning}");
        // Warn-and-spawn decision: direct/archive hits never warn,
        // a present VPN never warns, unknown doctor never warns.
        assert_eq!(play_vpn_warning("archive", Some(false)), None);
        assert_eq!(play_vpn_warning("page", Some(false)), None);
        assert_eq!(play_vpn_warning("", Some(false)), None);
        assert_eq!(play_vpn_warning("magnet", Some(true)), None);
        assert_eq!(play_vpn_warning("magnet", None), None);
        assert!(is_torrent_source("Magnet"));
        assert!(!is_torrent_source("archive"));
    }

    #[test]
    fn extract_play_error_picks_final_error_and_joins_continuation() {
        // The live bug's log shape: VPN gate refuses before any player.
        let log = "playr: VPN is not connected: no tun0/tun1/wg0/wg1/tailscale0 interface found\n  \
                   connect your VPN, pass --vpn-iface <name>, or pass --allow-no-vpn to proceed without one\n";
        let error = extract_play_error(log, false).expect("vpn error extracted");
        assert!(error.starts_with("playr: VPN is not connected"), "{error}");
        assert!(error.contains("--allow-no-vpn"), "{error}");
        assert_eq!(extract_play_error(log, true), None);

        // Per-copy progress lines are not the failure; the final
        // fatal line (with no streaming of the picked copy) wins.
        let fallthrough = "playr: skipping \"Dead copy\": torrent failed: timed out waiting for torrent metadata\n\
                           playr: that copy failed (torrent failed: timed out waiting for torrent metadata); trying the next match\n\
                           playr: no match for \"sintel\"\n";
        let error = extract_play_error(fallthrough, false).expect("final error extracted");
        assert_eq!(error, "playr: no match for \"sintel\"");

        // Streaming (success) lines are never errors.
        let launched = "playr: streaming \"Sintel.mkv\" from the embedded torrent engine\n";
        assert_eq!(extract_play_error(launched, false), None);
        assert!(log_looks_launched(launched));

        // Fallback: last meaningful line on an unexplained failure.
        assert_eq!(
            extract_play_error("some odd line\nanother line\n", false).as_deref(),
            Some("another line")
        );
        assert_eq!(extract_play_error("", false), None);
        assert_eq!(extract_play_error("\n\n", false), None);
    }
}
