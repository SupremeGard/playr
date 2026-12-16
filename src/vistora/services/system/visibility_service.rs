//! Display-moderation visibility filters (issue #83): the fail-closed
//! predicates deciding whether a row may be shown live in the service
//! layer, one per DTO.
//!
//! All DTO predicates now live here: [`MediaRef`], TMDB titles,
//! history, watchlist, ratings, and collections. The recommender
//! receives a mandatory [`VisibilityPolicy`] captured from the
//! environment at the shell.
//!
//! Filtering is display-only: persisted rows are never deleted. The
//! predicates are fail-closed, and the admin override — derived from
//! the environment once at shell construction and threaded as a
//! [`Visibility`] mode — lifts the denylisted/blank directions when
//! it allows.

use super::super::MediaRef;
use super::super::collections_service::Collection;
use super::super::history_service::HistoryItem;
use super::super::metadata_service::TmdbTitle;
use super::super::ratings_service::RatingItem;
use super::super::watchlist_service::WatchlistItem;

/// Whether display moderation is enforced or the admin override
/// lifts it: the semantic replacement for a bare `visibility.allows_override()`
/// boolean, so a call site reads `Visibility::Allow` instead of an
/// unreadable `true`. Fail-closed by construction: [`Visibility::Enforce`]
/// is the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Visibility {
    /// Fail-closed: denylisted, blank, and tainted rows are hidden.
    #[default]
    Enforce,
    /// The env-derived admin override lifts display filtering.
    Allow,
}

/// Display-moderation policy: the captured admin-override mode plus
/// the predicates it governs (issue #83). Captured from the
/// environment once at shell construction
/// ([`VisibilityPolicy::from_env`]) or explicitly in tests; the mode
/// is never persisted and user settings cannot set it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VisibilityPolicy {
    mode: Visibility,
}

impl VisibilityPolicy {
    /// Wrap an explicit [`Visibility`] mode.
    pub const fn new(mode: Visibility) -> Self {
        Self { mode }
    }

    /// Capture the mode from the environment. The shell calls this
    /// exactly once (at construction) and threads the copy inward;
    /// this is the single env-capture boundary (issue #83).
    pub fn from_env() -> Self {
        Self::new(if crate::moderation::admin_override() {
            Visibility::Allow
        } else {
            Visibility::Enforce
        })
    }

    /// Whether the admin override lifts filtering under this policy.
    const fn allows_override(self) -> bool {
        matches!(self.mode, Visibility::Allow)
    }

    /// Whether an adult-content request may take effect under this
    /// policy: exactly the admin override (the enum-to-bool
    /// conversion stays here, inside the service; issue #83).
    pub const fn allow_adult(self) -> bool {
        self.allows_override()
    }

    /// Whether the safe filter is engaged under this policy: the
    /// negation of the admin override, so `Enforce` (fail-closed)
    /// always engages it (issue #83).
    pub const fn safe_filter(self) -> bool {
        !self.allows_override()
    }

    /// Whether a [`MediaRef`] row may be shown under this policy.
    pub fn media_ref_is_visible(self, media: &MediaRef) -> bool {
        media_ref_is_visible(media, self)
    }

    /// Play-path gate (#83): override lifts; otherwise only an
    /// `Allow` verdict passes (blocked and uncertain both refuse).
    /// `target` is an extra text alongside title/source.
    pub fn play_path_allowed(self, title: &str, target: &str, source: Option<&str>) -> bool {
        self.allows_override()
            || crate::moderation::check(title, &[target], source)
                == crate::moderation::Verdict::Allow
    }
}

/// Whether a [`MediaRef`] row may be shown: title + source label,
/// with overview/genres/cast, the play target and the poster path as
/// extra texts (all already on the row). `visibility` must be the
/// captured display policy (see [`VisibilityPolicy::from_env`]).
pub(crate) fn media_ref_is_visible(media: &MediaRef, visibility: VisibilityPolicy) -> bool {
    let genres = media.genres.join(" ");
    let poster = media
        .poster_path
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned());
    let mut extras: Vec<&str> = vec![media.overview.as_str()];
    if !genres.is_empty() {
        extras.push(genres.as_str());
    }
    if let Some(play_target) = media.play_target.as_deref() {
        extras.push(play_target);
    }
    if let Some(poster) = poster.as_deref() {
        extras.push(poster);
    }
    extras.extend(media.cast.iter().map(String::as_str));
    crate::moderation::is_visible_with_override(
        &media.title,
        &extras,
        Some(&media.source_label),
        visibility.allows_override(),
    )
}

