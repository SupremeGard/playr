use super::setup::ytdlp_kind;
use crate::cli::{Cli, DoctorArgs};
use crate::player::Player;

pub(super) fn doctor(cli: &Cli, args: &DoctorArgs) {
    let report = collect_doctor(cli);
    if args.json {
        println!("{}", doctor_json(&report));
    } else {
        print!("{}", doctor_text(&report));
    }
}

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
    bin: Option<String>,
    kind: Option<&'static str>,
    version: Option<String>,
}

#[derive(Debug)]
struct DoctorFfmpeg {
    bin: Option<String>,
    kind: Option<&'static str>,
    version: Option<String>,
}

#[derive(Debug)]
struct DoctorVpn {
    present: bool,
    interface: Option<String>,
    configured: Option<String>,
    interfaces: Vec<String>,
    egress_interfaces: Vec<String>,
    failure: Option<String>,
    interface_up: bool,
    probe_failed: bool,
}

#[derive(Debug)]
struct DoctorHistory {
    path: String,
    exists: bool,
}

fn collect_doctor(cli: &Cli) -> DoctorReport {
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

    let resolved = crate::tools::resolve_ytdlp_bin(&cli.ytdlp_bin);
    let ytdlp = crate::tools::probe_version(&resolved).map_or(
        DoctorYtDlp {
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
    let vpn_status = crate::embedded::vpn_gate_status(cli.vpn_iface.as_deref());

    let history_path = crate::history::default_history_path();

    DoctorReport {
        playr_version: env!("CARGO_PKG_VERSION"),
        player,
        ytdlp,
        ffmpeg,
        vpn: DoctorVpn {
            present: vpn_status.connected,
            interface: vpn_status.matched_interface,
            configured: cli.vpn_iface.clone(),
            interfaces: ifaces,
            egress_interfaces: vpn_status.egress_interfaces,
            failure: vpn_status.failure,
            interface_up: vpn_status.interface_up,
            probe_failed: vpn_status.probe_failed,
        },
        history: DoctorHistory {
            exists: history_path.is_file(),
            path: history_path.display().to_string(),
        },
        embedded_torrent: cfg!(feature = "embedded-torrent"),
    }
}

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
        match report.vpn.interface.as_deref() {
            Some(name) => lines.push(format!("vpn route: VPN detected via {name}")),
            None => lines.push("vpn route: VPN detected".to_string()),
        }
    } else if report.vpn.probe_failed {
        let failure = report
            .vpn
            .failure
            .as_deref()
            .unwrap_or("VPN route check failed");
        lines.push(format!(
            "vpn route: VPN not detected (route check failed: {failure})"
        ));
    } else if report.vpn.interface_up {
        let failure = report
            .vpn
            .failure
            .as_deref()
            .unwrap_or("active route is not using the VPN interface");
        lines.push(format!("vpn route: VPN not detected ({failure})"));
    } else {
        lines.push("vpn route: VPN not detected".to_string());
    }

    lines.push(format!("history: {}", report.history.path));

    let mut text = lines.join("\n");
    text.push('\n');
    text
}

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
            "egress_interfaces": report.vpn.egress_interfaces,
            "failure": report.vpn.failure,
            "probe_failed": report.vpn.probe_failed,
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
                egress_interfaces: vec!["wg0".to_string()],
                failure: None,
                interface_up: true,
                probe_failed: false,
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
        assert_eq!(
            value["vpn"]["egress_interfaces"],
            serde_json::json!(["wg0"])
        );
        assert!(value["vpn"]["failure"].is_null());
        assert_eq!(value["vpn"]["probe_failed"], false);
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
        report.vpn = DoctorVpn {
            present: true,
            interface: None,
            configured: None,
            interfaces: Vec::new(),
            egress_interfaces: Vec::new(),
            failure: None,
            interface_up: true,
            probe_failed: false,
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
        assert_eq!(value["vpn"]["egress_interfaces"], serde_json::json!([]));
        assert!(value["vpn"]["failure"].is_null());
        assert_eq!(value["history"]["exists"], false);
    }

    #[test]
    fn doctor_json_managed_ffmpeg_reports_path_kind_and_raw_version() {
        let mut report = doctor_report();
        report.ffmpeg = DoctorFfmpeg {
            bin: Some("/tools/ffmpeg".to_string()),
            kind: Some("managed"),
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
    fn doctor_text_renders_the_five_tool_lines() {
        let text = doctor_text(&doctor_report());
        assert_eq!(
            text,
            "player: vlc (found)\n\
             yt-dlp: yt-dlp (system) 2026.12.06\n\
             ffmpeg: ffmpeg (system) ffmpeg version 7.1\n\
             vpn route: VPN detected via wg0\n\
             history: /tmp/history.json\n"
        );
    }

    #[test]
    fn doctor_text_reports_missing_vpn_and_failed_route_detection() {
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
            present: false,
            interface: None,
            configured: None,
            interfaces: vec!["eth0".to_string(), "tun0".to_string()],
            egress_interfaces: vec!["eth0".to_string()],
            failure: Some("IPv4 route for 1.1.1.1 uses eth0".to_string()),
            interface_up: true,
            probe_failed: false,
        };

        assert_eq!(
            doctor_text(&report),
            "player: vlc (not found)\n\
             yt-dlp: MISSING (run `playr setup` to install one)\n\
             ffmpeg: ffmpeg (system)\n\
             vpn route: VPN not detected (IPv4 route for 1.1.1.1 uses eth0)\n\
             history: /tmp/history.json\n"
        );

        report.vpn.interface_up = false;
        assert!(doctor_text(&report).contains("vpn route: VPN not detected\n"));
    }

    #[test]
    fn doctor_reports_vpn_probe_failure_instead_of_missing_vpn() {
        let mut report = doctor_report();
        report.vpn = DoctorVpn {
            present: false,
            interface: None,
            configured: None,
            interfaces: Vec::new(),
            egress_interfaces: Vec::new(),
            failure: Some("could not read /proc/net/route: permission denied".to_string()),
            interface_up: false,
            probe_failed: true,
        };

        let text = doctor_text(&report);
        assert!(
            text.contains(
                "vpn route: VPN not detected (route check failed: could not read /proc/net/route: permission denied)"
            ),
            "{text}"
        );
        assert!(!text.contains("vpn route: VPN detected"), "{text}");
        let value: serde_json::Value =
            serde_json::from_str(&doctor_json(&report)).expect("doctor_json emits valid JSON");
        assert_eq!(value["vpn"]["present"], false);
        assert_eq!(value["vpn"]["probe_failed"], true);
        assert_eq!(
            value["vpn"]["failure"],
            "could not read /proc/net/route: permission denied"
        );
    }
}
