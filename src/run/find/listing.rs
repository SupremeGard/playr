//! Listing and JSON formatting for `playr find`.

use crate::search::Hit;
use tracing::debug;

/// Print the matches for `--list` (text lines) or `--json` (one
/// compact JSON object). Best-effort TVMaze episode-title enrichment:
/// one show search per distinct clean title and one episode fetch per
/// show, cached for the length of this listing. Any failure leaves
/// the line exactly as it was (see `list_line`).
pub(in crate::run) fn print_listing(
    query: &str,
    season: Option<u32>,
    episode: Option<u32>,
    hits: &[Hit],
    json: bool,
) {
    let mut shows: std::collections::HashMap<String, Option<crate::tvmaze::ShowRef>> =
        std::collections::HashMap::new();
    let mut episodes_by_id: std::collections::HashMap<u64, Vec<crate::tvmaze::EpisodeInfo>> =
        std::collections::HashMap::new();
    if json {
        let enriched: Vec<(Hit, Option<String>)> = hits
            .iter()
            .map(|hit| {
                let episode_title = episode_title_for_hit(hit, &mut shows, &mut episodes_by_id);
                (hit.clone(), episode_title)
            })
            .collect();
        println!("{}", hits_json(query, season, episode, &enriched));
        return;
    }
    for (index, hit) in hits.iter().enumerate() {
        let episode_title = episode_title_for_hit(hit, &mut shows, &mut episodes_by_id);
        println!("{}", list_line(index + 1, hit, episode_title.as_deref()));
    }
}

/// One `--list` line: the hit's description, plus its TVMaze episode
/// title in quotes when one resolved. Unresolved hits (movies, packs,
/// TVMaze misses or failures) keep the plain format unchanged.
fn list_line(index: usize, hit: &Hit, episode_title: Option<&str>) -> String {
    episode_title.map_or_else(
        || format!("{index:>2}. {}", hit.describe()),
        |title| format!("{index:>2}. {} — \"{title}\"", hit.describe()),
    )
}

/// One compact JSON object for `find --list --json`: the effective
/// query/season/episode plus every match in ranked order. `hits`
/// pairs each hit with its already-resolved TVMaze episode title, so
/// this stays a pure builder with no I/O. Unused source fields are
/// null; archive hits report the engine as `Archive`.
fn hits_json(
    query: &str,
    season: Option<u32>,
    episode: Option<u32>,
    hits: &[(Hit, Option<String>)],
) -> String {
    use crate::search::HitSource;

    let matches: Vec<serde_json::Value> = hits
        .iter()
        .enumerate()
        .map(|(index, (hit, episode_title))| {
            let (source, engine, magnet, page_url, identifier) = match &hit.source {
                HitSource::Magnet { magnet, engine } => (
                    "magnet",
                    engine.to_string(),
                    Some(magnet.clone()),
                    None,
                    None,
                ),
                HitSource::Page { url, engine } => {
                    ("page", engine.to_string(), None, Some(url.clone()), None)
                }
                HitSource::Archive { identifier } => (
                    "archive",
                    "Archive".to_string(),
                    None,
                    None,
                    Some(identifier.clone()),
                ),
            };
            serde_json::json!({
                "index": i64::try_from(index + 1).unwrap_or(i64::MAX),
                "title": hit.title,
                "describe": hit.describe(),
                "episode_title": episode_title,
                "year": hit.year,
                "season": hit.season,
                "episode": hit.episode,
                "episode_end": hit.episode_end,
                "is_pack": hit.is_pack,
                "quality": hit.quality,
                "seeds": hit.seeds,
                "downloads": hit.downloads,
                "source": source,
                "engine": engine,
                "magnet": magnet,
                "page_url": page_url,
                "identifier": identifier,
            })
        })
        .collect();
    serde_json::json!({
        "query": query,
        "season": season,
        "episode": episode,
        "matches": matches,
    })
    .to_string()
}

/// The clean series title for a hit, for TVMaze lookups: the release
/// name's parsed clean title, falling back to the raw hit title.
fn clean_title_from_hit(hit: &Hit) -> String {
    let parsed = crate::release::parse(&hit.title);
    if parsed.clean_title.is_empty() {
        hit.title.clone()
    } else {
        parsed.clean_title
    }
}

