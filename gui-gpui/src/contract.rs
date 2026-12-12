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
use std::process::{Command, Stdio};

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

/// Spawn a `playr` command detached: stdin/stdout/stderr are null and the
/// child is never waited on (dropping the `Child` does not kill it), so
/// VLC/playr outlive the click — the egui GUI's `spawn_command` pattern.
///
/// # Errors
/// Returns an error message if the spawn itself fails.
pub fn spawn_command(playr: &Path, args: &[String]) -> Result<(), String> {
    build_command(playr, args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to launch {}: {e}", playr.display()))
}

/// Detached playback: `playr find <query> --pick <index> [flags]`.
///
/// # Errors
/// Spawn failure.
pub fn spawn_play(
    playr: &Path,
    query: &str,
    index: u32,
    params: &SearchParams,
) -> Result<(), String> {
    spawn_command(playr, &play_args(query, index, params))
}

/// Detached `playr --next`.
///
/// # Errors
/// Spawn failure.
pub fn spawn_next(playr: &Path) -> Result<(), String> {
    spawn_command(playr, &next_args())
}

/// Detached `playr --continue`.
///
/// # Errors
/// Spawn failure.
pub fn spawn_continue(playr: &Path) -> Result<(), String> {
    spawn_command(playr, &continue_args())
}

/// Detached replay of a history entry.
///
/// # Errors
/// Spawn failure.
pub fn spawn_history_entry(playr: &Path, entry: &HistoryEntry) -> Result<(), String> {
    spawn_command(playr, &history_play_args(entry))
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
}
