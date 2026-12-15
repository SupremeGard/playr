//! Command-line surface, described once with `clap`'s derive API.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

use crate::media::Height;

/// The parsed command line.
///
/// The flags are independent booleans by design: they mirror the CLI exactly,
/// so grouping them into a bitflag type would only hide the surface.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the flags mirror the CLI exactly; grouping them would hide the surface"
)]
#[derive(Debug, Parser)]
#[command(
    name = "playr",
    version,
    about = "Play a web page, stream URL, media file, or a film found by title",
    long_about = "Play a web page, stream URL, or media file in VLC (default) or any \
                  other player.\n\nWeb pages are resolved to a real stream URL with \
                  yt-dlp first; direct media URLs and local files skip that step.\n\n\
                  Give a plain title instead of a URL and playr checks your local \
                  film folders first, then Knaben, then the torrent indexes YTS and \
                  1337x Movies (the main search engines; the match is played from its magnet \
                  link by the embedded torrent engine), and finally the Internet \
                  Archive film collection, and plays the best match.\n\n\
                  A magnet: link is played by the embedded torrent engine, which \
                  requires a VPN interface unless --allow-no-vpn is given.",
    after_help = "Only use this on content you have the right to watch."
)]
pub struct Cli {
    /// Subcommand; without one, the target is played directly
    #[command(subcommand)]
    pub command: Option<Command>,

    /// URL, stream URL, media file, or title to search for
    #[arg(value_name = "URL_OR_FILE")]
    pub target: Option<String>,

    /// Player command; may include arguments, e.g. "mpv --fs"
    #[arg(short, long, value_name = "CMD", default_value = "vlc", global = true)]
    pub player: String,

    /// Cap the resolution, e.g. 720 or 1080 (default: best available)
    #[arg(short, long, value_name = "HEIGHT", value_parser = crate::media::Height::parse_cap, global = true)]
    pub quality: Option<Height>,

