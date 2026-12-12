//! TVMaze metadata: show lookup and episode lists for season rollover.
//!
//! [`crate::history::History::next_episode`] can only increment the episode
//! number within the same season: whether that season has run out is
//! unknowable from history alone. This module supplies the missing episode
//! -count metadata from the TVMaze API (<https://api.tvmaze.com>), which is
//! free and needs no API key:
//!
//! * `GET /search/shows?q=<title>` returns `[{score, show: {id, name, ...}}]`,
//!   best score first (verified live against `api.tvmaze.com`).
//! * `GET /shows/{id}/episodes` returns
//!   `[{id, name, season, number, airdate, ...}]` (also verified live).
//!
//! The parsers are pure functions over [`serde_json::Value`] and the
//! rollover logic ([`next_after`]) is pure over the parsed episode list, so
//! everything but the thin fetchers ([`search_show`], [`episodes`],
//! [`next_for_title`]) is testable without network. Parsers are defensive,
//! in the codebase style: unknown fields are ignored, malformed entries are
//! skipped, and a malformed top-level shape yields `None`/empty — never a
//! panic.
//!
//! Wiring is deferred to the integration step: `run --next` should consult
//! [`next_for_title`] for correct season rollover, and `--list` can use
//! [`episode_title`] to show episode names. Nothing calls this module yet.
//!
//! Rate-limit etiquette: TVMaze throttles anonymous API use per IP, so the
//! integrator should cache episode lists per show id (for example under the
//! history directory, `<state_home>/playr/tvmaze-episodes-<id>.json`, with a
//! generous TTL) instead of refetching on every invocation, and should treat
//! fetch failures as "fall back to the same-season heuristic", not as fatal.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "TVMaze metadata is not wired into run/cli/history yet (deferred wiring); the fetchers and rollover helpers are exercised by tests and will be called by the integrator"
    )
)]

use serde_json::Value;

use crate::error::{Error, Result};
use crate::search::{env_or, get_text, percent_encode};

/// Default TVMaze API base URL (no trailing slash).
const DEFAULT_API: &str = "https://api.tvmaze.com";

/// A show found by title search: the TVMaze numeric id plus its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShowRef {
    /// TVMaze show id, for the episodes endpoint.
    pub id: u64,
    /// Show name as TVMaze spells it.
    pub name: String,
}

/// One episode in a show's episode list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EpisodeInfo {
    /// Season number. Season `0` (specials) is kept when the entry has an
    /// episode number; it sorts before season `1` lexicographically.
    pub season: u32,
    /// Episode number within the season.
    pub episode: u32,
    /// Episode title, when TVMaze gives one.
    pub name: Option<String>,
}

/// Parse a `/search/shows` response into the best (highest-score) valid show.
///
/// The API returns hits best-score-first, so normally this is the first
/// entry; preferring the highest `score` among *valid* entries also skips
/// malformed hits (missing `show`, `id`, or a blank `name`). An entry with a
/// missing/non-numeric score counts as lowest, so a scoreless first hit still
/// wins over nothing. A non-array top level or an empty array yields `None`.
#[must_use]
pub(crate) fn parse_show_search(value: &Value) -> Option<ShowRef> {
    let hits = value.as_array()?;
    let mut best: Option<(f64, ShowRef)> = None;
    for hit in hits {
        let Some(show) = parse_show_ref(hit.get("show")) else {
            continue;
        };
        let score = hit
            .get("score")
            .and_then(Value::as_f64)
            .unwrap_or(f64::NEG_INFINITY);
        let replace = match &best {
            None => true,
            Some((best_score, _)) => score > *best_score,
        };
        if replace {
            best = Some((score, show));
        }
    }
    best.map(|(_, show)| show)
}

fn parse_show_ref(show: Option<&Value>) -> Option<ShowRef> {
    let show = show?;
    let id = show.get("id").and_then(Value::as_u64)?;
    let name = show.get("name").and_then(Value::as_str)?.trim();
    if name.is_empty() {
        return None;
    }
    Some(ShowRef {
        id,
        name: name.to_string(),
    })
}

