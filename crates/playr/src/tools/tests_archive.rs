use std::fs;
use std::path::{Path, PathBuf};

use super::tests_spec::{lock_spec_env, platform};
use super::*;
use crate::error::Error;

#[test]
fn provision_in_returns_existing_without_downloading() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir
        .path()
        .join(installed_file_name(Tool::YtDlp, std::env::consts::OS));
    fs::write(&file, b"already here").expect("write fixture");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    assert_eq!(
        provision_in(Tool::YtDlp, dir.path()).expect("provisioned"),
        file
    );
}

#[test]
fn tar_extract_args_dispatch_by_extension() {
    let dest = Path::new("/tmp/extract-out");
    assert_eq!(
        tar_extract_args("ffmpeg.tar.xz", Path::new("/dl/a.zip"), dest),
        vec![
            "-xJf",
            "/dl/a.zip",
            "--no-same-owner",
            "--no-same-permissions",
            "-C",
            "/tmp/extract-out"
        ]
    );
    assert_eq!(
        tar_extract_args("ffmpeg.zip", Path::new("/dl/a.tar.xz"), dest),
        vec![
            "-xJf",
            "/dl/a.tar.xz",
            "--no-same-owner",
            "--no-same-permissions",
            "-C",
            "/tmp/extract-out"
        ]
    );
    assert_eq!(
        tar_extract_args(
            "ffmpeg-macos-arm64.zip",
            Path::new("/dl/ffmpeg-macos-arm64.zip"),
            dest
        ),
        vec![
            "-xf",
            "/dl/ffmpeg-macos-arm64.zip",
            "--no-same-owner",
            "--no-same-permissions",
            "-C",
            "/tmp/extract-out"
        ]
    );
    assert_eq!(
        tar_extract_args("FFMPEG.TAR.XZ", Path::new("/dl/A.TAR.XZ"), dest)[0],
        "-xJf"
    );
    assert_eq!(
        tar_extract_args("ffmpeg.ZIP", Path::new("/dl/A.ZIP"), dest)[0],
        "-xf"
    );
}

#[cfg(unix)]
fn make_ffmpeg_archive(root: &Path, with_binary: bool) -> (PathBuf, String) {
    use std::os::unix::fs::PermissionsExt as _;
    let staging = root.join("src");
    let bin = staging.join("ffmpeg-test").join("bin");
    fs::create_dir_all(&bin).expect("mkdir archive tree");
    if with_binary {
        let fake = bin.join("ffmpeg");
        fs::write(&fake, "#!/bin/sh\necho 'ffmpeg version 9.9-test'\n").expect("write fake ffmpeg");
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).expect("chmod fake");
    } else {
        fs::write(bin.join("README.txt"), "no binary here\n").expect("write readme");
    }
    let archive = root.join("ffmpeg.tar.xz");
    let status = std::process::Command::new("tar")
        .args(["-cJf"])
        .arg(&archive)
        .args(["-C", staging.to_str().expect("utf8 staging")])
        .arg("ffmpeg-test")
        .status()
        .expect("run tar to build fixture archive");
    assert!(status.success(), "tar fixture build failed");
    let sha256 = sha256_file(&archive).expect("hash fixture archive");
    (archive, sha256)
}

#[cfg(unix)]
fn ffmpeg_spec_with_sha256(sha256: &str) -> ToolSpec {
    ToolSpec {
        tool: Tool::Ffmpeg,
        file_name: "ffmpeg.tar.xz".to_string(),
        url: "http://127.0.0.1/ffmpeg.tar.xz".to_string(),
        sha256: sha256.to_string(),
        kind: InstallKind::Archive,
    }
}

#[test]
#[cfg(unix)]
fn install_from_archive_extracts_the_bin_binary() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("tempdir");
    let (archive, sha256) = make_ffmpeg_archive(dir.path(), true);
    let spec = ffmpeg_spec_with_sha256(&sha256);
    let tools = dir.path().join("tools");

    let installed = install_from_archive_with_spec(&archive, Tool::Ffmpeg, &tools, &spec)
        .expect("install ffmpeg from archive");
    assert_eq!(installed, tools.join("ffmpeg"));
    let body = fs::read_to_string(&installed).expect("read installed ffmpeg");
    assert!(body.contains("ffmpeg version 9.9-test"), "{body}");
    let mode = fs::metadata(&installed)
        .expect("metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755, "installed ffmpeg is executable");
    assert_eq!(
        provisioned_path_in(Tool::Ffmpeg, "linux", &tools),
        Some(installed)
    );
    let entries: Vec<String> = fs::read_dir(&tools)
        .expect("read tools dir")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec!["ffmpeg".to_string()]);
}

