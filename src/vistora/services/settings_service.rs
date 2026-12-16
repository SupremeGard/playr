//! Persistent user settings (VISTORA-only state, never read by the CLI).
//!
//! One small JSON file next to the watch history
//! (`<state-home>/playr/vistora-settings.json`), written atomically via a
//! sibling temp file + rename, mirroring `watchlist_service::save`.
//!
//! Local profiles (issue #32, core slice): the persisted `profile`
//! field names the active local profile (`""` = default). The default
//! profile's settings stay at the canonical sibling path above — zero
//! migration for existing users — while a named profile (`alice`) keeps
//! *all* of its per-profile state (settings, watchlist, search recents,
//! and the shared watch history) under
//! `<state-home>/playr/profiles/alice/`. Boot order (see
//! [`load_for_boot`]): `$PLAYR_PROFILE` wins; else the canonical
//! settings file's `profile` selects the named profile's settings;
//! else the canonical file is the settings. There is no profile
//! switcher/avatar/PIN UI in this slice (follow-ups); profiles are
//! selected only via the env var or a hand-edited canonical `profile`
//! field. Moderation and VPN requirements are global/machine-level and
//! are deliberately not per-profile here (see `history.rs`). An
//! explicitly-set but invalid profile (env or canonical field) fails
//! the boot closed (issue #51): no profile state is loaded or written
//! rather than silently using the default profile; a symlinked
//! `profiles/<slug>` is likewise rejected before any read/write.
//!
//! Validation mirrors the CLI flags (`src/cli.rs`): `player` is a free-form
//! command (default `vlc`, may carry arguments such as `mpv --fs`),
//! `quality_cap` is a vertical-pixel cap in
//! [`Height::MIN`]..=[`Height::MAX`] (144..=4320), `subtitle_lang` is a
//! language code such as `en`/`pt-BR`, `library_dirs` are directories to
//! search, `ytdlp_bin` overrides the yt-dlp executable, and
//! The persisted `safe_filter` field is legacy and ignored (see its
//! doc): adult blocking is always on and is not a user setting.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::catalog_service::{
    filter_presets_from_json_value, filter_presets_to_json_value, sanitize_filter_presets,
    CatalogFilters, FilterPreset,
};
use super::error::{Result, ServiceError};
use super::playback_decision::PlaybackMode;
use super::{profile_scoped_path, save_json_to, ProfileContext};
use crate::history;
use crate::media::Height;

/// Settings file name, beside the history file.
const SETTINGS_FILE: &str = "vistora-settings.json";

/// User settings persisted by VISTORA.
// `PartialEq` only (no `Eq`): the issue #36 playback prefs are `f32`.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent persisted toggles (embedded mirror, legacy safe_filter, autoplay, muted, hash_duplicates)"
)]
pub struct UserSettings {
    /// Player command; may contain arguments, e.g. `mpv --fs`.
    pub player: String,
    /// Quality cap in vertical pixels (144..=4320), when set.
    pub quality_cap: Option<u32>,
    /// Preferred subtitle language code (`en`, `pt-BR`, …), when set.
    pub subtitle_lang: Option<String>,
    /// Directories searched for local media, in order.
    pub library_dirs: Vec<String>,
    /// yt-dlp executable override, when set (else the default lookup).
    pub ytdlp_bin: Option<String>,
    /// TMDB API key (user-supplied, free from themoviedb.org), when set.
    /// Stored in plaintext in this VISTORA-only settings file — anyone
    /// with access to this file can read it (on unix the file is written
    /// owner-only `0600`, see [`save`], which limits that to the owning
    /// user but does not encrypt it); env `TMDB_API_KEY` remains
    /// an alternative and a set value here wins over the environment.
    pub tmdb_api_key: Option<String>,
    /// Exact VPN interface name required for torrent playback
    /// (`--vpn-iface`), when set; blank means auto-detect
    /// (`tun*`/`wg*`/`tailscale0`). Desktop VPNs (NordVPN, Mullvad, …)
    /// usually need their adapter name here.
    pub vpn_iface: Option<String>,
    /// Three-state playback mode (authoritative; default
    /// [`PlaybackMode::IntegratedFallback`]: integrated player first,
    /// VLC only offered when the integrated player cannot play).
    ///
    /// Precedence: when both this and the legacy `embedded_player`
    /// mirror are set (UI/settings saves), `playback_mode` wins and
    /// `embedded_player` is derived from it (see
    /// [`normalized`](Self::normalized)).
    pub playback_mode: PlaybackMode,
    /// Legacy mirror of `playback_mode`, kept in sync as
    /// `playback_mode != PlaybackMode::AlwaysExternal` so older builds
    /// (and not-yet-migrated readers) see a sane boolean: `true` meant
    /// "play browser-embeddable streams inside VISTORA (WebView video)
    /// instead of always launching the external player". New code
    /// should read `playback_mode`; this field is kept only for
    /// transition/file compatibility and is rewritten on every save
    /// (and written back to JSON alongside `playback_mode`).
    pub embedded_player: bool,
    /// Legacy, ignored: blocking is always on.
    ///
    /// Kept only for file compatibility — old settings files that
    /// carry `"safe_filter": false` still load, and the key still
    /// round-trips, but nothing honors it as a user toggle any more:
    /// normal users cannot disable adult filtering (STRICT mode;
    /// only the machine admin can override, via the moderation env,
    /// for support use). New saves always write `true`.
    pub safe_filter: bool,
    /// Autoplay the next episode when integrated playback ends
    /// (issue #25), default `false`. List-verified only: the next
    /// episode must come from the verified TVMaze episode list for
    /// the series — never an invented `S/E+1` (the same verified-only
    /// rule CLI `--next` follows since issue #52).
    /// Applies to integrated (embedded) plays only: the GUI never
    /// learns when an external player finishes, so external plays
    /// cannot autoplay (accepted residual). A missing key in an older
    /// settings file loads as `false`.
    pub autoplay_next_episode: bool,
    /// Cancelable delay before an autoplay-next play starts (issue
    /// #67): the Up-Next card counts down from this many seconds;
    /// `0` restores the legacy immediate autoplay. Default `10`
    /// (see [`DEFAULT_AUTOPLAY_COUNTDOWN_SECS`]); clamped to
    /// `0..=30` by [`sanitize_autoplay_countdown_secs`]. A missing/
    /// wrong-typed key in an older file loads as the default.
    pub autoplay_countdown_secs: u32,
    /// Active local profile slug (issue #32), `""` for the default
    /// profile. A valid named slug (see
    /// `history::valid_profile_slug`) means this settings file is the
    /// named profile's own file under `profiles/<slug>/`; the default
    /// profile's file is the canonical sibling of `history.json` and
    /// carries `""`. In the canonical file the field doubles as the
    /// boot-time selector (see [`load_for_boot`]). Per-field JSON
    /// loading normalizes invalid values to `""` (never a path part),
    /// but the boot path reads the raw canonical field and rejects an
    /// explicitly invalid value instead of selecting the default
    /// profile (issue #51).
    pub profile: String,
    /// Preferred integrated-player playback speed (issue #36),
    /// `0.25..=4.0`, persisted on every speed-button cycle. Default
    /// `1.0`. A missing/wrong-typed key in an older file loads as
    /// `1.0`; finite out-of-range values clamp (see
    /// [`sanitize_playback_speed`]).
    pub playback_speed: f32,
    /// Preferred integrated-player volume `0.0..=1.0` (issue #36),
    /// persisted when a player session closes (and when a new play
    /// supersedes one). Default `1.0`.
    pub player_volume: f32,
    /// Preferred integrated-player muted flag (issue #36), persisted
    /// with `player_volume`. Default `false`.
    pub player_muted: bool,
    /// Preferred audio-track index (issue #55): `None` = auto/first
    /// track. The stored index is only a preference — it is applied
    /// at session start only when the bridge reports that many
    /// tracks (see `seeded_audio_track` in `app.rs`); when the engine
    /// reports no `audioTracks` (WebKitGTK may not expose them, count
    /// unknown/hidden) the preference simply does not apply and no
    /// track is invented. A huge index is retained harmlessly.
    /// Persisted immediately on an explicit audio-cycle change.
    /// Default `None`; a missing/wrong-typed key loads as `None`.
    pub audio_track: Option<usize>,
    /// Preferred subtitle size percent (issue #55), seeded at every
    /// session start and persisted on an explicit size change.
    /// Default `100`; finite values clamp to `50..=300` (the bridge's
    /// `::cue` range, see `sanitize_subtitle_size`).
    pub subtitle_size: u32,
    /// Preferred subtitle delay in seconds (issue #55), seeded at
    /// every session start and persisted on an explicit delay
    /// change. Default `0.0`; clamped to `-10.0..=10.0` and snapped
    /// to `0.5s` steps like the player UI (see
    /// `sanitize_subtitle_delay_secs`).
    pub subtitle_delay_secs: f64,
    /// The active (Explore/Library) catalog filter set (issue #61),
    /// persisted on every filter-bar change and restored at boot.
    /// The Search page's narrowing set stays session-only in the
    /// shell. A missing/wrong-typed key in an older file loads as the
    /// unconstrained default (see `CatalogFilters::from_json_value`).
    pub catalog_filters: CatalogFilters,
    /// Named filter presets (issue #61), most recently saved first,
    /// bounded by `catalog_service::MAX_FILTER_PRESETS`. A
    /// missing/wrong-typed key loads as empty; bad entries are skipped
    /// individually on load.
    pub filter_presets: Vec<FilterPreset>,
    /// Opt-in duplicate content hashing (issue #62): when `true`, the
    /// Library duplicates view may hash (SHA-256, background,
    /// cancellable, never during playback) the same-size files inside
    /// duplicate candidate groups to verify exact content duplicates.
    /// Default `false`; a missing/wrong-typed key in an older file
    /// loads as `false`. Hashes themselves are in-memory only for
    /// this slice and are never persisted here.
    pub hash_duplicates: bool,
    /// Artwork-cache size cap in MiB (issue #68): the automatic
    /// oldest-first sweep evicts down to this total (files younger
    /// than 24 h are still never evicted). Default
    /// [`DEFAULT_ARTWORK_CACHE_CAP_MIB`] (512, the former hardcoded
    /// cap); clamped to `16..=8192` by
    /// [`sanitize_artwork_cache_cap_mib`]. A missing/wrong-typed key
    /// in an older file loads as the default. Read at sweep time by
    /// `artwork_service` from the persisted file, so a changed value
    /// applies from the next process's first artwork-cache sweep.
    pub artwork_cache_cap_mib: u32,
}

/// Preferred playback speed: finite values clamp to `0.25..=4.0`
/// (the bridge's range); non-finite input is the `1.0` default.
#[must_use]
pub const fn sanitize_playback_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(0.25, 4.0)
    } else {
        1.0
    }
}

