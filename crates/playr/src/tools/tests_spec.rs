use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use super::*;
use crate::error::Error;

static SPEC_ENV_LOCK: Mutex<()> = Mutex::new(());

pub(super) fn lock_spec_env() -> MutexGuard<'static, ()> {
    SPEC_ENV_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn sha256_matches_known_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

pub(super) const fn platform(os: &'static str, arch: &'static str) -> Platform {
    Platform { os, arch }
}

#[test]
fn asset_names_per_platform() {
    assert_eq!(
        asset_file_name(Tool::YtDlp, platform("linux", "x86_64")),
        Some("yt-dlp_linux")
    );
    assert_eq!(
        asset_file_name(Tool::YtDlp, platform("linux", "aarch64")),
        Some("yt-dlp_linux_aarch64")
    );
    assert_eq!(
        asset_file_name(Tool::YtDlp, platform("macos", "x86_64")),
        Some("yt-dlp_macos")
    );
    assert_eq!(
        asset_file_name(Tool::YtDlp, platform("macos", "aarch64")),
        Some("yt-dlp_macos")
    );
    assert_eq!(
        asset_file_name(Tool::YtDlp, platform("windows", "x86_64")),
        Some("yt-dlp.exe")
    );
    assert_eq!(
        asset_file_name(Tool::YtDlp, platform("windows", "aarch64")),
        Some("yt-dlp_arm64.exe")
    );
    assert_eq!(
        asset_file_name(Tool::YtDlp, platform("freebsd", "x86_64")),
        None
    );

    let ffmpeg_linux =
        asset_file_name(Tool::Ffmpeg, platform("linux", "x86_64")).expect("linux ffmpeg");
    assert!(
        ffmpeg_linux.ends_with("-linux64-gpl-8.1.tar.xz"),
        "{ffmpeg_linux}"
    );
    let ffmpeg_linux_arm =
        asset_file_name(Tool::Ffmpeg, platform("linux", "aarch64")).expect("linux arm ffmpeg");
    assert!(
        ffmpeg_linux_arm.ends_with("-linuxarm64-gpl-8.1.tar.xz"),
        "{ffmpeg_linux_arm}"
    );
    let ffmpeg_win =
        asset_file_name(Tool::Ffmpeg, platform("windows", "x86_64")).expect("windows ffmpeg");
    assert!(
        Path::new(ffmpeg_win)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip")),
        "{ffmpeg_win}"
    );
    assert_eq!(
        asset_file_name(Tool::Ffmpeg, platform("windows", "aarch64")),
        None
    );
    assert_eq!(
        asset_file_name(Tool::Ffmpeg, platform("macos", "aarch64")),
        Some("ffmpeg-macos-arm64.zip")
    );
    assert_eq!(
        asset_file_name(Tool::Ffmpeg, platform("macos", "x86_64")),
        Some("ffmpeg-macos-x86_64.zip")
    );
    assert_eq!(
        asset_file_name(Tool::Ffmpeg, platform("freebsd", "x86_64")),
        None
    );
}

