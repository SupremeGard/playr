use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{
    App, Entity, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    ScrollAnchor, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use crate::components::no_vpn::no_vpn_badge;
use crate::services::diagnostics_service::{Diagnostics, adult_blocking_status};
use crate::services::settings_service::DiscoveryMode;
use crate::services::settings_service::UserSettings;

use super::SettingsHandler;
use super::playback::on_off_label;
use super::section;

pub(super) const LIBRARY_HELP: &str = "Library folders are separated by “;” and override PLAYR_LIBRARY while set. Content hashing for duplicate candidates is off by default; when turned on, the Library duplicates view can hash same-size candidate files by SHA-256 in the background (never during playback) to verify exact duplicates. Hashing is grouping only \u{2014} no file is ever deleted, moved, or changed.";
pub(super) const DISCOVERY_HELP: &str = "The TMDB API key (free at themoviedb.org) enables trending rows, ratings, cast and poster enrichment; it is stored in plaintext in vistora-settings.json — the TMDB_API_KEY environment variable works too, and a saved key here wins over it.";
pub(super) const NETWORK_HELP: &str = "A custom yt-dlp binary disables the managed-copy fallback. VPN interface: adapter name or part of it, matched case-insensitively with spaces and punctuation ignored (exact, or a prefix/suffix of 3+ characters); blank auto-detects tun*/wg* and known desktop VPN adapters (Surfshark/Nord/Mullvad/…, plus Tailscale). Torrent traffic is gated on active-route verification: a matching tunnel must be Up and be your default route for active egress traffic; a VPN tunnel that is Up but not your default route is refused. Detection probes fixed public addresses in the main IPv4/IPv6 route table; it is not per-destination enforcement, split-tunnel VPNs may fail detection or leak non-probe traffic, and DNS resolver traffic is not checked and can leak even when route probes pass. Allow torrents without VPN defaults to Off: while On, manual torrent plays, downloads, shares and seeding may run without a VPN and other people in the torrent can see your IP address; turning it Off stops active torrents without a VPN immediately. Automatic starts (auto-resume, auto-seeding, and next-episode/up-next autoplay) still require VPN even with this setting On. Torrent discovery defaults to Public (fallback public trackers, DHT, LSD, UPnP, and TCP+uTP); Local only binds loopback, drops public trackers/DHT/UPnP and DHT state, and uses only explicit loopback peers or loopback trackers. Completed torrent seeding defaults to Ask: downloads stop after completion and wait for Seed or Stop seeding; Always keeps seeding, Off stops seeding immediately. Explicit shares always keep seeding until stopped. Transfer limits use 256 KB/s steps from Unlimited up to 32 MB/s and apply live to active transfers and shares.";
pub(super) const SECURITY_HELP: &str = "Adult blocking is always on and cannot be turned off here: adult/porn content is blocked in search, library, history and playback, even when a search asks for it. Only the machine admin can override it via the PLAYR_MODERATION_ADMIN=1 environment variable (for support use); the blocked-source list lives in blocked-sources.txt next to the settings file and is admin-edited. Suspicious titles can be flagged for admin review with “Report adult content” on the details page.";
pub(super) const DIAGNOSTICS_HELP: &str = "Player detection probes via `sh` on Windows, so “not detected” there can be a false negative; magnet playback stays behind the embedded engine's VPN gate, which verifies every active IPv4/IPv6 egress route uses one matching Up VPN interface rather than interface presence alone (Linux checks the main `/proc` route tables, Windows queries adapters and active routes, and unverified platforms fail closed). Detection checks fixed public probe addresses in the main IPv4/IPv6 route table, not per-destination enforcement: split-tunnel VPNs may fail detection or leak non-probe traffic, and DNS resolver traffic is not checked and can leak even when route probes pass. VPN probe, query, or parse failures are reported as route check failures instead of a missing VPN. The WebView row reports this session's last integrated-player build outcome (no probe build is attempted for diagnostics) and the torrent row shows live engine stats while a torrent is serving. `playr doctor` prints the core tool and VPN-route checks in the terminal.";

pub(crate) const ALLOW_WITHOUT_VPN_TITLE: &str = "Allow torrents without VPN?";
pub(crate) const ALLOW_WITHOUT_VPN_BODY: &str = "Other people in the torrent can see your IP address and associate it with torrents you play, download, seed, or share. If the VPN drops during a torrent where a VPN was detected, Vistora stops it instead of continuing without a VPN.";
pub(crate) const ALLOW_WITHOUT_VPN_CONFIRM: &str = "Allow without VPN";

fn vpn_status(diag: &Diagnostics) -> String {
    if diag.vpn_connected {
        if let Some(iface) = diag.vpn_route_interface.as_deref() {
            return format!("VPN detected via {iface} (active route verified)");
        }
        if !diag.vpn_egress_interfaces.is_empty() {
            return format!(
                "VPN detected via {} (active route verified)",
                diag.vpn_egress_interfaces.join(", ")
            );
        }
        return "VPN detected (active route verified)".to_string();
    }
    let failure = diag
        .vpn_failure
        .as_deref()
        .unwrap_or("active route is not verified through a VPN interface");
    if diag.vpn_probe_failed {
        return format!("Route check failed ({failure})");
    }
    if diag.vpn_interface_up {
        format!("VPN not detected (not routed: {failure})")
    } else if diag.vpn_interfaces.is_empty() {
        format!("VPN not detected ({failure})")
    } else {
        format!(
            "VPN not detected (Up adapters: {}; {failure})",
            diag.vpn_interfaces.join(", ")
        )
    }
}

fn render_diagnostics(diagnostics: Option<&Diagnostics>, cx: &mut App) -> impl IntoElement {
    let mut section = v_flex().gap_3();
    if let Some(diag) = diagnostics {
        let vpn = vpn_status(diag);
        let presence = |present: bool| if present { "Detected" } else { "Not detected" };
        section = section
            .child(section::row("Environment", &diag.headline(), cx))
            .child(section::row(
                "Player (vlc)",
                presence(diag.player_present),
                cx,
            ))
            .child(section::row("Player (mpv)", presence(diag.mpv_present), cx))
            .child(section::row(
                "yt-dlp",
                diag.ytdlp_version.as_deref().unwrap_or("Not detected"),
                cx,
            ))
            .child(section::row(
                "ffmpeg",
                diag.ffmpeg_version.as_deref().unwrap_or("Not detected"),
                cx,
            ))
            .child(section::row("VPN", &vpn, cx))
            .child(section::row("WebView", &diag.webview_status, cx))
            .child(section::row("Torrent engine", &diag.torrent_status, cx))
            .child(section::row(
                "Moderation verdict cache",
                &format!("{} entries (in memory only)", diag.verdict_cache_entries),
                cx,
            ))
            .child(section::row("Watch history file", &diag.history_file, cx))
            .child(section::row("Watchlist file", &diag.watchlist_file, cx));
    } else {
        section = section.child(section::row("Environment", "Probing tools…", cx));
    }
    section
}

pub(super) fn library_panel(
    settings: &UserSettings,
    library_input: &Entity<InputState>,
    library_anchor: ScrollAnchor,
    on_toggle_hash_duplicates: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    section::retained_panel(cx)
        .child(section::section_header(
            section::SECTION_TITLES[3],
            LIBRARY_HELP,
            cx,
        ))
        .child(section::anchored_row(
            "settings-row-library-folders",
            library_anchor,
            section::edit_row("Library folders", library_input, cx),
        ))
        .child(section::cycle_row(
            "settings-hash-duplicates",
            "Hash duplicate candidates",
            on_off_label(settings.hash_duplicates).to_string(),
            on_toggle_hash_duplicates,
            cx,
        ))
}

pub(super) fn discovery_panel(
    tmdb_input: &Entity<InputState>,
    tmdb_anchor: ScrollAnchor,
    cx: &mut App,
) -> impl IntoElement {
    section::retained_panel(cx)
        .child(section::section_header(
            section::SECTION_TITLES[4],
            DISCOVERY_HELP,
            cx,
        ))
        .child(section::anchored_row(
            "settings-row-tmdb-key",
            tmdb_anchor,
            section::edit_row("TMDB API key", tmdb_input, cx),
        ))
}

#[must_use]
pub(super) const fn torrent_discovery_label(mode: DiscoveryMode) -> &'static str {
    match mode {
        DiscoveryMode::Public => "Public",
        DiscoveryMode::Local => "Local only",
    }
}

