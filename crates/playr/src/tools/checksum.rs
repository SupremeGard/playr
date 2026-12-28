use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

use super::tempfiles::copy_installed_file;
use super::types::Tool;

#[must_use]
#[cfg(any(feature = "frontend-api", test))]
/// Lowercase hexadecimal SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex_string(&Sha256::digest(bytes))
}

fn hex_string(digest: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push(char::from(HEX[usize::from(byte >> 4)]));
        hex.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    hex
}

pub(crate) fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 8192];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex_string(&hasher.finalize()))
}

pub(super) fn install_verified_file(
    tool: Tool,
    src: &Path,
    dest: &Path,
    expected_sha256: &str,
) -> Result<PathBuf> {
    let actual = sha256_file(src)?;
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(Error::ToolChecksumMismatch { tool: tool.name() });
    }
    copy_installed_file(tool, src, dest)
}