/// Parse a `/shows/{id}/episodes` response into episodes sorted by
/// `(season, episode)`.
///
/// Entries missing `season` or `number`, or with a `number` that is `null`
/// or not a non-negative integer, are skipped: TVMaze uses a null episode
/// number for unnumbered specials/extras that have no `(season, episode)`
/// coordinate to resume from. Season `0` entries *with* a number are kept
/// (see [`EpisodeInfo::season`]). A missing/`null`/blank `name` becomes
/// `None`. A non-array top level yields an empty list. The sort is stable,
/// so duplicate coordinates keep their API order.
#[must_use]
pub(crate) fn parse_episodes(value: &Value) -> Vec<EpisodeInfo> {
    let Some(entries) = value.as_array() else {
        return Vec::new();
    };
    let mut episodes: Vec<EpisodeInfo> = entries.iter().filter_map(parse_episode).collect();
    episodes.sort_by_key(|episode| (episode.season, episode.episode));
    episodes
}

fn parse_episode(entry: &Value) -> Option<EpisodeInfo> {
    let season = u32_field(entry, "season")?;
    let episode = u32_field(entry, "number")?;
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    Some(EpisodeInfo {
        season,
        episode,
        name,
    })
}

/// A non-negative integer field within `u32`, or `None` when the field is
/// missing, `null`, negative, fractional, or out of range.
fn u32_field(entry: &Value, key: &str) -> Option<u32> {
    entry
        .get(key)?
        .as_u64()
        .and_then(|number| u32::try_from(number).ok())
}

/// The `(season, episode)` after `(season, episode)` in `episodes`.
///
/// Returns the smallest `(s, e)` in the list strictly greater (lexicographic
///ally) than the input — the next known episode, whether that is the next
/// episode in the same season, episode 1 of the next season, or the first
/// episode after a gap in numbering. The input need not itself be in the
/// list, and the list need not be sorted, though [`parse_episodes`] output
/// always is.
///
/// `None` means the input is at or after the last known episode: the series
/// (as far as TVMaze knows) has ended. The caller decides the fallback —
/// report the series finished, or fall back to the same-season `+1`
/// heuristic from [`crate::history::History::next_episode`] (appropriate when
/// TVMaze has no show/episodes at all, questionable when it confidently
/// lists the final episode).
#[must_use]
pub(crate) fn next_after(
    episodes: &[EpisodeInfo],
    season: u32,
    episode: u32,
) -> Option<(u32, u32)> {
    episodes
        .iter()
        .map(|entry| (entry.season, entry.episode))
        .filter(|candidate| *candidate > (season, episode))
        .min()
}

/// The TVMaze title of `(season, episode)`, when the episode is listed and
/// has a name.
#[must_use]
pub(crate) fn episode_title(episodes: &[EpisodeInfo], season: u32, episode: u32) -> Option<&str> {
    episodes
        .iter()
        .find(|entry| entry.season == season && entry.episode == episode)
        .and_then(|entry| entry.name.as_deref())
}

/// How many episodes of `season` are in the list.
#[must_use]
pub(crate) fn season_episode_count(episodes: &[EpisodeInfo], season: u32) -> usize {
    episodes
        .iter()
        .filter(|entry| entry.season == season)
        .count()
}

/// TVMaze API base URL: `$PLAYR_TVMAZE_API` when set and non-blank, else the
/// built-in default. A trailing slash is trimmed so joining never doubles it.
fn api_base() -> String {
    env_or("PLAYR_TVMAZE_API", DEFAULT_API)
        .trim_end()
        .trim_end_matches('/')
        .to_string()
}

/// Title-search URL: `{base}/search/shows?q=<title>`.
fn search_url(title: &str) -> String {
    search_url_with_base(&api_base(), title)
}

fn search_url_with_base(base: &str, title: &str) -> String {
    format!(
        "{base}/search/shows?q={}",
        percent_encode(title.trim(), false)
    )
}

/// Episode-list URL: `{base}/shows/{id}/episodes`.
fn episodes_url(show_id: u64) -> String {
    episodes_url_with_base(&api_base(), show_id)
}