pub(super) struct NetworkPanelInputs<'a> {
    pub(super) effective_torrent_discovery: DiscoveryMode,
    pub(super) settings: &'a UserSettings,
    pub(super) ytdlp_input: &'a Entity<InputState>,
    pub(super) vpn_input: &'a Entity<InputState>,
    pub(super) allow_no_vpn_focus: &'a FocusHandle,
    pub(super) on_toggle_torrent_discovery: SettingsHandler,
    pub(super) on_toggle_allow_no_vpn: SettingsHandler,
    pub(super) transfer: &'a super::TransferSettingsHandlers,
}

fn allow_no_vpn_row(
    allow: bool,
    focus: &FocusHandle,
    on_toggle: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    let value = on_off_label(allow);
    let detail = if allow {
        "Torrents may run without a VPN. Other people in the torrent can see your IP address."
    } else {
        "Off (default). Manual torrent starts need a detected VPN."
    };
    let mut row = h_flex()
        .id("settings-allow-torrents-without-vpn-row")
        .role(Role::Group)
        .aria_label("Allow torrents without VPN")
        .test_support()
        .flex_wrap()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            v_flex()
                .flex_1()
                .min_w(rems(12.0))
                .gap_1()
                .child(
                    div()
                        .id("settings-allow-torrents-without-vpn-label")
                        .role(Role::Label)
                        .aria_label("Allow torrents without VPN")
                        .test_support()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Allow torrents without VPN"),
                )
                .child(
                    div()
                        .id("settings-allow-torrents-without-vpn-detail")
                        .role(Role::Status)
                        .aria_label(detail)
                        .test_support()
                        .text_xs()
                        .text_color(if allow {
                            cx.theme().danger
                        } else {
                            cx.theme().muted_foreground
                        })
                        .child(detail),
                ),
        )
        .child(
            Button::new("settings-allow-torrents-without-vpn")
                .small()
                .label(value)
                .tooltip("Allow torrents without VPN")
                .track_focus(focus)
                .on_click(move |_, window, cx| on_toggle(window, cx)),
        );
    if allow {
        row = row.child(no_vpn_badge(
            "settings-allow-torrents-without-vpn-badge",
            Role::Status,
            cx,
        ));
    }
    row
}

