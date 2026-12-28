use super::MAX_RECENT_PLAYS;
use crate::services::history_service::HistoryItem;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaletteCategory {
    GoTo,
    PlayRecent,
    Action,
}

impl PaletteCategory {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::GoTo => "Go to",
            Self::PlayRecent => "Play recent",
            Self::Action => "Action",
        }
    }

    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::GoTo => 0,
            Self::PlayRecent => 1,
            Self::Action => 2,
        }
    }
}

/// Go-to destination exposed by the command palette in sidebar order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PaletteDestination {
    Home,
    Explore,
    TvShows,
    Search,
    Watchlist,
    ContinueWatching,
    History,
    Downloads,
    Statistics,
    Library,
    Settings,
}

impl PaletteDestination {
    /// Primary navigation destinations in command palette order.
    pub(crate) const SIDEBAR: &[Self] = &[
        Self::Home,
        Self::Explore,
        Self::TvShows,
        Self::Search,
        Self::Watchlist,
        Self::ContinueWatching,
        Self::History,
        Self::Downloads,
        Self::Statistics,
        Self::Library,
        Self::Settings,
    ];

    /// Stable destination id.
    #[must_use]
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Explore => "explore",
            Self::TvShows => "tv-shows",
            Self::Search => "search",
            Self::Watchlist => "watchlist",
            Self::ContinueWatching => "continue-watching",
            Self::History => "history",
            Self::Downloads => "downloads",
            Self::Statistics => "statistics",
            Self::Library => "library",
            Self::Settings => "settings",
        }
    }

    /// Canonical destination label used by the command palette.
    #[must_use]
    pub(crate) const fn canonical_label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Explore => "Explore",
            Self::TvShows => "TV shows",
            Self::Search => "Search",
            Self::Watchlist => "Watchlist",
            Self::ContinueWatching => "Continue Watching",
            Self::History => "History",
            Self::Downloads => "Downloads",
            Self::Statistics => "Statistics",
            Self::Library => "Local Library",
            Self::Settings => "Settings",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PaletteAction {
    GoTo(PaletteDestination),
    FocusSearch,
    PlayRecent {
        title: String,
        episode_label: Option<String>,
    },
    ScanLibrary,
    OpenDiagnostics,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PaletteCommand {
    pub id: String,
    pub title: String,
    pub category: PaletteCategory,
    pub keywords: String,
    pub action: PaletteAction,
}

fn slugify(title: &str) -> String {
    let mut slug = String::new();
    let mut last_was_dash = true;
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

#[must_use]
pub(crate) fn build_commands(history: &[HistoryItem]) -> Vec<PaletteCommand> {
    let mut commands: Vec<PaletteCommand> = Vec::new();
    let mut used_ids: Vec<String> = Vec::new();
    macro_rules! push {
        ($command:expr) => {{
            let command: PaletteCommand = $command;
            used_ids.push(command.id.clone());
            commands.push(command);
        }};
    }

    for destination in PaletteDestination::SIDEBAR.iter().copied() {
        push!(PaletteCommand {
            id: format!("go-{}", destination.id()),
            title: format!("Go to {}", destination.canonical_label()),
            category: PaletteCategory::GoTo,
            keywords: format!("{} {}", destination.canonical_label(), destination.id()),
            action: PaletteAction::GoTo(destination),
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
    commands
}

fn is_subsequence(query: &str, haystack: &str) -> bool {
    let mut chars = haystack.chars();
    query
        .chars()
        .all(|want| chars.by_ref().any(|have| have == want))
}

fn title_score(query: &str, haystack: &str) -> Option<u32> {
    if haystack.starts_with(query) {
        Some(400)
    } else if haystack
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(query))
    {
        Some(300)
    } else if let Some(index) = haystack.find(query) {
        let penalty = u32::try_from(index.min(50)).unwrap_or(50);
        Some(200 - penalty)
    } else if is_subsequence(query, haystack) {
        Some(100)
    } else {
        None
    }
}

fn keyword_score(query: &str, haystack: &str) -> Option<u32> {
    if haystack
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(query))
    {
        Some(120)
    } else if let Some(index) = haystack.find(query) {
        let penalty = u32::try_from(index.min(50)).unwrap_or(50);
        Some(80 - penalty)
    } else if is_subsequence(query, haystack) {
        Some(40)
    } else {
        None
    }
}

#[must_use]
pub(crate) fn score(query: &str, command: &PaletteCommand) -> Option<u32> {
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

#[must_use]
pub(crate) fn filter_commands<'a>(
    commands: &'a [PaletteCommand],
    query: &str,
    recent_ids: &[String],
) -> Vec<&'a PaletteCommand> {
    let query = query.trim();
    if query.is_empty() {
        let mut out: Vec<&PaletteCommand> = Vec::with_capacity(commands.len());
        for id in recent_ids {
            if let Some(command) = commands.iter().find(|c| &c.id == id)
                && !out.iter().any(|seen| seen.id == command.id)
            {
                out.push(command);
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
