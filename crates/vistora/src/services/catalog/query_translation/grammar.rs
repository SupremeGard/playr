use super::genre_clauses::{apply_genres, apply_kinds};
use super::structured::{QueryKind, StructuredQuery};

pub(super) fn token_core(token: &str) -> String {
    token
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

fn year_of_core(core: &str) -> Option<i64> {
    if core.len() == 4 && core.bytes().all(|b| b.is_ascii_digit()) {
        let year = core.parse::<i64>().ok()?;
        (1900..=2099).contains(&year).then_some(year)
    } else {
        None
    }
}

fn decade_of_core(core: &str) -> Option<i64> {
    let digits = core.strip_suffix('s')?;
    let year = year_of_core(digits)?;
    (year % 10 == 0).then_some(year)
}

fn range_of_core(core: &str) -> Option<(i64, i64)> {
    let (left, right) = core.split_once('-')?;
    let (a, b) = (year_of_core(left)?, year_of_core(right)?);
    Some(if a <= b { (a, b) } else { (b, a) })
}

pub(super) fn kind_of_core(core: &str) -> Option<QueryKind> {
    match core {
        "movie" | "movies" | "film" | "films" => Some(QueryKind::Movie),
        "series" | "tv" | "show" | "shows" => Some(QueryKind::Series),
        _ => None,
    }
}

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
        || playr::backend::release::parse(token).season.is_some()
}

fn person_marker_at(cores: &[String], index: usize) -> Option<usize> {
    match cores.get(index).map(String::as_str) {
        Some("with" | "starring") => Some(1),
        Some("directed") if cores.get(index + 1).map(String::as_str) == Some("by") => Some(2),
        _ => None,
    }
}

fn next_significant(tokens: &[String], consumed: &[bool], from: usize) -> Option<usize> {
    (from..tokens.len()).find(|&i| !consumed[i] && !token_core(&tokens[i]).is_empty())
}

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
        if let Some(year) = year_of_core(&core)
            && let Some((next, from, to)) = detached_range_at(tokens, cores, consumed, index, year)
        {
            set_year_from(query, from);
            set_year_to(query, to);
            for slot in &mut consumed[index..next] {
                *slot = true;
            }
            index = next;
            continue;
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

fn episode_rest(working: &[String], query: &mut StructuredQuery) -> Vec<String> {
    let working_text = working.join(" ");
    let (episode_text, season, episode) = playr::backend::release::query_episode(&working_text);
    query.season = season;
    query.episode = episode;
    if season.is_some() || episode.is_some() {
        episode_text
            .split_whitespace()
            .filter(|token| {
                let info = playr::backend::release::parse(token);
                info.season.is_none() && info.episode.is_none()
            })
            .map(ToString::to_string)
            .collect()
    } else {
        working.to_vec()
    }
}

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
