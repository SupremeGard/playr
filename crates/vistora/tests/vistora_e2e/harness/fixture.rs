use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use gpui_kit::TestAppContext;
use vistora::test_api;

use super::common::{restore_process_env, set_process_env};
use super::seed;

static E2E_LOCK: Mutex<()> = Mutex::new(());

static RUN_ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();

const ENV_KEYS: [&str; 24] = [
    "HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "TMPDIR",
    "PLAYR_LIBRARY",
    "PLAYR_PROFILE",
    "TMDB_API_KEY",
    "PLAYR_TMDB_API_KEY",
    "VISTORA_REDUCE_MOTION",
    "PLAYR_TEST_DIRECT_REMOTE_PROBE",
    "PLAYR_VISTORA_DOWNLOAD_DIR",
    "PLAYR_TVMAZE_API",
    "PLAYR_TVMAZE_CACHE_DIR",
    "PLAYR_KNABEN_URL",
    "PLAYR_YTS_URL",
    "PLAYR_ARCHIVE_API",
    "PLAYR_ARCHIVE_METADATA",
    "PLAYR_TMDB_API",
    "PLAYR_WIKIPEDIA_API",
    "PLAYR_TEST_ARTWORK_HOOK",
    "PLAYR_TEST_ARTWORK_DELAY_MS",
    "PLAYR_TEST_ENRICH_HOLD_FILE",
];

fn run_root() -> &'static Path {
    let dir = RUN_ROOT.get_or_init(|| {
        let dir = tempfile::Builder::new()
            .prefix("vistora-e2e-run-")
            .tempdir()
            .expect("run root tempdir");
        for name in ["home", "cache", "config", "data"] {
            std::fs::create_dir_all(dir.path().join(name)).expect("run root subdirectory");
        }
        dir
    });
    dir.path()
}

