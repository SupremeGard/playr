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

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::error::{Result, ServiceError};
use super::settings_service;
use crate::history;

/// The default (profile-less) profile slug.
pub const DEFAULT_PROFILE_SLUG: &str = "";

/// Metadata file name inside a profile directory (and beside the canonical
/// settings file for the default profile).
pub const PROFILE_METADATA_FILE: &str = "profile.json";

/// Subdirectory of the state home holding named profiles.
pub const PROFILES_DIR: &str = "profiles";

/// Longest display name kept, in characters (cosmetic only).
const MAX_DISPLAY_NAME_CHARS: usize = 40;

/// Shortest accepted PIN, in characters (issue #58 policy).
pub const PIN_MIN_CHARS: usize = 4;
/// Longest accepted PIN, in characters (issue #58 policy).
pub const PIN_MAX_CHARS: usize = 64;

/// Generic PIN-failure message: wrong PIN, change/remove with a wrong
/// current PIN, and corrupt credential blocks all surface exactly this,
/// so a refusal never reveals whether a PIN exists or what was typed.
pub const PIN_INCORRECT_MESSAGE: &str = "Incorrect PIN";

/// Argon2 parameter ceilings accepted from a stored PHC string. Hashes
/// this build produces use the crate defaults (m=19456 KiB, t=2, p=1);
/// anything outside these bounds is treated as a corrupt credential
/// block (fail closed) instead of being handed to the KDF, so a
/// hand-edited `m=999999999` cannot trigger a giant allocation.
const MAX_PIN_M_COST: u32 = 262_144;
const MAX_PIN_T_COST: u32 = 20;
const MAX_PIN_P_COST: u32 = 16;

/// Cap for the in-memory PIN-failure backoff, in seconds.
const PIN_BACKOFF_CAP_SECS: u64 = 60;

/// PIN protection state of a profile (issue #58). Carries no credential
/// material: the PHC string itself never leaves this module inside a
/// [`Profile`], so it cannot leak through `Debug` formatting or the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PinStatus {
    /// No PIN set (missing/`null` `pin_phc`): every legacy profile.
    #[default]
    Unprotected,
    /// A valid Argon2id credential is stored.
    Protected,
    /// A `pin_phc` value is present but invalid (wrong type, unparsable
    /// PHC, absurd params). Fails closed: the profile requires unlock
    /// and no PIN verifies against it.
    Corrupt,
}

impl PinStatus {
    /// Whether this profile must be unlocked before its state loads:
    /// protected *and* corrupt profiles both gate (fail closed).
    #[must_use]
    pub const fn requires_unlock(self) -> bool {
        matches!(self, Self::Protected | Self::Corrupt)
    }

    /// Whether a valid PIN credential is stored.
    #[must_use]
    pub const fn is_protected(self) -> bool {
        matches!(self, Self::Protected)
    }
}

/// Outcome of a PIN verification attempt (issue #58). `Incorrect` and
/// `Corrupt` intentionally collapse to [`PIN_INCORRECT_MESSAGE`] at the
/// UI layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinVerify {
    /// The profile has no PIN; nothing to verify.
    Unprotected,
    /// The PIN matches the stored Argon2id hash.
    Correct,
    /// The PIN does not match.
    Incorrect,
    /// The stored credential block is damaged; nothing verifies.
    Corrupt,
}

/// Exponential backoff after consecutive PIN failures (issue #58):
/// 0 attempts → no delay, then 1s, 2s, 4s, 8s, 16s, 32s, capped at 60s.
/// Pure function of the failure count — callers/tests inject the clock.
#[must_use]
pub fn pin_backoff_delay(failed_attempts: u32) -> Duration {
    if failed_attempts == 0 {
        return Duration::ZERO;
    }
    let shift = failed_attempts.saturating_sub(1).min(6);
    Duration::from_secs((1_u64 << shift).min(PIN_BACKOFF_CAP_SECS))
}

/// In-memory PIN-attempt throttle (issue #58): consecutive failures impose
/// [`pin_backoff_delay`]; a success (or a process restart — nothing here
/// persists) resets it. No persisted lockout exists, so a forgotten
/// throttle can never brick the profile; the PIN itself is still required.
#[derive(Debug, Clone, Copy, Default)]
pub struct PinThrottle {
    failures: u32,
    blocked_until: Option<Instant>,
}

impl PinThrottle {
    /// A fresh throttle with no failures.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Consecutive failures since the last success/restart.
    #[must_use]
    pub const fn failures(&self) -> u32 {
        self.failures
    }

    /// Backoff still remaining at `now` (zero when attempts are allowed).
    #[must_use]
    pub fn retry_after(&self, now: Instant) -> Duration {
        self.blocked_until
            .map_or(Duration::ZERO, |until| until.saturating_duration_since(now))
    }

    /// Record a failure at `now`; returns the backoff now in force.
    pub fn record_failure(&mut self, now: Instant) -> Duration {
        self.failures = self.failures.saturating_add(1);
        let delay = pin_backoff_delay(self.failures);
        self.blocked_until = Some(now + delay);
        delay
    }

    /// Record a success: the failure count and any backoff reset.
    pub const fn record_success(&mut self) {
        self.failures = 0;
        self.blocked_until = None;
    }
}

/// Stored PIN credential inside [`Metadata`] (never on [`Profile`]).
/// `Corrupt` keeps the offending JSON verbatim so metadata rewrites
/// (rename/avatar) preserve a damaged block instead of silently
/// stripping it — stripping would fail open to unprotected.
#[derive(Clone, PartialEq, Eq, Default)]
enum PinCredential {
    #[default]
    None,
    /// Valid Argon2id PHC string (salt + params + hash).
    Valid(String),
    /// Present but invalid `pin_phc` value, kept verbatim.
    Corrupt(Value),
}

/// Redacted `Debug`: a valid credential's PHC string (salt + hash) must
/// never reach a log line through a stray `{:?}` on metadata.
impl std::fmt::Debug for PinCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Valid(_) => f.write_str("Valid(<redacted>)"),
            Self::Corrupt(_) => f.write_str("Corrupt(<redacted>)"),
        }
    }
}

impl PinCredential {
    const fn status(&self) -> PinStatus {
        match self {
            Self::None => PinStatus::Unprotected,
            Self::Valid(_) => PinStatus::Protected,
            Self::Corrupt(_) => PinStatus::Corrupt,
        }
    }
}

/// Validate a *new* PIN against the issue #58 policy. Error strings are
/// fixed text: they never echo the PIN.
fn validate_new_pin(pin: &str) -> Result<()> {
    let chars = pin.chars().count();
    if chars < PIN_MIN_CHARS {
        return Err(ServiceError::Message(format!(
            "PIN must be at least {PIN_MIN_CHARS} characters"
        )));
    }
    if chars > PIN_MAX_CHARS {
        return Err(ServiceError::Message(format!(
            "PIN must be at most {PIN_MAX_CHARS} characters"
        )));
    }
    if pin.chars().any(char::is_control) {
        return Err(ServiceError::Message(
            "PIN must not contain control characters".to_string(),
        ));
    }
    Ok(())
}

