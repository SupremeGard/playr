//! `playr doctor` diagnostic collection and text/JSON rendering.

use super::setup::ytdlp_kind;
use crate::cli::{Cli, DoctorArgs};
use crate::player::Player;

/// `playr doctor`: print one diagnostic line per environment piece and
/// always exit 0 (a diagnostic, never a failure).
pub(super) fn doctor(cli: &Cli, args: &DoctorArgs) {
    // Collect every check once, then render: `--json` and the legacy
    // text lines are two views of the same [`DoctorReport`], so they
    // can never disagree (and no probe runs twice). Failures degrade
    // to `found: false` / `null` exactly as the text lines degrade to
    // `not found` / `MISSING` — never an error out of doctor.
    let report = collect_doctor(cli);
    if args.json {
        println!("{}", doctor_json(&report));
    } else {
        print!("{}", doctor_text(&report));
    }
}

/// The collected `playr doctor` checks, before rendering. Text
/// ([`doctor_text`]) and JSON ([`doctor_json`]) are pure views of
/// this, so the schema is testable without system probes.
#[derive(Debug)]
struct DoctorReport {
    playr_version: &'static str,
    player: DoctorPlayer,
    ytdlp: DoctorYtDlp,
    ffmpeg: DoctorFfmpeg,
    vpn: DoctorVpn,
    history: DoctorHistory,
    embedded_torrent: bool,
}

#[derive(Debug)]
struct DoctorPlayer {
    bin: String,
    found: bool,
}

#[derive(Debug)]
struct DoctorYtDlp {
    /// Resolved bin; `Some` exactly when found (the version probe
    /// succeeded — see [`collect_doctor`]).
    bin: Option<String>,
    kind: Option<&'static str>,
    version: Option<String>,
}

#[derive(Debug)]
struct DoctorFfmpeg {
    /// Bin/path string; `Some` exactly when found (system or managed).
    bin: Option<String>,
    kind: Option<&'static str>,
    /// Raw first-line probe string, unparsed.
    version: Option<String>,
}

#[derive(Debug)]
struct DoctorVpn {
    present: bool,
    /// Configured-or-first-match interface name. `None` both when
    /// absent and when present-but-unnamed (the text renderer keeps
    /// the legacy `present` literal for the latter — see
    /// [`doctor_text`]).
    interface: Option<String>,
    /// `cli.vpn_iface` verbatim.
    configured: Option<String>,
    /// Every interface `list_interfaces` returned (Up adapters on
    /// Windows), so users can pick an exact `--vpn-iface` name for
    /// desktop VPNs whose adapter names the defaults do not cover.
    interfaces: Vec<String>,
}

#[derive(Debug)]
struct DoctorHistory {
    path: String,
    exists: bool,
}

