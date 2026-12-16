//! Page views. Each page renders DTOs from the service layer plus handler
//! callbacks owned by the shell; no page touches the backend directly.

pub(crate) mod collection;
pub(crate) mod details;
pub(crate) mod explore;
pub(crate) mod history;
pub(crate) mod home;
pub(crate) mod library;
pub(crate) mod player;
pub(crate) mod search;
pub(crate) mod settings;
pub(crate) mod statistics;
pub(crate) mod watchlist;
