//! Local, explainable recommender (issues #30, #65): a pure function
//! over data the Home page already holds. No ML dependency, no
//! network, nothing leaves the machine — inputs are in-memory signals
//! and candidate [`super::super::MediaRef`]s, outputs are ranked with plain-English
//! reasons.
//!
//! # Input contract (moderation guard lives here too, issue #65)
//!
//! `recommend` takes a mandatory `policy`
//! ([`VisibilityPolicy`](super::super::visibility_service::VisibilityPolicy),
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

mod ids;
mod rank;
mod signals;

pub(crate) use ids::media_tmdb_id;
pub(crate) use rank::{RecommendationInputs, recommend};
pub(crate) use signals::{
    RatingSignal, Recommendation, RecommendationCategory, WatchedSignal, WatchlistSignal,
};
