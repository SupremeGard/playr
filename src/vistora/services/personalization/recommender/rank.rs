use std::collections::{HashMap, HashSet};

use super::super::super::ratings_service::RatingValue;
use super::super::super::visibility_service::VisibilityPolicy;
use super::super::super::{MediaKind, MediaRef};
use super::ids::media_tmdb_id;
use super::signals::{
    RatingSignal, Recommendation, RecommendationCategory, WatchedSignal, WatchlistSignal,
};

/// Maximum recommendations kept per category.
pub(crate) const MAX_PER_CATEGORY: usize = 10;

/// Same-kind-family bonus added to a candidate's score.
const SAME_KIND_BONUS: i64 = 3;

/// Flat score base for Continue-Your-Series picks (their evidence is
/// series affinity, so they rank on it plus any genre overlap).
const CONTINUE_BONUS: i64 = 50;

/// Rewatch weight cap: `play_count` above this weighs the same.
const MAX_SIGNAL_WEIGHT: u32 = 3;

/// Recommend from watched, watchlist, and rating signals over
/// candidate pools. Pure and deterministic: same inputs, same
/// output, always. `policy` is mandatory (see module docs): every
/// candidate failing it is dropped before scoring, however strong
/// its genre overlap. `popular` flags the subset of candidates from
/// the popular pool (for `PopularInYourGenres`); it need not be
/// disjoint from `candidates`. Each candidate flows through the
/// five scoring stages (`candidate_pool`, `score_watched`,
/// `score_watchlist`, `score_ratings`, `merge_categories`).
/// Inputs for [`recommend`], bundled so the recommender entry point
/// stays within the argument budget: signal slices, candidate pools,
/// and the mandatory visibility policy.
pub(crate) struct RecommendationInputs<'a> {
    /// Watched-title signals.
    pub(crate) history: &'a [WatchedSignal],
    /// Watchlist signals.
    pub(crate) watchlist: &'a [WatchlistSignal],
    /// Rating signals.
    pub(crate) ratings: &'a [RatingSignal],
    /// Candidate refs to rank.
    pub(crate) candidates: &'a [MediaRef],
    /// Subset of candidates from the popular pool.
    pub(crate) popular: &'a [MediaRef],
    /// Mandatory visibility policy (moderation fail-closed).
    pub(crate) policy: VisibilityPolicy,
}

#[must_use]
pub(crate) fn recommend(inputs: RecommendationInputs<'_>) -> Vec<Recommendation> {
    let RecommendationInputs {
        history,
        watchlist,
        ratings,
        candidates,
        popular,
        policy,
    } = inputs;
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
    let ctx = ScoringContext::new(history, watchlist, liked, popular, &disliked_genres);
    let pool = candidate_pool(candidates, policy, &disliked, &disliked_genres);
    let scored: Vec<(Recommendation, u64)> = pool
        .iter()
        .filter_map(|prepared| {
            let scores = CandidateScores {
                watched: score_watched(&ctx, prepared),
                watchlist: score_watchlist(&ctx, prepared),
                ratings: score_ratings(&ctx, prepared),
            };
            merge_categories(prepared, &scores, &ctx)
        })
        .collect();
    rank_and_cap(scored)
}

/// Shared scoring state for one [`recommend`] call: the effective
/// (series-grouped) history, per-family genre key sets, and the
/// profile's top genre. Built once per call so every scoring stage
/// reads the same snapshot.
struct ScoringContext<'a> {
    history: &'a [WatchedSignal],
    watchlist: &'a [WatchlistSignal],
    liked: Vec<&'a RatingSignal>,
    effective_history: Vec<EffectiveSignal>,
    watchlist_keys: Vec<HashSet<String>>,
    liked_keys: Vec<HashSet<String>>,
    popular_keys: HashSet<String>,
    top_profile_genre: Option<(String, String)>,
}