    /// Series season to search for
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..=99), global = true)]
    pub season: Option<u32>,

    /// Series episode to search for (requires --season)
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..=999), requires = "season", global = true)]
    pub episode: Option<u32>,

    /// Continue the most recently watched series at its next verified
    /// episode (from TVMaze; fails instead of guessing when none is verified)
    #[arg(long, global = true)]
    pub next: bool,

    /// Resume the most recently watched title at its saved position
    #[arg(long = "continue", global = true)]
    pub continue_playback: bool,

    /// Play only the audio track
    #[arg(short, long, global = true)]
    pub audio: bool,

    /// Save the media instead of playing it
    #[arg(short, long, global = true)]
    pub download: bool,

    /// Directory for --download (default: current directory)
    #[arg(long, value_name = "DIR", global = true)]
    pub to: Option<PathBuf>,

    /// Print the resolved stream URL and exit
    #[arg(long, global = true)]
    pub print_url: bool,

    /// Serve instead of launching the player (for external consumers
    /// such as the VLC Lua extension): print the playable URL or file
    /// path on line 1 and `PID <n>` on line 2, flush, then (when there
    /// is something to serve) block until SIGTERM/SIGINT and clean up
    /// (session/temp dir removed unless --keep). Direct targets print
    /// the two lines and exit immediately. Conflicts with --download,
    /// --print-url, --list-formats and --pipe.
    #[arg(long, global = true)]
    pub serve: bool,

    /// Show yt-dlp's available formats for the target
    #[arg(short = 'F', long, global = true)]
    pub list_formats: bool,

    /// Stream the download into the player instead of resolving a URL
    #[arg(long, global = true)]
    pub pipe: bool,

    /// Treat the target as a direct media URL; never call yt-dlp
    #[arg(long, global = true)]
    pub no_ytdlp: bool,

    /// Treat a bare word as a file or URL instead of searching for it
    #[arg(long, global = true)]
    pub no_search: bool,

    /// Do not search local film folders; go straight to the catalog
    #[arg(long, global = true)]
    pub no_library: bool,

    /// Do not search the torrent engines (Knaben, YTS, 1337x Movies);
    /// search only the Internet Archive film collection
    #[arg(long, global = true)]
    pub no_torrent: bool,

    /// Allow adult/pornographic titles in title-search results.
    ///
    /// Title search applies a safe filter by default and drops hits
    /// advertising pornographic content (whole-word matches such as
    /// `porn` or `xxx`). This flag disables that filter. The filter
    /// applies even when the query itself names such a term.
    #[arg(long, global = true)]
    pub allow_adult: bool,

    /// Search this directory for local films; repeat for several
    ///
    /// Default: `~/Videos`, `~/Movies`, `~/Downloads`, or the colon-separated
    /// paths in `PLAYR_LIBRARY`.
    #[arg(long, value_name = "DIR", global = true)]
    pub library: Vec<PathBuf>,

    /// Keep the temporary merged file after playback
    #[arg(long, global = true)]
    pub keep: bool,

    /// Show the commands that would run, without running them
    #[arg(short = 'n', long, global = true)]
    pub dry_run: bool,

    /// Increase log verbosity; repeat for more detail
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    pub verbose: u8,

    /// Extra argument passed through to yt-dlp; repeat for each one
    ///
    /// Example: --ytdlp-arg=--cookies-from-browser --ytdlp-arg=chrome
    #[arg(long = "ytdlp-arg", value_name = "ARG", action = clap::ArgAction::Append, global = true)]
    pub ytdlp_args: Vec<String>,

    /// Use cookies from this browser for sites that require a login
    ///
    /// Shortcut for `--ytdlp-arg=--cookies-from-browser --ytdlp-arg=<BROWSER>`.
    #[arg(long, value_name = "BROWSER", global = true)]
    pub cookies: Option<String>,

    /// yt-dlp executable; override for a custom build or a test double
    #[arg(
        long,
        env = "PLAYR_YTDLP",
        default_value = "yt-dlp",
        hide_env_values = true,
        global = true
    )]
    pub ytdlp_bin: String,

    /// Required VPN interface name for magnet links (default: any of
    /// `tun0`, `tun1`, `wg0`, `wg1`, `tailscale0` present in
    /// `/sys/class/net`)
    #[arg(
        long,
        env = "PLAYR_VPN_IFACE",
        value_name = "NAME",
        hide_env_values = true,
        global = true
    )]
    pub vpn_iface: Option<String>,

    /// Play magnet links without a VPN interface (bypasses the
    /// fail-closed VPN gate; your traffic is then not VPN-protected)
    #[arg(long, global = true)]
    pub allow_no_vpn: bool,

    /// In a torrent, play the file whose path contains this text
    /// (case-insensitive; the largest match wins)
    #[arg(long, value_name = "TEXT", global = true)]
    pub torrent_file: Option<String>,

    /// Preferred subtitle language for torrent playback, e.g. `en` or
    /// `pt-BR` (case-insensitive)
    #[arg(
        long = "sub-lang",
        env = "PLAYR_SUB_LANG",
        value_name = "CODE",
        hide_env_values = true,
        global = true
    )]
    pub sub_lang: Option<String>,

    /// Play the Nth subtitle in a torrent (1 = best match, 0 = none);
    /// also the default choice in the interactive subtitle picker
    #[arg(
        long = "sub-pick",
        env = "PLAYR_SUB_PICK",
        value_name = "N",
        hide_env_values = true,
        global = true
    )]
    pub sub_pick: Option<usize>,

    /// Extra arguments appended to the player command
    #[arg(last = true, value_name = "PLAYER_ARGS", global = true)]
    pub player_args: Vec<String>,

    /// GUI-supplied profile selection for history record/resume
    /// (issue #85 S8): `Some("")` = GUI default profile,
    /// `Some(slug)` = named; `None` (real CLI parse) = env-based
    /// resolution. Skipped by clap (never an argv/env flag).
    #[arg(skip)]
    pub profile: Option<String>,
}

/// Subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Search Knaben, YTS and 1337x Movies (then the Internet Archive) and play the best match
    Find(FindArgs),

    /// Ensure a working yt-dlp is available, downloading a managed copy if needed
    Setup,

    /// Print diagnostics for the player, yt-dlp, ffmpeg, VPN, and history path
    Doctor(DoctorArgs),

    /// Show watch history, most recent first
    History(HistoryArgs),

    /// Export or restore a backup of the watch history, watchlist,
    /// settings (without API keys), and search recents
    Backup(BackupArgs),
}

/// Arguments for `playr find`.
#[derive(Debug, Args)]
pub struct FindArgs {
    /// Title or keywords, e.g. playr find "night of the living dead"
    #[arg(required = true, num_args = 1.., value_name = "TITLE")]
    pub query: Vec<String>,

    /// List the matches instead of playing one
    #[arg(long)]
    pub list: bool,

    /// With --list: print matches as JSON (implies --list)
    #[arg(long)]
    pub json: bool,

    /// Play the Nth match (1 is best); use --list to see them
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub pick: Option<u32>,