#[test]
fn pinned_assets_pair_file_name_and_sha256() {
    let _env = lock_spec_env();
    let cases = [
        (
            Tool::YtDlp,
            platform("linux", "x86_64"),
            "yt-dlp_linux",
            "babeaad74de6d6457ea026b3934fff8de57e0d65a353d93895957af07c427046",
        ),
        (
            Tool::YtDlp,
            platform("linux", "aarch64"),
            "yt-dlp_linux_aarch64",
            "08f4e51c5b8ed97db1a9ee4b0a30d4865472223f8ebb8684dc343f726e2cac31",
        ),
        (
            Tool::YtDlp,
            platform("macos", "x86_64"),
            "yt-dlp_macos",
            "4cc85940e10e5d7f8705d1461dba87fda6d9f703fc3ea3de978349c4492c1417",
        ),
        (
            Tool::YtDlp,
            platform("macos", "aarch64"),
            "yt-dlp_macos",
            "4cc85940e10e5d7f8705d1461dba87fda6d9f703fc3ea3de978349c4492c1417",
        ),
        (
            Tool::YtDlp,
            platform("windows", "x86_64"),
            "yt-dlp.exe",
            "ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5",
        ),
        (
            Tool::YtDlp,
            platform("windows", "aarch64"),
            "yt-dlp_arm64.exe",
            "c573b573e0a12d6889ab9c39a96377026cfb31b50503499f9793cca69c0f6c82",
        ),
        (
            Tool::Ffmpeg,
            platform("linux", "x86_64"),
            "ffmpeg-n8.1.4-18-g22b33bc196-linux64-gpl-8.1.tar.xz",
            "9077fa82c2d54c6322c0d094ae4a174efd423e87acebe8653fe5e8de989f0911",
        ),
        (
            Tool::Ffmpeg,
            platform("linux", "aarch64"),
            "ffmpeg-n8.1.4-18-g22b33bc196-linuxarm64-gpl-8.1.tar.xz",
            "e4fb0162dbc3bd83d10decb92813373599fef93e47e65038ef6fefa10f53c3fd",
        ),
        (
            Tool::Ffmpeg,
            platform("windows", "x86_64"),
            "ffmpeg-n8.1.4-18-g22b33bc196-win64-gpl-8.1.zip",
            "a225e9a7a1e51cf153ee24190fc128853c6c989874fb04d30cff130072291e3d",
        ),
        (
            Tool::Ffmpeg,
            platform("macos", "aarch64"),
            "ffmpeg-macos-arm64.zip",
            "1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1",
        ),
        (
            Tool::Ffmpeg,
            platform("macos", "x86_64"),
            "ffmpeg-macos-x86_64.zip",
            "35b3d82cccc2c1d644d49d15f5e57eb913a08ef68f798042c90eecec62c51f1e",
        ),
    ];
    for (tool, target, file_name, sha256) in cases {
        let asset = pinned_asset(tool, target).expect("pinned asset descriptor");
        assert_eq!(asset.file_name, file_name, "{tool:?} on {target:?}");
        assert_eq!(asset.sha256, sha256, "{tool:?} on {target:?}");
        let resolved = spec(tool, target).expect("spec from pinned asset");
        assert_eq!(
            resolved.file_name, asset.file_name,
            "{tool:?} on {target:?}"
        );
        assert_eq!(resolved.sha256, asset.sha256, "{tool:?} on {target:?}");
    }
    assert!(pinned_asset(Tool::YtDlp, platform("freebsd", "x86_64")).is_none());
    assert!(pinned_asset(Tool::Ffmpeg, platform("windows", "aarch64")).is_none());
}

#[test]
fn installed_names_per_os() {
    assert_eq!(installed_file_name(Tool::YtDlp, "linux"), "yt-dlp");
    assert_eq!(installed_file_name(Tool::YtDlp, "macos"), "yt-dlp");
    assert_eq!(installed_file_name(Tool::YtDlp, "windows"), "yt-dlp.exe");
    assert_eq!(installed_file_name(Tool::Ffmpeg, "linux"), "ffmpeg");
    assert_eq!(installed_file_name(Tool::Ffmpeg, "windows"), "ffmpeg.exe");
}

#[test]
fn specs_pin_version_url_and_checksum() {
    let _env = lock_spec_env();
    let linux = spec(Tool::YtDlp, platform("linux", "x86_64")).expect("linux yt-dlp spec");
    assert_eq!(linux.file_name, "yt-dlp_linux");
    assert_eq!(
        linux.url,
        "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.06/yt-dlp_linux"
    );
    assert_eq!(linux.sha256.len(), 64);
    assert_eq!(linux.kind, InstallKind::DirectBinary);

    let linux_arm =
        spec(Tool::YtDlp, platform("linux", "aarch64")).expect("linux arm64 yt-dlp spec");
    assert_eq!(linux_arm.file_name, "yt-dlp_linux_aarch64");
    assert_eq!(
        linux_arm.url,
        "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.06/yt-dlp_linux_aarch64"
    );
    assert_eq!(
        linux_arm.sha256,
        "08f4e51c5b8ed97db1a9ee4b0a30d4865472223f8ebb8684dc343f726e2cac31"
    );

    let macos = spec(Tool::YtDlp, platform("macos", "x86_64")).expect("macos yt-dlp spec");
    assert!(macos.url.ends_with("/yt-dlp_macos"), "{}", macos.url);
    assert_eq!(
        spec(Tool::YtDlp, platform("macos", "aarch64")),
        Some(macos.clone())
    );
    let windows = spec(Tool::YtDlp, platform("windows", "x86_64")).expect("windows yt-dlp spec");
    assert!(windows.url.ends_with("/yt-dlp.exe"), "{}", windows.url);
    let windows_arm =
        spec(Tool::YtDlp, platform("windows", "aarch64")).expect("windows arm64 yt-dlp spec");
    assert_eq!(windows_arm.file_name, "yt-dlp_arm64.exe");
    assert_eq!(
        windows_arm.sha256,
        "c573b573e0a12d6889ab9c39a96377026cfb31b50503499f9793cca69c0f6c82"
    );
    assert!(spec(Tool::YtDlp, platform("freebsd", "x86_64")).is_none());

    let ffmpeg = spec(Tool::Ffmpeg, platform("linux", "x86_64")).expect("linux ffmpeg spec");
    assert_eq!(ffmpeg.kind, InstallKind::Archive);
    assert!(ffmpeg.url.contains(FFMPEG_TAG), "{}", ffmpeg.url);
    assert_eq!(ffmpeg.sha256.len(), 64);

    let ffmpeg_arm =
        spec(Tool::Ffmpeg, platform("linux", "aarch64")).expect("linux arm64 ffmpeg spec");
    assert_eq!(
        ffmpeg_arm.file_name,
        "ffmpeg-n8.1.4-18-g22b33bc196-linuxarm64-gpl-8.1.tar.xz"
    );
    assert_eq!(
        ffmpeg_arm.sha256,
        "e4fb0162dbc3bd83d10decb92813373599fef93e47e65038ef6fefa10f53c3fd"
    );

    let macos_ffmpeg =
        spec(Tool::Ffmpeg, platform("macos", "aarch64")).expect("macos arm64 ffmpeg spec");
    assert_eq!(macos_ffmpeg.kind, InstallKind::Archive);
    assert_eq!(macos_ffmpeg.file_name, "ffmpeg-macos-arm64.zip");
    assert_eq!(macos_ffmpeg.url, FFMPEG_MACOS_ARM64_URL);
    assert_eq!(
        macos_ffmpeg.sha256,
        "1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1"
    );

    let macos_x86 =
        spec(Tool::Ffmpeg, platform("macos", "x86_64")).expect("macos x86_64 ffmpeg spec");
    assert_eq!(macos_x86.kind, InstallKind::Archive);
    assert_eq!(macos_x86.file_name, "ffmpeg-macos-x86_64.zip");
    assert_eq!(macos_x86.url, FFMPEG_MACOS_X86_64_URL);
    assert_eq!(
        macos_x86.sha256,
        "35b3d82cccc2c1d644d49d15f5e57eb913a08ef68f798042c90eecec62c51f1e"
    );
    assert!(spec(Tool::Ffmpeg, platform("freebsd", "x86_64")).is_none());
}

