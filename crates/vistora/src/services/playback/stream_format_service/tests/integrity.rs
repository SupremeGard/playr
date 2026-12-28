use super::*;
use sha2::{Digest, Sha256};

const BUNDLE: &str = include_str!("../../../../../assets/vendor/hls/hls.min.js");
const LICENSE: &str = include_str!("../../../../../assets/vendor/hls/LICENSE");
const PROVENANCE: &str = include_str!("../../../../../assets/vendor/hls/PROVENANCE.md");
const HLS_SHA256: &str = "e5753b10fc65eae35f21883e684d22c43ce66de968d35166792585b9b8a3f1a2";
const TARBALL_SHA1: &str = "27bf1c9b91c433e25e7a84635fe7491bb5988d93";
const TARBALL_SHA256: &str = "57740c8f3c777b58544623fbb30a051bb797d9a57c6f13b75eac9f6c296462bc";

#[test]
fn vendored_hls_bundle_matches_pinned_digest_and_size() {
    assert_eq!(BUNDLE.len(), 413_181, "hls.min.js byte length");
    let digest = format!("{:x}", Sha256::digest(BUNDLE.as_bytes()));
    assert_eq!(digest, HLS_SHA256, "hls.min.js SHA-256");
}

#[test]
fn vendored_hls_bundle_has_no_script_close_sequence() {
    let contains_close = BUNDLE
        .as_bytes()
        .windows(8)
        .any(|window| window.eq_ignore_ascii_case(b"</script"));
    assert!(!contains_close, "vendored hls.js bundle contains </script");
}

#[test]
fn vendored_hls_license_keeps_upstream_notices() {
    assert!(
        LICENSE.contains("Apache License"),
        "Apache license text missing"
    );
    assert!(LICENSE.contains("Version 2.0"), "Apache version missing");
    assert!(
        LICENSE.contains("Dailymotion"),
        "Dailymotion notice missing"
    );
    assert!(LICENSE.contains("Brightcove"), "Brightcove notice missing");
}

#[test]
fn vendored_hls_provenance_names_version_and_hashes() {
    assert!(
        PROVENANCE.contains("hls.js@1.5.13"),
        "package version missing"
    );
    assert!(PROVENANCE.contains("Apache-2.0"), "license missing");
    assert!(
        PROVENANCE.contains("https://github.com/video-dev/hls.js"),
        "upstream repository missing"
    );
    assert!(PROVENANCE.contains(TARBALL_SHA1), "tarball SHA-1 missing");
    assert!(
        PROVENANCE.contains(TARBALL_SHA256),
        "tarball SHA-256 missing"
    );
    assert!(PROVENANCE.contains(HLS_SHA256), "bundle SHA-256 missing");
    assert!(PROVENANCE.contains("413181"), "bundle byte length missing");
}

#[test]
fn generated_hls_page_inlines_vendored_bundle_without_external_scripts() {
    let html = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
    assert!(
        html.contains(
            "<script>/*! hls.js 1.5.13 | Apache-2.0 | https://github.com/video-dev/hls.js */\n"
        ),
        "inline hls.js banner missing"
    );
    assert!(html.contains(BUNDLE), "vendored hls.js bundle not embedded");
    assert!(
        !html.contains("<script src="),
        "external script tag present"
    );
    assert!(
        !html.contains("cdnjs.cloudflare.com"),
        "cdnjs reference present"
    );
}
