//! Command palette model (issue #54): the pure command list, its
//! deterministic filter scoring, the open/close/selection state machine,
//! and the bounded per-profile recent-command ids.
//!
//! Everything here is GPUI-free so it is unit-testable without a window.
//! The shell (`app.rs`) owns the input entity and focus; this module only
//! decides *which* commands exist, *in what order* they are shown for a
//! query, and *which* action a chosen command dispatches. Every command
//! maps to an existing shell action — there are no dead commands (in
//! particular no "Switch profile": profile switching does not exist yet,
//! see issue #57).

/// Maximum number of recorded recent-command ids kept (most recent survive).
pub const MAX_RECENT_COMMANDS: usize = 10;

/// Maximum number of recent plays offered as commands.
pub const MAX_RECENT_PLAYS: usize = 5;

/// The recent-commands state file name, next to the watch history.
const FILE_NAME: &str = "vistora-command-recents.json";

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::error::Result;
use super::ProfileContext;
use super::{profile_scoped_path, save_json_to};
use crate::history;
use crate::vistora::navigation::Page;
use crate::vistora::services::history_service::HistoryItem;

/// Category of a palette command; also the tie-break order after score.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteCategory {
    /// A page destination ("Go to …", plus the Search… focus command).
    GoTo,
    /// Playing a recently watched title from history.
    PlayRecent,
    /// A shell action that stays on (or leaves) the current page.
    Action,
}

impl PaletteCategory {
    /// Display label shown beside each row.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::GoTo => "Go to",
            Self::PlayRecent => "Play recent",
            Self::Action => "Action",
        }
    }

    /// Stable tie-break rank after filter score (lower sorts first).
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::GoTo => 0,
            Self::PlayRecent => 1,
            Self::Action => 2,
        }
    }
}

/// What running a command dispatches in the shell. Every variant is an
/// already-existing shell behaviour; the palette adds no new actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteAction {
    /// Switch to a page (the sidebar navigation path).
    GoTo(Page),
    /// Go to the Search page and focus the existing topbar search field
    /// (the pre-palette Ctrl+K behaviour).
    FocusSearch,
    /// Play a history title through the normal play path. `title` and
    /// `episode_label` are the verbatim history values.
    PlayRecent {
        /// History title to play.
        title: String,
        /// `SxxExx` episode label for episode entries, when known.
        episode_label: Option<String>,
    },
    /// Rescan the local library (the existing `load_library` path).
    ScanLibrary,
    /// Open the Settings page, where the diagnostics section lives.
    OpenDiagnostics,
    /// Collapse or expand the sidebar (the existing toggle action).
    ToggleSidebar,
}

/// One runnable palette row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteCommand {
    /// Stable domain id (never a list index): sidebar/element identity
    /// and the recent-commands persistence key.
    pub id: String,
    /// Row title, also the primary filter text.
    pub title: String,
    /// Category shown beside the row and used for tie-breaking.
    pub category: PaletteCategory,
    /// Extra lowercase search words beyond the title (aliases/synonyms).
    pub keywords: String,
    /// The existing shell action this command dispatches.
    pub action: PaletteAction,
}

/// Slugify a title for a stable play-recent id: lowercase alphanumerics
/// kept, every other run collapses to one `-`, edges trimmed. A title
/// with no alphanumerics slugs to `title`.
fn slugify(title: &str) -> String {
    let mut slug = String::new();
    let mut last_was_dash = true; // trims leading separators
    for ch in title.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                slug.push(lower);
            }
            last_was_dash = false;
        } else if !last_was_dash {
            slug.push('-');
            last_was_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "title".to_string()
    } else {
        slug
    }
}

