//! Local, explainable recommender (issue #30): a pure function over data
//! the Home page already holds. No ML dependency, no network, nothing
//! leaves the machine — inputs are in-memory signals and candidate
//! [`MediaRef`]s, outputs are ranked with plain-English reasons.
//!
//! # Input contract (moderation + filtering live with the caller)
//!
//! `candidates`/`popular` must already be display-filtered the way the
//! page itself is: the recommender performs **no moderation of its own**
//! (a `MediaRef` carries no adult flag to check) and documents this
//! contract instead. App-supplied candidates today come from the same
//! already-filtered trending/popular/library vecs Home renders, so a
//! candidate the page would not show cannot be recommended either.
//! Watchlist exclusion is the caller's too when it only holds a
//! membership predicate (Home pre-filters with its `watchlisted`
//! closure); [`WatchlistSignal`]s passed in are excluded by the
//! recommender itself as belt-and-braces.
//!
//! # Scoring (deterministic, documented)
//!
//! All history signals weigh equally (no recency decay — stated, not
//! hidden). For each candidate, after exclusions/dedup:
//!
//! - `profile_overlap`: sum, over every history + watchlist signal, of
//!   the number of genres shared with the candidate (genres deduped per
//!   signal, compared trimmed + case-insensitively).
//! - `anchor_overlap`: the largest single-history-signal overlap, and
//!   that signal's title is the "because you watched" anchor (ties:
//!   anchor title ascending).
//! - `score = profile_overlap * 10 + anchor_overlap * 5 + same_kind_bonus`
//!   where the bonus is 3 when any history signal's kind family
//!   (movie vs series) matches the candidate's, else 0. Year proximity
//!   is deliberately not scored (optional in the spec, omitted here).
//!
//! Candidates with zero genre overlap are dropped — no fake rows from
//! kind alone. Empty history *and* empty watchlist therefore yields an
//! empty result, honestly.
//!
//! # Categories (three honest ones, not seven faked ones)
//!
//! Each surviving candidate lands in exactly one category, first match
//! wins: `BecauseYouWatched` (anchor overlap ≥ 2, or a single shared
//! genre that is the candidate's *only* evidence), then
//! `PopularInYourGenres` (candidate is in the popular pool and shares
//! the profile's top genre), then `RecommendedForYou` (any remaining
//! genre-profile match, including watchlist-only evidence). Output is
//! grouped in that order; within a group, sort is
//! `(score desc, title asc, id asc)`, capped per category.

use std::collections::HashSet;

use super::history_service::HistoryItem;
use super::watchlist_service::WatchlistItem;
use super::{MediaKind, MediaRef};

/// Maximum recommendations kept per category.
pub const MAX_PER_CATEGORY: usize = 10;

/// Same-kind-family bonus added to a candidate's score.
const SAME_KIND_BONUS: i64 = 3;

/// One watched title's recommendation signal: what the recommender
/// knows about one history entry. Defined here (not reusing
/// [`HistoryItem`]) because the recommender needs the `tmdb_id` /
/// `genres` that issue #29 stores on raw history entries but the
/// `HistoryItem` DTO does not yet carry across.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WatchedSignal {
    /// Title as played.
    pub title: String,
    /// TMDB id of the played media, when the playing path knew it.
    pub tmdb_id: Option<String>,
    /// Genre names of the played media (empty when unknown).
    pub genres: Vec<String>,
    /// `movie` / `episode` / `series`, as recorded.
    pub kind_label: String,
}

impl WatchedSignal {
    /// Signal from a candidate-shaped media (full genres/tmdb/kind) —
    /// e.g. Home enriching a history title it can match in its pool.
    #[must_use]
    pub fn from_media(media: &MediaRef) -> Self {
        Self {
            title: media.title.clone(),
            tmdb_id: media_tmdb_id(media),
            genres: media.genres.clone(),
            kind_label: media.kind_label.clone(),
        }
    }

    /// Signal from a [`HistoryItem`] DTO, carrying the tmdb_id/genres
    /// recorded at play time (#29, surfaced on the DTO by
    /// `history_service`); older entries contribute title/kind only.
    #[must_use]
    pub fn from_history_item(item: &HistoryItem) -> Self {
        Self {
            title: item.title.clone(),
            tmdb_id: item.tmdb_id.clone(),
            genres: item.genres.clone(),
            kind_label: item.kind_label.clone(),
        }
    }
}

