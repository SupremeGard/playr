use std::fs;
#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::time::Duration;

use super::*;

#[cfg(unix)]
fn write_executable_script(path: &Path, body: &str) {
    use std::io::Write as _;

    let mut writer = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("spawn script writer");
    {
        let mut stdin = writer.stdin.take().expect("script writer stdin");
        stdin
            .write_all(body.as_bytes())
            .expect("write fixture script");
    }
    assert!(
        writer.wait().expect("wait script writer").success(),
        "script writer failed"
    );
}

#[test]
fn find_tool_binary_prefers_bin_over_a_stray_copy() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let bin = root.join("ffmpeg-test").join("bin");
    fs::create_dir_all(&bin).expect("mkdir bin");
    fs::write(bin.join("ffmpeg"), b"real").expect("write bin ffmpeg");
    fs::write(root.join("ffmpeg"), b"stray").expect("write stray ffmpeg");
    assert_eq!(
        find_tool_binary(root, Tool::Ffmpeg).expect("a candidate"),
        bin.join("ffmpeg")
    );
}

#[test]
fn find_tool_binary_finds_a_root_level_binary() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    fs::write(root.join("ffmpeg"), b"real").expect("write root ffmpeg");
    assert_eq!(
        find_tool_binary(root, Tool::Ffmpeg).expect("a candidate"),
        root.join("ffmpeg")
    );
}

#[test]
#[cfg(unix)]
fn find_tool_binary_ignores_symlinks() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("tempdir");
    let target = outside.path().join("ffmpeg");
    fs::write(&target, b"real").expect("write real binary");
    let root = dir.path().join("extract");
    fs::create_dir_all(&root).expect("mkdir root");
    std::os::unix::fs::symlink(&target, root.join("ffmpeg")).expect("plant symlink");
    assert_eq!(find_tool_binary(&root, Tool::Ffmpeg), None);
}

