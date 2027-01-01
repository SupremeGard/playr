use std::fmt;

use futures_channel::mpsc::UnboundedReceiver;
#[cfg(target_os = "linux")]
use futures_channel::mpsc::UnboundedSender;

#[cfg(target_os = "linux")]
use super::playback_awake::OS_INTEGRATION_ENABLED;

#[cfg(target_os = "linux")]
pub(crate) const MPRIS_BUS_NAME: &str = "org.mpris.MediaPlayer2.vistora";
#[cfg(target_os = "linux")]
pub(crate) const MPRIS_OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
#[cfg(target_os = "linux")]
pub(crate) const MPRIS_PLAYER_INTERFACE: &str = "org.mpris.MediaPlayer2.Player";
#[cfg(any(target_os = "linux", test))]
pub(crate) const MPRIS_TRACK_ID: &str = "/com/vistora/MediaPlayer2/Track/1";

const MIN_RATE: f64 = 0.25;
const MAX_RATE: f64 = 16.0;
const MAX_VOLUME: f64 = 2.0;
const MAX_TEXT_CHARS: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MediaPlaybackStatus {
    #[default]
    Stopped,
    Paused,
    Playing,
}

impl MediaPlaybackStatus {
    #[cfg(any(target_os = "linux", test))]
    pub(crate) const fn as_mpris_str(self) -> &'static str {
        match self {
            Self::Stopped => "Stopped",
            Self::Paused => "Paused",
            Self::Playing => "Playing",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MediaMetadata {
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) album: String,
}

impl MediaMetadata {
    fn sanitized(&self) -> Self {
        Self {
            title: clean_text(&self.title),
            artist: clean_text(&self.artist),
            album: clean_text(&self.album),
        }
    }

    const fn is_empty(&self) -> bool {
        self.title.is_empty() && self.artist.is_empty() && self.album.is_empty()
    }
}

fn clean_text(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_TEXT_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "MPRIS capability flags are independent D-Bus properties"
)]
pub(crate) struct MediaControlSnapshot {
    pub(crate) active: bool,
    pub(crate) status: MediaPlaybackStatus,
    pub(crate) metadata: MediaMetadata,
    pub(crate) duration_secs: Option<f64>,
    pub(crate) position_secs: f64,
    pub(crate) speed: f64,
    pub(crate) volume: f64,
    pub(crate) can_go_next: bool,
    pub(crate) can_go_previous: bool,
    pub(crate) can_seek: bool,
    pub(crate) can_play: bool,
    pub(crate) can_pause: bool,
}

impl Default for MediaControlSnapshot {
    fn default() -> Self {
        Self {
            active: false,
            status: MediaPlaybackStatus::Stopped,
            metadata: MediaMetadata::default(),
            duration_secs: None,
            position_secs: 0.0,
            speed: 1.0,
            volume: 1.0,
            can_go_next: false,
            can_go_previous: false,
            can_seek: false,
            can_play: false,
            can_pause: false,
        }
    }
}

impl MediaControlSnapshot {
    pub(crate) fn sanitized(&self) -> Self {
        let active = self.active;
        let status = if active {
            self.status
        } else {
            MediaPlaybackStatus::Stopped
        };
        let metadata = if active {
            self.metadata.sanitized()
        } else {
            MediaMetadata::default()
        };
        if !active || metadata.is_empty() {
            return Self {
                active: false,
                status: MediaPlaybackStatus::Stopped,
                ..Self::default()
            };
        }
        let duration_secs = self
            .duration_secs
            .filter(|duration| duration.is_finite() && *duration > 0.0);
        let position_secs = if self.position_secs.is_finite() {
            self.position_secs.max(0.0)
        } else {
            0.0
        };
        let position_secs =
            duration_secs.map_or(position_secs, |duration| position_secs.min(duration));
        let speed = if self.speed.is_finite() {
            self.speed.clamp(MIN_RATE, MAX_RATE)
        } else {
            1.0
        };
        let volume = if self.volume.is_finite() {
            self.volume.clamp(0.0, MAX_VOLUME)
        } else {
            1.0
        };
        Self {
            active: true,
            status,
            metadata,
            duration_secs,
            position_secs,
            speed,
            volume,
            can_go_next: self.can_go_next,
            can_go_previous: self.can_go_previous,
            can_seek: self.can_seek && duration_secs.is_some(),
            can_play: self.can_play,
            can_pause: self.can_pause,
        }
    }

