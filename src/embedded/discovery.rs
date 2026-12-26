#[cfg(any(feature = "embedded-torrent", test))]
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

#[cfg(any(feature = "embedded-torrent", test))]
use serde_json::{Map, Value};
#[cfg(any(feature = "embedded-torrent", test))]
use tracing::debug;

#[cfg(any(feature = "embedded-torrent", test))]
use crate::torrent::trackers;

use crate::torrent::discovery::{DiscoveryMode, TorrentDiscoveryConfig};

#[cfg(any(feature = "embedded-torrent", test))]
const NETWORK_STATE_FILE: &str = "torrent-network.json";
#[cfg(any(feature = "embedded-torrent", test))]
const DHT_STATE_FILE: &str = "dht.json";
#[cfg(any(feature = "embedded-torrent", test))]
pub(crate) const DEFAULT_PUBLIC_LISTEN_PORT: u16 = 42413;
#[cfg(any(feature = "embedded-torrent", test))]
const PUBLIC_LISTEN_PORT_ATTEMPTS: u16 = 16;

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn dht_state_path(state_dir: &Path) -> PathBuf {
    state_dir.join(DHT_STATE_FILE)
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn network_state_path(state_dir: &Path) -> PathBuf {
    state_dir.join(NETWORK_STATE_FILE)
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn effective_trackers(mode: DiscoveryMode, magnet: &str) -> Vec<String> {
    trackers::effective_trackers(mode, magnet)
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn probe_magnet(mode: DiscoveryMode, magnet: &str) -> String {
    trackers::probe_magnet(mode, magnet)
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn filter_initial_peers(mode: DiscoveryMode, peers: &[SocketAddr]) -> Vec<SocketAddr> {
    match mode {
        DiscoveryMode::Public => peers.to_vec(),
        DiscoveryMode::Local => peers
            .iter()
            .copied()
            .filter(|peer| peer.ip().is_loopback())
            .collect(),
    }
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn load_persisted_listen_port(path: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let port = value
        .as_object()?
        .get("listen_port")?
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())?;
    (port != 0).then_some(port)
}

#[cfg(any(feature = "embedded-torrent", test))]
pub(crate) fn save_persisted_listen_port(path: &Path, port: u16) -> std::io::Result<()> {
    if port == 0 {
        return Ok(());
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let mut object = Map::new();
    object.insert("listen_port".to_string(), Value::from(port));
    let text =
        serde_json::to_string_pretty(&Value::Object(object)).map_err(std::io::Error::other)?;
    crate::util::atomic_write_unique(
        path,
        format!("{text}\n").as_bytes(),
        crate::util::FileMode::User,
    )
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn port_available(port: u16) -> bool {
    std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).is_ok()
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn select_listen_port(
    preferred: Option<u16>,
    mut is_free: impl FnMut(u16) -> bool,
) -> u16 {
    if let Some(port) = preferred.filter(|port| *port != 0)
        && is_free(port)
    {
        return port;
    }
    for offset in 0..PUBLIC_LISTEN_PORT_ATTEMPTS {
        let port = DEFAULT_PUBLIC_LISTEN_PORT + offset;
        if Some(port) == preferred {
            continue;
        }
        if is_free(port) {
            return port;
        }
    }
    0
}

#[cfg(feature = "embedded-torrent")]
#[derive(Debug, Clone)]
pub(crate) struct DiscoveryPolicy {
    pub(crate) mode: DiscoveryMode,
    pub(crate) listen_addr: SocketAddr,
    pub(crate) listener_mode: librqbit::ListenerMode,
    pub(crate) enable_upnp_port_forwarding: bool,
    pub(crate) disable_trackers: bool,
    pub(crate) disable_local_service_discovery: bool,
    pub(crate) dht_state_path: Option<PathBuf>,
}

#[cfg(feature = "embedded-torrent")]
#[must_use]
pub(crate) fn discovery_policy(
    mode: DiscoveryMode,
    state_dir: Option<&Path>,
    magnet: &str,
    listen_port: u16,
) -> DiscoveryPolicy {
    let trackers = effective_trackers(mode, magnet);
    match mode {
        DiscoveryMode::Public => DiscoveryPolicy {
            mode,
            listen_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), listen_port),
            listener_mode: librqbit::ListenerMode::TcpAndUtp,
            enable_upnp_port_forwarding: true,
            disable_trackers: false,
            disable_local_service_discovery: false,
            dht_state_path: state_dir.map(dht_state_path),
        },
        DiscoveryMode::Local => DiscoveryPolicy {
            mode,
            listen_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            listener_mode: librqbit::ListenerMode::TcpOnly,
            enable_upnp_port_forwarding: false,
            disable_trackers: trackers.is_empty(),
            disable_local_service_discovery: true,
            dht_state_path: None,
        },
    }
}

#[cfg(feature = "embedded-torrent")]
fn session_options_from_policy(policy: &DiscoveryPolicy) -> librqbit::SessionOptions {
    let dht = match policy.mode {
        DiscoveryMode::Public => Some(librqbit::DhtSessionConfig {
            bootstrap_addrs: None,
            port: None,
            persistence: policy.dht_state_path.as_ref().map(|path| {
                librqbit::dht::DhtPersistenceConfig {
                    dump_interval: None,
                    config_filename: Some(path.clone()),
                }
            }),
        }),
        DiscoveryMode::Local => None,
    };
    let listener = librqbit::ListenerOptions {
        mode: policy.listener_mode,
        listen_addr: policy.listen_addr,
        enable_upnp_port_forwarding: policy.enable_upnp_port_forwarding,
        ipv4_only: true,
        ..librqbit::ListenerOptions::default()
    };
    librqbit::SessionOptions {
        dht,
        disable_trackers: policy.disable_trackers,
        disable_local_service_discovery: policy.disable_local_service_discovery,
        listen: Some(listener),
        ipv4_only: true,
        persistence: None,
        ..librqbit::SessionOptions::default()
    }
}

#[cfg(feature = "embedded-torrent")]
pub(crate) fn prepare_session_options(
    config: &TorrentDiscoveryConfig,
    magnet: &str,
) -> (librqbit::SessionOptions, Option<PathBuf>) {
    let mode = config.mode();
    if mode.is_local() {
        let policy = discovery_policy(mode, None, magnet, 0);
        return (session_options_from_policy(&policy), None);
    }
    let state_dir = config.state_dir().map(Path::to_path_buf);
    let port_path = state_dir.as_deref().map(network_state_path);
    let persisted = port_path.as_deref().and_then(load_persisted_listen_port);
    let port = select_listen_port(persisted, port_available);
    let policy = discovery_policy(mode, state_dir.as_deref(), magnet, port);
    (session_options_from_policy(&policy), port_path)
}

#[cfg(feature = "embedded-torrent")]
pub(crate) fn persist_bound_listen_port(path: Option<&Path>, session: &librqbit::Session) {
    let Some(path) = path else {
        return;
    };
    let Some(port) = session.listen_addr().map(|addr| addr.port()) else {
        return;
    };
    if let Err(error) = save_persisted_listen_port(path, port) {
        debug!(
            path = %path.display(),
            %error,
            "could not persist torrent listen port"
        );
    }
}

#[cfg(all(test, feature = "embedded-torrent"))]
mod tests {
    use super::*;
    use crate::torrent::discovery::DiscoveryMode;

    #[test]
    fn public_and_local_discovery_policies_are_distinct() {
        let state = Path::new("/tmp/playr-state");
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&tr=udp%3A%2F%2Ftracker.example.com%3A1337%2Fannounce&tr=http%3A%2F%2F127.0.0.1%3A8080%2Fannounce";
        let public = discovery_policy(DiscoveryMode::Public, Some(state), magnet, 42413);
        assert_eq!(public.mode, DiscoveryMode::Public);
        assert_eq!(
            public.listen_addr,
            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 42413)
        );
        assert!(public.listener_mode.tcp_enabled() && public.listener_mode.utp_enabled());
        assert!(public.enable_upnp_port_forwarding);
        assert!(!public.disable_trackers);
        assert!(!public.disable_local_service_discovery);
        assert_eq!(
            public.dht_state_path,
            Some(PathBuf::from("/tmp/playr-state/dht.json"))
        );
        let public_trackers = effective_trackers(DiscoveryMode::Public, magnet);
        assert!(
            public_trackers
                .iter()
                .any(|tracker| tracker == "udp://tracker.example.com:1337/announce")
        );
        assert!(
            public_trackers
                .iter()
                .any(|tracker| tracker == "udp://tracker.opentrackr.org:1337/announce")
        );

        let local = discovery_policy(DiscoveryMode::Local, Some(state), magnet, 42413);
        assert_eq!(local.mode, DiscoveryMode::Local);
        assert_eq!(
            local.listen_addr,
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
        );
        assert!(local.listener_mode.tcp_enabled() && !local.listener_mode.utp_enabled());
        assert!(!local.enable_upnp_port_forwarding);
        assert!(
            !local.disable_trackers,
            "loopback tracker alone enables tracker comms"
        );
        assert!(local.disable_local_service_discovery);
        assert_eq!(local.dht_state_path, None);
        assert_eq!(
            effective_trackers(DiscoveryMode::Local, magnet),
            vec!["http://127.0.0.1:8080/announce".to_string()]
        );

        let no_tracker_magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";
        let strict_local =
            discovery_policy(DiscoveryMode::Local, Some(state), no_tracker_magnet, 42413);
        assert_eq!(
            effective_trackers(DiscoveryMode::Local, no_tracker_magnet),
            Vec::<String>::new()
        );
        assert!(
            strict_local.disable_trackers,
            "local mode without loopback trackers disables tracker comms"
        );
    }

    #[test]
    fn session_options_follow_discovery_policy() {
        let state = Path::new("/tmp/playr-state");
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";
        let public = discovery_policy(DiscoveryMode::Public, Some(state), magnet, 42413);
        let options = session_options_from_policy(&public);
        let dht = options.dht.expect("public DHT enabled");
        let persistence = dht.persistence.expect("public DHT persisted");
        assert_eq!(
            persistence.config_filename,
            Some(PathBuf::from("/tmp/playr-state/dht.json"))
        );
        assert!(!options.disable_trackers);
        assert!(!options.disable_local_service_discovery);
        let listener = options.listen.expect("public listener");
        assert!(listener.mode.tcp_enabled() && listener.mode.utp_enabled());
        assert!(listener.enable_upnp_port_forwarding);
        assert_eq!(
            listener.listen_addr,
            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 42413)
        );

        let no_state = discovery_policy(DiscoveryMode::Public, None, magnet, 42413);
        assert_eq!(
            no_state.dht_state_path, None,
            "embedded discovery must not resolve profile state from history/env"
        );
        let no_state_options = session_options_from_policy(&no_state);
        assert!(
            no_state_options
                .dht
                .as_ref()
                .is_some_and(|dht| dht.persistence.is_none()),
            "public DHT persistence requires a caller-supplied state dir"
        );

        let local = discovery_policy(DiscoveryMode::Local, Some(state), magnet, 0);
        let options = session_options_from_policy(&local);
        assert!(options.dht.is_none());
        assert!(options.disable_trackers);
        assert!(options.disable_local_service_discovery);
        let listener = options.listen.expect("local listener");
        assert_eq!(
            listener.listen_addr,
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
        );
        assert!(!listener.enable_upnp_port_forwarding);
        assert!(listener.ipv4_only);
    }

    #[test]
    fn listen_port_reuses_persisted_port_and_falls_back_when_occupied() {
        let mut occupied = std::collections::HashSet::new();
        let preferred = 45000;
        assert_eq!(
            select_listen_port(Some(preferred), |_| true),
            preferred,
            "persisted free port is reused"
        );
        occupied.insert(preferred);
        occupied.insert(DEFAULT_PUBLIC_LISTEN_PORT);
        assert_eq!(
            select_listen_port(Some(preferred), |port| !occupied.contains(&port)),
            DEFAULT_PUBLIC_LISTEN_PORT + 1,
            "occupied persisted and default ports fall through to the next free port"
        );
        assert_eq!(
            select_listen_port(None, |port| port == DEFAULT_PUBLIC_LISTEN_PORT + 3),
            DEFAULT_PUBLIC_LISTEN_PORT + 3
        );
        assert_eq!(
            select_listen_port(Some(0), |_| true),
            DEFAULT_PUBLIC_LISTEN_PORT,
            "invalid persisted zero is ignored"
        );
        assert_eq!(
            select_listen_port(Some(5000), |_| false),
            0,
            "all candidates occupied falls back to an OS-assigned port"
        );
    }

    #[test]
    fn persisted_listen_port_round_trips_and_rejects_garbage() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = network_state_path(dir.path());
        assert_eq!(load_persisted_listen_port(&path), None, "missing file");
        save_persisted_listen_port(&path, 42424).expect("save port");
        assert_eq!(load_persisted_listen_port(&path), Some(42424));
        assert_eq!(
            serde_json::from_str::<Value>(&std::fs::read_to_string(&path).expect("read"))
                .expect("json"),
            serde_json::json!({"listen_port": 42424})
        );
        for bad in [
            "not json",
            "{}",
            r#"{"listen_port": 0}"#,
            r#"{"listen_port": "42424"}"#,
            r#"{"listen_port": 99999}"#,
            "[]",
        ] {
            std::fs::write(&path, bad).expect("write bad");
            assert_eq!(load_persisted_listen_port(&path), None, "{bad}");
        }
        save_persisted_listen_port(&path, 0).expect("zero is a no-op");
        assert_eq!(load_persisted_listen_port(&path), None);
    }

    #[test]
    fn discovery_config_resolves_state_paths_only_for_public_mode() {
        let state = PathBuf::from("/tmp/profile-state");
        let public = TorrentDiscoveryConfig::public_in(&state);
        assert_eq!(public.mode(), DiscoveryMode::Public);
        assert_eq!(public.state_dir(), Some(state.as_path()));
        let local = TorrentDiscoveryConfig::for_mode(DiscoveryMode::Local, Some(state.clone()));
        assert!(local.mode().is_local());
        assert_eq!(local.state_dir(), Some(state.as_path()));
        assert_eq!(DiscoveryMode::parse("LOCAL"), Some(DiscoveryMode::Local));
        assert_eq!(DiscoveryMode::parse("public"), Some(DiscoveryMode::Public));
        assert_eq!(DiscoveryMode::parse("unknown"), None);
    }
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn filter_initial_peers_keeps_only_loopback_in_local_mode() {
        let peers = [
            SocketAddr::from(([127, 0, 0, 1], 6881)),
            SocketAddr::from(([203, 0, 113, 7], 6881)),
            SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], 6881)),
        ];
        assert_eq!(
            filter_initial_peers(DiscoveryMode::Local, &peers),
            vec![peers[0], peers[2]]
        );
    }
}
