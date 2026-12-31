use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::{App, Context, Entity, FocusHandle, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::toggle_autoplay_next_episode;
use super::super::components;
use super::super::pages;
use super::super::services::downloads_service;
use super::super::services::settings_service::{self, DiscoveryMode, SeedingPolicy};
use super::super::state::player_ui_state::{
    SUBTITLE_OFFSET_STEP_SECS, SubtitleStyle, next_audio_channel_layout, next_audio_passthrough,
    next_repeat_mode, next_replay_gain_mode, next_seek_step_secs, next_subtitle_ass_override,
    next_subtitle_background_color, next_subtitle_offset, next_subtitle_outline_px,
    next_subtitle_position, next_subtitle_shadow_px, next_subtitle_size, next_subtitle_text_color,
    next_volume_ceiling,
};
use super::super::state::settings_form_state::SettingsFormState;

fn settings_handler(
    entity: &Entity<VistoraView>,
    apply: impl Fn(&mut SettingsFormState) + 'static,
) -> pages::settings::SettingsHandler {
    let entity = entity.clone();
    Rc::new(move |_window, cx| {
        entity.update(cx, |view, cx| {
            if view.profiles_ctl.writes_blocked() {
                return;
            }
            apply(&mut view.settings_ctl);
            cx.notify();
        });
    })
}

fn build_subtitle_style_handlers(
    entity: &Entity<VistoraView>,
) -> pages::settings::SubtitleStyleHandlers {
    pages::settings::SubtitleStyleHandlers {
        text_color: subtitle_style_handler(entity, |style| {
            style.text_color = next_subtitle_text_color(style.text_color);
        }),
        background: subtitle_style_handler(entity, |style| {
            style.background_color = next_subtitle_background_color(style.background_color);
        }),
        position: subtitle_style_handler(entity, |style| {
            style.position = next_subtitle_position(style.position);
        }),
        outline: subtitle_style_handler(entity, |style| {
            style.outline_px = next_subtitle_outline_px(style.outline_px);
        }),
        shadow: subtitle_style_handler(entity, |style| {
            style.shadow_px = next_subtitle_shadow_px(style.shadow_px);
        }),
        ass_override: subtitle_style_handler(entity, |style| {
            style.ass_override = next_subtitle_ass_override(style.ass_override);
        }),
    }
}

fn build_audio_settings_handlers(
    entity: &Entity<VistoraView>,
) -> pages::settings::AudioSettingsHandlers {
    pages::settings::AudioSettingsHandlers {
        volume_ceiling: settings_handler(entity, |settings_ctl| {
            let ceiling = settings_ctl
                .settings
                .player_preferences
                .audio
                .sanitized()
                .volume_ceiling_percent;
            settings_ctl.apply_volume_ceiling_pref(next_volume_ceiling(ceiling));
        }),
        replay_gain: settings_handler(entity, |settings_ctl| {
            let mode = settings_ctl.settings.player_preferences.audio.replay_gain;
            settings_ctl.apply_replay_gain_pref(next_replay_gain_mode(mode));
        }),
        channel_layout: settings_handler(entity, |settings_ctl| {
            let layout = settings_ctl
                .settings
                .player_preferences
                .audio
                .channel_layout;
            settings_ctl.apply_audio_channel_layout_pref(next_audio_channel_layout(layout));
        }),
        passthrough: settings_handler(entity, |settings_ctl| {
            let mode = settings_ctl.settings.player_preferences.audio.passthrough;
            settings_ctl.apply_audio_passthrough_pref(next_audio_passthrough(mode));
        }),
        reset_output_device: settings_handler(entity, |settings_ctl| {
            settings_ctl.apply_audio_output_device_pref(
                &crate::services::playback::player_preferences::AudioOutputDeviceSelection::Auto,
            );
        }),
    }
}

fn accessibility_handler(
    entity: &Entity<VistoraView>,
    apply: impl Fn(&mut SettingsFormState) + 'static,
) -> pages::settings::SettingsHandler {
    let entity = entity.clone();
    Rc::new(move |_window, cx| {
        entity.update(cx, |view, cx| {
            if view.profiles_ctl.writes_blocked() {
                return;
            }
            apply(&mut view.settings_ctl);
            view.apply_accessibility_settings(cx);
            cx.notify();
        });
    })
}

pub(super) fn build_transfer_settings_handlers(
    entity: &Entity<VistoraView>,
) -> pages::settings::TransferSettingsHandlers {
    let seeding_policy = settings_handler(entity, |settings_ctl| {
        settings_ctl.settings.seeding_policy =
            next_seeding_policy(settings_ctl.settings.seeding_policy);
    });
    let download_down = settings_handler(entity, |settings_ctl| {
        settings_ctl.settings.download_limit_bps = downloads_service::adjust_rate_limit_bps(
            settings_ctl.settings.download_limit_bps,
            false,
        );
    });
    let download_up = settings_handler(entity, |settings_ctl| {
        settings_ctl.settings.download_limit_bps = downloads_service::adjust_rate_limit_bps(
            settings_ctl.settings.download_limit_bps,
            true,
        );
    });
    let upload_down = settings_handler(entity, |settings_ctl| {
        settings_ctl.settings.upload_limit_bps =
            downloads_service::adjust_rate_limit_bps(settings_ctl.settings.upload_limit_bps, false);
    });
    let upload_up = settings_handler(entity, |settings_ctl| {
        settings_ctl.settings.upload_limit_bps =
            downloads_service::adjust_rate_limit_bps(settings_ctl.settings.upload_limit_bps, true);
    });
    pages::settings::TransferSettingsHandlers {
        seeding_policy,
        download_down,
        download_up,
        upload_down,
        upload_up,
    }
}

const fn next_seeding_policy(policy: SeedingPolicy) -> SeedingPolicy {
    match policy {
        SeedingPolicy::Ask => SeedingPolicy::Seed,
        SeedingPolicy::Seed => SeedingPolicy::Stop,
        SeedingPolicy::Stop => SeedingPolicy::Ask,
    }
}

pub(super) fn build_accessibility_handlers(
    entity: &Entity<VistoraView>,
) -> pages::settings::AccessibilitySettingsHandlers {
    pages::settings::AccessibilitySettingsHandlers {
        cycle_text_scale: accessibility_handler(entity, |settings_ctl| {
            settings_ctl.cycle_text_scale_pref();
        }),
        toggle_high_contrast: accessibility_handler(entity, |settings_ctl| {
            settings_ctl.toggle_high_contrast_pref();
        }),
        cycle_reduce_motion: accessibility_handler(entity, |settings_ctl| {
            settings_ctl.cycle_reduce_motion_pref();
        }),
    }
}

pub(super) fn build_shortcut_handlers(
    entity: &Entity<VistoraView>,
) -> pages::settings::ShortcutSettingsHandlers {
    let cycle_preset = settings_handler(entity, |settings_ctl| {
        settings_ctl.cycle_shortcut_preset();
    });
    let reset_all = settings_handler(entity, |settings_ctl| {
        settings_ctl.reset_all_shortcuts();
    });
    let cancel_capture = settings_handler(entity, |settings_ctl| {
        settings_ctl.cancel_shortcut_capture();
    });
    let rebind: pages::settings::ShortcutActionHandler = {
        let entity = entity.clone();
        Rc::new(move |action, window, cx| {
            entity.update(cx, |view, cx| {
                if view.profiles_ctl.writes_blocked() {
                    return;
                }
                view.settings_ctl.begin_shortcut_capture(action);
                view.focus.focus(window, cx);
                cx.notify();
            });
        })
    };
    let unbind: pages::settings::ShortcutActionHandler = {
        let entity = entity.clone();
        Rc::new(move |action, _window, cx| {
            entity.update(cx, |view, cx| {
                if view.profiles_ctl.writes_blocked() {
                    return;
                }
                view.settings_ctl.unbind_shortcut(action);
                cx.notify();
            });
        })
    };
    let reset: pages::settings::ShortcutActionHandler = {
        let entity = entity.clone();
        Rc::new(move |action, _window, cx| {
            entity.update(cx, |view, cx| {
                if view.profiles_ctl.writes_blocked() {
                    return;
                }
                view.settings_ctl.reset_shortcut(action);
                cx.notify();
            });
        })
    };
    pages::settings::ShortcutSettingsHandlers {
        cycle_preset,
        reset_all,
        rebind,
        unbind,
        reset,
        cancel_capture,
    }
}

fn build_capture_settings_handlers(
    entity: &Entity<VistoraView>,
) -> pages::settings::CaptureSettingsHandlers {
    let format = settings_handler(entity, |settings_ctl| {
        let next = settings_ctl
            .settings
            .player_preferences
            .capture
            .sanitized()
            .format
            .next();
        settings_ctl.apply_capture_format_pref(next);
    });
    let include_subtitles = settings_handler(entity, |settings_ctl| {
        let current = settings_ctl
            .settings
            .player_preferences
            .capture
            .sanitized()
            .include_subtitles;
        settings_ctl.apply_capture_include_subtitles_pref(!current);
    });
    let show_buttons = settings_handler(entity, |settings_ctl| {
        let current = settings_ctl
            .settings
            .player_preferences
            .capture
            .sanitized()
            .show_buttons;
        settings_ctl.apply_capture_show_buttons_pref(!current);
    });
    pages::settings::CaptureSettingsHandlers {
        format,
        include_subtitles,
        show_buttons,
    }
}

fn build_playback_settings_handlers(
    entity: &Entity<VistoraView>,
) -> pages::settings::PlaybackSettingsHandlers {
    let repeat_file = settings_handler(entity, |settings_ctl| {
        let current = settings_ctl
            .settings
            .player_preferences
            .playback
            .sanitized()
            .repeat;
        settings_ctl.apply_repeat_default_pref(next_repeat_mode(current));
    });
    let exact_seek = settings_handler(entity, |settings_ctl| {
        let current = settings_ctl.settings.player_preferences.playback.exact_seek;
        settings_ctl.apply_exact_seek_pref(!current);
    });
    let seek_step = settings_handler(entity, |settings_ctl| {
        let current = settings_ctl
            .settings
            .player_preferences
            .playback
            .sanitized()
            .seek_step_secs;
        settings_ctl.apply_seek_step_pref(next_seek_step_secs(current));
    });
    pages::settings::PlaybackSettingsHandlers {
        repeat_file,
        exact_seek,
        seek_step,
    }
}

fn subtitle_style_handler(
    entity: &Entity<VistoraView>,
    apply: impl Fn(&mut SubtitleStyle) + 'static,
) -> pages::settings::SettingsHandler {
    let entity = entity.clone();
    Rc::new(move |_window, cx| {
        entity.update(cx, |view, cx| {
            if view.profiles_ctl.writes_blocked() {
                return;
            }
            let mut style = view
                .settings_ctl
                .settings
                .player_preferences
                .subtitle_style
                .sanitized();
            style.size_percent =
                settings_service::sanitize_subtitle_size(view.settings_ctl.settings.subtitle_size);
            apply(&mut style);
            view.settings_ctl.apply_subtitle_style_pref(style);
            cx.notify();
        });
    })
}

type DialogConfirmHandler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Copy, Debug)]
struct AllowNoVpnDialogCopy {
    title: &'static str,
    description: &'static str,
    confirm_label: &'static str,
}