/// Preferred player volume: finite values clamp to `0.0..=1.0`;
/// non-finite input is the `1.0` default.
#[must_use]
pub const fn sanitize_player_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// Preferred subtitle size percent (issue #55): clamped to the
/// bridge's `::cue` range `50..=300`.
#[must_use]
pub const fn sanitize_subtitle_size(size: u32) -> u32 {
    if size < 50 {
        50
    } else if size > 300 {
        300
    } else {
        size
    }
}

/// Default autoplay-next countdown in seconds (issue #67).
pub const DEFAULT_AUTOPLAY_COUNTDOWN_SECS: u32 = 10;
/// Maximum autoplay-next countdown in seconds (issue #67).
pub const MAX_AUTOPLAY_COUNTDOWN_SECS: u32 = 30;

/// Autoplay-next countdown seconds (issue #67): clamped to
/// `0..=30` (`0` = immediate legacy autoplay, no Up-Next card).
#[must_use]
pub const fn sanitize_autoplay_countdown_secs(secs: u32) -> u32 {
    if secs > MAX_AUTOPLAY_COUNTDOWN_SECS {
        MAX_AUTOPLAY_COUNTDOWN_SECS
    } else {
        secs
    }
}

/// Default artwork-cache cap in MiB (issue #68): the former
/// hardcoded 512 MiB sweep cap.
pub const DEFAULT_ARTWORK_CACHE_CAP_MIB: u32 = 512;
/// Smallest accepted artwork-cache cap in MiB (issue #68).
pub const MIN_ARTWORK_CACHE_CAP_MIB: u32 = 16;
/// Largest accepted artwork-cache cap in MiB (issue #68).
pub const MAX_ARTWORK_CACHE_CAP_MIB: u32 = 8192;

/// Artwork-cache cap in MiB (issue #68): clamped to
/// `16..=8192` so a hand-edited settings file can neither starve
/// the cache to uselessness nor unbound it.
#[must_use]
pub const fn sanitize_artwork_cache_cap_mib(mib: u32) -> u32 {
    if mib < MIN_ARTWORK_CACHE_CAP_MIB {
        MIN_ARTWORK_CACHE_CAP_MIB
    } else if mib > MAX_ARTWORK_CACHE_CAP_MIB {
        MAX_ARTWORK_CACHE_CAP_MIB
    } else {
        mib
    }
}

/// Next autoplay countdown in the Settings cycle
/// `0 → 5 → 10 → 15 → 30 → 0`; off-cycle (or over-max, sanitized
/// first) values restart at `0` (immediate). Pure.
#[must_use]
pub const fn next_autoplay_countdown_secs(current: u32) -> u32 {
    match sanitize_autoplay_countdown_secs(current) {
        0 => 5,
        5 => 10,
        10 => 15,
        15 => 30,
        _ => 0,
    }
}

/// Preferred subtitle delay in seconds (issue #55): snapped to the
/// player UI's `0.5s` grid and clamped to `-10.0..=10.0`;
/// non-finite input is the `0.0` default.
#[must_use]
#[allow(
    clippy::float_cmp,
    reason = "normalizing -0.0 to the 0.0 default after snapping"
)]
pub fn sanitize_subtitle_delay_secs(secs: f64) -> f64 {
    if !secs.is_finite() {
        return 0.0;
    }
    let clamped = ((secs / 0.5).round() * 0.5).clamp(-10.0, 10.0);
    if clamped == 0.0 {
        0.0
    } else {
        clamped
    }
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            player: "vlc".to_string(),
            quality_cap: None,
            subtitle_lang: None,
            library_dirs: Vec::new(),
            ytdlp_bin: None,
            tmdb_api_key: None,
            vpn_iface: None,
            playback_mode: PlaybackMode::default(),
            embedded_player: true,
            safe_filter: true,
            autoplay_next_episode: false,
            autoplay_countdown_secs: DEFAULT_AUTOPLAY_COUNTDOWN_SECS,
            profile: String::new(),
            playback_speed: 1.0,
            player_volume: 1.0,
            player_muted: false,
            audio_track: None,
            subtitle_size: 100,
            subtitle_delay_secs: 0.0,
            catalog_filters: CatalogFilters::default(),
            filter_presets: Vec::new(),
            hash_duplicates: false,
            artwork_cache_cap_mib: DEFAULT_ARTWORK_CACHE_CAP_MIB,
        }
    }
}

/// The quality cap unchanged when it is a usable vertical-pixel cap.
///
/// `Height::new` alone only rejects `0` (see `media.rs`); the accepted
/// `--quality` range is [`Height::MIN`]..=[`Height::MAX`], so both checks
/// are applied here.
const fn valid_quality_cap(pixels: u32) -> Option<u32> {
    if Height::new(pixels).is_some() && pixels >= Height::MIN && pixels <= Height::MAX {
        Some(pixels)
    } else {
        None
    }
}

/// Trimmed `value`, or `None` when it is missing or blank after trimming.
fn normalized_optional(value: Option<&String>) -> Option<String> {
    value
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())
        .map(ToString::to_string)
}

impl UserSettings {
    /// This settings value with every string trimmed.
    ///
    /// `subtitle_lang`/`ytdlp_bin` that are blank after trimming become
    /// `None`; blank `library_dirs` entries are dropped (order and
    /// duplicates otherwise preserved). An empty `player` stays empty so
    /// [`validate`](Self::validate) can reject it rather than silently
    /// substituting the default.
    #[must_use]
    pub fn normalized(&self) -> Self {
        Self {
            player: self.player.trim().to_string(),
            quality_cap: self.quality_cap,
            subtitle_lang: normalized_optional(self.subtitle_lang.as_ref()),
            library_dirs: self
                .library_dirs
                .iter()
                .map(|dir| dir.trim())
                .filter(|dir| !dir.is_empty())
                .map(ToString::to_string)
                .collect(),
            ytdlp_bin: normalized_optional(self.ytdlp_bin.as_ref()),
            tmdb_api_key: normalized_optional(self.tmdb_api_key.as_ref()),
            vpn_iface: normalized_optional(self.vpn_iface.as_ref()),
            playback_mode: self.playback_mode,
            // `playback_mode` is authoritative: the legacy mirror is
            // always re-derived from it, never the other way round here.
            embedded_player: self.playback_mode != PlaybackMode::AlwaysExternal,
            safe_filter: self.safe_filter,
            autoplay_next_episode: self.autoplay_next_episode,
            autoplay_countdown_secs: sanitize_autoplay_countdown_secs(self.autoplay_countdown_secs),
            // An invalid slug normalizes to the default profile so a
            // hand-edited file can never smuggle a traversal into a
            // path join; `validate` still rejects the raw value.
            profile: history::parse_profile_value(Some(&self.profile)).unwrap_or_default(),
            playback_speed: sanitize_playback_speed(self.playback_speed),
            player_volume: sanitize_player_volume(self.player_volume),
            player_muted: self.player_muted,
            // Audio index retained as-is (issue #55): applicability is
            // decided against the session's reported tracks, never
            // invented here.
            audio_track: self.audio_track,
            subtitle_size: sanitize_subtitle_size(self.subtitle_size),
            subtitle_delay_secs: sanitize_subtitle_delay_secs(self.subtitle_delay_secs),
            // Issue #61: filter set/presets sanitize via the catalog
            // service (genre bounds, rating clamp, preset bounds).
            catalog_filters: self.catalog_filters.normalized(),
            filter_presets: sanitize_filter_presets(&self.filter_presets),
            hash_duplicates: self.hash_duplicates,
            artwork_cache_cap_mib: sanitize_artwork_cache_cap_mib(self.artwork_cache_cap_mib),
        }
    }

    /// Whether these settings are usable as-is.
    ///
    /// Only two things are hard errors: a `player` that is empty after
    /// trimming, and a `quality_cap` outside
    /// [`Height::MIN`]..=[`Height::MAX`]. Blank optional strings
    /// (`subtitle_lang`, `ytdlp_bin`) and blank `library_dirs` entries are
    /// accepted because [`normalized`](Self::normalized) treats them as
    /// absent; call `normalized` (or `save`, which does) to drop them.
    ///
    /// # Errors
    /// `ServiceError::Message` describing the first offending field.
    pub fn validate(&self) -> Result<()> {
        if self.player.trim().is_empty() {
            return Err(ServiceError::Message(
                "player must not be empty".to_string(),
            ));
        }
        if let Some(pixels) = self.quality_cap {
            if valid_quality_cap(pixels).is_none() {
                return Err(ServiceError::Message(format!(
                    "quality_cap must be within {}..={} vertical pixels (got {pixels})",
                    Height::MIN,
                    Height::MAX
                )));
            }
        }
        let profile = self.profile.trim();
        if !profile.is_empty() && !history::valid_profile_slug(profile) {
            return Err(ServiceError::Message(format!(
                "profile must be empty or a valid slug (lowercase letters, digits, dashes; got {:?})",
                self.profile
            )));
        }
        Ok(())
    }
}

/// The settings file for this process, next to the watch history.
///
/// Profile-aware through `history::default_history_path`: with
/// `$PLAYR_PROFILE` selecting a named profile this is that profile's
/// file under `profiles/<slug>/`; otherwise the exact canonical
/// default-profile sibling path.
#[must_use]
pub fn settings_path() -> PathBuf {
    profile_scoped_path(SETTINGS_FILE, history::env_profile().as_deref())
}

/// The canonical (default-profile) settings file, next to the canonical
/// history path and ignoring any profile selection: the file existing
/// default-profile installs have always used, and the boot-time profile
/// selector ([`load_for_boot`] reads its `profile` field first).
#[must_use]
pub fn canonical_settings_path() -> PathBuf {
    profile_scoped_path(SETTINGS_FILE, None)
}

/// The settings file for `profile`: the canonical path for the default
/// profile (`None`, empty, or invalid — never a traversal) and
/// `profiles/<slug>/vistora-settings.json` beside the canonical
/// settings file for a valid named profile.
#[must_use]
pub fn settings_path_for_profile(profile: Option<&str>) -> PathBuf {
    profile_scoped_path(SETTINGS_FILE, profile)
}