pub(crate) struct Fixture {
    state: tempfile::TempDir,
    _library: tempfile::TempDir,
    downloads: tempfile::TempDir,
    tv_cache: tempfile::TempDir,
    extra_dirs: Vec<tempfile::TempDir>,
    saved_env: Vec<(&'static str, Option<OsString>)>,
    _guard: MutexGuard<'static, ()>,
}

impl Fixture {
    pub(crate) fn new(cx: &mut TestAppContext) -> Self {
        let guard = E2E_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let saved_env = ENV_KEYS
            .iter()
            .map(|&key| (key, std::env::var_os(key)))
            .collect::<Vec<_>>();
        let state = tempfile::Builder::new()
            .prefix("vistora-e2e-state-")
            .tempdir()
            .expect("state tempdir");
        let library = tempfile::Builder::new()
            .prefix("vistora-e2e-library-")
            .tempdir()
            .expect("empty library tempdir");
        let downloads = tempfile::Builder::new()
            .prefix("vistora-e2e-downloads-")
            .tempdir()
            .expect("downloads tempdir");
        let tv_cache = tempfile::Builder::new()
            .prefix("vistora-e2e-tvmaze-")
            .tempdir()
            .expect("tvmaze cache tempdir");
        for key in ENV_KEYS {
            set_process_env(key, None);
        }
        for (key, subdir) in [
            ("HOME", "home"),
            ("XDG_CACHE_HOME", "cache"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
        ] {
            set_process_env(key, Some(&run_root().join(subdir).display().to_string()));
        }
        let tmp = state.path().join("tmp");
        std::fs::create_dir_all(&tmp).expect("flow tmp directory");
        set_process_env("TMPDIR", Some(&tmp.display().to_string()));
        set_process_env("XDG_STATE_HOME", Some(&state.path().display().to_string()));
        set_process_env("PLAYR_LIBRARY", Some(&library.path().display().to_string()));
        set_process_env(
            "PLAYR_VISTORA_DOWNLOAD_DIR",
            Some(&downloads.path().display().to_string()),
        );
        set_process_env(
            "PLAYR_TVMAZE_CACHE_DIR",
            Some(&tv_cache.path().display().to_string()),
        );
        set_process_env("PLAYR_TEST_DIRECT_REMOTE_PROBE", Some("ok"));
        test_api::test_invalidate_tmdb_key_cache();
        test_api::test_reset_tmdb_disk_loads();
        super::common::init_app(cx);
        cx.update(|cx| cx.set_reduce_motion(false));
        Self {
            state,
            _library: library,
            downloads,
            tv_cache,
            extra_dirs: Vec::new(),
            saved_env,
            _guard: guard,
        }
    }

    pub(crate) fn state(&self) -> &Path {
        self.state.path()
    }

    pub(crate) fn downloads(&self) -> &Path {
        self.downloads.path()
    }

    pub(crate) fn tv_cache(&self) -> &Path {
        self.tv_cache.path()
    }

    pub(crate) fn extra_library(&mut self) -> PathBuf {
        let dir = tempfile::Builder::new()
            .prefix("vistora-e2e-library-")
            .tempdir()
            .expect("extra library tempdir");
        let path = dir.path().to_path_buf();
        self.extra_dirs.push(dir);
        path
    }

    pub(crate) fn create_profile(&self, slug: &str, name: &str) {
        seed::create_profile(self.state(), slug, name);
    }

    pub(crate) fn select(&self, slug: &str) {
        seed::select_profile(self.state(), slug);
    }

    pub(crate) fn shell(&self) {
        self.create_profile("shell", "Shell Tester");
    }

    pub(crate) fn shell_recents(&self) {
        self.shell();
        seed::seed_shell_profile(self.state());
    }

    pub(crate) fn empty(&self) {
        self.create_profile("empty", "Empty Tester");
    }

    pub(crate) fn finished(&self) {
        self.create_profile("finished", "Finished Tester");
        seed::seed_finished_profile(self.state());
    }

    pub(crate) fn scroll(&self) {
        self.create_profile("scroll", "Scroll Tester");
        seed::seed_scroll_profile(self.state());
    }

    pub(crate) fn seeded(&mut self) -> PathBuf {
        let library = self.extra_library();
        self.create_profile("seeded", "Seeded Tester");
        seed::seed_seeded_profile(self.state(), &library);
        library
    }

    pub(crate) fn tv(&mut self) -> PathBuf {
        let library = self.extra_library();
        self.create_profile("tv", "TV Tester");
        seed::seed_tv_profile(self.state(), &library);
        library
    }

    pub(crate) fn movies_library(&mut self) -> PathBuf {
        let library = self.extra_library();
        seed::seed_movies_library(&library);
        library
    }

    pub(crate) fn movies(&mut self, slug: &str, name: &str) -> PathBuf {
        let library = self.movies_library();
        self.create_profile(slug, name);
        seed::seed_movies_profile(self.state(), slug, &library);
        library
    }

    pub(crate) fn movies_tmdb(&self) {
        self.create_profile("movies-tmdb", "Movies TMDB Tester");
        seed::seed_movies_tmdb_profile(self.state());
    }

    pub(crate) fn downloads_default(&self) -> PathBuf {
        seed::seed_downloads_profile(self.state(), self.downloads())
    }

    pub(crate) fn downloads_features(&self) -> seed::DownloadsFeaturesSeed {
        self.create_profile(
            seed::DOWNLOADS_FEATURES_PROFILE,
            "Downloads Features Tester",
        );
        seed::seed_downloads_features_profile(self.state(), self.downloads())
    }

    pub(crate) fn downloads_restore_always(&self) -> PathBuf {
        self.create_profile(seed::DOWNLOADS_RESTORE_PROFILE, "Downloads Restore Tester");
        seed::seed_downloads_restore_profile(
            self.state(),
            self.downloads(),
            seed::DownloadsRestoreSeed {
                profile: seed::DOWNLOADS_RESTORE_PROFILE,
                entry_id: seed::DOWNLOADS_RESTORE_ALWAYS_ID,
                policy: "seed",
                outcome_state: "completed",
            },
        )
    }

    pub(crate) fn downloads_restore_ask(&self) -> PathBuf {
        self.create_profile(
            seed::DOWNLOADS_RESTORE_ASK_PROFILE,
            "Downloads Restore Ask Tester",
        );
        seed::seed_downloads_restore_profile(
            self.state(),
            self.downloads(),
            seed::DownloadsRestoreSeed {
                profile: seed::DOWNLOADS_RESTORE_ASK_PROFILE,
                entry_id: seed::DOWNLOADS_RESTORE_ASK_ID,
                policy: "ask",
                outcome_state: "seeding",
            },
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for (key, value) in self.saved_env.drain(..) {
            restore_process_env(key, value.as_deref());
        }
        test_api::test_invalidate_tmdb_key_cache();
        test_api::test_reset_tmdb_disk_loads();
    }
}
