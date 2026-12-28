mod auth;
mod http;
mod request;
#[cfg(feature = "embedded-torrent")]
mod server;
#[cfg(test)]
mod tests;

pub(crate) use auth::RangeAuth;
#[cfg(feature = "embedded-torrent")]
pub(super) use request::ServedFile;
pub(crate) use request::parse_request_head;
pub(super) use request::{ByteRange, RequestHead, parse_range};
#[cfg(feature = "embedded-torrent")]
pub(super) use server::{CHUNK_BYTES, RangeServer, RangeServerConfig};