impl<'a> ScoringContext<'a> {
    fn new(
        history: &'a [WatchedSignal],
        watchlist: &'a [WatchlistSignal],
        liked: Vec<&'a RatingSignal>,
        popular: &[MediaRef],
        disliked_genres: &HashSet<String>,
    ) -> Self {
        let effective_history = effective_history_signals(history);
        let top_profile_genre = {
            let mut signals: Vec<(&Vec<String>, usize)> = effective_history
                .iter()
                .map(|entry| (&entry.genres, entry.weight))
                .collect();
            signals.extend(watchlist.iter().map(|signal| (&signal.genres, 1)));
            signals.extend(liked.iter().map(|signal| (&signal.genres, 1)));
            top_genre(signals.into_iter(), disliked_genres)
        };
        Self {
            history,
            watchlist,
            liked_keys: liked.iter().map(|s| genre_keys(&s.genres)).collect(),
            liked,
            watchlist_keys: watchlist.iter().map(|s| genre_keys(&s.genres)).collect(),
            popular_keys: popular.iter().flat_map(candidate_keys).collect(),
            effective_history,
            top_profile_genre,
        }
    }
}

/// One candidate that survived `candidate_pool`, with its identity
/// keys and effective (dislike-free) genres.
struct PreparedCandidate<'a> {
    media: &'a MediaRef,
    media_tmdb: Option<String>,
    keys: Vec<String>,
    candidate_genres: HashSet<String>,
}

/// The watched-history contribution to one candidate's score.
struct WatchedScore<'a> {
    weighted: usize,
    unweighted: usize,
    anchor: Option<(usize, &'a str)>,
    same_kind: bool,
    recency: u64,
}

/// One signal family's contribution: its total genre overlap and its
/// best single anchor (watchlist/liked weigh 1 per shared genre).
struct AnchorScore<'a> {
    overlap: usize,
    anchor: Option<(usize, &'a str)>,
}

/// The three scoring stages' contributions for one candidate, before
/// `merge_categories` combines them.
struct CandidateScores<'a> {
    watched: WatchedScore<'a>,
    watchlist: AnchorScore<'a>,
    ratings: AnchorScore<'a>,
}

/// Stage 1: the candidate pool. Applies the visibility policy,
/// pool dedup, and disliked-title exclusion, and computes each
/// survivor's effective genres (its genres minus every disliked
/// genre). A disliked candidate's keys are still marked seen, as
/// before, so a later duplicate of it stays deduped.
fn candidate_pool<'a>(
    candidates: &'a [MediaRef],
    policy: VisibilityPolicy,
    disliked: &[&RatingSignal],
    disliked_genres: &HashSet<String>,
) -> Vec<PreparedCandidate<'a>> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut pool: Vec<PreparedCandidate<'a>> = Vec::new();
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
        if is_disliked_title(media, media_tmdb.as_deref(), disliked) {
            continue;
        }
        // Disliked genres contribute zero (module docs).
        let candidate_genres: HashSet<String> = genre_keys(&media.genres)
            .into_iter()
            .filter(|genre| !disliked_genres.contains(genre))
            .collect();
        pool.push(PreparedCandidate {
            media,
            media_tmdb,
            keys,
            candidate_genres,
        });
    }
    pool
}

/// Stage 2: watched-history scoring for one prepared candidate —
/// rewatch-weighted and unweighted overlap, the best history anchor,
/// the same-kind-family flag, and the recency tie-break stamp.
fn score_watched<'c>(
    ctx: &'c ScoringContext<'_>,
    prepared: &PreparedCandidate<'_>,
) -> WatchedScore<'c> {
    let candidate_family = kind_family(prepared.media.kind);
    let same_kind = candidate_family.is_some()
        && ctx
            .effective_history
            .iter()
            .any(|entry| entry.family == candidate_family);
    WatchedScore {
        weighted: ctx
            .effective_history
            .iter()
            .map(|entry| {
                entry.weight
                    * entry
                        .genre_set
                        .intersection(&prepared.candidate_genres)
                        .count()
            })
            .sum(),
        unweighted: ctx
            .effective_history
            .iter()
            .map(|entry| {
                entry
                    .genre_set
                    .intersection(&prepared.candidate_genres)
                    .count()
            })
            .sum(),
        anchor: best_anchor(&ctx.effective_history, &prepared.candidate_genres),
        same_kind,
        recency: candidate_recency(&ctx.effective_history, &prepared.candidate_genres),
    }
}