    /// Serve the picked match instead of playing it (see --serve):
    /// print the URL/file path on line 1 and `PID <n>` on line 2,
    /// flush, then block until SIGTERM/SIGINT when there is something
    /// to serve. Without --pick, the best match is served. The VLC
    /// extension invokes this as `playr find '<q>' --serve-find --pick N`.
    #[arg(long = "serve-find")]
    pub serve_find: bool,
}

/// Arguments for `playr doctor`.
#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// Print diagnostics as JSON
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `playr history`.
#[derive(Debug, Args)]
pub struct HistoryArgs {
    /// Print history as JSON
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `playr backup`.
#[derive(Debug, Args)]
pub struct BackupArgs {
    /// What to do with the backup file
    #[command(subcommand)]
    pub action: BackupAction,
}

/// Backup subcommands.
#[derive(Debug, Subcommand)]
pub enum BackupAction {
    /// Write a backup of the current state files to PATH
    Export(BackupExportArgs),

    /// Restore state files from the backup at PATH
    Import(BackupImportArgs),
}

/// Arguments for `playr backup export`.
#[derive(Debug, Args)]
pub struct BackupExportArgs {
    /// Backup file to write (parent directory is created if needed)
    #[arg(value_name = "PATH")]
    pub path: PathBuf,
}

/// Arguments for `playr backup import`.
#[derive(Debug, Args)]
pub struct BackupImportArgs {
    /// Backup file to restore from
    #[arg(value_name = "PATH")]
    pub path: PathBuf,

    /// Replace state files that already exist (without this flag,
    /// import refuses when a state file it would replace exists)
    #[arg(long)]
    pub force: bool,
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[test]
    fn parses_a_target_and_a_title_search() {
        let cli = Cli::parse_from(["playr", "https://example.com/a.mp4"]);
        assert_eq!(cli.target.as_deref(), Some("https://example.com/a.mp4"));
        assert!(cli.command.is_none());

        let cli = Cli::parse_from(["playr", "find", "night", "of", "the", "living", "dead"]);
        assert!(cli.target.is_none());
        let Some(Command::Find(find)) = cli.command else {
            panic!("expected the find subcommand");
        };
        assert_eq!(find.query, ["night", "of", "the", "living", "dead"]);
    }

    #[test]
    fn setup_and_doctor_parse_as_bare_subcommands() {
        assert!(matches!(
            Cli::parse_from(["playr", "setup"]).command,
            Some(Command::Setup)
        ));
        assert!(matches!(
            Cli::parse_from(["playr", "doctor"]).command,
            Some(Command::Doctor(_))
        ));
        // Global flags still parse around them.
        let cli = Cli::parse_from(["playr", "--player", "mpv", "doctor"]);
        assert!(matches!(cli.command, Some(Command::Doctor(_))));
        assert_eq!(cli.player, "mpv");
    }

    #[test]
    fn doctor_subcommand_parses_with_optional_json_flag() {
        let cli = Cli::parse_from(["playr", "doctor"]);
        assert!(cli.target.is_none());
        let Some(Command::Doctor(doctor)) = &cli.command else {
            panic!("expected the doctor subcommand");
        };
        assert!(!doctor.json);

        let cli = Cli::parse_from(["playr", "doctor", "--json"]);
        let Some(Command::Doctor(doctor)) = cli.command else {
            panic!("expected the doctor subcommand");
        };
        assert!(doctor.json);
    }

    #[test]
    fn history_subcommand_parses_with_optional_json_flag() {
        let cli = Cli::parse_from(["playr", "history"]);
        assert!(cli.target.is_none());
        let Some(Command::History(history)) = &cli.command else {
            panic!("expected the history subcommand");
        };
        assert!(!history.json);

        let cli = Cli::parse_from(["playr", "history", "--json"]);
        let Some(Command::History(history)) = cli.command else {
            panic!("expected the history subcommand");
        };
        assert!(history.json);
    }

    #[test]
    fn season_and_episode_flags_parse_within_range() {
        let cli = Cli::parse_from(["playr", "--season", "2", "--episode", "5", "find", "show"]);
        assert_eq!(cli.season, Some(2));
        assert_eq!(cli.episode, Some(5));
        assert!(Cli::try_parse_from(["playr", "--episode", "5", "find", "show"]).is_err());
        assert!(Cli::try_parse_from(["playr", "--season", "100", "find", "show"]).is_err());
        assert!(Cli::try_parse_from(["playr", "--season", "0", "find", "show"]).is_err());
    }