/// Probe every doctor check once. Each tool's `found` semantics are
/// exactly the legacy text lines': the player needs only a parseable
/// command plus PATH presence, while yt-dlp counts as present only
/// when its `--version` probe answers (a bare existence check would
/// report a broken binary as healthy).
///
/// Note: `list_interfaces` enumerates up interfaces under
/// `/sys/class/net` on Linux and Up adapters via PowerShell on
/// Windows; other platforms return an empty list, which JSON
/// exposes honestly (`present: false`).
fn collect_doctor(cli: &Cli) -> DoctorReport {
    // Player: the parsed bin plus PATH presence (no version probe).
    // Probing `player --version` is deliberately not done: players
    // take many unrelated flags (`mpv --fs`, VLC's GUI switches), so
    // there is no safe universal version invocation — hence the JSON
    // `version` is always null in v1.
    let player = Player::parse(&cli.player).map_or_else(
        |_| DoctorPlayer {
            bin: cli.player.clone(),
            found: false,
        },
        |player| DoctorPlayer {
            bin: player.bin().to_string(),
            found: crate::util::command_exists(player.bin()),
        },
    );

    // yt-dlp: found keys off the version probe, not existence.
    let resolved = crate::tools::resolve_ytdlp_bin(&cli.ytdlp_bin);
    let ytdlp = crate::tools::probe_version(&resolved).map_or_else(
        || DoctorYtDlp {
            bin: None,
            kind: None,
            version: None,
        },
        |version| DoctorYtDlp {
            kind: Some(ytdlp_kind(&resolved, &cli.ytdlp_bin)),
            bin: Some(resolved),
            version: Some(version),
        },
    );

    let ffmpeg = if crate::util::command_exists("ffmpeg") {
        DoctorFfmpeg {
            bin: Some("ffmpeg".to_string()),
            kind: Some("system"),
            version: crate::tools::probe_version("ffmpeg"),
        }
    } else if let Some(managed) = crate::tools::provisioned_path(
        crate::tools::Tool::Ffmpeg,
        &crate::tools::default_tools_dir(),
    ) {
        DoctorFfmpeg {
            version: crate::tools::probe_version(&managed.to_string_lossy()),
            bin: Some(managed.display().to_string()),
            kind: Some("managed"),
        }
    } else {
        DoctorFfmpeg {
            bin: None,
            kind: None,
            version: None,
        }
    };

    let ifaces = crate::embedded::list_interfaces();
    let vpn_present = crate::embedded::vpn_present(&ifaces, cli.vpn_iface.as_deref());
    let vpn_interface = vpn_present
        .then(|| {
            ifaces
                .iter()
                .find(|iface| {
                    crate::embedded::vpn_present(
                        std::slice::from_ref(*iface),
                        cli.vpn_iface.as_deref(),
                    )
                })
                .cloned()
        })
        .flatten();

    let history_path = crate::history::default_history_path();

    DoctorReport {
        playr_version: env!("CARGO_PKG_VERSION"),
        player,
        ytdlp,
        ffmpeg,
        vpn: DoctorVpn {
            present: vpn_present,
            interface: vpn_interface,
            configured: cli.vpn_iface.clone(),
            interfaces: ifaces,
        },
        history: DoctorHistory {
            exists: history_path.is_file(),
            path: history_path.display().to_string(),
        },
        embedded_torrent: cfg!(feature = "embedded-torrent"),
    }
}

