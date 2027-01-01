//! Local profile metadata, PIN protection, and persistence service.

mod model;
mod pin;
mod store;

pub use model::{Avatar, Profile};
pub use store::{create, set_default, set_pin};

pub(crate) use model::ProfileList;
pub(crate) use pin::{PIN_INCORRECT_MESSAGE, PinStatus, PinThrottle, PinVerify};
pub(crate) use store::{
    change_pin, delete, list, load, remove_pin, rename_display, set_avatar, verify_pin,
};

pub(crate) fn parse_profile_slug(value: Option<&str>) -> Option<String> {
    playr::backend::history::parse_profile_value(value)
}

pub(crate) fn env_profile_slug() -> Option<String> {
    playr::backend::history::env_profile()
}

pub(crate) fn validate_new_pin(pin: &str) -> super::super::error::Result<()> {
    pin::validate_new_pin(pin)
}