/// The active profile's settings, in boot order (issue #32), failing
/// closed on an invalid explicit profile (issue #51): a valid
/// `$PLAYR_PROFILE` wins; else the canonical settings file's `profile`
/// field selects a named profile whose settings are loaded instead;
/// else (no explicit profile anywhere) the canonical settings
/// themselves are the legitimate default profile.
///
/// # Errors
/// `ServiceError::Message` or `ServiceError::Containment` — and no
/// settings are loaded at all — when an
/// explicitly-set profile is invalid (non-blank `$PLAYR_PROFILE`, or a
/// non-blank/invalid/wrong-typed `profile` field in the canonical
/// file), or when the selected named profile's directory fails the
/// symlink-containment check (`history::check_profile_dir`). The
/// caller (the Vistora shell) surfaces the message and refuses to
/// load or write any profile state for that boot, rather than
/// silently falling back to the default profile and recording
/// history/watchlist/settings there. The tolerant core path helpers
/// (`history::default_history_path` & friends, used by the CLI) are
/// unchanged; fail-closed lives here, at the GUI boot layer.
///
/// When a named profile is selected, the returned settings carry that
/// slug in `profile` even if the profile's file was missing (fresh
/// defaults) or stale, so in-process saves stay in the profile's file.
/// The GUI calls this once at construction and derives its
/// `ProfileContext` from the returned `profile` (no env write,
/// issue #85 S9); sibling services (history/watchlist/recents)
/// resolve the same profile by threading that ctx.
pub fn load_for_boot() -> Result<UserSettings> {
    let canonical = canonical_settings_path();
    let profiles_root = canonical
        .parent()
        .map_or_else(|| PathBuf::from("profiles"), |dir| dir.join("profiles"));
    let raw_env =
        std::env::var_os(history::PROFILE_ENV).map(|value| value.to_string_lossy().into_owned());
    load_for_boot_from(&canonical, raw_env.as_deref(), &profiles_root, &|slug| {
        settings_path_for_profile(Some(slug))
    })
}

/// The canonical file's raw `profile` field, strictly (issue #51):
/// `Ok(None)` when the file is missing/corrupt/non-object (no explicit
/// selection discernible — the corrupt-file quarantine/default rules
/// in [`load_from`] still apply to the default load), missing, `null`,
/// or blank; `Ok(Some(slug))` for a valid slug;
/// `Err(ServiceError::Message(..))` for any other
/// present value (invalid slug string or wrong-typed field).
fn raw_canonical_profile(canonical: &Path) -> Result<Option<String>> {
    let Ok(text) = fs::read_to_string(canonical) else {
        return Ok(None);
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Ok(None);
    };
    let Some(object) = value.as_object() else {
        return Ok(None);
    };
    match object.get("profile") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) => history::resolve_profile_strict(Some(raw)).map_err(|bad| {
            ServiceError::Message(format!(
                "invalid profile {bad:?} in {} (expected a lowercase slug or \"\")",
                canonical.display()
            ))
        }),
        Some(other) => Err(ServiceError::Message(format!(
            "invalid profile value {other} in {} (expected a lowercase slug or \"\")",
            canonical.display()
        ))),
    }
}

/// [`load_for_boot`] over explicit paths (the boot seam the tests drive
/// against a tempdir): `env_raw` is the raw `$PLAYR_PROFILE` value,
/// `profiles_root` is the containment root for the selected slug, and
/// `profile_path` maps a slug to its settings file. Precedence: valid
/// env slug > canonical file's `profile` > canonical file as-is.
/// An explicitly-set but invalid env or canonical `profile`, or a
/// symlinked/escaping `profiles/<slug>`, is `Err` (fail closed).
fn load_for_boot_from(
    canonical: &Path,
    env_raw: Option<&str>,
    profiles_root: &Path,
    profile_path: &dyn Fn(&str) -> PathBuf,
) -> Result<UserSettings> {
    if let Some(slug) = history::resolve_profile_strict(env_raw).map_err(|bad| {
        ServiceError::Message(format!(
            "invalid profile {bad:?} in ${} (expected a valid slug); refusing to load the default profile",
            history::PROFILE_ENV
        ))
    })? {
        history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
        let mut settings = load_from(&profile_path(&slug));
        settings.profile = slug;
        return Ok(settings);
    }
    match raw_canonical_profile(canonical)? {
        Some(slug) => {
            history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
            let mut settings = load_from(&profile_path(&slug));
            settings.profile = slug;
            Ok(settings)
        }
        None => Ok(load_from(canonical)),
    }
}

/// Load the settings for `ctx`'s profile; a missing/corrupt file
/// loads as the default.
///
/// The file is `ctx.path(SETTINGS_FILE)` — the boot-resolved profile
/// (see [`load_for_boot`], the boot resolution point) selects it, so
/// no process-env profile is re-read mid-session. Containment is
/// still validated: a symlinked `profiles/<slug>` (or an escaping
/// path) yields the default rather than following the link.
///
/// Per-field fallbacks apply (see [`from_json_value`]), so the result
/// always passes [`UserSettings::validate`]. A file that exists but is
/// unparseable (invalid UTF-8/JSON or a non-object top level) is
/// quarantined once via `history::quarantine_corrupt` before the
/// default is returned, so the next [`save`] cannot destroy the only
/// copy; a missing or otherwise unreadable file quarantines nothing.
#[must_use]
pub fn load(ctx: &ProfileContext) -> UserSettings {
    let path = ctx.path(SETTINGS_FILE);
    if history::validate_profile_containment(&path).is_err() {
        return UserSettings::default();
    }
    load_from(&path)
}

/// Load the settings at `path`; see [`load`] for the fallback rules.
fn load_from(path: &Path) -> UserSettings {
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) if value.is_object() => from_json_value(&value),
            Ok(_) | Err(_) => {
                history::quarantine_corrupt(path);
                UserSettings::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            history::quarantine_corrupt(path);
            UserSettings::default()
        }
        Err(_) => UserSettings::default(),
    }
}

/// Persist `settings` for `ctx`'s profile atomically (sibling temp
/// file + rename).
///
/// The normalized form is validated before anything touches disk and is
/// what gets written. On a successful persist the metadata service's
/// cached TMDB key is invalidated, so the next TMDB call re-reads this
/// file; a failed save touches neither the file nor the cache.
///
/// This file holds the TMDB key in plaintext (by design — see
/// [`UserSettings::tmdb_api_key`]), so on unix the unique temp file is
/// created owner-only (`0600` at creation, before any content is
/// written — issue #51, via `crate::util::atomic_write_unique`) and
/// the rename carries that mode onto the destination: a pre-existing
/// settings file with looser permissions is tightened on the next
/// successful save. On non-unix targets the permission tightening is
/// a no-op.
///
/// # Errors
/// `ServiceError::InvalidProfile` when `settings.profile` does not
/// match `ctx`'s slug (a mismatched save would write one profile's
/// settings into another profile's file, or the default profile's
/// file), `ServiceError::Message` when validation fails, or
/// `ServiceError::Containment` / `ServiceError::Io` /
/// `ServiceError::Json` when the file cannot be written.
pub fn save(ctx: &ProfileContext, settings: &UserSettings) -> Result<()> {
    if crate::history::parse_profile_value(Some(&settings.profile)).as_deref() != ctx.slug() {
        return Err(ServiceError::InvalidProfile {
            env: history::PROFILE_ENV,
        });
    }
    save_to(&ctx.path(SETTINGS_FILE), settings)?;
    // The file changed: drop the metadata service's cached resolved
    // TMDB key so its next call re-reads settings (and the env vars).
    // Invalidation happens only here, after `save_to`'s rename has
    // succeeded — a failed save leaves the cached key untouched.
    super::metadata_service::invalidate_api_key_cache();
    Ok(())
}

/// Write `settings` to `path` atomically (sibling temp file + rename);
/// the seam [`save`] delegates to with `ctx.path(SETTINGS_FILE)`, split
/// out so the write — in particular its unix `0600` permissions — is
/// testable against a tempdir without touching the process-global path.
///
/// The mode is set on the temp file *before* the rename, so it carries
/// onto `path`; tightening an existing loose destination is a side
/// effect of the rename replacing it. See [`save`] for the rationale.
///
/// # Errors
/// `ServiceError::Message` when validation fails,
/// `ServiceError::Containment` when profile containment refuses the
/// path, or `ServiceError::Io` / `ServiceError::Json` when the file
/// cannot be written.
fn save_to(path: &Path, settings: &UserSettings) -> Result<()> {
    let normalized = settings.normalized();
    // Validate before containment (unlike other stores); preserve.
    normalized.validate()?;
    save_json_to(
        path,
        &to_json_value(&normalized),
        crate::util::FileMode::OwnerOnly,
    )
}

/// `settings` as a JSON object (the normalized form), for persistence/tests.
///
/// Keys are `player`, `quality_cap`, `subtitle_lang`, `library_dirs`,
/// `ytdlp_bin`, `tmdb_api_key`, `vpn_iface`, `playback_mode`,
/// `embedded_player`, `safe_filter`, `autoplay_next_episode`,
/// `catalog_filters`, `filter_presets` (issue #61),
/// `hash_duplicates` (issue #62) and `artwork_cache_cap_mib`
/// (issue #68); unset options serialize as `null`.
///
/// Both `playback_mode` (via [`PlaybackMode::as_str`]) and the legacy
/// `embedded_player` mirror (`playback_mode != AlwaysExternal`, via
/// the normalized form) are written, so older builds reading the file
/// behave sanely.
#[must_use]
pub fn to_json_value(settings: &UserSettings) -> Value {
    let settings = settings.normalized();
    json!({
        "player": settings.player,
        "quality_cap": settings.quality_cap,
        "subtitle_lang": settings.subtitle_lang,
        "library_dirs": settings.library_dirs,
        "ytdlp_bin": settings.ytdlp_bin,
        "tmdb_api_key": settings.tmdb_api_key,
        "vpn_iface": settings.vpn_iface,
        "playback_mode": settings.playback_mode.as_str(),
        "embedded_player": settings.embedded_player,
        "safe_filter": settings.safe_filter,
        "autoplay_next_episode": settings.autoplay_next_episode,
        "autoplay_countdown_secs": settings.autoplay_countdown_secs,
        "profile": settings.profile,
        "playback_speed": settings.playback_speed,
        "player_volume": settings.player_volume,
        "player_muted": settings.player_muted,
        "audio_track": settings.audio_track,
        "subtitle_size": settings.subtitle_size,
        "subtitle_delay_secs": settings.subtitle_delay_secs,
        "catalog_filters": settings.catalog_filters.to_json_value(),
        "filter_presets": filter_presets_to_json_value(&settings.filter_presets),
        "hash_duplicates": settings.hash_duplicates,
        "artwork_cache_cap_mib": settings.artwork_cache_cap_mib,
    })
}

