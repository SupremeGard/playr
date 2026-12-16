//! URL/magnet moderation text extraction and fail-closed gates.

use crate::cli::Cli;
use crate::error::{Error, Result};
use crate::media::{is_existing_path, is_magnet, is_url};
use crate::search::Hit;
use crate::ytdlp::Probe;

/// Minimal percent-decoding for moderation texts: `%XX` hex byte
/// sequences decode to that byte, a literal `+` becomes a space only
/// when `plus_as_space` holds (magnet `dn=` values), and invalid `%`
/// sequences pass through unchanged. The result is lossy UTF-8.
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
/// The percent-decoded `dn=` display name of a magnet link, when it
/// carries one.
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
/// The host of every `tr=` tracker in a magnet link, in order. Tracker
/// values are percent-decoded first (magnets usually encode them), then
/// the host is the substring between `://` and the next `:` or `/`
/// (see [`host_from_url`]).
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
/// The host substring of a URL: between `://` and the next `:`, `/`,
/// `?` or `#`, with any `user@` prefix stripped. A bracketed IPv6
/// literal keeps its brackets' contents whole.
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
/// The last `count` percent-decoded path segments of a URL (query and
/// fragment dropped). A URL with no path yields no segments.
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
/// Every percent-decoded path segment of a URL, in order (see
/// [`url_path_tail`]).
pub(super) fn url_path_all(url: &str) -> Vec<String> {
    url_path_tail(url, usize::MAX)
}
/// The moderation texts carried by a URL's query and fragment: each is
/// percent-decoded (`+` as space, as in a query), then split on
/// non-alphanumeric boundaries into one space-joined token text, which
/// is the tokenization the classifier's normalize step expects. A URL
/// with neither yields no texts; a query/fragment of pure punctuation
/// yields none either (no classifiable token).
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
/// The moderation title texts of a URL: all of its percent-decoded
/// path segments joined into one text (so adult terms and phrases in
/// any segment — not just the last two — are classified, including
/// phrases spanning a segment boundary), plus the query and fragment
/// token texts (see [`url_query_fragment_texts`]). A path whose
/// joined text has no alphanumeric token stays a text, so the
/// classifier's fail-closed `Uncertain` blocks it rather than
/// carrying no evidence at all.
pub(super) fn url_moderation_texts(url: &str) -> Vec<String> {
    let mut texts = Vec::new();
    let segments = url_path_all(url);
    if !segments.is_empty() {
        texts.push(segments.join(" "));
    }
    texts.extend(url_query_fragment_texts(url));
    texts
}
/// Moderation texts for a local path: the file stem, plus the parent
/// directory name when there is one.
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
/// The `(titles, sources)` moderation texts for a direct target, by
/// kind: a magnet checks its decoded `dn=` name and each tracker host;
/// an existing local path checks its file stem plus parent directory
/// name; a URL checks all of its path segments, its query and its
/// fragment (see [`url_moderation_texts`]) and its host. Anything else
/// (a bare title) returns `None`: the caller skips the early gate and
/// the find/serve loop's chosen-hit check is the gate instead.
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
/// The detail for a [`Error::ModerationBlocked`] when any of `titles`
/// (checked against every source in `sources`, each title seeing the
/// other titles as extra context), or any blocked source host itself,
/// is not [`crate::moderation::Verdict::Allow`]. `None` allows.
pub(super) fn moderation_detail_for_texts(titles: &[String], sources: &[String]) -> Option<String> {
    use crate::moderation::Verdict;

    for source in sources {
        if crate::moderation::is_source_blocked(source) {
            return Some(format!("source \"{source}\""));
        }
    }
    if titles.is_empty() {
        // No title text to classify (a magnet without `dn=`, a
        // pathless URL): `check("")` is always Uncertain, which would
        // fail-closed-block every such clean target. The source
        // denylist loop above is the gate here — it is exactly the
        // source half of `moderation::check`.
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
/// The early playback gate for a direct target: unless
/// `--allow-adult` counts (admin env override — see
/// [`crate::moderation::effective_allow_adult`]), the target's
/// moderation texts must all allow, or this returns
/// [`Error::ModerationBlocked`] before any resolution, player launch,
/// VPN check, download, or serve.
///
/// # Errors
///
/// Returns [`Error::ModerationBlocked`] for a blocked/uncertain title
/// or source.
pub(super) fn ensure_target_allowed(cli: &Cli, target: &str) -> Result<()> {
    if crate::moderation::effective_allow_adult(cli.allow_adult) {
        return Ok(());
    }
    let Some((titles, sources)) = target_moderation_texts(target) else {
        return Ok(());
    };
    moderation_detail_for_texts(&titles, &sources)
        .map_or(Ok(()), |detail| Err(Error::ModerationBlocked { detail }))
}
/// The filename-ish texts of a resolved source URL: the magnet `dn=`
/// for a magnet, otherwise the URL moderation texts (all path
/// segments joined, plus query and fragment — see
/// [`url_moderation_texts`]), or the last path segment for a
/// non-URL spelling.
pub(super) fn source_url_texts(source_url: &str) -> Vec<String> {
    if is_magnet(source_url) {
        magnet_dn(source_url).into_iter().collect()
    } else if is_url(source_url) {
        url_moderation_texts(source_url)
    } else {
        url_path_tail(source_url, 1)
    }
}
/// The [`Error::ModerationBlocked`] detail for a yt-dlp-*resolved*
/// target — the final stream URL (and its title, when the resolver
/// surfaces one) — or `None` when it allows. `allow_adult` must
/// already be [`crate::moderation::effective_allow_adult`]-gated by
/// the caller. The resolved spelling is classified exactly like a
/// direct target: a magnet by `dn=`/trackers, an existing local path
/// by stem+parent, a URL by all path segments + query + fragment and
/// host; any other resolved string is classified whole. This is the
/// second gate behind [`ensure_target_allowed`]: a benign-looking
/// page URL must not resolve past the filter to an adult stream.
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
/// Hard-fail gate for a yt-dlp-resolved target (see
/// [`resolved_moderation_detail`]): unless `--allow-adult` counts
/// (admin env override — see
/// [`crate::moderation::effective_allow_adult`]), a blocked/uncertain
/// resolved URL or title is [`Error::ModerationBlocked`] (exit 3),
/// never a fall-through to another resolution of the same target.
///
/// # Errors
///
/// Returns [`Error::ModerationBlocked`] for a blocked/uncertain
/// resolved target.
pub(super) fn ensure_resolved_allowed(
    cli: &Cli,
    resolved_url: &str,
    resolved_title: Option<&str>,
) -> Result<()> {
    let allow_adult = crate::moderation::effective_allow_adult(cli.allow_adult);
    resolved_moderation_detail(allow_adult, resolved_url, resolved_title)
        .map_or(Ok(()), |detail| Err(Error::ModerationBlocked { detail }))
}
/// Gate every URL of a multi-URL (merge) resolution: each probed URL
/// is untrusted yt-dlp output and must pass the same resolved gate as
/// a [`Probe::Single`] URL before any merge/play/pipe can consume it.
///
/// # Errors
///
/// Returns [`Error::ModerationBlocked`] for the first blocked URL.
pub(super) fn ensure_resolved_urls_allowed(cli: &Cli, resolved_urls: &[String]) -> Result<()> {
    // Fail closed on an empty resolution: no URL must never sail
    // through as a vacuous pass (unreachable via `probe()` today,
    // which maps zero lines to an error, but the type allows it).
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
/// Gate all URLs carried by a successful probe result.
///
/// # Errors
///
/// Returns [`Error::ModerationBlocked`] for any blocked URL.
pub(super) fn ensure_probe_allowed(cli: &Cli, probe: &Probe) -> Result<()> {
    match probe {
        Probe::Single(url) => ensure_resolved_allowed(cli, url, None),
        Probe::Merge(urls) => ensure_resolved_urls_allowed(cli, urls),
    }
}
/// Best-effort hard gate on a pre-probe result for the pipe/download
/// paths, whose real resolution happens inside the producer/download
/// and surfaces no final URL here: an `Ok` probe's URLs are gated
/// exactly like a normal probe, while an `Err` probe falls through
/// untouched so the existing heal-once and live-stderr paths own the
/// real error (a failed probe must never swallow them, nor turn a
/// healable failure into a hard error).
///
/// Residual TOCTOU: the probed URLs are classified as text only and
/// are *not* what the producer/download will necessarily stream —
/// expiring CDN URLs or a format pick can differ between probe and
/// producer. Callers probing for pipe/download pass the `merge()`
/// selector (via `probe_with_selector`), matching what the producer
/// and download actually resolve; the early input gate still applies
/// regardless.
///
/// # Errors
///
/// Returns [`Error::ModerationBlocked`] when an `Ok` probe carries a
/// blocked URL.
pub(super) fn gate_best_effort_probe(cli: &Cli, probe: Result<Probe>) -> Result<()> {
    probe.map_or(Ok(()), |probe| ensure_probe_allowed(cli, &probe))
}
/// The chosen-hit playback gate for the find/serve loops: unless
/// `allow_adult` (already admin-gated by the caller) holds, the hit
/// itself must allow via [`crate::moderation::check_hit`], and so
/// must its resolved source text (see [`source_url_texts`]) against
/// the hit title and the source host/trackers. Returns the
/// [`Error::ModerationBlocked`] detail when blocked; the loops treat
/// that as a failed copy and try the next hit.
/// Log a chosen catalog hit with its resolved source provenance
/// (which website/engine supplies playback, and the final URL).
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
mod tests {
    use super::*;

    fn cli(target: &str) -> Cli {
        use clap::Parser;
        Cli::parse_from(["playr", target])
    }

    #[test]
    fn magnet_moderation_texts_decode_dn_and_tracker_hosts() {
        let magnet = "magnet:?xt=urn:btih:ABC123\
                      &dn=Hot+Room%20Remix%20%282024%29\
                      &tr=udp%3A%2F%2Ftracker.example.com%3A1337%2Fannounce\
                      &tr=https://bad.example.org:443/announce";
        assert_eq!(magnet_dn(magnet).as_deref(), Some("Hot Room Remix (2024)"));
        assert_eq!(
            magnet_tracker_hosts(magnet),
            ["tracker.example.com", "bad.example.org"]
        );
        // No dn / no trackers: empty texts, still a gated magnet kind.
        let bare = "magnet:?xt=urn:btih:ABC123";
        assert_eq!(magnet_dn(bare), None);
        assert_eq!(magnet_tracker_hosts(bare), Vec::<String>::new());
        assert_eq!(
            target_moderation_texts(bare),
            Some((Vec::new(), Vec::new()))
        );
    }

    #[test]
    fn url_moderation_texts_use_all_path_segments_query_fragment_and_host() {
        let url = "https://cdn.example.com/films/Some%20Film%20%282024%29/movie.mp4?token=x#t=1";
        // The tail helper itself is unchanged (last `count` segments).
        assert_eq!(url_path_tail(url, 2), ["Some Film (2024)", "movie.mp4"]);
        assert_eq!(url_path_tail(url, 1), ["movie.mp4"]);
        assert_eq!(
            url_path_all(url),
            ["films", "Some Film (2024)", "movie.mp4"]
        );
        // Query and fragment tokenize on non-alphanumeric boundaries.
        assert_eq!(url_query_fragment_texts(url), ["token x", "t 1"]);
        assert_eq!(host_from_url(url).as_deref(), Some("cdn.example.com"));
        assert_eq!(
            host_from_url("https://user:pw@example.com:8443/a"),
            Some("example.com".to_string())
        );
        // Gate texts: every path segment joined, then query, then
        // fragment; the host is the only source.
        assert_eq!(
            target_moderation_texts(url),
            Some((
                vec![
                    "films Some Film (2024) movie.mp4".to_string(),
                    "token x".to_string(),
                    "t 1".to_string(),
                ],
                vec!["cdn.example.com".to_string()],
            ))
        );
        // Pathless URLs yield no path segments (but a query still
        // yields its token text).
        assert_eq!(
            url_path_tail("https://example.com", 2),
            Vec::<String>::new()
        );
        assert_eq!(
            url_path_tail("https://example.com/?v=abc", 2),
            Vec::<String>::new()
        );
        assert_eq!(
            target_moderation_texts("https://example.com/?v=abc"),
            Some((vec!["v abc".to_string()], vec!["example.com".to_string()]))
        );
    }

    #[test]
    fn adult_terms_in_early_path_segments_query_and_fragment_block() {
        // GAP 1: an adult term outside the last two path segments, or
        // only in the query/fragment, must block the early gate.
        for target in [
            "https://cdn.example.com/x/porn/2024/file.mp4",
            "https://cdn.example.com/porn/films/Sintel.mp4",
            // A phrase spanning a segment boundary (joined path).
            "https://cdn.example.com/sex/tape/file.mp4",
            "https://cdn.example.com/films/Sintel.mp4?q=porn",
            "https://example.com/watch?v=123&title=Hot.Porn.Stars",
            "https://cdn.example.com/films/Sintel.mp4#porn",
            "https://cdn.example.com/films/Sintel.mp4?next=/x/hentai/y.mp4",
        ] {
            let error = ensure_target_allowed(&cli(target), target)
                .expect_err("adult term anywhere in the URL must block");
            assert!(
                matches!(error, Error::ModerationBlocked { .. }),
                "{target}: {error:?}"
            );
            assert!(!error.is_usage(), "{target} must not be a usage error");
            assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
        }
        // Fail-closed: a path with no classifiable token is
        // `Uncertain`, never silently allowed.
        let punct_only = "https://example.com/---";
        let error = ensure_target_allowed(&cli(punct_only), punct_only)
            .expect_err("punctuation-only path must fail closed");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
    }

    #[test]
    fn benign_urls_with_numbers_and_queries_pass_the_early_gate() {
        for target in [
            "https://example.com/docs/v1/guide?version=2&page=10#section-3",
            "https://cdn.example.com/films/Sintel%202010.mp4?token=abc123&expires=1893456000",
            "https://example.com/?v=abc123",
            "https://example.com/watch?v=dQw4w9WgXcQ",
            "http://127.0.0.1:3347/api/v1/torrent/abc/stream/5",
        ] {
            ensure_target_allowed(&cli(target), target).expect("benign URL must pass the gate");
        }
    }

    #[test]
    fn resolved_moderation_detail_gates_resolved_url_and_title() {
        // An adult term anywhere in the resolved URL blocks, even
        // when the input page URL was benign.
        for url in [
            "https://cdn.example.com/media/porn/clip.mp4",
            "https://cdn.example.com/clip.mp4?title=porn",
            "https://cdn.example.com/clip.mp4#hentai",
            "https://pornhub.example.com/clip.mp4",
        ] {
            assert!(
                resolved_moderation_detail(false, url, None).is_some(),
                "resolved URL must block: {url}"
            );
        }
        // A resolved title blocks even behind a benign URL (the
        // helper accepts a title when a resolver surfaces one; the
        // current probe API passes `None`).
        assert!(
            resolved_moderation_detail(
                false,
                "https://cdn.example.com/clip.mp4",
                Some("Hot Porn Stars"),
            )
            .is_some()
        );
        // Benign resolved URL + title allow; the admin-gated
        // `allow_adult` (already effective-gated by the caller)
        // allows anything.
        assert_eq!(
            resolved_moderation_detail(
                false,
                "https://cdn.example.com/films/Sintel.mp4?token=abc123",
                Some("Sintel 2010"),
            ),
            None
        );
        assert_eq!(
            resolved_moderation_detail(
                true,
                "https://cdn.example.com/media/porn/clip.mp4",
                Some("Hot Porn Stars"),
            ),
            None
        );
        // The CLI-facing wrapper hard-fails blocked resolutions with
        // ModerationBlocked (exit 3) and passes benign ones.
        let blocked = "https://cdn.example.com/media/porn/clip.mp4";
        let error = ensure_resolved_allowed(&cli(blocked), blocked, None)
            .expect_err("blocked resolved URL must hard-fail");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
        assert!(!error.is_usage());
        assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
        let benign = "https://cdn.example.com/films/Sintel.mp4";
        ensure_resolved_allowed(&cli(benign), benign, None).expect("benign resolved URL passes");
    }

    #[test]
    fn merge_url_list_gates_every_url() {
        let benign_video = "https://cdn.example.com/films/Sintel-video.mp4".to_string();
        let benign_audio = "https://cdn.example.com/films/Sintel-audio.m4a".to_string();
        let adult_audio = "https://cdn.example.com/media/porn/audio.m4a".to_string();

        // All-benign merge URLs pass.
        ensure_resolved_urls_allowed(
            &cli("https://example.com/watch/1"),
            &[benign_video.clone(), benign_audio.clone()],
        )
        .expect("benign merge URLs pass");

        // An adult URL anywhere in the merge list blocks (exit 3,
        // non-usage), even when the first URL is benign.
        let error = ensure_resolved_urls_allowed(
            &cli("https://example.com/watch/1"),
            &[benign_video, adult_audio],
        )
        .expect_err("adult merge URL must hard-fail");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
        assert!(!error.is_usage());
        assert_eq!(error.exit_code(), std::process::ExitCode::from(3));

        // And when it is first, too (no ordering shortcut).
        let error = ensure_resolved_urls_allowed(
            &cli("https://example.com/watch/1"),
            &[
                "https://cdn.example.com/media/porn/audio.m4a".to_string(),
                benign_audio,
            ],
        )
        .expect_err("adult first merge URL must hard-fail");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
    }

    #[test]
    fn best_effort_probe_gate_blocks_adult_and_swallows_probe_errors() {
        let cli = cli("https://example.com/watch/1");
        // Ok probe carrying an adult URL (single or among merge URLs)
        // hard-blocks with exit 3.
        for probe in [
            Probe::Single("https://cdn.example.com/media/porn/clip.mp4".to_string()),
            Probe::Merge(vec![
                "https://cdn.example.com/films/Sintel-video.mp4".to_string(),
                "https://cdn.example.com/media/porn/audio.m4a".to_string(),
            ]),
        ] {
            let error = gate_best_effort_probe(&cli, Ok(probe))
                .expect_err("adult probed URL must hard-fail");
            assert!(matches!(error, Error::ModerationBlocked { .. }));
            assert!(!error.is_usage());
            assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
        }
        // Ok benign probe passes.
        gate_best_effort_probe(
            &cli,
            Ok(Probe::Merge(vec![
                "https://cdn.example.com/films/Sintel-video.mp4".to_string(),
                "https://cdn.example.com/films/Sintel-audio.m4a".to_string(),
            ])),
        )
        .expect("benign probe passes");
        // Err probe falls through (heal/live paths own the real error).
        gate_best_effort_probe(&cli, Err(Error::YtDlpNoUrl))
            .expect("probe failure must fall through");
        gate_best_effort_probe(
            &cli,
            Err(Error::YtDlpFailed {
                detail: "outdated".to_string(),
            }),
        )
        .expect("outdated probe failure must fall through to heal path");
    }

    #[test]
    fn empty_merge_resolution_fails_closed() {
        let error = ensure_probe_allowed(
            &cli("https://example.com/watch/1"),
            &Probe::Merge(Vec::new()),
        )
        .expect_err("empty merge resolution must fail closed");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
        assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
    }

    #[test]
    fn allow_adult_flag_without_admin_env_still_blocks_probes() {
        // `--allow-adult` alone never counts: only
        // PLAYR_MODERATION_ADMIN=1 lifts the gate (tests must not
        // mutate that env var; the allow direction is proven at the
        // `resolved_moderation_detail` level above).
        let mut adult_cli = cli("https://example.com/watch/1");
        adult_cli.allow_adult = true;
        let error = ensure_probe_allowed(
            &adult_cli,
            &Probe::Single("https://cdn.example.com/media/porn/clip.mp4".to_string()),
        )
        .expect_err("user flag alone must not lift the resolved gate");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
    }

    #[test]
    fn local_moderation_texts_use_stem_and_parent_dir() {
        assert_eq!(
            local_path_texts("/home/user/Videos/Some.Film.2024.mkv"),
            ["Some.Film.2024", "Videos"]
        );
        assert_eq!(local_path_texts("movie.mp4"), ["movie"]);
        // Existing path kind: the texts are the local ones.
        let dir = std::env::temp_dir();
        let file = dir.join("PlayrGateProbe.mkv");
        std::fs::write(&file, b"").expect("probe file");
        let texts = target_moderation_texts(&file.to_string_lossy());
        let _ = std::fs::remove_file(&file);
        assert_eq!(
            texts,
            Some((
                vec![
                    "PlayrGateProbe".to_string(),
                    dir.file_name()
                        .expect("temp dir name")
                        .to_string_lossy()
                        .into_owned(),
                ],
                Vec::new(),
            ))
        );
    }

    #[test]
    fn bare_titles_skip_the_early_gate_and_clean_targets_pass_it() {
        // A bare title is not a direct target: no early texts.
        assert_eq!(target_moderation_texts("Sintel"), None);
        assert_eq!(target_moderation_texts("some.words.here"), None);
        // Clean direct targets pass the gate (no admin env in tests is
        // fine: Allow verdicts pass regardless).
        for target in [
            "https://cdn.example.com/films/Sintel%20%282010%29.mkv",
            "magnet:?xt=urn:btih:ABC123&dn=Sintel&tr=udp://tracker.example.com:1337/announce",
            // No dn and a clean tracker: the source denylist alone gates.
            "magnet:?xt=urn:btih:ABC123&tr=udp://tracker.example.com:1337/announce",
        ] {
            ensure_target_allowed(&cli(target), target).expect("clean target passes");
        }
        // Blocked direct targets fail fatal with ModerationBlocked,
        // for every spelling that reaches play/download/serve.
        for target in [
            "https://cdn.example.com/films/Hot.Porn.Stars.XXX.2023.mkv",
            "magnet:?xt=urn:btih:ABC123&dn=Hot.Porn.Stars.XXX.2023",
            "magnet:?xt=urn:btih:ABC123&dn=Sintel&tr=udp://pornhub.example.com:1337/announce",
        ] {
            let error = ensure_target_allowed(&cli(target), target).expect_err("blocked target");
            assert!(
                matches!(error, Error::ModerationBlocked { .. }),
                "{target}: {error:?}"
            );
            assert!(!error.is_usage(), "{target} must not be a usage error");
        }
    }
}
