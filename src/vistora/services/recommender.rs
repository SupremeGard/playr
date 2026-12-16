//! Local, explainable recommender (issues #30, #65): a pure function
//! over data the Home page already holds. No ML dependency, no
//! network, nothing leaves the machine — inputs are in-memory signals
//! and candidate [`MediaRef`]s, outputs are ranked with plain-English
//! reasons.
//!
//! # Input contract (moderation guard lives here too, issue #65)
//!
//! `recommend` takes a mandatory `policy`
//! ([`VisibilityPolicy`](super::visibility_service::VisibilityPolicy),
//! the typed display-moderation policy whose env-derived override
//! the shell captures) applied to **every** candidate before any
//! scoring — including Continue-Your-Series episodes — so a
//! judgement-blocked title in a raw pool can never be recommended
//! even with perfect genre overlap. The policy is fail-closed:
//! candidates failing it are dropped. Home passes the same policy
//! the shell uses for every other row; the pools Home hands over
//! are already display-filtered upstream, making this defense in
//! depth rather than the only line. Watched/watchlisted/liked
//! titles are excluded by the recommender itself (by id, TMDB id,
//! or normalized title), and disliked titles are always excluded
//! the same way.
//!
//! # Scoring (deterministic, documented)
//!
//! - `weighted_profile_overlap`: sum over positive signals of shared
//!   genres (deduped per signal, trimmed + case-insensitive) against
//!   the candidate's *effective* genres (see dislikes below). History
//!   signals weigh by rewatch count: `weight = min(play_count, 3)`,
//!   with `play_count == 0` (legacy untracked entries) weighing 1.
//!   Episode history signals group by series (normalized title) and
//!   count **once** per series, with the group's max weight, unioned
//!   genres, and most recent `played_at`. Watchlist and liked signals
//!   weigh 1 each.
//! - `anchor_overlap`: the largest single (effective) history-signal
//!   overlap; that signal's title is the "because you watched"
//!   anchor. Anchor ties break by overlap desc, weight desc,
//!   `played_at` desc, title asc.
//! - `score = weighted_profile_overlap * 10 + anchor_overlap * 5 +
//!   same_kind_bonus` (3 when any history signal's kind family
//!   matches the candidate's), plus a flat `CONTINUE_BONUS` (50) for
//!   Continue-Your-Series picks. Year proximity is not scored.
//! - Recency is a **tie-break only** (no decay): within a category,
//!   sort is `(score desc, recency desc, title asc, id asc)` where a
//!   candidate's recency is the max `played_at` among the effective
//!   history signals sharing a genre with it (the series' latest
//!   episode for Continue picks; 0 when none).
//!
//! Dislikes (issue #65): a disliked *title* is hard-excluded always.
//! A disliked title's *genres* contribute zero: the candidate's
//! effective genres are its genres minus every disliked genre, so a
//! candidate whose only overlap was a disliked genre drops, while a
//! candidate also matching a liked/watched genre survives on that
//! evidence alone. Continue-Your-Series picks are exempt from the
//! genre rule (series affinity is their evidence, not genre
//! overlap) but never from `policy`, dislike-title, watched-episode,
//! or watchlist exclusion.
//!
//! Candidates with zero (effective) genre overlap are dropped — no
//! fake rows from kind alone — except Continue-Your-Series episodes
//! (below). No history, watchlist, or liked evidence therefore
//! yields an empty result, honestly; dislikes alone likewise.
//!
//! # Series affinity (issue #65)
//!
//! A pool candidate that is a parsed episode (`SxxExx` label) of a
//! series with episode history, whose own episode is not in the
//! history, lands in `ContinueYourSeries` — pool-resident unwatched
//! episodes only, no new network. With no such episode in the pools
//! the row is simply absent. A series-level watchlist save blocks
//! its episodes from this row; an episode-level save blocks only
//! that episode.
//!
//! # Categories (first match wins; output grouped in this order)
//!
//! 1. `ContinueYourSeries` — unwatched pool episode of a watched
//!    series (above).
//! 2. `BecauseYouWatched` — history anchor overlap ≥ 2, or a single
//!    shared genre that is the candidate's only (unweighted)
//!    evidence. Reason: "Because you watched {anchor}".
//! 3. `SimilarToYourFavorites` — any liked-title genre overlap
//!    (explicit likes are strong anchors). Reason: "Because you
//!    liked {anchor}". Absent when the user has no likes.
//! 4. `PopularInYourGenres` — candidate is in the popular pool and
//!    shares the profile's top (weighted, dislike-free) genre.
//! 5. `RecommendedForYou` — any remaining profile match. When a
//!    watchlist signal is the candidate's anchor (no history anchor
//!    shares a genre), the reason is "Because you saved {title}";
//!    otherwise "Because you like {top shared genre}".
//!
//! Within a group, sort is `(score desc, recency desc, title asc,
//! id asc)`, capped per category. There is deliberately **no
//! Hidden Gems row** (issue #65): Home's pools carry no honest
//! popularity signal — TMDB refs have a community rating but no
//! vote count/popularity, library refs have neither, and `seeds`
//! exists only on torrent refs that never reach these pools — so
//! "low popularity" cannot be defined without faking it.

use std::collections::{HashMap, HashSet};

use super::history_service::HistoryItem;
use super::ratings_service::{RatingItem, RatingValue};
use super::visibility_service::VisibilityPolicy;
use super::watchlist_service::WatchlistItem;
use super::{kind_label_for, MediaKind, MediaRef};

/// Maximum recommendations kept per category.
pub const MAX_PER_CATEGORY: usize = 10;

/// Same-kind-family bonus added to a candidate's score.
const SAME_KIND_BONUS: i64 = 3;

/// Flat score base for Continue-Your-Series picks (their evidence is
/// series affinity, so they rank on it plus any genre overlap).
const CONTINUE_BONUS: i64 = 50;

/// Rewatch weight cap: `play_count` above this weighs the same.
const MAX_SIGNAL_WEIGHT: u32 = 3;

/// One watched title's recommendation signal: what the recommender
/// knows about one history entry. Defined here (not reusing
/// [`HistoryItem`]) because the recommender needs the `tmdb_id` /
/// `genres` that issue #29 stores on raw history entries but the
/// `HistoryItem` DTO does not yet carry across.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WatchedSignal {
    /// Title as played (the clean series title for episodes).
    pub title: String,
    /// TMDB id of the played media, when the playing path knew it.
    pub tmdb_id: Option<String>,
    /// Genre names of the played media (empty when unknown).
    pub genres: Vec<String>,
    /// Structured kind of the played media; `Generic` (the
    /// default) and `LocalAudio` mean unknown, so consumers fall
    /// back to `kind_label` where a label-only distinction is needed.
    pub kind: MediaKind,
    /// `movie` / `episode` / `series`, as recorded. Legacy
    /// fallback shim, consulted only for a `Generic`/`LocalAudio`
    /// kind (see `kind_family`); episode gates key on `kind`, not
    /// this label.
    pub kind_label: String,
    /// Recorded plays of this title (#53); `0` = legacy untracked,
    /// which weighs 1 (see module docs).
    pub play_count: u32,
    /// When it was played, in Unix seconds (recency tie-break only).
    pub played_at: u64,
    /// `SxxExx` for episode signals, when known (series grouping /
    /// watched-episode keys, issue #65).
    pub episode_label: Option<String>,
}

impl WatchedSignal {
    /// Signal from a candidate-shaped media (full genres/tmdb/kind) —
    /// e.g. Home enriching a history title it can match in its pool.
    /// Play count / recency stay at their untracked defaults; callers
    /// enriching a real history signal keep the originals.
    #[must_use]
    pub fn from_media(media: &MediaRef) -> Self {
        Self {
            title: media.title.clone(),
            tmdb_id: media_tmdb_id(media),
            genres: media.genres.clone(),
            kind: media.kind,
            kind_label: kind_label_for(media.kind).to_string(),
            play_count: 0,
            played_at: 0,
            episode_label: media.episode_label.clone(),
        }
    }

