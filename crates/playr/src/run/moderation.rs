use crate::cli::Cli;
use crate::error::{Error, Result};
use crate::media::{is_existing_path, is_magnet, is_url};
use crate::search::Hit;
use crate::ytdlp::Probe;

pub(super) fn percent_decode_minimal(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' if plus_as_space => {
                decoded.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    decoded.push(byte);
                    index += 3;
                } else {
                    decoded.push(bytes[index]);
                    index += 1;
                }
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}
pub(super) fn magnet_dn(magnet: &str) -> Option<String> {
    magnet
        .split('?')
        .nth(1)?
        .split('&')
        .find_map(|param| {
            let (key, value) = param.split_once('=')?;
            key.eq_ignore_ascii_case("dn")
                .then(|| percent_decode_minimal(value, true))
        })
        .filter(|name| !name.trim().is_empty())
}
pub(super) fn magnet_tracker_hosts(magnet: &str) -> Vec<String> {
    let Some(query) = magnet.split('?').nth(1) else {
        return Vec::new();
    };
    query
        .split('&')
        .filter_map(|param| {
            let (key, value) = param.split_once('=')?;
            key.eq_ignore_ascii_case("tr")
                .then(|| percent_decode_minimal(value, false))
        })
        .filter_map(|tracker| host_from_url(&tracker))
        .collect()
}
pub(super) fn host_from_url(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = authority.strip_prefix('[').map_or_else(
        || authority.split(':').next().unwrap_or(authority),
        |bracketed| bracketed.split(']').next().unwrap_or(bracketed),
    );
    (!host.is_empty()).then(|| host.to_string())
}
pub(super) fn url_path_tail(url: &str, count: usize) -> Vec<String> {
    if count == 0 {
        return Vec::new();
    }
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = after_scheme
        .split_once('/')
        .map_or("", |(_, path)| path)
        .split(['?', '#'])
        .next()
        .unwrap_or("");
    let mut segments: Vec<String> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| percent_decode_minimal(segment, false))
        .collect();
    let excess = segments.len().saturating_sub(count);
    segments.drain(..excess);
    segments
}
pub(super) fn url_path_all(url: &str) -> Vec<String> {
    url_path_tail(url, usize::MAX)
}
pub(super) fn url_query_fragment_texts(url: &str) -> Vec<String> {
    let query = url
        .split_once('?')
        .map(|(_, rest)| rest.split_once('#').map_or(rest, |(query, _)| query));
    let fragment = url.split_once('#').map(|(_, rest)| rest);
    let mut texts = Vec::new();
    for raw in [query, fragment].into_iter().flatten() {
        let decoded = percent_decode_minimal(raw, true);
        let joined = decoded
            .split(|c: char| !c.is_alphanumeric())
            .filter(|token| !token.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !joined.is_empty() {
            texts.push(joined);
        }
    }
    texts
}
pub(super) fn url_moderation_texts(url: &str) -> Vec<String> {
    let mut texts = Vec::new();
    let segments = url_path_all(url);
    if !segments.is_empty() {
        texts.push(segments.join(" "));
    }
    texts.extend(url_query_fragment_texts(url));
    texts
}
pub(super) fn local_path_texts(path: &str) -> Vec<String> {
    let path = std::path::Path::new(path);
    let mut texts = Vec::new();
    if let Some(stem) = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        && !stem.is_empty()
    {
        texts.push(stem);
    }
    if let Some(parent) = path
        .parent()
        .and_then(std::path::Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        && !parent.is_empty()
    {
        texts.push(parent);
    }
    texts
}
pub(super) fn target_moderation_texts(target: &str) -> Option<(Vec<String>, Vec<String>)> {
    if is_magnet(target) {
        return Some((
            magnet_dn(target).into_iter().collect(),
            magnet_tracker_hosts(target),
        ));
    }
    if is_existing_path(target) {
        return Some((local_path_texts(target), Vec::new()));
    }
    if is_url(target) {
        return Some((
            url_moderation_texts(target),
            host_from_url(target).into_iter().collect(),
        ));
    }
    None
}
pub(super) fn moderation_detail_for_texts(titles: &[String], sources: &[String]) -> Option<String> {
    use crate::moderation::Verdict;

    for source in sources {
        if crate::moderation::is_source_blocked(source) {
            return Some(format!("source \"{source}\""));
        }
    }
    if titles.is_empty() {
        return None;
    }
    let source_options: Vec<Option<&str>> = if sources.is_empty() {
        vec![None]
    } else {
        sources.iter().map(|source| Some(source.as_str())).collect()
    };
    for (index, title) in titles.iter().enumerate() {
        let extra: Vec<&str> = titles
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, text)| text.as_str())
            .collect();
        for source in &source_options {
            if crate::moderation::check(title, &extra, *source) != Verdict::Allow {
                return Some(source.map_or_else(
                    || format!("\"{title}\""),
                    |source| format!("\"{title}\" from {source}"),
                ));
            }
        }
    }
    None
}
pub(crate) fn ensure_target_allowed(cli: &Cli, target: &str) -> Result<()> {
    if crate::moderation::effective_allow_adult(cli.allow_adult) {
        return Ok(());
    }
    let Some((titles, sources)) = target_moderation_texts(target) else {
        return Ok(());
    };
    moderation_detail_for_texts(&titles, &sources)
        .map_or(Ok(()), |detail| Err(Error::ModerationBlocked { detail }))
}
pub(super) fn source_url_texts(source_url: &str) -> Vec<String> {
    if is_magnet(source_url) {
        magnet_dn(source_url).into_iter().collect()
    } else if is_url(source_url) {
        url_moderation_texts(source_url)
    } else {
        url_path_tail(source_url, 1)
    }
}
pub(super) fn resolved_moderation_detail(
    allow_adult: bool,
    resolved_url: &str,
    resolved_title: Option<&str>,
) -> Option<String> {
    if allow_adult {
        return None;
    }
    let mut titles = Vec::new();
    let mut sources = Vec::new();
    if let Some(title) = resolved_title.filter(|title| !title.trim().is_empty()) {
        titles.push(title.to_string());
    }
    if is_magnet(resolved_url) {
        titles.extend(magnet_dn(resolved_url));
        sources.extend(magnet_tracker_hosts(resolved_url));
    } else if is_url(resolved_url) {
        titles.extend(url_moderation_texts(resolved_url));
        sources.extend(host_from_url(resolved_url));
    } else if is_existing_path(resolved_url) {
        titles.extend(local_path_texts(resolved_url));
    } else if !resolved_url.trim().is_empty() {
        titles.push(resolved_url.to_string());
    }
    moderation_detail_for_texts(&titles, &sources)
}
pub(super) fn ensure_resolved_allowed(
    cli: &Cli,
    resolved_url: &str,
    resolved_title: Option<&str>,
) -> Result<()> {
    let allow_adult = crate::moderation::effective_allow_adult(cli.allow_adult);
    resolved_moderation_detail(allow_adult, resolved_url, resolved_title)
        .map_or(Ok(()), |detail| Err(Error::ModerationBlocked { detail }))
}
pub(super) fn ensure_resolved_urls_allowed(cli: &Cli, resolved_urls: &[String]) -> Result<()> {
    if resolved_urls.is_empty() {
        return Err(Error::ModerationBlocked {
            detail: "empty merged stream resolution".to_string(),
        });
    }
    for url in resolved_urls {
        ensure_resolved_allowed(cli, url, None)?;
    }
    Ok(())
}
pub(super) fn ensure_probe_allowed(cli: &Cli, probe: &Probe) -> Result<()> {
    match probe {
        Probe::Single(url) => ensure_resolved_allowed(cli, url, None),
        Probe::Merge(urls) => ensure_resolved_urls_allowed(cli, urls),
    }
}
#[cfg(any(feature = "frontend-api", test))]
pub(crate) fn ensure_probe_metadata_allowed(
    cli: &Cli,
    probe: &Probe,
    resolved_title: Option<&str>,
) -> Result<()> {
    ensure_probe_allowed(cli, probe)?;
    let Some(title) = resolved_title.filter(|title| !title.trim().is_empty()) else {
        return Ok(());
    };
    match probe {
        Probe::Single(url) => ensure_resolved_allowed(cli, url, Some(title)),
        Probe::Merge(urls) => {
            for url in urls {
                ensure_resolved_allowed(cli, url, Some(title))?;
            }
            Ok(())
        }
    }
}
#[cfg(any(feature = "frontend-api", test))]
pub(crate) fn ensure_output_file_allowed(
    cli: &Cli,
    relative_path: &std::path::Path,
    resolved_title: Option<&str>,
) -> Result<()> {
    let allow_adult = crate::moderation::effective_allow_adult(cli.allow_adult);
    if allow_adult {
        return Ok(());
    }
    let mut titles: Vec<String> = Vec::new();
    if let Some(title) = resolved_title.filter(|title| !title.trim().is_empty()) {
        titles.push(title.to_string());
    }
    if let Some(name) = relative_path.file_name() {
        let name = name.to_string_lossy();
        if !name.trim().is_empty() && !titles.iter().any(|title| title == name.as_ref()) {
            titles.push(name.into_owned());
        }
    }
    if let Some(stem) = relative_path.file_stem() {
        let stem = stem.to_string_lossy();
        if !stem.trim().is_empty() && !titles.iter().any(|title| title == stem.as_ref()) {
            titles.push(stem.into_owned());
        }
    }
    moderation_detail_for_texts(&titles, &[])
        .map_or(Ok(()), |detail| Err(Error::ModerationBlocked { detail }))
}
pub(super) fn gate_probe(cli: &Cli, probe: Result<Probe>) -> Result<()> {
    ensure_probe_allowed(cli, &probe?)
}
pub(super) fn log_chosen_source(hit: &Hit, source: &crate::search::Source) {
    eprintln!(
        "playr: matched \"{}\" ({})",
        hit.describe(),
        hit.source_log_line(source)
    );
}
pub(super) fn hit_moderation_detail(
    allow_adult: bool,
    hit: &Hit,
    source_url: &str,
) -> Option<String> {
    use crate::moderation::Verdict;

    if allow_adult {
        return None;
    }
    if crate::moderation::check_hit(hit) != Verdict::Allow {
        return Some(format!("\"{}\"", hit.title));
    }
    let mut titles = vec![hit.title.clone()];
    titles.extend(source_url_texts(source_url));
    let sources: Vec<String> = if is_magnet(source_url) {
        magnet_tracker_hosts(source_url)
    } else {
        host_from_url(source_url).into_iter().collect()
    };
    moderation_detail_for_texts(&titles, &sources)
}

#[cfg(test)]
mod tests;
