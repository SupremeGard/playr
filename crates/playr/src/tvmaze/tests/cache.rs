use super::*;

#[cfg(unix)]
#[test]
fn write_episode_cache_does_not_follow_symlink_at_the_old_temp_name() {
    let dir = tempfile::tempdir().expect("tempdir");
    let victim = dir.path().join("victim.txt");
    fs::write(&victim, "untouched").expect("seed victim");
    let cache_path = dir.path().join("tvmaze-episodes-1.json");
    let old_temp = dir
        .path()
        .join(format!("tvmaze-episodes-1.json.{}.tmp", std::process::id()));
    std::os::unix::fs::symlink(&victim, &old_temp).expect("plant symlink");
    write_episode_cache(&cache_path, &[ep(1, 1, Some("Pilot"))], 100)
        .expect("cache write succeeds");
    assert_eq!(
        fs::read_to_string(&victim).expect("read victim"),
        "untouched",
        "cache write must not write through the planted symlink"
    );
    assert!(cache_path.exists(), "cache landed at the destination");
}

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    _lock: MutexGuard<'static, ()>,
    previous_cache_dir: Option<std::ffi::OsString>,
    previous_api: Option<std::ffi::OsString>,
}

impl EnvGuard {
    #[expect(
        unsafe_code,
        reason = "edition 2024 makes env::set_var unsafe; ENV_LOCK serializes the mutation"
    )]
    fn set(cache_dir: &Path, api: &str) -> Self {
        let lock = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let guard = Self {
            _lock: lock,
            previous_cache_dir: env::var_os("PLAYR_TVMAZE_CACHE_DIR"),
            previous_api: env::var_os("PLAYR_TVMAZE_API"),
        };
        // SAFETY: `lock` is moved into `guard` before the writes, and the guard keeps
        // ENV_LOCK held for the full mutation window, serializing these writes with
        // other tests that take it.
        unsafe {
            env::set_var("PLAYR_TVMAZE_CACHE_DIR", cache_dir);
            env::set_var("PLAYR_TVMAZE_API", api);
        }
        guard
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        restore_env("PLAYR_TVMAZE_CACHE_DIR", self.previous_cache_dir.as_ref());
        restore_env("PLAYR_TVMAZE_API", self.previous_api.as_ref());
    }
}

#[expect(
    unsafe_code,
    reason = "edition 2024 makes env::set_var/remove_var unsafe; only called from EnvGuard::drop under ENV_LOCK"
)]
fn restore_env(name: &str, value: Option<&std::ffi::OsString>) {
    // SAFETY: the sole caller is `EnvGuard::drop`, which still holds ENV_LOCK
    // while the guard's fields are alive and being restored.
    unsafe {
        match value {
            Some(value) => env::set_var(name, value),
            None => env::remove_var(name),
        }
    }
}

fn serve_once(body: &str) -> String {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind one-shot server");
    let base = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().expect("server addr").port()
    );
    let body = body.to_string();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut head: Vec<u8> = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        head.extend_from_slice(&buf[..n]);
                        if head.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                }
            }
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
}

fn seed_cache(dir: &Path, show_id: u64, episodes: &[EpisodeInfo], fetched_at: u64) {
    fs::create_dir_all(dir).expect("cache dir");
    let path = episodes_cache_path(show_id, Some(dir.to_path_buf()));
    let text = serde_json::to_string_pretty(&encode_episodes_cache(episodes, fetched_at))
        .expect("cache encodes");
    fs::write(&path, text).expect("seed cache file");
}

#[test]
fn episode_cache_file_name_pattern_is_strict() {
    assert!(is_episode_cache_file_name("tvmaze-episodes-1.json"));
    assert!(is_episode_cache_file_name("tvmaze-episodes-17861.json"));
    assert!(!is_episode_cache_file_name("tvmaze-episodes-.json"));
    assert!(!is_episode_cache_file_name("tvmaze-episodes-x.json"));
    assert!(!is_episode_cache_file_name("tvmaze-episodes-1.json.bak"));
    assert!(!is_episode_cache_file_name("history.json"));
    assert!(!is_episode_cache_file_name("vistora-settings.json"));
    assert!(!cache_dir().as_os_str().is_empty());
}

