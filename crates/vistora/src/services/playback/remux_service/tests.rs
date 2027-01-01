use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::probe::ffprobe_args;
use super::*;

mod fixtures;
mod hardware;
mod metadata;
mod parsing;
mod paths_commands;
mod progressive;
mod progressive_stream;
mod progressive_support;
mod progressive_timeline;

fn tools_available() -> bool {
    let ffmpeg = Command::new("ffmpeg")
        .args(["-hide_banner", "-version"])
        .output()
        .is_ok_and(|output| output.status.success());
    let ffprobe = Command::new("ffprobe")
        .args(["-hide_banner", "-version"])
        .output()
        .is_ok_and(|output| output.status.success());
    ffmpeg && ffprobe
}

fn encoder_available(name: &str) -> bool {
    Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .is_some_and(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line.split_whitespace().any(|token| token == name))
        })
}

fn make_mkv_fixture(
    dir: &Path,
    name: &str,
    video_encoder: &str,
    audio_encoder: &str,
) -> Option<PathBuf> {
    make_mkv_fixture_duration(dir, name, video_encoder, audio_encoder, 1)
}

fn make_mkv_fixture_duration(
    dir: &Path,
    name: &str,
    video_encoder: &str,
    audio_encoder: &str,
    duration_secs: u32,
) -> Option<PathBuf> {
    make_mkv_fixture_sized(
        dir,
        name,
        video_encoder,
        audio_encoder,
        "160x90",
        duration_secs,
    )
}

fn make_mkv_fixture_sized(
    dir: &Path,
    name: &str,
    video_encoder: &str,
    audio_encoder: &str,
    size: &str,
    duration_secs: u32,
) -> Option<PathBuf> {
    if !encoder_available(video_encoder) || !encoder_available(audio_encoder) {
        return None;
    }
    let path = dir.join(name);
    let video_src = format!("testsrc=size={size}:rate=10:duration={duration_secs}");
    let audio_src = format!("sine=frequency=440:sample_rate=44100:duration={duration_secs}");
    let mut command = Command::new("ffmpeg");
    command
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args([
            "-f", "lavfi", "-i", &video_src, "-f", "lavfi", "-i", &audio_src, "-pix_fmt", "yuv420p",
        ])
        .args(["-c:v", video_encoder, "-preset", "ultrafast"]);
    if video_encoder == "libx264" {
        command.args(["-g", "10", "-keyint_min", "10", "-sc_threshold", "0"]);
    }
    if video_encoder == "libx265" {
        command.args(["-x265-params", "log-level=error"]);
    }
    if audio_encoder == "dca" {
        command.args(["-strict", "-2"]);
    }
    command
        .args(["-c:a", audio_encoder, "-b:a", "96k"])
        .arg(&path);
    let output = command.output().ok()?;
    (output.status.success()
        && path.is_file()
        && std::fs::metadata(&path).is_ok_and(|m| m.len() > 0))
    .then_some(path)
}

fn make_sdr_48fps_dts_fixture(dir: &Path, name: &str) -> Option<PathBuf> {
    if !tools_available() || !encoder_available("dca") {
        return None;
    }
    let (video_encoder, video_args) = if encoder_available("libsvtav1") {
        ("libsvtav1", vec!["-preset", "12", "-crf", "52", "-g", "48"])
    } else if encoder_available("libaom-av1") {
        (
            "libaom-av1",
            vec!["-cpu-used", "8", "-b:v", "80k", "-g", "48"],
        )
    } else {
        return None;
    };
    let path = dir.join(name);
    let mut command = Command::new("ffmpeg");
    command
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=48:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2",
            "-filter_complex",
            "[1:a]pan=5.1|c0=c0|c1=c0|c2=c0|c3=c0|c4=c0|c5=c0[a]",
            "-map",
            "0:v",
            "-map",
            "[a]",
            "-vf",
            "setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709",
            "-pix_fmt",
            "yuv420p10le",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-colorspace",
            "bt709",
            "-color_range",
            "tv",
            "-c:v",
            video_encoder,
        ])
        .args(&video_args)
        .args([
            "-c:a",
            "dca",
            "-strict",
            "-2",
            "-b:a",
            "768k",
            "-ar",
            "48000",
            "-ac",
            "6",
            "-shortest",
        ])
        .arg(&path);
    let output = command.output().ok()?;
    (output.status.success()
        && path.is_file()
        && std::fs::metadata(&path).is_ok_and(|m| m.len() > 0))
    .then_some(path)
}

