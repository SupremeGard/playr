# Local zed-xim patch

Source: crates.io `zed-xim 0.4.0-zed` (MIT), copied unchanged except for
`src/x11rb.rs` (the patch and its unit test) and trivial warning fixes in
`src/client.rs` required by the workspace's `CARGO_BUILD_WARNINGS=deny`.

Change: `deserialize_event_impl` masks the XCB `send_event` bit (`& 0x7f`)
on `response_type`. Gpui-webview forwards X11 keys from the embedded page
to the GPUI host with `XSendEvent`, which sets that bit; without masking,
GPUI Fast's XIM `XimHandler` ignores the returned `ForwardEvent` instead of
dispatching the key. The unit test covers synthetic KeyPress and KeyRelease
types.

Run the patch test from the repository root:

```bash
cargo test --manifest-path vendor/zed-xim/Cargo.toml --features x11rb-client
```
