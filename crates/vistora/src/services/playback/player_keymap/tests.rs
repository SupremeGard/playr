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
        ShortcutSettings::for_preset(ShortcutPreset::Mpv).bindings_for(ShortcutAction::TogglePlay)
            [1]
    );
    assert_eq!(
        chord("ctrl-t"),
        ShortcutSettings::for_preset(ShortcutPreset::Vlc).bindings_for(ShortcutAction::GoToTime)[0]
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
        ShortcutSettings::for_preset(ShortcutPreset::Mpv).bindings_for(ShortcutAction::TogglePlay)
    );
}