/// One watchlisted title's recommendation signal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WatchlistSignal {
    /// Stable id (path, magnet, `tmdb-{movie|tv}-{id}`, …).
    pub id: String,
    /// Display title.
    pub title: String,
    /// TMDB id, when derivable from the id.
    pub tmdb_id: Option<String>,
    /// Genre names (empty: persisted watchlist rows store none today).
    pub genres: Vec<String>,
}

impl WatchlistSignal {
    /// Signal from a [`MediaRef`] being watchlisted (full evidence).
    #[must_use]
    pub fn from_media(media: &MediaRef) -> Self {
        Self {
            id: media.id.clone(),
            title: media.title.clone(),
            tmdb_id: media_tmdb_id(media),
            genres: media.genres.clone(),
        }
    }

    /// Signal from a persisted [`WatchlistItem`]: id/title verbatim,
    /// TMDB id parsed from a `tmdb-{kind}-{id}` id when present,
    /// genres empty (the persisted row stores none).
    #[must_use]
    pub fn from_watchlist_item(item: &WatchlistItem) -> Self {
        Self {
            tmdb_id: tmdb_id_from_id(&item.id),
            id: item.id.clone(),
            title: item.title.clone(),
            genres: Vec::new(),
        }
    }
}

/// Which honest category a recommendation belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecommendationCategory {
    /// A specific watched title explains this pick.
    BecauseYouWatched,
    /// Broad genre-profile match (history and/or watchlist).
    RecommendedForYou,
    /// Shares the profile's top genre and sits in the popular pool.
    /// Carries that genre's display name.
    PopularInYourGenres(String),
}

impl RecommendationCategory {
    /// Row heading for Home.
    #[must_use]
    pub fn heading(&self) -> String {
        match self {
            Self::BecauseYouWatched => "Because you watched".to_string(),
            Self::RecommendedForYou => "Recommended for you".to_string(),
            Self::PopularInYourGenres(genre) => format!("Popular in {genre}"),
        }
    }
}

/// One ranked, explained recommendation.
#[derive(Debug, Clone, PartialEq)]
pub struct Recommendation {
    /// The candidate media (cloned from the input pool).
    pub item: MediaRef,
    /// Plain-English explanation generated from the contributing
    /// genres/anchor (see module docs).
    pub reason: String,
    /// Category this pick was assigned to.
    pub category: RecommendationCategory,
    /// Deterministic score (see module docs); higher is better.
    pub score: i64,
}

