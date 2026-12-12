//! Playback: the only path to a player is `crate::run` on a dedicated
//! thread, so yt-dlp resolution, the embedded torrent engine and its
//! fail-closed VPN gate, mpv position capture and history recording behave
//! exactly as they do from the terminal. Never call the player or the
//! embedded engine from GPUI code directly.
//!
//! For GUI plays the UI settings are authoritative over the
//! `PLAYR_SUB_LANG`, `PLAYR_SUB_PICK` and `PLAYR_YTDLP` environment
//! variables: an absent UI choice means “unset”, not “fall back to the
//! environment”. CLI plays are unchanged and still honour those
//! variables. See [`play`] for how the leakage is prevented.

use std::thread;

use clap::Parser as _;

use crate::cli::Cli;

/// A typed playback request leaving the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayRequest {
    /// What `run()` should play: a path, URL, magnet or plain title.
    pub target: String,
    /// Display title for status/history messaging.
    pub title: String,
    /// Optional quality cap in vertical pixels.
    pub quality_cap: Option<u32>,
    /// Optional player command (`--player`; may embed args, e.g. `mpv --fs`).
    pub player: Option<String>,
    /// Optional subtitle language (`--sub-lang`, torrent plays).
    pub subtitle_lang: Option<String>,
    /// Optional yt-dlp binary (`--ytdlp-bin`, always emitted explicitly so
    /// `PLAYR_YTDLP` cannot override the UI choice; `None` emits the bare
    /// `"yt-dlp"`, keeping the managed-copy fallback in
    /// `tools::resolve_ytdlp_bin`).
    pub ytdlp_bin: Option<String>,
    /// Optional exact VPN interface name (`--vpn-iface`) for magnet
    /// plays; desktop VPN adapters usually need this since their names
    /// rarely match the `tun*`/`wg*` defaults.
    pub vpn_iface: Option<String>,
}

impl PlayRequest {
    /// A request with no quality cap or player overrides.
    #[must_use]
    pub fn new(target: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            title: title.into(),
            quality_cap: None,
            player: None,
            subtitle_lang: None,
            ytdlp_bin: None,
            vpn_iface: None,
        }
    }
}

/// Typed playback lifecycle events the shell can surface (toast/status).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackEvent {
    /// Playback was handed to the backend thread.
    Started {
        /// Title that was requested.
        title: String,
    },
    /// The backend thread finished (player exited or failed).
    Finished {
        /// Title that was requested.
        title: String,
        /// Human-readable outcome (`Ok` or the backend error).
        outcome: String,
    },
}

/// Serializes the environment-scrubbed parse window in [`play`]: only one
/// playback thread may be inside `Cli::try_parse_from` at a time, so
/// concurrent plays cannot interleave their save/remove/restore of the
/// `PLAYR_*` variables.
static PARSE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Temporarily removes named environment variables, restoring their saved
/// values on drop.
///
/// This is a parse-window guard only: it lives solely around
/// `Cli::try_parse_from` and is dropped (restoring the environment) before
/// `crate::run` executes, so playback itself runs with the ambient
/// environment untouched. Concurrent GUI plays are serialized at parse
/// time by [`PARSE_LOCK`]; a residual race remains if some other thread
/// reads these variables during the parse window — accepted and
/// documented here, as the window is brief and the variables only feed
/// this parse.
struct EnvGuard {
    /// Saved `(name, previous value)` pairs, in removal order.
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl EnvGuard {
    /// Save and remove each named variable; [`Drop`] restores them.
    #[must_use]
    fn removing(names: impl IntoIterator<Item = &'static str>) -> Self {
        let saved = names
            .into_iter()
            .map(|name| {
                let value = std::env::var_os(name);
                std::env::remove_var(name);
                (name, value)
            })
            .collect();
        Self { saved }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (name, value) in &self.saved {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }
}

/// Start playback on a dedicated thread. Returns immediately; completion is
/// reported through `on_done` (called on that thread — marshal back to GPUI
/// via the caller's channel/weak entity).
///
/// UI settings are authoritative over `PLAYR_SUB_LANG`, `PLAYR_SUB_PICK`
/// and `PLAYR_YTDLP` for GUI plays (CLI plays are unchanged): `--ytdlp-bin`
/// is always emitted explicitly, and the parse runs under a process-wide
/// parse lock with an environment guard that hides `PLAYR_SUB_PICK` (the
/// UI has no sub-pick setting) and — only when the request carries no
/// subtitle language — `PLAYR_SUB_LANG`, restoring both before
/// `crate::run` runs.
pub fn play(request: PlayRequest, on_done: impl FnOnce(PlaybackEvent) + Send + 'static) {
    thread::spawn(move || {
        let title = request.title.clone();
        let mut argv: Vec<String> = vec!["playr".to_string()];
        if let Some(player) = &request.player {
            argv.push("--player".to_string());
            argv.push(player.clone());
        }
        if let Some(cap) = request.quality_cap {
            argv.push("--quality".to_string());
            argv.push(cap.to_string());
        }
        if let Some(lang) = &request.subtitle_lang {
            argv.push("--sub-lang".to_string());
            argv.push(lang.clone());
        }
        // Always explicit, so `PLAYR_YTDLP` cannot override the UI choice
        // (explicit argv beats env in clap); the bare `"yt-dlp"` keeps the
        // managed-copy fallback in `tools::resolve_ytdlp_bin`.
        argv.push("--ytdlp-bin".to_string());
        argv.push(
            request
                .ytdlp_bin
                .clone()
                .unwrap_or_else(|| "yt-dlp".to_string()),
        );
        if let Some(iface) = &request.vpn_iface {
            argv.push("--vpn-iface".to_string());
            argv.push(iface.clone());
        }
        argv.push(request.target.clone());
        // Parse under the lock with the leaking `PLAYR_*` variables hidden;
        // the guard (and lock) drop at the end of this block, restoring
        // the environment before `crate::run` executes.
        let parse_result = {
            let _lock = PARSE_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut scrubbed: Vec<&'static str> = vec!["PLAYR_SUB_PICK"];
            if request.subtitle_lang.is_none() {
                scrubbed.push("PLAYR_SUB_LANG");
            }
            if request.vpn_iface.is_none() {
                scrubbed.push("PLAYR_VPN_IFACE");
            }
            let _guard = EnvGuard::removing(scrubbed);
            Cli::try_parse_from(&argv)
        };
        let outcome = match parse_result {
            Ok(cli) => match crate::run(&cli) {
                Ok(()) => "Finished".to_string(),
                Err(error) => error.to_string(),
            },
            Err(error) => error.to_string(),
        };
        on_done(PlaybackEvent::Finished { title, outcome });
    });
}