fn make_av1_10bit_ac3_mkv_fixture(dir: &Path, name: &str) -> Option<PathBuf> {
    if !tools_available() || !encoder_available("ac3") {
        return None;
    }
    let (video_encoder, video_args) = if encoder_available("libsvtav1") {
        ("libsvtav1", vec!["-preset", "12", "-crf", "50", "-g", "24"])
    } else if encoder_available("libaom-av1") {
        (
            "libaom-av1",
            vec!["-cpu-used", "8", "-b:v", "80k", "-g", "24"],
        )
    } else {
        return None;
    };
    let path = dir.join(name);
    let mut command = Command::new("ffmpeg");
    command
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2",
            "-filter_complex",
            "[1:a]pan=5.1|c0=c0|c1=c0|c2=c0|c3=c0|c4=c0|c5=c0[a]",
            "-map",
            "0:v",
            "-map",
            "[a]",
            "-vf",
            "setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc",
            "-pix_fmt",
            "yuv420p10le",
            "-color_primaries",
            "bt2020",
            "-color_trc",
            "smpte2084",
            "-colorspace",
            "bt2020nc",
            "-color_range",
            "tv",
            "-c:v",
            video_encoder,
        ])
        .args(&video_args)
        .args([
            "-c:a",
            "ac3",
            "-b:a",
            "192k",
            "-ar",
            "48000",
            "-ac",
            "6",
            "-shortest",
        ])
        .arg(&path);
    let output = command.output().ok()?;
    (output.status.success()
        && path.is_file()
        && std::fs::metadata(&path).is_ok_and(|m| m.len() > 0))
    .then_some(path)
}

fn ffprobe_stream_facts(path: &Path, stream: &str, entries: &str) -> String {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            stream,
            "-show_entries",
            entries,
            "-of",
            "default=noprint_wrappers=1",
            "--",
        ])
        .arg(path)
        .output()
        .expect("run ffprobe stream facts");
    assert!(
        output.status.success(),
        "ffprobe {stream} facts failed for {path:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn ffprobe_video_facts(path: &Path) -> String {
    ffprobe_stream_facts(
        path,
        "v:0",
        "stream=codec_name,profile,pix_fmt,width,height,r_frame_rate,color_transfer,color_primaries,color_space",
    )
}

fn ffprobe_format_duration(path: &Path) -> f64 {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
            "--",
        ])
        .arg(path)
        .output()
        .expect("run ffprobe format duration");
    assert!(
        output.status.success(),
        "ffprobe duration failed for {path:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .expect("parse format duration")
}

fn ffprobe_audio_facts(path: &Path) -> String {
    ffprobe_stream_facts(
        path,
        "a:0",
        "stream=codec_name,channels,channel_layout,sample_rate",
    )
}

fn assert_faststart_mp4(path: &Path) {
    let bytes = std::fs::read(path).expect("read remuxed mp4");
    assert!(bytes.len() > 32, "nonempty mp4: {} bytes", bytes.len());
    let find = |needle: &[u8]| {
        bytes
            .windows(needle.len())
            .position(|window| window == needle)
    };
    let ftyp = find(b"ftyp").expect("mp4 ftyp atom");
    let moov = find(b"moov").expect("mp4 moov atom");
    let mdat = find(b"mdat").expect("mp4 mdat atom");
    assert!(
        ftyp < moov && moov < mdat,
        "faststart ordering ftyp={ftyp} moov={moov} mdat={mdat}"
    );
}

fn probe_output(path: &Path) -> CodecProbe {
    probe_codecs(path).expect("probe remuxed output")
}

struct LoopbackRangeServer {
    url: String,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl LoopbackRangeServer {
    fn start(file: &Path) -> Self {
        use std::io::{Read as _, Write as _};
        let bytes = std::sync::Arc::new(std::fs::read(file).expect("read fixture bytes"));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
        listener
            .set_nonblocking(true)
            .expect("nonblocking fixture server");
        let addr = listener.local_addr().expect("fixture addr");
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_thread = std::sync::Arc::clone(&stop);
        let served_bytes = std::sync::Arc::clone(&bytes);
        let thread = std::thread::spawn(move || {
            while !stop_thread.load(std::sync::atomic::Ordering::Relaxed) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                };
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                let mut head = Vec::new();
                let mut chunk = [0u8; 1024];
                while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&chunk[..n]),
                    }
                }
                let head_text = String::from_utf8_lossy(&head);
                let method = head_text.split_whitespace().next().unwrap_or("GET");
                let range = head_text.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.trim()
                        .eq_ignore_ascii_case("range")
                        .then(|| value.trim().to_string())
                });
                let len = served_bytes.len();
                let (status, start, end) = match range.as_deref() {
                    None => ("200 OK", 0usize, len),
                    Some(spec) => {
                        let Some((start_text, end_text)) =
                            spec.strip_prefix("bytes=").and_then(|s| s.split_once('-'))
                        else {
                            let _ = stream.write_all(b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                            continue;
                        };
                        let start = start_text.parse::<usize>().unwrap_or(0).min(len);
                        let end = if end_text.is_empty() {
                            len
                        } else {
                            end_text
                                .parse::<usize>()
                                .unwrap_or(len.saturating_sub(1))
                                .saturating_add(1)
                                .min(len)
                        };
                        ("206 Partial Content", start, end.max(start))
                    }
                };
                let body = &served_bytes[start..end];
                let mut response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n",
                    body.len()
                );
                if status.starts_with("206") {
                    write!(
                        response,
                        "Content-Range: bytes {start}-{}/{}\r\n",
                        end.saturating_sub(1),
                        len
                    )
                    .expect("format range header");
                }
                response.push_str("\r\n");
                let _ = stream.write_all(response.as_bytes());
                if method != "HEAD" {
                    let _ = stream.write_all(body);
                }
            }
        });
        Self {
            url: format!("http://{addr}/Loopback%20Movie.mkv"),
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for LoopbackRangeServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
