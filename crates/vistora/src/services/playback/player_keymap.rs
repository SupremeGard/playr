use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::{Map, Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ShortcutGroup {
    Playback,
    Seeking,
    EpisodesAndBookmarks,
    TracksAndEffects,
    Capture,
    Interface,
}

impl ShortcutGroup {
    pub(crate) const ALL: [Self; 6] = [
        Self::Playback,
        Self::Seeking,
        Self::EpisodesAndBookmarks,
        Self::TracksAndEffects,
        Self::Capture,
        Self::Interface,
    ];

    #[must_use]
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Playback => "Playback",
            Self::Seeking => "Seeking",
            Self::EpisodesAndBookmarks => "Episodes & bookmarks",
            Self::TracksAndEffects => "Tracks & effects",
            Self::Capture => "Capture",
            Self::Interface => "Interface",
        }
    }

    #[must_use]
    pub(crate) const fn slug(self) -> &'static str {
        match self {
            Self::Playback => "playback",
            Self::Seeking => "seeking",
            Self::EpisodesAndBookmarks => "episodes-bookmarks",
            Self::TracksAndEffects => "tracks-effects",
            Self::Capture => "capture",
            Self::Interface => "interface",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum ShortcutAction {
    TogglePlay,
    ShuttleSlower,
    ShuttleReset,
    ShuttleFaster,
    CycleSpeed,
    ToggleRepeatFile,
    ToggleMute,
    VolumeUp,
    VolumeDown,
    ToggleFullscreen,
    ToggleInfo,
    SeekBack,
    SeekForward,
    FrameStepBack,
    FrameStepForward,
    GoToTime,
    PrevChapter,
    NextChapter,
    SeekPercent(u8),
    NextEpisode,
    PrevEpisode,
    AddBookmark,
    ToggleBookmarks,
    ToggleOptions,
    ClearSleepTimer,
    CycleSleepTimerAction,
    ToggleTracks,
    ToggleSubtitles,
    ToggleVideoAdjustments,
    ToggleAudioEffects,
    TakeScreenshot,
    ToggleRecording,
    ShowShortcuts,
}

const DIGIT_KEYS: [&[&str]; 9] = [
    &["1"],
    &["2"],
    &["3"],
    &["4"],
    &["5"],
    &["6"],
    &["7"],
    &["8"],
    &["9"],
];

impl ShortcutAction {
    pub(crate) const ALL: [Self; 41] = [
        Self::TogglePlay,
        Self::ShuttleSlower,
        Self::ShuttleReset,
        Self::ShuttleFaster,
        Self::CycleSpeed,
        Self::ToggleRepeatFile,
        Self::ToggleMute,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::ToggleFullscreen,
        Self::ToggleInfo,
        Self::SeekBack,
        Self::SeekForward,
        Self::FrameStepBack,
        Self::FrameStepForward,
        Self::GoToTime,
        Self::PrevChapter,
        Self::NextChapter,
        Self::SeekPercent(1),
        Self::SeekPercent(2),
        Self::SeekPercent(3),
        Self::SeekPercent(4),
        Self::SeekPercent(5),
        Self::SeekPercent(6),
        Self::SeekPercent(7),
        Self::SeekPercent(8),
        Self::SeekPercent(9),
        Self::NextEpisode,
        Self::PrevEpisode,
        Self::AddBookmark,
        Self::ToggleBookmarks,
        Self::ToggleOptions,
        Self::ClearSleepTimer,
        Self::CycleSleepTimerAction,
        Self::ToggleTracks,
        Self::ToggleSubtitles,
        Self::ToggleVideoAdjustments,
        Self::ToggleAudioEffects,
        Self::TakeScreenshot,
        Self::ToggleRecording,
        Self::ShowShortcuts,
    ];

    #[must_use]
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "seek_percent_10" => Self::SeekPercent(1),
            "seek_percent_20" => Self::SeekPercent(2),
            "seek_percent_30" => Self::SeekPercent(3),
            "seek_percent_40" => Self::SeekPercent(4),
            "seek_percent_50" => Self::SeekPercent(5),
            "seek_percent_60" => Self::SeekPercent(6),
            "seek_percent_70" => Self::SeekPercent(7),
            "seek_percent_80" => Self::SeekPercent(8),
            "seek_percent_90" => Self::SeekPercent(9),
            "toggle_play" => Self::TogglePlay,
            "shuttle_slower" => Self::ShuttleSlower,
            "shuttle_reset" => Self::ShuttleReset,
            "shuttle_faster" => Self::ShuttleFaster,
            "cycle_speed" => Self::CycleSpeed,
            "toggle_repeat_file" => Self::ToggleRepeatFile,
            "toggle_mute" => Self::ToggleMute,
            "volume_up" => Self::VolumeUp,
            "volume_down" => Self::VolumeDown,
            "toggle_fullscreen" => Self::ToggleFullscreen,
            "toggle_info" => Self::ToggleInfo,
            "seek_back" => Self::SeekBack,
            "seek_forward" => Self::SeekForward,
            "frame_step_back" => Self::FrameStepBack,
            "frame_step_forward" => Self::FrameStepForward,
            "go_to_time" => Self::GoToTime,
            "prev_chapter" => Self::PrevChapter,
            "next_chapter" => Self::NextChapter,
            "next_episode" => Self::NextEpisode,
            "prev_episode" => Self::PrevEpisode,
            "add_bookmark" => Self::AddBookmark,
            "toggle_bookmarks" => Self::ToggleBookmarks,
            "toggle_options" => Self::ToggleOptions,
            "clear_sleep_timer" => Self::ClearSleepTimer,
            "cycle_sleep_timer_action" => Self::CycleSleepTimerAction,
            "toggle_tracks" => Self::ToggleTracks,
            "toggle_subtitles" => Self::ToggleSubtitles,
            "toggle_video_adjustments" => Self::ToggleVideoAdjustments,
            "toggle_audio_effects" => Self::ToggleAudioEffects,
            "take_screenshot" => Self::TakeScreenshot,
            "toggle_recording" => Self::ToggleRecording,
            "show_shortcuts" => Self::ShowShortcuts,
            _ => return None,
        })
    }

    #[must_use]
    pub(crate) fn id(self) -> String {
        match self {
            Self::SeekPercent(digit) => format!("seek_percent_{}", digit * 10),
            _ => self.static_id().to_string(),
        }
    }

    const fn static_id(self) -> &'static str {
        match self {
            Self::TogglePlay => "toggle_play",
            Self::ShuttleSlower => "shuttle_slower",
            Self::ShuttleReset => "shuttle_reset",
            Self::ShuttleFaster => "shuttle_faster",
            Self::CycleSpeed => "cycle_speed",
            Self::ToggleRepeatFile => "toggle_repeat_file",
            Self::ToggleMute => "toggle_mute",
            Self::VolumeUp => "volume_up",
            Self::VolumeDown => "volume_down",
            Self::ToggleFullscreen => "toggle_fullscreen",
            Self::ToggleInfo => "toggle_info",
            Self::SeekBack => "seek_back",
            Self::SeekForward => "seek_forward",
            Self::FrameStepBack => "frame_step_back",
            Self::FrameStepForward => "frame_step_forward",
            Self::GoToTime => "go_to_time",
            Self::PrevChapter => "prev_chapter",
            Self::NextChapter => "next_chapter",
            Self::SeekPercent(_) => "seek_percent",
            Self::NextEpisode => "next_episode",
            Self::PrevEpisode => "prev_episode",
            Self::AddBookmark => "add_bookmark",
            Self::ToggleBookmarks => "toggle_bookmarks",
            Self::ToggleOptions => "toggle_options",
            Self::ClearSleepTimer => "clear_sleep_timer",
            Self::CycleSleepTimerAction => "cycle_sleep_timer_action",
            Self::ToggleTracks => "toggle_tracks",
            Self::ToggleSubtitles => "toggle_subtitles",
            Self::ToggleVideoAdjustments => "toggle_video_adjustments",
            Self::ToggleAudioEffects => "toggle_audio_effects",
            Self::TakeScreenshot => "take_screenshot",
            Self::ToggleRecording => "toggle_recording",
            Self::ShowShortcuts => "show_shortcuts",
        }
    }

    #[must_use]
    pub(crate) fn label(self) -> String {
        match self {
            Self::SeekPercent(digit) => format!("Seek to {}%", digit * 10),
            _ => self.static_label().to_string(),
        }
    }

    const fn static_label(self) -> &'static str {
        match self {
            Self::TogglePlay => "Play / pause",
            Self::ShuttleSlower => "Shuttle slower",
            Self::ShuttleReset => "Shuttle reset",
            Self::ShuttleFaster => "Shuttle faster",
            Self::CycleSpeed => "Cycle playback speed",
            Self::ToggleRepeatFile => "Repeat file",
            Self::ToggleMute => "Mute / unmute",
            Self::VolumeUp => "Volume up",
            Self::VolumeDown => "Volume down",
            Self::ToggleFullscreen => "Fullscreen",
            Self::ToggleInfo => "Media information",
            Self::SeekBack => "Seek back",
            Self::SeekForward => "Seek forward",
            Self::FrameStepBack => "Frame step back",
            Self::FrameStepForward => "Frame step forward",
            Self::GoToTime => "Go to time",
            Self::PrevChapter => "Previous chapter",
            Self::NextChapter => "Next chapter",
            Self::SeekPercent(_) => "Seek percent",
            Self::NextEpisode => "Next episode",
            Self::PrevEpisode => "Previous episode",
            Self::AddBookmark => "Add bookmark",
            Self::ToggleBookmarks => "Bookmarks",
            Self::ToggleOptions => "Playback options",
            Self::ClearSleepTimer => "Clear sleep timer",
            Self::CycleSleepTimerAction => "Switch sleep timer action",
            Self::ToggleTracks => "Audio & subtitles",
            Self::ToggleSubtitles => "Subtitles on / off",
            Self::ToggleVideoAdjustments => "Video adjustments",
            Self::ToggleAudioEffects => "Audio effects",
            Self::TakeScreenshot => "Save screenshot",
            Self::ToggleRecording => "Toggle recording",
            Self::ShowShortcuts => "Keyboard shortcuts",
        }
    }

    #[must_use]
    pub(crate) const fn group(self) -> ShortcutGroup {
        match self {
            Self::TogglePlay
            | Self::ShuttleSlower
            | Self::ShuttleReset
            | Self::ShuttleFaster
            | Self::CycleSpeed
            | Self::ToggleRepeatFile
            | Self::ToggleMute
            | Self::VolumeUp
            | Self::VolumeDown
            | Self::ToggleFullscreen
            | Self::ToggleInfo => ShortcutGroup::Playback,
            Self::SeekBack
            | Self::SeekForward
            | Self::FrameStepBack
            | Self::FrameStepForward
            | Self::GoToTime
            | Self::PrevChapter
            | Self::NextChapter
            | Self::SeekPercent(_) => ShortcutGroup::Seeking,
            Self::NextEpisode
            | Self::PrevEpisode
            | Self::AddBookmark
            | Self::ToggleBookmarks
            | Self::ToggleOptions
            | Self::ClearSleepTimer
            | Self::CycleSleepTimerAction => ShortcutGroup::EpisodesAndBookmarks,
            Self::ToggleTracks
            | Self::ToggleSubtitles
            | Self::ToggleVideoAdjustments
            | Self::ToggleAudioEffects => ShortcutGroup::TracksAndEffects,
            Self::TakeScreenshot | Self::ToggleRecording => ShortcutGroup::Capture,
            Self::ShowShortcuts => ShortcutGroup::Interface,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum ShortcutPreset {
    #[default]
    Vistora,
    Mpv,
    Vlc,
}

impl ShortcutPreset {
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Vistora => "default",
            Self::Mpv => "mpv",
            Self::Vlc => "vlc",
        }
    }

    #[must_use]
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "default" | "vistora" => Some(Self::Vistora),
            "mpv" => Some(Self::Mpv),
            "vlc" => Some(Self::Vlc),
            _ => None,
        }
    }

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Vistora => "Vistora default",
            Self::Mpv => "mpv-inspired",
            Self::Vlc => "VLC-inspired",
        }
    }

    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Vistora => Self::Mpv,
            Self::Mpv => Self::Vlc,
            Self::Vlc => Self::Vistora,
        }
    }

    #[must_use]
    pub(crate) fn default_keys(self, action: ShortcutAction) -> Vec<&'static str> {
        let override_keys: Option<&'static [&'static str]> = match (self, action) {
            (Self::Mpv, ShortcutAction::TogglePlay) => Some(&["space", "p"]),
            (Self::Mpv, ShortcutAction::CycleSpeed) => Some(&["[", "]"]),
            (Self::Mpv, ShortcutAction::FrameStepBack) => Some(&[","]),
            (Self::Mpv, ShortcutAction::FrameStepForward) => Some(&["."]),
            (Self::Mpv, ShortcutAction::PrevEpisode) => Some(&["shift-,"]),
            (Self::Mpv, ShortcutAction::NextEpisode) => Some(&["shift-."]),
            (Self::Mpv, ShortcutAction::TakeScreenshot) => Some(&["s"]),
            (Self::Mpv | Self::Vlc, ShortcutAction::ToggleSubtitles) => Some(&["v"]),
            (Self::Vlc, ShortcutAction::ShuttleSlower) => Some(&["-"]),
            (Self::Vlc, ShortcutAction::ShuttleReset) => Some(&["="]),
            (Self::Vlc, ShortcutAction::ShuttleFaster) => Some(&["+"]),
            (Self::Vlc, ShortcutAction::CycleSpeed) => Some(&[",", "."]),
            (Self::Vlc, ShortcutAction::FrameStepBack) => Some(&["shift-e"]),
            (Self::Vlc, ShortcutAction::FrameStepForward) => Some(&["e"]),
            (Self::Vlc, ShortcutAction::GoToTime) => Some(&["ctrl-t"]),
            (Self::Vlc, ShortcutAction::TakeScreenshot) => Some(&["shift-s"]),
            _ => None,
        };
        if let Some(keys) = override_keys {
            return keys.to_vec();
        }
        match action {
            ShortcutAction::TogglePlay => vec!["space"],
            ShortcutAction::ShuttleSlower => vec!["j"],
            ShortcutAction::ShuttleReset => vec!["k"],
            ShortcutAction::ShuttleFaster => vec!["l"],
            ShortcutAction::CycleSpeed => vec![",", ".", "shift-,", "shift-."],
            ShortcutAction::ToggleMute => vec!["m"],
            ShortcutAction::VolumeUp => vec!["up"],
            ShortcutAction::VolumeDown => vec!["down"],
            ShortcutAction::ToggleFullscreen => vec!["f"],
            ShortcutAction::ToggleInfo => vec!["i"],
            ShortcutAction::SeekBack => vec!["left"],
            ShortcutAction::SeekForward => vec!["right"],
            ShortcutAction::FrameStepBack => vec!["shift-left"],
            ShortcutAction::FrameStepForward => vec!["shift-right"],
            ShortcutAction::GoToTime => vec!["g"],
            ShortcutAction::PrevChapter => vec!["pageup"],
            ShortcutAction::NextChapter => vec!["pagedown"],
            ShortcutAction::SeekPercent(digit) => {
                if (1..=9).contains(&digit) {
                    DIGIT_KEYS[usize::from(digit - 1)].to_vec()
                } else {
                    Vec::new()
                }
            }
            ShortcutAction::NextEpisode => vec!["n"],
            ShortcutAction::PrevEpisode => vec!["p"],
            ShortcutAction::AddBookmark => vec!["shift-b"],
            ShortcutAction::ShowShortcuts => vec!["?"],
            ShortcutAction::ToggleRepeatFile
            | ShortcutAction::ToggleBookmarks
            | ShortcutAction::ToggleOptions
            | ShortcutAction::ClearSleepTimer
            | ShortcutAction::CycleSleepTimerAction
            | ShortcutAction::ToggleTracks
            | ShortcutAction::ToggleSubtitles
            | ShortcutAction::ToggleVideoAdjustments
            | ShortcutAction::ToggleAudioEffects
            | ShortcutAction::TakeScreenshot
            | ShortcutAction::ToggleRecording => Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShortcutRejection {
    Invalid,
    Reserved(&'static str),
}

impl ShortcutRejection {
    #[must_use]
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::Invalid => "That key combination is not supported",
            Self::Reserved(reason) => reason,
        }
    }
}

