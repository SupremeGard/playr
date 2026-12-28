/// Plain temp leaf name: `playr-{pid}-{nanos}-{seq}`.
#[must_use]
pub fn temp_leaf_name(pid: u32, nanos: u128, seq: usize) -> String {
    format!("playr-{pid}-{nanos}-{seq}")
}

/// Remux session directory name: `playr-remux-{pid}-{nanos}-{seq}`.
#[must_use]
pub fn remux_dir_name(pid: u32, nanos: u128, seq: usize) -> String {
    format!("playr-remux-{pid}-{nanos}-{seq}")
}

/// Player HTML file name: `vistora-player-{pid}-{nanos}-{seq}.html`.
#[must_use]
pub fn player_html_name(pid: u32, nanos: u128, seq: usize) -> String {
    format!("vistora-player-{pid}-{nanos}-{seq}.html")
}

/// Player subtitle file name: `vistora-subtitle-{pid}-{nanos}-{seq}.vtt`.
#[must_use]
pub fn player_subtitle_name(pid: u32, nanos: u128, seq: usize) -> String {
    format!("vistora-subtitle-{pid}-{nanos}-{seq}.vtt")
}

/// Legacy remux temp subdirectory name.
pub const REMUX_TEMP_SUBDIR: &str = "playr-remux";
/// Torrent session temp subdirectory name.
pub const TORRENT_TEMP_SUBDIR: &str = "playr-torrent";
/// Moderation frame temp subdirectory name.
pub const MODERATION_TEMP_SUBDIR: &str = "playr-moderation";
/// Owned temp subdirectories swept in full.
pub const KNOWN_TEMP_SUBDIRS: [&str; 3] = [
    REMUX_TEMP_SUBDIR,
    TORRENT_TEMP_SUBDIR,
    MODERATION_TEMP_SUBDIR,
];

/// Whether `name` is a plain temp leaf (`playr-<pid>-<nanos>-<seq>`).
#[must_use]
pub fn is_temp_leaf_name(name: &str) -> bool {
    name.strip_prefix("playr-")
        .is_some_and(is_three_numeric_parts)
}

/// Whether `name` is a remux session directory name.
#[must_use]
pub fn is_remux_session_dir_name(name: &str) -> bool {
    name.strip_prefix("playr-remux-")
        .is_some_and(is_three_numeric_parts)
}

/// Whether `name` is a player HTML file name.
#[must_use]
pub fn is_player_html_name(name: &str) -> bool {
    name.strip_prefix("vistora-player-")
        .and_then(|rest| rest.strip_suffix(".html"))
        .is_some_and(is_three_numeric_parts)
}

/// Whether `name` is a player subtitle file name.
#[must_use]
pub fn is_player_subtitle_name(name: &str) -> bool {
    name.strip_prefix("vistora-subtitle-")
        .and_then(|rest| rest.strip_suffix(".vtt"))
        .is_some_and(is_three_numeric_parts)
}

