# playr VLC extension (packaging)

This directory ships the installer for a future **in-VLC search
extension** for playr: a single-file VLC Lua extension, `playr.lua`,
that would add search inside VLC itself, in VLC's own View menu and
dialog widgets, instead of in a separate companion window. See
[`docs/vlc-lua-plan.md`](../../docs/vlc-lua-plan.md) for the plan and
rationale.

The shipped extension is a single self-contained file: it embeds its
JSON decoder inline. There is no separate `json.lua` to install
alongside it.

## Status

The extension itself is in spike/prototype phase and **does not work
today**. A parallel spike is prototyping `playr.lua` to answer the
open transport question (how the sandboxed extension Lua talks to
the `playr` binary — subprocess vs. a localhost HTTP mode); see the
plan document. This directory ships the installer ahead of the
extension so that, once a `playr.lua` exists, installing it is a
solved, tested step. Until then, `install.sh` will fail cleanly with
a "not found" error, by design.

## Requirements

- VLC 3.0.x (the extension targets the VLC 3.0 Lua API; VLC 4 may
  change that API).
- The `playr` binary reachable on `PATH`, or installed as a sibling
  of the extension, per the final extension's lookup.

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
own **View** menu; enable it there. (Exact menu label is whatever
the shipped extension declares — the spike has not finalised it.)

## Uninstall

Delete the installed file and restart VLC:

```bash
rm ~/.local/share/vlc/lua/extensions/playr.lua   # adjust per-OS path above
```

On Windows: delete `%APPDATA%\vlc\lua\extensions\playr.lua`.
