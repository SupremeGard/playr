//! Magnet link parsing and BitTorrent v1 infohash validation.
//!
//! Offline validation and display-name extraction used before any torrent
//! session is created; see [`parse_magnet`].

use crate::error::{Error, Result};

/// The bits of a magnet a caller needs before any torrent is added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedMagnet {
    /// Infohash string, used to name the session directory.
    pub infohash: String,
    /// Display name (`dn=`) when the magnet carries one.
    pub name: Option<String>,
}

/// Parse and validate a magnet link offline (no network, no session).
///
/// # Errors
///
/// Returns [`Error::InvalidMagnet`] when the link does not parse or
/// carries no BitTorrent v1 infohash.
pub(crate) fn parse_magnet(magnet: &str) -> Result<ParsedMagnet> {
    #[cfg(feature = "embedded-torrent")]
    {
        let parsed = librqbit::Magnet::parse(magnet).map_err(|e| Error::InvalidMagnet {
            detail: e.to_string(),
        })?;
        let infohash = parsed
            .as_id20()
            .map(|hash| hash.as_string())
            .ok_or_else(|| Error::InvalidMagnet {
                detail: "magnet link has no BitTorrent v1 infohash".to_string(),
            })?;
        Ok(ParsedMagnet {
            infohash,
            name: parsed.name,
        })
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        // Without the engine there is no parser to borrow; validate
        // the infohash shape (40 hex or 32 base32) and decode `dn=`
        // the way the real parser does, because playback is refused
        // with `EmbeddedTorrentDisabled` before anything is added.
        let hash = magnet
            .split("xt=urn:btih:")
            .nth(1)
            .and_then(|rest| rest.split('&').next())
            .filter(|hash| {
                (hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
                    || (hash.len() == 32
                        && hash
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() && !matches!(b, b'0' | b'8' | b'9')))
            })
            .ok_or_else(|| Error::InvalidMagnet {
                detail: "magnet link has no valid BitTorrent v1 infohash".to_string(),
            })?;
        let name = magnet
            .split("dn=")
            .nth(1)
            .and_then(|rest| rest.split('&').next())
            .map(|raw| {
                let mut decoded = Vec::with_capacity(raw.len());
                let bytes = raw.as_bytes();
                let mut i = 0;
                while i < bytes.len() {
                    match bytes[i] {
                        b'+' => {
                            decoded.push(b' ');
                            i += 1;
                        }
                        b'%' if i + 2 < bytes.len() => {
                            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                                decoded.push(byte);
                                i += 3;
                            } else {
                                decoded.push(bytes[i]);
                                i += 1;
                            }
                        }
                        byte => {
                            decoded.push(byte);
                            i += 1;
                        }
                    }
                }
                String::from_utf8_lossy(&decoded).into_owned()
            });
        Ok(ParsedMagnet {
            infohash: hash.to_string(),
            name,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnet_parsing_extracts_infohash_and_name() {
        let parsed =
            parse_magnet("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
                .expect("valid magnet");
        assert_eq!(parsed.infohash, "a779fa758f2229586eebc2e5960eb32fe5659596");
        #[cfg(feature = "embedded-torrent")]
        assert_eq!(parsed.name.as_deref(), Some("Sintel"));

        let invalid = parse_magnet("magnet:?xt=urn:btih:deadbeef");
        assert!(
            matches!(invalid, Err(Error::InvalidMagnet { .. })),
            "{invalid:?}"
        );
        let missing = parse_magnet("magnet:?dn=Sintel");
        assert!(
            matches!(missing, Err(Error::InvalidMagnet { .. })),
            "{missing:?}"
        );
    }
}