/// Recommend from watched signals, watchlist signals, and candidate
/// pools. Pure and deterministic: same inputs, same output, always.
///
/// `popular` flags the subset of candidates that come from the
/// popular pool (for `PopularInYourGenres`); it need not be disjoint
/// from `candidates` — typically it is a sub-slice of the same TMDB
/// vecs. See module docs for the filtering contract, scoring, and
/// category rules.
#[must_use]
pub fn recommend(
    history: &[WatchedSignal],
    watchlist: &[WatchlistSignal],
    candidates: &[MediaRef],
    popular: &[MediaRef],
) -> Vec<Recommendation> {
    if history.is_empty() && watchlist.is_empty() {
        return Vec::new();
    }

    // Popular-pool membership by the same identity keys used for dedup.
    let popular_keys: HashSet<String> = popular.iter().flat_map(candidate_keys).collect();

    // Profile-wide top genre (count-weighted over all signals; ties by
    // normalized key ascending; display name from its first occurrence
    // in signal order).
    let top_profile_genre = top_genre(
        history
            .iter()
            .map(|s| &s.genres)
            .chain(watchlist.iter().map(|s| &s.genres)),
    );

    let history_keys: Vec<HashSet<String>> =
        history.iter().map(|s| genre_keys(&s.genres)).collect();
    let watchlist_keys: Vec<HashSet<String>> =
        watchlist.iter().map(|s| genre_keys(&s.genres)).collect();
    let history_families: Vec<Option<bool>> = history
        .iter()
        .map(|s| kind_family(MediaKind::Generic, &s.kind_label))
        .collect();

    let mut seen: HashSet<String> = HashSet::new();
    let mut scored: Vec<Recommendation> = Vec::new();

    for media in candidates {
        let keys = candidate_keys(media);
        if keys.iter().any(|key| seen.contains(key)) {
            continue;
        }
        seen.extend(keys.iter().cloned());

        let media_tmdb = media_tmdb_id(media);
        if is_excluded(media, media_tmdb.as_deref(), history, watchlist) {
            continue;
        }

        let candidate_genres = genre_keys(&media.genres);
        if candidate_genres.is_empty() {
            continue;
        }

        let overlap_with = |signal_keys: &HashSet<String>| -> usize {
            signal_keys.intersection(&candidate_genres).count()
        };
        let profile_overlap: usize = history_keys
            .iter()
            .chain(watchlist_keys.iter())
            .map(&overlap_with)
            .sum();
        if profile_overlap == 0 {
            continue;
        }
        let anchor = best_anchor(history, &history_keys, &candidate_genres);
        let anchor_overlap = anchor.map_or(0, |(overlap, _)| overlap);

        let candidate_family = kind_family(media.kind, &media.kind_label);
        let same_kind = candidate_family.is_some() && history_families.contains(&candidate_family);
        #[allow(clippy::cast_possible_wrap)]
        let score = (profile_overlap as i64) * 10
            + (anchor_overlap as i64) * 5
            + if same_kind { SAME_KIND_BONUS } else { 0 };

        let in_popular = candidate_keys(media)
            .iter()
            .any(|key| popular_keys.contains(key));
        let shares_top_genre = top_profile_genre
            .as_ref()
            .is_some_and(|(key, _)| candidate_genres.contains(key));
        let popular_top_display = if in_popular && shares_top_genre {
            top_profile_genre
                .as_ref()
                .map(|(_, display)| display.clone())
        } else {
            None
        };

        let (category, reason) = categorize(
            media,
            history,
            watchlist,
            anchor,
            profile_overlap,
            popular_top_display,
        );
        scored.push(Recommendation {
            item: media.clone(),
            reason,
            category,
            score,
        });
    }

    rank_and_cap(scored)
}

/// Best single-history anchor for a candidate: `(overlap, title)` of
/// the history signal sharing the most genres, ties by title
/// ascending. `None` when no history signal shares a genre.
fn best_anchor<'a>(
    history: &'a [WatchedSignal],
    history_keys: &[HashSet<String>],
    candidate_genres: &HashSet<String>,
) -> Option<(usize, &'a str)> {
    let mut anchor: Option<(usize, &str)> = None;
    for (signal, signal_keys) in history.iter().zip(history_keys) {
        let overlap = signal_keys.intersection(candidate_genres).count();
        if overlap == 0 {
            continue;
        }
        let better = match anchor {
            None => true,
            Some((best, best_title)) => {
                overlap > best || (overlap == best && signal.title.as_str() < best_title)
            }
        };
        if better {
            anchor = Some((overlap, signal.title.as_str()));
        }
    }
    anchor
}

/// Assign a scored candidate its single category and reason, first
/// matching rule wins (see module docs). `popular_top_display` is the
/// profile's top genre, present only when the candidate is in the
/// popular pool and shares that genre.
fn categorize(
    media: &MediaRef,
    history: &[WatchedSignal],
    watchlist: &[WatchlistSignal],
    anchor: Option<(usize, &str)>,
    profile_overlap: usize,
    popular_top_display: Option<String>,
) -> (RecommendationCategory, String) {
    match (anchor, &popular_top_display, profile_overlap) {
        (Some((overlap, title)), _, _) if overlap >= 2 => (
            RecommendationCategory::BecauseYouWatched,
            format!("Because you watched {title}"),
        ),
        (_, Some(display), _) => (
            RecommendationCategory::PopularInYourGenres(display.clone()),
            format!("Popular in {display}"),
        ),
        (Some((1, title)), _, 1) => (
            RecommendationCategory::BecauseYouWatched,
            format!("Because you watched {title}"),
        ),
        _ => {
            // Profile overlap > 0 (checked by the caller) guarantees a
            // shared genre; the empty fallback is unreachable-but-safe.
            let display = top_shared_genre(
                media,
                history
                    .iter()
                    .map(|s| &s.genres)
                    .chain(watchlist.iter().map(|s| &s.genres)),
            )
            .unwrap_or_default();
            (
                RecommendationCategory::RecommendedForYou,
                format!("Because you like {display}"),
            )
        }
    }
}