    #[test]
    fn sub_lang_flag_parses_globally() {
        let cli = Cli::parse_from(["playr", "--sub-lang", "pt-BR", "magnet:?xt=urn:btih:x"]);
        assert_eq!(cli.sub_lang.as_deref(), Some("pt-BR"));
        let cli = Cli::parse_from(["playr", "find", "sintel", "--sub-lang", "en"]);
        assert_eq!(cli.sub_lang.as_deref(), Some("en"));
        let cli = Cli::parse_from(["playr", "https://example.com/a.mp4"]);
        assert_eq!(cli.sub_lang, None);
    }

    #[test]
    fn sub_pick_flag_parses_globally() {
        let cli = Cli::parse_from(["playr", "--sub-pick", "2", "magnet:?xt=urn:btih:x"]);
        assert_eq!(cli.sub_pick, Some(2));
        let cli = Cli::parse_from(["playr", "find", "sintel", "--sub-pick", "2"]);
        assert_eq!(cli.sub_pick, Some(2));
        let cli = Cli::parse_from(["playr", "https://example.com/a.mp4"]);
        assert_eq!(cli.sub_pick, None);
    }

    #[test]
    fn serve_flags_parse_globally_and_on_find() {
        let cli = Cli::parse_from(["playr", "--serve", "magnet:?xt=urn:btih:x"]);
        assert!(cli.serve);
        assert_eq!(cli.target.as_deref(), Some("magnet:?xt=urn:btih:x"));

        // The extension spelling: find subcommand, then --serve-find.
        let cli = Cli::parse_from(["playr", "find", "sintel", "--serve-find", "--pick", "2"]);
        let Some(Command::Find(find)) = cli.command else {
            panic!("expected the find subcommand");
        };
        assert!(find.serve_find);
        assert_eq!(find.pick, Some(2));
        assert!(!cli.serve);

        // --serve-find is find-only: at top level with a target it is
        // an unknown argument (use global --serve there instead).
        assert!(Cli::try_parse_from(["playr", "--serve-find", "sintel"]).is_err());
    }

    #[test]
    fn allow_adult_flag_parses_globally() {
        let cli = Cli::parse_from(["playr", "--allow-adult", "find", "sintel"]);
        assert!(cli.allow_adult);
        let cli = Cli::parse_from(["playr", "find", "sintel", "--allow-adult"]);
        assert!(cli.allow_adult);
        let cli = Cli::parse_from(["playr", "find", "sintel"]);
        assert!(!cli.allow_adult);
    }

    #[test]
    fn backup_subcommand_parses_export_and_import() {
        let cli = Cli::parse_from(["playr", "backup", "export", "playr-backup.json"]);
        assert!(cli.target.is_none());
        let Some(Command::Backup(backup)) = cli.command else {
            panic!("expected the backup subcommand");
        };
        let BackupAction::Export(export) = backup.action else {
            panic!("expected the export action");
        };
        assert_eq!(export.path, PathBuf::from("playr-backup.json"));

        let cli = Cli::parse_from(["playr", "backup", "import", "playr-backup.json"]);
        let Some(Command::Backup(backup)) = cli.command else {
            panic!("expected the backup subcommand");
        };
        let BackupAction::Import(import) = backup.action else {
            panic!("expected the import action");
        };
        assert_eq!(import.path, PathBuf::from("playr-backup.json"));
        assert!(!import.force);

        let cli = Cli::parse_from(["playr", "backup", "import", "playr-backup.json", "--force"]);
        let Some(Command::Backup(backup)) = cli.command else {
            panic!("expected the backup subcommand");
        };
        let BackupAction::Import(import) = backup.action else {
            panic!("expected the import action");
        };
        assert!(import.force);

        // The action and its PATH are both required.
        assert!(Cli::try_parse_from(["playr", "backup"]).is_err());
        assert!(Cli::try_parse_from(["playr", "backup", "export"]).is_err());
        assert!(Cli::try_parse_from(["playr", "backup", "import"]).is_err());
    }

    #[test]
    fn cli_profile_defaults_to_none_when_parsing() {
        let cli = Cli::parse_from(["playr", "https://example.com/a.mp4"]);
        assert_eq!(cli.profile, None);
        let cli = Cli::parse_from(["playr", "find", "sintel"]);
        assert_eq!(cli.profile, None);
    }

    #[test]
    fn find_accepts_playback_flags_after_the_subcommand() {
        let cli = Cli::parse_from(["playr", "find", "sintel", "-q", "720", "--list"]);
        assert_eq!(cli.quality, Height::new(720));
        let Some(Command::Find(find)) = cli.command else {
            panic!("expected the find subcommand");
        };
        assert!(find.list);
    }
}