/// Stage 3: watchlist scoring for one prepared candidate — total
/// overlap at weight 1 plus the best saved-title anchor.
fn score_watchlist<'c>(
    ctx: &'c ScoringContext<'_>,
    prepared: &PreparedCandidate<'_>,
) -> AnchorScore<'c> {
    AnchorScore {
        overlap: overlap_sum(&ctx.watchlist_keys, &prepared.candidate_genres),
        anchor: best_signal_anchor(
            ctx.watchlist.iter().map(|signal| signal.title.as_str()),
            &ctx.watchlist_keys,
            &prepared.candidate_genres,
        ),
    }
}

/// Stage 4: ratings scoring for one prepared candidate — liked-title
/// overlap at weight 1 plus the best liked-title anchor. (Disliked
/// titles/genres were already applied by `candidate_pool`.)
fn score_ratings<'c>(
    ctx: &'c ScoringContext<'_>,
    prepared: &PreparedCandidate<'_>,
) -> AnchorScore<'c> {
    AnchorScore {
        overlap: overlap_sum(&ctx.liked_keys, &prepared.candidate_genres),
        anchor: best_signal_anchor(
            ctx.liked.iter().map(|signal| signal.title.as_str()),
            &ctx.liked_keys,
            &prepared.candidate_genres,
        ),
    }
}

/// The ranking score shared by both merge branches: `base` (the flat
/// Continue-Your-Series bonus, or 0) plus the weighted genre overlap
/// and the single-anchor overlap, plus the same-kind bonus.
#[expect(
    clippy::cast_possible_wrap,
    reason = "weighted and anchor_overlap are genre-overlap counts over the in-memory history/watchlist/liked signals (per-signal weight capped, intersections bounded by the candidate genre set), far below i64::MAX; the cast only widens usize counts into the i64 score"
)]
const fn ranking_score(weighted: usize, anchor_overlap: usize, same_kind: bool, base: i64) -> i64 {
    base + (weighted as i64) * 10
        + (anchor_overlap as i64) * 5
        + if same_kind { SAME_KIND_BONUS } else { 0 }
}