pub(super) fn network_panel(inputs: NetworkPanelInputs<'_>, cx: &mut App) -> impl IntoElement {
    let NetworkPanelInputs {
        effective_torrent_discovery,
        settings,
        ytdlp_input,
        vpn_input,
        allow_no_vpn_focus,
        on_toggle_torrent_discovery,
        on_toggle_allow_no_vpn,
        transfer,
    } = inputs;
    section::retained_panel(cx)
        .child(section::section_header(
            section::SECTION_TITLES[5],
            NETWORK_HELP,
            cx,
        ))
        .child(section::edit_row("yt-dlp binary", ytdlp_input, cx))
        .child(section::edit_row("VPN interface", vpn_input, cx))
        .child(allow_no_vpn_row(
            settings.allow_torrents_without_vpn,
            allow_no_vpn_focus,
            on_toggle_allow_no_vpn,
            cx,
        ))
        .child(section::cycle_row(
            "settings-torrent-discovery",
            "Torrent discovery",
            torrent_discovery_label(effective_torrent_discovery).to_string(),
            on_toggle_torrent_discovery,
            cx,
        ))
        .child(section::cycle_row(
            "settings-seeding-policy",
            "Completed torrent seeding",
            crate::pages::downloads::seeding_policy_label(settings.seeding_policy).to_string(),
            transfer.seeding_policy.clone(),
            cx,
        ))
        .child(limit_row(
            LimitRowInputs {
                id_prefix: "settings-download-limit",
                label: "Download limit",
                bps: settings.download_limit_bps,
                on_down: transfer.download_down.clone(),
                on_up: transfer.download_up.clone(),
            },
            cx,
        ))
        .child(limit_row(
            LimitRowInputs {
                id_prefix: "settings-upload-limit",
                label: "Upload limit",
                bps: settings.upload_limit_bps,
                on_down: transfer.upload_down.clone(),
                on_up: transfer.upload_up.clone(),
            },
            cx,
        ))
}

struct LimitRowInputs {
    id_prefix: &'static str,
    label: &'static str,
    bps: u32,
    on_down: SettingsHandler,
    on_up: SettingsHandler,
}

fn limit_row(inputs: LimitRowInputs, cx: &mut App) -> impl IntoElement {
    let LimitRowInputs {
        id_prefix,
        label,
        bps,
        on_down,
        on_up,
    } = inputs;
    let value = crate::pages::downloads::format_rate_limit(bps);
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w(rems(10.0))
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label.to_string()),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    Button::new(format!("{id_prefix}-down"))
                        .ghost()
                        .small()
                        .label("−")
                        .on_click(move |_, window, cx| on_down(window, cx)),
                )
                .child(
                    div()
                        .id(format!("{id_prefix}-value"))
                        .role(gpui_kit::Role::Label)
                        .aria_label(value.clone())
                        .test_support()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(value),
                )
                .child(
                    Button::new(format!("{id_prefix}-up"))
                        .ghost()
                        .small()
                        .label("+")
                        .on_click(move |_, window, cx| on_up(window, cx)),
                ),
        )
}

pub(super) fn save_button(on_save: SettingsHandler) -> impl IntoElement {
    div().child(
        Button::new("settings-save")
            .primary()
            .label("SAVE SETTINGS")
            .on_click(move |_, window, cx| on_save(window, cx)),
    )
}

pub(super) fn security_header(cx: &mut App) -> impl IntoElement {
    section::section_header(section::SECTION_TITLES[6], SECURITY_HELP, cx)
}

pub(super) fn adult_blocking_row(cx: &mut App) -> impl IntoElement {
    section::row("Adult blocking", &adult_blocking_status(), cx)
}

