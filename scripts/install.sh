#!/bin/sh
# playr installer for POSIX shells (Linux / macOS).
#
# Downloads the prebuilt binary for this platform from a GitHub Release,
# verifies its SHA-256 checksum against the published .sha256 sidecar,
# and installs it into PLAYR_INSTALL_DIR (default: ~/.local/bin).
#
# Environment overrides:
#   PLAYR_VERSION         Release tag or version to install, e.g. v1.2.0
#                         or 1.2.0. Default: latest release (resolved via
#                         the $BASE/latest redirect; no jq required).
#   PLAYR_INSTALL_BASE_URL
#                         Base URL for release downloads. Assets are
#                         fetched from
#                         $BASE/download/<tag>/<asset>.
#                         Default:
#                         https://github.com/SupremeGard/playr/releases
#   PLAYR_INSTALL_DIR     Install directory.
#                         Default: $HOME/.local/bin
#
# Requirements: curl, and sha256sum (Linux) or shasum (macOS) for
# checksum verification. This installer fails hard if no checksum tool
# is available or if the checksum does not match -- an unverified
# binary is never installed.
#
# Windows is not supported by this script: download the .exe for
# x86_64-pc-windows-msvc from the releases page linked above, or use
# `cargo install --git https://github.com/SupremeGard/playr`.
set -eu

prog="install.sh"

err() {
    printf '%s: error: %s\n' "$prog" "$*" >&2
}

unsupported() {
    err "unsupported platform: OS='$1' arch='$2'"
    err "supported: Linux x86_64/aarch64 (musl) and macOS arm64 (aarch64-apple-darwin)."
    err "install with cargo instead: cargo install --git https://github.com/SupremeGard/playr"
    err "or download a prebuilt binary manually from: $base_url"
    exit 1
}

# Strip trailing slashes so URL joins below use exactly one '/'.
strip_trailing_slashes() {
    _s="$1"
    while case "$_s" in */) true ;; *) false ;; esac; do
        _s="${_s%/}"
    done
    printf '%s' "$_s"
}

base_url="${PLAYR_INSTALL_BASE_URL:-https://github.com/SupremeGard/playr/releases}"
base_url="$(strip_trailing_slashes "$base_url")"

install_dir="${PLAYR_INSTALL_DIR:-}"
if [ -z "$install_dir" ]; then
    if [ -z "${HOME:-}" ]; then
        err "PLAYR_INSTALL_DIR is not set and HOME is empty; cannot determine the install directory."
        exit 1
    fi
    install_dir="$HOME/.local/bin"
fi

if ! command -v curl >/dev/null 2>&1; then
    err "curl is required but was not found in PATH."
    err "install curl with your package manager, or download playr manually from: $base_url"
    exit 1
fi

# --- Platform detection -------------------------------------------------
os="$(uname -s)"
arch_raw="$(uname -m)"

case "$os" in
    CYGWIN*|MINGW*|MSYS*)
        err "this POSIX install script does not support Windows/MSYS/Cygwin (detected OS: $os)."
        err "download the x86_64-pc-windows-msvc .exe asset manually from: $base_url"
        err "or install with cargo: cargo install --git https://github.com/SupremeGard/playr"
        exit 1
        ;;
esac

arch=""
case "$arch_raw" in
    x86_64|amd64) arch="x86_64" ;;
    aarch64|arm64) arch="aarch64" ;;
esac

target=""
case "$os/$arch" in
    Linux/x86_64) target="x86_64-unknown-linux-musl" ;;
    Linux/aarch64) target="aarch64-unknown-linux-musl" ;;
    Darwin/aarch64) target="aarch64-apple-darwin" ;;
    *) unsupported "$os" "$arch_raw" ;;
esac

# --- Release resolution -------------------------------------------------
tag=""
version=""
if [ -n "${PLAYR_VERSION:-}" ]; then
    # Accept both "v1.2.0" and "1.2.0".
    version="${PLAYR_VERSION#v}"
    if [ -z "$version" ]; then
        err "PLAYR_VERSION='$PLAYR_VERSION' does not name a version."
        exit 1
    fi
    tag="v$version"