/// Drop every [`MediaRef`] row failing [`media_ref_is_visible`].
pub(crate) fn retain_visible_media_refs(items: &mut Vec<MediaRef>, visibility: VisibilityPolicy) {
    items.retain(|item| media_ref_is_visible(item, visibility));
}

/// Whether a TMDB trending/search row may be shown: title, with the
/// overview and cast as extra texts. `visibility` must be the
/// captured display policy (see [`VisibilityPolicy::from_env`]).
pub(crate) fn tmdb_title_is_visible(title: &TmdbTitle, visibility: VisibilityPolicy) -> bool {
    let mut extras: Vec<&str> = vec![title.overview.as_str()];
    extras.extend(title.cast.iter().map(String::as_str));
    if let Some(poster) = title.poster_url.as_deref() {
        extras.push(poster);
    }
    crate::moderation::is_visible_with_override(
        &title.title,
        &extras,
        Some("TMDB"),
        visibility.allows_override(),
    )
}

/// Whether a history row may be shown: title only (history stores no
/// source), with the episode label as an extra text when present.
pub(crate) fn history_item_is_visible(item: &HistoryItem, visibility: VisibilityPolicy) -> bool {
    let extras: &[&str] = match item.episode_label.as_deref() {
        Some(label) => &[label],
        None => &[],
    };
    crate::moderation::is_visible_with_override(
        &item.title,
        extras,
        None,
        visibility.allows_override(),
    )
}

/// Drop every history row failing [`history_item_is_visible`]
/// (display-only: the history file keeps its rows).
pub(crate) fn retain_visible_history_items(
    items: &mut Vec<HistoryItem>,
    visibility: VisibilityPolicy,
) {
    items.retain(|item| history_item_is_visible(item, visibility));
}

/// Whether a watchlist row may be shown: title, with the stored play
/// target as an extra text when present (no source label is stored).
pub(crate) fn watchlist_item_is_visible(
    item: &WatchlistItem,
    visibility: VisibilityPolicy,
) -> bool {
    let extras: Vec<&str> = item.play_target.iter().map(String::as_str).collect();
    crate::moderation::is_visible_with_override(
        &item.title,
        &extras,
        None,
        visibility.allows_override(),
    )
}

/// Drop every watchlist row failing [`watchlist_item_is_visible`]
/// (display-only: the watchlist file keeps its entries).
pub(crate) fn retain_visible_watchlist_items(
    items: &mut Vec<WatchlistItem>,
    visibility: VisibilityPolicy,
) {
    items.retain(|item| watchlist_item_is_visible(item, visibility));
}

/// The watchlist rows to display from a freshly loaded vec; entries
/// filtered out here stay on disk untouched.
pub(crate) fn visible_watchlist_items(
    mut items: Vec<WatchlistItem>,
    visibility: VisibilityPolicy,
) -> Vec<WatchlistItem> {
    retain_visible_watchlist_items(&mut items, visibility);
    items
}

/// Whether a rating row may be shown (and its title used as a
/// recommendation anchor, issue #65): title, with the stored play
/// target as an extra text when present — the watchlist predicate.
pub(crate) fn rating_item_is_visible(item: &RatingItem, visibility: VisibilityPolicy) -> bool {
    let extras: Vec<&str> = item.play_target.iter().map(String::as_str).collect();
    crate::moderation::is_visible_with_override(
        &item.title,
        &extras,
        None,
        visibility.allows_override(),
    )
}

/// Drop every rating row failing [`rating_item_is_visible`]
/// (display-only: the ratings file keeps its entries).
pub(crate) fn retain_visible_rating_items(
    items: &mut Vec<RatingItem>,
    visibility: VisibilityPolicy,
) {
    items.retain(|item| rating_item_is_visible(item, visibility));
}

/// The rating rows to display from a freshly loaded vec; entries
/// filtered out here stay on disk untouched.
pub(crate) fn visible_rating_items(
    mut items: Vec<RatingItem>,
    visibility: VisibilityPolicy,
) -> Vec<RatingItem> {
    retain_visible_rating_items(&mut items, visibility);
    items
}

/// Whether a collection's own name may be shown (issue #59): user
/// labels get the same display filtering as every other title text,
/// on the name alone (members are filtered individually at resolve).
pub(crate) fn collection_is_visible(collection: &Collection, visibility: VisibilityPolicy) -> bool {
    crate::moderation::is_visible_with_override(
        &collection.name,
        &[],
        None,
        visibility.allows_override(),
    )
}