/// Hash `pin` with Argon2id (crate defaults) and a fresh random salt,
/// returning the PHC string (`$argon2id$v=19$m=…,t=…,p=…$salt$hash`).
/// The PIN itself is never stored or logged; KDF errors collapse to a
/// fixed string so no credential material can surface in a message.
fn hash_pin(pin: &str) -> Result<String> {
    use argon2::password_hash::PasswordHasher as _;
    validate_new_pin(pin)?;
    argon2::Argon2::default()
        .hash_password(pin.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|_| ServiceError::Message("could not hash the PIN".to_string()))
}

/// Whether `phc` is a usable stored credential: an Argon2id PHC string
/// with salt and hash present and Argon2 parameters inside the ceilings
/// above (a parseable-but-absurd block is corrupt, never attempted).
fn pin_phc_is_valid(phc: &str) -> bool {
    use argon2::password_hash::phc::PasswordHash;
    let Ok(parsed) = PasswordHash::new(phc) else {
        return false;
    };
    if parsed.algorithm.as_str() != "argon2id" || parsed.salt.is_none() || parsed.hash.is_none() {
        return false;
    }
    if let Some(version) = parsed.version {
        if version != 16 && version != 19 {
            return false;
        }
    }
    let (Some(m_cost), Some(t_cost), Some(p_cost)) = (
        parsed.params.get_decimal("m"),
        parsed.params.get_decimal("t"),
        parsed.params.get_decimal("p"),
    ) else {
        return false;
    };
    (8..=MAX_PIN_M_COST).contains(&m_cost)
        && (1..=MAX_PIN_T_COST).contains(&t_cost)
        && (1..=MAX_PIN_P_COST).contains(&p_cost)
}

/// Constant-time-ish verification via the KDF API (the `argon2` crate
/// compares outputs in constant time). Invalid stored material simply
/// does not verify — see [`PinVerify::Corrupt`] handling at callers.
fn verify_pin_phc(pin: &str, phc: &str) -> bool {
    use argon2::password_hash::{phc::PasswordHash, PasswordVerifier as _};
    if !pin_phc_is_valid(phc) {
        return false;
    }
    let Ok(parsed) = PasswordHash::new(phc) else {
        return false;
    };
    argon2::Argon2::default()
        .verify_password(pin.as_bytes(), &parsed)
        .is_ok()
}

/// Bundled monogram avatar choices (issue #57): a fixed, ordered set of
/// named colours. Stored as an id string; unknown ids sanitize to the
/// default. No image files, no network avatars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Avatar {
    /// The default amber orbit.
    #[default]
    Orbit,
    /// Warm red ember.
    Ember,
    /// Cool blue tide.
    Tide,
    /// Green grove.
    Grove,
    /// Violet.
    Violet,
    /// Muted slate.
    Slate,
}

impl Avatar {
    /// Every bundled choice, in cycle order.
    pub const ALL: [Self; 6] = [
        Self::Orbit,
        Self::Ember,
        Self::Tide,
        Self::Grove,
        Self::Violet,
        Self::Slate,
    ];

    /// Stable stored id.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Orbit => "orbit",
            Self::Ember => "ember",
            Self::Tide => "tide",
            Self::Grove => "grove",
            Self::Violet => "violet",
            Self::Slate => "slate",
        }
    }

    /// Display label for the Settings cycle row.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Orbit => "Orbit",
            Self::Ember => "Ember",
            Self::Tide => "Tide",
            Self::Grove => "Grove",
            Self::Violet => "Violet",
            Self::Slate => "Slate",
        }
    }

    /// Parse a stored id; anything unknown (including wrong case) is the
    /// default. Keeps a hand-edited file from inventing colours.
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|avatar| avatar.id() == raw)
            .unwrap_or_default()
    }

    /// Index into the bundled colour palette (see `theme::avatar_color`).
    #[must_use]
    pub const fn color_index(self) -> usize {
        match self {
            Self::Orbit => 0,
            Self::Ember => 1,
            Self::Tide => 2,
            Self::Grove => 3,
            Self::Violet => 4,
            Self::Slate => 5,
        }
    }

    /// The next choice in cycle order.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Orbit => Self::Ember,
            Self::Ember => Self::Tide,
            Self::Tide => Self::Grove,
            Self::Grove => Self::Violet,
            Self::Violet => Self::Slate,
            Self::Slate => Self::Orbit,
        }
    }
}

/// One local profile as the Settings page and the topbar chip see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Profile slug; `""` is the default profile.
    pub slug: String,
    /// Cosmetic display name; empty means "show the slug (or Default)".
    pub display_name: String,
    /// Bundled avatar choice.
    pub avatar: Avatar,
    /// Creation time (unix seconds) when a metadata file recorded one.
    pub created_at: Option<u64>,
    /// PIN protection state (issue #58). Status only — the credential
    /// itself is never carried on this struct.
    pub pin_status: PinStatus,
}

impl Profile {
    /// A metadata-less profile entry for `slug`.
    #[must_use]
    pub fn new(slug: &str) -> Self {
        Self {
            slug: slug.to_string(),
            display_name: String::new(),
            avatar: Avatar::default(),
            created_at: None,
            pin_status: PinStatus::default(),
        }
    }

    /// Whether this is the default profile.
    #[must_use]
    pub const fn is_default(&self) -> bool {
        self.slug.is_empty()
    }

    /// Chip/row label: display name, else "Default" for the default
    /// profile, else the slug.
    #[must_use]
    pub fn label(&self) -> &str {
        if !self.display_name.is_empty() {
            &self.display_name
        } else if self.slug.is_empty() {
            "Default"
        } else {
            &self.slug
        }
    }

    /// Uppercase monogram initial of [`Self::label`].
    #[must_use]
    pub fn initial(&self) -> String {
        self.label()
            .chars()
            .next()
            .map_or_else(String::new, |first| first.to_uppercase().to_string())
    }
}

/// Result of enumerating the profiles root.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileList {
    /// The default profile first, then named profiles sorted by slug.
    pub profiles: Vec<Profile>,
    /// Entries skipped because they were not a real directory with a valid
    /// slug (files, symlinks, invalid names). Surfaced so the UI does not
    /// pretend the list is complete.
    pub ignored_entries: usize,
}

impl ProfileList {
    /// The entry for `slug`, if listed.
    #[must_use]
    pub fn get(&self, slug: &str) -> Option<&Profile> {
        self.profiles.iter().find(|profile| profile.slug == slug)
    }
}

/// Validated metadata payload (the on-disk shape before slug/label rules).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Metadata {
    display_name: String,
    avatar: Avatar,
    created_at: Option<u64>,
    /// Stored PIN credential (issue #58); absent/`None` in JSON for every
    /// legacy profile.
    pin: PinCredential,
}

impl Metadata {
    /// The public profile view of this metadata for `slug` (status only,
    /// never the credential).
    fn profile_for(&self, slug: &str) -> Profile {
        Profile {
            slug: slug.to_string(),
            display_name: self.display_name.clone(),
            avatar: self.avatar,
            created_at: self.created_at,
            pin_status: self.pin.status(),
        }
    }
}

/// The state directory holding settings/profile metadata: the canonical
/// settings file's parent (or the current directory when it has none).
fn settings_dir(canonical_settings: &Path) -> PathBuf {
    canonical_settings.parent().map_or_else(
        || PathBuf::from("."),
        |parent| {
            if parent.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                parent.to_path_buf()
            }
        },
    )
}

/// `profiles/` beside `canonical_settings`.
#[must_use]
pub(crate) fn profiles_root_for(canonical_settings: &Path) -> PathBuf {
    settings_dir(canonical_settings).join(PROFILES_DIR)
}

