use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::services::playback::player_keymap::{
    KeyChord, KeyModifiers, RebindOutcome, ShortcutAction, ShortcutGroup, ShortcutRejection,
    ShortcutSettings,
};

use super::player_ui_state::{AudioEffectsCommand, FrameStepDirection, PlayerCommand};

#[must_use]
pub(crate) fn chord_from_keystroke(keystroke: &gpui_kit::Keystroke) -> Option<KeyChord> {
    let modifiers = KeyModifiers::NONE
        .with(KeyModifiers::CTRL, keystroke.modifiers.control)
        .with(KeyModifiers::ALT, keystroke.modifiers.alt)
        .with(KeyModifiers::SHIFT, keystroke.modifiers.shift)
        .with(KeyModifiers::PLATFORM, keystroke.modifiers.platform)
        .with(KeyModifiers::FUNCTION, keystroke.modifiers.function);
    KeyChord::from_parts(&keystroke.key, modifiers)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PlayerShortcutPlan {
    Command(PlayerCommand),
    TogglePlay,
    ShuttleReset,
    SeekStep(i8),
    VolumeStep(i8),
    SeekPercent(u8),
    ToggleOverlay,
}

#[must_use]
pub(crate) const fn shortcut_plan(action: ShortcutAction) -> PlayerShortcutPlan {
    use PlayerShortcutPlan::{
        Command, SeekPercent, SeekStep, ShuttleReset, ToggleOverlay, TogglePlay, VolumeStep,
    };
    match action {
        ShortcutAction::TogglePlay => TogglePlay,
        ShortcutAction::ShuttleSlower => Command(PlayerCommand::Shuttle(
            super::player_ui_state::ShuttleAction::Slower,
        )),
        ShortcutAction::ShuttleReset => ShuttleReset,
        ShortcutAction::ShuttleFaster => Command(PlayerCommand::Shuttle(
            super::player_ui_state::ShuttleAction::Faster,
        )),
        ShortcutAction::CycleSpeed => Command(PlayerCommand::CycleSpeed),
        ShortcutAction::ToggleRepeatFile => Command(PlayerCommand::ToggleRepeatFile),
        ShortcutAction::ToggleMute => Command(PlayerCommand::ToggleMute),
        ShortcutAction::VolumeUp => VolumeStep(1),
        ShortcutAction::VolumeDown => VolumeStep(-1),
        ShortcutAction::ToggleFullscreen => Command(PlayerCommand::Fullscreen),
        ShortcutAction::ToggleInfo => Command(PlayerCommand::ToggleInfo),
        ShortcutAction::SeekBack => SeekStep(-1),
        ShortcutAction::SeekForward => SeekStep(1),
        ShortcutAction::FrameStepBack => {
            Command(PlayerCommand::FrameStep(FrameStepDirection::Back))
        }
        ShortcutAction::FrameStepForward => {
            Command(PlayerCommand::FrameStep(FrameStepDirection::Forward))
        }
        ShortcutAction::GoToTime => Command(PlayerCommand::OpenGoToTime),
        ShortcutAction::PrevChapter => Command(PlayerCommand::PrevChapter),
        ShortcutAction::NextChapter => Command(PlayerCommand::NextChapter),
        ShortcutAction::SeekPercent(digit) => SeekPercent(digit),
        ShortcutAction::NextEpisode => Command(PlayerCommand::NextEpisode),
        ShortcutAction::PrevEpisode => Command(PlayerCommand::PrevEpisode),
        ShortcutAction::AddBookmark => Command(PlayerCommand::AddBookmark),
        ShortcutAction::ToggleBookmarks => Command(PlayerCommand::ToggleBookmarks),
        ShortcutAction::ToggleOptions => Command(PlayerCommand::ToggleOptions),
        ShortcutAction::ClearSleepTimer => Command(PlayerCommand::ClearSleepTimer),
        ShortcutAction::CycleSleepTimerAction => Command(PlayerCommand::CycleSleepTimerAction),
        ShortcutAction::ToggleTracks => Command(PlayerCommand::ToggleTracks),
        ShortcutAction::ToggleSubtitles => Command(PlayerCommand::ToggleSubtitles),
        ShortcutAction::ToggleVideoAdjustments => Command(PlayerCommand::ToggleVideoAdjustments),
        ShortcutAction::ToggleAudioEffects => {
            Command(PlayerCommand::AudioEffects(AudioEffectsCommand::ToggleMenu))
        }
        ShortcutAction::TakeScreenshot => Command(PlayerCommand::TakeScreenshot),
        ShortcutAction::ToggleRecording => Command(PlayerCommand::ToggleRecording),
        ShortcutAction::ShowShortcuts => ToggleOverlay,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent modal/focus guard inputs mirror the surrounding shell state"
)]
pub(crate) struct PlayerShortcutContext {
    pub(crate) on_player: bool,
    pub(crate) pin_locked: bool,
    pub(crate) palette_open: bool,
    pub(crate) sheet_open: bool,
    pub(crate) goto_time_open: bool,
    pub(crate) root_focused: bool,
    pub(crate) text_input_focused: bool,
}

#[must_use]
pub(crate) const fn player_shortcuts_allowed(context: PlayerShortcutContext) -> bool {
    context.on_player
        && !context.pin_locked
        && !context.palette_open
        && !context.sheet_open
        && !context.goto_time_open
        && context.root_focused
        && !context.text_input_focused
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShortcutOverlayEntry {
    pub(crate) action: ShortcutAction,
    pub(crate) label: String,
    pub(crate) keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShortcutOverlayGroup {
    pub(crate) group: ShortcutGroup,
    pub(crate) title: &'static str,
    pub(crate) entries: Vec<ShortcutOverlayEntry>,
}

#[must_use]
pub(crate) fn shortcut_overlay_groups(settings: &ShortcutSettings) -> Vec<ShortcutOverlayGroup> {
    let clean = settings.sanitized();
    let mut groups = Vec::new();
    for group in ShortcutGroup::ALL {
        let entries: Vec<ShortcutOverlayEntry> = ShortcutAction::ALL
            .into_iter()
            .filter(|action| action.group() == group)
            .filter_map(|action| {
                let chords = clean.bindings_for(action);
                if chords.is_empty() {
                    return None;
                }
                Some(ShortcutOverlayEntry {
                    action,
                    label: action.label(),
                    keys: chords.iter().map(KeyChord::label).collect(),
                })
            })
            .collect();
        if !entries.is_empty() {
            groups.push(ShortcutOverlayGroup {
                group,
                title: group.title(),
                entries,
            });
        }
    }
    groups
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ShortcutHints {
    labels: BTreeMap<ShortcutAction, String>,
}

impl ShortcutHints {
    #[must_use]
    pub(crate) fn from_settings(settings: &ShortcutSettings) -> Self {
        let clean = settings.sanitized();
        let mut labels = BTreeMap::new();
        for action in ShortcutAction::ALL {
            let chords = clean.bindings_for(action);
            if chords.is_empty() {
                continue;
            }
            let text = chords
                .iter()
                .map(KeyChord::label)
                .collect::<Vec<_>>()
                .join(" / ");
            labels.insert(action, text);
        }
        Self { labels }
    }

    #[must_use]
    pub(crate) fn hint(&self, action: ShortcutAction) -> Option<&str> {
        self.labels.get(&action).map(String::as_str)
    }

    #[must_use]
    pub(crate) fn tooltip(&self, label: &str, action: ShortcutAction) -> String {
        self.hint(action)
            .map_or_else(|| label.to_string(), |hint| format!("{label} ({hint})"))
    }
}

#[derive(Debug)]
pub(crate) struct ShortcutHintsCache {
    cached: RefCell<Option<ShortcutHintsCacheEntry>>,
}

impl ShortcutHintsCache {
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            cached: RefCell::new(None),
        }
    }

    #[must_use]
    pub(crate) fn get(&self, settings: &ShortcutSettings) -> Rc<ShortcutHints> {
        if let Some(entry) = self
            .cached
            .borrow()
            .as_ref()
            .filter(|entry| entry.settings == *settings)
        {
            return Rc::clone(&entry.hints);
        }
        let hints = Rc::new(ShortcutHints::from_settings(settings));
        *self.cached.borrow_mut() = Some(ShortcutHintsCacheEntry {
            settings: settings.clone(),
            hints: Rc::clone(&hints),
        });
        hints
    }
}

#[derive(Debug)]
struct ShortcutHintsCacheEntry {
    settings: ShortcutSettings,
    hints: Rc<ShortcutHints>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShortcutFeedbackKind {
    Info,
    Conflict,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShortcutFeedback {
    pub(crate) kind: ShortcutFeedbackKind,
    pub(crate) text: String,
}

impl ShortcutFeedback {
    #[must_use]
    pub(crate) fn info(text: impl Into<String>) -> Self {
        Self {
            kind: ShortcutFeedbackKind::Info,
            text: text.into(),
        }
    }

    #[must_use]
    pub(crate) fn conflict(text: impl Into<String>) -> Self {
        Self {
            kind: ShortcutFeedbackKind::Conflict,
            text: text.into(),
        }
    }

    #[must_use]
    pub(crate) fn error(text: impl Into<String>) -> Self {
        Self {
            kind: ShortcutFeedbackKind::Error,
            text: text.into(),
        }
    }
}

fn displaced_names(displaced: &[ShortcutAction]) -> String {
    displaced
        .iter()
        .map(|action| action.label())
        .collect::<Vec<_>>()
        .join(", ")
}

fn rebind_feedback(action: ShortcutAction, outcome: &RebindOutcome) -> ShortcutFeedback {
    let text = format!("Bound {} to {}", action.label(), outcome.chord.label());
    if outcome.displaced.is_empty() {
        ShortcutFeedback::info(text)
    } else {
        ShortcutFeedback::conflict(format!(
            "{text}; reassigned from {}",
            displaced_names(&outcome.displaced)
        ))
    }
}

fn rejection_feedback(chord: &KeyChord, rejection: ShortcutRejection) -> ShortcutFeedback {
    ShortcutFeedback::error(format!("{}: {}", chord.label(), rejection.message()))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ShortcutEditingState {
    pub(crate) capture: Option<ShortcutAction>,
    pub(crate) feedback: Option<ShortcutFeedback>,
}

impl ShortcutEditingState {
    pub(crate) fn begin_capture(&mut self, action: ShortcutAction) {
        self.capture = Some(action);
        self.feedback = None;
    }

    pub(crate) fn cancel_capture(&mut self) {
        self.capture = None;
        self.feedback = None;
    }

    pub(crate) fn is_capturing(&self, action: ShortcutAction) -> bool {
        matches!(self.capture, Some(active) if active == action)
    }

    pub(crate) fn apply_chord(&mut self, settings: &mut ShortcutSettings, chord: KeyChord) {
        let Some(action) = self.capture else {
            return;
        };
        match settings.rebind(action, chord.clone()) {
            Ok(outcome) => {
                self.capture = None;
                self.feedback = Some(rebind_feedback(action, &outcome));
            }
            Err(rejection) => {
                self.feedback = Some(rejection_feedback(&chord, rejection));
            }
        }
    }

    pub(crate) fn unbind(&mut self, settings: &mut ShortcutSettings, action: ShortcutAction) {
        self.capture = None;
        settings.unbind(action);
        self.feedback = Some(ShortcutFeedback::info(format!(
            "Unbound {}",
            action.label()
        )));
    }

    pub(crate) fn reset_action(&mut self, settings: &mut ShortcutSettings, action: ShortcutAction) {
        self.capture = None;
        let displaced = settings.reset_action(action);
        let text = format!(
            "Reset {} to {} defaults",
            action.label(),
            settings.preset().label()
        );
        self.feedback = Some(if displaced.is_empty() {
            ShortcutFeedback::info(text)
        } else {
            ShortcutFeedback::conflict(format!(
                "{text}; reassigned from {}",
                displaced_names(&displaced)
            ))
        });
    }

    pub(crate) fn cycle_preset(&mut self, settings: &mut ShortcutSettings) {
        self.capture = None;
        settings.cycle_preset();
        self.feedback = Some(ShortcutFeedback::info(format!(
            "Shortcut preset: {}",
            settings.preset().label()
        )));
    }

    pub(crate) fn reset_all(&mut self, settings: &mut ShortcutSettings) {
        self.capture = None;
        settings.reset_all();
        self.feedback = Some(ShortcutFeedback::info(format!(
            "Shortcuts reset to {} defaults",
            settings.preset().label()
        )));
    }

    #[must_use]
    pub(crate) const fn capture_action(&self) -> Option<ShortcutAction> {
        self.capture
    }

    #[must_use]
    pub(crate) const fn feedback(&self) -> Option<&ShortcutFeedback> {
        self.feedback.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::playback::player_keymap::ShortcutPreset;

    fn chord(raw: &str) -> KeyChord {
        KeyChord::parse(raw).unwrap_or_else(|error| panic!("{raw:?}: {error}"))
    }

    #[test]
    fn every_action_maps_to_a_concrete_player_behavior() {
        for action in ShortcutAction::ALL {
            let plan = shortcut_plan(action);
            match action {
                ShortcutAction::TogglePlay => assert_eq!(plan, PlayerShortcutPlan::TogglePlay),
                ShortcutAction::ShuttleReset => assert_eq!(plan, PlayerShortcutPlan::ShuttleReset),
                ShortcutAction::ShowShortcuts => {
                    assert_eq!(plan, PlayerShortcutPlan::ToggleOverlay);
                }
                ShortcutAction::SeekBack => assert_eq!(plan, PlayerShortcutPlan::SeekStep(-1)),
                ShortcutAction::SeekForward => assert_eq!(plan, PlayerShortcutPlan::SeekStep(1)),
                ShortcutAction::VolumeUp => assert_eq!(plan, PlayerShortcutPlan::VolumeStep(1)),
                ShortcutAction::VolumeDown => assert_eq!(plan, PlayerShortcutPlan::VolumeStep(-1)),
                ShortcutAction::SeekPercent(digit) => {
                    assert_eq!(plan, PlayerShortcutPlan::SeekPercent(digit));
                }
                _ => assert!(
                    matches!(plan, PlayerShortcutPlan::Command(_)),
                    "{action:?} must map to PlayerCommand, got {plan:?}"
                ),
            }
        }
    }

    #[test]
    fn shortcut_guard_blocks_modals_palette_inputs_and_unfocused_root() {
        let allowed = PlayerShortcutContext {
            on_player: true,
            pin_locked: false,
            palette_open: false,
            sheet_open: false,
            goto_time_open: false,
            root_focused: true,
            text_input_focused: false,
        };
        assert!(player_shortcuts_allowed(allowed));
        for blocked in [
            PlayerShortcutContext {
                on_player: false,
                ..allowed
            },
            PlayerShortcutContext {
                pin_locked: true,
                ..allowed
            },
            PlayerShortcutContext {
                palette_open: true,
                ..allowed
            },
            PlayerShortcutContext {
                sheet_open: true,
                ..allowed
            },
            PlayerShortcutContext {
                goto_time_open: true,
                ..allowed
            },
            PlayerShortcutContext {
                root_focused: false,
                ..allowed
            },
            PlayerShortcutContext {
                text_input_focused: true,
                ..allowed
            },
        ] {
            assert!(!player_shortcuts_allowed(blocked), "{blocked:?}");
        }
    }

    #[test]
    fn chord_from_gpui_like_parts_normalizes_shifted_question_and_comma() {
        let question = gpui_kit::Keystroke {
            modifiers: gpui_kit::Modifiers::none(),
            key: "?".to_string(),
            key_char: None,
        };
        assert_eq!(chord_from_keystroke(&question), Some(chord("shift-/")));
        let shifted_comma = gpui_kit::Keystroke {
            modifiers: gpui_kit::Modifiers {
                shift: true,
                ..gpui_kit::Modifiers::none()
            },
            key: ",".to_string(),
            key_char: None,
        };
        assert_eq!(chord_from_keystroke(&shifted_comma), Some(chord("shift-,")));
        let plain_modifier = gpui_kit::Keystroke {
            modifiers: gpui_kit::Modifiers::none(),
            key: "shift".to_string(),
            key_char: None,
        };
        assert_eq!(chord_from_keystroke(&plain_modifier), None);
    }

    #[test]
    fn overlay_groups_are_ordered_filter_unbound_and_share_the_active_keymap() {
        let settings = ShortcutSettings::default();
        let groups = shortcut_overlay_groups(&settings);
        let titles: Vec<_> = groups.iter().map(|group| group.title).collect();
        assert_eq!(
            titles,
            vec!["Playback", "Seeking", "Episodes & bookmarks", "Interface"],
            "groups with no bound actions (tracks/effects, capture) are omitted"
        );
        let playback: Vec<ShortcutAction> =
            groups[0].entries.iter().map(|entry| entry.action).collect();
        assert_eq!(
            playback,
            vec![
                ShortcutAction::TogglePlay,
                ShortcutAction::ShuttleSlower,
                ShortcutAction::ShuttleReset,
                ShortcutAction::ShuttleFaster,
                ShortcutAction::CycleSpeed,
                ShortcutAction::ToggleMute,
                ShortcutAction::VolumeUp,
                ShortcutAction::VolumeDown,
                ShortcutAction::ToggleFullscreen,
                ShortcutAction::ToggleInfo,
            ],
            "entry order follows ShortcutAction::ALL and skips unbound actions"
        );
        let seek_entries = &groups[1].entries;
        assert_eq!(
            seek_entries.len(),
            16,
            "seek left/right, frames, goto, chapters, 1-9"
        );
        let play = &groups[0].entries[0];
        assert_eq!(play.label, "Play / pause");
        assert_eq!(play.keys, vec!["Space"]);
        let interface = groups.last().expect("interface group");
        assert_eq!(interface.entries[0].action, ShortcutAction::ShowShortcuts);
        assert_eq!(interface.entries[0].keys, vec!["?"]);

        let mut custom = settings;
        custom
            .rebind(ShortcutAction::TogglePlay, chord("t"))
            .expect("t free");
        let groups = shortcut_overlay_groups(&custom);
        assert_eq!(groups[0].entries[0].keys, vec!["T"]);
    }

    #[test]
    fn tooltip_hints_include_current_bindings() {
        let hints = ShortcutHints::from_settings(&ShortcutSettings::default());
        assert_eq!(
            hints.tooltip("Play", ShortcutAction::TogglePlay),
            "Play (Space)"
        );
        assert_eq!(
            hints.tooltip("Cycle speed", ShortcutAction::CycleSpeed),
            "Cycle speed (, / . / < / >)"
        );
        assert_eq!(
            hints.tooltip("Bookmarks", ShortcutAction::ToggleBookmarks),
            "Bookmarks",
            "unbound actions keep the plain label"
        );
        let mut settings = ShortcutSettings::default();
        settings
            .rebind(ShortcutAction::TogglePlay, chord("t"))
            .expect("t free");
        let hints = ShortcutHints::from_settings(&settings);
        assert_eq!(hints.hint(ShortcutAction::TogglePlay), Some("T"));

        let mut raw = ShortcutSettings::default();
        let reserved = KeyChord::from_parts("escape", KeyModifiers::NONE)
            .expect("escape normalizes before validation");
        raw.insert_raw_binding_for_test(ShortcutAction::TogglePlay, vec![reserved]);
        let hints = ShortcutHints::from_settings(&raw);
        assert_eq!(
            hints.hint(ShortcutAction::TogglePlay),
            None,
            "raw invalid bindings are sanitized before hints are built"
        );
        assert_eq!(
            hints.hint(ShortcutAction::ShuttleReset),
            Some("K"),
            "valid raw shortcuts still resolve"
        );
    }

    #[test]
    fn editing_state_covers_capture_reserved_conflict_unbind_reset_and_presets() {
        let mut settings = ShortcutSettings::default();
        let mut editing = ShortcutEditingState::default();
        editing.begin_capture(ShortcutAction::TogglePlay);
        assert!(editing.is_capturing(ShortcutAction::TogglePlay));
        assert!(!editing.is_capturing(ShortcutAction::ToggleInfo));

        editing.begin_capture(ShortcutAction::ToggleInfo);
        assert!(!editing.is_capturing(ShortcutAction::TogglePlay));
        assert!(editing.is_capturing(ShortcutAction::ToggleInfo));
        editing.apply_chord(&mut settings, chord("t"));
        assert_eq!(editing.capture, None);
        assert_eq!(
            settings.bindings_for(ShortcutAction::ToggleInfo),
            std::slice::from_ref(&chord("t"))
        );
        assert_eq!(
            settings.bindings_for(ShortcutAction::TogglePlay),
            ShortcutSettings::default().bindings_for(ShortcutAction::TogglePlay),
            "switching capture rows leaves the previous action unchanged"
        );
        editing.begin_capture(ShortcutAction::TogglePlay);

        editing.unbind(&mut settings, ShortcutAction::ToggleInfo);
        assert_eq!(
            editing.capture, None,
            "unbind on another row disarms capture"
        );
        assert!(!settings.is_bound(ShortcutAction::ToggleInfo));
        assert_eq!(
            settings.bindings_for(ShortcutAction::TogglePlay),
            ShortcutSettings::default().bindings_for(ShortcutAction::TogglePlay)
        );

        editing.begin_capture(ShortcutAction::TogglePlay);
        editing.reset_action(&mut settings, ShortcutAction::ToggleInfo);
        assert_eq!(
            editing.capture, None,
            "reset on another row disarms capture"
        );
        assert_eq!(
            settings.bindings_for(ShortcutAction::ToggleInfo),
            ShortcutSettings::default().bindings_for(ShortcutAction::ToggleInfo)
        );
        assert_eq!(
            settings.bindings_for(ShortcutAction::TogglePlay),
            ShortcutSettings::default().bindings_for(ShortcutAction::TogglePlay)
        );

        editing.begin_capture(ShortcutAction::TogglePlay);

        let reserved_tab = KeyChord::from_parts("tab", KeyModifiers::NONE)
            .expect("tab normalizes before validation");
        editing.apply_chord(&mut settings, reserved_tab);
        assert!(
            editing.is_capturing(ShortcutAction::TogglePlay),
            "reserved validation keeps capture open"
        );
        let feedback = editing.feedback().expect("validation feedback");
        assert_eq!(feedback.kind, ShortcutFeedbackKind::Error);
        assert!(feedback.text.contains("Tab"), "{}", feedback.text);

        editing.apply_chord(&mut settings, chord("p"));
        assert_eq!(editing.capture, None);
        let feedback = editing.feedback().expect("conflict feedback");
        assert_eq!(feedback.kind, ShortcutFeedbackKind::Conflict);
        assert!(feedback.text.contains("Bound Play / pause to P"));
        assert!(feedback.text.contains("Previous episode"));
        assert_eq!(
            settings.resolve(&chord("p")),
            Some(ShortcutAction::TogglePlay)
        );
        assert!(!settings.is_bound(ShortcutAction::PrevEpisode));

        editing.unbind(&mut settings, ShortcutAction::TogglePlay);
        assert!(!settings.is_bound(ShortcutAction::TogglePlay));
        assert_eq!(
            editing.feedback().map(|feedback| feedback.kind),
            Some(ShortcutFeedbackKind::Info)
        );
        editing.reset_action(&mut settings, ShortcutAction::TogglePlay);
        assert_eq!(
            settings.resolve(&chord("space")),
            Some(ShortcutAction::TogglePlay)
        );

        editing.reset_action(&mut settings, ShortcutAction::PrevEpisode);
        assert_eq!(
            settings.resolve(&chord("p")),
            Some(ShortcutAction::PrevEpisode)
        );
        editing.begin_capture(ShortcutAction::TogglePlay);
        editing.cycle_preset(&mut settings);
        assert_eq!(settings.preset(), ShortcutPreset::Mpv);
        assert_eq!(editing.capture, None);
        editing.reset_all(&mut settings);
        assert_eq!(settings, ShortcutSettings::for_preset(ShortcutPreset::Mpv));
        editing.begin_capture(ShortcutAction::ToggleInfo);
        editing.cancel_capture();
        assert_eq!(editing.capture, None);
        assert!(editing.feedback().is_none());
    }

    #[test]
    fn shortcut_hints_cache_reuses_unchanged_settings_and_rebuilds_on_changes() {
        let cache = ShortcutHintsCache::new();
        let settings = ShortcutSettings::default();
        let first = cache.get(&settings);
        let repeated = cache.get(&settings.clone());
        assert!(
            Rc::ptr_eq(&first, &repeated),
            "equal settings return the same cached allocation"
        );
        assert_eq!(
            first.tooltip("Play", ShortcutAction::TogglePlay),
            "Play (Space)"
        );

        let mut rebound = settings.clone();
        rebound
            .rebind(ShortcutAction::TogglePlay, chord("t"))
            .expect("t free");
        let updated = cache.get(&rebound);
        assert!(!Rc::ptr_eq(&first, &updated), "changed bindings rebuild");
        assert_eq!(updated.hint(ShortcutAction::TogglePlay), Some("T"));
        assert_eq!(
            updated.tooltip("Play", ShortcutAction::TogglePlay),
            "Play (T)"
        );
        assert_eq!(
            first.hint(ShortcutAction::TogglePlay),
            Some("Space"),
            "previous snapshot stays intact"
        );
        let repeated = cache.get(&rebound);
        assert!(Rc::ptr_eq(&updated, &repeated));

        let restored = cache.get(&settings);
        assert!(!Rc::ptr_eq(&updated, &restored), "reverting rebuilds again");
        assert_eq!(
            restored.tooltip("Play", ShortcutAction::TogglePlay),
            "Play (Space)"
        );
    }

    #[test]
    #[ignore = "manual release-mode microbenchmark; run with --release --ignored --nocapture"]
    fn bench_shortcut_hints_from_settings() {
        use std::hint::black_box;
        use std::time::Instant;

        const ITERATIONS: u32 = 100_000;
        let settings = ShortcutSettings::default();
        let start = Instant::now();
        for _ in 0..ITERATIONS {
            let hints = ShortcutHints::from_settings(black_box(&settings));
            black_box(&hints);
        }
        let elapsed = start.elapsed();
        let ns_per_iter = elapsed.as_nanos() / u128::from(ITERATIONS);
        println!(
            "bench_shortcut_hints_from_settings iterations={ITERATIONS} elapsed_ns={} ns_per_iter={ns_per_iter}",
            elapsed.as_nanos()
        );
    }

    #[test]
    #[ignore = "manual release-mode microbenchmark; run with --release --ignored --nocapture"]
    fn bench_shortcut_hints_cache_hit() {
        use std::hint::black_box;
        use std::time::Instant;

        const ITERATIONS: u32 = 100_000;
        let settings = ShortcutSettings::default();
        let cache = ShortcutHintsCache::new();
        let warm = cache.get(&settings);
        black_box(&warm);
        let start = Instant::now();
        for _ in 0..ITERATIONS {
            let hints = cache.get(black_box(&settings));
            black_box(&hints);
        }
        let elapsed = start.elapsed();
        let ns_per_iter = elapsed.as_nanos() / u128::from(ITERATIONS);
        println!(
            "bench_shortcut_hints_cache_hit iterations={ITERATIONS} elapsed_ns={} ns_per_iter={ns_per_iter}",
            elapsed.as_nanos()
        );
    }
}
