use std::path::Path;

use crate::release::is_preview_stem;

pub(super) fn score(path: &Path, needle: &str) -> Option<u8> {
    let stem = path.file_stem()?.to_string_lossy();
    let parent = path
        .parent()
        .and_then(Path::file_name)
        .map_or_default(|name| name.to_string_lossy());

    let score = rank(&crate::util::normalize(&stem), needle)
        .max(rank(&crate::util::normalize(&parent), needle));
    if score == 0 {
        return None;
    }
    Some(if is_preview_stem(&stem) {
        score.saturating_sub(1)
    } else {
        score
    })
}

pub(super) fn rank(name: &str, needle: &str) -> u8 {
    if name == needle {
        4
    } else if name.starts_with(needle) {
        3
    } else if name.contains(needle) {
        2
    } else {
        u8::from(
            needle
                .split_whitespace()
                .all(|word| name.split_whitespace().any(|candidate| candidate == word)),
        )
    }
}