/// Drop every collection whose name fails [`collection_is_visible`]
/// (display-only: the collections file keeps its entries).
pub(crate) fn visible_collections(
    mut collections: Vec<Collection>,
    visibility: VisibilityPolicy,
) -> Vec<Collection> {
    collections.retain(|collection| collection_is_visible(collection, visibility));
    collections
}

#[cfg(test)]
mod tests {
    use super::super::super::MediaKind;
    use super::*;

    fn media_ref(title: &str, source_label: &str, overview: &str) -> MediaRef {
        MediaRef {
            id: format!("id-{title}"),
            title: title.to_string(),
            year: None,
            source_label: source_label.to_string(),
            quality: None,
            seeds: 0,
            episode_label: None,
            play_target: None,
            poster_path: None,
            backdrop_path: None,
            overview: overview.to_string(),
            rating: None,
            genres: Vec::new(),
            cast: Vec::new(),
            ..MediaRef::default()
        }
    }

    #[test]
    fn retain_visible_media_refs_hides_blank_denylisted_and_tainted_without_override() {
        let mut items = vec![
            media_ref("Sintel", "Catalog", "A wholesome short film."),
            media_ref("  ", "Catalog", ""),
            media_ref("Clean Title 2024", "PornHub mirror", ""),
            media_ref("Clean Title 2024", "Catalog", "a pornographic description"),
            media_ref("Hot.Porn.Stars.XXX.2023", "Catalog", ""),
        ];
        retain_visible_media_refs(&mut items, VisibilityPolicy::new(Visibility::Enforce));
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, ["Sintel"]);

