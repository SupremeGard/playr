use std::collections::{HashMap, HashSet};

use super::super::super::super::{MediaKind, MediaRef, episode_label};
use super::super::signals::{RatingSignal, WatchedSignal, WatchlistSignal};
use super::categorize::{genre_keys, kind_family};
use super::scoring::MAX_SIGNAL_WEIGHT;

pub(super) struct EffectiveSignal {
    pub(super) title: String,
    pub(super) genres: Vec<String>,
    pub(super) genre_set: HashSet<String>,
    pub(super) weight: usize,
    pub(super) played_at: u64,
    pub(super) family: Option<bool>,
}

pub(super) fn signal_weight(signal: &WatchedSignal) -> usize {
    if signal.play_count == 0 {
        1
    } else {
        usize::try_from(signal.play_count.min(MAX_SIGNAL_WEIGHT)).unwrap_or(1)
    }
}

pub(super) fn effective_history_signals(history: &[WatchedSignal]) -> Vec<EffectiveSignal> {
    let mut out: Vec<EffectiveSignal> = Vec::new();
    let mut series_index: HashMap<String, usize> = HashMap::new();
    for signal in history {
        let weight = signal_weight(signal);
        let family = kind_family(signal.kind);
        if signal.kind == MediaKind::Episode {
            let series_key = playr::backend::normalize(&signal.title);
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

pub(super) fn best_anchor<'a>(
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

pub(super) fn best_signal_anchor<'a>(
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

pub(super) fn overlap_sum(
    key_sets: &[HashSet<String>],
    candidate_genres: &HashSet<String>,
) -> usize {
    key_sets
        .iter()
        .map(|set| set.intersection(candidate_genres).count())
        .sum()
}

pub(super) fn candidate_recency(
    effective: &[EffectiveSignal],
    candidate_genres: &HashSet<String>,
) -> u64 {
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

pub(super) fn candidate_episode_coords(media: &MediaRef) -> Option<(u32, u32)> {
    media
        .episode_label
        .as_deref()
        .and_then(episode_label::episode_coords)
}

pub(super) fn is_continue_episode(
    history: &[WatchedSignal],
    media: &MediaRef,
    coords: (u32, u32),
) -> bool {
    let series_key = playr::backend::normalize(&media.title);
    let mut series_seen = false;
    for signal in history {
        if signal.kind != MediaKind::Episode
            || playr::backend::normalize(&signal.title) != series_key
        {
            continue;
        }
        series_seen = true;
        if signal
            .episode_label
            .as_deref()
            .and_then(episode_label::episode_coords)
            == Some(coords)
        {
            return false;
        }
    }
    series_seen
}

pub(super) fn continue_recency(history: &[WatchedSignal], media: &MediaRef) -> u64 {
    let series_key = playr::backend::normalize(&media.title);
    history
        .iter()
        .filter(|signal| {
            signal.kind == MediaKind::Episode
                && playr::backend::normalize(&signal.title) == series_key
        })
        .map(|signal| signal.played_at)
        .max()
        .unwrap_or(0)
}

pub(super) fn watchlist_blocks_continue(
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
            && signal
                .episode_label
                .as_deref()
                .and_then(episode_label::episode_coords)
                .is_none_or(|saved| saved == coords)
    })
}

pub(super) fn is_disliked_title(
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

pub(super) fn title_or_tmdb_matches(
    signal_title: &str,
    signal_tmdb: Option<&str>,
    candidate_title: &str,
    candidate_tmdb: Option<&str>,
) -> bool {
    match (signal_tmdb.map(str::trim), candidate_tmdb.map(str::trim)) {
        (Some(saved), Some(candidate)) if !saved.is_empty() && !candidate.is_empty() => {
            saved == candidate
        }
        _ => playr::backend::normalize(signal_title) == playr::backend::normalize(candidate_title),
    }
}