    /// Signal from a [`HistoryItem`] DTO, carrying the tmdb_id/genres
    /// recorded at play time (#29, surfaced on the DTO by
    /// `history_service`) plus the playback facts (#53) and the
    /// episode label; older entries contribute title/kind only.
    #[must_use]
    pub fn from_history_item(item: &HistoryItem) -> Self {
        Self {
            title: item.title.clone(),
            tmdb_id: item.tmdb_id.clone(),
            genres: item.genres.clone(),
            kind: item.kind,
            kind_label: item.kind_label.clone(),
            play_count: item.play_count,
            played_at: item.played_at,
            episode_label: item.episode_label.clone(),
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
    /// Genre names (empty: persisted watchlist rows store none today;
    /// Home enriches from pool refs by tmdb-id/id/title, issue #65).
    pub genres: Vec<String>,
    /// `SxxExx` when the saved ref was a single episode; `None` for a
    /// whole-title save (which blocks its episodes from
    /// Continue-Your-Series, see module docs).
    pub episode_label: Option<String>,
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
            episode_label: media.episode_label.clone(),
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
            episode_label: None,
        }
    }
}

/// One liked/disliked title's recommendation signal (issue #65).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatingSignal {
    /// Stable id (path, magnet, `tmdb-{movie|tv}-{id}`, …).
    pub id: String,
    /// Display title.
    pub title: String,
    /// TMDB id, when the rated media knew one.
    pub tmdb_id: Option<String>,
    /// Genre names captured at rating time (like/dislike evidence).
    pub genres: Vec<String>,
    /// `movie` / `episode` / `series`, as recorded.
    pub kind_label: String,
    /// `SxxExx` when the rated ref was a single episode.
    pub episode_label: Option<String>,
    /// Like or dislike.
    pub value: RatingValue,
}

impl RatingSignal {
    /// Signal from a [`MediaRef`] being rated (full evidence).
    #[must_use]
    pub fn from_media(media: &MediaRef, value: RatingValue) -> Self {
        Self {
            id: media.id.clone(),
            title: media.title.clone(),
            tmdb_id: media_tmdb_id(media),
            genres: media.genres.clone(),
            kind_label: kind_label_for(media.kind).to_string(),
            episode_label: media.episode_label.clone(),
            value,
        }
    }

    /// Signal from a persisted [`RatingItem`] (evidence captured at
    /// rating time; Home may enrich an empty genre list from a pool
    /// ref, issue #65).
    #[must_use]
    pub fn from_rating_item(item: &RatingItem) -> Self {
        Self {
            id: item.id.clone(),
            title: item.title.clone(),
            tmdb_id: item.tmdb_id.clone(),
            genres: item.genres.clone(),
            kind_label: item.kind_label.clone(),
            episode_label: item.episode_label.clone(),
            value: item.value,
        }
    }
}

/// Which honest category a recommendation belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecommendationCategory {
    /// Unwatched pool episode of a series with episode history (#65).
    ContinueYourSeries,
    /// A specific watched title explains this pick.
    BecauseYouWatched,
    /// An explicitly liked title explains this pick (#65).
    SimilarToYourFavorites,
    /// Broad genre-profile match (history and/or watchlist).
    RecommendedForYou,
    /// Shares the profile's top genre and sits in the popular pool.
    /// Carries that genre's display name.
    PopularInYourGenres(String),
}

impl RecommendationCategory {
    /// Row heading for Home. Anchor-carrying rows
    /// (BecauseYouWatched / SimilarToYourFavorites) get their anchor
    /// from the first pick's reason at render time; this is the
    /// honest generic fallback when no reason is present.
    #[must_use]
    pub fn heading(&self) -> String {
        match self {
            Self::ContinueYourSeries => "Continue your series".to_string(),
            Self::BecauseYouWatched => "Because you watched".to_string(),
            Self::SimilarToYourFavorites => "Similar to your favorites".to_string(),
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

/// Recommend from watched, watchlist, and rating signals over
/// candidate pools. Pure and deterministic: same inputs, same
/// output, always. `policy` is mandatory (see module docs): every
/// candidate failing it is dropped before scoring, however strong
/// its genre overlap. `popular` flags the subset of candidates from
/// the popular pool (for `PopularInYourGenres`); it need not be
/// disjoint from `candidates`.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one linear candidate pipeline (guard, continue, exclusion, scoring); splitting would scatter the shared effective-genre state"
)]
pub fn recommend(
    history: &[WatchedSignal],
    watchlist: &[WatchlistSignal],
    ratings: &[RatingSignal],
    candidates: &[MediaRef],
    popular: &[MediaRef],
    policy: &VisibilityPolicy,
) -> Vec<Recommendation> {
    let liked: Vec<&RatingSignal> = ratings
        .iter()
        .filter(|signal| signal.value == RatingValue::Like)
        .collect();
    let disliked: Vec<&RatingSignal> = ratings
        .iter()
        .filter(|signal| signal.value == RatingValue::Dislike)
        .collect();
    if history.is_empty() && watchlist.is_empty() && liked.is_empty() {
        return Vec::new();
    }

    let disliked_genres: HashSet<String> = disliked
        .iter()
        .flat_map(|signal| genre_keys(&signal.genres))
        .collect();
    let effective_history = effective_history_signals(history);
    let popular_keys: HashSet<String> = popular.iter().flat_map(candidate_keys).collect();
    let top_profile_genre = {
        let mut signals: Vec<(&Vec<String>, usize)> = effective_history
            .iter()
            .map(|entry| (&entry.genres, entry.weight))
            .collect();
        signals.extend(watchlist.iter().map(|signal| (&signal.genres, 1)));
        signals.extend(liked.iter().map(|signal| (&signal.genres, 1)));
        top_genre(signals.into_iter(), &disliked_genres)
    };
    let watchlist_keys: Vec<HashSet<String>> =
        watchlist.iter().map(|s| genre_keys(&s.genres)).collect();
    let liked_keys: Vec<HashSet<String>> = liked.iter().map(|s| genre_keys(&s.genres)).collect();

    let mut seen: HashSet<String> = HashSet::new();
    let mut scored: Vec<(Recommendation, u64)> = Vec::new();

    for media in candidates {
        // Issue #65 self-moderation guard: before dedup, exclusion,
        // or scoring, however perfect the genre overlap.
        if !policy.media_ref_is_visible(media) {
            continue;
        }
        let keys = candidate_keys(media);
        if keys.iter().any(|key| seen.contains(key)) {
            continue;
        }
        seen.extend(keys.iter().cloned());

        let media_tmdb = media_tmdb_id(media);
        if is_disliked_title(media, media_tmdb.as_deref(), &disliked) {
            continue;
        }
        // Disliked genres contribute zero (module docs).
        let candidate_genres: HashSet<String> = genre_keys(&media.genres)
            .into_iter()
            .filter(|genre| !disliked_genres.contains(genre))
            .collect();

        // Continue-Your-Series stands before the title exclusions
        // and the zero-overlap drop: series affinity is its evidence.
        if let Some(coords) = candidate_episode_coords(media) {
            if is_continue_episode(history, media, coords)
                && !watchlist_blocks_continue(media, media_tmdb.as_deref(), coords, watchlist)
            {
                let weighted = weighted_overlap(
                    &effective_history,
                    &watchlist_keys,
                    &liked_keys,
                    &candidate_genres,
                );
                let anchor_overlap = best_anchor(&effective_history, &candidate_genres)
                    .map_or(0, |(overlap, _)| overlap);
                let candidate_family = kind_family(media.kind, "");
                let same_kind = candidate_family.is_some()
                    && effective_history
                        .iter()
                        .any(|entry| entry.family == candidate_family);
                #[allow(
                    clippy::cast_possible_wrap,
                    reason = "weighted and anchor_overlap are shared-genre counts over the in-memory signals (per-signal weight capped, intersections bounded by the candidate genre set), far below i64::MAX; the cast only widens usize counts into the i64 score"
                )]
                let score = CONTINUE_BONUS
                    + (weighted as i64) * 10
                    + (anchor_overlap as i64) * 5
                    + if same_kind { SAME_KIND_BONUS } else { 0 };
                scored.push((
                    Recommendation {
                        item: media.clone(),
                        reason: format!("Continue watching {}", media.title),
                        category: RecommendationCategory::ContinueYourSeries,
                        score,
                    },
                    continue_recency(history, media),
                ));
                continue;
            }
        }

