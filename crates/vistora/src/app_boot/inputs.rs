use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Entity, Subscription, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{ProfileInputs, SettingsInputs};
use super::super::services::settings_service::UserSettings;
use super::super::services::storage_service;
use super::super::state::player_ui_state::{AudioEffectsCommand, PlayerCommand, PlayerMenu};

impl VistoraView {
    pub(super) fn new_explore_query(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search within your library…"));
        let subscription = cx.subscribe_in(&input, window, |this, state, event, _window, cx| {
            if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                this.explore_ctl.catalog_filters.query = state.read(cx).value().to_string();
                cx.notify();
            }
        });
        (input, subscription)
    }

    pub(super) fn new_settings_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
        settings: &UserSettings,
        backup_dir: &std::path::Path,
    ) -> SettingsInputs {
        let player =
            cx.new(|cx| InputState::new(window, cx).default_value(settings.player.clone()));
        let subtitle = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.subtitle_lang.clone().unwrap_or_default())
        });
        let library = cx
            .new(|cx| InputState::new(window, cx).default_value(settings.library_dirs.join("; ")));
        let ytdlp = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.ytdlp_bin.clone().unwrap_or_default())
        });
        let tmdb_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .default_value(settings.tmdb_api_key.clone().unwrap_or_default())
        });
        let opensubtitles_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .default_value(settings.opensubtitles_api_key.clone().unwrap_or_default())
        });
        let vpn = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.vpn_iface.clone().unwrap_or_default())
        });
        let artwork_cap = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.artwork_cache_cap_mib.to_string())
        });
        let backup_path = cx.new(|cx| {
            InputState::new(window, cx).default_value(
                storage_service::default_backup_path(backup_dir)
                    .display()
                    .to_string(),
            )
        });
        let capture_screenshots_folder = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Pictures/Vistora (default)")
                .default_value(
                    settings
                        .player_preferences
                        .capture
                        .screenshots_folder
                        .clone()
                        .unwrap_or_default(),
                )
        });
        let capture_recordings_folder = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Videos/Vistora (default)")
                .default_value(
                    settings
                        .player_preferences
                        .capture
                        .recordings_folder
                        .clone()
                        .unwrap_or_default(),
                )
        });
        SettingsInputs {
            player,
            subtitle,
            library,
            ytdlp,
            tmdb_key,
            opensubtitles_key,
            vpn,
            artwork_cap,
            backup_path,
            capture_screenshots_folder,
            capture_recordings_folder,
        }
    }

    pub(super) fn new_player_subtitle_search_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Entity<InputState>, Vec<Subscription>) {
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Movie or show title"));
        let language =
            cx.new(|cx| InputState::new(window, cx).placeholder("Language (for example en)"));
        let title_subscription = cx.subscribe_in(
            &title,
            window,
            |this, state, event, window, cx| match event {
                InputEvent::Change => {
                    this.player_ctl.ui.subtitle_search.query =
                        state.read(cx).value().trim().to_string();
                    if this.player_ctl.ui.subtitle_search.open {
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    if this.player_ctl.ui.subtitle_search.open {
                        this.handle_player_command(PlayerCommand::RunSubtitleSearch, window, cx);
                    }
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        let language_subscription = cx.subscribe_in(
            &language,
            window,
            |this, state, event, window, cx| match event {
                InputEvent::Change => {
                    this.player_ctl.ui.subtitle_search.language =
                        state.read(cx).value().trim().to_string();
                    if this.player_ctl.ui.subtitle_search.open {
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    if this.player_ctl.ui.subtitle_search.open {
                        this.handle_player_command(PlayerCommand::RunSubtitleSearch, window, cx);
                    }
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        (
            title,
            language,
            vec![title_subscription, language_subscription],
        )
    }

    pub(super) fn new_player_video_filter_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("FFmpeg filters, e.g. hflip,eq=contrast=1.2")
        });
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, state, event, window, cx| match event {
                    InputEvent::Change => {
                        this.player_ctl.ui.video_filter_draft = state.read(cx).value().to_string();
                        if this.player_ctl.ui.is_menu_open(PlayerMenu::Video) {
                            cx.notify();
                        }
                    }
                    InputEvent::PressEnter { .. } => {
                        if this.player_ctl.ui.is_menu_open(PlayerMenu::Video) {
                            this.handle_player_command(
                                PlayerCommand::ApplyVideoCustomFilters,
                                window,
                                cx,
                            );
                        }
                    }
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            );
        (input, subscription)
    }

    pub(super) fn new_player_audio_effects_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Entity<InputState>, Vec<Subscription>) {
        let filter = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("FFmpeg audio filters, e.g. volume=-3dB,equalizer=f=100:g=3")
        });
        let preset_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Custom preset name"));
        let filter_subscription = cx.subscribe_in(
            &filter,
            window,
            |this, state, event, window, cx| match event {
                InputEvent::Change => {
                    this.player_ctl.ui.audio_filter_draft = state.read(cx).value().to_string();
                    if this.player_ctl.ui.is_menu_open(PlayerMenu::AudioEffects) {
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    if this.player_ctl.ui.is_menu_open(PlayerMenu::AudioEffects) {
                        this.handle_player_command(
                            PlayerCommand::AudioEffects(AudioEffectsCommand::ApplyCustomFilters),
                            window,
                            cx,
                        );
                    }
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        let preset_subscription = cx.subscribe_in(
            &preset_name,
            window,
            |this, state, event, window, cx| match event {
                InputEvent::Change => {
                    this.player_ctl.ui.audio_preset_name_draft = state.read(cx).value().to_string();
                    if this.player_ctl.ui.is_menu_open(PlayerMenu::AudioEffects) {
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    if this.player_ctl.ui.is_menu_open(PlayerMenu::AudioEffects) {
                        this.handle_player_command(
                            PlayerCommand::AudioEffects(AudioEffectsCommand::SavePreset),
                            window,
                            cx,
                        );
                    }
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        (
            filter,
            preset_name,
            vec![filter_subscription, preset_subscription],
        )
    }

    pub(super) fn new_player_goto_time_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("mm:ss or hh:mm:ss, e.g. 1:23"));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, state, event, window, cx| match event {
                    InputEvent::Change => {
                        this.player_ctl.ui.goto_time_draft = state.read(cx).value().to_string();
                        this.player_ctl.ui.goto_time_error = None;
                        if this.player_ctl.ui.goto_time_open {
                            cx.notify();
                        }
                    }
                    InputEvent::PressEnter { .. } => {
                        if this.player_ctl.ui.goto_time_open {
                            this.handle_player_command(PlayerCommand::SubmitGoToTime, window, cx);
                        }
                    }
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            );
        (input, subscription)
    }

    pub(super) fn new_profile_inputs(window: &mut Window, cx: &mut Context<Self>) -> ProfileInputs {
        let new_slug =
            cx.new(|cx| InputState::new(window, cx).placeholder("New profile slug (e.g. alice)"));
        let new_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Display name (optional)"));
        let rename = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Display name (blank shows the slug)")
        });
        let delete =
            cx.new(|cx| InputState::new(window, cx).placeholder("Type the slug to confirm"));
        let pin_current = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Current PIN")
        });
        let pin_new = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("New PIN")
        });
        let pin_confirm = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Confirm new PIN")
        });
        ProfileInputs {
            new_slug,
            new_name,
            rename,
            delete,
            pin_current,
            pin_new,
            pin_confirm,
        }
    }

    pub(super) fn new_search_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search titles, or paste a link"));
        let subscription =
            cx.subscribe_in(
                &search,
                window,
                |this, state, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        let query = state.read(cx).value().to_string();
                        this.on_search_enter(&query, window, cx);
                    }
                    InputEvent::Change => {
                        let query = state.read(cx).value().to_string();
                        this.on_search_text_changed(&query, cx);
                    }
                    InputEvent::Focus => {
                        this.palette_ctl.close_notifications();
                        this.palette_ctl.close_profile_menu();
                        cx.notify();
                    }
                    InputEvent::Blur => cx.notify(),
                },
            );
        (search, subscription)
    }

    pub(super) fn new_palette_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let palette_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Type a command…  ↑↓ to move, Enter to run, Esc to close")
        });
        let palette_subscription = cx.subscribe_in(
            &palette_input,
            window,
            |this, state, event, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    this.run_selected_palette_command(window, cx);
                }
                InputEvent::Change => {
                    let query = state.read(cx).value().to_string();
                    this.on_palette_query_changed(&query, cx);
                }
                _ => {}
            },
        );
        (palette_input, palette_subscription)
    }

    pub(super) fn new_filter_preset_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let filter_preset_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Preset name"));
        let filter_preset_subscription = cx.subscribe_in(
            &filter_preset_name,
            window,
            |this, _state, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_filter_preset_name(window, cx);
                }
            },
        );
        (filter_preset_name, filter_preset_subscription)
    }

    fn submit_filter_preset_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = Self::raw_input_value(&self.explore_ctl.filter_preset_name.clone(), cx);
        let filters = self.explore_ctl.catalog_filters.clone();
        self.persist_filter_preset(&name, filters, cx);
        Self::clear_input(&self.explore_ctl.filter_preset_name.clone(), window, cx);
        cx.notify();
    }

    pub(super) fn focus_lost_subscription(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.on_focus_lost(window, |view, window, cx| {
            view.on_focus_lost_claim_root(window, cx);
        })
    }

    pub(super) fn new_downloads_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste a magnet, video URL, or title (e.g. Severance S01E02)")
        });
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, _state, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.submit_download_input(window, cx),
                    InputEvent::Change => {
                        let cleared_error = this.downloads_ctl.add_error.take().is_some();
                        if cleared_error {
                            cx.notify();
                        }
                    }
                    _ => {}
                },
            );
        (input, subscription)
    }

    pub(super) fn new_share_dialog_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (
        Entity<InputState>,
        Entity<InputState>,
        Subscription,
        Subscription,
    ) {
        let share_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("File or folder path to share"));
        let share_subscription = cx.subscribe_in(
            &share_input,
            window,
            |this, _state, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit_share(window, cx),
                InputEvent::Change if this.downloads_ctl.share_error.take().is_some() => {
                    cx.notify();
                }
                _ => {}
            },
        );
        let export_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Absolute .torrent export path"));
        let export_subscription =
            cx.subscribe_in(&export_input, window, |this, _state, event, _window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.confirm_torrent_export(cx);
                }
            });
        (
            share_input,
            export_input,
            share_subscription,
            export_subscription,
        )
    }

    pub(super) fn new_pin_gate_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let pin_gate_input =
            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("PIN"));
        let pin_gate_subscription = cx.subscribe_in(
            &pin_gate_input,
            window,
            |this, _state, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_pin_gate(window, cx);
                }
            },
        );

        (pin_gate_input, pin_gate_subscription)
    }

    pub(super) fn new_collection_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Entity<InputState>) {
        let new_name = cx.new(|cx| InputState::new(window, cx).placeholder("New collection name"));
        let rename = cx.new(|cx| InputState::new(window, cx).placeholder("Collection name"));
        (new_name, rename)
    }
}