#[test]
fn spec_selection_unknown_platforms_is_none() {
    let _env = lock_spec_env();
    assert!(spec(Tool::YtDlp, platform("freebsd", "aarch64")).is_none());
    assert!(spec(Tool::YtDlp, platform("linux", "riscv64")).is_none());
    assert!(spec(Tool::Ffmpeg, platform("linux", "powerpc64")).is_none());
    assert!(spec(Tool::Ffmpeg, platform("macos", "arm")).is_none());
    assert!(spec(Tool::Ffmpeg, platform("windows", "aarch64")).is_none());
    for tool in [Tool::YtDlp, Tool::Ffmpeg] {
        for platform in [
            platform("linux", "x86_64"),
            platform("linux", "aarch64"),
            platform("macos", "x86_64"),
            platform("macos", "aarch64"),
        ] {
            assert!(spec(tool, platform).is_some(), "{tool:?} on {platform:?}");
        }
    }
    assert!(spec(Tool::YtDlp, platform("windows", "x86_64")).is_some());
    assert!(spec(Tool::YtDlp, platform("windows", "aarch64")).is_some());
    assert!(spec(Tool::Ffmpeg, platform("windows", "x86_64")).is_some());
}

#[expect(
    unsafe_code,
    reason = "edition 2024 makes env::set_var/remove_var unsafe; SPEC_ENV_LOCK serializes the mutation"
)]
#[test]
fn spec_honours_partial_ffmpeg_env_overrides() {
    let _env = lock_spec_env();
    let linux = platform("linux", "x86_64");
    let pinned_file = asset_file_name(Tool::Ffmpeg, linux).expect("pinned linux ffmpeg file");

    // SAFETY: `_env` holds SPEC_ENV_LOCK, which serializes every tool-spec env
    // mutation in the test module.
    unsafe {
        std::env::set_var("PLAYR_FFMPEG_SHA256", "b".repeat(64));
    }
    let sha_only = spec(Tool::Ffmpeg, linux).expect("sha-overridden ffmpeg spec");
    // SAFETY: same lock-held window as the set above.
    unsafe {
        std::env::remove_var("PLAYR_FFMPEG_SHA256");
        std::env::set_var(
            "PLAYR_FFMPEG_ARCHIVE_URL",
            "https://mirror.example/ffmpeg-custom.zip",
        );
    }
    let url_only = spec(Tool::Ffmpeg, linux).expect("url-overridden ffmpeg spec");
    // SAFETY: same lock-held window as the set above.
    unsafe {
        std::env::remove_var("PLAYR_FFMPEG_ARCHIVE_URL");
        std::env::set_var(
            "PLAYR_FFMPEG_ARCHIVE_URL",
            "https://mirror.example/custom-unknown.tar.xz",
        );
        std::env::set_var("PLAYR_FFMPEG_SHA256", "c".repeat(64));
    }
    let unknown = spec(Tool::Ffmpeg, platform("freebsd", "x86_64"))
        .expect("override supplies a spec for an unknown platform");
    // SAFETY: same lock-held window as the set above.
    unsafe {
        std::env::remove_var("PLAYR_FFMPEG_ARCHIVE_URL");
        std::env::remove_var("PLAYR_FFMPEG_SHA256");
    }

    assert_eq!(sha_only.file_name.as_str(), pinned_file);
    assert_eq!(sha_only.sha256, "b".repeat(64));
    assert_eq!(sha_only.kind, InstallKind::Archive);
    assert!(sha_only.url.contains(FFMPEG_TAG), "{}", sha_only.url);
    assert!(
        sha_only.url.ends_with(&format!("/{pinned_file}")),
        "{}",
        sha_only.url
    );

    assert_eq!(url_only.file_name.as_str(), pinned_file);
    assert_eq!(url_only.url, "https://mirror.example/ffmpeg-custom.zip");
    assert_eq!(
        url_only.sha256,
        "9077fa82c2d54c6322c0d094ae4a174efd423e87acebe8653fe5e8de989f0911"
    );
    assert_eq!(url_only.kind, InstallKind::Archive);

    assert_eq!(unknown.file_name, "custom-unknown.tar.xz");
    assert_eq!(unknown.url, "https://mirror.example/custom-unknown.tar.xz");
    assert_eq!(unknown.sha256, "c".repeat(64));
    assert_eq!(unknown.kind, InstallKind::Archive);
}

