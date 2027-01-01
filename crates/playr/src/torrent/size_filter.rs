use serde_json::Value;

use crate::media_limit::{parse_size_text, should_hide_oversized_movie};
use crate::search::number;

pub(super) fn yts_torrent_bytes(torrent: &Value) -> Option<u64> {
    json_u64(torrent.get("size_bytes")).or_else(|| {
        torrent
            .get("size")
            .and_then(Value::as_str)
            .and_then(parse_size_text)
    })
}

pub(super) fn hide_oversized_yts_torrent(torrent: &Value) -> bool {
    should_hide_oversized_movie(None, None, false, yts_torrent_bytes(torrent))
}

fn json_u64(value: Option<&Value>) -> Option<u64> {
    value
        .and_then(number)
        .and_then(|bytes| u64::try_from(bytes).ok())
}
