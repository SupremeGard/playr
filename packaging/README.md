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