/// Return `base` if unused yet, else the first `base-<n>` (n >= 2) free.
fn unique_id(base: &str, used: &[String]) -> String {
    if !used.iter().any(|id| id == base) {
        return base.to_string();
    }
    let mut n = 2_u32;
    loop {
        let candidate = format!("{base}-{n}");
        if !used.iter().any(|id| id == &candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Build the full command list from the shell's current state substitutes.
///
/// Page and action commands are always present. Play-recent commands come
/// only from `history` (most-recent-first as loaded by the shell): blank
/// titles are skipped, exact `(title, episode_label)` duplicates collapse,
/// and the list is capped at [`MAX_RECENT_PLAYS`].
#[must_use]
pub fn build_commands(history: &[HistoryItem]) -> Vec<PaletteCommand> {
    let mut commands: Vec<PaletteCommand> = Vec::new();
    let mut used_ids: Vec<String> = Vec::new();
    macro_rules! push {
        ($command:expr) => {{
            let command: PaletteCommand = $command;
            used_ids.push(command.id.clone());
            commands.push(command);
        }};
    }

    for page in Page::SIDEBAR.iter().copied() {
        push!(PaletteCommand {
            id: format!("go-{}", page.id()),
            title: format!("Go to {}", page.canonical_label()),
            category: PaletteCategory::GoTo,
            keywords: format!("{} {}", page.canonical_label(), page.id()),
            action: PaletteAction::GoTo(page),
        });
    }
    push!(PaletteCommand {
        id: "search-focus".to_string(),
        title: "Search…".to_string(),
        category: PaletteCategory::GoTo,
        keywords: "find search titles paste url magnet local file focus".to_string(),
        action: PaletteAction::FocusSearch,
    });

    let mut seen_plays: Vec<(&str, Option<&str>)> = Vec::new();
    for item in history {
        if item.title.trim().is_empty()
            || seen_plays.contains(&(item.title.as_str(), item.episode_label.as_deref()))
        {
            continue;
        }
        seen_plays.push((item.title.as_str(), item.episode_label.as_deref()));
        let mut base = format!("play-recent-{}", slugify(&item.title));
        if let Some(episode) = &item.episode_label {
            base.push('-');
            base.push_str(&slugify(episode));
        }
        let id = unique_id(&base, &used_ids);
        let title = item.episode_label.as_ref().map_or_else(
            || format!("Play {}", item.title),
            |episode| format!("Play {} {episode}", item.title),
        );
        push!(PaletteCommand {
            id,
            title,
            category: PaletteCategory::PlayRecent,
            keywords: item.episode_label.as_ref().map_or_else(
                || format!("{} recent resume continue watch", item.title),
                |episode| format!("{} {episode} recent resume continue watch", item.title),
            ),
            action: PaletteAction::PlayRecent {
                title: item.title.clone(),
                episode_label: item.episode_label.clone(),
            },
        });
        if seen_plays.len() >= MAX_RECENT_PLAYS {
            break;
        }
    }

    push!(PaletteCommand {
        id: "scan-library".to_string(),
        title: "Scan library".to_string(),
        category: PaletteCategory::Action,
        keywords: "rescan refresh folders scan folders library".to_string(),
        action: PaletteAction::ScanLibrary,
    });
    push!(PaletteCommand {
        id: "open-diagnostics".to_string(),
        title: "Open diagnostics".to_string(),
        category: PaletteCategory::Action,
        keywords: "diagnostics doctor health settings troubleshooting".to_string(),
        action: PaletteAction::OpenDiagnostics,
    });
    push!(PaletteCommand {
        id: "toggle-sidebar".to_string(),
        title: "Toggle sidebar".to_string(),
        category: PaletteCategory::Action,
        keywords: "sidebar collapse expand navigation panel".to_string(),
        action: PaletteAction::ToggleSidebar,
    });
    commands
}

/// Whether `query` is a subsequence of `haystack` (chars in order).
fn is_subsequence(query: &str, haystack: &str) -> bool {
    let mut chars = haystack.chars();
    query
        .chars()
        .all(|want| chars.by_ref().any(|have| have == want))
}

/// Score `query` against one searchable text at the title tiers. Prefix,
/// then word-boundary (any word starting with the query), then substring
/// (earlier hits score slightly higher), then subsequence.
fn title_score(query: &str, haystack: &str) -> Option<u32> {
    if haystack.starts_with(query) {
        Some(400)
    } else if haystack
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(query))
    {
        Some(300)
    } else if let Some(index) = haystack.find(query) {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "index.min(50) caps the byte offset at 50 before the u32 cast, so truncation is impossible; the penalty only nudges the substring tier (200) down by hit position"
        )]
        let penalty = index.min(50) as u32;
        Some(200 - penalty)
    } else if is_subsequence(query, haystack) {
        Some(100)
    } else {
        None
    }
}

