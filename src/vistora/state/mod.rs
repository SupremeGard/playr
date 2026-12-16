//! Extracted cluster-state modules (issue #127): the `*_ctl` state
//! machines owned by the shell in `app.rs`, grouped under `state/`
//! instead of loose at the `vistora` root. Pure layout move — no
//! state logic lives here beyond the modules' own definitions.

pub(crate) mod collections_state;
pub(crate) mod details_state;
pub(crate) mod explore_state;
pub(crate) mod history_state;
pub(crate) mod home_state;
pub(crate) mod library_state;
pub(crate) mod palette_state;
pub(crate) mod player_ui_state;
pub(crate) mod profiles_state;
pub(crate) mod search_state;
pub(crate) mod settings_form_state;
pub(crate) mod trending_state;
pub(crate) mod watchlist_state;
