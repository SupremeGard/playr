# Local gpui-fast-linux patch

Source: crates.io `gpui-fast-linux 0.1.22` (Apache-2.0), copied unchanged
except for the upstream Wayland popup teardown fix.

Change: upstream commit `4fa7df6f51` (PR #307, "wayland: Avoid RefCell panic
when closing a window with an open popup"). `WaylandComposition::destroy`
destroys popups before window surfaces are released and before
`drop_window` borrows the Wayland client. `forget_input_surfaces` no longer
destroys popups while `drop_window` holds the client borrow, and the popup
host cleanup is keyed by the window surface id.

Files changed against the 0.1.22 crate:

- `src/fast/composition/wayland.rs`
- `src/fast/popup_host/wayland.rs`

The patch fixes the Wayland close path that panicked at
`src/fast/composition/wayland.rs:181` with `RefCell already borrowed` when a
window closed while a beyond-window popup was open.
