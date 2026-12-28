#[cfg(any(feature = "frontend-api", test))]
use crate::error::Result;

/// Environment variable selecting the profile at boot.
pub const PROFILE_ENV: &str = "PLAYR_PROFILE";

/// Whether `slug` is a valid profile slug.
#[must_use]
pub fn valid_profile_slug(slug: &str) -> bool {
    if slug.is_empty() || slug.len() > 32 {
        return false;
    }
    let alnum = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    slug.bytes().all(|byte| alnum(byte) || byte == b'-')
        && alnum(slug.as_bytes()[0])
        && alnum(slug.as_bytes()[slug.len() - 1])
}

/// Normalize and validate an optional raw profile value.
#[must_use]
pub fn parse_profile_value(value: Option<&str>) -> Option<String> {
    let trimmed = value?.trim();
    valid_profile_slug(trimmed).then(|| trimmed.to_string())
}

/// Validate an optional profile value, returning the offending input on error.
///
/// # Errors
///
/// Returns the trimmed invalid slug when it is non-empty and malformed.
#[cfg(any(feature = "frontend-api", test))]
pub fn resolve_profile_strict(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if valid_profile_slug(trimmed) {
        Ok(Some(trimmed.to_string()))
    } else {
        Err(trimmed.to_string())
    }
}