/// The profiles root for this process.
#[must_use]
pub fn profiles_root() -> PathBuf {
    profiles_root_for(&settings_service::canonical_settings_path())
}

/// Validate a service slug argument: `Ok("")` for the default profile,
/// `Ok(slug)` for a valid slug, `Err(..)` for an explicit invalid value.
fn resolve_slug(slug: &str) -> Result<String> {
    history::resolve_profile_strict(Some(slug))
        .map(Option::unwrap_or_default)
        .map_err(|bad| ServiceError::Message(format!("invalid profile slug {bad:?}")))
}

/// Metadata path for `slug`: beside the canonical settings for the default
/// profile, `profiles/<slug>/profile.json` for a named one. Pure path
/// arithmetic; rejects invalid slugs (never a traversal).
pub(crate) fn metadata_path_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
) -> Result<PathBuf> {
    let slug = resolve_slug(slug)?;
    if slug.is_empty() {
        Ok(settings_dir(canonical_settings).join(PROFILE_METADATA_FILE))
    } else {
        Ok(profiles_root.join(slug).join(PROFILE_METADATA_FILE))
    }
}

/// Sanitize a display name: trim, fold control characters/whitespace runs to
/// single spaces, then cap at `MAX_DISPLAY_NAME_CHARS` characters. An empty
/// result means "no display name".
#[must_use]
pub fn sanitize_display_name(raw: &str) -> String {
    let folded: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = folded.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .chars()
        .take(MAX_DISPLAY_NAME_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// Metadata from a JSON value; never panics, unknown/missing fields default.
#[must_use]
fn metadata_from_json(value: &Value) -> Metadata {
    let Some(object) = value.as_object() else {
        return Metadata::default();
    };
    Metadata {
        display_name: sanitize_display_name(
            object
                .get("display_name")
                .and_then(Value::as_str)
                .unwrap_or(""),
        ),
        avatar: Avatar::parse(object.get("avatar").and_then(Value::as_str).unwrap_or("")),
        created_at: object.get("created_at").and_then(Value::as_u64),
        // Issue #58: absent/`null` = unprotected (legacy); a valid
        // Argon2id PHC string = protected; anything else present is a
        // corrupt credential block that fails closed (kept verbatim).
        pin: match object.get("pin_phc") {
            None | Some(Value::Null) => PinCredential::None,
            Some(Value::String(phc)) if pin_phc_is_valid(phc) => PinCredential::Valid(phc.clone()),
            Some(other) => PinCredential::Corrupt(other.clone()),
        },
    }
}

/// Metadata as its persisted JSON object. The `pin_phc` key is omitted
/// entirely for unprotected profiles (legacy files stay byte-identical
/// in shape); a corrupt block is re-emitted verbatim so a rewrite can
/// never silently strip it (issue #58 fail-closed rule).
#[must_use]
fn metadata_to_json(metadata: &Metadata) -> Value {
    let mut object = serde_json::Map::new();
    object.insert(
        "display_name".to_string(),
        Value::String(metadata.display_name.clone()),
    );
    object.insert(
        "avatar".to_string(),
        Value::String(metadata.avatar.id().to_string()),
    );
    object.insert(
        "created_at".to_string(),
        metadata.created_at.map_or(Value::Null, Value::from),
    );
    match &metadata.pin {
        PinCredential::None => {}
        PinCredential::Valid(phc) => {
            object.insert("pin_phc".to_string(), Value::String(phc.clone()));
        }
        PinCredential::Corrupt(raw) => {
            object.insert("pin_phc".to_string(), raw.clone());
        }
    }
    Value::Object(object)
}

#[must_use]
fn now_unix_secs() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_secs())
}

/// Read metadata for `slug`, quarantining a corrupt file (missing is a
/// metadata-less profile, not an error). Named profiles are containment
/// checked before the read.
fn load_in(canonical_settings: &Path, profiles_root: &Path, slug: &str) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    if !slug.is_empty() {
        history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
    }
    let path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let metadata = read_metadata(&path);
    Ok(metadata.profile_for(&slug))
}

/// Read and sanitize metadata at `path`; corrupt content is quarantined so
/// the next save cannot destroy the only copy.
fn read_metadata(path: &Path) -> Metadata {
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) if value.is_object() => metadata_from_json(&value),
            Ok(_) | Err(_) => {
                history::quarantine_corrupt(path);
                Metadata::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            history::quarantine_corrupt(path);
            Metadata::default()
        }
        Err(_) => Metadata::default(),
    }
}

/// Atomically write metadata at `path` (parent created when needed).
fn write_metadata(path: &Path, metadata: &Metadata) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let text = serde_json::to_string_pretty(&metadata_to_json(metadata))?;
    crate::util::atomic_write_unique(path, format!("{text}\n").as_bytes(), true)?;
    Ok(())
}

/// Enumerate the profiles root for tests/seams (pure paths, no environment).
fn list_in(canonical_settings: &Path, profiles_root: &Path) -> ProfileList {
    let mut list = ProfileList::default();
    list.profiles.push(
        load_in(canonical_settings, profiles_root, DEFAULT_PROFILE_SLUG)
            .unwrap_or_else(|_| Profile::new(DEFAULT_PROFILE_SLUG)),
    );

    // A symlinked root must not be walked (its entries are not our state).
    let root_ok = fs::symlink_metadata(profiles_root)
        .is_ok_and(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink());
    if !root_ok {
        if profiles_root.exists() {
            list.ignored_entries += 1;
        }
        return list;
    }

    let Ok(entries) = fs::read_dir(profiles_root) else {
        list.ignored_entries += 1;
        return list;
    };
    let mut named: Vec<Profile> = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            list.ignored_entries += 1;
            continue;
        };
        let name = entry.file_name();
        let Some(slug) = name.to_str() else {
            list.ignored_entries += 1;
            continue;
        };
        if !file_type.is_dir() || !history::valid_profile_slug(slug) {
            list.ignored_entries += 1;
            continue;
        }
        match load_in(canonical_settings, profiles_root, slug) {
            Ok(profile) => named.push(profile),
            Err(_) => list.ignored_entries += 1,
        }
    }
    named.sort_by(|left, right| left.slug.cmp(&right.slug));
    list.profiles.extend(named);
    list
}

/// Create a named profile's directory and metadata; history/watchlist
/// files are created lazily by their own services (never here).
fn create_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    display_name: &str,
    avatar: Avatar,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    if slug.is_empty() {
        return Err(ServiceError::Message(
            "the default profile always exists and cannot be created".to_string(),
        ));
    }
    let profile_dir =
        history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    if profile_dir.exists() || metadata_path.exists() {
        return Err(ServiceError::Message(format!(
            "profile {slug:?} already exists"
        )));
    }
    history::ensure_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
    let metadata = Metadata {
        display_name: sanitize_display_name(display_name),
        avatar,
        created_at: now_unix_secs(),
        pin: PinCredential::None,
    };
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Rename a profile's display name (the slug stays immutable). Works for
/// the default profile too; never creates a named profile directory.
fn rename_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    display_name: &str,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    if !slug.is_empty() {
        let profile_dir =
            history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
        if !profile_dir.is_dir() {
            return Err(ServiceError::NotFound(format!(
                "profile {slug:?} does not exist"
            )));
        }
    }
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let mut metadata = read_metadata(&metadata_path);
    metadata.display_name = sanitize_display_name(display_name);
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Persist an avatar choice for `slug`, preserving display name/creation time.
fn set_avatar_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    avatar: Avatar,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    if !slug.is_empty() {
        let profile_dir =
            history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
        if !profile_dir.is_dir() {
            return Err(ServiceError::NotFound(format!(
                "profile {slug:?} does not exist"
            )));
        }
    }
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let mut metadata = read_metadata(&metadata_path);
    metadata.avatar = avatar;
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Containment + existence gate shared by the PIN mutators: a named
/// profile must be a real contained directory; the default profile
/// always exists (its metadata lives beside the canonical settings).
fn ensure_pin_target(profiles_root: &Path, slug: &str) -> Result<()> {
    if slug.is_empty() {
        return Ok(());
    }
    let profile_dir =
        history::check_profile_dir(profiles_root, slug).map_err(ServiceError::Containment)?;
    if !profile_dir.is_dir() {
        return Err(ServiceError::NotFound(format!(
            "profile {slug:?} does not exist"
        )));
    }
    Ok(())
}

