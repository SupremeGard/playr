//! Pure natural-language -> structured query translation (issue #64).
//!
//! [`translate`] turns free search-box text into a [`StructuredQuery`]
//! with a fixed, deterministic grammar — no arbitrary expression
//! evaluation, no regex over user input beyond this grammar. Anything
//! the grammar does not recognise stays in [`StructuredQuery::terms`]
//! verbatim, so unrecognised phrasing degrades to exactly the old
//! title-only behaviour. The rules, in application order:
//!
//! 1. **Person clauses.** `with <Name>`, `starring <Name>` and
//!    `directed by <Name>` (case-insensitive) extract person terms. A
//!    name is 1-4 following tokens, stopping at a clause word
//!    (`after`/`before`/`from`/`in`/…), a kind word, a year form, an
//!    episode token, another person marker, or a stopword
//!    (`the`/`a`/`an`/`and`/…) — so "Gone with the Wind" extracts
//!    nothing (the title-word `with` is followed by a stopword) and a
//!    dangling marker stays literal. Multiple clauses accumulate.
//! 2. **Year clauses.** A bare `YYYY` (1900..=2099, whole token) sets
//!    both bounds; `after YYYY` sets the lower bound, `before YYYY`
//!    the upper; `from YYYY` optionally `to YYYY`, and `in YYYY`, set
//!    bounds the same way; `YYYY-YYYY` (also spaced) is a range
//!    (reversed endpoints swap); a decade-aligned `YYYYs` token
//!    (`2020s`) means `YYYY..=YYYY+9`; a non-aligned `2023s` stays
//!    literal. The first clause to set a side wins. Collateral: a
//!    title that is itself a year ("1917") is consumed as a year
//!    clause — documented, and the literal raw text remains the
//!    engine fallback via [`StructuredQuery::search_text`].
//! 3. **Episode IDs** via the existing release parser
//!    (`crate::release::query_episode`, the CLI's own recogniser):
//!    `S01E02`, ranges, `1x02`, "Season 2 Episode 5", bare `S01`.
//!    An episode range keeps its start episode.
//! 4. **Genre words** from the caller-supplied vocabulary: whole-word,
//!    case-insensitive, multi-word phrases matched as phrases, longest
//!    first, removed from the terms; the vocabulary's casing is the
//!    canonical stored form. Built-in aliases (`sci-fi`, `scifi`,
//!    `sci fi` -> the vocabulary's Science Fiction entry) always apply.
//!    Plurals are not genre words ("comedies" stays literal).
//! 5. **Kind words.** `movie`/`movies`/`film`/`films` -> movie;
//!    `series`/`tv`/`show`/`shows` -> series; first kind word wins,
//!    all kind words are removed from the terms. Collateral: a title
//!    word like "Movie" in "Movie Night" is consumed as the kind.
//!
//! What remains is `terms`. Execution (in `app.rs::run_title_search`)
//! applies the constraints per source — see [`StructuredQuery::
//! local_passes`] / [`StructuredQuery::tmdb_passes`] — then merges with
//! [`merge_search_results`] (cross-source dedup, Local card survives)
//! and the Search page renders [`group_search_results`] sections.
//! Page [`CatalogFilters`]
//! compose on top sequentially, and [`StructuredQuery::
//! to_catalog_filters`] documents the field-by-field precedence for
//! callers that want one combined filter set.

use std::collections::HashSet;

use super::super::catalog_service::{effective_id, CatalogFilters, KindFilter};
use super::super::library_service::{clean_title_for_lookup, DuplicateKindFamily};
use super::super::MediaRef;

/// Which broad kind a query asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QueryKind {
    /// Films.
    Movie,
    /// Series / TV.
    Series,
}

impl QueryKind {
    /// TMDB media type for this kind.
    #[must_use]
    pub const fn tmdb_media_type(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Series => "tv",
        }
    }
}

/// A structured search query: the fixed-grammar translation of free text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StructuredQuery {
    /// Remaining title text after every recognised clause was removed.
    pub terms: String,
    /// Kind restriction, when a kind word was present.
    pub kind: Option<QueryKind>,
    /// Inclusive lower year bound.
    pub year_from: Option<i64>,
    /// Inclusive upper year bound.
    pub year_to: Option<i64>,
    /// Genre names (canonical vocabulary casing), when genre words matched.
    pub genres: Vec<String>,
    /// Requested season (`Sxx`, "Season N"), when present.
    pub season: Option<u32>,
    /// Requested episode within [`Self::season`], when present.
    pub episode: Option<u32>,
    /// Person names from `with X` / `starring X` / `directed by X`.
    pub person_terms: Vec<String>,
}