/// Sort grouped by category, then `(score desc, title asc, id asc)`,
/// and cap each category at [`MAX_PER_CATEGORY`].
fn rank_and_cap(mut scored: Vec<Recommendation>) -> Vec<Recommendation> {
    scored.sort_by(|a, b| {
        category_rank(&a.category)
            .cmp(&category_rank(&b.category))
            .then_with(|| b.score.cmp(&a.score))
            .then_with(|| a.item.title.cmp(&b.item.title))
            .then_with(|| a.item.id.cmp(&b.item.id))
    });
    let mut kept: Vec<Recommendation> = Vec::new();
    let mut per_category: Vec<(RecommendationCategory, usize)> = Vec::new();
    for rec in scored {
        let slot = per_category
            .iter_mut()
            .find(|(category, _)| *category == rec.category);
        match slot {
            Some((_, count)) if *count >= MAX_PER_CATEGORY => {}
            Some((_, count)) => {
                *count += 1;
                kept.push(rec);
            }
            None => {
                per_category.push((rec.category.clone(), 1));
                kept.push(rec);
            }
        }
    }
    kept
}

/// Display order of categories in the output.
const fn category_rank(category: &RecommendationCategory) -> u8 {
    match category {
        RecommendationCategory::BecauseYouWatched => 0,
        RecommendationCategory::PopularInYourGenres(_) => 1,
        RecommendationCategory::RecommendedForYou => 2,
    }
}

/// Weighted genre counts across signals, deduped per signal, keyed by
/// normalized genre with the first-seen display spelling kept.
/// `only`, when given, restricts counting to those normalized keys.
fn weighted_genre_counts<'a>(
    signals: impl Iterator<Item = &'a Vec<String>>,
    only: Option<&HashSet<String>>,
) -> std::collections::HashMap<String, (String, usize)> {
    let mut counts: std::collections::HashMap<String, (String, usize)> =
        std::collections::HashMap::new();
    for genres in signals {
        let mut counted: HashSet<String> = HashSet::new();
        for genre in genres {
            let key = genre.trim().to_lowercase();
            if key.is_empty() || !counted.insert(key.clone()) {
                continue;
            }
            if only.is_some_and(|only| !only.contains(&key)) {
                continue;
            }
            let entry = counts
                .entry(key)
                .or_insert_with(|| (genre.trim().to_string(), 0));
            entry.1 += 1;
        }
    }
    counts
}

/// Winning `(count desc, key asc)` genre of a weighted-count map.
fn winning_genre(
    counts: std::collections::HashMap<String, (String, usize)>,
) -> Option<(String, String)> {
    counts
        .into_iter()
        .min_by(|(key_a, (_, count_a)), (key_b, (_, count_b))| {
            count_b.cmp(count_a).then_with(|| key_a.cmp(key_b))
        })
        .map(|(key, (display, _))| (key, display))
}

/// Top genre by weighted count across all signals. Returns
/// `(normalized key, display name)`; `None` when no signal names one.
fn top_genre<'a>(signals: impl Iterator<Item = &'a Vec<String>>) -> Option<(String, String)> {
    winning_genre(weighted_genre_counts(signals, None))
}

/// The candidate's top shared genre (weighted by agreeing signals;
/// ties by normalized key ascending), display-named.
fn top_shared_genre<'a>(
    media: &MediaRef,
    signals: impl Iterator<Item = &'a Vec<String>>,
) -> Option<String> {
    let candidate_genres = genre_keys(&media.genres);
    winning_genre(weighted_genre_counts(signals, Some(&candidate_genres))).map(|(_, d)| d)
}

/// The candidate's TMDB id: structured [`super::ExternalIds::tmdb`]
/// when present, else parsed from a legacy `tmdb-{movie|tv}-{id}` id.
#[must_use]
pub fn media_tmdb_id(media: &MediaRef) -> Option<String> {
    media
        .external_ids
        .tmdb
        .clone()
        .filter(|id| !id.trim().is_empty())
        .or_else(|| tmdb_id_from_id(&media.id))
}

/// Parse the numeric id out of a legacy `tmdb-movie-42` / `tmdb-tv-1399`
/// media id; `None` for any other id shape.
#[must_use]
pub fn tmdb_id_from_id(id: &str) -> Option<String> {
    let rest = id
        .strip_prefix("tmdb-movie-")
        .or_else(|| id.strip_prefix("tmdb-tv-"))?;
    let rest = rest.trim();
    if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
        Some(rest.to_string())
    } else {
        None
    }
}

