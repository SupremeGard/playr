use super::*;

#[test]
fn session_dir_is_unique_per_call_and_keeps_infohash_prefix() {
    let infohash = "a779fa758f2229586eebc2e5960eb32fe5659596";
    let first = session_dir(infohash);
    let second = session_dir(infohash);
    assert_ne!(first, second);
    for dir in [&first, &second] {
        assert_eq!(
            dir.parent().and_then(|p| p.file_name()),
            Some(std::ffi::OsStr::new("playr-torrent"))
        );
        let leaf = dir
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        assert!(
            leaf.starts_with(&format!("{infohash}-{}-", std::process::id())),
            "{leaf}"
        );
    }
    assert_eq!(
        session_leaf_name(infohash, 7, 42, 3),
        format!("{infohash}-7-42-3")
    );
}

#[cfg(feature = "embedded-torrent")]
#[test]
fn magnet_play_options_preserve_serve_fields_and_vpn_policy() {
    use crate::embedded::VpnPolicy;
    use crate::player::Audio;

    let opts = MagnetServeOptions {
        season: Some(2),
        episode: Some(5),
        file_hint: Some("S02E05"),
        keep: true,
        vpn_iface: Some("wg0"),
        vpn_policy: VpnPolicy::AllowAbsent,
        discovery: crate::embedded::TorrentDiscoveryConfig::public_in("/tmp/playr-test-state"),
    };
    let play = magnet_play_options(&opts);
    assert_eq!(play.player_args, &[] as &[String]);
    assert_eq!(play.audio, Audio::WithVideo);
    assert_eq!(play.season, Some(2));
    assert_eq!(play.episode, Some(5));
    assert_eq!(play.file_hint, Some("S02E05"));
    assert_eq!(play.sub_lang, None);
    assert_eq!(play.sub_pick, None);
    assert!(play.keep);
    assert_eq!(play.start_secs, None);
    assert!(play.initial_peers.is_none());
    assert_eq!(play.discovery, opts.discovery);
    assert_eq!(play.download_limit_bps, None);
    assert_eq!(play.upload_limit_bps, None);
    assert_eq!(play.vpn_iface, Some("wg0"));
    assert_eq!(play.vpn_policy, VpnPolicy::AllowAbsent);
}