fn episodes_url_with_base(base: &str, show_id: u64) -> String {
    format!("{base}/shows/{show_id}/episodes")
}

/// Read a JSON document from `url` via the shared search HTTP helper, so
/// transport failures arrive as [`Error::SearchRequestFailed`] like every
/// other engine, and unreadable JSON as [`Error::SearchJson`].
fn get_json(url: &str) -> Result<Value> {
    let text = get_text(url)?;
    serde_json::from_str(&text).map_err(|source| Error::SearchJson {
        service: "TVMaze",
        source,
    })
}

/// Search TVMaze for `title`, returning the best valid show, if any.
///
/// An empty/blank title is `Ok(None)` without a request. A well-formed
/// response with no valid hit is also `Ok(None)`; only transport and JSON
/// failures are errors.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] when the request fails and
/// [`Error::SearchJson`] when the response is not readable JSON.
pub(crate) fn search_show(title: &str) -> Result<Option<ShowRef>> {
    if title.trim().is_empty() {
        return Ok(None);
    }
    let value = get_json(&search_url(title))?;
    Ok(parse_show_search(&value))
}

/// Fetch the full (sorted) episode list for a TVMaze show id.
///
/// A well-formed response with an unexpected shape parses to an empty list;
/// only transport and JSON failures are errors.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] when the request fails and
/// [`Error::SearchJson`] when the response is not readable JSON.
pub(crate) fn episodes(show_id: u64) -> Result<Vec<EpisodeInfo>> {
    let value = get_json(&episodes_url(show_id))?;
    Ok(parse_episodes(&value))
}

