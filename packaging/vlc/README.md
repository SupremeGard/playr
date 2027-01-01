# playr VLC extension (packaging)

This directory ships `playr.lua`, a complete single-file VLC 3.0 Lua
extension that adds search inside VLC itself, in VLC's own View menu
and dialog widgets. It is an optional in-VLC search extension for
playr. See the main [README](../../docs/REFERENCE.md#cli-reference) for
`playr --serve`, `playr find ... --serve-find`, and installation notes.

The shipped extension is a single self-contained file: it embeds its
JSON decoder inline. There is no separate `json.lua` to install
alongside it.

## Status

Working. From VLC's View menu (**playr search**), the extension
opens a dialog with a query field plus quality/season/episode
fields, a results list, and Play, Next episode, and Continue
buttons, and a history panel (Refresh / Play history). Playback
stays in the same VLC window via `playlist.add`: archive/direct
results are resolved with `find --pick N --print-url`, while
magnet/page results are handed to `playr --serve` /
`playr find … --serve-find --pick N` (URL on line 1, `PID <n>` on
line 2) so the embedded torrent engine serves them over localhost.

Every backend call shells out to the `playr` binary via
`io.popen` (`find --list --json` for search, `history --json` for
the history panel). Searches block the VLC UI thread while they
run, which is the accepted v1 behaviour. `install.sh` installs the
shipped `playr.lua` next to it; it fails with a "not found" error
only if that file is missing.

## Requirements

- VLC 3.0.x (the extension targets the VLC 3.0 Lua API; VLC 4 may
  change that API).
- The `playr` binary: `$PLAYR_BIN` when set, otherwise `playr` on
  `PATH` (the extension's resolver also supports an injected
  sibling directory, but the VLC runtime calls it without one).

## Install

With the installer (POSIX `sh`, per-user, never uses `sudo`, never
deletes anything):

```bash
cd packaging/vlc
./install.sh --dry-run   # preview the planned commands; changes nothing
./install.sh             # install ./playr.lua next to the script
```

Overrides:

- Source file: first positional argument, or the `PLAYR_LUA_SRC`
  environment variable (default: `./playr.lua` next to `install.sh`).
- Destination directory: the `VLC_LUA_EXT_DIR` environment variable.
  Otherwise the installer uses `$XDG_DATA_HOME/vlc/lua/extensions`
  when `XDG_DATA_HOME` is set, else `~/.local/share/vlc/lua/extensions`
  on Linux or `~/Library/Preferences/vlc/lua/extensions` on
  macOS/Darwin.

For example:

```bash
PLAYR_LUA_SRC=/path/to/playr.lua ./install.sh
VLC_LUA_EXT_DIR="$HOME/.local/share/vlc/lua/extensions" ./install.sh
```

### Manual install (fallback)

Copy `playr.lua` into VLC's Lua extensions directory for your OS:

| OS      | Directory                                             |
| ------- | ----------------------------------------------------- |
| Linux   | `${XDG_DATA_HOME:-~/.local/share}/vlc/lua/extensions/` |
| macOS   | `~/Library/Preferences/vlc/lua/extensions/`            |
| Windows | `%APPDATA%\vlc\lua\extensions\`                        |

```bash
# Linux / macOS example:
mkdir -p ~/.local/share/vlc/lua/extensions   # adjust per-OS path above
cp playr.lua ~/.local/share/vlc/lua/extensions/
```

## Enable

Restart VLC after installing. The extension then appears in VLC's
own **View** menu as **playr search** (the descriptor's
`shortdesc`); enable it there.

## Uninstall

Delete the installed file and restart VLC:

```bash
rm ~/.local/share/vlc/lua/extensions/playr.lua   # adjust per-OS path above
```

On Windows: delete `%APPDATA%\vlc\lua\extensions\playr.lua`.