/// Verify `pin` against the stored credential for `slug` (issue #58).
/// Runs the KDF on the caller's thread — the Vistora shell runs this on
/// its background executor. Never logs the PIN, hash, or salt.
fn verify_pin_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    pin: &str,
) -> Result<PinVerify> {
    let slug = resolve_slug(slug)?;
    if !slug.is_empty() {
        history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
    }
    let path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let metadata = read_metadata(&path);
    Ok(match &metadata.pin {
        PinCredential::None => PinVerify::Unprotected,
        PinCredential::Corrupt(_) => PinVerify::Corrupt,
        PinCredential::Valid(phc) => {
            if verify_pin_phc(pin, phc) {
                PinVerify::Correct
            } else {
                PinVerify::Incorrect
            }
        }
    })
}

/// Set a PIN on an unprotected profile, or reset a corrupt credential
/// block (issue #58). Refuses on an already-protected profile — changing
/// it requires the current PIN ([`change_pin_in`]). Only the Argon2id
/// PHC output is stored, via the 0600 atomic metadata write.
fn set_pin_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    pin: &str,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    ensure_pin_target(profiles_root, &slug)?;
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let mut metadata = read_metadata(&metadata_path);
    if matches!(metadata.pin, PinCredential::Valid(_)) {
        return Err(ServiceError::Message(
            "profile already has a PIN; enter the current PIN to change it".to_string(),
        ));
    }
    metadata.pin = PinCredential::Valid(hash_pin(pin)?);
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Change a protected profile's PIN, requiring the current PIN. Any
/// failure other than a new-PIN policy violation collapses to the
/// generic [`PIN_INCORRECT_MESSAGE`] (wrong current PIN, unprotected or
/// corrupt credential alike).
fn change_pin_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    current_pin: &str,
    new_pin: &str,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    ensure_pin_target(profiles_root, &slug)?;
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let mut metadata = read_metadata(&metadata_path);
    let stored = match &metadata.pin {
        PinCredential::Valid(phc) => phc.clone(),
        PinCredential::None | PinCredential::Corrupt(_) => {
            return Err(ServiceError::IncorrectPin(
                PIN_INCORRECT_MESSAGE.to_string(),
            ));
        }
    };
    if !verify_pin_phc(current_pin, &stored) {
        return Err(ServiceError::IncorrectPin(
            PIN_INCORRECT_MESSAGE.to_string(),
        ));
    }
    metadata.pin = PinCredential::Valid(hash_pin(new_pin)?);
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Remove a profile's PIN, requiring the current PIN (issue #58). The
/// `pin_phc` key disappears from the metadata file entirely.
fn remove_pin_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    current_pin: &str,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    ensure_pin_target(profiles_root, &slug)?;
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let mut metadata = read_metadata(&metadata_path);
    let stored = match &metadata.pin {
        PinCredential::Valid(phc) => phc.clone(),
        PinCredential::None | PinCredential::Corrupt(_) => {
            return Err(ServiceError::IncorrectPin(
                PIN_INCORRECT_MESSAGE.to_string(),
            ));
        }
    };
    if !verify_pin_phc(current_pin, &stored) {
        return Err(ServiceError::IncorrectPin(
            PIN_INCORRECT_MESSAGE.to_string(),
        ));
    }
    metadata.pin = PinCredential::None;
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Delete exactly one named profile's directory, after canonical
/// containment. The default profile is refused: its files are the
/// canonical pre-profile install's history/settings and are never touched.
fn delete_in(canonical_settings: &Path, profiles_root: &Path, slug: &str) -> Result<()> {
    let slug = resolve_slug(slug)?;
    if slug.is_empty() {
        return Err(ServiceError::Message(
            "refusing to delete the default profile: its files are the canonical install"
                .to_string(),
        ));
    }
    let _ = canonical_settings;
    let profile_dir =
        history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
    if !profile_dir.is_dir() {
        return Err(ServiceError::NotFound(format!(
            "profile {slug:?} does not exist"
        )));
    }
    let canonical_root = fs::canonicalize(profiles_root).map_err(|error| {
        ServiceError::Message(format!(
            "cannot resolve {}: {error}",
            profiles_root.display()
        ))
    })?;
    let canonical_dir = fs::canonicalize(&profile_dir).map_err(|error| {
        ServiceError::Message(format!("cannot resolve {}: {error}", profile_dir.display()))
    })?;
    if canonical_dir.parent() != Some(canonical_root.as_path()) {
        return Err(ServiceError::Message(format!(
            "refusing to delete {}: not a direct child of {}",
            profile_dir.display(),
            profiles_root.display()
        )));
    }
    fs::remove_dir_all(&canonical_dir).map_err(|error| {
        ServiceError::Message(format!(
            "cannot delete {}: {error}",
            canonical_dir.display()
        ))
    })
}

/// Persist `slug` as the boot-time profile in the canonical settings file,
/// preserving every other key. Refuses a named profile that does not exist
/// and invalid slugs; removes the key's value for the default profile.
fn set_default_in(canonical_settings: &Path, profiles_root: &Path, slug: &str) -> Result<()> {
    let slug = resolve_slug(slug)?;
    if !slug.is_empty() {
        let profile_dir =
            history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
        if !profile_dir.is_dir() {
            return Err(ServiceError::NotFound(format!(
                "profile {slug:?} does not exist"
            )));
        }
    }
    let mut object = read_settings_object(canonical_settings)?;
    object.insert("profile".to_string(), Value::String(slug));
    if let Some(parent) = canonical_settings.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let text = serde_json::to_string_pretty(&Value::Object(object))?;
    crate::util::atomic_write_unique(canonical_settings, format!("{text}\n").as_bytes(), true)?;
    Ok(())
}

/// The canonical settings object (preserved for [`set_default_in`]); a
/// corrupt file is quarantined first, a missing one starts empty.
fn read_settings_object(canonical_settings: &Path) -> Result<serde_json::Map<String, Value>> {
    match fs::read_to_string(canonical_settings) {
        Ok(text) => {
            if let Ok(Value::Object(object)) = serde_json::from_str::<Value>(&text) {
                Ok(object)
            } else {
                history::quarantine_corrupt(canonical_settings);
                Ok(serde_json::Map::new())
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::Map::new()),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            history::quarantine_corrupt(canonical_settings);
            Ok(serde_json::Map::new())
        }
        Err(error) => Err(ServiceError::Message(format!(
            "cannot read {}: {error}",
            canonical_settings.display()
        ))),
    }
}