/// Stage 5: merge one candidate's three stage scores into its ranked
/// recommendation (or `None` when it is excluded or scores zero).
/// Continue-Your-Series episodes are resolved first, before the
/// title exclusions and the zero-overlap drop, exactly as the
/// pre-split pipeline did; every other candidate is scored as
/// `weighted * 10 + anchor_overlap * 5 + same_kind_bonus` and
/// assigned its category by [`categorize`].
fn merge_categories(
    prepared: &PreparedCandidate<'_>,
    scores: &CandidateScores<'_>,
    ctx: &ScoringContext<'_>,
) -> Option<(Recommendation, u64)> {
    let media = prepared.media;
    let weighted = scores.watched.weighted + scores.watchlist.overlap + scores.ratings.overlap;
    let anchor_overlap = scores.watched.anchor.map_or(0, |(overlap, _)| overlap);
    if let Some(coords) = candidate_episode_coords(media)
        && is_continue_episode(ctx.history, media, coords)
        && !watchlist_blocks_continue(media, prepared.media_tmdb.as_deref(), coords, ctx.watchlist)
    {
        let score = ranking_score(
            weighted,
            anchor_overlap,
            scores.watched.same_kind,
            CONTINUE_BONUS,
        );
        return Some((
            Recommendation {
                item: media.clone(),
                reason: format!("Continue watching {}", media.title),
                category: RecommendationCategory::ContinueYourSeries,
                score,
            },
            continue_recency(ctx.history, media),
        ));
    }
    if is_excluded(
        media,
        prepared.media_tmdb.as_deref(),
        ctx.history,
        ctx.watchlist,
        &ctx.liked,
    ) {
        return None;
    }
    if prepared.candidate_genres.is_empty() || weighted == 0 {
        return None;
    }
    let unweighted = scores.watched.unweighted + scores.watchlist.overlap + scores.ratings.overlap;
    let score = ranking_score(weighted, anchor_overlap, scores.watched.same_kind, 0);
    let in_popular = prepared
        .keys
        .iter()
        .any(|key| ctx.popular_keys.contains(key));
    let shares_top_genre = ctx
        .top_profile_genre
        .as_ref()
        .is_some_and(|(key, _)| prepared.candidate_genres.contains(key));
    let popular_top_display = if in_popular && shares_top_genre {
        ctx.top_profile_genre
            .as_ref()
            .map(|(_, display)| display.clone())
    } else {
        None
    };
    let shared_genre = top_shared_genre(
        &ctx.effective_history,
        ctx.watchlist,
        &ctx.liked,
        &prepared.candidate_genres,
    );
    let (category, reason) = categorize(CategorizeInputs {
        anchor: scores.watched.anchor,
        liked_anchor: scores.ratings.anchor,
        watchlist_anchor: scores.watchlist.anchor,
        unweighted_total: unweighted,
        popular_top_display,
        shared_genre,
    });
    Some((
        Recommendation {
            item: media.clone(),
            reason,
            category,
            score,
        },
        scores.watched.recency,
    ))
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
        let family = kind_family(signal.kind);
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

/// Inputs for [`categorize`], bundled so the category selector stays
/// within the argument budget.
struct CategorizeInputs<'a> {
    anchor: Option<(usize, &'a str)>,
    liked_anchor: Option<(usize, &'a str)>,
    watchlist_anchor: Option<(usize, &'a str)>,
    unweighted_total: usize,
    popular_top_display: Option<String>,
    shared_genre: Option<String>,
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
fn categorize(inputs: CategorizeInputs<'_>) -> (RecommendationCategory, String) {
    let CategorizeInputs {
        anchor,
        liked_anchor,
        watchlist_anchor,
        unweighted_total,
        popular_top_display,
        shared_genre,
    } = inputs;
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
            if anchor.is_none()
                && let Some((_, title)) = watchlist_anchor
            {
                return (
                    RecommendationCategory::RecommendedForYou,
                    format!("Because you saved {title}"),
                );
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

/// Kind family for the same-kind bonus: `Some(true)` movie-ish,
/// `Some(false)` series-ish, `None` unknown (no bonus either way).
/// Structured kinds only: a `Generic`/`LocalAudio` signal or
/// candidate has no family and earns no bonus.
const fn kind_family(kind: MediaKind) -> Option<bool> {
    match kind {
        MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef => Some(true),
        MediaKind::Series | MediaKind::Season | MediaKind::Episode => Some(false),
        MediaKind::LocalAudio | MediaKind::Generic => None,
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
            kind_family(media.kind)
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
    use super::super::super::super::ratings_service::RatingValue;
    use super::super::super::super::visibility_service::{Visibility, VisibilityPolicy};
    use super::super::super::super::{ExternalIds, MediaKind, MediaRef};
    use super::super::signals::Recommendation;
    use super::*;

    fn genre_vec(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    fn watched(title: &str, kind: MediaKind, genres: &[&str]) -> WatchedSignal {
        WatchedSignal {
            title: title.to_string(),
            tmdb_id: None,
            genres: genre_vec(genres),
            kind,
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
            kind: MediaKind::Movie,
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
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &[signal],
            watchlist: &[],
            ratings: &[],
            candidates: &[dup, other],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        assert_eq!(titles(&recs), ["Other Drama"]);
    }

    #[test]
    fn exclusion_by_normalized_title_when_no_tmdb_id() {
        let history = vec![watched("Sintel", MediaKind::Movie, &["Drama"])];
        let dup = candidate("sintel!", MediaKind::Movie, &["Drama"]);
        let other = candidate("Other Drama", MediaKind::Movie, &["Drama"]);
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &[dup, other],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &watchlist,
            ratings: &[],
            candidates: &[saved_by_id, saved_by_title, keeper],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        assert_eq!(titles(&recs), ["Keeper"]);
    }

    #[test]
    fn duplicates_within_the_pool_appear_once() {
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
        let first = candidate("Same Film", MediaKind::Movie, &["Drama"]);
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &[first.clone(), first],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &popular_pool,
            popular: &[popular_pick],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
            recommend(RecommendationInputs {
                history: &[],
                watchlist: &[],
                ratings: &[],
                candidates: &pool,
                popular: &[],
                policy: VisibilityPolicy::new(Visibility::Allow)
            })
            .len(),
            0
        );
        // History without any genre evidence is equally honest: empty.
        let bare = vec![watched("Bare Anchor", MediaKind::Movie, &[])];
        assert_eq!(
            recommend(RecommendationInputs {
                history: &bare,
                watchlist: &[],
                ratings: &[],
                candidates: &pool,
                popular: &[],
                policy: VisibilityPolicy::new(Visibility::Allow)
            })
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
        let recs = recommend(RecommendationInputs {
            history: &[],
            watchlist: &watchlist,
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let first = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        let second = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        assert_eq!(first, second);
        assert_eq!(titles(&first), ["Alpha Drama", "Zulu Drama"]);
        assert_eq!(first[0].score, first[1].score);
    }

    #[test]
    fn same_kind_family_scores_above_other_kind_at_equal_genres() {
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
        let movie = candidate("Movie Drama", MediaKind::Movie, &["Drama"]);
        let series = candidate("Series Drama", MediaKind::Series, &["Drama"]);
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &[series, movie],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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

        // A Generic-kind signal has no family: no same-kind bonus
        // against either a Movie or a Series candidate (the label
        // fallback for Generic signals is gone; real producers set
        // the structured kind on every signal).
        let generic = watched("Generic Anchor", MediaKind::Generic, &["Drama"]);
        let recs = recommend(RecommendationInputs {
            history: &[generic],
            watchlist: &[],
            ratings: &[],
            candidates: &[
                candidate("Series Drama", MediaKind::Series, &["Drama"]),
                candidate("Movie Drama", MediaKind::Movie, &["Drama"]),
            ],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
            0,
            "generic signal earns no same-kind bonus: {recs:?}"
        );
    }

    #[test]
    fn generic_signal_earns_no_same_kind_bonus_against_series_either() {
        let generic = watched("Generic Anchor", MediaKind::Generic, &["Drama"]);
        let recs = recommend(RecommendationInputs {
            history: &[generic],
            watchlist: &[],
            ratings: &[],
            candidates: &[
                candidate("Movie Drama", MediaKind::Movie, &["Drama"]),
                candidate("Series Drama", MediaKind::Series, &["Drama"]),
            ],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        assert_eq!(series_score - movie_score, 0, "generic signal: {recs:?}");
    }

    #[test]
    fn generic_candidate_earns_no_same_kind_bonus() {
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
        // Candidate-side `kind_family` is structured-only: a Generic
        // candidate has no family, so it earns no same-kind bonus
        // even at equal genre overlap.
        let generic = candidate("Generic Drama", MediaKind::Generic, &["Drama"]);
        assert_eq!(generic.kind, MediaKind::Generic);
        let series = candidate("Series Drama", MediaKind::Series, &["Drama"]);
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &[series, generic],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &[blocked, allowed],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Enforce),
        });
        assert_eq!(titles(&recs), ["Allowed Drama"]);
        // A pool whose only candidate is denylisted yields the
        // honest empty result under a no-override policy.
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &[candidate(
                "Hot.Porn.Stars.XXX.2023",
                MediaKind::Movie,
                &["Drama"],
            )],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Enforce),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &legacy,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        assert_eq!(titles(&recs), ["ComedyPick", "DramaPick"]);
        assert_eq!(recs[0].score, recs[1].score);

        // Rewatching the Drama anchor (play_count capped at weight 3)
        // measurably moves the Drama pick above the Comedy pick.
        let rewatched = vec![
            watched65("Drama Anchor", MediaKind::Movie, &["Drama"], 9, 0, None),
            watched65("Comedy Anchor", MediaKind::Movie, &["Comedy"], 1, 0, None),
        ];
        let recs = recommend(RecommendationInputs {
            history: &rewatched,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        assert_eq!(recs[0].score, recs[1].score);
        assert_eq!(titles(&recs), ["Zebra Comedy", "Aardvark Drama"]);
    }

    #[test]
    fn episode_history_counts_once_per_series_for_the_genre_profile() {
        let history = vec![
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
        let pool = vec![
            candidate("DramaPick", MediaKind::Movie, &["Drama"]),
            candidate(
                "ComedyThrillerPick",
                MediaKind::Movie,
                &["Comedy", "Thriller"],
            ),
        ];
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let history = vec![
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
        let next_ep = episode_candidate("Dark", "S01E03", &[], "3");
        let watched_ep = episode_candidate("Dark", "S01E02", &["Drama"], "2");
        let whole_series = candidate("Dark", MediaKind::Series, &["Drama"]);
        let other = candidate("Other Drama", MediaKind::Movie, &["Drama"]);
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &[watched_ep, whole_series, other, next_ep],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        assert!(
            recs.iter()
                .all(|r| r.item.episode_label.as_deref() != Some("S01E02"))
        );
        // With no pool-resident unwatched episode, the row is absent.
        let pool = vec![candidate("Dark", MediaKind::Series, &["Drama"])];
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        assert!(
            recs.iter()
                .all(|r| r.category != RecommendationCategory::ContinueYourSeries)
        );
    }

    #[test]
    fn episode_kind_continues_and_recency_matches() {
        let zebra = watched65(
            "Zebra",
            MediaKind::Episode,
            &["Drama"],
            0,
            300,
            Some("S01E02"),
        );
        let alpha = watched65(
            "Alpha",
            MediaKind::Episode,
            &["Drama"],
            0,
            100,
            Some("S01E02"),
        );
        // The recency gate keys on `kind`.
        assert_eq!(
            continue_recency(
                std::slice::from_ref(&zebra),
                &candidate("Zebra", MediaKind::Series, &[])
            ),
            300
        );
        let history = vec![alpha, zebra];
        let pool = vec![
            episode_candidate("Alpha", "S01E03", &[], "a3"),
            episode_candidate("Zebra", "S01E03", &[], "z3"),
        ];
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        assert!(
            recs.iter()
                .all(|r| r.category == RecommendationCategory::ContinueYourSeries)
        );
        // Equal scores: Zebra's episode history still supplies the
        // winning recency, despite sorting later by title.
        assert_eq!(titles(&recs), ["Zebra", "Alpha"]);
    }

    #[test]
    fn series_kind_neither_continues_nor_groups() {
        let series = watched65(
            "Dark",
            MediaKind::Series,
            &["Drama"],
            0,
            200,
            Some("S01E02"),
        );
        assert_eq!(
            continue_recency(
                std::slice::from_ref(&series),
                &candidate("Dark", MediaKind::Series, &[])
            ),
            0
        );
        // No Continue row (and the genre-less episode candidate is
        // otherwise dropped): a Series signal is not episode history.
        let recs = recommend(RecommendationInputs {
            history: std::slice::from_ref(&series),
            watchlist: &[],
            ratings: &[],
            candidates: &[episode_candidate("Dark", "S01E03", &[], "3")],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &[],
            watchlist: &[],
            ratings: &ratings,
            candidates: &[fav_itself, pick, comedy],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &ratings,
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[],
            ratings: &ratings,
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &history,
            watchlist: &[saved],
            ratings: &[],
            candidates: &[dup, keeper],
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let recs = recommend(RecommendationInputs {
            history: &[],
            watchlist: &watchlist,
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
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
        let first = recommend(RecommendationInputs {
            history: &history,
            watchlist: &watchlist,
            ratings: &ratings,
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        let second = recommend(RecommendationInputs {
            history: &history,
            watchlist: &watchlist,
            ratings: &ratings,
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        assert_eq!(first, second);
        assert!(!titles(&first).contains(&"Horror Pick"));
        // Row order: Continue first, then the established categories.
        assert_eq!(
            first[0].category,
            RecommendationCategory::ContinueYourSeries
        );
    }

    #[test]
    fn candidate_pool_drops_policy_blocked_disliked_and_duplicate_candidates() {
        let disliked_signal = rating65("Disliked Drama", &["Drama"], RatingValue::Dislike);
        let disliked: Vec<&RatingSignal> = vec![&disliked_signal];
        let disliked_genres = genre_keys(&disliked_signal.genres);
        let blocked = candidate("Hot.Porn.Stars.XXX.2023", MediaKind::Movie, &["Drama"]);
        let dup = candidate("Keeper", MediaKind::Movie, &["Drama", "Comedy"]);
        let other = candidate("Disliked Drama", MediaKind::Movie, &["Drama"]);
        let candidates = [blocked, dup.clone(), dup, other];
        let pool = candidate_pool(
            &candidates,
            VisibilityPolicy::new(Visibility::Enforce),
            &disliked,
            &disliked_genres,
        );
        assert_eq!(pool.len(), 1, "only the keeper survives");
        assert_eq!(pool[0].media.title, "Keeper");
        // Disliked genres are removed from the effective genres.
        assert!(!pool[0].candidate_genres.contains("drama"));
        assert!(pool[0].candidate_genres.contains("comedy"));
    }

    #[test]
    fn score_watched_weights_anchor_and_same_kind() {
        let history = vec![watched65(
            "Anchor",
            MediaKind::Movie,
            &["Drama", "Thriller"],
            2,
            50,
            None,
        )];
        let prepared_pool = {
            let cand = candidate("Pick", MediaKind::Movie, &["Drama", "Thriller"]);
            candidate_pool(
                std::slice::from_ref(&cand),
                VisibilityPolicy::new(Visibility::Allow),
                &[],
                &HashSet::new(),
            )
            .pop()
            .expect("prepared")
            .media
            .clone()
        };
        let cand = prepared_pool;
        let pool = candidate_pool(
            std::slice::from_ref(&cand),
            VisibilityPolicy::new(Visibility::Allow),
            &[],
            &HashSet::new(),
        );
        let ctx = ScoringContext::new(&history, &[], Vec::new(), &[], &HashSet::new());
        let score = score_watched(&ctx, &pool[0]);
        assert_eq!(score.weighted, 4, "weight 2 x 2 shared genres");
        assert_eq!(score.unweighted, 2);
        assert_eq!(score.anchor, Some((2, "Anchor")));
        assert!(score.same_kind);
        assert_eq!(score.recency, 50);
    }

    #[test]
    fn score_watchlist_and_score_ratings_count_overlap_and_anchor() {
        let watchlist = vec![WatchlistSignal {
            id: "w1".to_string(),
            title: "Saved Drama".to_string(),
            tmdb_id: None,
            genres: genre_vec(&["Drama"]),
            episode_label: None,
        }];
        let liked_signal = rating65("Liked Drama", &["Drama", "Thriller"], RatingValue::Like);
        let liked = vec![&liked_signal];
        let cand = candidate("Pick", MediaKind::Movie, &["Drama", "Thriller"]);
        let pool = candidate_pool(
            std::slice::from_ref(&cand),
            VisibilityPolicy::new(Visibility::Allow),
            &[],
            &HashSet::new(),
        );
        let ctx = ScoringContext::new(&[], &watchlist, liked, &[], &HashSet::new());
        let watchlist_score = score_watchlist(&ctx, &pool[0]);
        assert_eq!(watchlist_score.overlap, 1);
        assert_eq!(watchlist_score.anchor, Some((1, "Saved Drama")));
        let ratings_score = score_ratings(&ctx, &pool[0]);
        assert_eq!(ratings_score.overlap, 2);
        assert_eq!(ratings_score.anchor, Some((2, "Liked Drama")));
    }

    #[test]
    fn merge_categories_continue_episode_precedes_exclusion() {
        let history = vec![watched65(
            "Some Series",
            MediaKind::Episode,
            &["Drama"],
            0,
            10,
            Some("S01E01"),
        )];
        let cand = episode_candidate("Some Series", "S01E02", &["Comedy"], "next");
        let pool = candidate_pool(
            std::slice::from_ref(&cand),
            VisibilityPolicy::new(Visibility::Allow),
            &[],
            &HashSet::new(),
        );
        let ctx = ScoringContext::new(&history, &[], Vec::new(), &[], &HashSet::new());
        let scores = CandidateScores {
            watched: score_watched(&ctx, &pool[0]),
            watchlist: score_watchlist(&ctx, &pool[0]),
            ratings: score_ratings(&ctx, &pool[0]),
        };
        let merged = merge_categories(&pool[0], &scores, &ctx).expect("continue pick");
        assert_eq!(
            merged.0.category,
            RecommendationCategory::ContinueYourSeries
        );
        assert_eq!(merged.0.reason, "Continue watching Some Series");
        assert!(merged.0.score >= 50, "continue bonus: {}", merged.0.score);
        assert_eq!(merged.1, 10);
    }

    #[test]
    fn merge_categories_drops_zero_overlap_candidate() {
        let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
        let cand = candidate("Comedy Pick", MediaKind::Movie, &["Comedy"]);
        let pool = candidate_pool(
            std::slice::from_ref(&cand),
            VisibilityPolicy::new(Visibility::Allow),
            &[],
            &HashSet::new(),
        );
        let ctx = ScoringContext::new(&history, &[], Vec::new(), &[], &HashSet::new());
        let scores = CandidateScores {
            watched: score_watched(&ctx, &pool[0]),
            watchlist: score_watchlist(&ctx, &pool[0]),
            ratings: score_ratings(&ctx, &pool[0]),
        };
        assert!(merge_categories(&pool[0], &scores, &ctx).is_none());
    }
}