    #[cfg(any(target_os = "linux", test))]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "finite clamped microsecond values are converted to i64"
    )]
    pub(crate) fn position_micros(&self) -> i64 {
        let micros = (self.position_secs * 1_000_000.0).round();
        if micros.is_finite() {
            micros.clamp(i64::MIN as f64, i64::MAX as f64) as i64
        } else {
            0
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "finite clamped microsecond values are converted to i64"
    )]
    pub(crate) fn duration_micros(&self) -> Option<i64> {
        let duration = self.duration_secs?;
        let micros = (duration * 1_000_000.0).round();
        micros
            .is_finite()
            .then(|| micros.clamp(0.0, i64::MAX as f64) as i64)
    }
}

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MprisValue {
    String(String),
    Bool(bool),
    Double(f64),
    Int64(i64),
    Path(String),
    StringList(Vec<String>),
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn metadata_entries(snapshot: &MediaControlSnapshot) -> Vec<(&'static str, MprisValue)> {
    if !snapshot.active || snapshot.metadata.is_empty() {
        return Vec::new();
    }
    let mut entries = vec![
        (
            "mpris:trackid",
            MprisValue::Path(MPRIS_TRACK_ID.to_string()),
        ),
        (
            "xesam:title",
            MprisValue::String(snapshot.metadata.title.clone()),
        ),
    ];
    if let Some(duration) = snapshot.duration_micros() {
        entries.push(("mpris:length", MprisValue::Int64(duration)));
    }
    if !snapshot.metadata.artist.is_empty() {
        entries.push((
            "xesam:artist",
            MprisValue::StringList(vec![snapshot.metadata.artist.clone()]),
        ));
    }
    if !snapshot.metadata.album.is_empty() {
        entries.push((
            "xesam:album",
            MprisValue::String(snapshot.metadata.album.clone()),
        ));
    }
    entries
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn mpris_property(snapshot: &MediaControlSnapshot, name: &str) -> Option<MprisValue> {
    let value = match name {
        "PlaybackStatus" => MprisValue::String(snapshot.status.as_mpris_str().to_string()),
        "LoopStatus" => MprisValue::String("None".to_string()),
        "Rate" => MprisValue::Double(snapshot.speed),
        "Shuffle" => MprisValue::Bool(false),
        "Volume" => MprisValue::Double(snapshot.volume),
        "Position" => MprisValue::Int64(snapshot.position_micros()),
        "MinimumRate" => MprisValue::Double(MIN_RATE),
        "MaximumRate" => MprisValue::Double(MAX_RATE),
        "CanGoNext" => MprisValue::Bool(snapshot.can_go_next),
        "CanGoPrevious" => MprisValue::Bool(snapshot.can_go_previous),
        "CanPlay" => MprisValue::Bool(snapshot.can_play),
        "CanPause" => MprisValue::Bool(snapshot.can_pause),
        "CanSeek" => MprisValue::Bool(snapshot.can_seek),
        "CanControl" => MprisValue::Bool(true),
        _ => return None,
    };
    Some(value)
}

pub(crate) fn changed_properties(
    previous: &MediaControlSnapshot,
    next: &MediaControlSnapshot,
) -> Vec<&'static str> {
    let mut changed = Vec::new();
    if previous.status != next.status {
        changed.push("PlaybackStatus");
    }
    if previous.metadata != next.metadata || previous.duration_micros() != next.duration_micros() {
        changed.push("Metadata");
    }
    if previous.speed.to_bits() != next.speed.to_bits() {
        changed.push("Rate");
    }
    if previous.volume.to_bits() != next.volume.to_bits() {
        changed.push("Volume");
    }
    if previous.can_go_next != next.can_go_next {
        changed.push("CanGoNext");
    }
    if previous.can_go_previous != next.can_go_previous {
        changed.push("CanGoPrevious");
    }
    if previous.can_seek != next.can_seek {
        changed.push("CanSeek");
    }
    if previous.can_play != next.can_play {
        changed.push("CanPlay");
    }
    if previous.can_pause != next.can_pause {
        changed.push("CanPause");
    }
    changed
}

#[cfg_attr(
    all(not(target_os = "linux"), not(test)),
    expect(
        dead_code,
        reason = "MPRIS service is the only production constructor of remote commands"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MediaRemoteCommand {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Seek(i64),
    SetPosition(i64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MediaRemoteAction {
    TogglePlay,
    EnsurePlaying,
    EnsurePaused,
    Stop,
    NextEpisode,
    PrevEpisode,
    SeekBySeconds(f64),
    SeekToSeconds(f64),
}

#[expect(
    clippy::cast_precision_loss,
    reason = "microsecond offsets convert to f64 seconds for player seek commands"
)]
pub(crate) fn map_remote_command(command: MediaRemoteCommand) -> MediaRemoteAction {
    match command {
        MediaRemoteCommand::PlayPause => MediaRemoteAction::TogglePlay,
        MediaRemoteCommand::Play => MediaRemoteAction::EnsurePlaying,
        MediaRemoteCommand::Pause => MediaRemoteAction::EnsurePaused,
        MediaRemoteCommand::Stop => MediaRemoteAction::Stop,
        MediaRemoteCommand::Next => MediaRemoteAction::NextEpisode,
        MediaRemoteCommand::Previous => MediaRemoteAction::PrevEpisode,
        MediaRemoteCommand::Seek(offset) => {
            MediaRemoteAction::SeekBySeconds(offset as f64 / 1_000_000.0)
        }
        MediaRemoteCommand::SetPosition(position) => {
            MediaRemoteAction::SeekToSeconds(position.max(0) as f64 / 1_000_000.0)
        }
    }
}

pub(crate) struct MediaControlsController {
    snapshot: MediaControlSnapshot,
    #[cfg(target_os = "linux")]
    service: Option<LinuxMprisService>,
}

impl fmt::Debug for MediaControlsController {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MediaControlsController")
            .field("snapshot", &self.snapshot)
            .finish_non_exhaustive()
    }
}

impl MediaControlsController {
    pub(crate) fn new() -> (Self, Option<UnboundedReceiver<MediaRemoteCommand>>) {
        #[cfg(target_os = "linux")]
        {
            if !OS_INTEGRATION_ENABLED {
                return (Self::without_service(), None);
            }
            let (sender, receiver) = futures_channel::mpsc::unbounded();
            match LinuxMprisService::start(sender) {
                Ok(service) => (
                    Self {
                        snapshot: MediaControlSnapshot::default(),
                        service: Some(service),
                    },
                    Some(receiver),
                ),
                Err(error) => {
                    tracing::warn!(%error, "MPRIS media controls unavailable");
                    (Self::without_service(), None)
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            (Self::without_service(), None)
        }
    }

    fn without_service() -> Self {
        Self {
            snapshot: MediaControlSnapshot::default(),
            #[cfg(target_os = "linux")]
            service: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test() -> Self {
        Self::without_service()
    }

    #[cfg(test)]
    pub(crate) const fn snapshot(&self) -> &MediaControlSnapshot {
        &self.snapshot
    }

    pub(crate) fn sync(&mut self, snapshot: &MediaControlSnapshot) -> bool {
        let next = snapshot.sanitized();
        if next == self.snapshot {
            return false;
        }
        let changed = changed_properties(&self.snapshot, &next);
        self.snapshot = next.clone();
        #[cfg(target_os = "linux")]
        if let Some(service) = self.service.as_ref() {
            service.update(&next, &changed);
        }
        !changed.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        let _ = self.sync(&MediaControlSnapshot::default());
    }
}

#[cfg(target_os = "linux")]
struct LinuxMprisService {
    connection: zbus::blocking::Connection,
    shared: std::sync::Arc<std::sync::Mutex<MediaControlSnapshot>>,
}

#[cfg(target_os = "linux")]
impl LinuxMprisService {
    fn start(sender: UnboundedSender<MediaRemoteCommand>) -> zbus::Result<Self> {
        let shared = std::sync::Arc::new(std::sync::Mutex::new(MediaControlSnapshot::default()));
        let connection = zbus::blocking::connection::Builder::session()?
            .serve_at(MPRIS_OBJECT_PATH, MprisRoot)?
            .serve_at(
                MPRIS_OBJECT_PATH,
                MprisPlayer {
                    shared: std::sync::Arc::clone(&shared),
                    commands: sender,
                },
            )?
            .name(MPRIS_BUS_NAME)?
            .build()?;
        Ok(Self { connection, shared })
    }

    fn update(&self, snapshot: &MediaControlSnapshot, changed: &[&str]) {
        {
            let mut guard = match self.shared.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            *guard = snapshot.clone();
        }
        if changed.is_empty() {
            return;
        }
        let mut properties = std::collections::HashMap::new();
        for name in changed {
            if let Some(value) = mpris_property(snapshot, name) {
                properties.insert((*name).to_string(), mpris_value_to_owned(value));
            } else if *name == "Metadata" {
                properties.insert("Metadata".to_string(), metadata_map_owned(snapshot));
            }
        }
        if properties.is_empty() {
            return;
        }
        let signal = (MPRIS_PLAYER_INTERFACE, properties, Vec::<String>::new());
        if let Err(error) = self.connection.emit_signal(
            None::<&str>,
            MPRIS_OBJECT_PATH,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            &signal,
        ) {
            tracing::debug!(%error, "MPRIS PropertiesChanged emit failed");
        }
    }
}

#[cfg(target_os = "linux")]
fn zbus_mutex_snapshot(
    shared: &std::sync::Arc<std::sync::Mutex<MediaControlSnapshot>>,
) -> MediaControlSnapshot {
    match shared.lock() {
        Ok(guard) => guard.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

#[cfg(target_os = "linux")]
fn mpris_value_to_owned(value: MprisValue) -> zbus::zvariant::OwnedValue {
    use zbus::zvariant::{ObjectPath, OwnedValue, Value};
    match value {
        MprisValue::String(text) => OwnedValue::from(zbus::zvariant::Str::from(text.as_str())),
        MprisValue::Bool(flag) => OwnedValue::from(flag),
        MprisValue::Double(number) => OwnedValue::from(number),
        MprisValue::Int64(number) => OwnedValue::from(number),
        MprisValue::Path(path) => OwnedValue::from(
            ObjectPath::try_from(path.as_str())
                .unwrap_or_else(|_| ObjectPath::from_static_str_unchecked("/")),
        ),
        MprisValue::StringList(values) => OwnedValue::try_from(Value::from(values))
            .expect("owned string list converts to an owned zvariant value"),
    }
}

#[cfg(target_os = "linux")]
fn metadata_map_owned(snapshot: &MediaControlSnapshot) -> zbus::zvariant::OwnedValue {
    use std::collections::HashMap;

    use zbus::zvariant::OwnedValue;

    let mut map: HashMap<String, OwnedValue> = HashMap::new();
    for (key, value) in metadata_entries(snapshot) {
        map.insert(key.to_string(), mpris_value_to_owned(value));
    }
    OwnedValue::from(map)
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
struct MprisRoot;

#[cfg(target_os = "linux")]
#[zbus::interface(name = "org.mpris.MediaPlayer2")]
#[expect(
    clippy::missing_const_for_fn,
    clippy::trivially_copy_pass_by_ref,
    clippy::unused_self,
    reason = "zbus interface property getters keep uniform &self signatures"
)]
impl MprisRoot {
    #[zbus(property(emits_changed_signal = "false"))]
    fn can_quit(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn can_raise(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn identity(&self) -> String {
        "Vistora".to_string()
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn desktop_entry(&self) -> String {
        "vistora".to_string()
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(name = "Raise")]
    fn raise(&self) {}

    #[zbus(name = "Quit")]
    fn quit(&self) {}
}

#[cfg(target_os = "linux")]
struct MprisPlayer {
    shared: std::sync::Arc<std::sync::Mutex<MediaControlSnapshot>>,
    commands: UnboundedSender<MediaRemoteCommand>,
}

#[cfg(target_os = "linux")]
impl MprisPlayer {
    fn send(&self, command: MediaRemoteCommand) {
        let _ = self.commands.unbounded_send(command);
    }

    fn snapshot(&self) -> MediaControlSnapshot {
        zbus_mutex_snapshot(&self.shared)
    }
}

#[cfg(target_os = "linux")]
#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
#[expect(
    clippy::missing_const_for_fn,
    clippy::unused_self,
    reason = "zbus interface property getters keep uniform &self signatures"
)]
impl MprisPlayer {
    #[zbus(property(emits_changed_signal = "false"))]
    fn playback_status(&self) -> String {
        self.snapshot().status.as_mpris_str().to_string()
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn loop_status(&self) -> String {
        "None".to_string()
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn rate(&self) -> f64 {
        self.snapshot().speed
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn shuffle(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn metadata(&self) -> std::collections::HashMap<String, zbus::zvariant::OwnedValue> {
        use std::collections::HashMap;

        use zbus::zvariant::OwnedValue;

        let snapshot = self.snapshot();
        let mut map: HashMap<String, OwnedValue> = HashMap::new();
        for (key, value) in metadata_entries(&snapshot) {
            map.insert(key.to_string(), mpris_value_to_owned(value));
        }
        map
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn volume(&self) -> f64 {
        self.snapshot().volume
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.snapshot().position_micros()
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn minimum_rate(&self) -> f64 {
        MIN_RATE
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn maximum_rate(&self) -> f64 {
        MAX_RATE
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn can_go_next(&self) -> bool {
        self.snapshot().can_go_next
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn can_go_previous(&self) -> bool {
        self.snapshot().can_go_previous
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn can_play(&self) -> bool {
        self.snapshot().can_play
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn can_pause(&self) -> bool {
        self.snapshot().can_pause
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn can_seek(&self) -> bool {
        self.snapshot().can_seek
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn can_control(&self) -> bool {
        true
    }

    #[zbus(name = "Next")]
    fn next(&self) {
        self.send(MediaRemoteCommand::Next);
    }

    #[zbus(name = "Previous")]
    fn previous(&self) {
        self.send(MediaRemoteCommand::Previous);
    }

    #[zbus(name = "Pause")]
    fn pause(&self) {
        self.send(MediaRemoteCommand::Pause);
    }

    #[zbus(name = "PlayPause")]
    fn play_pause(&self) {
        self.send(MediaRemoteCommand::PlayPause);
    }

    #[zbus(name = "Stop")]
    fn stop(&self) {
        self.send(MediaRemoteCommand::Stop);
    }

    #[zbus(name = "Play")]
    fn play(&self) {
        self.send(MediaRemoteCommand::Play);
    }

    #[zbus(name = "Seek")]
    fn seek(&self, offset: i64) {
        self.send(MediaRemoteCommand::Seek(offset));
    }

    #[zbus(name = "SetPosition")]
    fn set_position(
        &self,
        track_id: zbus::zvariant::OwnedObjectPath,
        position: i64,
    ) -> zbus::fdo::Result<()> {
        if track_id.as_str() != MPRIS_TRACK_ID {
            return Err(zbus::fdo::Error::InvalidArgs(
                "unknown MPRIS track id".to_string(),
            ));
        }
        if position < 0 {
            return Err(zbus::fdo::Error::InvalidArgs(
                "position must be non-negative".to_string(),
            ));
        }
        self.send(MediaRemoteCommand::SetPosition(position));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn active_snapshot() -> MediaControlSnapshot {
        MediaControlSnapshot {
            active: true,
            status: MediaPlaybackStatus::Playing,
            metadata: MediaMetadata {
                title: "  Arrival  ".to_string(),
                artist: "Denis Villeneuve".to_string(),
                album: "Local Library".to_string(),
            },
            duration_secs: Some(116.0),
            position_secs: 42.5,
            speed: 1.0,
            volume: 0.8,
            can_go_next: true,
            can_go_previous: false,
            can_seek: true,
            can_play: true,
            can_pause: true,
        }
    }

    #[test]
    fn sanitizes_snapshot_and_clears_inactive_metadata() {
        let snapshot = MediaControlSnapshot {
            active: false,
            status: MediaPlaybackStatus::Playing,
            metadata: MediaMetadata {
                title: "Hidden".to_string(),
                ..MediaMetadata::default()
            },
            duration_secs: Some(f64::NAN),
            position_secs: -5.0,
            speed: 99.0,
            volume: -1.0,
            can_seek: true,
            can_play: true,
            can_pause: true,
            can_go_next: true,
            ..MediaControlSnapshot::default()
        }
        .sanitized();
        assert!(!snapshot.active);
        assert_eq!(snapshot.status, MediaPlaybackStatus::Stopped);
        assert!(snapshot.metadata.is_empty());
        assert_eq!(snapshot.duration_secs, None);
        assert!(!snapshot.can_seek);
        assert!(!snapshot.can_play);

        let clamped = active_snapshot().sanitized();
        assert_eq!(clamped.metadata.title, "Arrival");
        assert_eq!(clamped.position_secs, 42.5);
        assert_eq!(clamped.speed, 1.0);
        assert_eq!(clamped.volume, 0.8);
        let over = MediaControlSnapshot {
            position_secs: 500.0,
            speed: 99.0,
            volume: 9.0,
            duration_secs: Some(100.0),
            ..active_snapshot()
        }
        .sanitized();
        assert_eq!(over.position_secs, 100.0);
        assert_eq!(over.speed, MAX_RATE);
        assert_eq!(over.volume, MAX_VOLUME);
        let no_duration = MediaControlSnapshot {
            duration_secs: None,
            can_seek: true,
            ..active_snapshot()
        }
        .sanitized();
        assert!(!no_duration.can_seek);
    }

    #[test]
    fn metadata_and_properties_format_for_mpris() {
        let snapshot = active_snapshot().sanitized();
        assert_eq!(
            metadata_entries(&snapshot),
            vec![
                (
                    "mpris:trackid",
                    MprisValue::Path(MPRIS_TRACK_ID.to_string())
                ),
                ("xesam:title", MprisValue::String("Arrival".to_string())),
                ("mpris:length", MprisValue::Int64(116_000_000)),
                (
                    "xesam:artist",
                    MprisValue::StringList(vec!["Denis Villeneuve".to_string()])
                ),
                (
                    "xesam:album",
                    MprisValue::String("Local Library".to_string())
                ),
            ]
        );
        assert_eq!(
            mpris_property(&snapshot, "PlaybackStatus"),
            Some(MprisValue::String("Playing".to_string()))
        );
        assert_eq!(
            mpris_property(&snapshot, "Rate"),
            Some(MprisValue::Double(1.0))
        );
        assert_eq!(
            mpris_property(&snapshot, "Position"),
            Some(MprisValue::Int64(42_500_000))
        );
        assert_eq!(
            mpris_property(&snapshot, "CanGoNext"),
            Some(MprisValue::Bool(true))
        );
        assert_eq!(mpris_property(&snapshot, "Unknown"), None);
    }

    #[test]
    fn changed_properties_ignores_position_only_updates() {
        let previous = active_snapshot().sanitized();
        let mut moved = previous.clone();
        moved.position_secs = 50.0;
        assert_eq!(changed_properties(&previous, &moved), Vec::<&str>::new());

        let mut paused = moved.clone();
        paused.status = MediaPlaybackStatus::Paused;
        paused.speed = 2.0;
        paused.can_go_next = false;
        assert_eq!(
            changed_properties(&moved, &paused),
            vec!["PlaybackStatus", "Rate", "CanGoNext"]
        );
    }

    #[test]
    fn controller_updates_snapshot_and_reports_real_changes() {
        let mut controller = MediaControlsController::for_test();
        assert!(!controller.sync(&MediaControlSnapshot::default()));
        let first = active_snapshot().sanitized();
        assert!(controller.sync(&first));
        assert_eq!(controller.snapshot(), &first);
        assert!(!controller.sync(&first));

        let mut position_only = first.clone();
        position_only.position_secs = 60.0;
        assert!(!controller.sync(&position_only));
        assert_eq!(controller.snapshot().position_secs, 60.0);

        let mut paused = position_only.clone();
        paused.status = MediaPlaybackStatus::Paused;
        assert!(controller.sync(&paused));
        controller.clear();
        assert_eq!(controller.snapshot().status, MediaPlaybackStatus::Stopped);
    }

    #[test]
    fn remote_commands_map_to_player_actions() {
        assert_eq!(
            map_remote_command(MediaRemoteCommand::PlayPause),
            MediaRemoteAction::TogglePlay
        );
        assert_eq!(
            map_remote_command(MediaRemoteCommand::Play),
            MediaRemoteAction::EnsurePlaying
        );
        assert_eq!(
            map_remote_command(MediaRemoteCommand::Pause),
            MediaRemoteAction::EnsurePaused
        );
        assert_eq!(
            map_remote_command(MediaRemoteCommand::Stop),
            MediaRemoteAction::Stop
        );
        assert_eq!(
            map_remote_command(MediaRemoteCommand::Next),
            MediaRemoteAction::NextEpisode
        );
        assert_eq!(
            map_remote_command(MediaRemoteCommand::Previous),
            MediaRemoteAction::PrevEpisode
        );
        assert_eq!(
            map_remote_command(MediaRemoteCommand::Seek(2_500_000)),
            MediaRemoteAction::SeekBySeconds(2.5)
        );
        assert_eq!(
            map_remote_command(MediaRemoteCommand::Seek(-500_000)),
            MediaRemoteAction::SeekBySeconds(-0.5)
        );
        assert_eq!(
            map_remote_command(MediaRemoteCommand::SetPosition(5_000_000)),
            MediaRemoteAction::SeekToSeconds(5.0)
        );
        assert_eq!(
            map_remote_command(MediaRemoteCommand::SetPosition(-1)),
            MediaRemoteAction::SeekToSeconds(0.0)
        );
    }
}