fn open_allow_no_vpn_dialog(
    focus: FocusHandle,
    copy: AllowNoVpnDialogCopy,
    window: &mut Window,
    cx: &mut App,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) {
    focus.focus(window, cx);
    let on_confirm: DialogConfirmHandler = Rc::new(on_confirm);
    let trigger_focus = focus;
    window.open_alert_dialog(cx, move |alert, _, _| {
        let on_confirm = Rc::clone(&on_confirm);
        let on_close_focus = trigger_focus.clone();
        alert
            .confirm()
            .title(copy.title)
            .description(copy.description)
            .ok_text(copy.confirm_label)
            .ok_variant(ButtonVariant::Danger)
            .cancel_text("Cancel")
            .on_ok(move |_, window, cx| {
                on_confirm(window, cx);
                true
            })
            .on_close(move |_, window, cx| {
                on_close_focus.focus(window, cx);
            })
    });
}

pub(super) fn build_allow_no_vpn_handler(
    entity: &Entity<VistoraView>,
) -> pages::settings::SettingsHandler {
    let entity = entity.clone();
    Rc::new(move |window, cx| {
        let blocked = {
            let view = entity.read(cx);
            view.profiles_ctl.writes_blocked() || view.profiles_ctl.pin_locked()
        };
        if blocked {
            return;
        }
        if entity
            .read(cx)
            .settings_ctl
            .settings
            .allow_torrents_without_vpn
        {
            entity.update(cx, |view, cx| {
                view.set_allow_torrents_without_vpn(false, cx);
            });
            return;
        }
        let focus = entity.read(cx).allow_no_vpn_focus.clone();
        let confirm_entity = entity.clone();
        open_allow_no_vpn_dialog(
            focus,
            AllowNoVpnDialogCopy {
                title: pages::settings::ALLOW_WITHOUT_VPN_TITLE,
                description: pages::settings::ALLOW_WITHOUT_VPN_BODY,
                confirm_label: pages::settings::ALLOW_WITHOUT_VPN_CONFIRM,
            },
            window,
            cx,
            move |_window, cx| {
                confirm_entity.update(cx, |view, cx| {
                    view.set_allow_torrents_without_vpn(true, cx);
                });
            },
        );
    })
}

