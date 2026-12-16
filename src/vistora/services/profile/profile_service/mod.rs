//! Local profile metadata manager (issue #57).
//!
//! Profiles are identified by their slug (see `history::valid_profile_slug`);
//! the slug is the path key and is immutable in this slice. Each named
//! profile may carry one small metadata file beside its state:
//!
//! ```text
//! <state>/playr/profiles/<slug>/profile.json
//! ```
//!
//! The legitimate default profile (`""`) keeps its metadata *beside the
//! canonical settings file* instead (`<state>/playr/profile.json`) — it never
//! gets a `profiles/<slug>` directory, so pre-profile installs keep exactly
//! their existing files. Metadata is additive: a profile directory without
//! `profile.json` (one created by the CLI or a hand-edited install) is still
//! listed, with a default avatar and an empty display name.
//!
//! The store is deliberately small: display name, avatar choice (a bundled
//! monogram colour set — no network avatars or image files) and creation
//! time. Writes go through `crate::util::atomic_write_unique` (issue #51),
//! named profile directories are created/checked through
//! `history::{ensure_profile_dir,check_profile_dir}` (symlink containment),
//! and an unparseable `profile.json` is quarantined rather than overwritten.
//!
//! Switching profiles is a boot-time decision: the UI persists the choice in
//! the canonical settings `profile` field (and mirrors `$PLAYR_PROFILE`),
//! then restarts the process. There is no live hot-swap here.
//!
//! Optional PIN protection (issue #58): a profile may carry a PIN whose
//! Argon2id PHC string (salt + hash + params, produced by the RustCrypto
//! `argon2` crate — never plaintext, never a hand-rolled hash) is stored in
//! the same `profile.json` as the `pin_phc` field, written through the same
//! 0600 atomic helper. A missing/`null` field means unprotected (every
//! pre-existing profile); a present-but-invalid field is *corrupt* and
//! fails closed — the profile stays locked rather than falling open to
//! unprotected. Verification throttling is in-memory exponential backoff
//! ([`PinThrottle`]): it resets on success and on process restart, and is
//! deliberately not persisted (a persisted lockout could brick the profile;
//! the PIN is still required after a restart). Honest scope: the PIN gates
//! the Vistora UI only — state files are not encrypted, so anyone with
//! filesystem access can read or remove `profile.json`. It protects casual
//! shared-device access, not a determined local attacker.

mod model;
mod pin;
mod store;

// Only the slice the UI integration test names (via
// `vistora::test_api::profile_service`) stays `pub`; every other
// re-export is crate-internal after issue #104 privatised VISTORA.
pub use model::{Avatar, Profile};
pub use store::{create, set_default, set_pin};

pub(crate) use model::ProfileList;
pub(crate) use pin::{PIN_INCORRECT_MESSAGE, PinStatus, PinThrottle, PinVerify};
pub(crate) use store::{
    change_pin, delete, list, load, remove_pin, rename_display, set_avatar, verify_pin,
};
