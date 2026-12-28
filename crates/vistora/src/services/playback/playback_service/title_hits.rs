use super::super::title_match::{hit_matches_title, title_match_key};
use playr::backend::search::episode_tier;

fn leading_number(text: &str) -> Option<(u32, &str)> {
    let end = text
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(text.len());
    if end == 0 {
        return None;
    }
    let value = text[..end].parse().ok()?;
    Some((value, &text[end..]))
}

fn title_covers_season(title: &str, wanted: u32) -> bool {
    let lower = title.to_ascii_lowercase();
    if [
        "complete series",
        "complete collection",
        "all seasons",
        "entire series",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
    {
        return true;
    }
    for (index, _) in lower.match_indices('s') {
        if index > 0 && lower.as_bytes()[index - 1].is_ascii_alphanumeric() {
            continue;
        }
        let Some((start, rest)) = leading_number(&lower[index + 1..]) else {
            continue;
        };
        let Some(rest) = rest.strip_prefix('-') else {
            continue;
        };
        let rest = rest.strip_prefix('s').unwrap_or(rest);
        if let Some((end, _)) = leading_number(rest)
            && start <= wanted
            && wanted <= end
        {
            return true;
        }
    }
    for keyword in ["seasons", "season"] {
        if let Some(position) = lower.find(keyword) {
            let rest =
                lower[position + keyword.len()..].trim_start_matches([' ', '.', '_', '-', ':']);
            let Some((start, rest)) = leading_number(rest) else {
                continue;
            };
            let rest = rest.trim_start_matches([' ', '-']);
            let rest = rest
                .strip_prefix("to ")
                .or_else(|| rest.strip_prefix("to"))
                .unwrap_or(rest);
            let rest = rest
                .strip_prefix('s')
                .unwrap_or(rest)
                .trim_start_matches(' ');
            if let Some((end, _)) = leading_number(rest)
                && start <= wanted
                && wanted <= end
            {
                return true;
            }
        }
    }
    false
}

fn hit_conflicts_with_request(
    hit: &playr::backend::search::Hit,
    season: Option<u32>,
    episode: Option<u32>,
) -> bool {
    let Some(wanted_season) = season else {
        return false;
    };
    let Some(hit_season) = hit.season else {
        return false;
    };
    let covers_season = hit.is_pack
        && hit.episode.is_none()
        && hit_season <= wanted_season
        && (hit.episode_end.is_some_and(|end| end >= wanted_season)
            || title_covers_season(&hit.title, wanted_season));
    if hit_season != wanted_season {
        return !covers_season;
    }
    let Some(wanted_episode) = episode else {
        return false;
    };
    match (hit.episode, hit.episode_end) {
        (None, _) => false,
        (Some(hit_episode), None) => hit_episode != wanted_episode,
        (Some(start), Some(end)) => !(start..=end).contains(&wanted_episode),
    }
}

fn title_hit_rank(
    hit: &playr::backend::search::Hit,
    season: Option<u32>,
    episode: Option<u32>,
) -> u8 {
    let Some(season) = season else {
        return 0;
    };
    let rank = episode_tier(hit, season, episode);
    if episode.is_none()
        && rank > 1
        && hit.is_pack
        && hit.episode.is_none()
        && hit.season.is_some_and(|start| start <= season)
        && title_covers_season(&hit.title, season)
    {
        1
    } else {
        rank
    }
}

pub(super) fn order_title_hits(
    hits: &mut Vec<playr::backend::search::Hit>,
    season: Option<u32>,
    episode: Option<u32>,
) {
    if season.is_some() {
        hits.retain(|hit| !hit_conflicts_with_request(hit, season, episode));
    }
    let has_seeded = hits.iter().any(|hit| hit.seeds > 0);
    hits.sort_by_key(|hit| {
        let episode_rank = title_hit_rank(hit, season, episode);
        let seed_tier = u8::from(has_seeded && hit.seeds <= 0);
        (episode_rank, seed_tier)
    });
}

pub(super) fn prepare_title_hits(
    hits: &mut Vec<playr::backend::search::Hit>,
    query: &str,
    season: Option<u32>,
    episode: Option<u32>,
) {
    let Some(wanted) = title_match_key(query) else {
        hits.clear();
        return;
    };
    hits.retain(|hit| hit_matches_title(hit, &wanted));
    order_title_hits(hits, season, episode);
}
