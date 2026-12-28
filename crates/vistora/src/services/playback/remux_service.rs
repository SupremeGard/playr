use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod commands;
pub(crate) mod hardware;
mod paths;
pub(crate) mod preflight;
mod probe;
pub(crate) mod progressive;
mod runner;

#[cfg(test)]
mod tests;

pub(crate) use paths::{
    cleanup_remux_output, copy_remux_subtitle, create_remux_dir, remux_output_path_for_input,
};
pub(crate) use probe::{
    Chapter, StreamMetadata, probe_chapters, probe_codecs, probe_codecs_input,
    probe_codecs_with_cancel, probe_stream_metadata,
};
pub(crate) use runner::{remux_input_with_cancel, remux_local_file_with_cancel};

#[cfg(test)]
pub(crate) use commands::{build_remux_command, build_remux_command_for};
#[cfg(test)]
pub(crate) use paths::{is_remux_output_path, remux_output_path, remux_subtitle_path};
#[cfg(test)]
pub(crate) use probe::{
    parse_ffmpeg_stderr, parse_ffprobe_chapters, parse_ffprobe_output, parse_stream_metadata,
};

#[derive(Debug, Clone, Default)]
pub(crate) struct RemuxCancel {
    cancelled: Arc<AtomicBool>,
}

impl RemuxCancel {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CodecProbe {
    pub video: Option<String>,
    pub audio: Vec<String>,
}

#[must_use]
pub(crate) fn is_copy_remux_eligible(probe: &CodecProbe) -> bool {
    probe.video.as_deref() == Some("h264")
        && probe
            .audio
            .iter()
            .all(|codec| matches!(codec.as_str(), "aac" | "mp3"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RemuxInput {
    Local(PathBuf),
    Url(String),
}

impl RemuxInput {
    fn argument(&self) -> String {
        match self {
            Self::Local(path) => safe_media_path(path),
            Self::Url(url) => url.clone(),
        }
    }

    fn output_stem(&self) -> Option<String> {
        match self {
            Self::Local(path) => path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .filter(|stem| !stem.trim().is_empty()),
            Self::Url(url) => {
                let without_query = url.split(['?', '#']).next().unwrap_or(url);
                let segment = without_query.rsplit(['/', '\\']).next()?.trim();
                let stem = segment
                    .rsplit_once('.')
                    .map_or(segment, |(stem, _extension)| stem);
                (!stem.trim().is_empty()).then(|| stem.to_string())
            }
        }
    }
}

impl std::fmt::Display for RemuxInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local(path) => write!(f, "{}", path.display()),
            Self::Url(url) => {
                let without_query = url.split(['?', '#']).next().unwrap_or(url);
                let name = without_query
                    .rsplit(['/', '\\'])
                    .next()
                    .map(str::trim)
                    .filter(|name| !name.is_empty());
                match name {
                    Some(name) => write!(f, "remote stream ({name})"),
                    None => write!(f, "remote stream"),
                }
            }
        }
    }
}

/// Video codecs WebKitGTK/GStreamer plays in an MP4 container, so
/// remuxing can stream-copy them instead of transcoding video.
/// H.264 is the baseline; AV1 (including 10-bit 4K) and VP9 were
/// verified against the real `WebKitGTK` + `GStreamer` stack with AAC audio.
const MP4_COPY_VIDEO_CODECS: &[&str] = &["h264", "av1", "vp9"];

fn is_mp4_copy_video_codec(codec: &str) -> bool {
    MP4_COPY_VIDEO_CODECS
        .iter()
        .any(|supported| codec.eq_ignore_ascii_case(supported))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemuxPlan {
    Copy,
    CopyVideoTranscodeAudio,
    TranscodeVideo,
}

impl RemuxPlan {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Copy => "copy remux",
            Self::CopyVideoTranscodeAudio => "audio transcode",
            Self::TranscodeVideo => "video transcode",
        }
    }
}

#[must_use]
pub(crate) fn remux_plan(probe: &CodecProbe) -> Option<RemuxPlan> {
    let video = probe
        .video
        .as_deref()
        .map(str::trim)
        .filter(|video| !video.is_empty())?;
    if !is_mp4_copy_video_codec(video) {
        return Some(RemuxPlan::TranscodeVideo);
    }
    let audio_is_copyable = probe
        .audio
        .iter()
        .map(|audio| audio.trim())
        .filter(|audio| !audio.is_empty())
        .all(|audio| audio.eq_ignore_ascii_case("aac") || audio.eq_ignore_ascii_case("mp3"));
    Some(if audio_is_copyable {
        RemuxPlan::Copy
    } else {
        RemuxPlan::CopyVideoTranscodeAudio
    })
}

fn safe_media_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if !text.starts_with('-') {
        return text.into_owned();
    }
    std::path::absolute(path).map_or_else(
        |_| format!("./{text}"),
        |absolute| absolute.to_string_lossy().into_owned(),
    )
}