        if is_excluded(media, media_tmdb.as_deref(), history, watchlist, &liked) {
            continue;
        }
        if candidate_genres.is_empty() {
            continue;
        }
        let weighted = weighted_overlap(
            &effective_history,
            &watchlist_keys,
            &liked_keys,
            &candidate_genres,
        );
        if weighted == 0 {
            continue;
        }
        let unweighted = unweighted_overlap(
            &effective_history,
            &watchlist_keys,
            &liked_keys,
            &candidate_genres,
        );
        let anchor = best_anchor(&effective_history, &candidate_genres);
        let anchor_overlap = anchor.map_or(0, |(overlap, _)| overlap);
        let liked_anchor = best_signal_anchor(
            liked.iter().map(|signal| signal.title.as_str()),
            &liked_keys,
            &candidate_genres,
        );
        let watchlist_anchor = best_signal_anchor(
            watchlist.iter().map(|signal| signal.title.as_str()),
            &watchlist_keys,
            &candidate_genres,
        );
        let candidate_family = kind_family(media.kind, "");
        let same_kind = candidate_family.is_some()
            && effective_history
                .iter()
                .any(|entry| entry.family == candidate_family);
        #[allow(
            clippy::cast_possible_wrap,
            reason = "weighted and anchor_overlap are genre-overlap counts over the in-memory history/watchlist/liked signals, bounded by candidate genre count times signal count and far below i64::MAX; usize-to-i64 widening for the ranking score"
        )]
        let score = (weighted as i64) * 10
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
        let shared_genre =
            top_shared_genre(&effective_history, watchlist, &liked, &candidate_genres);

        let (category, reason) = categorize(
            anchor,
            liked_anchor,
            watchlist_anchor,
            unweighted,
            popular_top_display,
            shared_genre,
        );
        scored.push((
            Recommendation {
                item: media.clone(),
                reason,
                category,
                score,
            },
            candidate_recency(&effective_history, &candidate_genres),
        ));
    }

    rank_and_cap(scored)
}

/// One history signal after series grouping (issue #65): episode
/// signals of one series collapse to a single entry with the group's
/// max rewatch weight, unioned genres, and latest `played_at`.
struct EffectiveSignal {
    title: String,
    genres: Vec<String>,
    genre_set: HashSet<String>,
    weight: usize,
    played_at: u64,
    family: Option<bool>,
}

/// Rewatch weight of one history signal: `min(play_count, 3)`, with
/// legacy untracked (`0`) weighing 1.
fn signal_weight(signal: &WatchedSignal) -> usize {
    if signal.play_count == 0 {
        1
    } else {
        usize::try_from(signal.play_count.min(MAX_SIGNAL_WEIGHT)).unwrap_or(1)
    }
}

fn effective_history_signals(history: &[WatchedSignal]) -> Vec<EffectiveSignal> {
    let mut out: Vec<EffectiveSignal> = Vec::new();
    let mut series_index: HashMap<String, usize> = HashMap::new();
    for signal in history {
        let weight = signal_weight(signal);
        let family = kind_family(signal.kind, &signal.kind_label);
        if signal.kind == MediaKind::Episode {
            let series_key = crate::util::normalize(&signal.title);
            if let Some(&index) = series_index.get(&series_key) {
                let representative = &mut out[index];
                representative.weight = representative.weight.max(weight);
                representative.played_at = representative.played_at.max(signal.played_at);
                for genre in &signal.genres {
                    let key = genre.trim().to_lowercase();
                    if !key.is_empty() && representative.genre_set.insert(key) {
                        representative.genres.push(genre.clone());
                    }
                }
                continue;
            }
            series_index.insert(series_key, out.len());
        }
        out.push(EffectiveSignal {
            title: signal.title.clone(),
            genres: signal.genres.clone(),
            genre_set: genre_keys(&signal.genres),
            weight,
            played_at: signal.played_at,
            family,
        });
    }
    out
}

/// Best single-history anchor for a candidate: `(overlap, title)` of
/// the effective entry sharing the most genres. Ties: weight desc,
/// then `played_at` desc (recency tie-break), then title asc.
/// `None` when no history signal shares a genre.
fn best_anchor<'a>(
    effective: &'a [EffectiveSignal],
    candidate_genres: &HashSet<String>,
) -> Option<(usize, &'a str)> {
    let mut anchor: Option<(usize, &str, usize, u64)> = None;
    for entry in effective {
        let overlap = entry.genre_set.intersection(candidate_genres).count();
        if overlap == 0 {
            continue;
        }
        let better = match anchor {
            None => true,
            Some((best, best_title, best_weight, best_played)) => {
                overlap > best
                    || (overlap == best
                        && (entry.weight > best_weight
                            || (entry.weight == best_weight
                                && (entry.played_at > best_played
                                    || (entry.played_at == best_played
                                        && entry.title.as_str() < best_title)))))
            }
        };
        if better {
            anchor = Some((overlap, entry.title.as_str(), entry.weight, entry.played_at));
        }
    }
    anchor.map(|(overlap, title, _, _)| (overlap, title))
}

/// Best anchor among a signal family (liked / watchlist): highest
/// genre overlap, ties by title ascending; `None` at zero overlap.
fn best_signal_anchor<'a>(
    titles: impl Iterator<Item = &'a str>,
    key_sets: &[HashSet<String>],
    candidate_genres: &HashSet<String>,
) -> Option<(usize, &'a str)> {
    let mut anchor: Option<(usize, &str)> = None;
    for (title, set) in titles.zip(key_sets) {
        let overlap = set.intersection(candidate_genres).count();
        if overlap == 0 {
            continue;
        }
        let better = match anchor {
            None => true,
            Some((best, best_title)) => overlap > best || (overlap == best && title < best_title),
        };
        if better {
            anchor = Some((overlap, title));
        }
    }
    anchor
}

fn overlap_sum(key_sets: &[HashSet<String>], candidate_genres: &HashSet<String>) -> usize {
    key_sets
        .iter()
        .map(|set| set.intersection(candidate_genres).count())
        .sum()
}

/// Weighted profile overlap (module docs): effective history entries
/// by rewatch weight, watchlist + liked at weight 1.
fn weighted_overlap(
    effective: &[EffectiveSignal],
    watchlist_keys: &[HashSet<String>],
    liked_keys: &[HashSet<String>],
    candidate_genres: &HashSet<String>,
) -> usize {
    let history_total: usize = effective
        .iter()
        .map(|entry| entry.weight * entry.genre_set.intersection(candidate_genres).count())
        .sum();
    history_total
        + overlap_sum(watchlist_keys, candidate_genres)
        + overlap_sum(liked_keys, candidate_genres)
}

/// Unweighted total (sole-evidence check for BecauseYouWatched).
fn unweighted_overlap(
    effective: &[EffectiveSignal],
    watchlist_keys: &[HashSet<String>],
    liked_keys: &[HashSet<String>],
    candidate_genres: &HashSet<String>,
) -> usize {
    let history_total: usize = effective
        .iter()
        .map(|entry| entry.genre_set.intersection(candidate_genres).count())
        .sum();
    history_total
        + overlap_sum(watchlist_keys, candidate_genres)
        + overlap_sum(liked_keys, candidate_genres)
}

/// Candidate recency: max `played_at` among effective history
/// entries sharing an (effective) genre; 0 when none do.
fn candidate_recency(effective: &[EffectiveSignal], candidate_genres: &HashSet<String>) -> u64 {
    effective
        .iter()
        .filter(|entry| {
            entry
                .genre_set
                .intersection(candidate_genres)
                .next()
                .is_some()
        })
        .map(|entry| entry.played_at)
        .max()
        .unwrap_or(0)
}

/// `(season, episode)` parsed from an `SxxExx` label; `None` for
/// missing/season-only/unparseable labels (never guessed).
fn episode_coords(label: Option<&str>) -> Option<(u32, u32)> {
    let info = crate::release::parse(label?);
    Some((info.season?, info.episode?))
}

fn candidate_episode_coords(media: &MediaRef) -> Option<(u32, u32)> {
    episode_coords(media.episode_label.as_deref())
}

/// Whether `media` is an unwatched episode of a series with episode
/// history: its own `(season, episode)` must not appear in history.
fn is_continue_episode(history: &[WatchedSignal], media: &MediaRef, coords: (u32, u32)) -> bool {
    let series_key = crate::util::normalize(&media.title);
    let mut series_seen = false;
    for signal in history {
        if signal.kind != MediaKind::Episode || crate::util::normalize(&signal.title) != series_key
        {
            continue;
        }
        series_seen = true;
        if episode_coords(signal.episode_label.as_deref()) == Some(coords) {
            return false;
        }
    }
    series_seen
}

/// Most recent episode `played_at` for `media`'s series (0 if none).
fn continue_recency(history: &[WatchedSignal], media: &MediaRef) -> u64 {
    let series_key = crate::util::normalize(&media.title);
    history
        .iter()
        .filter(|signal| {
            signal.kind == MediaKind::Episode && crate::util::normalize(&signal.title) == series_key
        })
        .map(|signal| signal.played_at)
        .max()
        .unwrap_or(0)
}

