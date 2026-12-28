use crate::error::{Error, Result};

use super::RequestHead;

pub(super) const CAPABILITY_BYTES: usize = 32;

#[derive(Debug, Clone)]
pub(crate) struct RangeAuth {
    pub(super) token: String,
    host: String,
}

impl RangeAuth {
    pub(crate) fn for_loopback_port(port: u16) -> Result<Self> {
        let mut bytes = [0u8; CAPABILITY_BYTES];
        getrandom::fill(&mut bytes).map_err(|error| Error::Io(std::io::Error::other(error)))?;
        let token = bytes.iter().fold(
            String::with_capacity(CAPABILITY_BYTES * 2),
            |mut token, byte| {
                use std::fmt::Write as _;
                let _ = write!(token, "{byte:02x}");
                token
            },
        );
        Ok(Self::with_token(port, token))
    }

    pub(super) fn with_token(port: u16, token: String) -> Self {
        Self {
            token,
            host: format!("127.0.0.1:{port}"),
        }
    }

    #[must_use]
    pub(crate) fn url(&self, filename: &str) -> String {
        format!(
            "http://{}/s/{}/{}",
            self.host,
            self.token,
            crate::search::percent_encode(filename, false)
        )
    }

    pub(crate) fn authorize(&self, request: &RequestHead) -> std::result::Result<(), &'static str> {
        match request.host.as_deref() {
            Some(host) if host.eq_ignore_ascii_case(&self.host) => {}
            _ => return Err("403 Forbidden"),
        }
        let path = request.target.split(['?', '#']).next().unwrap_or_default();
        let candidate = path
            .strip_prefix("/s/")
            .and_then(|rest| rest.split('/').next())
            .unwrap_or_default();
        if constant_time_eq(candidate.as_bytes(), self.token.as_bytes()) {
            Ok(())
        } else {
            Err("404 Not Found")
        }
    }
}

pub(super) fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}