/// Keyword/category tiers sit below every title tier so a title match
/// always beats a keyword match at an equal query.
fn keyword_score(query: &str, haystack: &str) -> Option<u32> {
    if haystack
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(query))
    {
        Some(120)
    } else if let Some(index) = haystack.find(query) {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "index.min(50) caps the byte offset at 50 before the u32 cast, so truncation is impossible; the penalty nudges the keyword substring tier (80) down by hit position, staying below every title tier"
        )]
        let penalty = index.min(50) as u32;
        Some(80 - penalty)
    } else if is_subsequence(query, haystack) {
        Some(40)
    } else {
        None
    }
}

/// Deterministic filter score for one command, or `None` for no match.
/// Case-insensitive; the query is trimmed.
#[must_use]
pub fn score(query: &str, command: &PaletteCommand) -> Option<u32> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    let title = title_score(&query, &command.title.to_lowercase());
    let keywords = keyword_score(&query, &command.keywords.to_lowercase());
    let category = keyword_score(&query, &command.category.label().to_lowercase());
    let best = title
        .unwrap_or(0)
        .max(keywords.unwrap_or(0))
        .max(category.unwrap_or(0));
    if best == 0 && title.is_none() && keywords.is_none() && category.is_none() {
        None
    } else {
        Some(best)
    }
}

/// The commands visible for `query`, in display order.
///
/// Empty query: recently run commands first (in recents order, unknown
/// ids skipped), then every remaining command in build order. Non-empty:
/// descending [`score`], ties broken by category rank, then title
/// (case-insensitive), then id — fully deterministic for a given input.
#[must_use]
pub fn filter_commands<'a>(
    commands: &'a [PaletteCommand],
    query: &str,
    recent_ids: &[String],
) -> Vec<&'a PaletteCommand> {
    let query = query.trim();
    if query.is_empty() {
        let mut out: Vec<&PaletteCommand> = Vec::with_capacity(commands.len());
        for id in recent_ids {
            if let Some(command) = commands.iter().find(|c| &c.id == id) {
                if !out.iter().any(|seen| seen.id == command.id) {
                    out.push(command);
                }
            }
        }
        let recent_ids_seen: Vec<String> = out.iter().map(|c| c.id.clone()).collect();
        out.extend(
            commands
                .iter()
                .filter(|command| !recent_ids_seen.contains(&command.id)),
        );
        return out;
    }
    let mut scored: Vec<(u32, &PaletteCommand)> = commands
        .iter()
        .filter_map(|command| score(query, command).map(|score| (score, command)))
        .collect();
    scored.sort_by(|(left_score, left), (right_score, right)| {
        right_score
            .cmp(left_score)
            .then_with(|| left.category.rank().cmp(&right.category.rank()))
            .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
            .then_with(|| left.id.cmp(&right.id))
    });
    scored.into_iter().map(|(_, command)| command).collect()
}

/// The recents file for this process, next to the watch history
/// (profile-aware through `history::default_history_path`).
#[must_use]
pub fn recents_path() -> PathBuf {
    // `default_history_path` resolves its profile through
    // `env_profile`; mirror that here so a valid named profile keeps
    // its nested path.
    profile_scoped_path(FILE_NAME, history::env_profile().as_deref())
}

/// The recents file for `profile`: canonical sibling path for the default
/// profile (`None`, empty, or invalid) and `profiles/<slug>/…` for a valid
/// named profile. Mirrors `search_recents::recents_path_for_profile`.
#[must_use]
pub fn recents_path_for_profile(profile: Option<&str>) -> PathBuf {
    profile_scoped_path(FILE_NAME, profile)
}

/// Load recent command ids for `ctx`'s profile, most recent first; a
/// missing/corrupt file loads as empty (see `search_recents::list`).
#[must_use]
pub fn list(ctx: &ProfileContext) -> Vec<String> {
    let path = ctx.path(FILE_NAME);
    if history::validate_profile_containment(&path).is_err() {
        return Vec::new();
    }
    list_from(&path)
}

