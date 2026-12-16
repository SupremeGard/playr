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
//! [`crate::media::Height::MIN`]..=[`crate::media::Height::MAX`] (144..=4320), `subtitle_lang` is a
//! language code such as `en`/`pt-BR`, `library_dirs` are directories to
//! search, `ytdlp_bin` overrides the yt-dlp executable, and
//! The persisted `safe_filter` field is legacy and ignored (see its
//! doc): adult blocking is always on and is not a user setting.

mod model;
mod paths;
mod sanitize;
mod store;

pub use model::UserSettings;
pub use paths::{canonical_settings_path, settings_path, settings_path_for_profile};
pub use sanitize::{
    next_autoplay_countdown_secs, sanitize_artwork_cache_cap_mib, sanitize_autoplay_countdown_secs,
    sanitize_playback_speed, sanitize_player_volume, sanitize_subtitle_delay_secs,
    sanitize_subtitle_size, DEFAULT_ARTWORK_CACHE_CAP_MIB, DEFAULT_AUTOPLAY_COUNTDOWN_SECS,
    MAX_ARTWORK_CACHE_CAP_MIB, MAX_AUTOPLAY_COUNTDOWN_SECS, MIN_ARTWORK_CACHE_CAP_MIB,
};
pub use store::{from_json_value, load, load_for_boot, save, to_json_value};
