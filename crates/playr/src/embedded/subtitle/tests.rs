use super::*;

fn file(id: usize, name: &str, len: u64) -> TorrentFile {
    TorrentFile {
        id,
        name: name.to_string(),
        len,
    }
}

mod ranking_format;
mod selection;