pub(super) fn moderation_status_row(status: &str, cx: &mut App) -> impl IntoElement {
    section::row("Adult-content blocking", status, cx)
}

pub(super) fn security_panel(diagnostics: Option<&Diagnostics>, cx: &mut App) -> impl IntoElement {
    let mut panel = section::retained_panel(cx)
        .child(security_header(cx))
        .child(adult_blocking_row(cx));
    if let Some(diag) = diagnostics {
        panel = panel.child(moderation_status_row(&diag.moderation_status, cx));
    }
    panel
}

pub(super) fn diagnostics_panel(
    diagnostics: Option<&Diagnostics>,
    cx: &mut App,
) -> impl IntoElement {
    section::retained_panel(cx)
        .id("settings-diagnostics-panel")
        .test_support()
        .child(section::section_header(
            section::SECTION_TITLES[8],
            DIAGNOSTICS_HELP,
            cx,
        ))
        .child(render_diagnostics(diagnostics, cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diagnostics(vpn_probe_failed: bool) -> Diagnostics {
        Diagnostics {
            player_bin: "vlc".to_string(),
            player_present: true,
            mpv_present: false,
            ytdlp_bin: "yt-dlp".to_string(),
            ytdlp_version: Some("2026.12.06".to_string()),
            ffmpeg_version: Some("7.1".to_string()),
            vpn_interfaces: vec!["eth0".to_string()],
            vpn_connected: false,
            vpn_interface: None,
            vpn_interface_up: false,
            vpn_route_interface: None,
            vpn_egress_interfaces: Vec::new(),
            vpn_failure: Some("could not parse route table".to_string()),
            vpn_probe_failed,
            history_file: "history.json".to_string(),
            library_dirs: Vec::new(),
            moderation_status: "status".to_string(),
            artwork_cache_bytes: None,
            webview_status: "Built OK".to_string(),
            torrent_compiled_in: false,
            torrent_status: "Engine not compiled in".to_string(),
            tvmaze_cache_bytes: None,
            tvmaze_cache_files: None,
            tools_cache_bytes: None,
            verdict_cache_entries: 0,
            watchlist_file: "watchlist.json".to_string(),
        }
    }

    #[test]
    fn torrent_discovery_labels_name_public_and_local_only_modes() {
        assert_eq!(torrent_discovery_label(DiscoveryMode::Public), "Public");
        assert_eq!(torrent_discovery_label(DiscoveryMode::Local), "Local only");
        assert!(NETWORK_HELP.contains("Torrent discovery defaults to Public"));
        assert!(NETWORK_HELP.contains("Local only"));
    }

    #[test]
    fn torrent_discovery_label_matches_effective_policy() {
        use crate::services::settings_service::effective_discovery_mode;

        assert_eq!(
            torrent_discovery_label(effective_discovery_mode(
                DiscoveryMode::Local,
                Some("public"),
                false
            )),
            "Local only"
        );
        assert_eq!(
            torrent_discovery_label(effective_discovery_mode(
                DiscoveryMode::Public,
                Some("local"),
                false
            )),
            "Local only"
        );
        assert_eq!(
            torrent_discovery_label(effective_discovery_mode(
                DiscoveryMode::Public,
                Some("public"),
                false
            )),
            "Public"
        );
    }

    #[test]
    fn vpn_status_reports_probe_failure_instead_of_not_detected() {
        let status = vpn_status(&diagnostics(true));
        assert_eq!(status, "Route check failed (could not parse route table)");
        assert!(!status.contains("not detected"), "{status}");
        let disconnected = vpn_status(&diagnostics(false));
        assert!(
            disconnected.starts_with("VPN not detected ("),
            "{disconnected}"
        );
        assert!(
            !disconnected.contains("protected") && !disconnected.contains("Protected"),
            "{disconnected}"
        );
    }

    #[test]
    fn vpn_status_reports_detected_routes_with_vpn_wording() {
        let mut connected = diagnostics(false);
        connected.vpn_connected = true;
        connected.vpn_route_interface = Some("tun0".to_string());
        assert_eq!(
            vpn_status(&connected),
            "VPN detected via tun0 (active route verified)"
        );
        connected.vpn_route_interface = None;
        connected.vpn_egress_interfaces = vec!["tun0".to_string(), "wg0".to_string()];
        assert_eq!(
            vpn_status(&connected),
            "VPN detected via tun0, wg0 (active route verified)"
        );
        connected.vpn_egress_interfaces.clear();
        assert_eq!(
            vpn_status(&connected),
            "VPN detected (active route verified)"
        );
        let mut interface_up = diagnostics(false);
        interface_up.vpn_interface_up = true;
        let status = vpn_status(&interface_up);
        assert!(status.starts_with("VPN not detected ("), "{status}");
    }
}
