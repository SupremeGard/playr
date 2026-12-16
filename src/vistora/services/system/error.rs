//! Typed errors for Vistora services (issue #86).

use thiserror::Error;

/// Crate-(layer)-wide result type.
pub type Result<T> = std::result::Result<T, ServiceError>;

/// Everything a Vistora service can fail with, matchable by callers.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ServiceError {
    /// Filesystem failure (create/write/rename); Display is the io error's.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// JSON serialization failure; Display is the serde_json error's.
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    /// Profile-containment refusal from core history checks; payload preserved verbatim.
    #[error("{0}")]
    Containment(String),
    /// Explicitly invalid `$PLAYR_PROFILE`; save refused (never fall back to default profile).
    #[error(
        "invalid profile in ${env} (expected a valid slug); refusing to save to the default profile"
    )]
    InvalidProfile {
        /// Env var scrutinized (`history::PROFILE_ENV`).
        env: &'static str,
    },
    /// PIN verification failed (#86): Display is always the generic
    /// PIN_INCORRECT_MESSAGE text, so a refusal never reveals whether
    /// a PIN exists, was wrong, or the credential block is corrupt.
    #[error("{0}")]
    IncorrectPin(String),
    /// Something named does not exist.
    #[error("{0}")]
    NotFound(String),
    /// Transitional carry-over for not-yet-classified service strings (#86).
    #[error("{0}")]
    Message(String),
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::ServiceError;

    #[test]
    fn containment_renders_payload_verbatim() {
        let error =
            ServiceError::Containment("refusing to use symlinked profile path /x".to_string());
        assert_eq!(
            error.to_string(),
            "refusing to use symlinked profile path /x"
        );
    }

    #[test]
    fn invalid_profile_renders_expected_message() {
        let error = ServiceError::InvalidProfile {
            env: crate::history::PROFILE_ENV,
        };
        assert_eq!(
            error.to_string(),
            "invalid profile in $PLAYR_PROFILE (expected a valid slug); \
             refusing to save to the default profile"
        );
    }

    #[test]
    fn incorrect_pin_renders_payload_verbatim() {
        let error = ServiceError::IncorrectPin("Incorrect PIN".to_string());
        assert_eq!(error.to_string(), "Incorrect PIN");
    }

    #[test]
    fn not_found_renders_payload_verbatim() {
        let error = ServiceError::NotFound("profile \"x\" does not exist".to_string());
        assert_eq!(error.to_string(), "profile \"x\" does not exist");
    }

    #[test]
    fn io_renders_wrapped_error_display_and_source() {
        let io_error = std::io::Error::new(std::io::ErrorKind::NotFound, "missing thing");
        let expected = io_error.to_string();
        let error = ServiceError::from(io_error);
        assert_eq!(error.to_string(), expected);
        assert!(error.source().is_some());
    }

    #[test]
    fn json_renders_wrapped_error_display_and_source() {
        let json_error = serde_json::from_str::<serde_json::Value>("{").unwrap_err();
        let expected = json_error.to_string();
        let error = ServiceError::from(json_error);
        assert_eq!(error.to_string(), expected);
        assert!(error.source().is_some());
    }
}
