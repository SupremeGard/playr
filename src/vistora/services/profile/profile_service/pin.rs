use std::time::{Duration, Instant};

use serde_json::Value;

use super::super::super::error::{Result, ServiceError};

/// Shortest accepted PIN, in characters (issue #58 policy).
pub(crate) const PIN_MIN_CHARS: usize = 4;
/// Longest accepted PIN, in characters (issue #58 policy).
pub(crate) const PIN_MAX_CHARS: usize = 64;

/// Generic PIN-failure message: wrong PIN, change/remove with a wrong
/// current PIN, and corrupt credential blocks all surface exactly this,
/// so a refusal never reveals whether a PIN exists or what was typed.
pub(crate) const PIN_INCORRECT_MESSAGE: &str = "Incorrect PIN";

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
/// [`super::Profile`], so it cannot leak through `Debug` formatting or the UI.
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
pub(crate) enum PinVerify {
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
pub(crate) fn pin_backoff_delay(failed_attempts: u32) -> Duration {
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
pub(crate) struct PinThrottle {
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
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "used only by this module's unit tests")
    )]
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
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "used only by this module's unit tests")
    )]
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
pub(super) enum PinCredential {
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
    pub(super) const fn status(&self) -> PinStatus {
        match self {
            Self::None => PinStatus::Unprotected,
            Self::Valid(_) => PinStatus::Protected,
            Self::Corrupt(_) => PinStatus::Corrupt,
        }
    }
}

/// Validate a *new* PIN against the issue #58 policy. Error strings are
/// fixed text: they never echo the PIN.
///
/// # Errors
/// `ServiceError::Validation` when the PIN violates the policy.
pub(super) fn validate_new_pin(pin: &str) -> Result<()> {
    let chars = pin.chars().count();
    if chars < PIN_MIN_CHARS {
        return Err(ServiceError::Validation(format!(
            "PIN must be at least {PIN_MIN_CHARS} characters"
        )));
    }
    if chars > PIN_MAX_CHARS {
        return Err(ServiceError::Validation(format!(
            "PIN must be at most {PIN_MAX_CHARS} characters"
        )));
    }
    if pin.chars().any(char::is_control) {
        return Err(ServiceError::Validation(
            "PIN must not contain control characters".to_string(),
        ));
    }
    Ok(())
}

/// Hash `pin` with Argon2id (crate defaults) and a fresh random salt,
/// returning the PHC string (`$argon2id$v=19$m=…,t=…,p=…$salt$hash`).
/// The PIN itself is never stored or logged; KDF errors collapse to a
/// fixed string so no credential material can surface in a message.
///
/// # Errors
/// `ServiceError::Validation` when the PIN violates the policy, or
/// `ServiceError::External` when the KDF library fails.
pub(super) fn hash_pin(pin: &str) -> Result<String> {
    use argon2::password_hash::PasswordHasher as _;
    validate_new_pin(pin)?;
    argon2::Argon2::default()
        .hash_password(pin.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|_| ServiceError::External("could not hash the PIN".to_string()))
}

/// Whether `phc` is a usable stored credential: an Argon2id PHC string
/// with salt and hash present and Argon2 parameters inside the ceilings
/// above (a parseable-but-absurd block is corrupt, never attempted).
pub(super) fn pin_phc_is_valid(phc: &str) -> bool {
    use argon2::password_hash::phc::PasswordHash;
    let Ok(parsed) = PasswordHash::new(phc) else {
        return false;
    };
    if parsed.algorithm.as_str() != "argon2id" || parsed.salt.is_none() || parsed.hash.is_none() {
        return false;
    }
    if let Some(version) = parsed.version
        && version != 16
        && version != 19
    {
        return false;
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
pub(super) fn verify_pin_phc(pin: &str, phc: &str) -> bool {
    use argon2::password_hash::{PasswordVerifier as _, phc::PasswordHash};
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use serde_json::json;

    use super::super::model::{Avatar, PROFILE_METADATA_FILE, PROFILES_DIR};
    use super::super::store::{create_in, load_in, rename_in, set_pin_in, verify_pin_in};
    use super::*;

    fn layout() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let canonical = dir.path().join("vistora-settings.json");
        let profiles = dir.path().join(PROFILES_DIR);
        (dir, canonical, profiles)
    }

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
