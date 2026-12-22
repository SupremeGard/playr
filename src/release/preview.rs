pub(crate) const PREVIEW_TOKENS: &[&str] = &[
    "sample", "samples", "trailer", "trailers", "teaser", "teasers", "proof", "proofs", "preview",
    "previews",
];

#[cfg(any(feature = "embedded-torrent", test))]
const PICK_EXTRA_PREVIEW_TOKENS: &[&str] =
    &["extra", "extras", "bonus", "bonuses", "outtake", "outtakes"];

#[cfg(any(feature = "embedded-torrent", test))]
const PICK_EXTRA_JUNK_TOKENS: &[&str] = &["blu", "ray", "avc", "internal", "limited", "complete"];

pub(super) fn is_release_junk_token(token: &str) -> bool {
    if token.bytes().all(|byte| byte.is_ascii_digit()) {
        return true;
    }
    if token.len() > 1
        && token.ends_with('p')
        && token[..token.len() - 1]
            .bytes()
            .all(|byte| byte.is_ascii_digit())
    {
        return true;
    }
    let all_digits =
        |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if let Some(rest) = token.strip_prefix('s') {
        if all_digits(rest) {
            return true;
        }
        if let Some((season, episode)) = rest.split_once('e') {
            return all_digits(season) && all_digits(episode);
        }
    }
    token.strip_prefix('e').is_some_and(all_digits)
        || matches!(
            token,
            "4k" | "uhd"
                | "bluray"
                | "brrip"
                | "bdrip"
                | "dvdrip"
                | "webrip"
                | "web"
                | "hdtv"
                | "x264"
                | "x265"
                | "h264"
                | "h265"
                | "hevc"
                | "aac"
                | "ac3"
                | "dts"
                | "proper"
                | "repack"
        )
}

fn is_preview_stem_with(stem: &str, extra_markers: &[&str], extra_junk: &[&str]) -> bool {
    let normalized = crate::util::normalize(stem);
    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    let markers: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| PREVIEW_TOKENS.contains(token) || extra_markers.contains(token))
        .map(|(index, _)| index)
        .collect();
    if markers.is_empty() {
        return false;
    }
    if markers == [0] {
        let title_tokens_after = tokens[1..]
            .iter()
            .filter(|token| !(is_release_junk_token(token) || extra_junk.contains(token)))
            .count();
        if title_tokens_after >= 2 {
            return false;
        }
    }
    true
}

pub(crate) fn is_preview_stem(stem: &str) -> bool {
    is_preview_stem_with(stem, &[], &[])
}

pub(crate) fn is_preview_name(name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    is_preview_stem(stem)
}

#[cfg(any(feature = "embedded-torrent", test))]
pub(crate) fn is_pick_preview_name(name: &str) -> bool {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
    is_preview_stem_with(stem, PICK_EXTRA_PREVIEW_TOKENS, PICK_EXTRA_JUNK_TOKENS)
}
