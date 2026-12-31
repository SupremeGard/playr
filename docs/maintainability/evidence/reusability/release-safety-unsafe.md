# Release safety: undocumented unsafe blocks

Evidence for the release-safety item in `temp/files/VISTORA_full_fix_plan.md` at HEAD `3233b89`. No commit or push was performed.

## Files changed

| File | Lines | Change |
| --- | --- | --- |
| `Cargo.toml` | 65 | Added `undocumented_unsafe_blocks = "warn"` to `[workspace.lints.clippy]`; CI's `-D warnings` makes it an error. |
| `crates/vistora/src/lib.rs` | 266-268 | Added `// SAFETY:` comment for `std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1")`. |
| `crates/vistora/src/services/system/playback_awake.rs` | 255-258 | Added `// SAFETY:` comment for `CFStringCreateWithCString`. |
| `crates/vistora/src/services/system/playback_awake.rs` | 263-273 | Added `// SAFETY:` comment for `IOPMAssertionCreateWithName`. |
| `crates/vistora/src/services/system/playback_awake.rs` | 274-276 | Added `// SAFETY:` comment for `CFRelease`. |
| `crates/vistora/src/services/system/playback_awake.rs` | 282-286 | Added `// SAFETY:` comment for `IOPMAssertionRelease`. |
| `crates/vistora/src/services/system/playback_awake.rs` | 331-333 | Added `// SAFETY:` comment for `SetThreadExecutionState`. |
| `crates/playr/src/main.rs` | 38-42 | Completed the existing `SIGPIPE`/`SIG_DFL` safety comment and placed it directly before the block. |
| `crates/playr/src/tvmaze/tests/cache.rs` | 46-52 | Completed the `EnvGuard::set` safety comment. |
| `crates/playr/src/tvmaze/tests/cache.rs` | 68-77 | Completed the `restore_env` safety comment, put both `env` mutations under one documented `unsafe` block so the comment covers them. |
| `crates/playr/src/tools/tests_archive.rs` | 369-371, 393-395 | Completed the truncated `SPEC_ENV_LOCK` safety comments. |
| `crates/playr/src/tools/tests_spec.rs` | 313-315 | Completed the truncated `SPEC_ENV_LOCK` safety comment. |

No blanket `#[allow]` or new suppression attributes were added.

## Why each new or repaired SAFETY comment holds

- **`crates/vistora/src/lib.rs:266-268`**: `run()` is called once from `main()` (`crates/vistora/src/main.rs:4`), on the main thread, before `launch_application()` and before GPUI's `.run()` or window creation start any runtime or worker threads. `init_logging()` and `ensure_tls_provider()` do not spawn threads, so no other thread reads or writes the process environment at this point. Precondition for future edits: this call must stay on the main-thread startup path before any thread exists. The write is also skipped when the variable is already set.
- **`crates/vistora/src/services/system/playback_awake.rs:255-258`**: `text` is a live `CString` (NUL-terminated UTF-8 created from `&str`) for the whole call; passing a null allocator selects CoreFoundation's default allocator, and the returned `CFStringRef` is null-checked before use. `UTF8_ENCODING` (`0x0800_0100`) describes the UTF-8 bytes of the `CString`.
- **`playback_awake.rs:263-273`**: `name` is the non-null `CFStringRef` returned by `CFStringCreateWithCString` and is not released until after this call; `assertion_id` is a live mutable local used as the documented out-pointer; `kIOPMAssertionTypeNoDisplaySleep` is an IOKit framework static `CFStringRef`; `ASSERTION_LEVEL_ON` is the documented assertion level. The result is checked with `status == 0` before the id is returned; no pointer escapes.
- **`playback_awake.rs:274-276`**: `name` is an owned +1 CFString from the Create-rule call above and is released exactly once here, with no use after release.
- **`playback_awake.rs:282-286`**: `cookie` is only returned as `Some` when `IOPMAssertionCreateWithName` succeeded (`status == 0`). `PlaybackAwakeController` stores it in `Option<u32>`, and `release_cookie` uses `take()`, so the controller passes each cookie to `IOPMAssertionRelease` at most once, including on `Drop`.
- **`playback_awake.rs:331-333`**: `set_awake` receives only combinations of the documented `ES_CONTINUOUS`, `ES_DISPLAY_REQUIRED` and `ES_SYSTEM_REQUIRED` constants. `SetThreadExecutionState` takes no pointers and only changes the calling thread's execution state; the boolean result is derived from its non-zero return.
- **`crates/playr/src/main.rs:38-42`**: `SIG_DFL` is a constant signal disposition value, not a handler function pointer; `libc::signal` receives a valid disposition. It runs at the start of `main()` before other threads exist. Setting `SIGPIPE` to the default restores conventional Unix pipe behaviour.
- **`crates/playr/src/tvmaze/tests/cache.rs:46-52`**: `lock` is acquired and moved into `guard` before either `env::set_var` call; `guard` holds `ENV_LOCK` for the full mutation window, so these writes are serialized with other tests that take `ENV_LOCK`.
- **`crates/playr/src/tvmaze/tests/cache.rs:68-77`**: `restore_env` is called only from `EnvGuard::drop`; `_lock` is still live during `Drop::drop` (fields drop after the body), so `ENV_LOCK` remains held for the restore write and both branches are covered by one `unsafe` block and one `SAFETY` comment.
- **`crates/playr/src/tools/tests_archive.rs:369-371, 393-395` and `crates/playr/src/tools/tests_spec.rs:313-315`**: `_env = lock_spec_env()` holds `SPEC_ENV_LOCK` for the whole test, serializing the tool-spec environment mutations in the test module. The comments were completed to say exactly that; there was no behavior change.

