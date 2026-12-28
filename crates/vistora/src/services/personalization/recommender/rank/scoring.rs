use std::collections::HashSet;

use super::super::super::super::MediaRef;
use super::super::super::super::ratings_service::RatingValue;
use super::super::super::super::visibility_service::VisibilityPolicy;
use super::super::ids::media_tmdb_id;
use super::super::signals::{
    RatingSignal, Recommendation, RecommendationCategory, WatchedSignal, WatchlistSignal,
};
use super::categorize::{
    CategorizeInputs, candidate_keys, categorize, genre_keys, is_excluded, kind_family,
    rank_and_cap, top_genre, top_shared_genre,
};
use super::evidence::{
    EffectiveSignal, best_anchor, best_signal_anchor, candidate_episode_coords, candidate_recency,
    continue_recency, effective_history_signals, is_continue_episode, is_disliked_title,
    overlap_sum, watchlist_blocks_continue,
};

pub(super) const SAME_KIND_BONUS: i64 = 3;

pub(super) const CONTINUE_BONUS: i64 = 50;

pub(super) const MAX_SIGNAL_WEIGHT: u32 = 3;

pub(crate) struct RecommendationInputs<'a> {
    pub(crate) history: &'a [WatchedSignal],
    pub(crate) watchlist: &'a [WatchlistSignal],
    pub(crate) ratings: &'a [RatingSignal],
    pub(crate) candidates: &'a [MediaRef],
    pub(crate) popular: &'a [MediaRef],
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

pub(super) struct ScoringContext<'a> {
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
    pub(super) fn new(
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

pub(super) struct PreparedCandidate<'a> {
    pub(super) media: &'a MediaRef,
    pub(super) media_tmdb: Option<String>,
    pub(super) keys: Vec<String>,
    pub(super) candidate_genres: HashSet<String>,
}

pub(super) struct WatchedScore<'a> {
    pub(super) weighted: usize,
    pub(super) unweighted: usize,
    pub(super) anchor: Option<(usize, &'a str)>,
    pub(super) same_kind: bool,
    pub(super) recency: u64,
}

pub(super) struct AnchorScore<'a> {
    pub(super) overlap: usize,
    pub(super) anchor: Option<(usize, &'a str)>,
}

pub(super) struct CandidateScores<'a> {
    pub(super) watched: WatchedScore<'a>,
    pub(super) watchlist: AnchorScore<'a>,
    pub(super) ratings: AnchorScore<'a>,
}

pub(super) fn candidate_pool<'a>(
    candidates: &'a [MediaRef],
    policy: VisibilityPolicy,
    disliked: &[&RatingSignal],
    disliked_genres: &HashSet<String>,
) -> Vec<PreparedCandidate<'a>> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut pool: Vec<PreparedCandidate<'a>> = Vec::new();
    for media in candidates {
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

pub(super) fn score_watched<'c>(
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

pub(super) fn score_watchlist<'c>(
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

pub(super) fn score_ratings<'c>(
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

#[expect(
    clippy::cast_possible_wrap,
    reason = "weighted and anchor_overlap are genre-overlap counts over the in-memory history/watchlist/liked signals (per-signal weight capped, intersections bounded by the candidate genre set), far below i64::MAX; the cast only widens usize counts into the i64 score"
)]
pub(super) const fn ranking_score(
    weighted: usize,
    anchor_overlap: usize,
    same_kind: bool,
    base: i64,
) -> i64 {
    base + (weighted as i64) * 10
        + (anchor_overlap as i64) * 5
        + if same_kind { SAME_KIND_BONUS } else { 0 }
}

pub(super) fn merge_categories(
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