/// Settings from a JSON value; never panics and always returns a valid,
/// normalized value.
///
/// Fallbacks, per field: a non-object value, a missing field, a field of
/// the wrong type, or a blank `player` string yield that field's default
/// (`vlc`/`None`/empty); an out-of-range `quality_cap` (or a non-integer,
/// negative, or oversized one) yields `None`; blank `subtitle_lang`/
/// `ytdlp_bin` strings yield `None`; non-string or blank `library_dirs`
/// entries are skipped individually. Unknown fields are ignored.
///
/// `playback_mode` migration: a present, parseable `playback_mode`
/// string wins. Otherwise the legacy `embedded_player` boolean is
/// migrated (`true` → [`PlaybackMode::IntegratedFallback`], `false` →
/// [`PlaybackMode::AlwaysExternal`]); with neither (or an unparseable
/// `playback_mode` and no legacy key) the default
/// (`IntegratedFallback`) applies. The returned `embedded_player` is
/// always derived from the resolved mode.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "speed/volume prefs are f32 by design; the f64 JSON number is clamped right after"
)]
#[allow(
    clippy::too_many_lines,
    reason = "one field-migration line per settings key; splitting would scatter the per-field fallbacks"
)]
pub fn from_json_value(value: &Value) -> UserSettings {
    let Some(object) = value.as_object() else {
        return UserSettings::default();
    };
    let string = |key: &str| object.get(key).and_then(Value::as_str);
    // Playback mode: parseable `playback_mode` wins; else migrate the
    // legacy `embedded_player` boolean; else the default.
    let legacy_embedded = object.get("embedded_player").and_then(Value::as_bool);
    let playback_mode = string("playback_mode")
        .and_then(PlaybackMode::parse)
        .unwrap_or_else(|| match legacy_embedded {
            Some(true) => PlaybackMode::IntegratedFallback,
            Some(false) => PlaybackMode::AlwaysExternal,
            None => PlaybackMode::default(),
        });
    let optional = |key: &str| {
        string(key)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(ToString::to_string)
    };
    UserSettings {
        player: string("player")
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map_or_else(|| UserSettings::default().player, ToString::to_string),
        quality_cap: object
            .get("quality_cap")
            .and_then(Value::as_u64)
            .and_then(|pixels| u32::try_from(pixels).ok())
            .and_then(valid_quality_cap),
        subtitle_lang: optional("subtitle_lang"),
        library_dirs: object
            .get("library_dirs")
            .and_then(Value::as_array)
            .map_or_default(|rows| {
                rows.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|dir| !dir.is_empty())
                    .map(ToString::to_string)
                    .collect()
            }),
        ytdlp_bin: optional("ytdlp_bin"),
        tmdb_api_key: optional("tmdb_api_key"),
        vpn_iface: optional("vpn_iface"),
        playback_mode,
        // Legacy mirror, always derived from the authoritative mode.
        embedded_player: playback_mode != PlaybackMode::AlwaysExternal,
        safe_filter: object
            .get("safe_filter")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        // Issue #25: missing/wrong-typed key defaults off (safe).
        autoplay_next_episode: object
            .get("autoplay_next_episode")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // Issue #67: missing/wrong-typed key defaults to 10s; finite
        // values clamp to 0..=30 (0 = immediate legacy autoplay).
        autoplay_countdown_secs: object
            .get("autoplay_countdown_secs")
            .and_then(Value::as_u64)
            .and_then(|secs| u32::try_from(secs).ok())
            .map_or(
                DEFAULT_AUTOPLAY_COUNTDOWN_SECS,
                sanitize_autoplay_countdown_secs,
            ),
        // Issue #32: missing/wrong-typed/blank/invalid slug -> default
        // profile (""); older files without the key are unaffected.
        profile: history::parse_profile_value(string("profile")).unwrap_or_default(),
        // Issue #36: missing/wrong-typed keys -> defaults (1.0/1.0/false);
        // finite out-of-range numbers clamp via the sanitizers.
        playback_speed: object
            .get("playback_speed")
            .and_then(Value::as_f64)
            .map_or(1.0, |speed| sanitize_playback_speed(speed as f32)),
        player_volume: object
            .get("player_volume")
            .and_then(Value::as_f64)
            .map_or(1.0, |volume| sanitize_player_volume(volume as f32)),
        player_muted: object
            .get("player_muted")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // Issue #55: missing/wrong-typed keys -> defaults
        // (None/100/0.0); out-of-range finite numbers sanitize.
        audio_track: object
            .get("audio_track")
            .and_then(Value::as_u64)
            .and_then(|index| usize::try_from(index).ok()),
        subtitle_size: object
            .get("subtitle_size")
            .and_then(Value::as_u64)
            .and_then(|size| u32::try_from(size).ok())
            .map_or(100, sanitize_subtitle_size),
        subtitle_delay_secs: object
            .get("subtitle_delay_secs")
            .and_then(Value::as_f64)
            .map_or(0.0, sanitize_subtitle_delay_secs),
        // Issue #61: missing/wrong-typed keys -> defaults (unconstrained
        // filter set, no presets); the catalog service sanitizes.
        catalog_filters: object
            .get("catalog_filters")
            .map_or_else(CatalogFilters::default, CatalogFilters::from_json_value),
        filter_presets: object
            .get("filter_presets")
            .map_or_else(Vec::new, filter_presets_from_json_value),
        // Issue #62: missing/wrong-typed key defaults off (opt-in).
        hash_duplicates: object
            .get("hash_duplicates")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // Issue #68: missing/wrong-typed key -> the former hardcoded
        // 512 MiB default; finite values clamp to 16..=8192.
        artwork_cache_cap_mib: object
            .get("artwork_cache_cap_mib")
            .and_then(Value::as_u64)
            .and_then(|mib| u32::try_from(mib).ok())
            .map_or(
                DEFAULT_ARTWORK_CACHE_CAP_MIB,
                sanitize_artwork_cache_cap_mib,
            ),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::super::{corrupt_backups, StateHomeGuard};
    use super::*;

    fn populated() -> UserSettings {
        UserSettings {
            profile: String::new(),
            player: "mpv --fs".to_string(),
            quality_cap: Some(720),
            subtitle_lang: Some("pt-BR".to_string()),
            library_dirs: vec!["/films".to_string(), "/shows".to_string()],
            ytdlp_bin: Some("/opt/yt-dlp".to_string()),
            tmdb_api_key: None,
            vpn_iface: None,
            playback_mode: PlaybackMode::IntegratedOnly,
            embedded_player: true,
            safe_filter: false,
            autoplay_next_episode: true,
            autoplay_countdown_secs: 5,
            playback_speed: 1.25,
            player_volume: 0.75,
            player_muted: true,
            audio_track: Some(1),
            subtitle_size: 125,
            subtitle_delay_secs: 2.5,
            catalog_filters: CatalogFilters::default(),
            filter_presets: Vec::new(),
            hash_duplicates: true,
            artwork_cache_cap_mib: 1024,
        }
    }

    #[test]
    fn artwork_cache_cap_defaults_clamps_and_roundtrips() {
        // Issue #68: default is the former hardcoded 512 MiB; older
        // files without the key load it; values clamp to 16..=8192.
        assert_eq!(UserSettings::default().artwork_cache_cap_mib, 512);
        assert_eq!(from_json_value(&json!({})).artwork_cache_cap_mib, 512);
        assert_eq!(
            from_json_value(&json!({ "artwork_cache_cap_mib": "lots" })).artwork_cache_cap_mib,
            512
        );
        for (input, expected) in [
            (0_u32, 16_u32),
            (15, 16),
            (16, 16),
            (512, 512),
            (8192, 8192),
            (8193, 8192),
            (999_999, 8192),
        ] {
            assert_eq!(
                sanitize_artwork_cache_cap_mib(input),
                expected,
                "input {input}"
            );
            assert_eq!(
                from_json_value(&json!({ "artwork_cache_cap_mib": input })).artwork_cache_cap_mib,
                expected,
                "input {input}"
            );
        }
        // Negative / fractional / oversized JSON numbers -> default.
        for input in [json!(-5), json!(1.5), json!(5_000_000_000_u64)] {
            assert_eq!(
                from_json_value(&json!({ "artwork_cache_cap_mib": input })).artwork_cache_cap_mib,
                512,
                "input {input}"
            );
        }
        // Explicit values round-trip (populated carries 1024); the
        // normalized form clamps in-memory garbage too.
        assert_eq!(to_json_value(&populated())["artwork_cache_cap_mib"], 1024);
        assert_eq!(from_json_value(&to_json_value(&populated())), populated());
        let garbage = UserSettings {
            artwork_cache_cap_mib: 0,
            ..UserSettings::default()
        };
        assert_eq!(garbage.normalized().artwork_cache_cap_mib, 16);
    }

    #[test]
    fn defaults_are_vlc_with_everything_unset() {
        let settings = UserSettings::default();
        assert_eq!(settings.player, "vlc");
        assert_eq!(settings.quality_cap, None);
        assert_eq!(settings.subtitle_lang, None);
        assert_eq!(settings.library_dirs.len(), 0);
        assert_eq!(settings.ytdlp_bin, None);
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn roundtrips_through_json() {
        let settings = populated();
        assert_eq!(from_json_value(&to_json_value(&settings)), settings);
        assert_eq!(
            from_json_value(&to_json_value(&UserSettings::default())),
            UserSettings::default()
        );
    }

    #[test]
    fn serializes_unset_options_as_null() {
        let value = to_json_value(&UserSettings::default());
        assert_eq!(value["player"], "vlc");
        assert!(value["quality_cap"].is_null());
        assert!(value["subtitle_lang"].is_null());
        assert_eq!(value["library_dirs"], json!([]));
        assert!(value["ytdlp_bin"].is_null());
    }

    #[test]
    fn corrupt_and_non_object_values_load_as_default() {
        for value in [Value::Null, json!([]), json!("nope"), json!(42)] {
            assert_eq!(from_json_value(&value), UserSettings::default());
        }
    }

    #[test]
    fn missing_and_wrong_typed_fields_fall_back_per_field() {
        // Missing fields take their defaults.
        let settings = from_json_value(&json!({ "player": "mpv --fs" }));
        assert_eq!(settings.player, "mpv --fs");
        assert_eq!(settings.quality_cap, None);
        assert_eq!(settings.subtitle_lang, None);
        assert_eq!(settings.library_dirs.len(), 0);
        assert_eq!(settings.ytdlp_bin, None);

        // Every field wrong-typed -> wholesale default; unknown ignored.
        let settings = from_json_value(&json!({
            "player": 42,
            "quality_cap": "720",
            "subtitle_lang": 123,
            "library_dirs": "/films",
            "ytdlp_bin": true,
            "unknown": [1, 2, 3],
        }));
        assert_eq!(settings, UserSettings::default());

        // A wrong-typed field does not poison its neighbours.
        let settings = from_json_value(&json!({
            "player": "mpv",
            "quality_cap": "720",
            "subtitle_lang": "en",
        }));
        assert_eq!(settings.player, "mpv");
        assert_eq!(settings.quality_cap, None);
        assert_eq!(settings.subtitle_lang.as_deref(), Some("en"));

        // Blank player -> default; blank optionals -> None.
        let settings = from_json_value(&json!({
            "player": "   ",
            "subtitle_lang": "  ",
            "ytdlp_bin": "",
        }));
        assert_eq!(settings, UserSettings::default());
    }

    #[test]
    fn quality_cap_is_bounded_from_json() {
        for (input, expected) in [
            (0_i64, None),
            (143, None),
            (144, Some(144_u32)),
            (720, Some(720_u32)),
            (4320, Some(4320_u32)),
            (4321, None),
            (-720, None),
        ] {
            let settings = from_json_value(&json!({ "quality_cap": input }));
            assert_eq!(
                settings.quality_cap, expected,
                "quality_cap {input} should load as {expected:?}"
            );
        }
        // Non-integer / oversized numbers are also out.
        for input in [json!(720.5), json!(5_000_000_000_u64)] {
            let settings = from_json_value(&json!({ "quality_cap": input }));
            assert_eq!(settings.quality_cap, None);
        }
    }

    #[test]
    fn quality_cap_is_bounded_by_validate() {
        for pixels in [144, 720, 4320] {
            let settings = UserSettings {
                quality_cap: Some(pixels),
                ..UserSettings::default()
            };
            assert!(settings.validate().is_ok(), "{pixels} should validate");
        }
        for pixels in [0, 143, 4321, u32::MAX] {
            let settings = UserSettings {
                quality_cap: Some(pixels),
                ..UserSettings::default()
            };
            assert!(settings.validate().is_err(), "{pixels} should not validate");
        }
    }

    #[test]
    fn safe_filter_defaults_on_and_roundtrips() {
        // Legacy/ignored field: the JSON round-trip (old files load,
        // the key survives) is all that is still guaranteed — it no
        // longer acts as a user toggle.
        assert!(UserSettings::default().safe_filter);
        assert_eq!(to_json_value(&UserSettings::default())["safe_filter"], true);
        // `populated` carries `safe_filter: false`; it must survive JSON.
        assert!(!populated().safe_filter);
        assert_eq!(from_json_value(&to_json_value(&populated())), populated());
        // Explicit values load as given; missing/wrong-typed default on.
        assert!(from_json_value(&json!({ "safe_filter": true })).safe_filter);
        assert!(!from_json_value(&json!({ "safe_filter": false })).safe_filter);
        assert!(from_json_value(&json!({})).safe_filter);
        assert!(from_json_value(&json!({ "safe_filter": "no" })).safe_filter);
        // Normalized form preserves the flag untouched.
        let off = UserSettings {
            safe_filter: false,
            ..UserSettings::default()
        };
        assert!(!off.normalized().safe_filter);
    }

    #[test]
    fn autoplay_next_episode_defaults_off_and_roundtrips() {
        // Safe default off, including for pre-existing settings files
        // that carry no `autoplay_next_episode` key at all.
        assert!(!UserSettings::default().autoplay_next_episode);
        assert_eq!(
            to_json_value(&UserSettings::default())["autoplay_next_episode"],
            false
        );
        assert!(!from_json_value(&json!({})).autoplay_next_episode);
        assert!(!from_json_value(&json!({ "player": "mpv" })).autoplay_next_episode);
        // Wrong-typed values fall back to the safe default off.
        assert!(!from_json_value(&json!({ "autoplay_next_episode": "yes" })).autoplay_next_episode);
        assert!(!from_json_value(&json!({ "autoplay_next_episode": 1 })).autoplay_next_episode);
        // Explicit values load as given and survive a round-trip.
        assert!(from_json_value(&json!({ "autoplay_next_episode": true })).autoplay_next_episode);
        assert!(!from_json_value(&json!({ "autoplay_next_episode": false })).autoplay_next_episode);
        let on = UserSettings {
            autoplay_next_episode: true,
            ..UserSettings::default()
        };
        assert_eq!(from_json_value(&to_json_value(&on)), on);
        assert!(on.normalized().autoplay_next_episode);
    }

    #[test]
    fn autoplay_countdown_defaults_clamps_roundtrips_and_cycles() {
        // Issue #67: default ON with 10s for legacy files; 0 = immediate.
        assert_eq!(
            UserSettings::default().autoplay_countdown_secs,
            DEFAULT_AUTOPLAY_COUNTDOWN_SECS
        );
        assert_eq!(DEFAULT_AUTOPLAY_COUNTDOWN_SECS, 10);
        assert_eq!(MAX_AUTOPLAY_COUNTDOWN_SECS, 30);
        assert_eq!(from_json_value(&json!({})).autoplay_countdown_secs, 10);
        assert_eq!(
            from_json_value(&json!({ "autoplay_countdown_secs": "soon" })).autoplay_countdown_secs,
            10
        );
        for (input, expected) in [(0_u32, 0_u32), (5, 5), (30, 30), (31, 30), (999, 30)] {
            assert_eq!(
                from_json_value(&json!({ "autoplay_countdown_secs": input }))
                    .autoplay_countdown_secs,
                expected,
                "input {input}"
            );
            assert_eq!(sanitize_autoplay_countdown_secs(input), expected);
        }
        let custom = UserSettings {
            autoplay_countdown_secs: 5,
            ..UserSettings::default()
        };
        assert_eq!(to_json_value(&custom)["autoplay_countdown_secs"], 5);
        assert_eq!(from_json_value(&to_json_value(&custom)), custom);
        // Settings cycle: 0 (immediate) → 5 → 10 → 15 → 30 → 0;
        // off-cycle values restart at 0 via the sanitized match.
        assert_eq!(next_autoplay_countdown_secs(0), 5);
        assert_eq!(next_autoplay_countdown_secs(5), 10);
        assert_eq!(next_autoplay_countdown_secs(10), 15);
        assert_eq!(next_autoplay_countdown_secs(15), 30);
        assert_eq!(next_autoplay_countdown_secs(30), 0);
        assert_eq!(next_autoplay_countdown_secs(7), 0);
        assert_eq!(next_autoplay_countdown_secs(999), 0);
    }

    #[test]
    fn playback_prefs_default_roundtrip_and_sanitize() {
        // Issue #36 additive keys: old files without them load defaults.
        let defaults = UserSettings::default();
        assert_eq!(defaults.playback_speed, 1.0);
        assert_eq!(defaults.player_volume, 1.0);
        assert!(!defaults.player_muted);
        let loaded = from_json_value(&json!({ "player": "mpv" }));
        assert_eq!(loaded.playback_speed, 1.0);
        assert_eq!(loaded.player_volume, 1.0);
        assert!(!loaded.player_muted);
        // Explicit values round-trip.
        let custom = UserSettings {
            playback_speed: 1.5,
            player_volume: 0.4,
            player_muted: true,
            ..UserSettings::default()
        };
        assert_eq!(from_json_value(&to_json_value(&custom)), custom);
        let value = to_json_value(&custom);
        assert_eq!(value["playback_speed"], 1.5);
        assert_eq!(value["player_volume"], f64::from(0.4_f32));
        assert_eq!(value["player_muted"], true);
        // Out-of-range finite values clamp; wrong-typed -> defaults.
        let clamped = from_json_value(&json!({
            "playback_speed": 99.0, "player_volume": -2.0, "player_muted": "yes",
        }));
        assert_eq!(clamped.playback_speed, 4.0);
        assert_eq!(clamped.player_volume, 0.0);
        assert!(!clamped.player_muted);
        let clamped_low = from_json_value(&json!({
            "playback_speed": 0.01, "player_volume": 7.0,
        }));
        assert_eq!(clamped_low.playback_speed, 0.25);
        assert_eq!(clamped_low.player_volume, 1.0);
        // Normalized form sanitizes in-memory garbage too.
        let garbage = UserSettings {
            playback_speed: f32::NAN,
            player_volume: f32::INFINITY,
            ..UserSettings::default()
        };
        let normalized = garbage.normalized();
        assert_eq!(normalized.playback_speed, 1.0);
        assert_eq!(normalized.player_volume, 1.0);
    }

    #[test]
    fn issue55_new_playback_fields_default_roundtrip_and_sanitize() {
        // Defaults + legacy files without the keys.
        let defaults = UserSettings::default();
        assert_eq!(defaults.audio_track, None);
        assert_eq!(defaults.subtitle_size, 100);
        assert_eq!(defaults.subtitle_delay_secs, 0.0);
        let legacy = from_json_value(&json!({ "player": "mpv" }));
        assert_eq!(legacy.audio_track, None);
        assert_eq!(legacy.subtitle_size, 100);
        assert_eq!(legacy.subtitle_delay_secs, 0.0);

        // Explicit values round-trip; huge audio index retained as a
        // harmless preference (applied only if that index exists).
        let custom = UserSettings {
            audio_track: Some(9999),
            subtitle_size: 150,
            subtitle_delay_secs: -1.5,
            autoplay_next_episode: true,
            ..UserSettings::default()
        };
        assert_eq!(from_json_value(&to_json_value(&custom)), custom);
        let value = to_json_value(&custom);
        assert_eq!(value["audio_track"], 9999);
        assert_eq!(value["subtitle_size"], 150);
        assert_eq!(value["subtitle_delay_secs"], -1.5);
        assert_eq!(
            to_json_value(&UserSettings::default())["audio_track"],
            Value::Null
        );

        // Size clamps into 50..=300 (0 -> 50, oversized -> 300);
        // wrong-typed/negative fall back to the 100 default.
        for (input, expected) in [
            (json!(0), 50_u32),
            (json!(10), 50),
            (json!(50), 50),
            (json!(300), 300),
            (json!(999), 300),
            (json!(-5), 100),
            (json!("150"), 100),
            (json!(150.5), 100),
        ] {
            let settings = from_json_value(&json!({ "subtitle_size": input }));
            assert_eq!(
                settings.subtitle_size, expected,
                "subtitle_size {input} -> {expected}"
            );
        }

        // Delay clamps to -10..=10 and snaps to 0.5 steps;
        // wrong-typed -> 0.0.
        for (input, expected) in [
            (json!(99.0), 10.0),
            (json!(-99.0), -10.0),
            (json!(0.24), 0.0),
            (json!(0.26), 0.5),
            (json!(-0.26), -0.5),
            (json!(1e308), 10.0),
            (json!("1.0"), 0.0),
        ] {
            let settings = from_json_value(&json!({ "subtitle_delay_secs": input }));
            assert_eq!(
                settings.subtitle_delay_secs, expected,
                "subtitle_delay_secs {input} -> {expected}"
            );
        }

        // Audio track: wrong-typed/negative/non-integer -> None (auto).
        for input in [json!(-1), json!("1"), json!(1.5), json!(true)] {
            let settings = from_json_value(&json!({ "audio_track": input }));
            assert_eq!(settings.audio_track, None, "audio_track {input}");
        }
        assert_eq!(
            from_json_value(&json!({ "audio_track": 2 })).audio_track,
            Some(2)
        );
        assert_eq!(
            from_json_value(&json!({ "audio_track": null })).audio_track,
            None
        );

        // Normalized form sanitizes in-memory garbage too.
        let garbage = UserSettings {
            subtitle_size: 0,
            subtitle_delay_secs: f64::NAN,
            ..UserSettings::default()
        };
        let normalized = garbage.normalized();
        assert_eq!(normalized.subtitle_size, 50);
        assert_eq!(normalized.subtitle_delay_secs, 0.0);
        let infinite = UserSettings {
            subtitle_size: 10_000,
            subtitle_delay_secs: f64::INFINITY,
            ..UserSettings::default()
        };
        let normalized = infinite.normalized();
        assert_eq!(normalized.subtitle_size, 300);
        assert_eq!(normalized.subtitle_delay_secs, 0.0);
        // Sanitizer free functions agree.
        assert_eq!(sanitize_subtitle_size(0), 50);
        assert_eq!(sanitize_subtitle_size(999), 300);
        assert_eq!(sanitize_subtitle_delay_secs(f64::NAN), 0.0);
        assert_eq!(sanitize_subtitle_delay_secs(0.26), 0.5);
        assert_eq!(sanitize_subtitle_delay_secs(-99.0), -10.0);
    }

    #[test]
    fn issue55_two_profiles_keep_independent_new_values_via_save_to() {
        // Persist-on-change seam: values assigned as the player
        // handlers assign them, written via save_to into separate
        // temp profile homes, load back independently.
        let dir = tempfile::tempdir().expect("tempdir");
        let alice_path = dir
            .path()
            .join("profiles")
            .join("alice")
            .join("vistora-settings.json");
        let bob_path = dir
            .path()
            .join("profiles")
            .join("bob")
            .join("vistora-settings.json");
        let alice = UserSettings {
            profile: "alice".to_string(),
            audio_track: Some(1),
            subtitle_size: 125,
            subtitle_delay_secs: 2.0,
            autoplay_next_episode: true,
            ..UserSettings::default()
        };
        let bob = UserSettings {
            profile: "bob".to_string(),
            audio_track: Some(3),
            subtitle_size: 75,
            subtitle_delay_secs: -3.5,
            autoplay_next_episode: false,
            ..UserSettings::default()
        };
        save_to(&alice_path, &alice).expect("save alice");
        save_to(&bob_path, &bob).expect("save bob");
        let loaded_alice = load_from(&alice_path);
        let loaded_bob = load_from(&bob_path);
        assert_eq!(loaded_alice, alice.normalized());
        assert_eq!(loaded_bob, bob.normalized());
        assert_ne!(loaded_alice.audio_track, loaded_bob.audio_track);
        assert_ne!(loaded_alice.subtitle_size, loaded_bob.subtitle_size);
        assert_ne!(
            loaded_alice.subtitle_delay_secs,
            loaded_bob.subtitle_delay_secs
        );
        assert!(loaded_alice.autoplay_next_episode);
        assert!(!loaded_bob.autoplay_next_episode);
        // Re-saving alice's changed values does not touch bob's file.
        let alice_changed = UserSettings {
            audio_track: Some(0),
            subtitle_size: 200,
            subtitle_delay_secs: 0.5,
            ..alice.clone()
        };
        save_to(&alice_path, &alice_changed).expect("re-save alice");
        assert_eq!(load_from(&bob_path), bob.normalized());
        assert_eq!(load_from(&alice_path), alice_changed.normalized());
    }

    #[test]
    fn profile_field_defaults_to_empty_and_roundtrips() {
        // Default profile is "" (canonical paths, zero migration).
        assert_eq!(UserSettings::default().profile, "");
        assert_eq!(to_json_value(&UserSettings::default())["profile"], "");
        // Old files without the field load as the default profile.
        assert_eq!(from_json_value(&json!({})).profile, "");
        assert_eq!(from_json_value(&json!({ "player": "mpv" })).profile, "");
        // Wrong-typed / blank / invalid values load as default "".
        for value in [json!(42), json!(null), json!(""), json!("  ")] {
            assert_eq!(from_json_value(&json!({ "profile": value })).profile, "");
        }
        for bad in ["../x", "a/b", "Alice", "-a", "a-", "a_b", "a.b"] {
            assert_eq!(
                from_json_value(&json!({ "profile": bad })).profile,
                "",
                "invalid profile {bad:?} must load as default"
            );
        }
        // A valid slug round-trips (padded input is trimmed).
        let named = UserSettings {
            profile: "alice".to_string(),
            ..UserSettings::default()
        };
        assert_eq!(to_json_value(&named)["profile"], "alice");
        assert_eq!(from_json_value(&to_json_value(&named)), named);
        assert_eq!(
            from_json_value(&json!({ "profile": " alice " })).profile,
            "alice"
        );
    }

    #[test]
    fn profile_is_normalized_and_validated() {
        let padded = UserSettings {
            profile: " alice ".to_string(),
            ..UserSettings::default()
        };
        assert_eq!(padded.normalized().profile, "alice");
        assert!(padded.validate().is_ok());
        // Invalid slugs normalize away to the default profile on save,
        // but a raw invalid value fails validate().
        for bad in ["../x", "Alice", "a/b"] {
            let settings = UserSettings {
                profile: bad.to_string(),
                ..UserSettings::default()
            };
            assert_eq!(settings.normalized().profile, "", "{bad:?}");
            assert!(settings.normalized().validate().is_ok(), "{bad:?}");
            assert!(settings.validate().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn save_refuses_slug_mismatch_and_roundtrips_matching_ctx() {
        // Issue #85 S6: `save(ctx, settings)` writes only when the
        // settings' profile matches the ctx slug; a mismatch is
        // `InvalidProfile` and writes nothing (never another
        // profile's file, never the default profile's file).
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let alice_ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let alice = UserSettings {
            profile: "alice".to_string(),
            player: "mpv".to_string(),
            ..UserSettings::default()
        };

        // Named settings under the default ctx, and another slug
        // under alice's ctx, both refuse before touching disk.
        let default_ctx = ProfileContext::from_validated_slug(None);
        let refused = save(&default_ctx, &alice).expect_err("named settings under default ctx");
        assert!(
            matches!(refused, ServiceError::InvalidProfile { .. }),
            "expected InvalidProfile, got {refused:?}"
        );
        let bob = UserSettings {
            profile: "bob".to_string(),
            ..alice.clone()
        };
        let refused = save(&alice_ctx, &bob).expect_err("bob settings under alice ctx");
        assert!(
            matches!(refused, ServiceError::InvalidProfile { .. }),
            "expected InvalidProfile, got {refused:?}"
        );
        assert!(
            !alice_ctx.path(SETTINGS_FILE).exists(),
            "refused saves write nothing"
        );
        assert!(
            !default_ctx.path(SETTINGS_FILE).exists(),
            "refused saves write no default-profile file either"
        );

        // Matching named ctx saves and loads back through the same ctx.
        save(&alice_ctx, &alice).expect("matching named save");
        assert_eq!(load(&alice_ctx), alice.normalized());

        // Matching default ctx (empty profile) saves and loads back.
        save(&default_ctx, &UserSettings::default()).expect("matching default save");
        assert_eq!(load(&default_ctx), UserSettings::default());
    }

    #[test]
    fn settings_path_for_profile_keeps_default_canonical_and_nests_named() {
        let canonical_dir = history::canonical_history_path()
            .parent()
            .expect("parent")
            .to_path_buf();
        // Default (and invalid) -> exact legacy sibling path.
        assert_eq!(settings_path_for_profile(None), canonical_settings_path());
        assert_eq!(
            settings_path_for_profile(None),
            canonical_dir.join("vistora-settings.json")
        );
        assert_eq!(
            settings_path_for_profile(Some("../x")),
            canonical_settings_path()
        );
        assert_eq!(
            settings_path_for_profile(Some("")),
            canonical_settings_path()
        );
        // Named -> profiles/<slug>/vistora-settings.json.
        assert_eq!(
            settings_path_for_profile(Some("alice")),
            canonical_dir
                .join("profiles")
                .join("alice")
                .join("vistora-settings.json")
        );
    }

    #[test]
    fn boot_resolution_prefers_env_then_canonical_profile_then_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let canonical = dir.path().join("vistora-settings.json");
        let profile_path = |slug: &str| {
            dir.path()
                .join("profiles")
                .join(slug)
                .join("vistora-settings.json")
        };
        let write = |path: &Path, player: &str, profile: &str| {
            let settings = UserSettings {
                player: player.to_string(),
                profile: profile.to_string(),
                ..UserSettings::default()
            };
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(
                path,
                serde_json::to_string_pretty(&to_json_value(&settings)).expect("json"),
            )
            .expect("write");
        };
        write(&canonical, "canonical-player", "alice");
        write(&profile_path("alice"), "alice-player", "alice");
        write(&profile_path("bob"), "bob-player", "bob");
        let profiles_root = dir.path().join("profiles");

        // No env: canonical file's profile selects alice's settings.
        let loaded =
            load_for_boot_from(&canonical, None, &profiles_root, &profile_path).expect("boot");
        assert_eq!(loaded.player, "alice-player");
        assert_eq!(loaded.profile, "alice");

        // Valid env wins over the canonical selector.
        let loaded = load_for_boot_from(&canonical, Some("bob"), &profiles_root, &profile_path)
            .expect("boot");
        assert_eq!(loaded.player, "bob-player");
        assert_eq!(loaded.profile, "bob");

        // Blank env is not explicit: canonical selector still applies.
        let loaded = load_for_boot_from(&canonical, Some("  "), &profiles_root, &profile_path)
            .expect("boot");
        assert_eq!(loaded.player, "alice-player");

        // Issue #51: an explicitly invalid env slug fails closed —
        // it must NOT silently load the canonical/default profile.
        let error = load_for_boot_from(&canonical, Some("../x"), &profiles_root, &profile_path)
            .expect_err("invalid explicit env slug must fail closed");
        assert!(
            matches!(&error, ServiceError::Message(text) if text.contains("../x")),
            "error names the bad slug: {error}"
        );

        // Canonical default profile: no env -> canonical settings verbatim.
        write(&canonical, "canonical-player", "");
        let loaded =
            load_for_boot_from(&canonical, None, &profiles_root, &profile_path).expect("boot");
        assert_eq!(loaded.player, "canonical-player");
        assert_eq!(loaded.profile, "");

        // Valid env with a missing profile file -> defaults carrying the
        // requested slug (per-profile prefs start fresh, never crash).
        let loaded = load_for_boot_from(&canonical, Some("carol"), &profiles_root, &profile_path)
            .expect("boot");
        assert_eq!(loaded.player, "vlc");
        assert_eq!(loaded.profile, "carol");
    }

    #[test]
    fn boot_rejects_invalid_canonical_profile_field() {
        // Issue #51: a hand-edited canonical `profile` that is set but
        // invalid/wrong-typed fails closed instead of selecting the
        // default profile (raw JSON: `to_json_value` would normalize
        // the bad slug away, so write it literally).
        for raw in [
            r#"{"player":"mpv","profile":"Alice"}"#,
            r#"{"player":"mpv","profile":42}"#,
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let canonical = dir.path().join("vistora-settings.json");
            fs::write(&canonical, raw).expect("write canonical");
            let profiles_root = dir.path().join("profiles");
            let profile_path = |slug: &str| {
                dir.path()
                    .join("profiles")
                    .join(slug)
                    .join("vistora-settings.json")
            };
            let error = load_for_boot_from(&canonical, None, &profiles_root, &profile_path)
                .expect_err("invalid canonical profile must fail closed");
            assert!(
                matches!(&error, ServiceError::Message(text) if text.contains("invalid profile")),
                "{raw}: {error}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn boot_rejects_symlinked_profile_dir() {
        // Issue #51: `profiles/<slug>` as a symlink escaping the state
        // home is rejected at boot, before any profile file is read.
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("outside tempdir");
        let canonical = dir.path().join("vistora-settings.json");
        fs::write(&canonical, r#"{"player":"mpv","profile":"alice"}"#).expect("canonical");
        let profiles_root = dir.path().join("profiles");
        fs::create_dir_all(&profiles_root).expect("mkdir profiles");
        std::os::unix::fs::symlink(outside.path(), profiles_root.join("alice"))
            .expect("plant symlink");
        let profile_path = |slug: &str| {
            dir.path()
                .join("profiles")
                .join(slug)
                .join("vistora-settings.json")
        };
        let error = load_for_boot_from(&canonical, None, &profiles_root, &profile_path)
            .expect_err("symlinked profile dir must fail closed");
        assert!(
            matches!(&error, ServiceError::Containment(text) if text.contains("symlink")),
            "error: {error}"
        );
    }

    #[test]
    fn playback_mode_roundtrips_each_mode() {
        for mode in [
            PlaybackMode::IntegratedOnly,
            PlaybackMode::IntegratedFallback,
            PlaybackMode::AlwaysExternal,
        ] {
            let settings = UserSettings {
                playback_mode: mode,
                embedded_player: mode != PlaybackMode::AlwaysExternal,
                ..UserSettings::default()
            };
            let loaded = from_json_value(&to_json_value(&settings));
            assert_eq!(loaded, settings, "{mode:?} should round-trip");
            // Both keys are written: the new string and the legacy mirror.
            let value = to_json_value(&settings);
            assert_eq!(value["playback_mode"], mode.as_str());
            assert_eq!(
                value["embedded_player"],
                mode != PlaybackMode::AlwaysExternal
            );
        }
        // `populated` carries a non-default mode; it must survive JSON.
        assert_eq!(from_json_value(&to_json_value(&populated())), populated());
    }

    #[test]
    fn playback_mode_defaults_to_integrated_fallback() {
        assert_eq!(
            UserSettings::default().playback_mode,
            PlaybackMode::IntegratedFallback
        );
        // Missing both keys -> default.
        let settings = from_json_value(&json!({}));
        assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);
        assert!(settings.embedded_player);
    }

    #[test]
    fn legacy_embedded_player_migrates_when_playback_mode_missing() {
        // Pinned migration: a legacy file with only the boolean.
        let settings = from_json_value(&json!({ "embedded_player": false }));
        assert_eq!(settings.playback_mode, PlaybackMode::AlwaysExternal);
        assert!(!settings.embedded_player);

        let settings = from_json_value(&json!({ "embedded_player": true }));
        assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);
        assert!(settings.embedded_player);
    }

    #[test]
    fn garbage_playback_mode_falls_back_to_legacy_then_default() {
        // Unparseable string -> legacy derivation.
        let settings = from_json_value(&json!({
            "playback_mode": "banana",
            "embedded_player": false,
        }));
        assert_eq!(settings.playback_mode, PlaybackMode::AlwaysExternal);
        assert!(!settings.embedded_player);

        let settings = from_json_value(&json!({
            "playback_mode": "banana",
            "embedded_player": true,
        }));
        assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);

        // Unparseable string and no legacy key -> default.
        let settings = from_json_value(&json!({ "playback_mode": "banana" }));
        assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);
        assert!(settings.embedded_player);

        // Wrong-typed playback_mode behaves like unparseable.
        let settings = from_json_value(&json!({ "playback_mode": 42 }));
        assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);
    }

    #[test]
    fn playback_mode_wins_over_contradictory_legacy_key() {
        let settings = from_json_value(&json!({
            "playback_mode": "integrated_only",
            "embedded_player": false,
        }));
        assert_eq!(settings.playback_mode, PlaybackMode::IntegratedOnly);
        // Mirror is re-derived, not taken from the file.
        assert!(settings.embedded_player);

        let settings = from_json_value(&json!({
            "playback_mode": "always_external",
            "embedded_player": true,
        }));
        assert_eq!(settings.playback_mode, PlaybackMode::AlwaysExternal);
        assert!(!settings.embedded_player);
    }

    #[test]
    fn normalized_syncs_embedded_player_from_playback_mode() {
        for (mode, expected) in [
            (PlaybackMode::IntegratedOnly, true),
            (PlaybackMode::IntegratedFallback, true),
            (PlaybackMode::AlwaysExternal, false),
        ] {
            // Deliberately inconsistent mirror on input: normalized wins.
            let settings = UserSettings {
                playback_mode: mode,
                embedded_player: !expected,
                ..UserSettings::default()
            };
            assert_eq!(settings.normalized().embedded_player, expected);
            assert_eq!(settings.normalized().playback_mode, mode);
        }
    }

    #[test]
    fn normalize_trims_and_drops_blanks() {
        let settings = UserSettings {
            player: "  mpv --fs  ".to_string(),
            quality_cap: Some(1080),
            subtitle_lang: Some("  en ".to_string()),
            library_dirs: vec![
                "  /films ".to_string(),
                String::new(),
                "   ".to_string(),
                "/shows".to_string(),
            ],
            ytdlp_bin: Some("  yt-dlp ".to_string()),
            tmdb_api_key: None,
            vpn_iface: None,
            playback_mode: PlaybackMode::IntegratedFallback,
            embedded_player: true,
            safe_filter: true,
            autoplay_next_episode: false,
            autoplay_countdown_secs: 999,
            profile: String::new(),
            playback_speed: 1.0,
            player_volume: 1.0,
            player_muted: false,
            audio_track: None,
            subtitle_size: 100,
            subtitle_delay_secs: 0.0,
            catalog_filters: CatalogFilters::default(),
            filter_presets: Vec::new(),
            hash_duplicates: false,
            artwork_cache_cap_mib: 512,
        };
        let normalized = settings.normalized();
        assert_eq!(normalized.autoplay_countdown_secs, 30);
        assert_eq!(normalized.player, "mpv --fs");
        assert_eq!(normalized.quality_cap, Some(1080));
        assert_eq!(normalized.subtitle_lang.as_deref(), Some("en"));
        assert_eq!(normalized.library_dirs, ["/films", "/shows"]);
        assert_eq!(normalized.ytdlp_bin.as_deref(), Some("yt-dlp"));
    }

    #[test]
    fn normalize_turns_blank_optionals_into_none() {
        let settings = UserSettings {
            subtitle_lang: Some("   ".to_string()),
            ytdlp_bin: Some(String::new()),
            tmdb_api_key: None,
            vpn_iface: None,
            embedded_player: true,
            ..UserSettings::default()
        };
        let normalized = settings.normalized();
        assert_eq!(normalized.subtitle_lang, None);
        assert_eq!(normalized.ytdlp_bin, None);
    }

    #[test]
    fn blank_tmdb_api_key_loads_and_normalizes_as_none() {
        // An empty-string key setting means "no key": it loads as `None`
        // (so the env fallback in metadata_service can still apply) and
        // a blank value being saved normalizes away the same way.
        for text in ["", "   ", "\t\n"] {
            let settings = from_json_value(&json!({ "tmdb_api_key": text }));
            assert_eq!(settings.tmdb_api_key, None, "input: {text:?}");
        }
        let settings = UserSettings {
            tmdb_api_key: Some("  ".to_string()),
            ..UserSettings::default()
        };
        assert_eq!(settings.normalized().tmdb_api_key, None);
        // A padded real key survives, trimmed.
        let settings = from_json_value(&json!({ "tmdb_api_key": "  key  " }));
        assert_eq!(settings.tmdb_api_key.as_deref(), Some("key"));
    }

    #[test]
    fn from_json_skips_non_string_library_entries() {
        let settings = from_json_value(&json!({
            "library_dirs": [" /films ", 42, "", null, "/shows"],
        }));
        assert_eq!(settings.library_dirs, ["/films", "/shows"]);
    }

    #[test]
    fn empty_player_fails_validation() {
        for player in ["", "   ", "\t\n"] {
            let settings = UserSettings {
                player: player.to_string(),
                ..UserSettings::default()
            };
            assert!(
                settings.validate().is_err(),
                "{player:?} should not validate"
            );
        }
    }

    #[test]
    fn blank_optionals_and_library_entries_are_normalizable_not_invalid() {
        // Documented decision: blanks mean "absent" after `normalized`, so
        // they validate; only player/quality_cap are hard errors.
        let settings = UserSettings {
            subtitle_lang: Some(String::new()),
            library_dirs: vec![String::new(), "  ".to_string()],
            ytdlp_bin: Some("   ".to_string()),
            tmdb_api_key: None,
            vpn_iface: None,
            embedded_player: true,
            ..UserSettings::default()
        };
        assert!(settings.validate().is_ok());
        assert!(settings.normalized().validate().is_ok());
    }

    #[test]
    fn load_from_quarantines_garbage_file_once_and_returns_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-settings.json");
        let garbage: &[u8] = b"\xff\xfe\x00 not json {";
        fs::write(&path, garbage).expect("write garbage file");

        assert_eq!(load_from(&path), UserSettings::default());
        assert!(!path.exists(), "corrupt original must be moved aside");

        let backups = corrupt_backups(dir.path(), "vistora-settings.json");
        assert_eq!(backups.len(), 1, "exactly one quarantine backup");
        assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);

        // Second load sees a missing file: no further quarantine.
        assert_eq!(load_from(&path), UserSettings::default());
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-settings.json").len(),
            1
        );
    }

    #[test]
    fn load_from_quarantines_non_object_json() {
        for text in ["[]", "\"nope\"", "42"] {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("vistora-settings.json");
            fs::write(&path, text).expect("write non-object file");

            assert_eq!(load_from(&path), UserSettings::default(), "input: {text}");
            assert!(!path.exists(), "non-object original quarantined: {text}");
            let backups = corrupt_backups(dir.path(), "vistora-settings.json");
            assert_eq!(backups.len(), 1, "input: {text}");
            assert_eq!(
                fs::read_to_string(&backups[0]).expect("read backup"),
                text,
                "input: {text}"
            );
        }
    }

    #[test]
    fn load_from_missing_file_does_not_quarantine_anything() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-settings.json");
        assert_eq!(load_from(&path), UserSettings::default());
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-settings.json").len(),
            0
        );
        assert_eq!(
            fs::read_dir(dir.path()).expect("read dir").count(),
            0,
            "missing-file load must not create files"
        );
    }

    /// The settings file holds the plaintext TMDB key, so on unix a
    /// save must land with owner-only (`0600`) permissions: the temp
    /// file is created `0600` and the rename carries that mode onto
    /// the destination, tightening a pre-existing loose file as well
    /// as a stale loose temp file.
    ///
    /// `save` itself resolves its path from the profile context
    /// against the process-global state home, so this exercises the
    /// extracted write helper (`save_to`, the seam `save` delegates
    /// to) against a tempdir instead of mutating any
    /// environment/global path.
    #[cfg(unix)]
    #[test]
    fn save_to_writes_owner_only_permissions_on_unix() {
        use std::os::unix::fs::PermissionsExt;

        let mode_of =
            |path: &Path| fs::metadata(path).expect("metadata").permissions().mode() & 0o777;

        // Fresh destination (nothing there yet).
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-settings.json");
        let mut settings = populated();
        settings.tmdb_api_key = Some("test-key".to_string());
        save_to(&path, &settings).expect("save_to fresh");
        assert_eq!(mode_of(&path), 0o600, "fresh save must be owner-only");
        assert_eq!(load_from(&path), settings.normalized());

        // Pre-existing destination with loose perms is tightened by the
        // rename on the next save.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("loosen destination");
        assert_eq!(mode_of(&path), 0o644);
        save_to(&path, &settings).expect("save_to over loose file");
        assert_eq!(mode_of(&path), 0o600, "loose destination tightened");

        // A stale loose temp file must not carry its mode through the
        // rename either.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-settings.json");
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, "stale").expect("write stale temp");
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o644)).expect("loosen temp");
        save_to(&path, &settings).expect("save_to over stale temp");
        assert_eq!(mode_of(&path), 0o600, "stale loose temp tightened");
    }

    #[cfg(unix)]
    #[test]
    fn save_to_rejects_symlinked_profile_dir_escaping_state_home() {
        // Issue #51: `profiles/<slug>` pre-planted as a symlink must be
        // rejected, not followed outside the state home.
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("outside tempdir");
        let profiles = dir.path().join("profiles");
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("plant symlink");
        let path = profiles.join("alice").join("vistora-settings.json");

        let result = save_to(&path, &populated());
        assert!(result.is_err(), "symlinked profile dir must be rejected");
        assert!(
            !outside.path().join("vistora-settings.json").exists(),
            "no write may escape through the symlink"
        );
    }

    #[test]
    fn load_from_valid_object_with_wrong_typed_fields_does_not_quarantine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-settings.json");
        fs::write(
            &path,
            r#"{"player":"mpv","quality_cap":"720","subtitle_lang":"en"}"#,
        )
        .expect("write settings file");

        let loaded = load_from(&path);
        assert_eq!(loaded.player, "mpv");
        assert_eq!(loaded.quality_cap, None);
        assert_eq!(loaded.subtitle_lang.as_deref(), Some("en"));
        assert!(path.exists(), "partially valid file stays in place");
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-settings.json").len(),
            0
        );
    }

    // ---- Issue #61: persisted catalog filters + presets ----

    use crate::vistora::services::catalog_service::{CatalogFilters, FilterPreset, WatchedStatus};

    fn filters_with_preset() -> (CatalogFilters, Vec<FilterPreset>) {
        (
            CatalogFilters {
                min_rating: Some(7.5),
                genres: vec!["Drama".to_string()],
                watched: WatchedStatus::Unwatched,
                available_only: true,
                ..CatalogFilters::default()
            },
            vec![FilterPreset {
                name: "Weekend".to_string(),
                filters: CatalogFilters {
                    genres: vec!["Comedy".to_string()],
                    ..CatalogFilters::default()
                },
            }],
        )
    }

    #[test]
    fn issue61_filter_fields_default_and_legacy_files_load_them() {
        let defaults = UserSettings::default();
        assert_eq!(defaults.catalog_filters, CatalogFilters::default());
        assert_eq!(defaults.filter_presets, [] as [FilterPreset; 0]);
        // Legacy files without the keys load defaults for the new fields.
        for value in [json!({}), json!({ "player": "mpv" })] {
            let loaded = from_json_value(&value);
            assert_eq!(loaded.catalog_filters, CatalogFilters::default(), "{value}");
            assert!(loaded.filter_presets.is_empty(), "{value}");
        }
        // Wrong-typed containers fall back per-field, neighbours intact.
        let loaded = from_json_value(&json!({
            "player": "mpv",
            "catalog_filters": "nope",
            "filter_presets": 42,
        }));
        assert_eq!(loaded.player, "mpv");
        assert_eq!(loaded.catalog_filters, CatalogFilters::default());
        assert_eq!(loaded.filter_presets, [] as [FilterPreset; 0]);
    }

    #[test]
    fn issue61_filters_and_presets_roundtrip_through_json() {
        let (filters, presets) = filters_with_preset();
        let settings = UserSettings {
            catalog_filters: filters,
            filter_presets: presets,
            ..UserSettings::default()
        };
        let value = to_json_value(&settings);
        assert_eq!(value["catalog_filters"]["min_rating"], 7.5);
        assert_eq!(value["catalog_filters"]["watched"], "unwatched");
        assert_eq!(value["filter_presets"][0]["name"], "Weekend");
        assert_eq!(from_json_value(&value), settings);
        assert_eq!(
            from_json_value(&to_json_value(&UserSettings::default())),
            UserSettings::default()
        );
    }

    #[test]
    fn issue61_normalized_sanitizes_filters_and_presets() {
        let settings = UserSettings {
            catalog_filters: CatalogFilters {
                min_rating: Some(f64::INFINITY),
                min_seeds: -4,
                genres: vec![" Drama ".to_string(), "drama".to_string()],
                ..CatalogFilters::default()
            },
            filter_presets: vec![
                FilterPreset {
                    name: "  ".to_string(),
                    filters: CatalogFilters::default(),
                },
                FilterPreset {
                    name: format!(" {}", "x".repeat(50)),
                    filters: CatalogFilters {
                        min_rating: Some(99.0),
                        ..CatalogFilters::default()
                    },
                },
                FilterPreset {
                    name: "x".repeat(50),
                    filters: CatalogFilters::default(),
                },
            ],
            ..UserSettings::default()
        };
        let normalized = settings.normalized();
        assert_eq!(normalized.catalog_filters.min_rating, None);
        assert_eq!(normalized.catalog_filters.min_seeds, 0);
        assert_eq!(normalized.catalog_filters.genres, ["Drama"]);
        assert_eq!(normalized.filter_presets.len(), 1);
        assert_eq!(normalized.filter_presets[0].name.chars().count(), 40);
        assert_eq!(normalized.filter_presets[0].filters.min_rating, Some(10.0));
    }

    #[test]
    fn issue61_two_profiles_keep_independent_filters_via_save_to() {
        let dir = tempfile::tempdir().expect("tempdir");
        let alice_path = dir
            .path()
            .join("profiles")
            .join("alice")
            .join("vistora-settings.json");
        let bob_path = dir
            .path()
            .join("profiles")
            .join("bob")
            .join("vistora-settings.json");
        let (alice_filters, alice_presets) = filters_with_preset();
        let alice = UserSettings {
            profile: "alice".to_string(),
            catalog_filters: alice_filters,
            filter_presets: alice_presets,
            ..UserSettings::default()
        };
        let bob_filters = CatalogFilters {
            local_only: true,
            ..CatalogFilters::default()
        };
        let bob = UserSettings {
            profile: "bob".to_string(),
            catalog_filters: bob_filters,
            ..UserSettings::default()
        };
        save_to(&alice_path, &alice).expect("save alice");
        save_to(&bob_path, &bob).expect("save bob");
        let loaded_alice = load_from(&alice_path);
        let loaded_bob = load_from(&bob_path);
        assert_eq!(loaded_alice, alice.normalized());
        assert_eq!(loaded_bob, bob.normalized());
        assert_ne!(loaded_alice.catalog_filters, loaded_bob.catalog_filters);
        assert_eq!(loaded_alice.filter_presets.len(), 1);
        assert_eq!(loaded_bob.filter_presets, [] as [FilterPreset; 0]);
        // Re-saving alice's changed filters does not touch bob's file.
        let alice_changed = UserSettings {
            catalog_filters: CatalogFilters::default(),
            filter_presets: Vec::new(),
            ..alice.clone()
        };
        save_to(&alice_path, &alice_changed).expect("re-save alice");
        assert_eq!(load_from(&bob_path), bob.normalized());
        assert_eq!(load_from(&alice_path), alice_changed.normalized());
    }

    #[test]
    fn issue62_hash_duplicates_defaults_off_and_loads_legacy_as_off() {
        // Opt-in only (issue #62): default, legacy files without the
        // key, and wrong-typed values all load as off.
        assert!(!UserSettings::default().hash_duplicates);
        assert_eq!(
            to_json_value(&UserSettings::default())["hash_duplicates"],
            false
        );
        assert!(!from_json_value(&json!({})).hash_duplicates);
        assert!(!from_json_value(&json!({ "player": "mpv" })).hash_duplicates);
        assert!(!from_json_value(&json!({ "hash_duplicates": "yes" })).hash_duplicates);
        assert!(!from_json_value(&json!({ "hash_duplicates": 1 })).hash_duplicates);
        assert!(!from_json_value(&json!({ "hash_duplicates": null })).hash_duplicates);
        // An explicit true survives a round-trip and normalization.
        assert!(from_json_value(&json!({ "hash_duplicates": true })).hash_duplicates);
        let on = UserSettings {
            hash_duplicates: true,
            ..UserSettings::default()
        };
        assert_eq!(from_json_value(&to_json_value(&on)), on);
        assert!(on.normalized().hash_duplicates);
        assert!(!UserSettings::default().normalized().hash_duplicates);
    }
}