## Remaining unsafe blocks inspected

All other `unsafe` blocks in workspace production code already carried `// SAFETY:` comments; surrounding code was checked and the comments match the lifetimes/preconditions used:

- `crates/playr/src/player/capture/path.rs:172` (`libc::geteuid` takes no arguments and dereferences no pointers).
- `crates/vistora/src/player_backend/native/ffi.rs` (libmpv handle, event, node, and render-context FFI: handle validity, C-string/pointer lifetimes, callback ownership).
- `crates/vistora/src/player_backend/native/egl_video.rs` (EGL/libwayland-egl loading and calls; loaded libraries stay resident, display/context/surface lifetimes).
- `crates/vistora/src/player_backend/native/library.rs` (trusted libmpv path loading and typed symbol lookup).
- `crates/vistora/src/player_backend/native/render.rs` (callers keep the mpv handle alive and EGL context current for render-context creation).
- `crates/vistora/src/player_backend/native/wayland_video.rs` (GPUI-owned Wayland display/surface raw handles and `ManuallyDrop` connection ownership).

Test-only `unsafe` blocks in `crates/playr/src/download/tests.rs`, `crates/vistora/src/app_downloads/tests/h5.rs`, `crates/vistora/tests/common/mod.rs`, and `crates/vistora/tests/vistora_e2e/harness/common.rs` also already had safety comments.

Not compiled on this Linux host: the `cfg(target_os = "macos")` and `cfg(target_os = "windows")` modules in `playback_awake.rs`; their comments were placed directly before each block and the file passes `cargo fmt --all -- --check`.

## Commands and results

All commands ran from `/home/playground/Projects/playr` on 2026-12-31.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy -p playr --all-targets --locked -- -D warnings` | exit 0 |
| `cargo clippy -p playr --no-default-features --lib --locked -- -D warnings` | exit 0 |
| `cargo clippy -p playr --all-targets --locked --features frontend-api -- -D warnings` | exit 0 |
| `cargo clippy -p playr --no-default-features --features frontend-api --all-targets --locked -- -D warnings` | exit 0 |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | exit 0 |
| `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | exit 0 |
| `cargo clippy -p vistora --features native-player --all-targets --locked -- -D warnings` | exit 0 |
| `cargo clippy -p vistora --features native-player,vistora-tests --all-targets --locked -- -D warnings` | exit 0 |
| `cargo test -p vistora --features vistora-tests --lib --no-run --locked` | exit 0 (unit-test executable built; no tests run) |
| `cargo test -p playr --lib --locked` | exit 0; `test result: ok. 708 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 59.77s` |
| `git diff --check` | exit 0 |

## Blocked on owner decisions

- **Release panic profile**: `[profile.release] panic = "abort"` in `Cargo.toml` was not changed. Owner must decide whether the VISTORA package builds with unwind or whether panic recovery is documented as debug/test-only. If unwind is chosen, shutdown, worker cleanup, and binary size need testing.
- **`SECURITY.md`**: not created. Owner must supply the reporting contact and channel; no contact was invented.
- **Signing, notarisation, and checksums**: not changed. Owner decision remains open.
