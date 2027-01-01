use gpui_kit::assets::IconName;

use crate::services::history_service::format_position;

pub(crate) const TRACKED_PLAYS_LABEL: &str = "TRACKED PLAYS";
pub(crate) const UNIQUE_TITLES_PLAYED_LABEL: &str = "UNIQUE TITLES PLAYED";
pub(crate) const SEE_ALL_LABEL: &str = "See all";
pub(crate) const CONTINUE_WATCHING_LABEL: &str = "Continue watching";
pub(crate) const EXTERNAL_PLAYER_SUFFIX: &str = "Open it in your external player instead.";
pub(crate) const NOTHING_TO_CONTINUE_LABEL: &str = "Nothing to continue";
pub(crate) const PLAY_TOOLTIP: &str = "Play";
pub(crate) const STOPPED_TORRENTS_WITHOUT_VPN: &str =
    "Stopped: torrents without VPN were turned off";
pub(crate) const STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN: &str =
    "Stopped torrent playback: torrents without VPN were turned off.";

#[must_use]
pub(crate) const fn watchlist_toggle_label(in_watchlist: bool) -> &'static str {
    if in_watchlist {
        "Remove from watchlist"
    } else {
        "Add to watchlist"
    }
}

#[must_use]
pub(crate) const fn watchlist_toggle_icon(in_watchlist: bool) -> IconName {
    if in_watchlist {
        IconName::BookmarkCheck
    } else {
        IconName::BookmarkPlus
    }
}

#[must_use]
pub(crate) fn resume_at_label(position: Option<u64>) -> String {
    format!("Resume at {}", format_position(position))
}

#[must_use]
pub(crate) fn progress_caption(fraction: f32) -> String {
    format!("{:.0}% watched", fraction.clamp(0.0, 1.0) * 100.0)
}

#[must_use]
pub(crate) fn preparing_for_player_label(title: &str) -> String {
    format!("Preparing “{title}” for the built-in player…")
}

#[must_use]
pub(crate) fn quality_text(quality: u32) -> String {
    format!("{quality}p")
}

#[must_use]
pub(crate) fn open_aria_label(title: &str) -> String {
    format!("Open {title}")
}

#[must_use]
pub(crate) fn play_aria_label(title: &str) -> String {
    format!("Play {title}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchlist_toggle_copy_matches_membership() {
        assert_eq!(watchlist_toggle_label(true), "Remove from watchlist");
        assert_eq!(watchlist_toggle_label(false), "Add to watchlist");
        assert!(matches!(
            watchlist_toggle_icon(true),
            IconName::BookmarkCheck
        ));
        assert!(matches!(
            watchlist_toggle_icon(false),
            IconName::BookmarkPlus
        ));
    }

    #[test]
    fn resume_at_label_formats_positions() {
        assert_eq!(resume_at_label(Some(4)), "Resume at 00:04");
        assert_eq!(resume_at_label(Some(65)), "Resume at 01:05");
        assert_eq!(resume_at_label(Some(3661)), "Resume at 1:01:01");
        assert_eq!(resume_at_label(None), "Resume at ");
    }

    #[test]
    fn progress_caption_clamps_and_rounds() {
        assert_eq!(progress_caption(0.09), "9% watched");
        assert_eq!(progress_caption(0.0), "0% watched");
        assert_eq!(progress_caption(1.0), "100% watched");
        assert_eq!(progress_caption(1.2), "100% watched");
        assert_eq!(progress_caption(-0.1), "0% watched");
    }

    #[test]
    fn preparing_for_player_label_quotes_title() {
        assert_eq!(
            preparing_for_player_label("Arrival"),
            "Preparing “Arrival” for the built-in player…"
        );
    }

    #[test]
    fn label_constants_pin_exact_case() {
        assert_eq!(TRACKED_PLAYS_LABEL, "TRACKED PLAYS");
        assert_eq!(UNIQUE_TITLES_PLAYED_LABEL, "UNIQUE TITLES PLAYED");
        assert_eq!(SEE_ALL_LABEL, "See all");
        assert_eq!(CONTINUE_WATCHING_LABEL, "Continue watching");
        assert_eq!(NOTHING_TO_CONTINUE_LABEL, "Nothing to continue");
        assert_eq!(PLAY_TOOLTIP, "Play");
    }

    #[test]
    fn external_player_suffix_keeps_exact_sentence() {
        assert_eq!(
            EXTERNAL_PLAYER_SUFFIX,
            "Open it in your external player instead."
        );
    }

    #[test]
    fn quality_text_formats_resolution_suffix() {
        assert_eq!(quality_text(480), "480p");
        assert_eq!(quality_text(720), "720p");
        assert_eq!(quality_text(1080), "1080p");
    }

    #[test]
    fn open_and_play_aria_labels_format_titles() {
        assert_eq!(open_aria_label("Arrival"), "Open Arrival");
        assert_eq!(open_aria_label("Show · S01E02"), "Open Show · S01E02");
        assert_eq!(play_aria_label("Arrival"), "Play Arrival");
        assert_eq!(play_aria_label("Show · S01E02"), "Play Show · S01E02");
    }
}