/// Load recent ids at `path`; an unparseable file is quarantined once via
/// [`history::quarantine_corrupt`], individually bad entries are skipped
/// by [`sanitize`] without quarantining.
fn list_from(path: &Path) -> Vec<String> {
    match fs::read_to_string(path) {
        Ok(text) => {
            if let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(&text) {
                let raw: Vec<String> = rows
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect();
                sanitize(&raw)
            } else {
                history::quarantine_corrupt(path);
                Vec::new()
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            history::quarantine_corrupt(path);
            Vec::new()
        }
        Err(_) => Vec::new(),
    }
}

/// Record `id` at the front of `recents` (pure): trimmed, blank skipped,
/// an existing entry for the same id removed (move-to-front), list bounded
/// to [`MAX_RECENT_COMMANDS`]. Returns whether the list changed.
pub fn record_recent(recents: &mut Vec<String>, id: &str) -> bool {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return false;
    }
    let before = recents.clone();
    recents.retain(|existing| existing.trim() != trimmed);
    recents.insert(0, trimmed.to_string());
    recents.truncate(MAX_RECENT_COMMANDS);
    *recents != before
}

/// Trim, drop blanks, deduplicate (first occurrence wins), bound (pure).
fn sanitize(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in raw {
        let trimmed = entry.trim();
        if trimmed.is_empty() || out.iter().any(|kept| kept == trimmed) {
            continue;
        }
        out.push(trimmed.to_string());
        if out.len() >= MAX_RECENT_COMMANDS {
            break;
        }
    }
    out
}

/// Persist `recents` for `ctx`'s profile atomically (unique sibling
/// temp + rename).
///
/// # Errors
/// `ServiceError::Containment` when profile containment refuses the
/// path, or `ServiceError::Io` / `ServiceError::Json` when the file
/// cannot be written (via `save_json_to`).
pub fn save(ctx: &ProfileContext, recents: &[String]) -> Result<()> {
    save_to(&ctx.path(FILE_NAME), recents)
}

/// Write `recents` to `path` atomically; the seam [`save`] delegates to.
fn save_to(path: &Path, recents: &[String]) -> Result<()> {
    // Sanitizing is pure, so building the value before the shared
    // containment check in `save_json_to` changes nothing observable.
    let value = Value::Array(
        sanitize(recents)
            .into_iter()
            .map(Value::String)
            .collect::<Vec<_>>(),
    );
    save_json_to(path, &value, crate::util::FileMode::User)
}

/// A palette-relevant key press, abstracted from GPUI key events so the
/// state machine stays pure. Typing itself arrives as query changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteKey {
    /// Move the selection up (wraps).
    Up,
    /// Move the selection down (wraps).
    Down,
    /// Activate the selected command.
    Enter,
    /// Close without activating (the shell restores prior focus).
    Escape,
}

/// The effect of a [`PaletteKey`] on a [`PaletteState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteEffect {
    /// Nothing for the shell to do.
    None,
    /// The palette closed itself (Escape); shell restores prior focus.
    Close,
    /// Run the command with this id.
    Activate(String),
}

/// Open/close/query/selection state machine for the palette overlay.
///
/// The shell owns *focus* (the palette input entity, prior-focus restore);
/// this reducer owns only the pure selection logic over the visible ids
/// the shell recomputes from [`filter_commands`] on every query change.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PaletteState {
    open: bool,
    query: String,
    selected: usize,
    visible_ids: Vec<String>,
}

impl PaletteState {
    /// A closed palette with no query, no selection, no visible commands.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the palette is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// The current filter query (empty while closed).
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Index of the selected row within [`Self::visible_ids`].
    #[must_use]
    pub const fn selected_index(&self) -> usize {
        self.selected
    }

    /// Ids currently visible, in display order.
    #[must_use]
    pub fn visible_ids(&self) -> &[String] {
        &self.visible_ids
    }

    /// The selected command id, when any command is visible.
    #[must_use]
    pub fn selected_id(&self) -> Option<&str> {
        self.visible_ids.get(self.selected).map(String::as_str)
    }