#[test]
fn create_unique_temp_helpers_are_distinct_owner_only_and_exclusive() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("ffmpeg.tar.xz");
    let created = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let target = &target;
                scope.spawn(move || {
                    let (file, handle) = create_unique_temp_file(target).expect("temp file");
                    drop(handle);
                    let subdir = create_unique_temp_dir(target).expect("temp dir");
                    (file, subdir)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("worker thread"))
            .collect::<Vec<_>>()
    });
    let files: std::collections::HashSet<PathBuf> =
        created.iter().map(|(file, _)| file.clone()).collect();
    let dirs: std::collections::HashSet<PathBuf> =
        created.iter().map(|(_, subdir)| subdir.clone()).collect();
    assert_eq!(files.len(), 8, "temp files must be unique");
    assert_eq!(dirs.len(), 8, "temp dirs must be unique");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        for (file, subdir) in &created {
            let file_mode = fs::metadata(file)
                .expect("file metadata")
                .permissions()
                .mode();
            assert_eq!(file_mode & 0o777, 0o600, "temp file mode");
            let dir_mode = fs::metadata(subdir)
                .expect("dir metadata")
                .permissions()
                .mode();
            assert_eq!(dir_mode & 0o777, 0o700, "temp dir mode");
        }
    }
    for (file, subdir) in created {
        let _ = fs::remove_file(file);
        let _ = fs::remove_dir(subdir);
    }
}

#[test]
fn enforce_extract_limits_caps_entries_and_bytes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let too_many = dir.path().join("many");
    fs::create_dir_all(&too_many).expect("mkdir");
    fs::write(too_many.join("a"), b"a").expect("write a");
    fs::write(too_many.join("b"), b"b").expect("write b");
    let error = enforce_extract_limits(
        &too_many,
        Tool::Ffmpeg,
        ExtractLimits {
            max_entries: 1,
            max_bytes: 1024,
        },
    )
    .expect_err("entry cap must reject");
    assert!(
        matches!(error, Error::ToolDownloadFailed { tool: "ffmpeg", ref detail } if detail.contains("entry limit")),
        "{error:?}"
    );

    let too_big = dir.path().join("big");
    fs::create_dir_all(&too_big).expect("mkdir");
    fs::write(too_big.join("payload"), b"12345678901").expect("write payload");
    let error = enforce_extract_limits(
        &too_big,
        Tool::Ffmpeg,
        ExtractLimits {
            max_entries: 10,
            max_bytes: 10,
        },
    )
    .expect_err("byte cap must reject");
    assert!(
        matches!(error, Error::ToolDownloadFailed { tool: "ffmpeg", ref detail } if detail.contains("byte limit")),
        "{error:?}"
    );
    enforce_extract_limits(
        &too_big,
        Tool::Ffmpeg,
        ExtractLimits {
            max_entries: 10,
            max_bytes: 11,
        },
    )
    .expect("exact cap allowed");
}

#[test]
#[cfg(unix)]
fn enforce_extract_limits_does_not_follow_symlinks() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("tempdir");
    let big = outside.path().join("big");
    fs::write(&big, vec![b'x'; 64]).expect("write big");
    let root = dir.path().join("extract");
    fs::create_dir_all(&root).expect("mkdir");
    std::os::unix::fs::symlink(&big, root.join("link")).expect("plant symlink");
    enforce_extract_limits(
        &root,
        Tool::Ffmpeg,
        ExtractLimits {
            max_entries: 10,
            max_bytes: 10,
        },
    )
    .expect("symlink target must not count toward byte cap");
}

#[test]
#[cfg(unix)]
fn install_from_archive_does_not_follow_preplanted_predictable_temp_paths() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().expect("tempdir");
    let (archive, sha256) = make_ffmpeg_archive(dir.path(), true);
    let spec = ffmpeg_spec_with_sha256(&sha256);
    let tools = dir.path().join("tools");
    fs::create_dir_all(&tools).expect("mkdir tools");
    let victim = dir.path().join("victim");
    fs::write(&victim, b"untouched").expect("write victim");
    let staged = tools.join("ffmpeg.installing");
    symlink(&victim, &staged).expect("plant staging symlink");
    let extract = tools.join("ffmpeg-extract.tmp");
    symlink(dir.path(), &extract).expect("plant extract symlink");

    let installed = install_from_archive_with_spec(&archive, Tool::Ffmpeg, &tools, &spec)
        .expect("install must not touch pre-planted symlinks");
    assert_eq!(installed, tools.join("ffmpeg"));
    assert_eq!(fs::read(&victim).expect("read victim"), b"untouched");
    assert_eq!(
        fs::read(&installed).expect("read installed"),
        fs::read(dir.path().join("src/ffmpeg-test/bin/ffmpeg")).expect("read fixture")
    );
    assert!(
        fs::symlink_metadata(&staged).is_ok(),
        "a pre-planted staging symlink is not ours to remove"
    );
    assert!(
        fs::symlink_metadata(&extract).is_ok(),
        "a pre-planted extract symlink is not ours to remove"
    );
}

#[test]
#[cfg(unix)]
fn install_from_file_does_not_follow_preplanted_installing_symlink() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("download");
    fs::write(&src, b"abc").expect("write fixture");
    let dest_dir = dir.path().join("tools");
    fs::create_dir_all(&dest_dir).expect("mkdir tools");
    let dest = dest_dir.join("yt-dlp");
    let victim = dir.path().join("victim");
    fs::write(&victim, b"untouched").expect("write victim");
    let staged = dest_dir.join("yt-dlp.installing");
    symlink(&victim, &staged).expect("plant staging symlink");

    let installed =
        install_verified_file(Tool::YtDlp, &src, &dest, &sha256_hex(b"abc")).expect("install");
    assert_eq!(installed, dest);
    assert_eq!(fs::read(&dest).expect("read installed"), b"abc");
    assert_eq!(fs::read(&victim).expect("read victim"), b"untouched");
    assert!(fs::symlink_metadata(&staged).is_ok());
}