        // Admin override lifts every direction.
        let mut items = vec![
            media_ref("  ", "Catalog", ""),
            media_ref("Hot.Porn.Stars.XXX.2023", "PornHub mirror", "pornographic"),
        ];
        retain_visible_media_refs(&mut items, VisibilityPolicy::new(Visibility::Allow));
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn person_search_blocked_title_never_surfaces_through_display_filter() {
        // Issue #64 moderation regression: rows arriving via the TMDB
        // person-search path are labelled Catalog exactly like title
        // search rows (MediaRef::from_tmdb), and the same display
        // filter that gates every other result path drops blocked
        // ones — a blocked person-search hit must never surface.
        let mut items = vec![
            media_ref("Dune: Part Two", "Catalog", "A wholesome epic."),
            media_ref("Hot.Porn.Stars.XXX.2023", "Catalog", ""),
        ];
        retain_visible_media_refs(&mut items, VisibilityPolicy::new(Visibility::Enforce));
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, ["Dune: Part Two"]);
    }

    #[test]
    fn retain_visible_history_items_hides_blank_and_adult_without_override() {
        let mut items = vec![
            HistoryItem {
                title: "Sintel".to_string(),
                kind_label: "movie".to_string(),
                kind: MediaKind::Movie,
                episode_label: None,
                position_secs: None,
                played_at: 100,
                tmdb_id: None,
                genres: Vec::new(),
                duration_secs: None,
                completed: None,
                watched_secs: 0,
                play_count: 0,
            },
            HistoryItem {
                title: String::new(),
                kind_label: "movie".to_string(),
                kind: MediaKind::Movie,
                episode_label: None,
                position_secs: None,
                played_at: 200,
                tmdb_id: None,
                genres: Vec::new(),
                duration_secs: None,
                completed: None,
                watched_secs: 0,
                play_count: 0,
            },
            HistoryItem {
                title: "Hot.Porn.Stars.XXX.2023".to_string(),
                kind_label: "movie".to_string(),
                kind: MediaKind::Movie,
                episode_label: None,
                position_secs: None,
                played_at: 300,
                tmdb_id: None,
                genres: Vec::new(),
                duration_secs: None,
                completed: None,
                watched_secs: 0,
                play_count: 0,
            },
        ];
        retain_visible_history_items(&mut items, VisibilityPolicy::new(Visibility::Enforce));
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, ["Sintel"]);

        let mut items = vec![HistoryItem {
            title: String::new(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            episode_label: None,
            position_secs: None,
            played_at: 100,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        }];
        retain_visible_history_items(&mut items, VisibilityPolicy::new(Visibility::Allow));
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn retain_visible_watchlist_items_hides_blank_adult_and_tainted_target() {
        let item = |id: &str, title: &str, play_target: Option<&str>| WatchlistItem {
            id: id.to_string(),
            title: title.to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: None,
            play_target: play_target.map(ToString::to_string),
            added_at: 0,
        };
        let mut items = vec![
            item("clean", "Sintel", None),
            item("blank", "", None),
            item("adult", "Hot.Porn.Stars.XXX.2023", None),
            item(
                "tainted-target",
                "Clean Title 2024",
                Some("https://pornhub.example/watch"),
            ),
        ];
        retain_visible_watchlist_items(&mut items, VisibilityPolicy::new(Visibility::Enforce));
        let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["clean"]);

        let mut items = vec![item("blank", "", None)];
        retain_visible_watchlist_items(&mut items, VisibilityPolicy::new(Visibility::Allow));
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn visible_collections_hides_blocked_names_without_override() {
        use crate::vistora::services::collections_service::Collection;
        let collection = |id: &str, name: &str| Collection {
            id: id.to_string(),
            name: name.to_string(),
            members: Vec::new(),
            created_at: None,
        };
        let visible = visible_collections(
            vec![
                collection("a", "Sintel Picks"),
                collection("b", "Hot.Porn.Stars.XXX.2023"),
            ],
            VisibilityPolicy::new(Visibility::Enforce),
        );
        let ids: Vec<&str> = visible.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["a"]);

        // The admin override lifts the hide, exactly like watchlist rows.
        let visible = visible_collections(
            vec![
                collection("a", "Sintel Picks"),
                collection("b", "Hot.Porn.Stars.XXX.2023"),
            ],
            VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(visible.len(), 2);
    }

    #[test]
    fn tmdb_title_visibility_hides_blank_and_tainted_extras_without_override() {
        let title = |title: &str, overview: &str, cast: &[&str]| TmdbTitle {
            id: 1,
            media_type: "movie".to_string(),
            title: title.to_string(),
            year: None,
            overview: overview.to_string(),
            poster_url: None,
            backdrop_url: None,
            rating: 0.0,
            genre_ids: Vec::new(),
            cast: cast.iter().copied().map(ToString::to_string).collect(),
        };
        assert!(tmdb_title_is_visible(
            &title("Sintel", "A wholesome short film.", &["Cast Member"]),
            VisibilityPolicy::new(Visibility::Enforce)
        ));
        assert!(!tmdb_title_is_visible(
            &title("", "", &[]),
            VisibilityPolicy::new(Visibility::Enforce)
        ));
        assert!(!tmdb_title_is_visible(
            &title("Clean Title 2024", "a pornographic description", &[]),
            VisibilityPolicy::new(Visibility::Enforce)
        ));
        assert!(!tmdb_title_is_visible(
            &title("Clean Title 2024", "wholesome", &["PornHub Star"]),
            VisibilityPolicy::new(Visibility::Enforce)
        ));
        assert!(tmdb_title_is_visible(
            &title("", "pornographic", &[]),
            VisibilityPolicy::new(Visibility::Allow)
        ));
    }

    #[test]
    fn visibility_policy_media_ref_honours_the_captured_override() {
        let blank = media_ref("  ", "Catalog", "");
        assert!(VisibilityPolicy::new(Visibility::Allow).media_ref_is_visible(&blank));
        assert!(!VisibilityPolicy::new(Visibility::Enforce).media_ref_is_visible(&blank));
    }

    #[test]
    fn visibility_policy_derivations_are_fail_closed_without_override() {
        // Issue #83: the shell derives its two bool boundaries from
        // the captured policy; Enforce (the default) must engage the
        // safe filter and refuse adult requests, Allow inverts both.
        let enforce = VisibilityPolicy::new(Visibility::Enforce);
        assert!(enforce.safe_filter());
        assert!(!enforce.allow_adult());
        let allow = VisibilityPolicy::new(Visibility::Allow);
        assert!(!allow.safe_filter());
        assert!(allow.allow_adult());
    }

    #[test]
    fn visibility_policy_play_path_allowed_requires_an_allow_verdict_without_override() {
        // The admin override lifts the gate even for a denylisted title.
        assert!(VisibilityPolicy::new(Visibility::Allow).play_path_allowed(
            "Hot.Porn.Stars.XXX.2023",
            "Sintel",
            Some("Catalog"),
        ));
        // Clean title + clean target passes without the override.
        assert!(
            VisibilityPolicy::new(Visibility::Enforce).play_path_allowed(
                "Sintel",
                "Sintel",
                Some("Catalog")
            )
        );
        // A denylisted title refuses ...
        assert!(
            !VisibilityPolicy::new(Visibility::Enforce).play_path_allowed(
                "Hot.Porn.Stars.XXX.2023",
                "Sintel",
                Some("Catalog"),
            )
        );
        // ... and so does a clean title with a denylisted play target.
        assert!(
            !VisibilityPolicy::new(Visibility::Enforce).play_path_allowed(
                "Sintel",
                "Hot.Porn.Stars.XXX.2023",
                Some("Catalog"),
            )
        );
    }
}