#[test]
fn cache_path_joins_the_given_dir() {
    assert_eq!(
        episodes_cache_path(17861, Some(PathBuf::from("/state/playr"))),
        PathBuf::from("/state/playr/tvmaze-episodes-17861.json")
    );
    assert_eq!(
        episodes_cache_path(42, None),
        PathBuf::from("tvmaze-episodes-42.json")
    );
}

#[test]
fn cache_roundtrip_includes_nameless_episodes() {
    let episodes = vec![
        ep(1, 1, Some("Pilot")),
        ep(1, 2, None),
        ep(2, 1, Some("Back")),
    ];
    let value = encode_episodes_cache(&episodes, 1_700_000_000);
    assert_eq!(value.get("version"), Some(&json!(1)));
    assert_eq!(value.get("fetched_at"), Some(&json!(1_700_000_000)));
    assert_eq!(
        value
            .get("episodes")
            .and_then(|eps| eps.get(1))
            .and_then(|e| e.get("name")),
        Some(&Value::Null)
    );
    assert_eq!(
        decode_episodes_cache(&value),
        Some(CachedEpisodes {
            fetched_at: 1_700_000_000,
            episodes,
        })
    );
    let hand_written = json!({
        "version": 1, "fetched_at": 5,
        "episodes": [{"season": 3, "episode": 8}]
    });
    assert_eq!(
        decode_episodes_cache(&hand_written),
        Some(CachedEpisodes {
            fetched_at: 5,
            episodes: vec![ep(3, 8, None)],
        })
    );
}

#[test]
fn cache_roundtrip_preserves_image_runtime_and_airdate() {
    let episodes = vec![
        ep_art(
            1,
            1,
            Some("Pilot"),
            Some("https://img.example.com/ep1-medium.jpg"),
            Some(42),
            Some("2024-01-01"),
        ),
        ep_art(1, 2, None, None, None, None),
    ];
    let value = encode_episodes_cache(&episodes, 1_700_000_100);
    let first = value
        .get("episodes")
        .and_then(|eps| eps.get(0))
        .expect("first cached episode");
    assert_eq!(
        first.get("image"),
        Some(&json!("https://img.example.com/ep1-medium.jpg"))
    );
    assert_eq!(first.get("runtime"), Some(&json!(42)));
    assert_eq!(first.get("airdate"), Some(&json!("2024-01-01")));
    let second = value
        .get("episodes")
        .and_then(|eps| eps.get(1))
        .expect("second cached episode");
    assert_eq!(second.get("image"), Some(&Value::Null));
    assert_eq!(second.get("runtime"), Some(&Value::Null));
    assert_eq!(second.get("airdate"), Some(&Value::Null));
    assert_eq!(
        decode_episodes_cache(&value),
        Some(CachedEpisodes {
            fetched_at: 1_700_000_100,
            episodes,
        })
    );
}

#[test]
fn cache_old_format_without_new_fields_decodes_as_none() {
    let old_format = json!({
        "version": 1, "fetched_at": 5,
        "episodes": [
            {"season": 3, "episode": 8, "name": "Das Paradies"},
            {"season": 3, "episode": 9, "name": null},
            {"season": 3, "episode": 10}
        ]
    });
    assert_eq!(
        decode_episodes_cache(&old_format),
        Some(CachedEpisodes {
            fetched_at: 5,
            episodes: vec![
                ep(3, 8, Some("Das Paradies")),
                ep(3, 9, None),
                ep(3, 10, None),
            ],
        })
    );
    let degraded = json!({
        "version": 1, "fetched_at": 6,
        "episodes": [
            {"season": 1, "episode": 1, "name": "Pilot",
             "image": 42, "runtime": "long", "airdate": 20_240_101},
            {"season": 1, "episode": 2, "name": "Next",
             "image": "  ", "runtime": -3, "airdate": "  "}
        ]
    });
    assert_eq!(
        decode_episodes_cache(&degraded),
        Some(CachedEpisodes {
            fetched_at: 6,
            episodes: vec![ep(1, 1, Some("Pilot")), ep(1, 2, Some("Next")),],
        })
    );
}