#[test]
fn tools_dir_prefers_data_home_then_home() {
    let data = Path::new("/data");
    let home = Path::new("/home/user");
    assert_eq!(
        tools_dir(Some(data), Some(home)),
        Path::new("/data/playr/tools")
    );
    assert_eq!(
        tools_dir(None, Some(home)),
        Path::new("/home/user/.local/share/playr/tools")
    );
    assert_eq!(
        tools_dir(Some(Path::new("")), Some(home)),
        Path::new("/home/user/.local/share/playr/tools")
    );
    assert_eq!(
        tools_dir(None, None),
        PathBuf::from(".local/share/playr/tools")
    );
}

#[test]
fn provisioned_path_requires_existing_executable() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(provisioned_path_in(Tool::YtDlp, "linux", dir.path()).is_none());

    let file = dir.path().join("yt-dlp");
    fs::write(&file, b"fake").expect("write fixture");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert!(provisioned_path_in(Tool::YtDlp, "linux", dir.path()).is_none());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    assert_eq!(
        provisioned_path_in(Tool::YtDlp, "linux", dir.path()),
        Some(file.clone())
    );
    assert!(provisioned_path_in(Tool::YtDlp, "windows", dir.path()).is_none());
    let exe = dir.path().join("yt-dlp.exe");
    fs::write(&exe, b"fake").expect("write fixture");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    assert_eq!(
        provisioned_path_in(Tool::YtDlp, "windows", dir.path()),
        Some(exe)
    );
}

#[test]
fn install_verified_file_checks_digest_and_installs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("download");
    let dest_dir = dir.path().join("tools");
    fs::create_dir_all(&dest_dir).expect("mkdir");
    let dest = dest_dir.join("yt-dlp");
    let mut fixture = fs::File::create(&src).expect("create fixture");
    fixture.write_all(b"abc").expect("write fixture");
    drop(fixture);

    let error = install_verified_file(Tool::YtDlp, &src, &dest, &"0".repeat(64))
        .expect_err("bad checksum must fail");
    assert!(matches!(
        error,
        Error::ToolChecksumMismatch { tool: "yt-dlp" }
    ));
    assert!(!dest.exists());

    let installed =
        install_verified_file(Tool::YtDlp, &src, &dest, &sha256_hex(b"abc")).expect("install");
    assert_eq!(installed, dest);
    assert_eq!(fs::read(&dest).expect("read installed"), b"abc");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&dest).expect("metadata").permissions().mode();
        assert_eq!(mode & 0o777, 0o755, "installed tool is executable");
    }
    assert_eq!(
        provisioned_path_in(Tool::YtDlp, "linux", &dest_dir),
        Some(dest)
    );
}

#[test]
fn install_from_file_rejects_wrong_tool_bytes_and_archives() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("download");
    fs::write(&src, b"not the pinned yt-dlp").expect("write fixture");

    if spec(Tool::YtDlp, Platform::current()).is_some() {
        let error = install_from_file(Tool::YtDlp, &src, dir.path())
            .expect_err("fixture is not the pinned binary");
        assert!(matches!(
            error,
            Error::ToolChecksumMismatch { tool: "yt-dlp" }
        ));
    }

    if spec(Tool::Ffmpeg, Platform::current()).is_some() {
        let error = install_from_file(Tool::Ffmpeg, &src, dir.path())
            .expect_err("fixture is not the pinned ffmpeg archive");
        assert!(matches!(
            error,
            Error::ToolChecksumMismatch { tool: "ffmpeg" }
        ));
    }
}