/// List profiles for this process.
#[must_use]
pub fn list() -> ProfileList {
    list_in(
        &settings_service::canonical_settings_path(),
        &profiles_root(),
    )
}

/// Load one profile's metadata for this process.
///
/// # Errors
/// An invalid slug or a symlinked `profiles/<slug>`.
pub fn load(slug: &str) -> Result<Profile> {
    load_in(
        &settings_service::canonical_settings_path(),
        &profiles_root(),
        slug,
    )
}

/// Create a named profile for this process.
///
/// # Errors
/// Invalid/duplicate slug or a path-containment failure.
pub fn create(slug: &str, display_name: &str, avatar: Avatar) -> Result<Profile> {
    create_in(
        &settings_service::canonical_settings_path(),
        &profiles_root(),
        slug,
        display_name,
        avatar,
    )
}

/// Rename a profile's display name for this process.
///
/// # Errors
/// Invalid slug, missing named profile, or a path-containment failure.
pub fn rename_display(slug: &str, display_name: &str) -> Result<Profile> {
    rename_in(
        &settings_service::canonical_settings_path(),
        &profiles_root(),
        slug,
        display_name,
    )
}

/// Delete one named profile's directory for this process.
///
/// # Errors
/// The default profile, an invalid/missing slug, or a containment failure.
pub fn delete(slug: &str) -> Result<()> {
    delete_in(
        &settings_service::canonical_settings_path(),
        &profiles_root(),
        slug,
    )
}

/// Persist an avatar choice for one profile for this process.
///
/// # Errors
/// Invalid/missing slug (named) or a containment failure.
pub fn set_avatar(slug: &str, avatar: Avatar) -> Result<Profile> {
    set_avatar_in(
        &settings_service::canonical_settings_path(),
        &profiles_root(),
        slug,
        avatar,
    )
}

/// Verify `pin` for a profile of this process (issue #58).
///
/// # Errors
/// An invalid slug or a containment failure. A wrong PIN is
/// [`PinVerify::Incorrect`], never an `Err` carrying credential material.
pub fn verify_pin(slug: &str, pin: &str) -> Result<PinVerify> {
    verify_pin_in(
        &settings_service::canonical_settings_path(),
        &profiles_root(),
        slug,
        pin,
    )
}

/// Set (or reset a corrupt) PIN for a profile of this process (issue #58).
/// The PIN is hashed with Argon2id before anything reaches disk.
///
/// # Errors
/// Invalid/missing slug (named), an already-protected profile, a PIN
/// policy violation, or a write failure.
pub fn set_pin(slug: &str, pin: &str) -> Result<Profile> {
    set_pin_in(
        &settings_service::canonical_settings_path(),
        &profiles_root(),
        slug,
        pin,
    )
}

/// Change a profile's PIN, requiring the current one (issue #58).
///
/// # Errors
/// Invalid/missing slug (named), `ServiceError::IncorrectPin` (whose
/// Display is always [`PIN_INCORRECT_MESSAGE`]) for a wrong current PIN,
/// a new-PIN policy violation, or a write failure.
pub fn change_pin(slug: &str, current_pin: &str, new_pin: &str) -> Result<Profile> {
    change_pin_in(
        &settings_service::canonical_settings_path(),
        &profiles_root(),
        slug,
        current_pin,
        new_pin,
    )
}

/// Remove a profile's PIN, requiring the current one (issue #58).
///
/// # Errors
/// Invalid/missing slug (named), `ServiceError::IncorrectPin` (whose
/// Display is always [`PIN_INCORRECT_MESSAGE`]) for a wrong current PIN,
/// or a write failure.
pub fn remove_pin(slug: &str, current_pin: &str) -> Result<Profile> {
    remove_pin_in(
        &settings_service::canonical_settings_path(),
        &profiles_root(),
        slug,
        current_pin,
    )
}

/// Persist `slug` as the boot-time profile and mirror the selection into
/// `$PLAYR_PROFILE`, so a restart (and this process) agree. Called on an
/// explicit switch only; existing settings values are preserved.
///
/// # Errors
/// Invalid slug, missing named profile, or a write failure.
pub fn set_default(slug: &str) -> Result<()> {
    set_default_in(
        &settings_service::canonical_settings_path(),
        &profiles_root(),
        slug,
    )?;
    mirror_selection(slug)
}

/// Mirror a validated selection into `$PLAYR_PROFILE` (`""` removes it).
///
/// # Errors
/// `Err(..)` for an explicit invalid slug (never silently the default).
pub fn mirror_selection(slug: &str) -> Result<()> {
    match resolve_slug(slug)? {
        slug if slug.is_empty() => std::env::remove_var(history::PROFILE_ENV),
        slug => std::env::set_var(history::PROFILE_ENV, slug),
    }
    Ok(())
}