#[cfg(unix)]
fn zip_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(unix)]
fn write_stored_zip(path: &Path, entry: &str, data: &[u8]) {
    let size = u32::try_from(data.len()).expect("fixture fits u32");
    let name_len = u16::try_from(entry.len()).expect("name fits u16");
    let crc = zip_crc32(data);
    let mut zip: Vec<u8> = Vec::new();
    zip.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    zip.extend_from_slice(&20u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&crc.to_le_bytes());
    zip.extend_from_slice(&size.to_le_bytes());
    zip.extend_from_slice(&size.to_le_bytes());
    zip.extend_from_slice(&name_len.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(entry.as_bytes());
    zip.extend_from_slice(data);
    let cd_offset = u32::try_from(zip.len()).expect("fixture fits u32");
    zip.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    zip.extend_from_slice(&((3u16 << 8) | 0x14).to_le_bytes());
    zip.extend_from_slice(&20u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&crc.to_le_bytes());
    zip.extend_from_slice(&size.to_le_bytes());
    zip.extend_from_slice(&size.to_le_bytes());
    zip.extend_from_slice(&name_len.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&(0o100_755u32 << 16).to_le_bytes());
    zip.extend_from_slice(&0u32.to_le_bytes());
    zip.extend_from_slice(entry.as_bytes());
    let cd_size = u32::try_from(zip.len()).expect("fixture fits u32") - cd_offset;
    zip.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&1u16.to_le_bytes());
    zip.extend_from_slice(&1u16.to_le_bytes());
    zip.extend_from_slice(&cd_size.to_le_bytes());
    zip.extend_from_slice(&cd_offset.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    fs::write(path, &zip).expect("write zip fixture");
}

#[cfg(unix)]
fn system_tar_is_bsdtar() -> bool {
    let Ok(output) = std::process::Command::new("tar").arg("--version").output() else {
        return false;
    };
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text.to_ascii_lowercase().contains("bsdtar")
}

#[test]
#[cfg(unix)]
fn install_from_archive_extracts_a_zip_with_a_root_binary() {
    use std::os::unix::fs::PermissionsExt as _;
    if !system_tar_is_bsdtar() {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let archive = dir.path().join("ffmpeg-macos-arm64.zip");
    write_stored_zip(
        &archive,
        "ffmpeg",
        b"#!/bin/sh\necho 'ffmpeg version 9.1-test-mac'\n",
    );
    let sha256 = sha256_file(&archive).expect("hash zip fixture");
    let spec = ToolSpec {
        tool: Tool::Ffmpeg,
        file_name: "ffmpeg-macos-arm64.zip".to_string(),
        url: "http://127.0.0.1/ffmpeg-macos-arm64.zip".to_string(),
        sha256,
        kind: InstallKind::Archive,
    };
    let tools = dir.path().join("tools");
    let installed = install_from_archive_with_spec(&archive, Tool::Ffmpeg, &tools, &spec)
        .expect("install ffmpeg from macos-style zip");
    assert_eq!(installed, tools.join("ffmpeg"));
    let body = fs::read_to_string(&installed).expect("read installed ffmpeg");
    assert!(body.contains("ffmpeg version 9.1-test-mac"), "{body}");
    let mode = fs::metadata(&installed)
        .expect("metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755, "installed ffmpeg is executable");
    assert_eq!(
        fs::read_dir(&tools).expect("read tools dir").count(),
        1,
        "only the installed binary remains"
    );
}

#[test]
fn explicit_ytdlp_bin_is_never_rewritten() {
    assert_eq!(
        resolve_ytdlp_bin("/opt/custom/yt-dlp"),
        "/opt/custom/yt-dlp"
    );
    assert_eq!(resolve_ytdlp_bin("yt-dlp-custom"), "yt-dlp-custom");
}

#[test]
fn version_output_parsing_takes_the_first_non_empty_line() {
    assert_eq!(
        parse_version_output("2026.12.06\nsecond line\n").as_deref(),
        Some("2026.12.06")
    );
    assert_eq!(
        parse_version_output("\n  2026.12.06  \n").as_deref(),
        Some("2026.12.06")
    );
    assert_eq!(parse_version_output(""), None);
    assert_eq!(parse_version_output("\n  \n"), None);
    assert_eq!(
        parse_version_output("yt-dlp 2024.01.01").as_deref(),
        Some("yt-dlp 2024.01.01")
    );
}

#[cfg(unix)]
#[test]
fn probe_version_kills_a_hung_binary_at_the_timeout() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("fake-version");
    write_executable_script(&bin, "#!/bin/sh\nexec sleep 10\n");
    let started = std::time::Instant::now();
    let version = probe_version_with_timeout(
        bin.to_str().expect("utf8 script path"),
        Duration::from_millis(150),
    );
    assert_eq!(version, None);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "version probe timeout took {:?}",
        started.elapsed()
    );
}

#[cfg(unix)]
#[test]
fn probe_version_caps_binary_output_before_the_version_line() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("fake-version");
    write_executable_script(
        &bin,
        "#!/bin/sh\nprintf '%70000s' ''\nprintf '\\n2026.12.06\\n'\n",
    );
    assert_eq!(
        probe_version_with_timeout(
            bin.to_str().expect("utf8 script path"),
            Duration::from_secs(5)
        ),
        None,
        "captured stdout is capped before the version line"
    );
}

#[test]
fn probe_version_of_a_missing_binary_is_none() {
    assert_eq!(probe_version("definitely-not-a-real-yt-dlp-xyz"), None);
}

#[test]
fn should_provision_only_for_the_missing_bare_default_name() {
    assert!(should_provision("yt-dlp", false, true));
    assert!(!should_provision("yt-dlp", true, true));
    assert!(!should_provision("yt-dlp", false, false));
    assert!(!should_provision("/opt/custom/yt-dlp", false, true));
    assert!(!should_provision("yt-dlp-custom", false, true));
    assert!(may_auto_provision("yt-dlp", true));
    assert!(!may_auto_provision("yt-dlp", false));
    assert!(!may_auto_provision("/opt/yt-dlp", true));
}

#[test]
fn sha256_file_streams_the_same_digest() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("fixture");
    fs::write(&path, b"abc").expect("write fixture");
    assert_eq!(sha256_file(&path).expect("hash"), sha256_hex(b"abc"));
}

#[test]
fn download_agent_is_process_wide_singleton() {
    assert!(
        std::ptr::eq(download_agent(), download_agent()),
        "download_agent() must return the same process-wide Agent (connection reuse)"
    );
}
