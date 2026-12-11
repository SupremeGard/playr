//! Subprocess wrapper around the player (VLC by default).

use std::path::Path;
use std::process::Command;
use std::str::FromStr;

use crate::error::{Error, Result};
use crate::util::{command_exists, describe};

/// A player command line: executable plus any fixed arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    bin: String,
    args: Vec<String>,
}

impl Player {
    /// Parse a `--player` value such as `vlc` or `"mpv --fs --vo=gpu"`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::EmptyPlayer`] when `spec` contains no executable name.
    ///
    /// # Examples
    ///
    /// ```
    /// use playr::player::Player;
    ///
    /// let player = Player::parse("mpv --fs")?;
    /// assert_eq!(player.bin(), "mpv");
    /// # Ok::<(), playr::Error>(())
    /// ```
    pub fn parse(spec: &str) -> Result<Self> {
        spec.parse()
    }

    /// Executable name, for messages.
    #[must_use]
    pub fn bin(&self) -> &str {
        &self.bin
    }

    /// Fail early with a helpful message when the player is not on `PATH`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::PlayerMissing`] when the executable is not resolvable.
    pub fn ensure_installed(&self) -> Result<()> {
        if command_exists(&self.bin) {
            Ok(())
        } else {
            Err(Error::PlayerMissing(self.bin.clone()))
        }
    }

    /// Build the command for a concrete target.
    #[must_use]
    pub fn build(&self, target: &str, extra: &[String], audio: bool) -> Command {
        self.build_with_subtitle(target, extra, audio, None)
    }

    /// Build the command for a concrete target, optionally with an
    /// external subtitle passed as `--sub-file` (supported by vlc
    /// and mpv).
    #[must_use]
    pub fn build_with_subtitle(
        &self,
        target: &str,
        extra: &[String],
        audio: bool,
        subtitle: Option<&Path>,
    ) -> Command {
        let mut command = self.base(audio, subtitle);
        command.args(extra).arg(target);
        command
    }

    /// Build the command that reads the media from stdin, for `--pipe`.
    #[must_use]
    pub fn build_stdin(&self, extra: &[String], audio: bool) -> Command {
        let mut command = self.base(audio, None);
        command.args(extra).arg("-");
        command
    }

    /// Run the player and wait for it to finish.
    ///
    /// # Errors
    ///
    /// Returns [`Error::PlayerMissing`] when the executable cannot be spawned
    /// and [`Error::PlayerFailed`] when it exits non-zero; other spawn
    /// failures surface as [`Error::Io`].
    pub fn play(&self, target: &str, extra: &[String], audio: bool, dry_run: bool) -> Result<()> {
        self.play_with_subtitle(target, extra, audio, dry_run, None)
    }

    /// Run the player and wait for it to finish, optionally showing
    /// an external subtitle file via `--sub-file`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::PlayerMissing`] when the executable cannot be spawned
    /// and [`Error::PlayerFailed`] when it exits non-zero; other spawn
    /// failures surface as [`Error::Io`].
    pub fn play_with_subtitle(
        &self,
        target: &str,
        extra: &[String],
        audio: bool,
        dry_run: bool,
        subtitle: Option<&Path>,
    ) -> Result<()> {
        let mut command = self.build_with_subtitle(target, extra, audio, subtitle);
        self.run(&mut command, dry_run)
    }

    fn base(&self, audio: bool, subtitle: Option<&Path>) -> Command {
        let mut command = Command::new(&self.bin);
        command.args(&self.args);

        // VLC should exit when playback ends so temporary files can be
        // cleaned up. cvlc and vlc both match.
        if self.bin.ends_with("vlc") {
            command.arg("--play-and-exit");
        }
        if self.bin.ends_with("mpv") && audio {
            command.arg("--no-video");
        }
        if let Some(subtitle) = subtitle {
            command.arg("--sub-file").arg(subtitle);
        }
        command
    }

    fn run(&self, command: &mut Command, dry_run: bool) -> Result<()> {
        if dry_run {
            println!("{}", describe(command));
            return Ok(());
        }

        let status = command.status().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::PlayerMissing(self.bin.clone())
            } else {
                Error::Io(error)
            }
        })?;

        if status.success() {
            Ok(())
        } else {
            Err(Error::PlayerFailed {
                player: self.bin.clone(),
                status: status.to_string(),
            })
        }
    }
}

impl FromStr for Player {
    type Err = Error;

    /// Parse a `--player` value; see [`Player::parse`].
    fn from_str(spec: &str) -> Result<Self> {
        let mut parts = spec.split_whitespace();
        let bin = parts.next().ok_or(Error::EmptyPlayer)?;
        Ok(Self {
            bin: bin.to_string(),
            args: parts.map(ToOwned::to_owned).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_player_with_arguments() {
        let player = Player::parse("mpv --vo=null --fs").expect("valid spec");
        assert_eq!(player.bin(), "mpv");
        assert_eq!(player.args, vec!["--vo=null", "--fs"]);
    }

    #[test]
    fn rejects_empty_player() {
        assert!(Player::parse("   ").is_err());
    }

    #[test]
    fn parses_via_from_str_too() {
        let player: Player = "mpv --fs".parse().expect("valid spec");
        assert_eq!(player, Player::parse("mpv --fs").expect("valid spec"));
        assert!("  ".parse::<Player>().is_err());
    }

    #[test]
    fn adds_vlc_play_and_exit() {
        let player = Player::parse("vlc").expect("valid spec");
        let args = describe(&player.build("media.mp4", &[], false));
        assert!(args.contains("--play-and-exit"));
        assert!(args.ends_with("media.mp4"));
    }

    #[test]
    fn build_with_subtitle_adds_sub_file_and_build_omits_it() {
        let subtitle = Path::new("/tmp/session/subtitle.srt");
        for spec in ["vlc", "mpv"] {
            let player = Player::parse(spec).expect("valid spec");
            let with_sub =
                describe(&player.build_with_subtitle("media.mkv", &[], false, Some(subtitle)));
            assert!(with_sub.contains("--sub-file"), "{spec}: {with_sub}");
            assert!(with_sub.contains("subtitle.srt"), "{spec}: {with_sub}");
            let without = describe(&player.build("media.mkv", &[], false));
            assert!(!without.contains("--sub-file"), "{spec}: {without}");
        }
    }

    #[test]
    fn audio_disables_mpv_video() {
        let player = Player::parse("mpv").expect("valid spec");
        let args = describe(&player.build("media.m4a", &["--fs".to_string()], true));
        assert!(args.contains("--no-video"));
        assert!(args.contains("--fs"));
    }
}