/// The active profile's metadata, resolved from `$PLAYR_PROFILE` (the boot
/// path mirrors a settings-selected slug there).
///
/// # Errors
/// An explicitly invalid `$PLAYR_PROFILE` or a containment failure.
pub fn active_profile() -> Result<Profile> {
    let raw =
        std::env::var_os(history::PROFILE_ENV).map(|value| value.to_string_lossy().into_owned());
    let slug = history::resolve_profile_strict(raw.as_deref())
        .map_err(|bad| {
            ServiceError::Message(format!(
                "invalid profile {bad:?} in ${}",
                history::PROFILE_ENV
            ))
        })?
        .unwrap_or_default();
    load(&slug)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use super::*;

    fn layout() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let canonical = dir.path().join("vistora-settings.json");
        let profiles = dir.path().join(PROFILES_DIR);
        (dir, canonical, profiles)
    }

    fn backup_names(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .expect("read dir")
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(&format!("{PROFILE_METADATA_FILE}.corrupt-")))
            .collect()
    }

    #[test]
    fn list_ignores_non_dirs_and_invalid_slug_entries() {
        let (_dir, canonical, profiles) = layout();
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        fs::write(profiles.join("notes.txt"), "not a profile").expect("write file");
        fs::create_dir_all(profiles.join("Bad Slug")).expect("mkdir invalid");
        fs::create_dir_all(profiles.join("valid-one")).expect("mkdir valid");
        fs::create_dir_all(profiles.join(".hidden")).expect("mkdir hidden");

        let list = list_in(&canonical, &profiles);
        let slugs: Vec<&str> = list
            .profiles
            .iter()
            .map(|profile| profile.slug.as_str())
            .collect();
        assert_eq!(slugs, vec![DEFAULT_PROFILE_SLUG, "valid-one"]);
        assert_eq!(
            list.ignored_entries, 3,
            "file + invalid slug + dot dir are ignored"
        );
    }

    #[cfg(unix)]
    #[test]
    fn list_ignores_symlinked_profile_dirs() {
        let (_dir, canonical, profiles) = layout();
        let outside = tempfile::tempdir().expect("outside");
        let canonical_slug_dir = outside.path().join("profiles").join("alice");
        fs::create_dir_all(&canonical_slug_dir).expect("mkdir outside");
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        std::os::unix::fs::symlink(&canonical_slug_dir, profiles.join("alice"))
            .expect("plant symlink");

        let list = list_in(&canonical, &profiles);
        assert_eq!(list.profiles.len(), 1, "only the default profile");
        assert_eq!(list.ignored_entries, 1, "symlink ignored, never walked");
    }

    #[test]
    fn default_metadata_lives_beside_canonical_settings_not_under_profiles() {
        let (dir, canonical, profiles) = layout();
        let path =
            metadata_path_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG).expect("default path");
        assert_eq!(path, dir.path().join(PROFILE_METADATA_FILE));
        assert!(!path.starts_with(&profiles));

        let named = metadata_path_in(&canonical, &profiles, "alice").expect("named path");
        assert_eq!(named, profiles.join("alice").join(PROFILE_METADATA_FILE));
        assert_eq!(profiles_root_for(&canonical), dir.path().join(PROFILES_DIR));
    }

    #[test]
    fn create_list_rename_delete_roundtrip_without_precreating_history() {
        let (_dir, canonical, profiles) = layout();

        let created = create_in(
            &canonical,
            &profiles,
            "alice",
            "  Alice   Smith ",
            Avatar::Ember,
        )
        .expect("create alice");
        assert_eq!(created.slug, "alice");
        assert_eq!(created.display_name, "Alice Smith");
        assert_eq!(created.avatar, Avatar::Ember);
        assert!(created.created_at.is_some(), "creation time recorded");
        assert!(profiles.join("alice").is_dir());
        assert!(profiles.join("alice").join(PROFILE_METADATA_FILE).is_file());
        assert!(
            !profiles.join("alice").join("history.json").exists(),
            "create must not pre-create history"
        );

        let list = list_in(&canonical, &profiles);
        assert_eq!(list.profiles.len(), 2);
        let listed = list.get("alice").expect("alice listed");
        assert_eq!(listed.display_name, "Alice Smith");
        assert_eq!(listed.avatar, Avatar::Ember);

        let renamed =
            rename_in(&canonical, &profiles, "alice", "Alice B.").expect("rename display name");
        assert_eq!(renamed.display_name, "Alice B.");
        assert_eq!(renamed.slug, "alice", "slug is immutable");
        assert_eq!(
            load_in(&canonical, &profiles, "alice")
                .expect("load alice")
                .display_name,
            "Alice B."
        );

        delete_in(&canonical, &profiles, "alice").expect("delete alice");
        assert!(!profiles.join("alice").exists());
        assert!(list_in(&canonical, &profiles).get("alice").is_none());
    }

    #[test]
    fn create_rejects_default_duplicate_and_invalid_slugs() {
        let (_dir, canonical, profiles) = layout();
        assert!(create_in(&canonical, &profiles, "", "Default", Avatar::Orbit).is_err());
        assert!(create_in(&canonical, &profiles, "Bad Slug", "", Avatar::Orbit).is_err());
        assert!(create_in(&canonical, &profiles, "../escape", "", Avatar::Orbit).is_err());

        create_in(&canonical, &profiles, "alice", "", Avatar::Orbit).expect("create");
        let error = create_in(&canonical, &profiles, "alice", "", Avatar::Orbit)
            .expect_err("duplicate rejected");
        assert!(error.to_string().contains("already exists"), "{error}");
    }

    #[test]
    fn delete_refuses_default_profile_and_leaves_canonical_files_untouched() {
        let (dir, canonical, profiles) = layout();
        fs::write(
            &canonical,
            r#"{"player":"mpv","profile":"","tmdb_api_key":"secret"}"#,
        )
        .expect("write canonical settings");
        fs::write(dir.path().join("history.json"), "canonical history")
            .expect("write canonical history");
        rename_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG, "Owner").expect("name default");
        assert!(dir.path().join(PROFILE_METADATA_FILE).is_file());

        for slug in [DEFAULT_PROFILE_SLUG, "   "] {
            let error = delete_in(&canonical, &profiles, slug).expect_err("default refused");
            assert!(error.to_string().contains("default profile"), "{error}");
        }

        assert!(canonical.is_file());
        assert!(dir.path().join("history.json").is_file());
        assert!(dir.path().join(PROFILE_METADATA_FILE).is_file());
        assert!(!profiles.exists(), "no profiles dir is created by refusal");
    }

    #[test]
    fn delete_refuses_traversal_slugs_and_never_escapes_profiles_root() {
        let (dir, canonical, profiles) = layout();
        let outside = dir.path().join("outside");
        fs::create_dir_all(&outside).expect("mkdir outside");
        fs::write(outside.join("marker"), "keep").expect("write marker");

        for slug in ["../outside", "..", "a/b", "Bad"] {
            assert!(
                delete_in(&canonical, &profiles, slug).is_err(),
                "slug {slug:?} must be rejected"
            );
        }
        assert!(outside.join("marker").is_file());
        assert!(outside.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn delete_refuses_symlinked_profile_dir() {
        let (dir, canonical, profiles) = layout();
        let outside = dir.path().join("outside");
        fs::create_dir_all(&outside).expect("mkdir outside");
        fs::write(outside.join("marker"), "keep").expect("write marker");
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        std::os::unix::fs::symlink(&outside, profiles.join("alice")).expect("plant symlink");

        let error = delete_in(&canonical, &profiles, "alice").expect_err("symlink refused");
        assert!(
            matches!(&error, ServiceError::Containment(text) if text.contains("symlink")),
            "{error}"
        );
        assert!(outside.join("marker").is_file());
    }

    #[test]
    fn corrupt_profile_json_is_quarantined_not_overwritten() {
        let (_dir, canonical, profiles) = layout();
        let alice = profiles.join("alice");
        fs::create_dir_all(&alice).expect("mkdir alice");
        let path = alice.join(PROFILE_METADATA_FILE);
        let garbage: &[u8] = b"\xff\xfe not json {";
        fs::write(&path, garbage).expect("write garbage");

        let loaded = load_in(&canonical, &profiles, "alice").expect("load alice");
        assert_eq!(loaded.display_name, "");
        assert_eq!(loaded.avatar, Avatar::Orbit);
        assert!(!path.exists(), "corrupt metadata moved aside");
        assert_eq!(backup_names(&alice).len(), 1, "exactly one quarantine copy");

        // Listing also quarantines a corrupt file exactly once.
        assert_eq!(backup_names(&alice).len(), 1);
        let _ = list_in(&canonical, &profiles);
        assert_eq!(backup_names(&alice).len(), 1);
    }

    #[test]
    fn set_avatar_persists_the_choice_and_preserves_display_name() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
        let updated =
            set_avatar_in(&canonical, &profiles, "alice", Avatar::Grove).expect("set avatar");
        assert_eq!(updated.avatar, Avatar::Grove);
        assert_eq!(updated.display_name, "Alice");
        let loaded = load_in(&canonical, &profiles, "alice").expect("load");
        assert_eq!(loaded.avatar, Avatar::Grove);
        assert_eq!(loaded.display_name, "Alice");

        // The default profile's avatar lives in its canonical-side metadata.
        set_avatar_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG, Avatar::Violet)
            .expect("default avatar");
        assert_eq!(
            load_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG)
                .expect("default")
                .avatar,
            Avatar::Violet
        );
    }

    #[test]
    fn avatar_choice_is_sanitized_to_the_bundled_set() {
        for avatar in Avatar::ALL {
            assert_eq!(Avatar::parse(avatar.id()), avatar);
        }
        for raw in ["", "bogus", "ORBIT", "ember ", "42"] {
            assert_eq!(Avatar::parse(raw), Avatar::Orbit, "raw {raw:?}");
        }

        let metadata = metadata_from_json(&json!({
            "display_name": 42,
            "avatar": "not-a-choice",
            "created_at": "yesterday",
        }));
        assert_eq!(metadata, Metadata::default());

        let metadata = metadata_from_json(&json!({
            "display_name": "  Alice\nSmith ",
            "avatar": "tide",
            "created_at": 1_700_000_000_u64,
        }));
        assert_eq!(metadata.display_name, "Alice Smith");
        assert_eq!(metadata.avatar, Avatar::Tide);
        assert_eq!(metadata.created_at, Some(1_700_000_000));
    }

    #[test]
    fn display_names_are_trimmed_folded_and_bounded() {
        assert_eq!(sanitize_display_name("  Alice  "), "Alice");
        assert_eq!(sanitize_display_name("a\n\tb"), "a b");
        assert_eq!(sanitize_display_name("   "), "");
        let long = "x".repeat(100);
        assert_eq!(sanitize_display_name(&long).chars().count(), 40);
    }

    #[test]
    fn set_default_writes_canonical_settings_and_preserves_other_keys() {
        let (_dir, canonical, profiles) = layout();
        fs::write(
            &canonical,
            r#"{"player":"mpv --fs","profile":"","tmdb_api_key":"secret","custom_key":7}"#,
        )
        .expect("write canonical");
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Tide).expect("create alice");

        set_default_in(&canonical, &profiles, "alice").expect("set alice");
        let value: Value =
            serde_json::from_str(&fs::read_to_string(&canonical).expect("read canonical"))
                .expect("parse canonical");
        assert_eq!(value["profile"], "alice");
        assert_eq!(value["player"], "mpv --fs");
        assert_eq!(value["tmdb_api_key"], "secret");
        assert_eq!(value["custom_key"], 7);

        set_default_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG).expect("back to default");
        let value: Value =
            serde_json::from_str(&fs::read_to_string(&canonical).expect("read canonical"))
                .expect("parse canonical");
        assert_eq!(value["profile"], "");
        assert_eq!(value["tmdb_api_key"], "secret");
    }

    #[test]
    fn set_default_refuses_missing_and_invalid_profiles_without_writing() {
        let (_dir, canonical, profiles) = layout();
        let original = r#"{"player":"mpv","profile":""}"#;
        fs::write(&canonical, original).expect("write canonical");
        fs::create_dir_all(&profiles).expect("mkdir profiles");

        assert!(set_default_in(&canonical, &profiles, "ghost").is_err());
        assert!(set_default_in(&canonical, &profiles, "../escape").is_err());
        assert_eq!(
            fs::read_to_string(&canonical).expect("read canonical"),
            original,
            "failed selection must not rewrite settings"
        );
    }

    #[test]
    fn two_profiles_keep_isolated_metadata_and_deletion_is_scoped() {
        let (dir, canonical, profiles) = layout();
        fs::write(&canonical, r#"{"player":"mpv"}"#).expect("write canonical");
        fs::write(dir.path().join("history.json"), "canonical").expect("write history");
        rename_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG, "Owner").expect("name default");
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Ember).expect("create alice");
        create_in(&canonical, &profiles, "bob", "Bob", Avatar::Grove).expect("create bob");
        fs::write(profiles.join("alice").join("history.json"), "alice history").expect("alice h");
        fs::write(profiles.join("bob").join("history.json"), "bob history").expect("bob h");

        delete_in(&canonical, &profiles, "bob").expect("delete bob");
        assert!(!profiles.join("bob").exists());
        assert!(profiles.join("alice").join("history.json").is_file());
        assert_eq!(
            load_in(&canonical, &profiles, "alice")
                .expect("alice")
                .display_name,
            "Alice"
        );
        assert_eq!(
            load_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG)
                .expect("default")
                .display_name,
            "Owner"
        );
        assert!(canonical.is_file());
        assert!(dir.path().join("history.json").is_file());
    }

    #[test]
    fn current_profile_chip_data_comes_from_active_profile_metadata() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice A.", Avatar::Violet).expect("create");

        let profile = load_in(&canonical, &profiles, "alice").expect("load active");
        assert_eq!(profile.label(), "Alice A.");
        assert_eq!(profile.initial(), "A");
        assert_eq!(profile.avatar.color_index(), Avatar::Violet.color_index());
        assert!(!profile.is_default());

        let default = load_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG).expect("default");
        assert_eq!(default.label(), "Default");
        assert_eq!(default.initial(), "D");
        assert!(default.is_default());
    }

    #[test]
    fn metadata_roundtrips_through_json() {
        let metadata = Metadata {
            display_name: "Alice".to_string(),
            avatar: Avatar::Slate,
            created_at: Some(1_700_000_000),
            pin: PinCredential::None,
        };
        assert_eq!(metadata_from_json(&metadata_to_json(&metadata)), metadata);
        assert_eq!(
            metadata_from_json(&metadata_to_json(&Metadata::default())),
            Metadata::default()
        );
        assert_eq!(metadata_from_json(&json!([])), Metadata::default());
    }

    // ---- Issue #58: optional PIN-protected profiles ----

    #[test]
    fn pin_hash_roundtrip_unlocks_and_wrong_pin_fails_without_plaintext() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");

        let updated = set_pin_in(&canonical, &profiles, "alice", "135790").expect("set pin");
        assert_eq!(updated.pin_status, PinStatus::Protected);
        assert!(updated.pin_status.requires_unlock());

        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "135790").expect("verify correct"),
            PinVerify::Correct
        );
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "999999").expect("verify wrong"),
            PinVerify::Incorrect
        );

        let text = fs::read_to_string(profiles.join("alice").join(PROFILE_METADATA_FILE))
            .expect("read metadata");
        assert!(text.contains("$argon2id$"), "KDF PHC stored: {text}");
        assert!(
            !text.contains("135790"),
            "plaintext PIN must never be stored"
        );
        assert!(!text.contains("999999"));

        // Random salt: the same PIN hashes differently, both verify.
        let first = hash_pin("135790").expect("hash 1");
        let second = hash_pin("135790").expect("hash 2");
        assert_ne!(first, second, "each hash uses a fresh salt");
        assert!(verify_pin_phc("135790", &first));
        assert!(verify_pin_phc("135790", &second));
        assert!(!verify_pin_phc("000000", &first));
    }

    #[test]
    fn metadata_without_pin_is_unprotected_legacy_compat() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");

        let loaded = load_in(&canonical, &profiles, "alice").expect("load");
        assert_eq!(loaded.pin_status, PinStatus::Unprotected);
        assert!(!loaded.pin_status.requires_unlock());
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "anything").expect("verify"),
            PinVerify::Unprotected
        );

        let value: Value = serde_json::from_str(
            &fs::read_to_string(profiles.join("alice").join(PROFILE_METADATA_FILE))
                .expect("read metadata"),
        )
        .expect("parse metadata");
        assert!(
            value.get("pin_phc").is_none(),
            "legacy files carry no PIN key: {value}"
        );
    }

    #[test]
    fn corrupt_pin_block_fails_closed_for_that_profile_only() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create alice");
        create_in(&canonical, &profiles, "bob", "Bob", Avatar::Orbit).expect("create bob");
        set_pin_in(&canonical, &profiles, "bob", "2222").expect("bob pin");

        // Corrupt credential block: present but the wrong JSON type.
        let alice_meta = profiles.join("alice").join(PROFILE_METADATA_FILE);
        fs::write(
            &alice_meta,
            r#"{"display_name":"Alice","avatar":"orbit","created_at":1,"pin_phc":42}"#,
        )
        .expect("write corrupt pin");

        let alice = load_in(&canonical, &profiles, "alice").expect("load alice");
        assert_eq!(alice.pin_status, PinStatus::Corrupt);
        assert!(
            alice.pin_status.requires_unlock(),
            "corrupt must fail closed, never fall open to unprotected"
        );
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "2222").expect("verify corrupt"),
            PinVerify::Corrupt
        );

        // Other profiles are unaffected.
        let bob = load_in(&canonical, &profiles, "bob").expect("load bob");
        assert_eq!(bob.pin_status, PinStatus::Protected);
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "bob", "2222").expect("bob verify"),
            PinVerify::Correct
        );

        // A rename rewrites metadata; the corrupt block must survive verbatim
        // (stripping it on rewrite would silently unprotect the profile).
        rename_in(&canonical, &profiles, "alice", "Alice2").expect("rename alice");
        assert_eq!(
            load_in(&canonical, &profiles, "alice")
                .expect("reload")
                .pin_status,
            PinStatus::Corrupt
        );
        let value: Value =
            serde_json::from_str(&fs::read_to_string(&alice_meta).expect("read")).expect("parse");
        assert_eq!(value["pin_phc"], json!(42));

        // An explicit reset from an unlocked session replaces the damage.
        set_pin_in(&canonical, &profiles, "alice", "3333").expect("reset corrupt pin");
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "3333").expect("verify reset"),
            PinVerify::Correct
        );
    }

    #[test]
    fn absurd_phc_params_are_corrupt_and_never_attempted() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
        let real = hash_pin("4242").expect("hash");
        let absurd = real.replace("m=19456", "m=999999999");
        assert_ne!(absurd, real);
        fs::write(
            profiles.join("alice").join(PROFILE_METADATA_FILE),
            json!({
                "display_name": "Alice",
                "avatar": "orbit",
                "created_at": 1,
                "pin_phc": absurd,
            })
            .to_string(),
        )
        .expect("write absurd pin");

        assert_eq!(
            load_in(&canonical, &profiles, "alice")
                .expect("load")
                .pin_status,
            PinStatus::Corrupt
        );
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "4242").expect("verify"),
            PinVerify::Corrupt
        );
    }

    #[test]
    fn change_and_remove_pin_require_the_current_pin() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
        set_pin_in(&canonical, &profiles, "alice", "1111").expect("set");

        let error = change_pin_in(&canonical, &profiles, "alice", "0000", "2222")
            .expect_err("wrong current refused");
        assert!(
            matches!(&error, ServiceError::IncorrectPin(text) if text == PIN_INCORRECT_MESSAGE),
            "{error}"
        );
        assert_eq!(error.to_string(), PIN_INCORRECT_MESSAGE);
        let error =
            remove_pin_in(&canonical, &profiles, "alice", "0000").expect_err("remove wrong");
        assert!(
            matches!(&error, ServiceError::IncorrectPin(text) if text == PIN_INCORRECT_MESSAGE),
            "{error}"
        );
        assert_eq!(error.to_string(), PIN_INCORRECT_MESSAGE);

        change_pin_in(&canonical, &profiles, "alice", "1111", "2222").expect("change");
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "1111").expect("old"),
            PinVerify::Incorrect
        );
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "2222").expect("new"),
            PinVerify::Correct
        );

        let removed = remove_pin_in(&canonical, &profiles, "alice", "2222").expect("remove");
        assert_eq!(removed.pin_status, PinStatus::Unprotected);
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "2222").expect("after remove"),
            PinVerify::Unprotected
        );
    }

    #[test]
    fn pin_is_preserved_across_rename_and_avatar_changes() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
        set_pin_in(&canonical, &profiles, "alice", "1357").expect("set pin");

        rename_in(&canonical, &profiles, "alice", "Alice B.").expect("rename");
        set_avatar_in(&canonical, &profiles, "alice", Avatar::Grove).expect("avatar");

        let loaded = load_in(&canonical, &profiles, "alice").expect("load");
        assert_eq!(loaded.display_name, "Alice B.");
        assert_eq!(loaded.avatar, Avatar::Grove);
        assert_eq!(loaded.pin_status, PinStatus::Protected);
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "1357").expect("verify"),
            PinVerify::Correct
        );
    }

    #[test]
    fn pin_policy_rejects_short_overlong_and_control_pins_without_echoing_them() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");

        let long_pin = "9".repeat(65);
        for bad in ["", "123", long_pin.as_str(), "12\n34", "12\t34"] {
            let error =
                set_pin_in(&canonical, &profiles, "alice", bad).expect_err("policy must refuse");
            assert!(error.to_string().starts_with("PIN must"), "got: {error}");
            if !bad.is_empty() {
                assert!(
                    !error.to_string().contains(bad),
                    "error must not echo the PIN: {error}"
                );
            }
        }
        assert_eq!(
            load_in(&canonical, &profiles, "alice")
                .expect("load")
                .pin_status,
            PinStatus::Unprotected,
            "refused PINs leave the profile unprotected"
        );
    }

    #[test]
    fn pin_backoff_is_exponential_capped_and_resets_on_success() {
        use std::time::{Duration, Instant};

        assert_eq!(pin_backoff_delay(0), Duration::ZERO);
        assert_eq!(pin_backoff_delay(1), Duration::from_secs(1));
        assert_eq!(pin_backoff_delay(2), Duration::from_secs(2));
        assert_eq!(pin_backoff_delay(3), Duration::from_secs(4));
        assert_eq!(pin_backoff_delay(4), Duration::from_secs(8));
        assert_eq!(pin_backoff_delay(5), Duration::from_secs(16));
        assert_eq!(pin_backoff_delay(6), Duration::from_secs(32));
        assert_eq!(pin_backoff_delay(7), Duration::from_secs(60), "capped");
        assert_eq!(pin_backoff_delay(u32::MAX), Duration::from_secs(60));

        // Fake-clock throttle: explicit `now` values, no real sleeps.
        let start = Instant::now();
        let mut throttle = PinThrottle::new();
        assert_eq!(throttle.retry_after(start), Duration::ZERO);

        assert_eq!(throttle.record_failure(start), Duration::from_secs(1));
        assert_eq!(throttle.failures(), 1);
        assert!(throttle.retry_after(start) > Duration::ZERO);
        assert!(throttle.retry_after(start + Duration::from_millis(999)) > Duration::ZERO);
        assert_eq!(
            throttle.retry_after(start + Duration::from_secs(1)),
            Duration::ZERO
        );

        let second_start = start + Duration::from_secs(1);
        assert_eq!(
            throttle.record_failure(second_start),
            Duration::from_secs(2)
        );
        assert_eq!(throttle.failures(), 2);
        assert_eq!(
            throttle.retry_after(second_start + Duration::from_secs(2)),
            Duration::ZERO
        );

        throttle.record_success();
        assert_eq!(throttle.failures(), 0);
        assert_eq!(throttle.retry_after(second_start), Duration::ZERO);
        // Backoff restarts from the base after a success.
        assert_eq!(
            throttle.record_failure(second_start),
            Duration::from_secs(1)
        );
    }
}