/// Kind family for the same-kind bonus: `Some(true)` movie-ish,
/// `Some(false)` series-ish, `None` unknown (no bonus either way).
fn kind_family(kind: MediaKind, kind_label: &str) -> Option<bool> {
    match kind {
        MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef => Some(true),
        MediaKind::Series | MediaKind::Season | MediaKind::Episode => Some(false),
        MediaKind::LocalAudio | MediaKind::Generic => match kind_label {
            "movie" => Some(true),
            "series" | "episode" => Some(false),
            _ => None,
        },
    }
}

/// Normalized genre key set for one signal/candidate (trimmed,
/// lowercased, empties dropped, deduped).
fn genre_keys(genres: &[String]) -> HashSet<String> {
    genres
        .iter()
        .map(|genre| genre.trim().to_lowercase())
        .filter(|genre| !genre.is_empty())
        .collect()
}

/// Identity keys under which a candidate counts as "already seen":
/// its exact id, its TMDB id when known, else normalized title +
/// kind family. Used for watchlist exclusion and pool dedup.
fn candidate_keys(media: &MediaRef) -> Vec<String> {
    let mut keys = vec![format!("id:{}", media.id)];
    if let Some(tmdb) = media_tmdb_id(media) {
        keys.push(format!("tmdb:{tmdb}"));
    } else {
        keys.push(format!(
            "title:{}:{:?}",
            crate::util::normalize(&media.title),
            kind_family(media.kind, &media.kind_label)
        ));
    }
    keys
}