else
    # Resolve "latest" via the redirect GitHub serves for
    # $base_url/latest -> $base_url/tag/vX.Y.Z. The effective URL's
    # last path segment is the tag. This avoids any jq/API dependency.
    latest_url="$base_url/latest"
    if ! effective_url="$(curl -fsSL -o /dev/null -w '%{url_effective}' "$latest_url")"; then
        err "failed to resolve the latest release from: $latest_url"
        err "set PLAYR_VERSION explicitly (e.g. PLAYR_VERSION=v1.2.0) or download manually from: $base_url"
        exit 1
    fi
    effective_url="$(strip_trailing_slashes "$effective_url")"
    tag="${effective_url##*/}"
    case "$tag" in
        v*) ;;
        *)
            err "could not determine the latest release tag from redirect to: $effective_url"
            err "set PLAYR_VERSION explicitly (e.g. PLAYR_VERSION=v1.2.0) or download manually from: $base_url"
            exit 1
            ;;
    esac
    version="${tag#v}"
fi

asset="playr-$version-$target"
asset_url="$base_url/download/$tag/$asset"
checksum_url="$asset_url.sha256"

# --- Download + verify --------------------------------------------------
tmpdir="$(mktemp -d)"
trap 'rm -rf "$tmpdir"' EXIT INT TERM HUP

printf 'Downloading %s (%s)\n' "$asset" "$tag"
if ! curl -fsSL -o "$tmpdir/$asset" "$asset_url"; then
    err "download failed: $asset_url"
    err "check that release $tag exists for $target, or set PLAYR_VERSION; releases: $base_url"
    exit 1
fi

if ! curl -fsSL -o "$tmpdir/$asset.sha256" "$checksum_url"; then
    err "download failed: $checksum_url"
    err "refusing to install an unverified binary."
    exit 1
fi

expected="$(awk '{print $1; exit}' "$tmpdir/$asset.sha256")"
if [ -z "$expected" ]; then
    err "checksum sidecar is empty or malformed: $checksum_url"
    err "refusing to install an unverified binary."
    exit 1
fi

actual=""
if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$tmpdir/$asset" | awk '{print $1; exit}')"
elif command -v shasum >/dev/null 2>&1; then
    actual="$(shasum -a 256 "$tmpdir/$asset" | awk '{print $1; exit}')"
else
    err "neither sha256sum nor shasum was found in PATH; cannot verify the download."
    err "install coreutils (sha256sum) or perl (shasum), or download manually from: $base_url"
    err "refusing to install an unverified binary."
    exit 1
fi

# Compare case-insensitively: sidecars are lowercase hex, but be lenient
# about tools that emit uppercase.
expected_lc="$(printf '%s' "$expected" | tr '[:upper:]' '[:lower:]')"
actual_lc="$(printf '%s' "$actual" | tr '[:upper:]' '[:lower:]')"
if [ "$expected_lc" != "$actual_lc" ]; then
    err "checksum mismatch for $asset:"
    err "  expected (from .sha256 sidecar): $expected"
    err "  actual:                          $actual"
    err "refusing to install; nothing was installed."
    exit 1
fi
printf 'Checksum verified: %s\n' "$actual_lc"

# --- Install ------------------------------------------------------------
mkdir -p "$install_dir"

# Install via a temporary file in the destination directory + rename so
# a failed/interrupted copy never leaves a partial `playr` behind.
tmp_dest="$install_dir/.playr.tmp.$$"
trap 'rm -rf "$tmpdir"; rm -f "$tmp_dest"' EXIT INT TERM HUP
cp "$tmpdir/$asset" "$tmp_dest"
chmod +x "$tmp_dest"
mv -f "$tmp_dest" "$install_dir/playr"
trap 'rm -rf "$tmpdir"' EXIT INT TERM HUP

printf 'Installed playr to %s\n' "$install_dir/playr"

if ! version_output="$("$install_dir/playr" --version 2>&1)"; then
    err "installed binary at $install_dir/playr failed to run ('playr --version' nonzero)."
    err "output: $version_output"
    exit 1
fi
printf '%s\n' "$version_output"
printf 'Done. Make sure %s is on your PATH.\n' "$install_dir"
