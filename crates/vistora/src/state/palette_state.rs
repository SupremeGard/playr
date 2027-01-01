use gpui_kit::component::input::InputState;
use gpui_kit::{Entity, FocusHandle};

use super::super::services::command_palette::{
    self as palette_service, PaletteCommand, PaletteState,
};
use super::super::services::history_service::HistoryItem;

#[derive(Debug)]
pub(crate) struct PaletteShellState {
    pub(crate) palette_input: Entity<InputState>,
    pub(crate) palette: PaletteState,
    pub(crate) palette_commands: Vec<PaletteCommand>,
    pub(crate) palette_scroll: gpui_kit::ScrollHandle,
    pub(crate) recent_commands: Vec<String>,
    pub(crate) palette_prior_focus: Option<FocusHandle>,
    pub(crate) notifications_open: bool,
    pub(crate) profile_menu_open: bool,
}

impl PaletteShellState {
    pub(crate) const fn close_notifications(&mut self) {
        self.notifications_open = false;
    }

    pub(crate) const fn toggle_notifications(&mut self) {
        self.notifications_open = !self.notifications_open;
    }

    pub(crate) const fn close_profile_menu(&mut self) {
        self.profile_menu_open = false;
    }

    pub(crate) const fn toggle_profile_menu(&mut self) {
        self.profile_menu_open = !self.profile_menu_open;
        if self.profile_menu_open {
            self.notifications_open = false;
        }
    }

    pub(crate) fn visible_ids(&self, query: &str) -> Vec<String> {
        palette_service::filter_commands(&self.palette_commands, query, &self.recent_commands)
            .iter()
            .map(|command| command.id.clone())
            .collect()
    }

    pub(crate) fn rebuild_commands(&mut self, history: &[HistoryItem]) {
        self.palette_commands = palette_service::build_commands(history);
    }

    pub(crate) fn record_recent(&mut self, id: &str) -> bool {
        palette_service::record_recent(&mut self.recent_commands, id)
    }

    pub(crate) fn set_recent_commands(&mut self, commands: Vec<String>) {
        self.recent_commands = commands;
    }