/// Resolve a hit's episode title via TVMaze, best-effort: only hits
/// carrying both a season and an episode are looked up. `shows` caches
/// one search per distinct clean title and `episodes_by_id` one fetch
/// per show id (failures are cached as misses, logged at `debug!`, so
/// a listing never fails or stalls on TVMaze).
fn episode_title_for_hit(
    hit: &Hit,
    shows: &mut std::collections::HashMap<String, Option<crate::tvmaze::ShowRef>>,
    episodes_by_id: &mut std::collections::HashMap<u64, Vec<crate::tvmaze::EpisodeInfo>>,
) -> Option<String> {
    let (season, episode) = (hit.season?, hit.episode?);
    let clean = clean_title_from_hit(hit);
    if clean.trim().is_empty() {
        return None;
    }
    let show = shows
        .entry(clean.clone())
        .or_insert_with(|| match crate::tvmaze::search_show(&clean) {
            Ok(found) => found,
            Err(error) => {
                debug!(%error, title = %clean, "tvmaze lookup failed; listing without episode title");
                None
            }
        })
        .clone()?;
    let episodes = episodes_by_id.entry(show.id).or_insert_with(|| {
        match crate::tvmaze::episodes(show.id) {
            Ok(fetched) => fetched,
            Err(error) => {
                debug!(%error, show_id = show.id, "tvmaze episode list failed; listing without episode title");
                Vec::new()
            }
        }
    });
    crate::tvmaze::episode_title(episodes, season, episode).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_line_appends_episode_title_only_when_resolved() {
        use crate::search::HitSource;
        let hit = |title: &str, season: Option<u32>, episode: Option<u32>| Hit {
            title: title.to_string(),
            year: None,
            downloads: 0,
            seeds: 42,
            quality: Some(1080),
            season,
            episode,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source: HitSource::Archive {
                identifier: "x".to_string(),
            },
        };
        let episode_hit = hit("Breaking Bad S01E02 1080p WEBRip", Some(1), Some(2));
        // Resolved: title suffix after the unchanged description.
        assert_eq!(
            list_line(1, &episode_hit, Some("Cat's in the Bag…")),
            " 1. Breaking Bad S01E02 1080p WEBRip — \"Cat's in the Bag…\""
        );
        // Unresolved episode hit and movie hit: exact plain format.
        assert_eq!(
            list_line(1, &episode_hit, None),
            " 1. Breaking Bad S01E02 1080p WEBRip"
        );
        let movie = hit("Sintel (2010)", None, None);
        assert_eq!(list_line(2, &movie, None), " 2. Sintel (2010)");
        // TVMaze lookups key on the clean series title.
        assert_eq!(clean_title_from_hit(&episode_hit), "Breaking Bad");
        assert_eq!(clean_title_from_hit(&movie), "Sintel");
    }

    #[test]
    fn hits_json_maps_every_hit_source() {
        use crate::error::Engine;
        use crate::search::HitSource;

        let base = |title: &str| Hit {
            title: title.to_string(),
            year: Some(2010),
            downloads: 7,
            seeds: 42,
            quality: Some(1080),
            season: Some(1),
            episode: Some(2),
            episode_end: Some(3),
            is_pack: true,
            source_name: None,
            source: HitSource::Archive {
                identifier: "unused".to_string(),
            },
        };
        let mut magnet_hit = base("Magnet Film");
        magnet_hit.source = HitSource::Magnet {
            magnet: "magnet:?xt=urn:btih:abc".to_string(),
            engine: Engine::Knaben,
        };
        let mut page_hit = base("Page Film");
        page_hit.source = HitSource::Page {
            url: "https://1337x.example/page".to_string(),
            engine: Engine::X1337,
        };
        let mut archive_hit = base("Sintel");
        archive_hit.source = HitSource::Archive {
            identifier: "sintel".to_string(),
        };

        let text = hits_json(
            "sintel",
            Some(2),
            Some(5),
            &[
                (magnet_hit, Some("Episode Title".to_string())),
                (page_hit, None),
                (archive_hit, None),
            ],
        );
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("hits_json emits valid JSON");
        // Effective season/episode pass through untouched (they differ
        // from the per-hit values on purpose).
        assert_eq!(value["query"], "sintel");
        assert_eq!(value["season"], 2);
        assert_eq!(value["episode"], 5);

        let matches = value["matches"].as_array().expect("matches array");
        assert_eq!(matches.len(), 3);

        let magnet = &matches[0];
        assert_eq!(magnet["index"], 1);
        assert_eq!(magnet["title"], "Magnet Film");
        assert_eq!(magnet["episode_title"], "Episode Title");
        assert_eq!(magnet["year"], 2010);
        assert_eq!(magnet["season"], 1);
        assert_eq!(magnet["episode"], 2);
        assert_eq!(magnet["episode_end"], 3);
        assert_eq!(magnet["is_pack"], true);
        assert_eq!(magnet["quality"], 1080);
        assert_eq!(magnet["seeds"], 42);
        assert_eq!(magnet["downloads"], 7);
        assert_eq!(magnet["source"], "magnet");
        assert_eq!(magnet["engine"], "Knaben");
        assert_eq!(magnet["magnet"], "magnet:?xt=urn:btih:abc");
        assert!(magnet["page_url"].is_null());
        assert!(magnet["identifier"].is_null());

        let page = &matches[1];
        assert_eq!(page["index"], 2);
        assert_eq!(page["source"], "page");
        assert_eq!(page["engine"], "1337x");
        assert_eq!(page["page_url"], "https://1337x.example/page");
        assert!(page["magnet"].is_null());
        assert!(page["identifier"].is_null());
        assert!(page["episode_title"].is_null());

        let archive = &matches[2];
        assert_eq!(archive["index"], 3);
        assert_eq!(archive["source"], "archive");
        assert_eq!(archive["engine"], "Archive");
        assert_eq!(archive["identifier"], "sintel");
        assert!(archive["magnet"].is_null());
        assert!(archive["page_url"].is_null());
    }

    #[test]
    fn hits_json_emits_nulls_for_absent_optionals() {
        use crate::search::HitSource;

        let hit = Hit {
            title: "Sintel".to_string(),
            year: None,
            downloads: 0,
            seeds: 0,
            quality: None,
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source: HitSource::Archive {
                identifier: "sintel".to_string(),
            },
        };
        let text = hits_json("Sintel", None, None, &[(hit, None)]);
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("hits_json emits valid JSON");
        assert!(value["season"].is_null());
        assert!(value["episode"].is_null());
        let match_value = &value["matches"][0];
        assert!(match_value["episode_title"].is_null());
        assert!(match_value["year"].is_null());
        assert!(match_value["season"].is_null());
        assert!(match_value["episode"].is_null());
        assert!(match_value["episode_end"].is_null());
        assert!(match_value["quality"].is_null());
        assert_eq!(match_value["is_pack"], false);
        assert_eq!(match_value["seeds"], 0);
        assert_eq!(match_value["downloads"], 0);
        assert_eq!(
            match_value["describe"], match_value["title"],
            "an archive hit's describe carries no engine tags"
        );
    }
}