    /// Open with a fresh query and the selection on the first row.
    pub fn open(&mut self, visible_ids: Vec<String>) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.visible_ids = visible_ids;
        self.clamp_selection();
    }

    /// Close and reset query/selection/visible rows.
    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected = 0;
        self.visible_ids.clear();
    }

    /// Replace the visible rows, clamping the selection into range.
    pub fn refresh(&mut self, visible_ids: Vec<String>) {
        self.visible_ids = visible_ids;
        self.clamp_selection();
    }

    /// Set the filter query and visible rows; selection resets to the top.
    pub fn set_query(&mut self, query: &str, visible_ids: Vec<String>) {
        self.query = query.to_string();
        self.selected = 0;
        self.visible_ids = visible_ids;
        self.clamp_selection();
    }

    const fn clamp_selection(&mut self) {
        if self.visible_ids.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.visible_ids.len() {
            self.selected = self.visible_ids.len() - 1;
        }
    }

    /// Move the selection down one row, wrapping past the last row.
    pub const fn move_next(&mut self) {
        if !self.visible_ids.is_empty() {
            self.selected = (self.selected + 1) % self.visible_ids.len();
        }
    }

    /// Move the selection up one row, wrapping past the first row.
    pub const fn move_prev(&mut self) {
        if !self.visible_ids.is_empty() {
            self.selected = (self.selected + self.visible_ids.len() - 1) % self.visible_ids.len();
        }
    }

    /// Reduce one abstract key press. Inert while closed; Escape closes.
    pub fn handle_key(&mut self, key: PaletteKey) -> PaletteEffect {
        if !self.open {
            return PaletteEffect::None;
        }
        match key {
            PaletteKey::Up => {
                self.move_prev();
                PaletteEffect::None
            }
            PaletteKey::Down => {
                self.move_next();
                PaletteEffect::None
            }
            PaletteKey::Enter => self.selected_id().map_or(PaletteEffect::None, |id| {
                PaletteEffect::Activate(id.to_string())
            }),
            PaletteKey::Escape => {
                self.close();
                PaletteEffect::Close
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::{corrupt_backups, StateHomeGuard, STATE_HOME_ENV_LOCK};
    use super::*;
    use crate::vistora::navigation::Page;
    use crate::vistora::services::history_service::HistoryItem;
    use crate::vistora::services::MediaKind;

    fn history_item(title: &str, episode_label: Option<&str>) -> HistoryItem {
        HistoryItem {
            title: title.to_string(),
            kind_label: if episode_label.is_some() {
                "episode".to_string()
            } else {
                "movie".to_string()
            },
            kind: if episode_label.is_some() {
                MediaKind::Episode
            } else {
                MediaKind::Movie
            },
            episode_label: episode_label.map(ToString::to_string),
            position_secs: None,
            played_at: 0,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        }
    }

    fn cmd(title: &str, category: PaletteCategory, keywords: &str) -> PaletteCommand {
        PaletteCommand {
            id: format!("test-{title}"),
            title: title.to_string(),
            category,
            keywords: keywords.to_string(),
            action: PaletteAction::ToggleSidebar,
        }
    }

    fn titles<'a>(commands: &[&'a PaletteCommand]) -> Vec<&'a str> {
        commands
            .iter()
            .map(|command| command.title.as_str())
            .collect()
    }

    #[test]
    fn page_and_action_commands_always_present_no_dead_commands() {
        let commands = build_commands(&[]);
        let ids: Vec<&str> = commands.iter().map(|c| c.id.as_str()).collect();
        for page in Page::SIDEBAR {
            assert!(
                ids.contains(&format!("go-{}", page.id()).as_str()),
                "missing go-to for {page:?}: {ids:?}"
            );
        }
        for expected in [
            "search-focus",
            "scan-library",
            "open-diagnostics",
            "toggle-sidebar",
        ] {
            assert!(ids.contains(&expected), "missing {expected}: {ids:?}");
        }
        // Recent plays come only from history; empty history => none.
        assert!(
            !ids.iter().any(|id| id.starts_with("play-recent-")),
            "no play-recent commands without history: {ids:?}"
        );
        // No dead commands: profile switching does not exist yet (#57).
        assert!(
            !ids.iter().any(|id| id.contains("profile")),
            "dead profile command present: {ids:?}"
        );
        // Every command carries a real action.
        for command in &commands {
            assert_ne!(command.title, "");
            assert_ne!(command.id, "");
        }
    }

    #[test]
    fn recent_play_commands_come_from_history_top_five_deduped() {
        let history = vec![
            history_item("Dune", None),
            history_item("Dark", Some("S01E02")),
            history_item("Dune", None), // duplicate entry: skipped
            history_item("  ", None),   // blank: skipped
            history_item("Sintel", None),
            history_item("Arrival", None),
            history_item("Tenet", None),
            history_item("Heat", None), // sixth distinct title: over the cap
        ];
        let commands = build_commands(&history);
        let plays: Vec<&PaletteCommand> = commands
            .iter()
            .filter(|c| matches!(c.action, PaletteAction::PlayRecent { .. }))
            .collect();
        assert_eq!(plays.len(), MAX_RECENT_PLAYS);
        let titles: Vec<&str> = plays.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Play Dune",
                "Play Dark S01E02",
                "Play Sintel",
                "Play Arrival",
                "Play Tenet"
            ]
        );
        // The play payload is the real history title (+ episode label), so
        // the shell can dispatch through the same play path as History.
        match &plays[1].action {
            PaletteAction::PlayRecent {
                title,
                episode_label,
            } => {
                assert_eq!(title, "Dark");
                assert_eq!(episode_label.as_deref(), Some("S01E02"));
            }
            other => panic!("expected PlayRecent, got {other:?}"),
        }
    }

    #[test]
    fn filter_empty_query_shows_recents_first_then_build_order() {
        let commands = build_commands(&[]);
        let recents = vec!["toggle-sidebar".to_string(), "go-settings".to_string()];
        let filtered = filter_commands(&commands, "", &recents);
        let ids: Vec<&str> = filtered.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids[0], "toggle-sidebar");
        assert_eq!(ids[1], "go-settings");
        // Everything else follows in build order, nothing dropped/duplicated.
        assert_eq!(filtered.len(), commands.len());
        assert_eq!(ids[2], "go-home");
    }

    #[test]
    fn filter_scoring_prefix_beats_word_beats_substring_beats_subsequence() {
        let commands = vec![
            cmd("Settings", PaletteCategory::GoTo, ""),
            cmd("Go to Settings", PaletteCategory::GoTo, ""),
            cmd("Resetting", PaletteCategory::Action, ""),
            cmd("Some Text Here", PaletteCategory::Action, ""),
        ];
        // "set": prefix (Settings) > word-boundary (Go to **Set**tings)
        // > substring (Re**set**ting) > subsequence (Some Text... 's','e','t').
        let filtered = filter_commands(&commands, "set", &[]);
        assert_eq!(
            titles(&filtered),
            ["Settings", "Go to Settings", "Resetting", "Some Text Here"]
        );
        // Deterministic: same input, same output, every time.
        let again = filter_commands(&commands, "set", &[]);
        assert_eq!(titles(&again), titles(&filtered));
    }

    #[test]
    fn filter_tie_breaks_by_category_then_title() {
        // Same score ("alpha" prefix): GoTo category wins over Action even
        // when the Action command was built first.
        let commands = vec![
            cmd("Alpha", PaletteCategory::Action, ""),
            cmd("Alpha", PaletteCategory::GoTo, ""),
        ];
        let filtered = filter_commands(&commands, "alpha", &[]);
        assert_eq!(filtered[0].category, PaletteCategory::GoTo);
        assert_eq!(filtered[1].category, PaletteCategory::Action);

        // Same score and category: title order decides.
        let commands = vec![
            cmd("Alpha Zulu", PaletteCategory::GoTo, ""),
            cmd("Alpha Bravo", PaletteCategory::GoTo, ""),
        ];
        let filtered = filter_commands(&commands, "alpha", &[]);
        assert_eq!(titles(&filtered), ["Alpha Bravo", "Alpha Zulu"]);
    }

    #[test]
    fn filter_no_match_is_empty_and_keywords_match() {
        let commands = build_commands(&[]);
        assert_eq!(filter_commands(&commands, "zzzznope", &[]).len(), 0);
        // "doctor" only exists in the diagnostics keywords.
        let filtered = filter_commands(&commands, "doctor", &[]);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, "open-diagnostics");
        // "search" prefers the Search… command (prefix) over Go to Search.
        let filtered = filter_commands(&commands, "search", &[]);
        assert_eq!(filtered[0].id, "search-focus");
    }

    #[test]
    fn recents_record_dedups_bounds_and_skips_blank() {
        let mut recents: Vec<String> = Vec::new();
        assert!(!record_recent(&mut recents, "  "));
        for i in 0..14 {
            assert!(record_recent(&mut recents, &format!("cmd-{i}")));
        }
        assert_eq!(recents.len(), MAX_RECENT_COMMANDS);
        assert_eq!(recents[0], "cmd-13");
        // Re-recording moves to the front without duplicating.
        assert!(record_recent(&mut recents, "cmd-10"));
        assert_eq!(recents[0], "cmd-10");
        assert_eq!(
            recents.iter().filter(|id| *id == "cmd-10").count(),
            1,
            "deduped: {recents:?}"
        );
        assert_eq!(recents.len(), MAX_RECENT_COMMANDS);
    }

    #[test]
    fn recents_save_then_list_round_trips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-command-recents.json");
        save_to(
            &path,
            &[
                "go-home".to_string(),
                "go-home".to_string(),
                String::new(),
                "scan-library".to_string(),
            ],
        )
        .expect("save_to");
        assert_eq!(list_from(&path), ["go-home", "scan-library"]);
        let text = fs::read_to_string(&path).expect("read back");
        let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");
        assert_eq!(value, serde_json::json!(["go-home", "scan-library"]));
    }

    #[test]
    fn recents_list_quarantines_corrupt_file_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-command-recents.json");
        let garbage: &[u8] = b"\xff\xfe\x00 not json {";
        fs::write(&path, garbage).expect("write garbage");
        assert_eq!(list_from(&path).len(), 0);
        assert!(!path.exists(), "corrupt original must be moved aside");
        let backups = corrupt_backups(dir.path(), "vistora-command-recents.json");
        assert_eq!(backups.len(), 1, "exactly one quarantine backup");
        assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);
        assert_eq!(list_from(&path).len(), 0);
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-command-recents.json").len(),
            1
        );
    }

    #[test]
    fn ctx_save_then_list_round_trips_named_profile_under_temp_state_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        save(&ctx, &["go-home".to_string(), "scan-library".to_string()]).expect("save ctx");
        assert_eq!(
            ctx.path(FILE_NAME),
            dir.path()
                .join("playr")
                .join("profiles")
                .join("alice")
                .join(FILE_NAME)
        );
        assert_eq!(list(&ctx), ["go-home", "scan-library"]);
    }

    #[test]
    fn recents_path_for_profile_keeps_default_canonical_and_nests_named() {
        // Hold the state-home lock so a concurrent temp-state test
        // cannot flip `$XDG_STATE_HOME` between the calls below.
        let _state_lock = STATE_HOME_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(
            recents_path_for_profile(None),
            crate::history::canonical_history_path()
                .parent()
                .expect("parent")
                .join("vistora-command-recents.json")
        );
        assert_eq!(
            recents_path_for_profile(Some("../x")),
            recents_path_for_profile(None)
        );
        assert_eq!(
            recents_path_for_profile(Some("kid-zone")),
            crate::history::canonical_history_path()
                .parent()
                .expect("parent")
                .join("profiles")
                .join("kid-zone")
                .join("vistora-command-recents.json")
        );
    }

    #[test]
    fn state_machine_open_close_move_wrap_and_keys() {
        let mut state = PaletteState::new();
        assert!(!state.is_open());
        // Keys while closed are inert.
        assert_eq!(state.handle_key(PaletteKey::Down), PaletteEffect::None);
        assert_eq!(state.handle_key(PaletteKey::Escape), PaletteEffect::None);

        state.open(vec!["a".into(), "b".into(), "c".into()]);
        assert!(state.is_open());
        assert_eq!(state.selected_id(), Some("a"));
        state.move_next();
        assert_eq!(state.selected_id(), Some("b"));
        state.move_next();
        state.move_next(); // wraps to the front
        assert_eq!(state.selected_id(), Some("a"));
        state.move_prev(); // wraps to the back
        assert_eq!(state.selected_id(), Some("c"));

        // Refreshing with a shorter list clamps the selection.
        state.set_query("x", vec!["only".into()]);
        assert_eq!(state.query(), "x");
        assert_eq!(state.selected_id(), Some("only"));

        // Enter activates the selected command.
        assert_eq!(
            state.handle_key(PaletteKey::Enter),
            PaletteEffect::Activate("only".to_string())
        );
        // Esc closes (shell restores prior focus on this effect).
        assert_eq!(state.handle_key(PaletteKey::Escape), PaletteEffect::Close);
        assert!(!state.is_open());
        assert_eq!(state.query(), "");
    }

    #[test]
    fn state_machine_enter_with_no_visible_commands_is_none() {
        let mut state = PaletteState::new();
        state.open(Vec::new());
        assert_eq!(state.selected_id(), None);
        assert_eq!(state.handle_key(PaletteKey::Enter), PaletteEffect::None);
        state.move_next();
        state.move_prev();
        assert_eq!(state.selected_index(), 0);
    }
}