/// Whether `media` is excluded by any watched/watchlist signal:
/// TMDB id match when both sides know one, otherwise normalized
/// title match (watchlist also matches on exact id).
fn is_excluded(
    media: &MediaRef,
    media_tmdb: Option<&str>,
    history: &[WatchedSignal],
    watchlist: &[WatchlistSignal],
) -> bool {
    let normalized_title = crate::util::normalize(&media.title);
    let in_history = history
        .iter()
        .any(|signal| match (&signal.tmdb_id, media_tmdb) {
            (Some(watched), Some(candidate)) => watched.trim() == candidate.trim(),
            _ => crate::util::normalize(&signal.title) == normalized_title,
        });
    if in_history {
        return true;
    }
    watchlist.iter().any(|signal| {
        signal.id == media.id
            || match (&signal.tmdb_id, media_tmdb) {
                (Some(saved), Some(candidate)) => saved.trim() == candidate.trim(),
                _ => crate::util::normalize(&signal.title) == normalized_title,
            }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vistora::services::ExternalIds;

    fn genre_vec(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    fn watched(title: &str, kind_label: &str, genres: &[&str]) -> WatchedSignal {
        WatchedSignal {
            title: title.to_string(),
            tmdb_id: None,
            genres: genre_vec(genres),
            kind_label: kind_label.to_string(),
        }
    }

    fn candidate(title: &str, kind: MediaKind, genres: &[&str]) -> MediaRef {
        MediaRef {
            id: format!("cand-{title}"),
            title: title.to_string(),
            kind,
            kind_label: if kind == MediaKind::Series {
                "series".to_string()
            } else {
                "movie".to_string()
            },
            genres: genre_vec(genres),
            ..MediaRef::default()
        }
    }

    fn titles(recs: &[Recommendation]) -> Vec<&str> {
        recs.iter().map(|rec| rec.item.title.as_str()).collect()
    }

    #[test]
    fn genre_scoring_orders_by_overlap_and_drops_zero_overlap() {
        let history = vec![
            watched("Anchor One", "movie", &["Drama", "Sci-Fi"]),
            watched("Anchor Two", "movie", &["Drama"]),
        ];
        let pool = vec![
            candidate("Weak Match", MediaKind::Movie, &["Drama"]),
            candidate("No Match", MediaKind::Movie, &["Comedy"]),
            candidate("Strong Match", MediaKind::Movie, &["Drama", "Sci-Fi"]),
        ];
        let recs = recommend(&history, &[], &pool, &[]);
        assert_eq!(titles(&recs), ["Strong Match", "Weak Match"]);
        let strong = recs
            .iter()
            .find(|r| r.item.title == "Strong Match")
            .unwrap();
        let weak = recs.iter().find(|r| r.item.title == "Weak Match").unwrap();
        assert!(strong.score > weak.score, "{strong:?} vs {weak:?}");
    }

    #[test]
    fn exclusion_by_tmdb_id_even_when_titles_differ() {
        let mut signal = watched("Watched Title", "movie", &["Drama"]);
        signal.tmdb_id = Some("42".to_string());
        let mut dup = candidate("Renamed Release", MediaKind::Movie, &["Drama"]);
        dup.external_ids = ExternalIds {
            tmdb: Some("42".to_string()),
            ..ExternalIds::default()
        };
        let other = candidate("Other Drama", MediaKind::Movie, &["Drama"]);
        let recs = recommend(&[signal], &[], &[dup, other], &[]);
        assert_eq!(titles(&recs), ["Other Drama"]);
    }

    #[test]
    fn exclusion_by_normalized_title_when_no_tmdb_id() {
        let history = vec![watched("Sintel", "movie", &["Drama"])];
        let dup = candidate("sintel!", MediaKind::Movie, &["Drama"]);
        let other = candidate("Other Drama", MediaKind::Movie, &["Drama"]);
        let recs = recommend(&history, &[], &[dup, other], &[]);
        assert_eq!(titles(&recs), ["Other Drama"]);
    }

    #[test]
    fn watchlist_exclusion_by_id_and_by_title() {
        let history = vec![watched("Anchor", "movie", &["Drama"])];
        let saved_by_id = candidate("Saved By Id", MediaKind::Movie, &["Drama"]);
        let saved_by_title = candidate("saved by title", MediaKind::Movie, &["Drama"]);
        let keeper = candidate("Keeper", MediaKind::Movie, &["Drama"]);
        let watchlist = vec![
            WatchlistSignal {
                id: saved_by_id.id.clone(),
                title: "Unrelated Display Name".to_string(),
                tmdb_id: None,
                genres: vec![],
            },
            WatchlistSignal {
                id: "some-other-id".to_string(),
                title: saved_by_title.title.clone(),
                tmdb_id: None,
                genres: vec![],
            },
        ];
        let recs = recommend(
            &history,
            &watchlist,
            &[saved_by_id, saved_by_title, keeper],
            &[],
        );
        assert_eq!(titles(&recs), ["Keeper"]);
    }

    #[test]
    fn duplicates_within_the_pool_appear_once() {
        let history = vec![watched("Anchor", "movie", &["Drama"])];
        let first = candidate("Same Film", MediaKind::Movie, &["Drama"]);
        let recs = recommend(&history, &[], &[first.clone(), first], &[]);
        assert_eq!(titles(&recs), ["Same Film"]);
    }

    #[test]
    fn because_you_watched_carries_the_anchor_title_in_its_reason() {
        let history = vec![watched("The Anchor Film", "movie", &["Drama", "Thriller"])];
        let pool = vec![candidate(
            "Similar Pick",
            MediaKind::Movie,
            &["Drama", "Thriller"],
        )];
        let recs = recommend(&history, &[], &pool, &[]);
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].category, RecommendationCategory::BecauseYouWatched);
        assert_eq!(recs[0].reason, "Because you watched The Anchor Film");
    }

    #[test]
    fn recommended_for_you_reason_names_the_top_shared_genre() {
        let history = vec![
            watched("Anchor A", "movie", &["Drama"]),
            watched("Anchor B", "movie", &["Comedy"]),
        ];
        let pool = vec![candidate(
            "Crossover",
            MediaKind::Movie,
            &["Drama", "Comedy"],
        )];
        let recs = recommend(&history, &[], &pool, &[]);
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].category, RecommendationCategory::RecommendedForYou);
        // Both genres explain it once; tie broken ascending -> Comedy.
        assert_eq!(recs[0].reason, "Because you like Comedy");
    }

    #[test]
    fn popular_in_your_genres_for_popular_pool_matching_the_top_genre() {
        let history = vec![
            watched("Anchor A", "movie", &["Drama"]),
            watched("Anchor B", "movie", &["Drama"]),
        ];
        let popular_pick = candidate("Popular Drama", MediaKind::Movie, &["Drama"]);
        let popular_pool = [popular_pick.clone()];
        let recs = recommend(&history, &[], &popular_pool, &[popular_pick]);
        assert_eq!(recs.len(), 1);
        assert_eq!(
            recs[0].category,
            RecommendationCategory::PopularInYourGenres("Drama".to_string())
        );
        assert_eq!(recs[0].reason, "Popular in Drama");
    }

    #[test]
    fn empty_history_and_watchlist_yields_no_recommendations() {
        let pool = vec![candidate("Anything", MediaKind::Movie, &["Drama"])];
        assert_eq!(recommend(&[], &[], &pool, &[]).len(), 0);
        // History without any genre evidence is equally honest: empty.
        let bare = vec![watched("Bare Anchor", "movie", &[])];
        assert_eq!(recommend(&bare, &[], &pool, &[]).len(), 0);
    }

    #[test]
    fn watchlist_only_evidence_still_recommends() {
        let watchlist = vec![WatchlistSignal {
            id: "w1".to_string(),
            title: "Saved Drama".to_string(),
            tmdb_id: None,
            genres: genre_vec(&["Drama"]),
        }];
        let pool = vec![candidate("Drama Pick", MediaKind::Movie, &["Drama"])];
        let recs = recommend(&[], &watchlist, &pool, &[]);
        assert_eq!(titles(&recs), ["Drama Pick"]);
        assert_eq!(recs[0].category, RecommendationCategory::RecommendedForYou);
    }

    #[test]
    fn ties_break_by_title_ascending_and_output_is_deterministic() {
        let history = vec![watched("Anchor", "movie", &["Drama"])];
        let pool = vec![
            candidate("Zulu Drama", MediaKind::Movie, &["Drama"]),
            candidate("Alpha Drama", MediaKind::Movie, &["Drama"]),
        ];
        let first = recommend(&history, &[], &pool, &[]);
        let second = recommend(&history, &[], &pool, &[]);
        assert_eq!(first, second);
        assert_eq!(titles(&first), ["Alpha Drama", "Zulu Drama"]);
        assert_eq!(first[0].score, first[1].score);
    }

    #[test]
    fn same_kind_family_scores_above_other_kind_at_equal_genres() {
        let history = vec![watched("Anchor", "movie", &["Drama"])];
        let movie = candidate("Movie Drama", MediaKind::Movie, &["Drama"]);
        let series = candidate("Series Drama", MediaKind::Series, &["Drama"]);
        let recs = recommend(&history, &[], &[series, movie], &[]);
        let movie_score = recs
            .iter()
            .find(|r| r.item.title == "Movie Drama")
            .unwrap()
            .score;
        let series_score = recs
            .iter()
            .find(|r| r.item.title == "Series Drama")
            .unwrap()
            .score;
        assert_eq!(movie_score - series_score, SAME_KIND_BONUS);
    }

    #[test]
    fn tmdb_id_parses_from_legacy_ids_only() {
        assert_eq!(tmdb_id_from_id("tmdb-movie-42").as_deref(), Some("42"));
        assert_eq!(tmdb_id_from_id("tmdb-tv-1399").as_deref(), Some("1399"));
        assert_eq!(tmdb_id_from_id("tmdb-movie-"), None);
        assert_eq!(tmdb_id_from_id("tmdb-movie-42x"), None);
        assert_eq!(tmdb_id_from_id("/movies/Sintel.mkv"), None);
    }

    #[test]
    fn history_item_signal_carries_tmdb_id_and_genres() {
        let item = HistoryItem {
            title: "Sintel".to_string(),
            kind_label: "movie".to_string(),
            episode_label: None,
            position_secs: Some(12),
            played_at: 100,
            tmdb_id: Some("508".to_string()),
            genres: vec!["Animation".to_string(), "Fantasy".to_string()],
        };
        let signal = WatchedSignal::from_history_item(&item);
        assert_eq!(signal.title, "Sintel");
        assert_eq!(signal.kind_label, "movie");
        assert_eq!(signal.tmdb_id.as_deref(), Some("508"));
        assert_eq!(signal.genres, ["Animation", "Fantasy"]);
    }

    #[test]
    fn watchlist_item_signal_parses_tmdb_from_its_id() {
        let item = WatchlistItem {
            id: "tmdb-tv-1399".to_string(),
            title: "Dark".to_string(),
            kind_label: "series".to_string(),
            year: Some(2017),
            play_target: Some("Dark".to_string()),
        };
        let signal = WatchlistSignal::from_watchlist_item(&item);
        assert_eq!(signal.tmdb_id.as_deref(), Some("1399"));
        assert_eq!(signal.title, "Dark");
    }
}
