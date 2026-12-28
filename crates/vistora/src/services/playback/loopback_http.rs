use crate::services::error::{Result, ServiceError};

const CAPABILITY_BYTES: usize = 32;

pub(crate) fn random_token() -> Result<String> {
    use std::fmt::Write as _;

    let mut bytes = [0_u8; CAPABILITY_BYTES];
    getrandom::fill(&mut bytes)
        .map_err(|error| ServiceError::External(format!("OS random source failed: {error}")))?;
    let mut token = String::with_capacity(CAPABILITY_BYTES * 2);
    for byte in bytes {
        let _ = write!(token, "{byte:02x}");
    }
    Ok(token)
}

pub(crate) fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0_u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}

#[cfg(test)]
mod tests {
    use super::{CAPABILITY_BYTES, constant_time_eq, random_token};

    #[test]
    fn random_token_emits_lowercase_hex_capability_tokens() {
        let first = random_token().expect("generate first token");
        let second = random_token().expect("generate second token");
        assert_eq!(first.len(), CAPABILITY_BYTES * 2);
        assert!(
            first
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "token must be lowercase hex: {first}"
        );
        assert_ne!(first, second, "capability tokens must be unique");
    }

    #[test]
    fn constant_time_eq_matches_byte_equality() {
        assert!(constant_time_eq(b"", b""));
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(!constant_time_eq(b"", b"a"));
    }
}
