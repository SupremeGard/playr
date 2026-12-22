use gpui_kit::{KeyBinding, actions};

pub use crate::state::navigation_state::Page;

actions!(
    vistora,
    [
        Quit,
        FocusPalette,
        PlayerToggle,
        PlayerSeekBack,
        PlayerSeekForward,
        PlayerFullscreen,
        PlayerMute,
        PlayerVolumeUp,
        PlayerVolumeDown,
        PlayerCycleSpeed,
        PlayerNextEpisode,
        PlayerPrevEpisode,
        PlayerBack
    ]
);

pub(crate) const CONTEXT: &str = "Vistora";

pub(crate) const PALETTE_CONTEXT: &str = "VistoraPalette";

/// Register global keybindings. Must run after `gpui_kit::init` and before
/// any `cx.set_menus` call.
pub fn bind_keys(cx: &mut gpui_kit::App) {
    let (quit, palette) = if cx.platform_info().is_mac() {
        ("cmd-q", "cmd-k")
    } else {
        ("ctrl-q", "ctrl-k")
    };
    cx.bind_keys([
        KeyBinding::new(quit, Quit, Some(CONTEXT)),
        KeyBinding::new(palette, FocusPalette, Some(CONTEXT)),
        KeyBinding::new(
            palette,
            FocusPalette,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(palette, FocusPalette, Some(PALETTE_CONTEXT)),
    ]);
    cx.bind_keys([
        KeyBinding::new(
            "space",
            PlayerToggle,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "k",
            PlayerToggle,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "left",
            PlayerSeekBack,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "right",
            PlayerSeekForward,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "f",
            PlayerFullscreen,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new("m", PlayerMute, Some(crate::pages::player::PLAYER_CONTEXT)),
        KeyBinding::new(
            "escape",
            PlayerBack,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "up",
            PlayerVolumeUp,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "down",
            PlayerVolumeDown,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            ",",
            PlayerCycleSpeed,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            ".",
            PlayerCycleSpeed,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "shift-,",
            PlayerCycleSpeed,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "shift-.",
            PlayerCycleSpeed,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "n",
            PlayerNextEpisode,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "p",
            PlayerPrevEpisode,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
    ]);
}