impl fmt::Display for ShortcutRejection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeyModifiers(u8);

impl KeyModifiers {
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const CTRL: Self = Self(1);
    pub(crate) const ALT: Self = Self(2);
    pub(crate) const SHIFT: Self = Self(4);
    pub(crate) const PLATFORM: Self = Self(8);
    pub(crate) const FUNCTION: Self = Self(16);

    #[must_use]
    pub(crate) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub(crate) const fn with(self, flag: Self, enabled: bool) -> Self {
        if enabled { self.union(flag) } else { self }
    }

    const fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 != 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "true/false modifier flags mirror the platform keystroke modifier state"
)]
pub(crate) struct KeyChord {
    pub(crate) ctrl: bool,
    pub(crate) alt: bool,
    pub(crate) shift: bool,
    pub(crate) platform: bool,
    pub(crate) function: bool,
    pub(crate) key: String,
}

fn normalize_key(raw: &str, shift: &mut bool) -> Option<String> {
    if raw == " " {
        return Some("space".to_string());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() == 1 {
        let character = trimmed.chars().next()?;
        if character.is_ascii_uppercase() {
            *shift = true;
        }
    }
    let mut key = trimmed.to_ascii_lowercase();
    key = match key.as_str() {
        "comma" => ",".to_string(),
        "period" | "dot" => ".".to_string(),
        "slash" => "/".to_string(),
        "minus" => "-".to_string(),
        "equal" | "equals" => "=".to_string(),
        "spacebar" => "space".to_string(),
        "arrowup" => "up".to_string(),
        "arrowdown" => "down".to_string(),
        "arrowleft" => "left".to_string(),
        "arrowright" => "right".to_string(),
        "pgup" => "pageup".to_string(),
        "pgdn" => "pagedown".to_string(),
        "esc" => "escape".to_string(),
        "return" => "enter".to_string(),
        "del" => "delete".to_string(),
        _ => key,
    };
    if let Some((base, _symbol_shift)) = shifted_symbol(&key) {
        key = base.to_string();
        *shift = true;
    }
    if key.is_empty() || key.chars().count() > 16 {
        return None;
    }
    if matches!(
        key.as_str(),
        "shift"
            | "control"
            | "ctrl"
            | "alt"
            | "option"
            | "platform"
            | "cmd"
            | "command"
            | "super"
            | "win"
            | "meta"
            | "fn"
            | "function"
    ) {
        return None;
    }
    if key.chars().count() == 1 {
        return Some(key);
    }
    if is_named_key(&key) {
        return Some(key);
    }
    None
}

fn is_named_key(key: &str) -> bool {
    matches!(
        key,
        "space"
            | "escape"
            | "tab"
            | "enter"
            | "backspace"
            | "delete"
            | "insert"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
            | "left"
            | "right"
            | "up"
            | "down"
            | "capslock"
            | "printscreen"
            | "pause"
            | "menu"
    ) || is_function_key(key)
}

fn is_function_key(key: &str) -> bool {
    let Some(digits) = key.strip_prefix('f') else {
        return false;
    };
    if digits.is_empty() || digits.starts_with('0') || digits.len() > 2 {
        return false;
    }
    let Ok(number) = digits.parse::<u8>() else {
        return false;
    };
    (1..=24).contains(&number)
}

fn shifted_symbol(key: &str) -> Option<(&'static str, bool)> {
    Some(match key {
        "?" => ("/", true),
        "<" => (",", true),
        ">" => (".", true),
        "!" => ("1", true),
        "@" => ("2", true),
        "#" => ("3", true),
        "$" => ("4", true),
        "%" => ("5", true),
        "^" => ("6", true),
        "&" => ("7", true),
        "*" => ("8", true),
        "(" => ("9", true),
        ")" => ("0", true),
        "_" => ("-", true),
        "+" => ("=", true),
        ":" => (";", true),
        "\"" => ("'", true),
        "{" => ("[", true),
        "}" => ("]", true),
        "|" => ("\\", true),
        "~" => ("`", true),
        _ => return None,
    })
}

impl KeyChord {
    #[must_use]
    pub(crate) fn from_parts(key: &str, modifiers: KeyModifiers) -> Option<Self> {
        let mut shift = modifiers.contains(KeyModifiers::SHIFT);
        let key = normalize_key(key, &mut shift)?;
        Some(Self {
            ctrl: modifiers.contains(KeyModifiers::CTRL),
            alt: modifiers.contains(KeyModifiers::ALT),
            shift,
            platform: modifiers.contains(KeyModifiers::PLATFORM),
            function: modifiers.contains(KeyModifiers::FUNCTION),
            key,
        })
    }

    pub(crate) fn parse(raw: &str) -> Result<Self, ShortcutRejection> {
        let source = if raw == " " { "space" } else { raw.trim() };
        if source.is_empty() {
            return Err(ShortcutRejection::Invalid);
        }
        let mut modifiers = KeyModifiers::NONE;
        let mut rest = source;
        while let Some((prefix, after)) = rest.split_once('-') {
            let recognized = match prefix.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => {
                    modifiers = modifiers.union(KeyModifiers::CTRL);
                    true
                }
                "alt" | "option" => {
                    modifiers = modifiers.union(KeyModifiers::ALT);
                    true
                }
                "shift" => {
                    modifiers = modifiers.union(KeyModifiers::SHIFT);
                    true
                }
                "cmd" | "command" | "super" | "win" | "meta" | "platform" => {
                    modifiers = modifiers.union(KeyModifiers::PLATFORM);
                    true
                }
                "fn" | "function" => {
                    modifiers = modifiers.union(KeyModifiers::FUNCTION);
                    true
                }
                _ => false,
            };
            if !recognized {
                break;
            }
            rest = after;
        }
        let chord = Self::from_parts(rest, modifiers).ok_or(ShortcutRejection::Invalid)?;
        chord.validate_for_binding()?;
        Ok(chord)
    }

    pub(crate) fn validate_for_binding(&self) -> Result<(), ShortcutRejection> {
        let unmodified = !(self.ctrl || self.alt || self.shift || self.platform || self.function);
        if self.key == "/" && unmodified {
            return Err(ShortcutRejection::Reserved(
                "Slash opens the header search outside fullscreen",
            ));
        }
        match self.key.as_str() {
            "escape" => {
                return Err(ShortcutRejection::Reserved(
                    "Escape closes dialogs and returns focus",
                ));
            }
            "tab" => {
                return Err(ShortcutRejection::Reserved(
                    "Tab moves keyboard focus between controls",
                ));
            }
            "enter" => {
                return Err(ShortcutRejection::Reserved(
                    "Enter activates the focused control",
                ));
            }
            "backspace" => {
                return Err(ShortcutRejection::Reserved("Backspace edits text inputs"));
            }
            _ => {}
        }
        let primary_modifier = self.ctrl || self.platform;
        if primary_modifier {
            match self.key.as_str() {
                "c" | "v" | "x" | "a" | "z" | "y" => {
                    return Err(ShortcutRejection::Reserved(
                        "Clipboard, selection, and undo shortcuts stay reserved for text editing",
                    ));
                }
                "q" => {
                    return Err(ShortcutRejection::Reserved(
                        "Quit is reserved at the application level",
                    ));
                }
                "k" => {
                    return Err(ShortcutRejection::Reserved(
                        "The command palette shortcut stays reserved",
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    #[must_use]
    pub(crate) fn canonical(&self) -> String {
        let mut output = String::new();
        for (enabled, token) in [
            (self.ctrl, "ctrl"),
            (self.alt, "alt"),
            (self.shift, "shift"),
            (self.platform, "cmd"),
            (self.function, "fn"),
        ] {
            if enabled {
                output.push_str(token);
                output.push('-');
            }
        }
        output.push_str(&self.key);
        output
    }

    #[must_use]
    pub(crate) fn label(&self) -> String {
        let symbol = if self.shift {
            shifted_label(&self.key)
        } else {
            None
        };
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".to_string());
        }
        if self.alt {
            parts.push("Alt".to_string());
        }
        if self.platform {
            parts.push("Cmd".to_string());
        }
        if self.function {
            parts.push("Fn".to_string());
        }
        if self.shift && symbol.is_none() {
            parts.push("Shift".to_string());
        }
        parts.push(symbol.unwrap_or_else(|| key_label(&self.key)));
        parts.join("+")
    }
}

fn shifted_label(key: &str) -> Option<String> {
    Some(
        match key {
            "/" => "?",
            "," => "<",
            "." => ">",
            "1" => "!",
            "2" => "@",
            "3" => "#",
            "4" => "$",
            "5" => "%",
            "6" => "^",
            "7" => "&",
            "8" => "*",
            "9" => "(",
            "0" => ")",
            "-" => "_",
            "=" => "+",
            ";" => ":",
            "'" => "\"",
            "[" => "{",
            "]" => "}",
            "\\" => "|",
            "`" => "~",
            _ => return None,
        }
        .to_string(),
    )
}

fn key_label(key: &str) -> String {
    match key {
        "space" => "Space".to_string(),
        "escape" => "Esc".to_string(),
        "tab" => "Tab".to_string(),
        "enter" => "Enter".to_string(),
        "backspace" => "Backspace".to_string(),
        "delete" => "Delete".to_string(),
        "insert" => "Insert".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "pageup" => "Page Up".to_string(),
        "pagedown" => "Page Down".to_string(),
        "left" => "←".to_string(),
        "right" => "→".to_string(),
        "up" => "↑".to_string(),
        "down" => "↓".to_string(),
        _ if key.chars().count() == 1 => key.to_ascii_uppercase(),
        _ => key.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RebindOutcome {
    pub(crate) chord: KeyChord,
    pub(crate) displaced: Vec<ShortcutAction>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShortcutSettings {
    preset: ShortcutPreset,
    bindings: BTreeMap<ShortcutAction, Vec<KeyChord>>,
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self::for_preset(ShortcutPreset::Vistora)
    }
}

impl ShortcutSettings {
    #[must_use]
    pub(crate) fn for_preset(preset: ShortcutPreset) -> Self {
        let mut bindings = BTreeMap::new();
        for action in ShortcutAction::ALL {
            let chords = preset
                .default_keys(action)
                .into_iter()
                .filter_map(|raw| KeyChord::parse(raw).ok())
                .collect();
            bindings.insert(action, chords);
        }
        Self { preset, bindings }
    }

    #[cfg(test)]
    pub(crate) fn insert_raw_binding_for_test(
        &mut self,
        action: ShortcutAction,
        chords: Vec<KeyChord>,
    ) {
        self.bindings.insert(action, chords);
    }

    #[must_use]
    pub(crate) const fn preset(&self) -> ShortcutPreset {
        self.preset
    }

    #[must_use]
    pub(crate) fn bindings_for(&self, action: ShortcutAction) -> &[KeyChord] {
        self.bindings.get(&action).map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub(crate) fn is_bound(&self, action: ShortcutAction) -> bool {
        !self.bindings_for(action).is_empty()
    }

    #[must_use]
    pub(crate) fn resolve(&self, chord: &KeyChord) -> Option<ShortcutAction> {
        ShortcutAction::ALL.into_iter().find(|action| {
            self.bindings
                .get(action)
                .is_some_and(|chords| chords.contains(chord))
        })
    }

    #[must_use]
    pub(crate) fn sanitized(&self) -> Self {
        let base = Self::for_preset(self.preset);
        let mut used = BTreeSet::new();
        let mut bindings = BTreeMap::new();
        for action in ShortcutAction::ALL {
            let candidate = self
                .bindings
                .get(&action)
                .map_or_else(|| base.bindings_for(action).to_vec(), Clone::clone);
            let mut kept = Vec::new();
            for chord in candidate {
                if chord.validate_for_binding().is_err() {
                    continue;
                }
                if !used.insert(chord.clone()) {
                    continue;
                }
                kept.push(chord);
            }
            bindings.insert(action, kept);
        }
        Self {
            preset: self.preset,
            bindings,
        }
    }

    pub(crate) fn rebind(
        &mut self,
        action: ShortcutAction,
        chord: KeyChord,
    ) -> Result<RebindOutcome, ShortcutRejection> {
        chord.validate_for_binding()?;
        let mut displaced = Vec::new();
        for other in ShortcutAction::ALL {
            if other == action {
                continue;
            }
            if let Some(chords) = self.bindings.get_mut(&other) {
                let before = chords.len();
                chords.retain(|candidate| candidate != &chord);
                if chords.len() != before {
                    displaced.push(other);
                }
            }
        }
        self.bindings.insert(action, vec![chord.clone()]);
        Ok(RebindOutcome { chord, displaced })
    }

    pub(crate) fn unbind(&mut self, action: ShortcutAction) -> bool {
        let had = self.is_bound(action);
        self.bindings.insert(action, Vec::new());
        had
    }

    pub(crate) fn reset_action(&mut self, action: ShortcutAction) -> Vec<ShortcutAction> {
        let default_chords: Vec<KeyChord> = self
            .preset
            .default_keys(action)
            .into_iter()
            .filter_map(|raw| KeyChord::parse(raw).ok())
            .collect();
        let mut displaced = Vec::new();
        for other in ShortcutAction::ALL {
            if other == action {
                continue;
            }
            if let Some(chords) = self.bindings.get_mut(&other) {
                let before = chords.len();
                chords.retain(|candidate| !default_chords.contains(candidate));
                if chords.len() != before {
                    displaced.push(other);
                }
            }
        }
        self.bindings.insert(action, default_chords);
        displaced
    }

    pub(crate) fn reset_all(&mut self) {
        *self = Self::for_preset(self.preset);
    }

    pub(crate) fn select_preset(&mut self, preset: ShortcutPreset) {
        *self = Self::for_preset(preset);
    }

    pub(crate) fn cycle_preset(&mut self) {
        self.select_preset(self.preset.next());
    }

    #[must_use]
    pub(crate) fn to_json_value(&self) -> Value {
        let clean = self.sanitized();
        let mut bindings = Map::new();
        for action in ShortcutAction::ALL {
            let keys: Vec<Value> = clean
                .bindings_for(action)
                .iter()
                .map(|chord| Value::String(chord.canonical()))
                .collect();
            bindings.insert(action.id(), Value::Array(keys));
        }
        json!({
            "preset": clean.preset.as_str(),
            "bindings": Value::Object(bindings),
        })
    }

    #[must_use]
    pub(crate) fn from_json_value(value: Option<&Value>) -> Self {
        let Some(object) = value.and_then(Value::as_object) else {
            return Self::default();
        };
        let preset = object
            .get("preset")
            .and_then(Value::as_str)
            .and_then(ShortcutPreset::parse)
            .unwrap_or_default();
        let mut bindings = BTreeMap::new();
        if let Some(entries) = object.get("bindings").and_then(Value::as_object) {
            for (id, stored) in entries {
                let Some(action) = ShortcutAction::from_id(id) else {
                    continue;
                };
                let Some(list) = stored.as_array() else {
                    continue;
                };
                let mut chords = Vec::new();
                for raw in list.iter().filter_map(Value::as_str) {
                    if let Ok(chord) = KeyChord::parse(raw)
                        && !chords.contains(&chord)
                    {
                        chords.push(chord);
                    }
                }
                bindings.insert(action, chords);
            }
        }
        Self { preset, bindings }.sanitized()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(raw: &str) -> KeyChord {
        KeyChord::parse(raw).unwrap_or_else(|error| panic!("{raw:?} must parse: {error}"))
    }

    #[test]
    fn normalization_accepts_gpui_aliases_and_shifted_symbols() {
        assert_eq!(chord("shift-b").canonical(), "shift-b");
        assert_eq!(chord("B").canonical(), "shift-b");
        assert_eq!(chord("shift-b").label(), "Shift+B");
        assert_eq!(chord("?").canonical(), "shift-/");
        assert_eq!(chord("shift-/").canonical(), "shift-/");
        assert_eq!(chord("?").label(), "?");
        assert_eq!(chord("<").canonical(), "shift-,");
        assert_eq!(chord("<").label(), "<");
        assert_eq!(chord(">").canonical(), "shift-.");
        assert_eq!(chord("+").canonical(), "shift-=");
        assert_eq!(chord("+").label(), "+");
        assert_eq!(chord("ArrowUp").canonical(), "up");
        assert_eq!(chord("comma").canonical(), ",");
        assert_eq!(chord("period").canonical(), ".");
        assert_eq!(chord("shift-arrowleft").canonical(), "shift-left");
        assert_eq!(chord("shift-arrowleft").label(), "Shift+←");
        assert_eq!(chord("ctrl-shift-j").canonical(), "ctrl-shift-j");
        assert_eq!(chord("shift-ctrl-j").canonical(), "ctrl-shift-j");
        assert_eq!(chord("cmd-shift-b").canonical(), "shift-cmd-b");
        assert_eq!(chord("shift-cmd-b").label(), "Cmd+Shift+B");
        assert_eq!(chord("pageup").label(), "Page Up");
        assert_eq!(chord("space").label(), "Space");
        assert_eq!(chord("Space").canonical(), "space");
        assert_eq!(chord(" ").canonical(), "space");
        assert_eq!(chord(" ").label(), "Space");
        assert_eq!(
            KeyChord::from_parts(" ", KeyModifiers::NONE)
                .expect("literal space key normalizes")
                .canonical(),
            "space"
        );
        assert_eq!(chord("f1").canonical(), "f1");
        assert_eq!(chord("f24").canonical(), "f24");
        assert_eq!(chord("ctrl--").canonical(), "ctrl--");
        assert_eq!(chord("-").canonical(), "-");
        assert_eq!(
            KeyChord::from_parts("B", KeyModifiers::SHIFT)
                .expect("uppercase event key normalizes")
                .canonical(),
            "shift-b"
        );
        assert_eq!(
            KeyChord::from_parts(",", KeyModifiers::SHIFT)
                .expect("shifted comma event key normalizes")
                .canonical(),
            "shift-,"
        );
    }

    #[test]
    fn invalid_and_reserved_chords_are_rejected() {
        for raw in [
            "", "   ", "hyper-k", "shift", "f01", "f0", "f024", "f25", "f36", "ctrl-a-b",
        ] {
            assert!(
                matches!(KeyChord::parse(raw), Err(ShortcutRejection::Invalid)),
                "{raw:?} should be invalid"
            );
        }
        for (raw, needle) in [
            ("/", "header search"),
            ("escape", "Escape"),
            ("shift-tab", "Tab"),
            ("enter", "Enter"),
            ("backspace", "Backspace"),
            ("ctrl-c", "text editing"),
            ("cmd-v", "text editing"),
            ("ctrl-x", "text editing"),
            ("ctrl-a", "text editing"),
            ("ctrl-z", "text editing"),
            ("cmd-y", "text editing"),
            ("ctrl-q", "Quit"),
            ("cmd-q", "Quit"),
            ("ctrl-k", "command palette"),
            ("cmd-k", "command palette"),
        ] {
            let error = KeyChord::parse(raw).expect_err("reserved chord must fail");
            assert!(
                matches!(error, ShortcutRejection::Reserved(_)),
                "{raw:?} must be reserved, got {error:?}"
            );
            assert!(
                error.message().contains(needle),
                "{raw:?} message {:?} should contain {needle:?}",
                error.message()
            );
        }
        assert!(
            KeyChord::parse("shift-enter").is_err(),
            "modified Enter stays reserved"
        );
        assert!(
            KeyChord::parse("ctrl-tab").is_err(),
            "modified Tab stays reserved"
        );
        assert!(KeyChord::parse("ctrl-s").is_ok());
        assert!(KeyChord::parse("alt-left").is_ok());
        assert!(KeyChord::parse("shift-/").is_ok());
        assert!(KeyChord::parse("ctrl-/").is_ok());
        assert!(KeyChord::parse("f24").is_ok());
    }

    #[test]
    fn action_ids_accept_only_the_canonical_spelling() {
        for action in ShortcutAction::ALL {
            assert_eq!(
                ShortcutAction::from_id(&action.id()),
                Some(action),
                "{action:?} id round-trips"
            );
        }
        for raw in [
            "seek_percent_+10",
            "seek_percent_010",
            "seek_percent_1",
            "seek_percent_100",
            "seek_percent_10 ",
            "Seek_Percent_10",
            "toggle_play ",
            "",
        ] {
            assert_eq!(ShortcutAction::from_id(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn space_binding_roundtrips_through_json_and_resolution() {
        let space = chord("space");
        let mut settings = ShortcutSettings::default();
        settings
            .rebind(ShortcutAction::TogglePlay, space.clone())
            .expect("space stays available");
        let encoded = settings.to_json_value();
        assert_eq!(encoded["bindings"]["toggle_play"], json!(["space"]));
        let restored = ShortcutSettings::from_json_value(Some(&encoded));
        assert_eq!(
            restored.bindings_for(ShortcutAction::TogglePlay),
            std::slice::from_ref(&space)
        );
        assert_eq!(restored.resolve(&space), Some(ShortcutAction::TogglePlay));
        assert_eq!(
            restored.resolve(&chord("k")),
            Some(ShortcutAction::ShuttleReset),
            "K remains available for the native shuttle reset tap/hold"
        );
    }

    #[test]
    fn default_keymap_preserves_every_existing_player_shortcut() {
        let settings = ShortcutSettings::default();
        let expected = [
            ("space", ShortcutAction::TogglePlay),
            ("k", ShortcutAction::ShuttleReset),
            ("j", ShortcutAction::ShuttleSlower),
            ("l", ShortcutAction::ShuttleFaster),
            ("g", ShortcutAction::GoToTime),
            ("i", ShortcutAction::ToggleInfo),
            ("f", ShortcutAction::ToggleFullscreen),
            ("m", ShortcutAction::ToggleMute),
            ("up", ShortcutAction::VolumeUp),
            ("down", ShortcutAction::VolumeDown),
            ("left", ShortcutAction::SeekBack),
            ("right", ShortcutAction::SeekForward),
            ("shift-left", ShortcutAction::FrameStepBack),
            ("shift-right", ShortcutAction::FrameStepForward),
            ("pageup", ShortcutAction::PrevChapter),
            ("pagedown", ShortcutAction::NextChapter),
            ("shift-b", ShortcutAction::AddBookmark),
            ("n", ShortcutAction::NextEpisode),
            ("p", ShortcutAction::PrevEpisode),
            (",", ShortcutAction::CycleSpeed),
            (".", ShortcutAction::CycleSpeed),
            ("shift-,", ShortcutAction::CycleSpeed),
            ("shift-.", ShortcutAction::CycleSpeed),
            ("?", ShortcutAction::ShowShortcuts),
        ];
        for (raw, action) in expected {
            assert_eq!(
                settings.resolve(&chord(raw)),
                Some(action),
                "{raw} resolves to {action:?}"
            );
            assert!(
                settings.bindings_for(action).contains(&chord(raw)),
                "{action:?} contains {raw}"
            );
        }
        for digit in 1..=9_u8 {
            assert_eq!(
                settings.resolve(&chord(&digit.to_string())),
                Some(ShortcutAction::SeekPercent(digit))
            );
        }
        let escape = KeyChord::from_parts("escape", KeyModifiers::NONE).expect("escape normalizes");
        assert_eq!(settings.resolve(&escape), None);
        assert_eq!(settings.resolve(&chord("x")), None);
    }

    #[test]
    fn presets_are_valid_conflict_free_and_distinct() {
        let mut seen_presets = Vec::new();
        for preset in [
            ShortcutPreset::Vistora,
            ShortcutPreset::Mpv,
            ShortcutPreset::Vlc,
        ] {
            let settings = ShortcutSettings::for_preset(preset);
            let sanitized = settings.sanitized();
            assert_eq!(sanitized, settings, "{preset:?} defaults must be sanitized");
            let mut seen = BTreeSet::new();
            for action in ShortcutAction::ALL {
                for chord in settings.bindings_for(action) {
                    assert!(
                        chord.validate_for_binding().is_ok(),
                        "{preset:?} {action:?} uses reserved {chord:?}"
                    );
                    assert!(
                        seen.insert(chord.clone()),
                        "{preset:?} duplicates {chord:?} on {action:?}"
                    );
                    assert_eq!(
                        settings.resolve(chord),
                        Some(action),
                        "{preset:?} {action:?} resolves {chord:?}"
                    );
                }
            }
            let encoded = settings.to_json_value();
            assert!(
                !seen_presets.contains(&encoded),
                "{preset:?} must differ from earlier presets"
            );
            seen_presets.push(encoded.clone());
            assert_eq!(
                ShortcutSettings::from_json_value(Some(&encoded)),
                settings,
                "{preset:?} JSON round-trip"
            );
        }
        assert_eq!(
            seen_presets.len(),
            3,
            "presets must differ from one another"
        );
        assert_eq!(
            chord("p"),
            ShortcutSettings::for_preset(ShortcutPreset::Mpv)
                .bindings_for(ShortcutAction::TogglePlay)[1]
        );
        assert_eq!(
            chord("ctrl-t"),
            ShortcutSettings::for_preset(ShortcutPreset::Vlc)
                .bindings_for(ShortcutAction::GoToTime)[0]
        );
    }

    #[test]
    fn rebind_displaces_existing_owner_and_unbind_reset_work_for_every_action() {
        for action in ShortcutAction::ALL {
            let mut settings = ShortcutSettings::default();
            let unique = chord("f12");
            let outcome = settings
                .rebind(action, unique.clone())
                .expect("F12 is available");
            assert_eq!(outcome.chord, unique);
            assert_eq!(settings.bindings_for(action), std::slice::from_ref(&unique));
            assert_eq!(settings.resolve(&unique), Some(action));
            let displaced = outcome.displaced;
            for other in displaced {
                assert_ne!(other, action);
                assert!(
                    !settings.bindings_for(other).contains(&unique),
                    "{other:?} lost the chord"
                );
            }

            let mut conflict = ShortcutSettings::default();
            let target = chord("k");
            let owner = conflict
                .resolve(&target)
                .expect("default key k has an owner");
            let edited = ShortcutAction::ALL
                .into_iter()
                .find(|candidate| *candidate != owner)
                .expect("multiple actions exist");
            let outcome = conflict
                .rebind(edited, target.clone())
                .expect("displacement succeeds");
            assert!(outcome.displaced.contains(&owner));
            assert_eq!(conflict.resolve(&target), Some(edited));
            assert!(!conflict.is_bound(owner));

            assert!(settings.unbind(action));
            assert!(!settings.is_bound(action));
            assert!(!settings.unbind(action));
            let displaced = settings.reset_action(action);
            assert_eq!(
                settings.bindings_for(action),
                ShortcutSettings::default().bindings_for(action)
            );
            let _ = displaced;
            settings.reset_all();
            assert_eq!(settings, ShortcutSettings::default());
        }
    }

    #[test]
    fn reset_action_gives_the_action_priority_over_custom_conflicts() {
        let mut settings = ShortcutSettings::default();
        settings
            .rebind(ShortcutAction::TogglePlay, chord("space"))
            .expect("space stays on toggle play");
        settings
            .rebind(ShortcutAction::ToggleInfo, chord("space"))
            .expect("toggle info takes space and displaces toggle play");
        assert_eq!(
            settings.resolve(&chord("space")),
            Some(ShortcutAction::ToggleInfo)
        );
        let displaced = settings.reset_action(ShortcutAction::TogglePlay);
        assert_eq!(displaced, vec![ShortcutAction::ToggleInfo]);
        assert_eq!(
            settings.resolve(&chord("space")),
            Some(ShortcutAction::TogglePlay)
        );
        assert!(!settings.is_bound(ShortcutAction::ToggleInfo));
    }

    #[test]
    fn presets_cycle_and_persist_all_actions_including_unbound_entries() {
        let mut settings = ShortcutSettings::default();
        settings.unbind(ShortcutAction::ToggleInfo);
        settings
            .rebind(ShortcutAction::TogglePlay, chord("t"))
            .expect("t available");
        let json = settings.to_json_value();
        assert_eq!(json["bindings"]["toggle_play"], json!(["t"]));
        assert_eq!(json["bindings"]["toggle_info"], json!([]));
        let restored = ShortcutSettings::from_json_value(Some(&json));
        assert_eq!(restored, settings.sanitized());
        assert!(!restored.is_bound(ShortcutAction::ToggleInfo));

        let mut cycling = ShortcutSettings::default();
        cycling.cycle_preset();
        assert_eq!(cycling.preset(), ShortcutPreset::Mpv);
        cycling.cycle_preset();
        assert_eq!(cycling.preset(), ShortcutPreset::Vlc);
        cycling.cycle_preset();
        assert_eq!(cycling.preset(), ShortcutPreset::Vistora);
        assert_eq!(cycling, ShortcutSettings::default());
    }

    #[test]
    fn sanitize_drops_invalid_reserved_unknown_and_conflicting_entries_deterministically() {
        let raw = json!({
            "preset": "default",
            "bindings": {
                "toggle_play": ["x", "x", "escape"],
                "shuttle_slower": ["x"],
                "shuttle_reset": ["ctrl-c", "ctrl-q"],
                "unknown_action": ["z"],
                "toggle_info": ["escape"],
                "cycle_speed": ["not a key", "y", "z"],
                "seek_percent_010": ["1"],
                "seek_percent_+20": ["2"],
            }
        });
        let settings = ShortcutSettings::from_json_value(Some(&raw));
        assert_eq!(
            settings.bindings_for(ShortcutAction::TogglePlay),
            &[chord("x")]
        );
        assert_eq!(
            settings.bindings_for(ShortcutAction::ShuttleSlower),
            [],
            "x is already owned by the earlier TogglePlay entry"
        );
        assert_eq!(settings.bindings_for(ShortcutAction::ShuttleReset), []);
        assert_eq!(settings.bindings_for(ShortcutAction::ToggleInfo), []);
        assert_eq!(
            settings.bindings_for(ShortcutAction::CycleSpeed),
            &[chord("y"), chord("z")]
        );
        assert_eq!(
            settings.bindings_for(ShortcutAction::SeekBack),
            &[chord("left")]
        );
        assert_eq!(
            settings.bindings_for(ShortcutAction::SeekPercent(1)),
            &[chord("1")]
        );
        assert_eq!(
            settings.bindings_for(ShortcutAction::SeekPercent(2)),
            &[chord("2")]
        );
        let json = settings.to_json_value();
        assert_eq!(ShortcutSettings::from_json_value(Some(&json)), settings);
    }

    #[test]
    fn settings_roundtrip_and_unbind_for_every_shortcut_action() {
        for action in ShortcutAction::ALL {
            let mut settings = ShortcutSettings::default();
            settings.unbind(action);
            assert!(!settings.is_bound(action));
            let encoded = settings.to_json_value();
            let restored = ShortcutSettings::from_json_value(Some(&encoded));
            assert!(!restored.is_bound(action), "{action:?} unbind round-trips");
            assert_eq!(restored, settings.sanitized(), "{action:?} JSON equality");

            let outcome = settings
                .rebind(action, chord("alt-f12"))
                .expect("alt-f12 is usable for every action");
            assert_eq!(outcome.chord, chord("alt-f12"));
            let encoded = settings.to_json_value();
            let restored = ShortcutSettings::from_json_value(Some(&encoded));
            assert_eq!(
                restored.bindings_for(action),
                &[chord("alt-f12")],
                "{action:?} rebind round-trips"
            );
            assert_eq!(
                restored,
                settings.sanitized(),
                "{action:?} rebind JSON equality"
            );
        }
    }

    #[test]
    fn malformed_shortcuts_json_falls_back_to_default() {
        for value in [None, Some(json!(null)), Some(json!([])), Some(json!("bad"))] {
            assert_eq!(
                ShortcutSettings::from_json_value(value.as_ref()),
                ShortcutSettings::default()
            );
        }
        let partial_json = json!({"preset": "mpv"});
        let partial = ShortcutSettings::from_json_value(Some(&partial_json));
        assert_eq!(partial.preset(), ShortcutPreset::Mpv);
        assert_eq!(
            partial.bindings_for(ShortcutAction::TogglePlay),
            ShortcutSettings::for_preset(ShortcutPreset::Mpv)
                .bindings_for(ShortcutAction::TogglePlay)
        );
    }
}
