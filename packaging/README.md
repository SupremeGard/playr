# playr-gui packaging

`playr-gui` is the graphical front-end for `playr` (Shape B): it searches
from a window and delegates playback to the `playr` binary, which plays
through VLC. These files install it per-user: a desktop entry and an icon
so it appears in your application launcher.

Requires a Wayland or X11 graphical session.

## Build

From the repository root:

```bash
cargo build --release --features gui
```

or install both binaries at once:

```bash
cargo install --path . --features gui
```

## Install (per-user)

Copy the binaries to `~/.local/bin`. Copy `playr` alongside `playr-gui`:
`playr-gui` looks for a sibling `playr` next to itself first, and only
falls back to `playr` on `PATH` if there is none. Make sure `~/.local/bin`
is on your `PATH` (or use the `cargo install` route above, which puts the
binaries in `~/.cargo/bin` instead).

```bash
mkdir -p ~/.local/bin ~/.local/share/applications \
         ~/.local/share/icons/hicolor/scalable/apps

cp target/release/playr-gui target/release/playr ~/.local/bin/
cp packaging/playr-gui.desktop ~/.local/share/applications/
cp packaging/playr.svg ~/.local/share/icons/hicolor/scalable/apps/playr.svg
```

If you built with `cargo install --path . --features gui`, the binaries
are already in `~/.cargo/bin`; copy (or link) them into `~/.local/bin`
together if you want the sibling layout there, then copy the desktop
entry and icon as above.

Refresh the desktop-entry and icon caches (each is optional — harmless
if the tool is not installed; the entry and icon normally appear on the
next login / launcher refresh anyway):

```bash
command -v update-desktop-database >/dev/null && \
  update-desktop-database ~/.local/share/applications || true
command -v gtk-update-icon-cache >/dev/null && \
  gtk-update-icon-cache -f -t ~/.local/share/icons/hicolor || true
```

Then launch **playr** from your application launcher, or run
`playr-gui` from a terminal.

For a system-wide install, mirror these locations under `/usr/share`
(`/usr/share/applications/`, `/usr/share/icons/hicolor/scalable/apps/`,
and the binaries in `/usr/local/bin/` or `/usr/bin/`) instead of
`~/.local`.

## VISTORA (GPUI desktop app)

`VISTORA` is the GPUI desktop front-end (`src/bin/vistora.rs`) built on
the same `playr` engine: discover and play through VLC or mpv, with
VPN-gated torrent playback unchanged.

Requires Rust 1.100+ and the GPUI platform dependencies for your OS;
see <https://gpui-kit.com/docs/installation.md>. From the repository
root:

```bash
cargo build --release --features vistora
```

This produces a single binary named `vistora`
(`target/release/vistora`, or `target/release/vistora.exe` on Windows).

Linux install (per-user); the desktop entry reuses the existing
`playr` icon (`packaging/playr.svg`):

```bash
mkdir -p ~/.local/bin ~/.local/share/applications \
         ~/.local/share/icons/hicolor/scalable/apps

cp target/release/vistora ~/.local/bin/
cp packaging/vistora.desktop ~/.local/share/applications/
cp packaging/playr.svg ~/.local/share/icons/hicolor/scalable/apps/playr.svg
```

A TMDB API key is optional: set it in VISTORA's Settings (stored in
`vistora-settings.json`; the `TMDB_API_KEY` / `PLAYR_TMDB_API_KEY`
environment variables also work, with the Settings value winning). It
enables TMDB trending, popular, search, and details metadata; without a
key those sections are simply absent and the app otherwise works as
normal. Local sidecar artwork (`poster.jpg`/`cover.jpg` next to a movie
file, or a `.nfo` poster) always takes precedence, Jellyfin-style.

Settings and history live next to each other under the state home
(`$XDG_STATE_HOME`, or `~/.local/state` when unset):

- Settings: `<state-home>/playr/vistora-settings.json`
  (VISTORA-only; never read by the CLI)
- Watch history: `<state-home>/playr/history.json`
  (shared with the `playr` CLI)

On Windows and macOS there is no desktop entry to install: run the
`vistora` binary directly.