impl StructuredQuery {
    /// `(season, episode)` when the query named a specific episode.
    #[must_use]
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "used only by this module's unit tests")
    )]
    pub const fn episode_pair(&self) -> Option<(u32, u32)> {
        match (self.season, self.episode) {
            (Some(season), Some(episode)) => Some((season, episode)),
            _ => None,
        }
    }

    /// The single year when both bounds exist and are equal.
    #[must_use]
    pub const fn single_year(&self) -> Option<i64> {
        match (self.year_from, self.year_to) {
            (Some(from), Some(to)) if from == to => Some(from),
            _ => None,
        }
    }

    /// Whether any structured constraint was extracted.
    #[must_use]
    pub const fn has_constraints(&self) -> bool {
        self.kind.is_some()
            || self.year_from.is_some()
            || self.year_to.is_some()
            || !self.genres.is_empty()
            || self.season.is_some()
            || self.episode.is_some()
            || !self.person_terms.is_empty()
    }

    /// Text to send the title engines: the translated terms, or the raw
    /// input verbatim when every word was consumed by the grammar
    /// (the literal fallback: e.g. a bare `2020` or `S01E02` query).
    #[must_use]
    pub fn search_text(&self, raw: &str) -> String {
        if self.terms.is_empty() {
            raw.trim().to_string()
        } else {
            self.terms.clone()
        }
    }

    /// Whether `media` passes this query as a LOCAL hit: person (cast /
    /// director), genre (all), year and kind constraints.
    #[must_use]
    pub fn local_passes(&self, media: &MediaRef) -> bool {
        self.person_passes(media)
            && self.genres_pass(media)
            && self.year_passes(media)
            && self.kind_passes(media)
    }

    /// Whether `media` passes this query as a TMDB hit: year, kind and
    /// genre (post-hoc) constraints. Person terms deliberately do not
    /// apply here — title-search rows carry no cast at this stage, and
    /// person-search rows already came from the person endpoint.
    #[must_use]
    pub fn tmdb_passes(&self, media: &MediaRef) -> bool {
        self.genres_pass(media) && self.year_passes(media) && self.kind_passes(media)
    }

    /// Person constraint (local only): every person term must match a
    /// cast or director element, case-insensitively via
    /// `util::normalize` (exact or substring). Filename-only local refs
    /// carry no cast/director, so a person query over them honestly
    /// matches nothing — the same "unknown cannot satisfy" rule
    /// `CatalogFilters` applies to unknown years/genres.
    fn person_passes(&self, media: &MediaRef) -> bool {
        self.person_terms.iter().all(|term| {
            let needle = crate::util::normalize(term);
            if needle.is_empty() {
                return true;
            }
            media.cast.iter().chain(media.director.iter()).any(|name| {
                let candidate = crate::util::normalize(name);
                candidate == needle || candidate.contains(&needle)
            })
        })
    }

    /// Genre constraint: every requested genre must be present among
    /// the ref's genres (normalized equality) — ALL semantics, unlike
    /// the filter bar's any-of selection.
    fn genres_pass(&self, media: &MediaRef) -> bool {
        self.genres.iter().all(|genre| {
            let wanted = crate::util::normalize(genre);
            media
                .genres
                .iter()
                .any(|known| crate::util::normalize(known) == wanted)
        })
    }

    /// Year constraint: with any bound set, the ref's year must be
    /// known and inside the bounds (mirrors `CatalogFilters`).
    fn year_passes(&self, media: &MediaRef) -> bool {
        if self.year_from.is_none() && self.year_to.is_none() {
            return true;
        }
        let Some(year) = media.year else {
            return false;
        };
        self.year_from.is_none_or(|from| year >= from) && self.year_to.is_none_or(|to| year <= to)
    }

    /// Kind constraint, via the shared `KindFilter` semantics.
    const fn kind_passes(&self, media: &MediaRef) -> bool {
        match self.kind {
            None => true,
            Some(QueryKind::Movie) => KindFilter::Movies.allows(media),
            Some(QueryKind::Series) => KindFilter::Series.allows(media),
        }
    }

    /// This query composed onto a page filter set. Precedence (the
    /// Search page itself composes sequentially — query predicates at
    /// fetch time, page filters on the results — this helper is for
    /// callers that want one combined set):
    ///
    /// - **Kind:** an explicit page kind wins; the query kind fills
    ///   only an `All` page kind.
    /// - **Years:** intersection (max of the froms, min of the tos);
    ///   an inverted intersection is kept as-is and matches nothing,
    ///   honestly.
    /// - **Genres:** union, case-insensitive dedup. Note this weakens
    ///   the query's ALL-genre fetch predicate to the filter bar's
    ///   any-of — use the sequential composition when that matters.
    #[must_use]
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "used only by this module's unit tests")
    )]
    pub fn to_catalog_filters(&self, base: &CatalogFilters) -> CatalogFilters {
        let mut out = base.clone();
        if out.kind == KindFilter::All {
            out.kind = match self.kind {
                Some(QueryKind::Movie) => KindFilter::Movies,
                Some(QueryKind::Series) => KindFilter::Series,
                None => KindFilter::All,
            };
        }
        out.year_from = match (out.year_from, self.year_from) {
            (Some(base), Some(query)) => Some(base.max(query)),
            (base, query) => base.or(query),
        };
        out.year_to = match (out.year_to, self.year_to) {
            (Some(base), Some(query)) => Some(base.min(query)),
            (base, query) => base.or(query),
        };
        for genre in &self.genres {
            if !out
                .genres
                .iter()
                .any(|known| known.to_lowercase() == genre.to_lowercase())
            {
                out.genres.push(genre.clone());
            }
        }
        out
    }
}

/// The default genre vocabulary: TMDB's canonical genre names (the same
/// names `metadata_service::genre_name` resolves).
#[must_use]
pub(crate) fn genre_vocab() -> Vec<String> {
    [
        "Action",
        "Adventure",
        "Animation",
        "Comedy",
        "Crime",
        "Documentary",
        "Drama",
        "Family",
        "Fantasy",
        "History",
        "Horror",
        "Kids",
        "Music",
        "Mystery",
        "News",
        "Reality",
        "Romance",
        "Soap",
        "Talk",
        "Thriller",
        "Western",
        "War",
        "Science Fiction",
        "Action & Adventure",
        "Sci-Fi & Fantasy",
        "War & Politics",
        "TV Movie",
    ]
    .iter()
    .map(ToString::to_string)
    .collect()
}