impl VistoraView {
    pub(crate) fn open_play_without_vpn_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.writes_blocked()
            || self.profiles_ctl.pin_locked()
            || !self.player_ctl.ui.play_without_vpn_offered()
        {
            return;
        }
        let focus = self.focus.clone();
        let entity = cx.entity().clone();
        open_allow_no_vpn_dialog(
            focus,
            AllowNoVpnDialogCopy {
                title: pages::player_panels::PLAY_WITHOUT_VPN_TITLE,
                description: pages::player_panels::PLAY_WITHOUT_VPN_BODY,
                confirm_label: pages::player_panels::PLAY_WITHOUT_VPN_CONFIRM,
            },
            window,
            cx,
            move |window, cx| {
                entity.update(cx, |view, cx| {
                    view.confirm_play_without_vpn(window, cx);
                });
            },
        );
    }

    pub(crate) fn confirm_play_without_vpn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked()
            || self.profiles_ctl.pin_locked()
            || !self.player_ctl.ui.play_without_vpn_offered()
        {
            return;
        }
        self.set_allow_torrents_without_vpn(true, cx);
        if !self.settings_ctl.settings.allow_torrents_without_vpn {
            return;
        }
        if !self.retry_player_playback(window, cx) {
            self.player_ctl.ui.clear_error_for_retry();
            self.player_ctl.backend.retry(cx);
        }
    }

    pub(super) fn build_settings_save_handlers(
        entity: &Entity<Self>,
    ) -> (
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
    ) {
        let on_save_settings: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, Self::save_settings);
            })
        };
        let on_toggle_hash_setting: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    if view.profiles_ctl.writes_blocked() {
                        return;
                    }
                    view.settings_ctl.settings.hash_duplicates =
                        !view.settings_ctl.settings.hash_duplicates;
                    cx.notify();
                });
            })
        };
        let on_cycle_quality: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    if view.profiles_ctl.writes_blocked() {
                        return;
                    }
                    view.settings_ctl.settings.quality_cap =
                        match view.settings_ctl.settings.quality_cap {
                            None => Some(720),
                            Some(720) => Some(1080),
                            Some(1080) => Some(2160),
                            _ => None,
                        };
                    cx.notify();
                });
            })
        };
        let on_toggle_torrent_discovery: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    if view.profiles_ctl.writes_blocked() {
                        return;
                    }
                    view.settings_ctl.settings.torrent_discovery =
                        match view.settings_ctl.settings.torrent_discovery {
                            DiscoveryMode::Public => DiscoveryMode::Local,
                            DiscoveryMode::Local => DiscoveryMode::Public,
                        };
                    cx.notify();
                });
            })
        };
        (
            on_save_settings,
            on_toggle_hash_setting,
            on_cycle_quality,
            on_toggle_torrent_discovery,
        )
    }

    pub(super) fn build_library_handlers(
        entity: &Entity<Self>,
    ) -> (
        pages::library::RescanHandler,
        pages::library::RescanHandler,
        pages::library::RescanHandler,
        pages::library::RescanHandler,
        pages::library::RescanHandler,
    ) {
        let on_rescan_library: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    if view.start_library_rescan(cx) {
                        cx.notify();
                    }
                });
            })
        };
        let on_cancel_library_scan: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.cancel_library_scan(cx);
                });
            })
        };
        let on_toggle_duplicate_view: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.toggle_duplicate_view(cx);
                });
            })
        };
        let on_toggle_hash_duplicates: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.toggle_hash_duplicates(cx);
                });
            })
        };
        let on_hash_duplicate_action: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.hash_duplicate_action(cx);
                });
            })
        };
        (
            on_rescan_library,
            on_cancel_library_scan,
            on_toggle_duplicate_view,
            on_toggle_hash_duplicates,
            on_hash_duplicate_action,
        )
    }

    pub(super) fn build_settings_playback_handlers(
        entity: &Entity<Self>,
    ) -> (
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
        pages::settings::SubtitleStyleHandlers,
        pages::settings::AudioSettingsHandlers,
        pages::settings::CaptureSettingsHandlers,
        pages::settings::PlaybackSettingsHandlers,
    ) {
        let on_toggle_autoplay = settings_handler(entity, |settings_ctl| {
            toggle_autoplay_next_episode(&mut settings_ctl.settings);
        });
        let on_cycle_autoplay_countdown = settings_handler(entity, |settings_ctl| {
            settings_ctl.settings.autoplay_countdown_secs =
                settings_service::next_autoplay_countdown_secs(
                    settings_ctl.settings.autoplay_countdown_secs,
                );
        });
        let on_cycle_subtitle_size = settings_handler(entity, |settings_ctl| {
            let next = next_subtitle_size(settings_ctl.settings.subtitle_size);
            settings_ctl.apply_subtitle_size_pref(next);
        });
        let on_subtitle_delay_down = settings_handler(entity, |settings_ctl| {
            let next = next_subtitle_offset(
                settings_ctl.settings.subtitle_delay_secs,
                -SUBTITLE_OFFSET_STEP_SECS,
            );
            settings_ctl.apply_subtitle_delay_pref(next);
        });
        let on_subtitle_delay_up = settings_handler(entity, |settings_ctl| {
            let next = next_subtitle_offset(
                settings_ctl.settings.subtitle_delay_secs,
                SUBTITLE_OFFSET_STEP_SECS,
            );
            settings_ctl.apply_subtitle_delay_pref(next);
        });
        let on_subtitle_style = build_subtitle_style_handlers(entity);
        let on_audio_settings = build_audio_settings_handlers(entity);
        let on_capture_settings = build_capture_settings_handlers(entity);
        let on_playback_settings = build_playback_settings_handlers(entity);
        (
            on_toggle_autoplay,
            on_cycle_autoplay_countdown,
            on_cycle_subtitle_size,
            on_subtitle_delay_down,
            on_subtitle_delay_up,
            on_subtitle_style,
            on_audio_settings,
            on_capture_settings,
            on_playback_settings,
        )
    }

    pub(super) fn build_misc_handlers(
        entity: &Entity<Self>,
    ) -> (
        pages::settings::ProfileActionHandler,
        pages::settings::StorageActionHandler,
        components::collections::CollectionActionHandler,
        pages::watchlist::SetTabHandler,
        pages::explore::ToggleFiltersHandler,
    ) {
        let on_profile_action: pages::settings::ProfileActionHandler = {
            let entity = entity.clone();
            Rc::new(move |action, window, cx| {
                entity.update(cx, |view, cx| {
                    view.handle_profile_action(action, window, cx);
                });
            })
        };
        let on_storage_action: pages::settings::StorageActionHandler = {
            let entity = entity.clone();
            Rc::new(move |action, window, cx| {
                entity.update(cx, |view, cx| {
                    view.handle_storage_action(action, window, cx);
                });
            })
        };
        let on_collection_action: components::collections::CollectionActionHandler = {
            let entity = entity.clone();
            Rc::new(move |action, window, cx| {
                entity.update(cx, |view, cx| {
                    view.handle_collection_action(action, window, cx);
                });
            })
        };
        let on_set_watchlist_tab: pages::watchlist::SetTabHandler = {
            let entity = entity.clone();
            Rc::new(move |tab, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.watchlist_ctl.watchlist_tab = tab;
                    cx.notify();
                });
            })
        };
        let on_toggle_explore_filters: pages::explore::ToggleFiltersHandler = {
            let entity = entity.clone();
            Rc::new(move |window, cx| {
                entity.update(cx, |view, cx| {
                    let opening = !view.explore_ctl.explore_filters_visible;
                    view.explore_ctl.explore_filters_visible = opening;
                    if !opening {
                        view.explore_ctl.explore_filters_focus.focus(window, cx);
                    }
                    cx.notify();
                });
            })
        };
        (
            on_profile_action,
            on_storage_action,
            on_collection_action,
            on_set_watchlist_tab,
            on_toggle_explore_filters,
        )
    }
}