    pub(crate) fn take_command_for_run(
        &mut self,
        id: &str,
    ) -> Option<(PaletteCommand, Option<FocusHandle>)> {
        if !self.palette.is_open() {
            return None;
        }
        let command = self
            .palette_commands
            .iter()
            .find(|candidate| candidate.id == id)?
            .clone();
        let prior = self.palette_prior_focus.take();
        self.palette.close();
        Some((command, prior))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "vistora-tests")]
    fn palette_state_fixture(
        cx: &mut gpui_kit::TestAppContext,
    ) -> (super::PaletteShellState, super::FocusHandle) {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                let input = cx.new(|cx| super::InputState::new(window, cx));
                let focus = gpui_kit::Focusable::focus_handle(input.read(cx), cx);
                created = Some((input, focus));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        let (input, focus) = created.expect("window builder ran");
        (
            super::PaletteShellState {
                palette_input: input,
                palette: super::PaletteState::new(),
                palette_commands: Vec::new(),
                palette_scroll: gpui_kit::ScrollHandle::new(),
                recent_commands: Vec::new(),
                palette_prior_focus: None,
                notifications_open: false,
                profile_menu_open: false,
            },
            focus,
        )
    }

    #[cfg(feature = "vistora-tests")]
    fn palette_test_command(
        id: &str,
        title: &str,
        category: super::palette_service::PaletteCategory,
        keywords: &str,
        action: super::palette_service::PaletteAction,
    ) -> super::palette_service::PaletteCommand {
        super::palette_service::PaletteCommand {
            id: id.to_string(),
            title: title.to_string(),
            category,
            keywords: keywords.to_string(),
            action,
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_notifications_toggle_and_close(cx: &mut gpui_kit::TestAppContext) {
        let (mut state, _focus) = palette_state_fixture(cx);
        assert!(!state.notifications_open, "popover starts closed");
        state.toggle_notifications();
        assert!(state.notifications_open, "toggle opens the popover");
        state.toggle_notifications();
        assert!(!state.notifications_open, "a second toggle closes it");
        state.notifications_open = true;
        state.close_notifications();
        assert!(!state.notifications_open, "close always closes");
        state.close_notifications();
        assert!(!state.notifications_open, "close is idempotent");
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_profile_menu_and_notifications_are_mutually_exclusive(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (mut state, _focus) = palette_state_fixture(cx);
        state.notifications_open = true;
        state.toggle_profile_menu();
        assert!(state.profile_menu_open, "toggle opens the avatar menu");
        assert!(
            !state.notifications_open,
            "opening the avatar menu closes notifications"
        );
        state.close_profile_menu();
        assert!(!state.profile_menu_open, "close always closes the menu");
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_visible_ids_recents_first_then_query_filtering(cx: &mut gpui_kit::TestAppContext) {
        use super::palette_service::PaletteCategory;

        let (mut state, _focus) = palette_state_fixture(cx);
        state.palette_commands = vec![
            palette_test_command(
                "a-cmd",
                "Alpha",
                PaletteCategory::GoTo,
                "apple fruit",
                super::palette_service::PaletteAction::GoTo(
                    super::palette_service::PaletteDestination::Home,
                ),
            ),
            palette_test_command(
                "b-cmd",
                "Beta",
                PaletteCategory::Action,
                "banana doctor",
                super::palette_service::PaletteAction::ScanLibrary,
            ),
        ];
        state.recent_commands = vec!["b-cmd".to_string()];

        assert_eq!(
            state.visible_ids(""),
            ["b-cmd", "a-cmd"],
            "an empty query lists recent commands first, then build order"
        );
        assert_eq!(
            state.visible_ids("alp"),
            ["a-cmd"],
            "a title-prefix query keeps only the matching command"
        );
        assert_eq!(
            state.visible_ids("doctor"),
            ["b-cmd"],
            "a keyword-only query keeps only the keyword-matching command"
        );
        assert!(
            state.visible_ids("zzzznope").is_empty(),
            "a query with no matches yields no visible ids"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_rebuild_commands_from_empty_history(cx: &mut gpui_kit::TestAppContext) {
        let (mut state, _focus) = palette_state_fixture(cx);
        state.palette_commands = vec![palette_test_command(
            "stale-cmd",
            "Stale",
            super::palette_service::PaletteCategory::Action,
            "stale",
            super::palette_service::PaletteAction::ScanLibrary,
        )];

        state.rebuild_commands(&[]);

        assert_eq!(
            state.palette_commands,
            super::palette_service::build_commands(&[]),
            "empty-history rebuild installs exactly the service command list"
        );
        let go_home = state
            .palette_commands
            .iter()
            .find(|command| command.id == "go-home")
            .expect("go-home command present");
        assert_eq!(
            go_home.action,
            super::palette_service::PaletteAction::GoTo(
                super::palette_service::PaletteDestination::Home
            ),
            "go-home dispatches the Home page switch"
        );
        assert!(
            !state
                .palette_commands
                .iter()
                .any(|command| command.id.starts_with("play-recent-")),
            "empty history rebuilds no play-recent commands"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_record_recent_move_to_front_and_change_reporting(cx: &mut gpui_kit::TestAppContext) {
        let (mut state, _focus) = palette_state_fixture(cx);

        assert!(state.record_recent("x"), "first record reports a change");
        assert_eq!(
            state.recent_commands,
            ["x"],
            "the recorded id lands in recents"
        );
        assert!(
            !state.record_recent("x"),
            "re-recording the front id changes nothing and reports no change"
        );
        assert_eq!(
            state.recent_commands,
            ["x"],
            "re-recording the front id leaves recents untouched"
        );

        assert!(state.record_recent("y"), "a new id reports a change");
        assert_eq!(
            state.recent_commands,
            ["y", "x"],
            "the newest id lands at the front"
        );
        assert!(
            state.record_recent("x"),
            "re-recording a non-front id moves it and reports a change"
        );
        assert_eq!(
            state.recent_commands,
            ["x", "y"],
            "the re-recorded id moves to the front without duplicating"
        );
        assert!(
            !state.record_recent("  "),
            "a blank id records nothing and reports no change"
        );
        assert_eq!(
            state.recent_commands,
            ["x", "y"],
            "a blank id leaves recents untouched"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_set_recent_commands_replaces_preset(cx: &mut gpui_kit::TestAppContext) {
        let (mut state, _focus) = palette_state_fixture(cx);
        state.recent_commands = vec!["stale-cmd".to_string()];

        state.set_recent_commands(vec!["go-home".to_string(), "toggle-sidebar".to_string()]);

        assert_eq!(
            state.recent_commands,
            vec!["go-home".to_string(), "toggle-sidebar".to_string()],
            "set_recent_commands replaces the preset recent commands"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_take_command_for_run_guards_unknown_and_closes(cx: &mut gpui_kit::TestAppContext) {
        use super::palette_service::PaletteCategory;

        let (mut state, focus) = palette_state_fixture(cx);
        state.palette_commands = vec![
            palette_test_command(
                "a-cmd",
                "Alpha",
                PaletteCategory::GoTo,
                "apple",
                super::palette_service::PaletteAction::GoTo(
                    super::palette_service::PaletteDestination::Home,
                ),
            ),
            palette_test_command(
                "b-cmd",
                "Beta",
                PaletteCategory::Action,
                "banana",
                super::palette_service::PaletteAction::ScanLibrary,
            ),
        ];
        state.palette_prior_focus = Some(focus.clone());

        assert!(
            state.take_command_for_run("a-cmd").is_none(),
            "a closed palette takes no command for running"
        );
        assert!(
            !state.palette.is_open(),
            "the closed-palette guard leaves the palette closed"
        );
        assert_eq!(
            state.palette_prior_focus,
            Some(focus.clone()),
            "the closed-palette guard leaves the prior focus untouched"
        );

        state
            .palette
            .open(vec!["a-cmd".to_string(), "b-cmd".to_string()]);

        assert!(
            state.take_command_for_run("nope").is_none(),
            "an unknown id takes no command for running"
        );
        assert!(
            state.palette.is_open(),
            "an unknown id leaves the palette open"
        );
        assert_eq!(
            state.palette_prior_focus,
            Some(focus.clone()),
            "an unknown id leaves the prior focus untouched"
        );

        let taken = state
            .take_command_for_run("b-cmd")
            .expect("a known id while open is taken for running");
        assert_eq!(taken.0.id, "b-cmd", "the known command is handed back");
        assert_eq!(
            taken.0.action,
            super::palette_service::PaletteAction::ScanLibrary,
            "the handed-back command carries its built action"
        );
        assert_eq!(
            taken.1,
            Some(focus.clone()),
            "the captured prior focus is handed back with the command"
        );
        assert!(
            !state.palette.is_open(),
            "taking a command for running closes the palette"
        );
        assert!(
            state.palette_prior_focus.is_none(),
            "taking the command consumes the stored prior focus"
        );
        assert!(
            state.take_command_for_run("a-cmd").is_none(),
            "a second take after close returns None"
        );
    }
}
