#[must_use]
pub(crate) fn episode_code(season: u32, episode: u32) -> String {
    format!("S{season:02}E{episode:02}")
}

pub(crate) fn episode_label_for(season: Option<u32>, episode: Option<u32>) -> Option<String> {
    match (season, episode) {
        (Some(season), Some(episode)) => Some(episode_code(season, episode)),
        (Some(season), None) => Some(format!("S{season:02}")),
        _ => None,
    }
}

pub(crate) fn compact_episode_label(label: &str) -> String {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let info = playr::backend::release::parse(trimmed);
    episode_label_for(info.season, info.episode).unwrap_or_else(|| trimmed.to_string())
}

pub(crate) fn episode_coords(label: &str) -> Option<(u32, u32)> {
    let info = playr::backend::release::parse(label);
    Some((info.season?, info.episode?))
}

pub(crate) fn format_episode_line(label: &str) -> String {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let info = playr::backend::release::parse(trimmed);
    match (info.season, info.episode) {
        (Some(season), Some(episode)) => format!("Season {season} · Episode {episode}"),
        (Some(season), None) => format!("Season {season}"),
        _ => trimmed.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compact_episode_label, episode_code, episode_coords, episode_label_for, format_episode_line,
    };

    #[test]
    fn episode_labels_parse_and_format_honestly() {
        assert_eq!(episode_coords("S03E02"), Some((3, 2)));
        assert_eq!(episode_coords("S01"), None);
        assert_eq!(episode_coords("Pilot"), None);
        assert_eq!(format_episode_line("S03E02"), "Season 3 · Episode 2");
        assert_eq!(format_episode_line("S01"), "Season 1");
        assert_eq!(format_episode_line("Pilot"), "Pilot");
        assert_eq!(format_episode_line("  "), "");
    }

    #[test]
    fn compact_episode_labels_keep_canonical_codes_and_fallbacks() {
        assert_eq!(compact_episode_label("S03E02"), "S03E02");
        assert_eq!(compact_episode_label("S01"), "S01");
        assert_eq!(compact_episode_label("Pilot"), "Pilot");
        assert_eq!(compact_episode_label("  "), "");
    }

    #[test]
    fn episode_code_zero_pads_season_and_episode() {
        assert_eq!(episode_code(1, 2), "S01E02");
        assert_eq!(episode_code(12, 9), "S12E09");
        assert_eq!(episode_code(123, 45), "S123E45");
    }

    #[test]
    fn episode_label_for_formats_every_coordinate_combination() {
        assert_eq!(
            episode_label_for(Some(2), Some(3)).as_deref(),
            Some("S02E03")
        );
        assert_eq!(episode_label_for(Some(2), None).as_deref(), Some("S02"));
        assert_eq!(episode_label_for(None, Some(3)), None);
        assert_eq!(episode_label_for(None, None), None);
    }
}