/// Whether a watchlist save blocks this Continue episode: an exact
/// id match, or a title/TMDB match from a series-level save (no
/// episode label) or the same episode's save.
fn watchlist_blocks_continue(
    media: &MediaRef,
    media_tmdb: Option<&str>,
    coords: (u32, u32),
    watchlist: &[WatchlistSignal],
) -> bool {
    watchlist.iter().any(|signal| {
        if signal.id == media.id {
            return true;
        }
        let matched = title_or_tmdb_matches(
            &signal.title,
            signal.tmdb_id.as_deref(),
            &media.title,
            media_tmdb,
        );
        matched
            && episode_coords(signal.episode_label.as_deref()).is_none_or(|saved| saved == coords)
    })
}

/// Whether any disliked signal names this title (id, TMDB, or
/// normalized title — module docs: disliked titles always excluded).
fn is_disliked_title(
    media: &MediaRef,
    media_tmdb: Option<&str>,
    disliked: &[&RatingSignal],
) -> bool {
    disliked.iter().any(|signal| {
        signal.id == media.id
            || title_or_tmdb_matches(
                &signal.title,
                signal.tmdb_id.as_deref(),
                &media.title,
                media_tmdb,
            )
    })
}

/// TMDB-id match when both sides know one, else normalized-title
/// match (the shared identity rule for exclusions).
fn title_or_tmdb_matches(
    signal_title: &str,
    signal_tmdb: Option<&str>,
    candidate_title: &str,
    candidate_tmdb: Option<&str>,
) -> bool {
    match (signal_tmdb.map(str::trim), candidate_tmdb.map(str::trim)) {
        (Some(saved), Some(candidate)) if !saved.is_empty() && !candidate.is_empty() => {
            saved == candidate
        }
        _ => crate::util::normalize(signal_title) == crate::util::normalize(candidate_title),
    }
}

/// Assign a scored candidate its single category and reason, first
/// matching rule wins (see module docs): strong history anchor,
/// then liked anchor, then popular-in-top-genre, then sole-genre
/// history anchor, then the broad profile match (watchlist-anchored
/// reasons name the saved title when no history anchor shares a
/// genre). `popular_top_display` is the profile's top genre,
/// present only when the candidate is in the popular pool and
/// shares that (effective) genre; `shared_genre` is the candidate's
/// top shared effective genre for the broad-match reason.
fn categorize(
    anchor: Option<(usize, &str)>,
    liked_anchor: Option<(usize, &str)>,
    watchlist_anchor: Option<(usize, &str)>,
    unweighted_total: usize,
    popular_top_display: Option<String>,
    shared_genre: Option<String>,
) -> (RecommendationCategory, String) {
    match (anchor, liked_anchor, &popular_top_display, unweighted_total) {
        (Some((overlap, title)), _, _, _) if overlap >= 2 => (
            RecommendationCategory::BecauseYouWatched,
            format!("Because you watched {title}"),
        ),
        (_, Some((_, title)), _, _) => (
            RecommendationCategory::SimilarToYourFavorites,
            format!("Because you liked {title}"),
        ),
        (_, _, Some(display), _) => (
            RecommendationCategory::PopularInYourGenres(display.clone()),
            format!("Popular in {display}"),
        ),
        (Some((1, title)), _, _, 1) => (
            RecommendationCategory::BecauseYouWatched,
            format!("Because you watched {title}"),
        ),
        _ => {
            if anchor.is_none() {
                if let Some((_, title)) = watchlist_anchor {
                    return (
                        RecommendationCategory::RecommendedForYou,
                        format!("Because you saved {title}"),
                    );
                }
            }
            // Weighted overlap > 0 (checked by the caller) guarantees
            // a shared genre; the empty fallback is unreachable-safe.
            (
                RecommendationCategory::RecommendedForYou,
                format!("Because you like {}", shared_genre.unwrap_or_default()),
            )
        }
    }
}