/// The episode after `(season, episode)` for the show titled `title`:
/// search, fetch its episodes, then [`next_after`].
///
/// `Ok(None)` covers both "no such show" and "at/after the final episode";
/// callers that must tell those apart (fallback heuristic vs. finished)
/// should use [`search_show`]/[`episodes`] directly. Errors from either
/// request propagate unchanged.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] when a request fails and
/// [`Error::SearchJson`] when a response is not readable JSON.
pub(crate) fn next_for_title(title: &str, season: u32, episode: u32) -> Result<Option<(u32, u32)>> {
    let Some(show) = search_show(title)? else {
        return Ok(None);
    };
    let episodes = episodes(show.id)?;
    Ok(next_after(&episodes, season, episode))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    // Trimmed shapes verified live against api.tvmaze.com (search for
    // "Dark" -> id 17861 first; episodes of show 1 / of Dark), with the
    // many decorative fields (image, summary, _links, ...) dropped.
    const SEARCH_JSON: &str = r#"[
        {"score": 0.8814062, "show": {"id": 17861, "name": "Dark", "premiered": "2017-12-01"}},
        {"score": 0.6744027, "show": {"id": 61315, "name": "Dark Matter", "premiered": "2024-05-08"}}
    ]"#;

    const EPISODES_JSON: &str = r#"[
        {"id": 1, "name": "Pilot", "season": 1, "number": 1, "type": "regular", "airdate": "2013-06-24"},
        {"id": 2, "name": "The Fire", "season": 1, "number": 2, "type": "regular", "airdate": "2013-07-01"},
        {"id": 3, "name": "Manhunt", "season": 1, "number": 3, "type": "regular", "airdate": "2013-07-08"}
    ]"#;

    fn ep(season: u32, episode: u32, name: Option<&str>) -> EpisodeInfo {
        EpisodeInfo {
            season,
            episode,
            name: name.map(str::to_string),
        }
    }

    fn dark_episodes() -> Vec<EpisodeInfo> {
        vec![
            ep(1, 1, Some("Geheimnisse")),
            ep(1, 2, Some("Lügen")),
            ep(1, 3, Some("Gestern und Heute")),
            ep(2, 1, Some("Anfänge und Enden")),
            ep(2, 2, Some("Dunkle Materie")),
            ep(3, 8, Some("Das Paradies")),
        ]
    }

    #[test]
    fn search_parses_best_hit_from_live_shaped_fixture() {
        let value: Value = serde_json::from_str(SEARCH_JSON).expect("fixture is JSON");
        assert_eq!(
            parse_show_search(&value),
            Some(ShowRef {
                id: 17861,
                name: "Dark".to_string(),
            })
        );
    }

    #[test]
    fn search_prefers_highest_score_and_skips_malformed_hits() {
        let value = json!([
            {"show": {"id": 1, "name": "Scoreless"}},
            {"score": 0.9, "show": {"name": "Missing Id"}},
            {"score": 0.8, "show": {"id": 2, "name": "   "}},
            {"score": 0.5, "show": {"id": 3, "name": "Low"}},
            {"score": 0.7, "show": {"id": 4, "name": "Higher"}},
            {"score": 0.99},
            null,
            "junk",
        ]);
        assert_eq!(
            parse_show_search(&value),
            Some(ShowRef {
                id: 4,
                name: "Higher".to_string(),
            })
        );
    }

    #[test]
    fn search_empty_or_malformed_is_none() {
        for value in [
            json!([]),
            json!(null),
            json!({}),
            json!(42),
            json!([{"score": 1.0, "show": {"id": "17861", "name": "String Id"}}]),
            json!([{"score": 1.0, "show": {"id": -1, "name": "Negative"}}]),
        ] {
            assert_eq!(parse_show_search(&value), None, "input: {value}");
        }
    }

    #[test]
    fn episodes_parse_sorted_from_live_shaped_fixture() {
        let value: Value = serde_json::from_str(EPISODES_JSON).expect("fixture is JSON");
        assert_eq!(
            parse_episodes(&value),
            vec![
                ep(1, 1, Some("Pilot")),
                ep(1, 2, Some("The Fire")),
                ep(1, 3, Some("Manhunt")),
            ]
        );
    }

    #[test]
    fn episodes_skip_unnumbered_and_malformed_entries() {
        let value = json!([
            {"name": "S02E01", "season": 2, "number": 1},
            {"name": "Unnumbered special", "season": 1, "number": null},
            {"name": "Missing number", "season": 1},
            {"name": "Missing season", "number": 4},
            {"name": "Negative", "season": -1, "number": 1},
            {"name": "Fractional", "season": 1, "number": 2.5},
            {"name": " S01E01 ", "season": 1, "number": 1},
            {"name": null, "season": 1, "number": 3},
            null,
        ]);
        assert_eq!(
            parse_episodes(&value),
            vec![
                ep(1, 1, Some("S01E01")),
                ep(1, 3, None),
                ep(2, 1, Some("S02E01")),
            ]
        );
    }

    #[test]
    fn episodes_keep_numbered_season_zero_specials_first() {
        let value = json!([
            {"name": "Pilot", "season": 1, "number": 1},
            {"name": "Behind the scenes", "season": 0, "number": 2},
            {"name": "Unnumbered extra", "season": 0, "number": null},
        ]);
        let episodes = parse_episodes(&value);
        assert_eq!(
            episodes,
            vec![ep(0, 2, Some("Behind the scenes")), ep(1, 1, Some("Pilot")),]
        );
        // Lexicographic: rollover out of the special lands on S01E01.
        assert_eq!(next_after(&episodes, 0, 2), Some((1, 1)));
        assert_eq!(next_after(&episodes, 0, 1), Some((0, 2)));
    }

    #[test]
    fn episodes_non_array_top_level_is_empty() {
        for value in [json!(null), json!({}), json!(42), json!("nope")] {
            assert_eq!(parse_episodes(&value), Vec::new(), "input: {value}");
        }
    }

    #[test]
    fn next_after_mid_season_and_season_finale_rollover() {
        let episodes = dark_episodes();
        assert_eq!(next_after(&episodes, 1, 1), Some((1, 2)));
        // Season finale (3 of 3 listed) rolls into the next season.
        assert_eq!(next_after(&episodes, 1, 3), Some((2, 1)));
        assert_eq!(next_after(&episodes, 2, 2), Some((3, 8)));
    }

    #[test]
    fn next_after_gaps_before_first_and_after_last() {
        let episodes = dark_episodes();
        // Before the first episode: the first episode is next.
        assert_eq!(next_after(&episodes, 1, 0), Some((1, 1)));
        assert_eq!(next_after(&episodes, 0, 9), Some((1, 1)));
        // Episode gap: (2,2) listed, next known is (3,8) — a gap in the
        // numbering/seasons does not invent episodes.
        assert_eq!(next_after(&episodes, 2, 7), Some((3, 8)));
        // At/past the final episode: series ended.
        assert_eq!(next_after(&episodes, 3, 8), None);
        assert_eq!(next_after(&episodes, 9, 9), None);
        assert_eq!(next_after(&[], 1, 1), None);
    }

    #[test]
    fn next_after_does_not_require_sorted_input() {
        let mut episodes = dark_episodes();
        episodes.reverse();
        assert_eq!(next_after(&episodes, 1, 3), Some((2, 1)));
    }

    #[test]
    fn episode_title_and_season_count() {
        let episodes = dark_episodes();
        assert_eq!(episode_title(&episodes, 3, 8), Some("Das Paradies"));
        assert_eq!(episode_title(&episodes, 3, 9), None);
        let nameless = vec![ep(1, 1, None)];
        assert_eq!(episode_title(&nameless, 1, 1), None);
        assert_eq!(season_episode_count(&episodes, 1), 3);
        assert_eq!(season_episode_count(&episodes, 2), 2);
        assert_eq!(season_episode_count(&episodes, 7), 0);
    }

    #[test]
    fn blank_title_short_circuits_without_a_request() {
        // Ok(None) by construction: no URL is built, so no network is used.
        assert_eq!(search_show("").expect("blank title is Ok"), None);
        assert_eq!(search_show("   ").expect("blank title is Ok"), None);
        assert_eq!(next_for_title("", 1, 1).expect("blank title is Ok"), None);
    }

    #[test]
    fn url_builders_encode_and_join() {
        assert_eq!(
            search_url_with_base("https://api.tvmaze.com", "the office (us)"),
            "https://api.tvmaze.com/search/shows?q=the%20office%20%28us%29"
        );
        assert_eq!(
            search_url_with_base("https://api.tvmaze.com", "  Dark & Co  "),
            "https://api.tvmaze.com/search/shows?q=Dark%20%26%20Co"
        );
        assert_eq!(
            episodes_url_with_base("https://api.tvmaze.com", 17861),
            "https://api.tvmaze.com/shows/17861/episodes"
        );
        // Env-backed builders keep the same suffixes (base may be overridden).
        assert!(search_url("Dark").ends_with("/search/shows?q=Dark"));
        assert!(episodes_url(42).ends_with("/shows/42/episodes"));
    }

    proptest::proptest! {
        #[test]
        fn next_after_is_the_smallest_listed_episode_after_the_input(
            pairs in prop::collection::vec((0u32..4, 0u32..6), 0..20),
            input in (0u32..4, 0u32..6),
        ) {
            let mut episodes: Vec<EpisodeInfo> = pairs
                .iter()
                .map(|&(season, episode)| ep(season, episode, None))
                .collect();
            episodes.sort_by_key(|entry| (entry.season, entry.episode));
            episodes.dedup_by_key(|entry| (entry.season, entry.episode));

            let result = next_after(&episodes, input.0, input.1);
            // Ground truth: first listed episode strictly after the input.
            let expected = episodes
                .iter()
                .map(|entry| (entry.season, entry.episode))
                .find(|candidate| *candidate > input);
            prop_assert_eq!(result, expected);
            if let Some(next) = result {
                prop_assert!(next > input);
                prop_assert!(episodes.iter().any(|entry| (entry.season, entry.episode) == next));
            }
            // Lookup helpers agree and never panic on generated lists.
            let _ = episode_title(&episodes, input.0, input.1);
            let _ = season_episode_count(&episodes, input.0);
        }

        #[test]
        fn parsers_never_panic_on_arbitrary_text(text in ".*") {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                let _ = parse_show_search(&value);
                let _ = parse_episodes(&value);
            }
        }
    }
}
