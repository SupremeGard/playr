#!/bin/sh
# Install the playr VLC Lua extension (playr.lua) into VLC's per-user
# Lua extensions directory. POSIX sh; never uses sudo; never deletes.
set -eu

usage() {
    cat <<'EOF'
Usage: install.sh [--dry-run] [SOURCE]

Install playr.lua into VLC's per-user Lua extensions directory.

Options:
  --dry-run          Print the planned commands; change nothing.
  -h, --help         Show this help and exit.

Source (first match wins):
  1. First positional argument
  2. $PLAYR_LUA_SRC
  3. ./playr.lua next to this script

Destination (first match wins):
  1. $VLC_LUA_EXT_DIR
  2. $XDG_DATA_HOME/vlc/lua/extensions (when XDG_DATA_HOME is set)
  3. ~/.local/share/vlc/lua/extensions (Linux)
  4. ~/Library/Preferences/vlc/lua/extensions (Darwin/macOS)

The extension file is installed as "playr.lua" in the destination.
This script never uses sudo and never deletes anything.
EOF
}

dry_run=0
src_arg=""

for arg in "$@"; do
    case "$arg" in
        --dry-run)
            dry_run=1
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        -*)
            printf 'install.sh: unknown option: %s\n' "$arg" >&2
            usage >&2
            exit 1
            ;;
        *)
            if [ -n "$src_arg" ]; then
                printf 'install.sh: unexpected extra argument: %s\n' "$arg" >&2
                usage >&2
                exit 1
            fi
            src_arg="$arg"
            ;;
    esac
done

# --- Source ---------------------------------------------------------------

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

if [ -n "$src_arg" ]; then
    src="$src_arg"
elif [ -n "${PLAYR_LUA_SRC:-}" ]; then
    src="$PLAYR_LUA_SRC"
else
    src="$script_dir/playr.lua"
fi

if [ ! -f "$src" ]; then
    printf 'install.sh: error: playr.lua not found: %s\n' "$src" >&2
    printf '%s\n' "Expected the single-file VLC extension there. Provide it:" >&2
    printf '%s\n' "  - as the first positional argument: install.sh /path/to/playr.lua" >&2
    printf '%s\n' "  - or via the PLAYR_LUA_SRC environment variable" >&2
    printf '%s\n' "  - or place playr.lua next to this script ($script_dir/playr.lua)" >&2
    exit 1
fi

# --- Destination ----------------------------------------------------------

if [ -n "${VLC_LUA_EXT_DIR:-}" ]; then
    dest="$VLC_LUA_EXT_DIR"
elif [ -n "${XDG_DATA_HOME:-}" ]; then
    dest="$XDG_DATA_HOME/vlc/lua/extensions"
else
    case "$(uname -s)" in
        Linux)
            if [ -z "${HOME:-}" ]; then
                printf '%s\n' 'install.sh: error: HOME is not set; cannot resolve the VLC extensions directory.' >&2
                printf '%s\n' 'install.sh: set VLC_LUA_EXT_DIR to the target directory and re-run.' >&2
                exit 1
            fi
            dest="$HOME/.local/share/vlc/lua/extensions"
            ;;
        Darwin)
            if [ -z "${HOME:-}" ]; then
                printf '%s\n' 'install.sh: error: HOME is not set; cannot resolve the VLC extensions directory.' >&2
                printf '%s\n' 'install.sh: set VLC_LUA_EXT_DIR to the target directory and re-run.' >&2
                exit 1
            fi
            dest="$HOME/Library/Preferences/vlc/lua/extensions"
            ;;
        *)
            printf 'install.sh: error: unsupported OS: %s\n' "$(uname -s)" >&2
            printf '%s\n' 'install.sh: set VLC_LUA_EXT_DIR to your VLC Lua extensions directory and re-run, e.g.:' >&2
            printf '%s\n' '  VLC_LUA_EXT_DIR=/path/to/vlc/lua/extensions ./install.sh' >&2
            exit 1
            ;;
    esac
fi

# Strip a single trailing slash for tidy display (doubled slashes would
# be harmless in the actual commands, but keep the printed path clean).
case "$dest" in
    */) dest=${dest%/} ;;
esac

target="$dest/playr.lua"

# --- Install (or show the plan) -------------------------------------------

if [ "$dry_run" -eq 1 ]; then
    printf '%s\n' 'Dry run: would run the following commands (changing nothing):'
    printf '  mkdir -p %s\n' "$dest"
    printf '  cp %s %s\n' "$src" "$target"
    printf '  chmod 644 %s\n' "$target"
    printf 'Source:      %s\n' "$src"
    printf 'Destination: %s\n' "$target"
    exit 0
fi

mkdir -p "$dest"
cp "$src" "$target"
chmod 644 "$target"

printf 'Installed: %s\n' "$target"
printf '%s\n' 'Restart VLC, then enable the extension from the View menu.'