/// Sort grouped by category, then `(score desc, recency desc, title
/// asc, id asc)` (recency is the paired tie-break stamp, module
/// docs), and cap each category at [`MAX_PER_CATEGORY`].
fn rank_and_cap(mut scored: Vec<(Recommendation, u64)>) -> Vec<Recommendation> {
    scored.sort_by(|a, b| {
        category_rank(&a.0.category)
            .cmp(&category_rank(&b.0.category))
            .then_with(|| b.0.score.cmp(&a.0.score))
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.item.title.cmp(&b.0.item.title))
            .then_with(|| a.0.item.id.cmp(&b.0.item.id))
    });
    let mut kept: Vec<Recommendation> = Vec::new();
    let mut per_category: Vec<(RecommendationCategory, usize)> = Vec::new();
    for (rec, _) in scored {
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

/// Display order of categories in the output (module docs).
const fn category_rank(category: &RecommendationCategory) -> u8 {
    match category {
        RecommendationCategory::ContinueYourSeries => 0,
        RecommendationCategory::BecauseYouWatched => 1,
        RecommendationCategory::SimilarToYourFavorites => 2,
        RecommendationCategory::PopularInYourGenres(_) => 3,
        RecommendationCategory::RecommendedForYou => 4,
    }
}

/// Weighted genre counts across signals, deduped per signal, keyed by
/// normalized genre with the first-seen display spelling kept. Each
/// signal contributes its weight (rewatch-weighted history, 1 for
/// watchlist/liked). `only`, when given, restricts counting to those
/// normalized keys; `exclude` keys (disliked genres) never count.
fn weighted_genre_counts<'a>(
    signals: impl Iterator<Item = (&'a Vec<String>, usize)>,
    only: Option<&HashSet<String>>,
    exclude: &HashSet<String>,
) -> std::collections::HashMap<String, (String, usize)> {
    let mut counts: std::collections::HashMap<String, (String, usize)> =
        std::collections::HashMap::new();
    for (genres, weight) in signals {
        let mut counted: HashSet<String> = HashSet::new();
        for genre in genres {
            let key = genre.trim().to_lowercase();
            if key.is_empty() || exclude.contains(&key) || !counted.insert(key.clone()) {
                continue;
            }
            if only.is_some_and(|only| !only.contains(&key)) {
                continue;
            }
            let entry = counts
                .entry(key)
                .or_insert_with(|| (genre.trim().to_string(), 0));
            entry.1 += weight;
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

/// Top genre by weighted count across all signals, skipping the
/// excluded (disliked) genres. Returns `(normalized key, display
/// name)`; `None` when no signal names one.
fn top_genre<'a>(
    signals: impl Iterator<Item = (&'a Vec<String>, usize)>,
    exclude: &HashSet<String>,
) -> Option<(String, String)> {
    winning_genre(weighted_genre_counts(signals, None, exclude))
}

/// The candidate's top shared effective genre (weighted by agreeing
/// signals; ties by normalized key ascending), display-named.
fn top_shared_genre(
    effective: &[EffectiveSignal],
    watchlist: &[WatchlistSignal],
    liked: &[&RatingSignal],
    candidate_genres: &HashSet<String>,
) -> Option<String> {
    let mut signals: Vec<(&Vec<String>, usize)> = effective
        .iter()
        .map(|entry| (&entry.genres, entry.weight))
        .collect();
    signals.extend(watchlist.iter().map(|signal| (&signal.genres, 1)));
    signals.extend(liked.iter().map(|signal| (&signal.genres, 1)));
    winning_genre(weighted_genre_counts(
        signals.into_iter(),
        Some(candidate_genres),
        &HashSet::new(),
    ))
    .map(|(_, display)| display)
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
/// Candidate-side callers pass `""` (the structured arms ignore the
/// label, so a `Generic`/`LocalAudio` candidate now yields `None`);
/// the label fallback serves `Generic`/`LocalAudio` [`WatchedSignal`]s only.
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
/// kind family. Episode candidates additionally carry their parsed
/// `SxxExx` in the TMDB/title key, so distinct episodes of one
/// series (sharing a series TMDB id) are not deduped into one
/// (issue #65). Used for pool dedup and popular-pool membership.
fn candidate_keys(media: &MediaRef) -> Vec<String> {
    let mut keys = vec![format!("id:{}", media.id)];
    let episode_suffix = candidate_episode_coords(media)
        .map_or_else(String::new, |(season, episode)| {
            format!(":s{season:02}e{episode:02}")
        });
    if let Some(tmdb) = media_tmdb_id(media) {
        keys.push(format!("tmdb:{tmdb}{episode_suffix}"));
    } else {
        keys.push(format!(
            "title:{}:{:?}{episode_suffix}",
            crate::util::normalize(&media.title),
            kind_family(media.kind, "")
        ));
    }
    keys
}

/// Whether `media` is excluded by any watched/watchlist/liked
/// signal: TMDB id match when both sides know one, otherwise
/// normalized title match (watchlist/liked also match on exact id).
/// Disliked titles are checked separately (they exclude even
/// Continue-Your-Series episodes).
fn is_excluded(
    media: &MediaRef,
    media_tmdb: Option<&str>,
    history: &[WatchedSignal],
    watchlist: &[WatchlistSignal],
    liked: &[&RatingSignal],
) -> bool {
    let in_history = history.iter().any(|signal| {
        title_or_tmdb_matches(
            &signal.title,
            signal.tmdb_id.as_deref(),
            &media.title,
            media_tmdb,
        )
    });
    if in_history {
        return true;
    }
    let in_watchlist = watchlist.iter().any(|signal| {
        signal.id == media.id
            || title_or_tmdb_matches(
                &signal.title,
                signal.tmdb_id.as_deref(),
                &media.title,
                media_tmdb,
            )
    });
    if in_watchlist {
        return true;
    }
    liked.iter().any(|signal| {
        signal.id == media.id
            || title_or_tmdb_matches(
                &signal.title,
                signal.tmdb_id.as_deref(),
                &media.title,
                media_tmdb,
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vistora::services::kind_label_for;
    use crate::vistora::services::visibility_service::{Visibility, VisibilityPolicy};
    use crate::vistora::services::ExternalIds;

    fn genre_vec(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    fn history_kind_label(kind: MediaKind) -> &'static str {
        match kind {
            MediaKind::Episode => "episode",
            MediaKind::Movie => "movie",
            MediaKind::Series => "series",
            other => kind_label_for(other),
        }
    }

    fn watched(title: &str, kind: MediaKind, genres: &[&str]) -> WatchedSignal {
        WatchedSignal {
            title: title.to_string(),
            tmdb_id: None,
            genres: genre_vec(genres),
            kind,
            kind_label: history_kind_label(kind).to_string(),
            play_count: 0,
            played_at: 0,
            episode_label: None,
        }
    }

    fn candidate(title: &str, kind: MediaKind, genres: &[&str]) -> MediaRef {
        MediaRef {
            id: format!("cand-{title}"),
            title: title.to_string(),
            kind,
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
            watched("Anchor One", MediaKind::Movie, &["Drama", "Sci-Fi"]),
            watched("Anchor Two", MediaKind::Movie, &["Drama"]),
        ];
        let pool = vec![
            candidate("Weak Match", MediaKind::Movie, &["Drama"]),
            candidate("No Match", MediaKind::Movie, &["Comedy"]),
            candidate("Strong Match", MediaKind::Movie, &["Drama", "Sci-Fi"]),
        ];
        let recs = recommend(
            &history,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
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
        let mut signal = watched("Watched Title", MediaKind::Movie, &["Drama"]);
        signal.tmdb_id = Some("42".to_string());
        let mut dup = candidate("Renamed Release", MediaKind::Movie, &["Drama"]);
        dup.external_ids = ExternalIds {
            tmdb: Some("42".to_string()),
            ..ExternalIds::default()
        };
        let other = candidate("Other Drama", MediaKind::Movie, &["Drama"]);
        let recs = recommend(
            &[signal],
            &[],
            &[],
            &[dup, other],
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(titles(&recs), ["Other Drama"]);
    }

    #[test]
    fn exclusion_by_normalized_title_when_no_tmdb_id() {
        let history = vec![watched("Sintel", MediaKind::Movie, &["Drama"])];
        let dup = candidate("sintel!", MediaKind::Movie, &["Drama"]);
        let other = candidate("Other Drama", MediaKind::Movie, &["Drama"]);
        let recs = recommend(
            &history,
            &[],
            &[],
            &[dup, other],
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(titles(&recs), ["Other Drama"]);
    }

    #[test]
    fn watchlist_exclusion_by_id_and_by_title() {
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
        let saved_by_id = candidate("Saved By Id", MediaKind::Movie, &["Drama"]);
        let saved_by_title = candidate("saved by title", MediaKind::Movie, &["Drama"]);
        let keeper = candidate("Keeper", MediaKind::Movie, &["Drama"]);
        let watchlist = vec![
            WatchlistSignal {
                id: saved_by_id.id.clone(),
                title: "Unrelated Display Name".to_string(),
                tmdb_id: None,
                genres: vec![],
                episode_label: None,
            },
            WatchlistSignal {
                id: "some-other-id".to_string(),
                title: saved_by_title.title.clone(),
                tmdb_id: None,
                genres: vec![],
                episode_label: None,
            },
        ];
        let recs = recommend(
            &history,
            &watchlist,
            &[],
            &[saved_by_id, saved_by_title, keeper],
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(titles(&recs), ["Keeper"]);
    }

    #[test]
    fn duplicates_within_the_pool_appear_once() {
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
        let first = candidate("Same Film", MediaKind::Movie, &["Drama"]);
        let recs = recommend(
            &history,
            &[],
            &[],
            &[first.clone(), first],
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(titles(&recs), ["Same Film"]);
    }

    #[test]
    fn because_you_watched_carries_the_anchor_title_in_its_reason() {
        let history = vec![watched(
            "The Anchor Film",
            MediaKind::Movie,
            &["Drama", "Thriller"],
        )];
        let pool = vec![candidate(
            "Similar Pick",
            MediaKind::Movie,
            &["Drama", "Thriller"],
        )];
        let recs = recommend(
            &history,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].category, RecommendationCategory::BecauseYouWatched);
        assert_eq!(recs[0].reason, "Because you watched The Anchor Film");
    }

    #[test]
    fn recommended_for_you_reason_names_the_top_shared_genre() {
        let history = vec![
            watched("Anchor A", MediaKind::Movie, &["Drama"]),
            watched("Anchor B", MediaKind::Movie, &["Comedy"]),
        ];
        let pool = vec![candidate(
            "Crossover",
            MediaKind::Movie,
            &["Drama", "Comedy"],
        )];
        let recs = recommend(
            &history,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].category, RecommendationCategory::RecommendedForYou);
        // Both genres explain it once; tie broken ascending -> Comedy.
        assert_eq!(recs[0].reason, "Because you like Comedy");
    }

    #[test]
    fn popular_in_your_genres_for_popular_pool_matching_the_top_genre() {
        let history = vec![
            watched("Anchor A", MediaKind::Movie, &["Drama"]),
            watched("Anchor B", MediaKind::Movie, &["Drama"]),
        ];
        let popular_pick = candidate("Popular Drama", MediaKind::Movie, &["Drama"]);
        let popular_pool = [popular_pick.clone()];
        let recs = recommend(
            &history,
            &[],
            &[],
            &popular_pool,
            &[popular_pick],
            &VisibilityPolicy::new(Visibility::Allow),
        );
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
        assert_eq!(
            recommend(
                &[],
                &[],
                &[],
                &pool,
                &[],
                &VisibilityPolicy::new(Visibility::Allow)
            )
            .len(),
            0
        );
        // History without any genre evidence is equally honest: empty.
        let bare = vec![watched("Bare Anchor", MediaKind::Movie, &[])];
        assert_eq!(
            recommend(
                &bare,
                &[],
                &[],
                &pool,
                &[],
                &VisibilityPolicy::new(Visibility::Allow)
            )
            .len(),
            0
        );
    }

    #[test]
    fn watchlist_only_evidence_still_recommends() {
        let watchlist = vec![WatchlistSignal {
            id: "w1".to_string(),
            title: "Saved Drama".to_string(),
            tmdb_id: None,
            genres: genre_vec(&["Drama"]),
            episode_label: None,
        }];
        let pool = vec![candidate("Drama Pick", MediaKind::Movie, &["Drama"])];
        let recs = recommend(
            &[],
            &watchlist,
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(titles(&recs), ["Drama Pick"]);
        assert_eq!(recs[0].category, RecommendationCategory::RecommendedForYou);
    }

    #[test]
    fn ties_break_by_title_ascending_and_output_is_deterministic() {
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
        let pool = vec![
            candidate("Zulu Drama", MediaKind::Movie, &["Drama"]),
            candidate("Alpha Drama", MediaKind::Movie, &["Drama"]),
        ];
        let first = recommend(
            &history,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        let second = recommend(
            &history,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(first, second);
        assert_eq!(titles(&first), ["Alpha Drama", "Zulu Drama"]);
        assert_eq!(first[0].score, first[1].score);
    }

    #[test]
    fn same_kind_family_scores_above_other_kind_at_equal_genres() {
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
        let movie = candidate("Movie Drama", MediaKind::Movie, &["Drama"]);
        let series = candidate("Series Drama", MediaKind::Series, &["Drama"]);
        let recs = recommend(
            &history,
            &[],
            &[],
            &[series, movie],
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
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

        // A Generic-kind signal falls back to its label: "movie"
        // still earns the bonus against a Movie candidate, while an
        // unrecognised label earns none either way.
        for (label, expected_diff) in [("movie", SAME_KIND_BONUS), ("podcast", 0)] {
            let mut generic = watched("Generic Anchor", MediaKind::Generic, &["Drama"]);
            generic.kind_label = label.to_string();
            let recs = recommend(
                &[generic],
                &[],
                &[],
                &[
                    candidate("Series Drama", MediaKind::Series, &["Drama"]),
                    candidate("Movie Drama", MediaKind::Movie, &["Drama"]),
                ],
                &[],
                &VisibilityPolicy::new(Visibility::Allow),
            );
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
            assert_eq!(
                movie_score - series_score,
                expected_diff,
                "generic label {label}: {recs:?}"
            );
        }
    }

    #[test]
    fn contradictory_series_label_on_movie_signal_does_not_override_structured_kind() {
        let mut signal = watched("Anchor", MediaKind::Movie, &["Drama"]);
        signal.kind_label = "series".to_string();
        let recs = recommend(
            &[signal],
            &[],
            &[],
            &[
                candidate("Series Drama", MediaKind::Series, &["Drama"]),
                candidate("Movie Drama", MediaKind::Movie, &["Drama"]),
            ],
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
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
        assert_eq!(
            movie_score - series_score,
            SAME_KIND_BONUS,
            "structured Movie kind must win over a contradictory \"series\" label: {recs:?}"
        );
    }

    #[test]
    fn generic_kind_episode_and_series_labels_fall_back_to_series_family() {
        for label in ["episode", "series"] {
            let mut generic = watched("Generic Anchor", MediaKind::Generic, &["Drama"]);
            generic.kind_label = label.to_string();
            let recs = recommend(
                &[generic],
                &[],
                &[],
                &[
                    candidate("Movie Drama", MediaKind::Movie, &["Drama"]),
                    candidate("Series Drama", MediaKind::Series, &["Drama"]),
                ],
                &[],
                &VisibilityPolicy::new(Visibility::Allow),
            );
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
            assert_eq!(
                series_score - movie_score,
                SAME_KIND_BONUS,
                "generic label {label}: {recs:?}"
            );
        }
    }

    #[test]
    fn generic_candidate_earns_no_same_kind_bonus() {
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
        // Candidate-side `kind_family` is structured-only: a Generic
        // candidate has no family, so it earns no same-kind bonus
        // even at equal genre overlap (the label fallback serves
        // Generic watched signals only).
        let generic = candidate("Generic Drama", MediaKind::Generic, &["Drama"]);
        assert_eq!(generic.kind, MediaKind::Generic);
        let series = candidate("Series Drama", MediaKind::Series, &["Drama"]);
        let recs = recommend(
            &history,
            &[],
            &[],
            &[series, generic],
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        let generic_score = recs
            .iter()
            .find(|r| r.item.title == "Generic Drama")
            .unwrap()
            .score;
        let series_score = recs
            .iter()
            .find(|r| r.item.title == "Series Drama")
            .unwrap()
            .score;
        assert_eq!(generic_score - series_score, 0);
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
            kind: MediaKind::Movie,
            episode_label: None,
            position_secs: Some(12),
            played_at: 100,
            tmdb_id: Some("508".to_string()),
            genres: vec!["Animation".to_string(), "Fantasy".to_string()],
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        };
        let signal = WatchedSignal::from_history_item(&item);
        assert_eq!(signal.title, "Sintel");
        assert_eq!(signal.kind, item.kind);
        assert_eq!(signal.kind_label, "movie");
        assert_eq!(signal.tmdb_id.as_deref(), Some("508"));
        assert_eq!(signal.genres, ["Animation", "Fantasy"]);
    }

    #[test]
    fn media_signal_carries_structured_kind() {
        let media = episode_candidate("Dark", "S01E03", &["Drama"], "3");
        let signal = WatchedSignal::from_media(&media);
        assert_eq!(signal.kind, MediaKind::Episode);
        assert_eq!(signal.kind, media.kind);
        assert_eq!(signal.kind_label, "series");
        assert_eq!(signal.episode_label.as_deref(), Some("S01E03"));
    }

    #[test]
    fn watchlist_item_signal_parses_tmdb_from_its_id() {
        let item = WatchlistItem {
            id: "tmdb-tv-1399".to_string(),
            title: "Dark".to_string(),
            kind_label: "series".to_string(),
            kind: MediaKind::Series,
            year: Some(2017),
            play_target: Some("Dark".to_string()),
            added_at: 0,
        };
        let signal = WatchlistSignal::from_watchlist_item(&item);
        assert_eq!(signal.tmdb_id.as_deref(), Some("1399"));
        assert_eq!(signal.title, "Dark");
    }

    // ---- Issue #65: ratings, weighting, series, moderation guard ----

    use crate::vistora::services::ratings_service::{RatingItem, RatingValue};

    fn watched65(
        title: &str,
        kind: MediaKind,
        genres: &[&str],
        play_count: u32,
        played_at: u64,
        episode_label: Option<&str>,
    ) -> WatchedSignal {
        WatchedSignal {
            title: title.to_string(),
            tmdb_id: None,
            genres: genre_vec(genres),
            kind,
            kind_label: history_kind_label(kind).to_string(),
            play_count,
            played_at,
            episode_label: episode_label.map(ToString::to_string),
        }
    }

    fn rating65(title: &str, genres: &[&str], value: RatingValue) -> RatingSignal {
        RatingSignal {
            id: format!("rate-{title}"),
            title: title.to_string(),
            tmdb_id: None,
            genres: genre_vec(genres),
            kind_label: "movie".to_string(),
            episode_label: None,
            value,
        }
    }

    fn episode_candidate(
        series: &str,
        episode_label: &str,
        genres: &[&str],
        id_suffix: &str,
    ) -> MediaRef {
        let mut media = candidate(series, MediaKind::Episode, genres);
        media.id = format!("ep-{id_suffix}");
        media.episode_label = Some(episode_label.to_string());
        media
    }

    #[test]
    fn allow_predicate_blocks_candidate_with_perfect_overlap() {
        // #83 adaptation: the guard is now a typed `VisibilityPolicy`
        // rather than an arbitrary closure, so the blocked candidate
        // carries a proven denylisted title instead of a custom
        // title predicate. The guard still drops it despite perfect
        // genre overlap, before any scoring (fail-closed).
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama", "Thriller"])];
        let blocked = candidate(
            "Hot.Porn.Stars.XXX.2023",
            MediaKind::Movie,
            &["Drama", "Thriller"],
        );
        let allowed = candidate("Allowed Drama", MediaKind::Movie, &["Drama", "Thriller"]);
        let recs = recommend(
            &history,
            &[],
            &[],
            &[blocked, allowed],
            &[],
            &VisibilityPolicy::new(Visibility::Enforce),
        );
        assert_eq!(titles(&recs), ["Allowed Drama"]);
        // A pool whose only candidate is denylisted yields the
        // honest empty result under a no-override policy.
        let recs = recommend(
            &history,
            &[],
            &[],
            &[candidate(
                "Hot.Porn.Stars.XXX.2023",
                MediaKind::Movie,
                &["Drama"],
            )],
            &[],
            &VisibilityPolicy::new(Visibility::Enforce),
        );
        assert_eq!(recs, [] as [Recommendation; 0]);
    }

    #[test]
    fn play_count_weighting_shifts_ranking_and_legacy_zero_weights_one() {
        // Baseline (both legacy 0 -> weight 1): scores tie, title asc
        // puts ComedyPick first.
        let legacy = vec![
            watched65("Drama Anchor", MediaKind::Movie, &["Drama"], 0, 0, None),
            watched65("Comedy Anchor", MediaKind::Movie, &["Comedy"], 0, 0, None),
        ];
        let pool = vec![
            candidate("DramaPick", MediaKind::Movie, &["Drama"]),
            candidate("ComedyPick", MediaKind::Movie, &["Comedy"]),
        ];
        let recs = recommend(
            &legacy,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(titles(&recs), ["ComedyPick", "DramaPick"]);
        assert_eq!(recs[0].score, recs[1].score);

        // Rewatching the Drama anchor (play_count capped at weight 3)
        // measurably moves the Drama pick above the Comedy pick.
        let rewatched = vec![
            watched65("Drama Anchor", MediaKind::Movie, &["Drama"], 9, 0, None),
            watched65("Comedy Anchor", MediaKind::Movie, &["Comedy"], 1, 0, None),
        ];
        let recs = recommend(
            &rewatched,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(titles(&recs), ["DramaPick", "ComedyPick"]);
        assert!(recs[0].score > recs[1].score);
    }

    #[test]
    fn recency_is_only_a_tie_break() {
        // Equal scores; the pick sharing the more recently played
        // anchor wins even though its title sorts later.
        let history = vec![
            watched65("Old Drama", MediaKind::Movie, &["Drama"], 0, 100, None),
            watched65("New Comedy", MediaKind::Movie, &["Comedy"], 0, 200, None),
        ];
        let pool = vec![
            candidate("Zebra Comedy", MediaKind::Movie, &["Comedy"]),
            candidate("Aardvark Drama", MediaKind::Movie, &["Drama"]),
        ];
        let recs = recommend(
            &history,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(recs[0].score, recs[1].score);
        assert_eq!(titles(&recs), ["Zebra Comedy", "Aardvark Drama"]);
    }

    #[test]
    fn episode_history_counts_once_per_series_for_the_genre_profile() {
        let mut history = vec![
            watched65(
                "Dark",
                MediaKind::Episode,
                &["Drama"],
                0,
                300,
                Some("S01E03"),
            ),
            watched65(
                "Dark",
                MediaKind::Episode,
                &["Drama"],
                0,
                200,
                Some("S01E02"),
            ),
            watched65(
                "Dark",
                MediaKind::Episode,
                &["Drama"],
                0,
                100,
                Some("S01E01"),
            ),
            watched65(
                "Solo",
                MediaKind::Movie,
                &["Comedy", "Thriller"],
                0,
                50,
                None,
            ),
        ];
        // Labels deliberately diverge from the structured kind
        // ("series" on Episode signals): grouping keys on `kind`.
        for entry in history.iter_mut().filter(|entry| entry.title == "Dark") {
            entry.kind_label = "series".to_string();
        }
        let pool = vec![
            candidate("DramaPick", MediaKind::Movie, &["Drama"]),
            candidate(
                "ComedyThrillerPick",
                MediaKind::Movie,
                &["Comedy", "Thriller"],
            ),
        ];
        let recs = recommend(
            &history,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        // Counting episodes once, the two-genre Solo pick outranks the
        // single-genre Drama pick; counting thrice would flip this.
        // The score assertion is the grouping pin (category ranks
        // alone would order these the same either way).
        assert_eq!(titles(&recs), ["ComedyThrillerPick", "DramaPick"]);
        let comedy_score = recs
            .iter()
            .find(|r| r.item.title == "ComedyThrillerPick")
            .unwrap()
            .score;
        let drama_score = recs
            .iter()
            .find(|r| r.item.title == "DramaPick")
            .unwrap()
            .score;
        assert!(comedy_score > drama_score, "{recs:?}");
    }

    #[test]
    fn continue_your_series_row_holds_only_unwatched_pool_episodes() {
        let mut history = vec![
            watched65(
                "Dark",
                MediaKind::Episode,
                &["Drama"],
                0,
                200,
                Some("S01E02"),
            ),
            watched65(
                "Dark",
                MediaKind::Episode,
                &["Drama"],
                0,
                100,
                Some("S01E01"),
            ),
        ];
        // Labels deliberately diverge from the structured kind
        // ("series" on Episode signals): continue gates key on `kind`.
        for entry in &mut history {
            entry.kind_label = "series".to_string();
        }
        let next_ep = episode_candidate("Dark", "S01E03", &[], "3");
        let watched_ep = episode_candidate("Dark", "S01E02", &["Drama"], "2");
        let whole_series = candidate("Dark", MediaKind::Series, &["Drama"]);
        let other = candidate("Other Drama", MediaKind::Movie, &["Drama"]);
        let recs = recommend(
            &history,
            &[],
            &[],
            &[watched_ep, whole_series, other, next_ep],
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        let continue_recs: Vec<&Recommendation> = recs
            .iter()
            .filter(|r| r.category == RecommendationCategory::ContinueYourSeries)
            .collect();
        assert_eq!(continue_recs.len(), 1);
        assert_eq!(
            continue_recs[0].item.episode_label.as_deref(),
            Some("S01E03")
        );
        assert!(
            continue_recs[0].reason.contains("Dark"),
            "{}",
            continue_recs[0].reason
        );
        // The watched episode and the already-started series itself
        // never appear in any row: exactly one "Dark" rec (the
        // unwatched S01E03 episode) survives.
        assert_eq!(
            recs.iter().filter(|r| r.item.title == "Dark").count(),
            1,
            "{recs:?}"
        );
        assert!(recs
            .iter()
            .all(|r| r.item.episode_label.as_deref() != Some("S01E02")));
        // With no pool-resident unwatched episode, the row is absent.
        let pool = vec![candidate("Dark", MediaKind::Series, &["Drama"])];
        let recs = recommend(
            &history,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert!(recs
            .iter()
            .all(|r| r.category != RecommendationCategory::ContinueYourSeries));
    }

    #[test]
    fn episode_kind_with_series_label_continues_and_recency_matches() {
        let mut zebra = watched65(
            "Zebra",
            MediaKind::Episode,
            &["Drama"],
            0,
            300,
            Some("S01E02"),
        );
        zebra.kind_label = "series".to_string();
        let alpha = watched65(
            "Alpha",
            MediaKind::Episode,
            &["Drama"],
            0,
            100,
            Some("S01E02"),
        );
        // The recency gate keys on `kind` too, not the label.
        assert_eq!(
            continue_recency(
                &[zebra.clone()],
                &candidate("Zebra", MediaKind::Series, &[])
            ),
            300
        );
        let history = vec![alpha, zebra];
        let pool = vec![
            episode_candidate("Alpha", "S01E03", &[], "a3"),
            episode_candidate("Zebra", "S01E03", &[], "z3"),
        ];
        let recs = recommend(
            &history,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert!(recs
            .iter()
            .all(|r| r.category == RecommendationCategory::ContinueYourSeries));
        // Equal scores: Zebra's divergently-labelled episode history
        // still supplies the winning recency, despite sorting later
        // by title.
        assert_eq!(titles(&recs), ["Zebra", "Alpha"]);
    }

    #[test]
    fn series_kind_with_episode_label_neither_continues_nor_groups() {
        let mut series = watched65(
            "Dark",
            MediaKind::Series,
            &["Drama"],
            0,
            200,
            Some("S01E02"),
        );
        series.kind_label = "episode".to_string();
        assert_eq!(
            continue_recency(
                &[series.clone()],
                &candidate("Dark", MediaKind::Series, &[])
            ),
            0
        );
        // No Continue row (and the genre-less episode candidate is
        // otherwise dropped): a Series signal is not episode history.
        let recs = recommend(
            &[series.clone()],
            &[],
            &[],
            &[episode_candidate("Dark", "S01E03", &[], "3")],
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert!(recs.is_empty(), "{recs:?}");

        // Nor grouped: three such signals each weigh into the
        // profile, so the Drama pick outscores the two-genre Solo
        // pick; grouped once per series it would not.
        let mut history: Vec<WatchedSignal> = (0..3).map(|_| series.clone()).collect();
        history.push(watched65(
            "Solo",
            MediaKind::Movie,
            &["Comedy", "Thriller"],
            0,
            50,
            None,
        ));
        let pool = vec![
            candidate("DramaPick", MediaKind::Movie, &["Drama"]),
            candidate(
                "ComedyThrillerPick",
                MediaKind::Movie,
                &["Comedy", "Thriller"],
            ),
        ];
        let recs = recommend(
            &history,
            &[],
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        let drama_score = recs
            .iter()
            .find(|r| r.item.title == "DramaPick")
            .unwrap()
            .score;
        let comedy_score = recs
            .iter()
            .find(|r| r.item.title == "ComedyThrillerPick")
            .unwrap()
            .score;
        assert!(drama_score > comedy_score, "{recs:?}");
    }

    #[test]
    fn liked_title_anchors_similar_to_your_favorites_and_is_itself_excluded() {
        let ratings = vec![rating65("Fav Drama", &["Drama"], RatingValue::Like)];
        let fav_itself = candidate("Fav Drama", MediaKind::Movie, &["Drama"]);
        let pick = candidate("Drama Pick", MediaKind::Movie, &["Drama"]);
        let comedy = candidate("Comedy Pick", MediaKind::Movie, &["Comedy"]);
        let recs = recommend(
            &[],
            &[],
            &ratings,
            &[fav_itself, pick, comedy],
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(titles(&recs), ["Drama Pick"]);
        assert_eq!(
            recs[0].category,
            RecommendationCategory::SimilarToYourFavorites
        );
        assert_eq!(recs[0].reason, "Because you liked Fav Drama");
        assert_eq!(recs[0].category.heading(), "Similar to your favorites");
    }

    #[test]
    fn disliked_title_is_always_excluded_by_title_and_tmdb() {
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
        // Genre lists stay empty here so only the title rule (not
        // disliked-genre zeroing, tested separately) can exclude.
        let disliked_title = rating65("Blocked By Title", &[], RatingValue::Dislike);
        let mut by_tmdb = rating65("Renamed Dislike", &[], RatingValue::Dislike);
        by_tmdb.tmdb_id = Some("77".to_string());
        let mut tmdb_candidate = candidate("Totally Different", MediaKind::Movie, &["Drama"]);
        tmdb_candidate.external_ids = ExternalIds {
            tmdb: Some("77".to_string()),
            ..ExternalIds::default()
        };
        let pool = vec![
            candidate("Blocked By Title", MediaKind::Movie, &["Drama"]),
            tmdb_candidate,
            candidate("Keeper Drama", MediaKind::Movie, &["Drama"]),
        ];
        let ratings = vec![disliked_title, by_tmdb];
        let recs = recommend(
            &history,
            &[],
            &ratings,
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(titles(&recs), ["Keeper Drama"]);
    }

    #[test]
    fn disliked_genre_contributes_zero_so_only_overlap_candidates_drop() {
        let history = vec![
            watched("Drama Anchor", MediaKind::Movie, &["Drama"]),
            watched("Comedy Anchor", MediaKind::Movie, &["Comedy"]),
        ];
        // The disliked title's Comedy genre zeroes Comedy evidence;
        // it does not poison the Drama evidence on the same candidate.
        let ratings = vec![rating65(
            "Disliked Comedy",
            &["Comedy"],
            RatingValue::Dislike,
        )];
        let pool = vec![
            candidate("ComedyOnly", MediaKind::Movie, &["Comedy"]),
            candidate("DramaComedy", MediaKind::Movie, &["Drama", "Comedy"]),
            candidate("DramaOnly", MediaKind::Movie, &["Drama"]),
        ];
        let recs = recommend(
            &history,
            &[],
            &ratings,
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        let names = titles(&recs);
        assert!(!names.contains(&"ComedyOnly"), "{names:?}");
        assert!(names.contains(&"DramaComedy"), "{names:?}");
        assert!(names.contains(&"DramaOnly"), "{names:?}");
        let crossover = recs.iter().find(|r| r.item.title == "DramaComedy").unwrap();
        assert_eq!(crossover.reason, "Because you watched Drama Anchor");
    }

    #[test]
    fn watchlist_exclusion_by_tmdb_even_when_id_and_title_differ() {
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
        let saved = WatchlistSignal {
            id: "saved-local-id".to_string(),
            title: "Display Name Unrelated".to_string(),
            tmdb_id: Some("42".to_string()),
            genres: genre_vec(&["Drama"]),
            episode_label: None,
        };
        let mut dup = candidate("Renamed Release", MediaKind::Movie, &["Drama"]);
        dup.external_ids = ExternalIds {
            tmdb: Some("42".to_string()),
            ..ExternalIds::default()
        };
        let keeper = candidate("Keeper", MediaKind::Movie, &["Drama"]);
        let recs = recommend(
            &history,
            &[saved],
            &[],
            &[dup, keeper],
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(titles(&recs), ["Keeper"]);
    }

    #[test]
    fn watchlist_anchored_reason_names_the_saved_title() {
        let watchlist = vec![WatchlistSignal {
            id: "w1".to_string(),
            title: "Saved Drama".to_string(),
            tmdb_id: None,
            genres: genre_vec(&["Drama"]),
            episode_label: None,
        }];
        let pool = vec![candidate("Drama Pick", MediaKind::Movie, &["Drama"])];
        let recs = recommend(
            &[],
            &watchlist,
            &[],
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(titles(&recs), ["Drama Pick"]);
        assert_eq!(recs[0].category, RecommendationCategory::RecommendedForYou);
        assert_eq!(recs[0].reason, "Because you saved Saved Drama");
    }

    #[test]
    fn determinism_holds_with_all_new_signals() {
        let history = vec![
            watched65(
                "Dark",
                MediaKind::Episode,
                &["Drama", "Sci-Fi"],
                3,
                300,
                Some("S01E02"),
            ),
            watched65(
                "Dark",
                MediaKind::Episode,
                &["Drama", "Sci-Fi"],
                2,
                200,
                Some("S01E01"),
            ),
            watched65("Anchor", MediaKind::Movie, &["Drama"], 2, 100, None),
        ];
        let watchlist = vec![WatchlistSignal {
            id: "w1".to_string(),
            title: "Saved Comedy".to_string(),
            tmdb_id: None,
            genres: genre_vec(&["Comedy"]),
            episode_label: None,
        }];
        let ratings = vec![
            rating65("Fav Thriller", &["Thriller"], RatingValue::Like),
            rating65("Hated Horror", &["Horror"], RatingValue::Dislike),
        ];
        let pool = vec![
            episode_candidate("Dark", "S01E03", &["Drama"], "next"),
            candidate("Drama Pick", MediaKind::Movie, &["Drama"]),
            candidate("Thriller Pick", MediaKind::Movie, &["Thriller"]),
            candidate("Comedy Pick", MediaKind::Movie, &["Comedy"]),
            candidate("Horror Pick", MediaKind::Movie, &["Horror"]),
        ];
        let first = recommend(
            &history,
            &watchlist,
            &ratings,
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        let second = recommend(
            &history,
            &watchlist,
            &ratings,
            &pool,
            &[],
            &VisibilityPolicy::new(Visibility::Allow),
        );
        assert_eq!(first, second);
        assert!(!titles(&first).contains(&"Horror Pick"));
        // Row order: Continue first, then the established categories.
        assert_eq!(
            first[0].category,
            RecommendationCategory::ContinueYourSeries
        );
    }

    #[test]
    fn rating_item_signal_carries_tmdb_genres_and_value() {
        let item = RatingItem {
            id: "tmdb-movie-42".to_string(),
            title: "Fav".to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: Some(2001),
            play_target: Some("Fav".to_string()),
            tmdb_id: Some("42".to_string()),
            genres: vec!["Drama".to_string()],
            episode_label: None,
            value: RatingValue::Like,
        };
        let signal = RatingSignal::from_rating_item(&item);
        assert_eq!(signal.tmdb_id.as_deref(), Some("42"));
        assert_eq!(signal.genres, ["Drama"]);
        assert_eq!(signal.value, RatingValue::Like);
    }

    #[test]
    fn history_item_signal_carries_play_count_recency_and_episode() {
        let item = HistoryItem {
            title: "Dark".to_string(),
            kind_label: "episode".to_string(),
            kind: MediaKind::Episode,
            episode_label: Some("S01E02".to_string()),
            position_secs: Some(12),
            played_at: 777,
            tmdb_id: Some("1399".to_string()),
            genres: vec!["Drama".to_string()],
            duration_secs: None,
            completed: Some(true),
            watched_secs: 100,
            play_count: 4,
        };
        let signal = WatchedSignal::from_history_item(&item);
        assert_eq!(signal.kind, item.kind);
        assert_eq!(signal.play_count, 4);
        assert_eq!(signal.played_at, 777);
        assert_eq!(signal.episode_label.as_deref(), Some("S01E02"));
    }
}