/// The legacy five-line text rendering of a [`DoctorReport`], byte
/// for byte what doctor printed before `--json` existed. Pure: no
/// probing (collected versions are reused, including ffmpeg's —
/// [`version_suffix`] remains for `setup`).
fn doctor_text(report: &DoctorReport) -> String {
    let mut lines = Vec::with_capacity(5);

    lines.push(format!(
        "player: {} ({})",
        report.player.bin,
        if report.player.found {
            "found"
        } else {
            "not found"
        }
    ));

    match (&report.ytdlp.bin, &report.ytdlp.kind, &report.ytdlp.version) {
        (Some(bin), Some(kind), Some(version)) => {
            lines.push(format!("yt-dlp: {bin} ({kind}) {version}"));
        }
        _ => lines.push("yt-dlp: MISSING (run `playr setup` to install one)".to_string()),
    }

    match (
        &report.ffmpeg.bin,
        &report.ffmpeg.kind,
        &report.ffmpeg.version,
    ) {
        (Some(bin), Some(kind), version) => {
            let suffix = version
                .as_ref()
                .map_or_else(String::new, |version| format!(" {version}"));
            lines.push(format!("ffmpeg: {bin} ({kind}){suffix}"));
        }
        _ => lines.push("ffmpeg: MISSING (run `playr setup` to install one)".to_string()),
    }

    if report.vpn.present {
        // Legacy quirk preserved: present-but-unnamed renders the
        // literal `present` as the name (`present (present)`),
        // while JSON reports `interface: null` for the same state.
        let name = report.vpn.interface.as_deref().unwrap_or("present");
        lines.push(format!("vpn interface: present ({name})"));
    } else {
        lines.push("vpn interface: not present".to_string());
    }

    lines.push(format!("history: {}", report.history.path));

    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// One compact JSON object for `playr doctor --json`, mirroring
/// [`history_json`]'s style: absent values are explicit `null`s (not
/// omitted keys) for a stable schema. `player.version` is always
/// null in v1 (see [`collect_doctor`]).
fn doctor_json(report: &DoctorReport) -> String {
    serde_json::json!({
        "playr_version": report.playr_version,
        "player": {
            "bin": report.player.bin,
            "found": report.player.found,
            "version": None::<String>,
        },
        "ytdlp": {
            "bin": report.ytdlp.bin,
            "kind": report.ytdlp.kind,
            "found": report.ytdlp.bin.is_some(),
            "version": report.ytdlp.version,
        },
        "ffmpeg": {
            "bin": report.ffmpeg.bin,
            "kind": report.ffmpeg.kind,
            "found": report.ffmpeg.bin.is_some(),
            "version": report.ffmpeg.version,
        },
        "vpn": {
            "present": report.vpn.present,
            "interface": report.vpn.interface,
            "configured": report.vpn.configured,
            "interfaces": report.vpn.interfaces,
        },
        "history": {
            "path": report.history.path,
            "exists": report.history.exists,
        },
        "features": {
            "embedded_torrent": report.embedded_torrent,
        },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A report with every tool present, for the pure renderers.
    fn doctor_report() -> DoctorReport {
        DoctorReport {
            playr_version: "1.9.0",
            player: DoctorPlayer {
                bin: "vlc".to_string(),
                found: true,
            },
            ytdlp: DoctorYtDlp {
                bin: Some("yt-dlp".to_string()),
                kind: Some("system"),
                version: Some("2026.12.06".to_string()),
            },
            ffmpeg: DoctorFfmpeg {
                bin: Some("ffmpeg".to_string()),
                kind: Some("system"),
                version: Some("ffmpeg version 7.1".to_string()),
            },
            vpn: DoctorVpn {
                present: true,
                interface: Some("wg0".to_string()),
                configured: Some("wg0".to_string()),
                interfaces: vec!["wg0".to_string(), "eth0".to_string()],
            },
            history: DoctorHistory {
                path: "/tmp/history.json".to_string(),
                exists: true,
            },
            embedded_torrent: cfg!(feature = "embedded-torrent"),
        }
    }

    #[test]
    fn doctor_json_emits_the_full_schema_with_explicit_nulls() {
        let report = doctor_report();
        let value: serde_json::Value =
            serde_json::from_str(&doctor_json(&report)).expect("doctor_json emits valid JSON");

        assert_eq!(value["playr_version"], "1.9.0");
        assert_eq!(value["player"]["bin"], "vlc");
        assert_eq!(value["player"]["found"], true);
        // The player is never version-probed in v1.
        assert!(value["player"]["version"].is_null());
        assert_eq!(value["ytdlp"]["bin"], "yt-dlp");
        assert_eq!(value["ytdlp"]["kind"], "system");
        assert_eq!(value["ytdlp"]["found"], true);
        assert_eq!(value["ytdlp"]["version"], "2026.12.06");
        assert_eq!(value["ffmpeg"]["bin"], "ffmpeg");
        assert_eq!(value["ffmpeg"]["kind"], "system");
        assert_eq!(value["ffmpeg"]["found"], true);
        assert_eq!(value["ffmpeg"]["version"], "ffmpeg version 7.1");
        assert_eq!(value["vpn"]["present"], true);
        assert_eq!(value["vpn"]["interface"], "wg0");
        assert_eq!(value["vpn"]["configured"], "wg0");
        assert_eq!(
            value["vpn"]["interfaces"],
            serde_json::json!(["wg0", "eth0"])
        );
        assert_eq!(value["history"]["path"], "/tmp/history.json");
        assert_eq!(value["history"]["exists"], true);
        assert_eq!(
            value["features"]["embedded_torrent"],
            cfg!(feature = "embedded-torrent")
        );
    }

    #[test]
    fn doctor_json_missing_tools_are_null_and_not_found() {
        let mut report = doctor_report();
        report.ytdlp = DoctorYtDlp {
            bin: None,
            kind: None,
            version: None,
        };
        report.ffmpeg = DoctorFfmpeg {
            bin: None,
            kind: None,
            version: None,
        };
        // Present-but-unnamed VPN: present, but no interface name.
        report.vpn = DoctorVpn {
            present: true,
            interface: None,
            configured: None,
            interfaces: Vec::new(),
        };
        report.history.exists = false;

        let value: serde_json::Value =
            serde_json::from_str(&doctor_json(&report)).expect("doctor_json emits valid JSON");

        for tool in ["ytdlp", "ffmpeg"] {
            assert_eq!(value[tool]["found"], false, "{tool} must be not found");
            assert!(value[tool]["bin"].is_null(), "{tool}.bin must be null");
            assert!(value[tool]["kind"].is_null(), "{tool}.kind must be null");
            assert!(
                value[tool]["version"].is_null(),
                "{tool}.version must be null"
            );
        }
        assert_eq!(value["vpn"]["present"], true);
        assert!(value["vpn"]["interface"].is_null());
        assert!(value["vpn"]["configured"].is_null());
        assert_eq!(value["history"]["exists"], false);
    }

    #[test]
    fn doctor_json_managed_ffmpeg_reports_path_kind_and_raw_version() {
        let mut report = doctor_report();
        report.ffmpeg = DoctorFfmpeg {
            bin: Some("/tools/ffmpeg".to_string()),
            kind: Some("managed"),
            // A system ffmpeg whose probe fails keeps bin/kind with a
            // null version; the managed path carries its raw probe.
            version: None,
        };
        let value: serde_json::Value =
            serde_json::from_str(&doctor_json(&report)).expect("doctor_json emits valid JSON");
        assert_eq!(value["ffmpeg"]["bin"], "/tools/ffmpeg");
        assert_eq!(value["ffmpeg"]["kind"], "managed");
        assert_eq!(value["ffmpeg"]["found"], true);
        assert!(value["ffmpeg"]["version"].is_null());
    }

    #[test]
    fn doctor_text_renders_the_legacy_five_lines() {
        let text = doctor_text(&doctor_report());
        assert_eq!(
            text,
            "player: vlc (found)\n\
             yt-dlp: yt-dlp (system) 2026.12.06\n\
             ffmpeg: ffmpeg (system) ffmpeg version 7.1\n\
             vpn interface: present (wg0)\n\
             history: /tmp/history.json\n"
        );
    }

    #[test]
    fn doctor_text_missing_tools_and_present_but_unnamed_vpn() {
        let mut report = doctor_report();
        report.player.found = false;
        report.ytdlp = DoctorYtDlp {
            bin: None,
            kind: None,
            version: None,
        };
        report.ffmpeg = DoctorFfmpeg {
            bin: Some("ffmpeg".to_string()),
            kind: Some("system"),
            version: None,
        };
        report.vpn = DoctorVpn {
            present: true,
            interface: None,
            configured: None,
            interfaces: Vec::new(),
        };

        // Missing lines keep their legacy wording; a probe-less
        // ffmpeg has no trailing version suffix; the unnamed VPN
        // keeps the legacy `present (present)` literal.
        assert_eq!(
            doctor_text(&report),
            "player: vlc (not found)\n\
             yt-dlp: MISSING (run `playr setup` to install one)\n\
             ffmpeg: ffmpeg (system)\n\
             vpn interface: present (present)\n\
             history: /tmp/history.json\n"
        );

        report.vpn.present = false;
        assert!(doctor_text(&report).contains("vpn interface: not present\n"));
    }
}