#[test]
fn cache_decode_malformed_documents_are_none() {
    for value in [
        json!(null),
        json!([]),
        json!({}),
        json!({"version": 99, "fetched_at": 1, "episodes": []}),
        json!({"version": "1", "fetched_at": 1, "episodes": []}),
        json!({"version": 1, "episodes": []}),
        json!({"version": 1, "fetched_at": "now", "episodes": []}),
        json!({"version": 1, "fetched_at": 1}),
        json!({"version": 1, "fetched_at": 1, "episodes": {}}),
    ] {
        assert_eq!(decode_episodes_cache(&value), None, "input: {value}");
    }
    let partial = json!({
        "version": 1, "fetched_at": 7,
        "episodes": [
            {"season": 1, "episode": 1, "name": "Pilot"},
            {"season": "one", "episode": 2},
            {"season": 1, "episode": 3, "name": 42},
            null
        ]
    });
    assert_eq!(
        decode_episodes_cache(&partial),
        Some(CachedEpisodes {
            fetched_at: 7,
            episodes: vec![ep(1, 1, Some("Pilot"))],
        })
    );
}

#[test]
fn cache_ttl_fresh_stale_and_future_boundaries() {
    let fetched_at = 1_000_000;
    assert!(cache_fresh(fetched_at, fetched_at));
    assert!(cache_fresh(
        fetched_at,
        fetched_at + EPISODE_CACHE_TTL_SECS - 1
    ));
    assert!(!cache_fresh(
        fetched_at,
        fetched_at + EPISODE_CACHE_TTL_SECS
    ));
    assert!(!cache_fresh(
        fetched_at,
        fetched_at + EPISODE_CACHE_TTL_SECS + 1
    ));
    assert!(cache_fresh(fetched_at, fetched_at - 1));
    assert!(cache_fresh(u64::MAX, 0));
    assert!(!cache_fresh(0, u64::MAX));
}

#[test]
fn episodes_fresh_cache_short_circuits_without_network() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _env = EnvGuard::set(dir.path(), "http://127.0.0.1:1");
    let seeded = dark_episodes();
    seed_cache(dir.path(), 17861, &seeded, now_secs());

    assert_eq!(episodes(17861).expect("fresh cache serves"), seeded);
}

#[test]
fn episodes_stale_cache_is_served_when_the_fetch_fails() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _env = EnvGuard::set(dir.path(), "http://127.0.0.1:1");
    let seeded = dark_episodes();
    seed_cache(dir.path(), 17861, &seeded, 0);

    assert_eq!(episodes(17861).expect("stale cache rescues"), seeded);
}

#[test]
fn episodes_malformed_cache_is_treated_as_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _env = EnvGuard::set(dir.path(), "http://127.0.0.1:1");
    let path = episodes_cache_path(17861, Some(dir.path().to_path_buf()));
    fs::write(&path, "{not json").expect("write corrupt cache");
    assert_eq!(load_episode_cache(&path), None);

    assert!(episodes(17861).is_err());
}

#[test]
fn episodes_stale_cache_is_refreshed_from_the_api() {
    let dir = tempfile::tempdir().expect("tempdir");
    let base = serve_once(EPISODES_JSON);
    let _env = EnvGuard::set(dir.path(), &base);
    seed_cache(dir.path(), 17861, &dark_episodes(), 0);
    let before = now_secs();

    let fetched = episodes(17861).expect("fetch succeeds");
    assert_eq!(
        fetched,
        vec![
            ep_art(1, 1, Some("Pilot"), None, None, Some("2013-06-24")),
            ep_art(1, 2, Some("The Fire"), None, None, Some("2013-07-01")),
            ep_art(1, 3, Some("Manhunt"), None, None, Some("2013-07-08")),
        ]
    );

    let path = episodes_cache_path(17861, Some(dir.path().to_path_buf()));
    let cached = load_episode_cache(&path).expect("cache rewritten");
    assert_eq!(cached.episodes, fetched);
    assert!(cached.fetched_at >= before && cache_fresh(cached.fetched_at, now_secs()));
}

#[test]
fn episodes_empty_api_list_is_returned_uncached() {
    let dir = tempfile::tempdir().expect("tempdir");
    let base = serve_once("[]");
    let _env = EnvGuard::set(dir.path(), &base);

    assert_eq!(episodes(17861).expect("empty list is Ok"), Vec::new());
    let path = episodes_cache_path(17861, Some(dir.path().to_path_buf()));
    assert!(
        !path.exists(),
        "empty lists must not be pinned in the cache"
    );
}