/// Lowercase token core for grammar matching: non-alphanumeric edges
/// trimmed, interior kept (`"(2021)"` -> `"2021"`, `"sci-fi"` stays).
fn token_core(token: &str) -> String {
    token
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// A plausible release year (1900..=2099, mirroring the release parser's
/// `find_year`) from a token core, when the core is exactly 4 digits.
fn year_of_core(core: &str) -> Option<i64> {
    if core.len() == 4 && core.bytes().all(|b| b.is_ascii_digit()) {
        let year = core.parse::<i64>().ok()?;
        (1900..=2099).contains(&year).then_some(year)
    } else {
        None
    }
}

/// The decade start of a `YYYYs` core (`2020s` -> 2020), requiring the
/// decade-aligned spelling; `None` otherwise.
fn decade_of_core(core: &str) -> Option<i64> {
    let digits = core.strip_suffix('s')?;
    let year = year_of_core(digits)?;
    (year % 10 == 0).then_some(year)
}

/// The `(from, to)` of a `YYYY-YYYY` range core, endpoints swapped so
/// `from <= to`; `None` when the core is not exactly that shape.
fn range_of_core(core: &str) -> Option<(i64, i64)> {
    let (left, right) = core.split_once('-')?;
    let (a, b) = (year_of_core(left)?, year_of_core(right)?);
    Some(if a <= b { (a, b) } else { (b, a) })
}

/// The kind a token core names, when it is a kind word.
fn kind_of_core(core: &str) -> Option<QueryKind> {
    match core {
        "movie" | "movies" | "film" | "films" => Some(QueryKind::Movie),
        "series" | "tv" | "show" | "shows" => Some(QueryKind::Series),
        _ => None,
    }
}

/// Whether a token could begin a structured clause (used to stop a
/// person name): a year form, a kind word, a clause word, or an
/// episode token the release parser recognises.
fn starts_clause(token: &str, core: &str) -> bool {
    year_of_core(core).is_some()
        || decade_of_core(core).is_some()
        || range_of_core(core).is_some()
        || kind_of_core(core).is_some()
        || matches!(
            core,
            "after"
                | "before"
                | "from"
                | "since"
                | "until"
                | "in"
                | "to"
                | "with"
                | "starring"
                | "directed"
        )
        || crate::release::parse(token).season.is_some()
}

/// The person-marker length (in tokens) starting at `index`, when the
/// token cores there open a `with` / `starring` / `directed by` clause.
fn person_marker_at(cores: &[String], index: usize) -> Option<usize> {
    match cores.get(index).map(String::as_str) {
        Some("with" | "starring") => Some(1),
        Some("directed") if cores.get(index + 1).map(String::as_str) == Some("by") => Some(2),
        _ => None,
    }
}

/// Index of the next unconsumed token at or after `from` whose core is
/// non-empty (grammar clauses skip pure-punctuation tokens).
fn next_significant(tokens: &[String], consumed: &[bool], from: usize) -> Option<usize> {
    (from..tokens.len()).find(|&i| !consumed[i] && !token_core(&tokens[i]).is_empty())
}

/// Set a query year bound when that side is still unset (first clause
/// to set a side wins).
const fn set_year_from(query: &mut StructuredQuery, year: i64) {
    if query.year_from.is_none() {
        query.year_from = Some(year);
    }
}

const fn set_year_to(query: &mut StructuredQuery, year: i64) {
    if query.year_to.is_none() {
        query.year_to = Some(year);
    }
}

/// Grammar step 1: person clauses (`with X`, `starring X`,
/// `directed by X`) — extract names into `query.person_terms` and
/// mark the clause tokens consumed.
fn extract_persons(
    tokens: &[String],
    cores: &[String],
    consumed: &mut [bool],
    query: &mut StructuredQuery,
) {
    let mut index = 0;
    while index < tokens.len() {
        let Some(marker_len) = person_marker_at(cores, index) else {
            index += 1;
            continue;
        };
        let name_start = index + marker_len;
        let mut end = name_start;
        while end < tokens.len() && end - name_start < 4 {
            let core = &cores[end];
            if core.is_empty()
                || matches!(core.as_str(), "the" | "a" | "an" | "and" | "by")
                || starts_clause(&tokens[end], core)
            {
                break;
            }
            end += 1;
        }
        if end == name_start {
            // Dangling marker (or a stopword-led title phrase): literal.
            index += 1;
            continue;
        }
        let name = tokens[name_start..end].join(" ");
        if !query
            .person_terms
            .iter()
            .any(|known| known.to_lowercase() == name.to_lowercase())
        {
            query.person_terms.push(name);
        }
        for slot in &mut consumed[index..end] {
            *slot = true;
        }
        index = end;
    }
}

/// A detached `1999 - 2005` range starting at `index` (whose token is
/// the bare first year): `(index_after_range, from, to)` when the
/// dash-separated second year follows unconsumed.
fn detached_range_at(
    tokens: &[String],
    cores: &[String],
    consumed: &[bool],
    index: usize,
    year: i64,
) -> Option<(usize, i64, i64)> {
    let dash_at = index + 1;
    let second_at = dash_at + 1;
    let other = tokens
        .get(second_at)
        .and_then(|_| year_of_core(&cores[second_at]))?;
    if second_at < tokens.len()
        && !consumed[dash_at]
        && !consumed[second_at]
        && matches!(tokens[dash_at].trim(), "-" | "–" | "—")
        && cores[dash_at].is_empty()
    {
        let (from, to) = if year <= other {
            (year, other)
        } else {
            (other, year)
        };
        Some((second_at + 1, from, to))
    } else {
        None
    }
}

/// Grammar step 2: year clauses (see the module docs for every form).
/// First clause to set a side wins; consumed tokens are marked.
fn extract_years(
    tokens: &[String],
    cores: &[String],
    consumed: &mut [bool],
    query: &mut StructuredQuery,
) {
    let mut index = 0;
    while index < tokens.len() {
        if consumed[index] || cores[index].is_empty() {
            index += 1;
            continue;
        }
        let core = cores[index].clone();
        if let Some(year) = year_of_core(&core) {
            if let Some((next, from, to)) = detached_range_at(tokens, cores, consumed, index, year)
            {
                set_year_from(query, from);
                set_year_to(query, to);
                for slot in &mut consumed[index..next] {
                    *slot = true;
                }
                index = next;
                continue;
            }
        }
        if let Some((from, to)) = range_of_core(&core) {
            set_year_from(query, from);
            set_year_to(query, to);
            consumed[index] = true;
            index += 1;
            continue;
        }
        if let Some(start) = decade_of_core(&core) {
            set_year_from(query, start);
            set_year_to(query, start + 9);
            consumed[index] = true;
            index += 1;
            continue;
        }
        // Clause words: `after`/`before`/`from` [to]/`in` + a year.
        let clause_year = if matches!(core.as_str(), "after" | "before" | "from" | "in") {
            next_significant(tokens, consumed, index + 1)
                .and_then(|at| year_of_core(&cores[at]).map(|year| (at, year)))
        } else {
            None
        };
        if let Some((year_at, year)) = clause_year {
            match core.as_str() {
                "after" => set_year_from(query, year),
                "before" => set_year_to(query, year),
                "from" => {
                    set_year_from(query, year);
                    // Optional `to YYYY` continuation.
                    let continuation = next_significant(tokens, consumed, year_at + 1)
                        .filter(|&to_at| cores[to_at] == "to")
                        .and_then(|to_at| {
                            next_significant(tokens, consumed, to_at + 1).and_then(|end_at| {
                                year_of_core(&cores[end_at]).map(|end| (to_at, end_at, end))
                            })
                        });
                    if let Some((to_at, end_at, end)) = continuation {
                        set_year_to(query, end);
                        consumed[to_at] = true;
                        consumed[end_at] = true;
                    }
                }
                _ => {
                    // `in YYYY`: a bare-year clause.
                    set_year_from(query, year);
                    set_year_to(query, year);
                }
            }
            consumed[index] = true;
            consumed[year_at] = true;
            index = year_at + 1;
            continue;
        }
        if let Some(year) = year_of_core(&core) {
            // Bare year: set whichever sides are still unset; consumed
            // only when it set at least one side.
            let before = (query.year_from, query.year_to);
            set_year_from(query, year);
            set_year_to(query, year);
            if (query.year_from, query.year_to) != before {
                consumed[index] = true;
            }
            index += 1;
            continue;
        }
        index += 1;
    }
}

/// Grammar step 3: episode IDs via the release parser over the text
/// the earlier clauses left behind. Returns the remaining tokens:
/// the parser's cleaned text when it found an episode (with any
/// surviving standalone episode-marker token dropped — the
/// `S01E02`-alone case), else the working tokens unchanged.
fn episode_rest(working: &[String], query: &mut StructuredQuery) -> Vec<String> {
    let working_text = working.join(" ");
    let (episode_text, season, episode) = crate::release::query_episode(&working_text);
    query.season = season;
    query.episode = episode;
    if season.is_some() || episode.is_some() {
        episode_text
            .split_whitespace()
            .filter(|token| {
                let info = crate::release::parse(token);
                info.season.is_none() && info.episode.is_none()
            })
            .map(ToString::to_string)
            .collect()
    } else {
        working.to_vec()
    }
}

/// Grammar step 4: genre words from the vocabulary (longest phrases
/// first, case-insensitive whole-word/phrase match, empty-core tokens
/// skipped inside a phrase) plus the built-in sci-fi aliases. Pushes
/// canonical names into `query.genres` (appearance order) and returns
/// the per-token consumed flags for `rest`.
fn apply_genres(rest: &[String], genre_vocab: &[String], query: &mut StructuredQuery) -> Vec<bool> {
    let science_fiction = genre_vocab
        .iter()
        .find(|name| crate::util::normalize(name) == "science fiction")
        .cloned()
        .unwrap_or_else(|| "Science Fiction".to_string());
    let mut phrases: Vec<(Vec<String>, String)> = Vec::new();
    for name in genre_vocab {
        let words: Vec<String> = name
            .split_whitespace()
            .map(token_core)
            .filter(|word| !word.is_empty())
            .collect();
        if !words.is_empty() {
            phrases.push((words, name.clone()));
        }
    }
    for alias in ["sci-fi", "scifi"] {
        phrases.push((vec![alias.to_string()], science_fiction.clone()));
    }
    phrases.push((
        vec!["sci".to_string(), "fi".to_string()],
        science_fiction.clone(),
    ));
    // Longest phrases first; stable within a length (vocab order).
    phrases.sort_by_key(|(words, _)| std::cmp::Reverse(words.len()));

    let rest_cores: Vec<String> = rest.iter().map(|t| token_core(t)).collect();
    let mut consumed = vec![false; rest.len()];
    let mut index = 0;
    while index < rest.len() {
        if consumed[index] {
            index += 1;
            continue;
        }
        let mut matched: Option<(usize, String)> = None;
        for (words, canonical) in &phrases {
            // Walk input from index, skipping empty-core tokens, and
            // compare against the phrase cores in order.
            let (mut cursor, mut want) = (index, 0_usize);
            while want < words.len() {
                if cursor >= rest.len() {
                    break;
                }
                if rest_cores[cursor].is_empty() {
                    cursor += 1;
                    continue;
                }
                if rest_cores[cursor] != words[want] {
                    break;
                }
                cursor += 1;
                want += 1;
            }
            if want == words.len() {
                matched = Some((cursor, canonical.clone()));
                break;
            }
        }
        match matched {
            Some((end, canonical)) => {
                for slot in &mut consumed[index..end] {
                    *slot = true;
                }
                if !query
                    .genres
                    .iter()
                    .any(|known| known.to_lowercase() == canonical.to_lowercase())
                {
                    query.genres.push(canonical);
                }
                index = end;
            }
            None => index += 1,
        }
    }
    consumed
}

/// Grammar step 5: kind words (first wins; every kind token consumed).
fn apply_kinds(rest_cores: &[String], consumed: &mut [bool], query: &mut StructuredQuery) {
    for (position, core) in rest_cores.iter().enumerate() {
        if consumed[position] {
            continue;
        }
        if let Some(kind) = kind_of_core(core) {
            if query.kind.is_none() {
                query.kind = Some(kind);
            }
            consumed[position] = true;
        }
    }
}

/// Translate free text into a [`StructuredQuery`] using the fixed grammar
/// documented on the module. `genre_vocab` supplies the canonical genre
/// names matched case-insensitively as whole words.
#[must_use]
pub(crate) fn translate(raw: &str, genre_vocab: &[String]) -> StructuredQuery {
    let mut query = StructuredQuery::default();
    let tokens: Vec<String> = raw.split_whitespace().map(ToString::to_string).collect();
    if tokens.is_empty() {
        return query;
    }
    let cores: Vec<String> = tokens.iter().map(|t| token_core(t)).collect();
    let mut consumed = vec![false; tokens.len()];

    extract_persons(&tokens, &cores, &mut consumed, &mut query);
    extract_years(&tokens, &cores, &mut consumed, &mut query);

    let working: Vec<String> = tokens
        .iter()
        .zip(&consumed)
        .filter(|(_, used)| !**used)
        .map(|(token, _)| token.clone())
        .collect();
    let rest = episode_rest(&working, &mut query);

    let mut rest_consumed = apply_genres(&rest, genre_vocab, &mut query);
    let rest_cores: Vec<String> = rest.iter().map(|t| token_core(t)).collect();
    apply_kinds(&rest_cores, &mut rest_consumed, &mut query);

    query.terms = rest
        .iter()
        .zip(&rest_consumed)
        .filter(|(_, used)| !**used)
        .map(|(token, _)| token.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    query
}

/// One display group of merged search results.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SearchGroup {
    /// Section label: `Local`, `Stream` or `Catalog`.
    pub label: &'static str,
    /// Results in this group, per-source ranking preserved.
    pub items: Vec<MediaRef>,
}

/// Merge the three result sources into one list ordered Local ->
/// Stream(catalog) -> Catalog(TMDB), collapsing cross-source duplicates
/// of the same film (the local card survives).
#[must_use]
pub(crate) fn merge_search_results(
    local: Vec<MediaRef>,
    catalog: Vec<MediaRef>,
    tmdb: Vec<MediaRef>,
) -> Vec<MediaRef> {
    /// Cross-source title key: normalized clean title (release junk
    /// stripped via [`clean_title_for_lookup`], episode label appended
    /// so distinct episodes stay distinct), year, and kind family.
    fn title_key(media: &MediaRef) -> (String, Option<i64>, DuplicateKindFamily) {
        let cleaned = clean_title_for_lookup(&media.title);
        let mut normalized = crate::util::normalize(&cleaned);
        if normalized.is_empty() {
            normalized = crate::util::normalize(&media.title);
        }
        if let Some(label) = &media.episode_label {
            normalized.push(' ');
            normalized.push_str(&crate::util::normalize(label));
        }
        (
            normalized,
            media.year,
            DuplicateKindFamily::from_media(media),
        )
    }

    let mut out: Vec<MediaRef> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    // (source index, title, year, family) of every kept row.
    let mut seen_titles: Vec<(usize, String, Option<i64>, DuplicateKindFamily)> = Vec::new();
    for (source_index, source) in [local, catalog, tmdb].into_iter().enumerate() {
        for media in source {
            if !seen_ids.insert(effective_id(&media)) {
                continue; // same effective id (e.g. TMDB title + person hit)
            }
            let (title, year, family) = title_key(&media);
            let cross_source_duplicate =
                seen_titles
                    .iter()
                    .any(|(seen_source, seen_title, seen_year, seen_family)| {
                        *seen_source != source_index
                            && *seen_family == family
                            && *seen_title == title
                            && (*seen_year == year || seen_year.is_none() || year.is_none())
                    });
            if cross_source_duplicate {
                continue;
            }
            seen_titles.push((source_index, title, year, family));
            out.push(media);
        }
    }
    out
}

/// Partition merged results into display groups in Local / Stream /
/// Catalog order, preserving within-group order. Empty groups omitted.
#[must_use]
pub(crate) fn group_search_results(results: &[MediaRef]) -> Vec<SearchGroup> {
    const LABELS: [&str; 3] = ["Local", "Stream", "Catalog"];
    let mut buckets: [Vec<MediaRef>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for media in results {
        let index = match media.source_label.trim() {
            "Local Library" => 0,
            "Stream" => 1,
            // Archive-engine hits and TMDB rows both label "Catalog";
            // any other/unknown label lands here too, never dropped.
            _ => 2,
        };
        buckets[index].push(media.clone());
    }
    LABELS
        .into_iter()
        .zip(buckets)
        .filter(|(_, items)| !items.is_empty())
        .map(|(label, items)| SearchGroup { label, items })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        group_search_results, merge_search_results, translate, QueryKind, SearchGroup,
        StructuredQuery,
    };
    use crate::vistora::services::catalog_service::{CatalogFilters, KindFilter};
    use crate::vistora::services::{MediaKind, MediaRef};

    fn vocab() -> Vec<String> {
        vec![
            "Science Fiction".to_string(),
            "Comedy".to_string(),
            "Action & Adventure".to_string(),
            "Drama".to_string(),
        ]
    }

    fn media(id: &str, title: &str, year: Option<i64>, kind: MediaKind, source: &str) -> MediaRef {
        MediaRef {
            id: id.to_string(),
            title: title.to_string(),
            year,
            kind,
            source_label: source.to_string(),
            play_target: Some(id.to_string()),
            ..MediaRef::default()
        }
    }

    fn local_ref(id: &str, title: &str, year: Option<i64>) -> MediaRef {
        media(id, title, year, MediaKind::LocalVideo, "Local Library")
    }

    fn tmdb_ref(id: i64, title: &str, year: Option<i64>, tv: bool) -> MediaRef {
        let kind = if tv {
            MediaKind::Series
        } else {
            MediaKind::Movie
        };
        let mut m = media(
            &format!("tmdb-{}-{id}", if tv { "tv" } else { "movie" }),
            title,
            year,
            kind,
            "Catalog",
        );
        m.external_ids.tmdb = Some(id.to_string());
        m
    }

    #[test]
    fn empty_and_blank_inputs_translate_to_an_empty_query() {
        for raw in ["", "   ", "\t\n"] {
            assert_eq!(
                translate(raw, &vocab()),
                StructuredQuery::default(),
                "{raw:?}"
            );
        }
    }

    #[test]
    fn plain_title_is_untouched_terms() {
        let q = translate("Dune Part Two", &vocab());
        assert_eq!(q.terms, "Dune Part Two");
        assert!(!q.has_constraints());
    }

    #[test]
    fn sci_fi_movies_after_2020_parses_every_clause() {
        let q = translate("sci-fi movies after 2020", &vocab());
        assert_eq!(q.genres, ["Science Fiction"]);
        assert_eq!(q.kind, Some(QueryKind::Movie));
        assert_eq!(q.year_from, Some(2020));
        assert_eq!(q.year_to, None);
        assert_eq!(q.terms, "");
    }

    #[test]
    fn kind_words_movie_alone_and_series_words() {
        assert_eq!(translate("movie", &vocab()).kind, Some(QueryKind::Movie));
        assert_eq!(translate("movie", &vocab()).terms, "");
        assert_eq!(translate("Film", &vocab()).kind, Some(QueryKind::Movie));
        assert_eq!(translate("films", &vocab()).kind, Some(QueryKind::Movie));
        assert_eq!(translate("show", &vocab()).kind, Some(QueryKind::Series));
        assert_eq!(translate("shows", &vocab()).kind, Some(QueryKind::Series));
        assert_eq!(translate("tv", &vocab()).kind, Some(QueryKind::Series));
        assert_eq!(translate("series", &vocab()).kind, Some(QueryKind::Series));
        // First kind word wins; later kind words are still consumed.
        let q = translate("movie series", &vocab());
        assert_eq!(q.kind, Some(QueryKind::Movie));
        assert_eq!(q.terms, "");
        let q = translate("tv show", &vocab());
        assert_eq!(q.kind, Some(QueryKind::Series));
        assert_eq!(q.terms, "");
    }

    #[test]
    fn kind_word_inside_a_title_is_consumed_documented_collateral() {
        let q = translate("Movie Night", &vocab());
        assert_eq!(q.kind, Some(QueryKind::Movie));
        assert_eq!(q.terms, "Night");
    }

    #[test]
    fn bare_year_range_decade_and_clause_years() {
        let q = translate("Dune 2021", &vocab());
        assert_eq!(q.terms, "Dune");
        assert_eq!((q.year_from, q.year_to), (Some(2021), Some(2021)));

        let q = translate("Dune after 2020", &vocab());
        assert_eq!(q.terms, "Dune");
        assert_eq!((q.year_from, q.year_to), (Some(2020), None));

        let q = translate("Dune before 2010", &vocab());
        assert_eq!((q.year_from, q.year_to), (None, Some(2010)));

        let q = translate("Dune 2020s", &vocab());
        assert_eq!((q.year_from, q.year_to), (Some(2020), Some(2029)));
        assert_eq!(q.terms, "Dune");

        let q = translate("Dune 1999-2005", &vocab());
        assert_eq!((q.year_from, q.year_to), (Some(1999), Some(2005)));

        let q = translate("Dune 1999 - 2005", &vocab());
        assert_eq!((q.year_from, q.year_to), (Some(1999), Some(2005)));
        assert_eq!(q.terms, "Dune");

        let q = translate("Dune from 1999 to 2005", &vocab());
        assert_eq!((q.year_from, q.year_to), (Some(1999), Some(2005)));
        assert_eq!(q.terms, "Dune");

        let q = translate("Dune in 2021", &vocab());
        assert_eq!((q.year_from, q.year_to), (Some(2021), Some(2021)));
        assert_eq!(q.terms, "Dune");

        // Reversed ranges are swapped so from <= to.
        let q = translate("Dune 2005-1999", &vocab());
        assert_eq!((q.year_from, q.year_to), (Some(1999), Some(2005)));

        // Only-year query: everything consumed.
        let q = translate("2021", &vocab());
        assert_eq!(q.terms, "");
        assert_eq!(q.single_year(), Some(2021));
    }

    #[test]
    fn non_year_numbers_and_out_of_range_years_stay_in_terms() {
        let q = translate("Apollo 13", &vocab());
        assert_eq!(q.terms, "Apollo 13");
        assert_eq!((q.year_from, q.year_to), (None, None));

        let q = translate("Movie 1899", &vocab());
        assert_eq!(q.terms, "1899");
        assert_eq!(q.kind, Some(QueryKind::Movie));
        assert_eq!((q.year_from, q.year_to), (None, None));

        // Non-aligned decade is not a decade clause.
        let q = translate("Dune 2023s", &vocab());
        assert_eq!(q.terms, "Dune 2023s");
        assert_eq!((q.year_from, q.year_to), (None, None));

        // "after" with no year is literal text.
        let q = translate("Dune after", &vocab());
        assert_eq!(q.terms, "Dune after");
        assert_eq!((q.year_from, q.year_to), (None, None));
    }

    #[test]
    fn punctuation_wrapped_year_is_recognised() {
        let q = translate("Dune: Part Two (2021)", &vocab());
        assert_eq!(q.single_year(), Some(2021));
        assert_eq!(q.terms, "Dune: Part Two");
    }

    #[test]
    fn episode_forms_parse_via_the_release_parser() {
        let q = translate("Breaking Bad S01E02", &vocab());
        assert_eq!(q.episode_pair(), Some((1, 2)));
        assert_eq!(q.terms, "Breaking Bad");

        let q = translate("Dark S01E02-E03", &vocab());
        assert_eq!(q.episode_pair(), Some((1, 2)));
        assert_eq!(q.terms, "Dark");

        let q = translate("S01E02", &vocab());
        assert_eq!(q.episode_pair(), Some((1, 2)));
        assert_eq!(q.terms, "");

        let q = translate("Dark Season 2 Episode 5", &vocab());
        assert_eq!(q.episode_pair(), Some((2, 5)));
        assert_eq!(q.terms, "Dark");

        // Season only: season set, no pair.
        let q = translate("Dark S03", &vocab());
        assert_eq!(q.season, Some(3));
        assert_eq!(q.episode, None);
        assert_eq!(q.episode_pair(), None);
        assert_eq!(q.terms, "Dark");

        // A plain movie query has no episode.
        let q = translate("Sintel 2010", &vocab());
        assert_eq!(q.episode_pair(), None);
        assert_eq!(q.season, None);
    }

    #[test]
    fn genre_words_match_the_supplied_vocab_whole_word_only() {
        let q = translate("comedy night 2020", &vocab());
        assert_eq!(q.genres, ["Comedy"]);
        assert_eq!(q.terms, "night");
        assert_eq!(q.single_year(), Some(2020));

        let q = translate("COMEDY Night", &vocab());
        assert_eq!(q.genres, ["Comedy"]);
        assert_eq!(q.terms, "Night");

        // Multi-word vocabulary entries match as phrases.
        let q = translate("action & adventure films", &vocab());
        assert_eq!(q.genres, ["Action & Adventure"]);
        assert_eq!(q.kind, Some(QueryKind::Movie));
        assert_eq!(q.terms, "");

        let q = translate("Science Fiction epic", &vocab());
        assert_eq!(q.genres, ["Science Fiction"]);
        assert_eq!(q.terms, "epic");

        // Whole-word only: a plural is not the genre word.
        let q = translate("comedies night", &vocab());
        assert!(q.genres.is_empty(), "{q:?}");
        assert_eq!(q.terms, "comedies night");

        // Canonical casing comes from the supplied vocabulary.
        let odd = vec!["sciENCE fiction".to_string()];
        let q = translate("Science Fiction epic", &odd);
        assert_eq!(q.genres, ["sciENCE fiction"]);

        // Empty vocabulary: no genre extraction (aliases aside).
        let q = translate("comedy night", &[]);
        assert!(q.genres.is_empty(), "{q:?}");
        assert_eq!(q.terms, "comedy night");
    }

    #[test]
    fn genre_aliases_map_to_canonical_names() {
        for raw in ["sci-fi epic", "scifi epic", "sci fi epic"] {
            let q = translate(raw, &vocab());
            assert_eq!(q.genres, ["Science Fiction"], "{raw}");
            assert_eq!(q.terms, "epic", "{raw}");
        }
    }

    #[test]
    fn default_vocab_covers_the_tmdb_genre_names() {
        let vocab = super::genre_vocab();
        for name in [
            "Action",
            "Comedy",
            "Drama",
            "Horror",
            "Science Fiction",
            "Thriller",
        ] {
            assert!(
                vocab.iter().any(|g| g == name),
                "missing {name} in {vocab:?}"
            );
        }
    }

    #[test]
    fn person_phrasing_extracts_names_and_stops_at_clauses() {
        let q = translate("Dune with Timothee Chalamet", &vocab());
        assert_eq!(q.person_terms, ["Timothee Chalamet"]);
        assert_eq!(q.terms, "Dune");

        let q = translate("Heat directed by Michael Mann", &vocab());
        assert_eq!(q.person_terms, ["Michael Mann"]);
        assert_eq!(q.terms, "Heat");

        let q = translate("starring Sigourney Weaver movies", &vocab());
        assert_eq!(q.person_terms, ["Sigourney Weaver"]);
        assert_eq!(q.kind, Some(QueryKind::Movie));
        assert_eq!(q.terms, "");

        // Multiple person clauses in one query.
        let q = translate(
            "Dune with Timothee Chalamet directed by Denis Villeneuve",
            &vocab(),
        );
        assert_eq!(q.person_terms, ["Timothee Chalamet", "Denis Villeneuve"]);
        assert_eq!(q.terms, "Dune");

        // A name stops where a year clause begins.
        let q = translate("Dune with Timothee Chalamet after 2020", &vocab());
        assert_eq!(q.person_terms, ["Timothee Chalamet"]);
        assert_eq!(q.year_from, Some(2020));
        assert_eq!(q.terms, "Dune");

        // Lowercase names work too.
        let q = translate("dune with timothee chalamet", &vocab());
        assert_eq!(q.person_terms, ["timothee chalamet"]);
        assert_eq!(q.terms, "dune");
    }

    #[test]
    fn person_phrasing_needs_a_name_and_skips_title_stopwords() {
        // Dangling marker: literal text.
        let q = translate("Dune with", &vocab());
        assert!(q.person_terms.is_empty(), "{q:?}");
        assert_eq!(q.terms, "Dune with");

        // "with the ..." is a title phrase, not a person clause: the
        // first would-be name token is a stopword, so nothing extracts.
        let q = translate("Gone with the Wind", &vocab());
        assert!(q.person_terms.is_empty(), "{q:?}");
        assert_eq!(q.terms, "Gone with the Wind");
    }

    #[test]
    fn combined_natural_language_query() {
        let q = translate("sci-fi movies after 2020 with Timothee Chalamet", &vocab());
        assert_eq!(q.genres, ["Science Fiction"]);
        assert_eq!(q.kind, Some(QueryKind::Movie));
        assert_eq!(q.year_from, Some(2020));
        assert_eq!(q.person_terms, ["Timothee Chalamet"]);
        assert_eq!(q.terms, "");
    }

    #[test]
    fn unknown_phrasing_stays_literal() {
        let q = translate("dunesday the fandango", &vocab());
        assert_eq!(q.terms, "dunesday the fandango");
        assert!(!q.has_constraints());
    }

    #[test]
    fn unicode_and_very_long_inputs_do_not_panic() {
        let q = translate("Amélie 2001", &vocab());
        assert_eq!(q.terms, "Amélie");
        assert_eq!(q.single_year(), Some(2001));

        let q = translate("🎬 Dune 🎬", &vocab());
        assert!(q.terms.contains("Dune"), "{q:?}");

        let long = "word ".repeat(500);
        let q = translate(&long, &vocab());
        assert_eq!(q.terms.split_whitespace().count(), 500);
    }

    #[test]
    fn search_text_falls_back_to_raw_when_terms_are_consumed() {
        let q = translate("2021", &vocab());
        assert_eq!(q.search_text("2021"), "2021");
        let q = translate("S01E02", &vocab());
        assert_eq!(q.search_text("S01E02"), "S01E02");
        let q = translate("Dune 2021", &vocab());
        assert_eq!(q.search_text("Dune 2021"), "Dune");
        let q = translate("movie", &vocab());
        assert_eq!(q.search_text("movie"), "movie");
        assert_eq!(q.search_text("  "), "");
    }

    #[test]
    fn to_catalog_filters_composes_with_documented_precedence() {
        let q = translate("comedy movies after 2020", &vocab());
        let merged = q.to_catalog_filters(&CatalogFilters::default());
        assert_eq!(merged.kind, KindFilter::Movies);
        assert_eq!(merged.year_from, Some(2020));
        assert_eq!(merged.year_to, None);
        assert_eq!(merged.genres, ["Comedy"]);

        // An explicit page kind wins over the query kind.
        let base = CatalogFilters {
            kind: KindFilter::Series,
            ..CatalogFilters::default()
        };
        let merged = q.to_catalog_filters(&base);
        assert_eq!(merged.kind, KindFilter::Series);

        // Years intersect: max of the froms, min of the tos.
        let base = CatalogFilters {
            year_from: Some(2010),
            year_to: Some(2019),
            genres: vec!["Drama".to_string()],
            ..CatalogFilters::default()
        };
        let merged = q.to_catalog_filters(&base);
        assert_eq!(merged.year_from, Some(2020));
        assert_eq!(merged.year_to, Some(2019));
        // Genres union (case-insensitive dedup by sanitize rules later).
        assert!(merged.genres.iter().any(|g| g == "Drama"), "{merged:?}");
        assert!(merged.genres.iter().any(|g| g == "Comedy"), "{merged:?}");
    }

    #[test]
    fn local_passes_applies_person_genre_year_and_kind() {
        let mut hit = local_ref("/lib/Dune.mkv", "Dune", Some(2021));
        hit.cast = vec!["Timothee Chalamet".to_string()];
        hit.director = vec!["Denis Villeneuve".to_string()];
        hit.genres = vec!["Science Fiction".to_string(), "Adventure".to_string()];

        let q = translate("with Timothee Chalamet", &vocab());
        assert!(q.local_passes(&hit), "{q:?}");
        let q = translate("directed by Denis Villeneuve", &vocab());
        assert!(q.local_passes(&hit), "{q:?}");
        let q = translate("with Zendaya", &vocab());
        assert!(!q.local_passes(&hit), "{q:?}");

        // Genre: every requested genre must be present.
        let q = translate("Science Fiction Adventure", &{
            let mut v = vocab();
            v.push("Adventure".to_string());
            v
        });
        assert!(q.local_passes(&hit), "{q:?}");
        let q = translate("Science Fiction Comedy", &vocab());
        assert!(!q.local_passes(&hit), "{q:?}");

        let q = translate("after 2020", &vocab());
        assert!(q.local_passes(&hit), "{q:?}");
        let q = translate("before 2020", &vocab());
        assert!(!q.local_passes(&hit), "{q:?}");

        // Unknown year fails a set bound (mirrors CatalogFilters).
        let undated = local_ref("/lib/X.mkv", "X", None);
        let q = translate("after 2020", &vocab());
        assert!(!q.local_passes(&undated), "{q:?}");

        // Kind: a local movie file passes a movie query, not a series one.
        let q = translate("movies", &vocab());
        assert!(q.local_passes(&hit), "{q:?}");
        let q = translate("series", &vocab());
        assert!(!q.local_passes(&hit), "{q:?}");
    }

    #[test]
    fn tmdb_passes_applies_year_kind_genre_but_not_person() {
        let mut hit = tmdb_ref(693_134, "Dune: Part Two", Some(2024), false);
        hit.genres = vec!["Science Fiction".to_string()];

        // Person terms do not filter TMDB title rows (no cast data yet).
        let q = translate("with Timothee Chalamet", &vocab());
        assert!(q.tmdb_passes(&hit), "{q:?}");
        assert!(!q.local_passes(&hit), "{q:?}");

        let q = translate("Science Fiction after 2020", &vocab());
        assert!(q.tmdb_passes(&hit), "{q:?}");
        let q = translate("Comedy after 2020", &vocab());
        assert!(!q.tmdb_passes(&hit), "{q:?}");

        let q = translate("series", &vocab());
        assert!(!q.tmdb_passes(&hit), "{q:?}");
    }

    #[test]
    fn merge_collapses_same_film_local_and_tmdb_preferring_local() {
        let local = vec![local_ref("/lib/Dune (2021).mkv", "Dune", Some(2021))];
        let tmdb = vec![tmdb_ref(438_631, "Dune", Some(2021), false)];
        let merged = merge_search_results(local, Vec::new(), tmdb);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].id, "/lib/Dune (2021).mkv");
        assert_eq!(merged[0].source_label, "Local Library");
    }

    #[test]
    fn merge_collapses_local_with_unknown_year_against_tmdb() {
        let local = vec![local_ref("/lib/Dune.mkv", "Dune", None)];
        let tmdb = vec![tmdb_ref(438_631, "Dune", Some(2021), false)];
        let merged = merge_search_results(local, Vec::new(), tmdb);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].source_label, "Local Library");
    }

    #[test]
    fn merge_keeps_remakes_with_different_known_years() {
        let local = vec![local_ref("/lib/Dune (1984).mkv", "Dune", Some(1984))];
        let tmdb = vec![tmdb_ref(438_631, "Dune", Some(2021), false)];
        let merged = merge_search_results(local, Vec::new(), tmdb);
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn merge_dedups_repeated_tmdb_rows_by_effective_id() {
        // The same TMDB film arriving via title search AND person search.
        let tmdb = vec![
            tmdb_ref(438_631, "Dune", Some(2021), false),
            tmdb_ref(438_631, "Dune", Some(2021), false),
        ];
        let merged = merge_search_results(Vec::new(), Vec::new(), tmdb);
        assert_eq!(merged.len(), 1);
    }

    #[test]
    fn merge_keeps_within_source_torrent_variants_but_collapses_cross_source() {
        let mut v1 = media(
            "Dune.2021.1080p|Magnet(A)",
            "Dune.2021.1080p.WEBRip",
            Some(2021),
            MediaKind::ExternalRef,
            "Stream",
        );
        v1.id = "Dune.2021.1080p.WEBRip|Magnet(a)".to_string();
        let mut v2 = v1.clone();
        v2.id = "Dune.2021.1080p.WEBRip|Magnet(b)".to_string();
        let merged = merge_search_results(Vec::new(), vec![v1, v2], Vec::new());
        assert_eq!(merged.len(), 2, "torrent variants within one source stay");

        // ...but the same film as a local copy collapses the stream hit.
        let local = vec![local_ref("/lib/Dune (2021).mkv", "Dune", Some(2021))];
        let stream = vec![media(
            "stream-1",
            "Dune.2021.1080p.WEBRip",
            Some(2021),
            MediaKind::ExternalRef,
            "Stream",
        )];
        let merged = merge_search_results(local, stream, Vec::new());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].source_label, "Local Library");
    }

    #[test]
    fn merge_orders_local_then_stream_then_catalog() {
        let local = vec![local_ref("/lib/A.mkv", "Alpha", Some(2020))];
        let catalog = vec![media(
            "s1",
            "Bravo Release",
            Some(2020),
            MediaKind::ExternalRef,
            "Stream",
        )];
        let tmdb = vec![tmdb_ref(1, "Charlie", Some(2020), false)];
        let merged = merge_search_results(local, catalog, tmdb);
        let labels: Vec<&str> = merged.iter().map(|m| m.source_label.as_str()).collect();
        assert_eq!(labels, ["Local Library", "Stream", "Catalog"]);
    }

    #[test]
    fn merge_keeps_distinct_episodes_and_movie_tv_namesakes() {
        let mut e1 = local_ref("/lib/Show.S01E01.mkv", "Show", Some(2020));
        e1.episode_label = Some("S01E01".to_string());
        e1.kind = MediaKind::Episode;
        let mut e2 = local_ref("/lib/Show.S01E02.mkv", "Show", Some(2020));
        e2.episode_label = Some("S01E02".to_string());
        e2.kind = MediaKind::Episode;
        let merged = merge_search_results(vec![e1, e2], Vec::new(), Vec::new());
        assert_eq!(merged.len(), 2);

        // Same title, movie vs TV: different families, both stay.
        let local = vec![local_ref("/lib/Dune (2021).mkv", "Dune", Some(2021))];
        let tmdb = vec![tmdb_ref(999, "Dune", Some(2021), true)];
        let merged = merge_search_results(local, Vec::new(), tmdb);
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn grouping_orders_local_stream_catalog_and_preserves_within_order() {
        let results = vec![
            tmdb_ref(2, "Charlie", Some(2020), false),
            local_ref("/lib/A.mkv", "Alpha", Some(2020)),
            media("s1", "Bravo", Some(2020), MediaKind::ExternalRef, "Stream"),
            media(
                "c1",
                "Delta Archive",
                Some(2019),
                MediaKind::Movie,
                "Catalog",
            ),
            local_ref("/lib/B.mkv", "Beta", Some(2020)),
            tmdb_ref(1, "Echo", Some(2020), false),
        ];
        let groups = group_search_results(&results);
        let labels: Vec<&str> = groups.iter().map(|g| g.label).collect();
        assert_eq!(labels, ["Local", "Stream", "Catalog"]);
        let titles =
            |g: &super::SearchGroup| g.items.iter().map(|m| m.title.clone()).collect::<Vec<_>>();
        assert_eq!(
            titles(&groups[0]),
            ["Alpha".to_string(), "Beta".to_string()]
        );
        assert_eq!(titles(&groups[1]), ["Bravo".to_string()]);
        // Archive-engine Catalog rows precede TMDB Catalog rows (stable).
        assert_eq!(
            titles(&groups[2]),
            [
                "Charlie".to_string(),
                "Delta Archive".to_string(),
                "Echo".to_string()
            ]
        );
    }

    #[test]
    fn grouping_single_group_and_empty_input() {
        assert_eq!(group_search_results(&[]), Vec::<SearchGroup>::new());
        let results = vec![local_ref("/lib/A.mkv", "Alpha", Some(2020))];
        let groups = group_search_results(&results);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].label, "Local");
        assert_eq!(groups[0].items.len(), 1);
        // Unknown source labels fall into the Catalog group, never vanish.
        let results = vec![media("x", "X", None, MediaKind::Generic, "Direct")];
        let groups = group_search_results(&results);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].label, "Catalog");
    }
}
