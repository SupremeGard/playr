//! Curated backend facade exposing the core domain API to frontends.

/// Core backup export and import API.
pub mod backup {
    pub use crate::backup::{ImportMode, export_backup, import_backup};
}

/// Core command-line types.
pub mod cli {
    pub use crate::cli::Cli;
}

/// Core disk-space checks.
#[cfg(any(feature = "embedded-torrent", feature = "frontend-api", test))]
pub mod disk_space {
    pub use crate::disk_space::{ensure_space_for, required_bytes};
}

/// Core background download API for magnets and yt-dlp links.
#[cfg(feature = "frontend-api")]
pub mod download {
    pub use crate::download::{
        DeleteError, DeletionFile, DeletionPlan, DownloadProgress, DownloadState, ExportError,
        LinkDownloadHandle, LinkDownloadOptions, MAX_RATE_LIMIT_BPS, RATE_LIMIT_STEP_BPS,
        RATE_LIMIT_STEPS, SeedingDecision, SeedingPolicy, ShareError, ShareFile, ShareOptions,
        SharePlan, ShareProgress, ShareStartOptions, ShareState, TorrentDownloadHandle,
        TorrentDownloadOptions, TorrentError, TorrentFileEntry, TorrentShareHandle, TorrentSummary,
        VpnPolicy, VpnProtection, adjust_rate_limit_bps, build_share_plan, execute_deletion,
        export_torrent_bytes, format_magnet, inspect_seedable_torrent, plan_deletion,
        rate_limit_from_step, rate_limit_step, sanitize_rate_limit_bps, share_trackers_for_mode,
        start_link_download, start_share, start_torrent_download, start_torrent_seed,
        validate_torrent_bytes, verified_file_len,
    };
    pub use crate::embedded::{DiscoveryMode, TorrentDiscoveryConfig};
}

/// Core embedded-torrent API.
pub mod embedded {
    pub use crate::embedded::subtitle::subtitle_lang_tag;
    /// Whether the embedded torrent engine is compiled into this build.
    #[must_use]
    pub const fn torrent_compiled_in() -> bool {
        cfg!(feature = "embedded-torrent")
    }
    pub use crate::embedded::{
        DiscoveryMode, MagnetServeOptions, SERVED_VPN_RECHECK_INTERVAL, TorrentDiscoveryConfig,
        VpnGateStatus, VpnPolicy, VpnProtection, list_interfaces, parse_magnet,
        resolve_vpn_protection, vpn_gate_status, vpn_present, wait_served_vpn,
    };
    #[cfg(feature = "frontend-api")]
    pub use crate::embedded::{
        LiveTorrentStats, ServeSubtitleOptions, ServedMagnet, serve_magnet_subtitled,
    };
}

/// Core search orchestration API.
pub mod engine {
    pub use crate::engine::SearchContext;
    #[cfg(feature = "frontend-api")]
    pub use crate::engine::{search_archive_cancellable, search_torrent_group_cancellable};
}

/// Core error types.
pub mod error {
    pub use crate::error::{Engine, Error};
}

/// Core history and profile-path API.
pub mod history {
    pub use crate::history::{
        History, HistoryEntry, HistoryKind, SubtitlePref, ensure_profile_containment, load, save,
    };
    #[cfg(feature = "frontend-api")]
    pub use crate::history::{PROFILE_ENV, env_profile, resolve_state_home};
    #[cfg(any(feature = "frontend-api", test))]
    pub use crate::history::{
        check_profile_dir, ensure_profile_dir, history_path_for_profile, parse_profile_value,
        quarantine_corrupt, resolve_profile_strict, valid_profile_slug,
        validate_profile_containment,
    };
}

/// Core library scanning and matching API.
pub mod library {
    #[cfg(any(feature = "frontend-api", test))]
    pub use crate::library::list_with_report;
    pub use crate::library::search;
    #[cfg(any(feature = "frontend-api", test))]
    pub use crate::library::{
        directories_with_missing, list, list_scanned_with_progress, search_all,
    };
}

/// Core media classification API.
pub mod media {
    pub use crate::media::{
        Height, is_direct_media, is_existing_path, is_local_host, is_magnet, is_url,
        is_video_extension,
    };
}

/// Core remote video size-limit API.
pub mod media_limit {
    pub use crate::media_limit::{
        ByteBudgetExceeded, MAX_REMOTE_VIDEO_BYTES, MediaByteBudget, format_limit,
        remote_video_limit, within_remote_limit,
    };
}

/// Core adult-content moderation API.
pub mod moderation {
    pub use crate::moderation::{
        Verdict, admin_override, check, check_hit, effective_allow_adult, is_visible_with_override,
    };
    #[cfg(any(feature = "frontend-api", test))]
    pub use crate::moderation::{status_summary, verdict_cache_len};
}

/// Core image moderation provider API.
#[cfg(any(feature = "frontend-api", test))]
pub mod moderation_provider {
    #[cfg(feature = "frontend-api")]
    pub use crate::moderation_provider::default_moderator;
    pub use crate::moderation_provider::{
        ImageVerdict, ip_is_blocked, is_http_url, url_is_fetchable,
    };
}

/// Core player command API.
pub mod player {
    pub use crate::player::Player;
}

/// Core release-name parsing API.
pub mod release {
    #[cfg(feature = "frontend-api")]
    pub use crate::release::ReleaseInfo;
    #[cfg(feature = "frontend-api")]
    pub use crate::release::{
        TitleToken, four_digit_year, is_resolution_key, title_tokens, token_key,
    };
    pub use crate::release::{parse, query_episode};
}

/// Core search result types and HTTP helpers.
pub mod search {
    #[cfg(feature = "frontend-api")]
    pub use crate::search::USER_AGENT;
    #[cfg(any(feature = "frontend-api", test))]
    pub use crate::search::shared_agent;
    pub use crate::search::{Hit, HitSource, best_source, get_text, percent_encode};
    #[cfg(feature = "frontend-api")]
    pub use crate::search::{episode_tier, prefer_episode};
}

/// Core cross-process state lock API.
pub mod state_lock {
    pub use crate::state_lock::{StateLockError, StateLockGuard};
}

/// Core subprocess runner API.
pub mod subprocess {
    #[cfg(any(feature = "frontend-api", test))]
    pub use crate::subprocess::tail_chars;
    pub use crate::subprocess::{Bounds, Capture, Output, WaitPolicy, run, run_with_cancel};
}

/// Core temp path naming and predicates.
pub mod temp_names {
    pub use crate::temp_names::{
        KNOWN_TEMP_SUBDIRS, is_player_html_name, is_player_subtitle_name,
        is_remux_session_dir_name, is_temp_leaf_name, player_html_name, player_subtitle_name,
        remux_dir_name,
    };
}

/// Core tool provisioning API.
pub mod tools {
    #[cfg(any(feature = "frontend-api", test))]
    pub use crate::tools::sha256_hex;
    pub use crate::tools::{default_tools_dir, probe_version, resolve_ytdlp_bin};
}

/// Core TVMaze API.
pub mod tvmaze {
    pub use crate::tvmaze::{EpisodeInfo, episodes, next_after, search_show};
    #[cfg(any(feature = "frontend-api", test))]
    pub use crate::tvmaze::{cache_dir, is_episode_cache_file_name};
}

/// Core filesystem and string helpers.
pub mod util {
    pub use crate::util::{FileMode, atomic_write_unique, command_exists};
}

/// Result alias used across the backend API.
pub use crate::error::Result;
/// Run the core command-line entry point.
pub use crate::run::run;
/// Lowercase and punctuation-folded title normalization.
pub use crate::util::normalize;