/// Whether `inner` is three non-empty dash-separated ASCII digit runs.
#[must_use]
pub fn is_three_numeric_parts(inner: &str) -> bool {
    let mut parts = inner.split('-');
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(a), Some(b), Some(c), None)
            if !a.is_empty()
                && !b.is_empty()
                && !c.is_empty()
                && a.bytes().all(|byte| byte.is_ascii_digit())
                && b.bytes().all(|byte| byte.is_ascii_digit())
                && c.bytes().all(|byte| byte.is_ascii_digit())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatters_emit_exact_documented_names() {
        assert_eq!(temp_leaf_name(7, 42, 3), "playr-7-42-3");
        assert_eq!(remux_dir_name(7, 42, 3), "playr-remux-7-42-3");
        assert_eq!(player_html_name(7, 42, 3), "vistora-player-7-42-3.html");
        assert_eq!(
            player_subtitle_name(7, 42, 3),
            "vistora-subtitle-7-42-3.vtt"
        );
    }

    #[test]
    fn formatters_round_trip_through_their_predicates() {
        let leaf = temp_leaf_name(u32::MAX, u128::MAX, usize::MAX);
        assert!(is_temp_leaf_name(&leaf), "{leaf}");
        assert!(!is_remux_session_dir_name(&leaf), "{leaf}");
        assert!(!is_player_html_name(&leaf), "{leaf}");
        assert!(!is_player_subtitle_name(&leaf), "{leaf}");

        let remux = remux_dir_name(42, 1_700_000_000_000_000_000, 7);
        assert!(is_remux_session_dir_name(&remux), "{remux}");
        assert!(!is_temp_leaf_name(&remux), "{remux}");
        assert!(!is_player_html_name(&remux), "{remux}");
        assert!(!is_player_subtitle_name(&remux), "{remux}");

        let html = player_html_name(42, 1_700_000_000_000_000_000, 7);
        assert!(is_player_html_name(&html), "{html}");
        assert!(!is_temp_leaf_name(&html), "{html}");
        assert!(!is_remux_session_dir_name(&html), "{html}");
        assert!(!is_player_subtitle_name(&html), "{html}");

        let subtitle = player_subtitle_name(42, 1_700_000_000_000_000_000, 7);
        assert!(is_player_subtitle_name(&subtitle), "{subtitle}");
        assert!(!is_temp_leaf_name(&subtitle), "{subtitle}");
        assert!(!is_remux_session_dir_name(&subtitle), "{subtitle}");
        assert!(!is_player_html_name(&subtitle), "{subtitle}");
    }

    #[test]
    fn predicates_reject_malformed_and_extra_parts() {
        for name in [
            "playr-42-1",
            "playr-42-1-2-3",
            "playr-42-x-7",
            "playr-42-1-x",
            "playr-42-1-",
            "playr--1-2",
            "playr-42--2",
            "playr-remux",
            "playr-42-1-2.html",
            "PLAYR-42-1-2",
            "playr-42-١-7",
            "",
        ] {
            assert!(!is_temp_leaf_name(name), "{name:?}");
        }
        for name in [
            "playr-remux",
            "playr-remux-backup-1-2-3",
            "playr-remux-42-x-7",
            "playr-remux-42-1",
            "playr-remux-42-1-2-3",
            "playr-remux--1-2",
            "playr-remux-42-1-",
            "playr-42-1700000000000000000-7",
        ] {
            assert!(!is_remux_session_dir_name(name), "{name:?}");
        }
        for name in [
            "vistora-player-notes.html",
            "vistora-player-42.html",
            "vistora-player-42-1-2.htm",
            "vistora-player-42-1-2-3.html",
            "vistora-player--1-2.html",
            "vistora-player-42-1-.html",
            "vistora-player--42-1-2.html",
            "playr-42-1-2.html",
            "vistora-player-42-1700000000000000000-7",
        ] {
            assert!(!is_player_html_name(name), "{name:?}");
        }
        for name in [
            "vistora-subtitle-notes.vtt",
            "vistora-subtitle-42.vtt",
            "vistora-subtitle-42-1-2.vtt.bak",
            "vistora-subtitle-42-1-2-3.vtt",
            "vistora-subtitle--1-2.vtt",
            "vistora-subtitle-42-1-.vtt",
            "vistora-subtitle--42-1-2.vtt",
            "playr-42-1-2.vtt",
            "vistora-subtitle-42-1700000000000000000-7",
            "vistora-player-42-1-2.vtt",
            "VISTORA-SUBTITLE-42-1-2.VTT",
        ] {
            assert!(!is_player_subtitle_name(name), "{name:?}");
        }
    }

    #[test]
    fn three_numeric_parts_requires_exactly_three_ascii_digit_runs() {
        assert!(is_three_numeric_parts("0-0-0"));
        assert!(is_three_numeric_parts("42-1700000000000000000-7"));
        assert!(is_three_numeric_parts("007-01-9"));
        for inner in [
            "", "1", "1-2", "1-2-3-4", "1--3", "-1-2", "1-2-", "1-a-3", "1-2-3a", "1-2-3 ", "١-2-3",
        ] {
            assert!(!is_three_numeric_parts(inner), "{inner:?}");
        }
    }
}