#[test]
#[cfg(unix)]
fn install_from_archive_rejects_a_wrong_sha_without_installing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (archive, _sha256) = make_ffmpeg_archive(dir.path(), true);
    let spec = ffmpeg_spec_with_sha256(&"0".repeat(64));
    let tools = dir.path().join("tools");

    let error = install_from_archive_with_spec(&archive, Tool::Ffmpeg, &tools, &spec)
        .expect_err("wrong archive checksum must fail");
    assert!(matches!(
        error,
        Error::ToolChecksumMismatch { tool: "ffmpeg" }
    ));
    assert!(!tools.join("ffmpeg").exists());
}

#[test]
#[cfg(unix)]
fn install_from_archive_rejects_an_archive_without_the_binary() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (archive, sha256) = make_ffmpeg_archive(dir.path(), false);
    let spec = ffmpeg_spec_with_sha256(&sha256);
    let tools = dir.path().join("tools");

    let error = install_from_archive_with_spec(&archive, Tool::Ffmpeg, &tools, &spec)
        .expect_err("archive without ffmpeg must fail");
    assert!(
        matches!(error, Error::ToolDownloadFailed { tool: "ffmpeg", ref detail } if detail.contains("no ffmpeg binary")),
        "{error:?}"
    );
    assert!(!tools.join("ffmpeg").exists());
    assert_eq!(
        fs::read_dir(&tools).expect("read tools dir").count(),
        0,
        "failure path must clean up its unique temp dir"
    );
}

#[expect(
    unsafe_code,
    reason = "edition 2024 makes env::set_var/remove_var unsafe; SPEC_ENV_LOCK serializes the mutation"
)]
#[test]
#[cfg(unix)]
fn install_from_archive_honours_the_spec_env_overrides() {
    let _env = lock_spec_env();
    let dir = tempfile::tempdir().expect("tempdir");
    let (archive, sha256) = make_ffmpeg_archive(dir.path(), true);
    let tools = dir.path().join("tools");
    // SAFETY: `_env` holds SPEC_ENV_LOCK, which serializes every tool-spec env
    // mutation in the test module.
    unsafe {
        std::env::set_var("PLAYR_FFMPEG_ARCHIVE_URL", "http://127.0.0.1/ffmpeg.tar.xz");
        std::env::set_var("PLAYR_FFMPEG_SHA256", &sha256);
    }
    let result = install_from_archive(&archive, Tool::Ffmpeg, &tools);
    // SAFETY: same lock-held window as the set above.
    unsafe {
        std::env::remove_var("PLAYR_FFMPEG_ARCHIVE_URL");
        std::env::remove_var("PLAYR_FFMPEG_SHA256");
    }
    let installed = result.expect("install via env-overridden spec");
    assert_eq!(installed, tools.join("ffmpeg"));
    assert!(installed.exists());
}

#[expect(
    unsafe_code,
    reason = "edition 2024 makes env::set_var/remove_var unsafe; SPEC_ENV_LOCK serializes the mutation"
)]
#[test]
fn spec_honours_the_ytdlp_env_overrides() {
    let _env = lock_spec_env();
    // SAFETY: `_env` holds SPEC_ENV_LOCK, which serializes every tool-spec env
    // mutation in the test module.
    unsafe {
        std::env::set_var("PLAYR_YTDLP_URL", "http://127.0.0.1/yt-dlp_fake");
        std::env::set_var("PLAYR_YTDLP_SHA256", "a".repeat(64));
    }
    let overridden =
        spec(Tool::YtDlp, platform("linux", "x86_64")).expect("overridden yt-dlp spec");
    let overridden_arm =
        spec(Tool::YtDlp, platform("linux", "aarch64")).expect("overridden arm64 yt-dlp spec");
    // SAFETY: same lock-held window as the set above.
    unsafe {
        std::env::remove_var("PLAYR_YTDLP_URL");
        std::env::remove_var("PLAYR_YTDLP_SHA256");
    }
    assert_eq!(overridden.url, "http://127.0.0.1/yt-dlp_fake");
    assert_eq!(overridden.sha256, "a".repeat(64));
    assert_eq!(overridden_arm.url, "http://127.0.0.1/yt-dlp_fake");
    assert_eq!(overridden_arm.file_name, "yt-dlp_linux_aarch64");
    assert_eq!(overridden.file_name, "yt-dlp_linux");
    assert_eq!(overridden.kind, InstallKind::DirectBinary);
    let pinned = spec(Tool::YtDlp, platform("linux", "x86_64")).expect("pinned yt-dlp spec");
    assert!(pinned.url.contains("github.com/yt-dlp"), "{}", pinned.url);
}
