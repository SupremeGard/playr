//! `playr-gui`: a minimal egui front-end over the `playr` CLI (Shape B).
//!
//! Searching shells out to `playr find <query> --list --json` and
//! playback to `playr find <query> --pick <index>`, so all engine,
//! VPN-gate and VLC behaviour stays in the `playr` binary itself.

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

/// Arguments for a search: `find <query> --list --json` (the whole query
/// is one argument; playr itself parses any `SxxExx` tokens).
fn search_args(query: &str) -> Vec<String> {
    vec![
        "find".to_owned(),
        query.to_owned(),
        "--list".to_owned(),
        "--json".to_owned(),
    ]
}

/// Arguments for playback: `find <query> --pick <index>`.
fn play_args(query: &str, index: u32) -> Vec<String> {
    vec![
        "find".to_owned(),
        query.to_owned(),
        "--pick".to_owned(),
        index.to_string(),
    ]
}

/// Build (but do not run) the search command.
fn build_search_command(playr: &Path, query: &str) -> Command {
    let mut cmd = Command::new(playr);
    cmd.args(search_args(query));
    cmd
}

/// Build (but do not run) the playback command.
fn build_play_command(playr: &Path, query: &str, index: u32) -> Command {
    let mut cmd = Command::new(playr);
    cmd.args(play_args(query, index));
    cmd
}

/// Run a search synchronously and parse its `--json` output.
///
/// # Errors
/// Spawn failure, a non-zero exit from playr (its stderr is surfaced),
/// or an unparsable payload.
fn run_search(playr: &Path, query: &str) -> Result<SearchResponse, String> {
    let output = build_search_command(playr, query)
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

/// Spawn playback detached: the child is not waited on (dropping a
/// `Child` handle does not kill it), so VLC/playr outlive the click.
///
/// # Errors
/// Returns an error message if the spawn itself fails.
fn spawn_play(playr: &Path, query: &str, index: u32) -> Result<(), String> {
    build_play_command(playr, query, index)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to launch {}: {e}", playr.display()))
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
    matches: Vec<Match>,
    selected: usize,
    status: String,
    playr: PathBuf,
    pending: Option<Receiver<Result<SearchResponse, String>>>,
    search_focused: bool,
    initial_focus_done: bool,
}

impl PlayrGui {
    fn new() -> Self {
        Self {
            query: String::new(),
            searched_query: String::new(),
            matches: Vec::new(),
            selected: 0,
            status: "Type a search and press Enter.".to_owned(),
            playr: resolve_playr(),
            pending: None,
            search_focused: false,
            initial_focus_done: false,
        }
    }

    /// Dispatch a search on a background thread; results are polled
    /// in [`Self::poll_search`] so the UI stays responsive.
    fn trigger_search(&mut self) {
        let query = self.query.trim().to_owned();
        if query.is_empty() {
            "Enter a search query first.".clone_into(&mut self.status);
            return;
        }
        self.searched_query.clone_from(&query);
        self.status = format!("Searching for \"{query}\"…");
        let (tx, rx) = std::sync::mpsc::channel();
        self.pending = Some(rx);
        // The thread owns its copies; they are dropped when it finishes.
        let playr = self.playr.clone();
        std::thread::spawn(move || {
            let _ = tx.send(run_search(&playr, &query));
        });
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
        match spawn_play(&self.playr, &self.searched_query, index) {
            Ok(()) => {
                self.status = format!("Playing #{index} in VLC via playr…");
            }
            Err(e) => {
                self.status = format!("Play failed: {e}");
            }
        }
    }
}

impl eframe::App for PlayrGui {
    fn update(&mut self, ctx: &eframe::egui::Context, _frame: &mut eframe::Frame) {
        use eframe::egui::Key;

        self.poll_search(ctx);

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

        let mut do_search = false;
        let mut focused_during = false;
        let mut play_at: Option<usize> = None;

        eframe::egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                let response = ui.add(
                    eframe::egui::TextEdit::singleline(&mut self.query)
                        .id(search_id)
                        .hint_text("Search playr…  (/ to focus)")
                        .desired_width(420.0),
                );
                focused_during = response.has_focus();
                if ui.button("Search").clicked() {
                    do_search = true;
                }
            });

            ui.separator();

            eframe::egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (i, m) in self.matches.iter().enumerate() {
                        let selected = i == self.selected;
                        ui.vertical(|ui| {
                            if ui.selectable_label(selected, primary_text(m)).clicked() {
                                play_at = Some(i);
                                self.selected = i;
                            }
                            let secondary = secondary_text(m);
                            if !secondary.is_empty() {
                                ui.label(eframe::egui::RichText::new(secondary).small().weak());
                            }
                        });
                    }
                });

            ui.separator();
            ui.label(&self.status);
        });

        self.search_focused = focused_during;

        if enter_search || do_search {
            self.trigger_search();
        } else if enter_play || play_at.is_some() {
            self.trigger_play();
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([720.0, 480.0])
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
}
