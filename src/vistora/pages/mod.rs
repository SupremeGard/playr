//! Page views. Each page renders DTOs from the service layer plus handler
//! callbacks owned by the shell; no page touches the backend directly.

pub mod collection;
pub mod details;
pub mod explore;
pub mod history;
pub mod home;
pub mod library;
pub mod player;
pub mod search;
pub mod settings;
pub mod statistics;
pub mod watchlist;
