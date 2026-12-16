# Packaging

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
