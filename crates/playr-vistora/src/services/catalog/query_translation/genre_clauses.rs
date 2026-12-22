use super::grammar::{kind_of_core, token_core};
use super::structured::StructuredQuery;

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

pub(super) fn apply_genres(
    rest: &[String],
    genre_vocab: &[String],
    query: &mut StructuredQuery,
) -> Vec<bool> {
    let science_fiction = genre_vocab
        .iter()
        .find(|name| playr::backend::normalize(name) == "science fiction")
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

pub(super) fn apply_kinds(
    rest_cores: &[String],
    consumed: &mut [bool],
    query: &mut StructuredQuery,
) {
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
