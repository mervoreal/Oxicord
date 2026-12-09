# Native Svelte migration status

The target is gpuix-svelte, a Svelte custom renderer for GPUI, not a webview.
The existing Rust GPUI client remains in place while the native frontend is
developed and validated. Nothing has reached feature parity yet.

## Current components

- `crates/oxicord`: existing desktop client using the shared executor.
- `crates/oxicord-session-executor`: the existing network executor, voice
  coordinator and credential handling, extracted without changing their
  behavior. The native fixture bridge does not yet invoke it. Session
  isolation and cancellation still need work before native live access.
- `crates/oxicord-ui`: existing GPUI interface and substantial session logic.
- `crates/oxicord-client-core`: shared command and event channels, local
  settings, account and server-management state, and pure gateway login
  lifecycle routing. The GPUI UI re-exports shared types for compatibility;
  the core has no GPUI dependency. The channel types are Rust-only and are not
  yet a serialized native IPC protocol.
- `crates/oxicord-engine`: experimental UI-independent session and projection.
  Its live login and write paths are disabled after identity and concurrency
  issues were identified. Do not use it with real credentials.
- `crates/oxicord-native-bridge`: offline JSON Lines fixture bridge. It uses
  the existing Rust store and engine's pure projection; it does not construct
  the experimental live engine or connect to Discord.
- `crates/oxicord-session-executor`: the existing network executor, voice
  coordinator and credential handling. A login generation stops an older
  login or logout from saving credentials or publishing events after a newer
  session starts.
- `crates/oxicord-native-host`: JSON Lines adapter around the executor. It owns
  the store and projects the same snapshot as the native UI. Live sign-in is
  refused unless the process starts with `--live`.
- `frontend-native`: gpuix-svelte proof of concept under active development.
- `frontend`: earlier DOM/Tauri experiment, retained during evaluation; it is
  not the target architecture and is not a validated client.

## Upstream compatibility

The published `gpuix-svelte` 0.6.0 package differs from current upstream main:
it bundles Svelte 5.57.2 and uses the `custom-renderer` export condition.
Upstream main describes an unreleased 0.7 transition to Svelte 5.59.1 or later
and the `svelte-custom-renderer` condition. Validate the installed package,
not just the latest documentation.

The upstream package specifies Node 24 or later or Bun 1.4 or later. Native
rendering has a limited set of elements and CSS properties and does not
provide a browser DOM. Published Linux binaries need XCB, xkbcommon and Vulkan.
The Linux prebuilt package does not provide the headless test renderer.

## Verification so far

- `cargo test -p oxicord-native-bridge --offline`: 21 tests passed on this
  machine on 2026-12-09.
- `cargo test -p oxicord-engine --offline`: 19 tests passed after disabling
  the experimental live paths.
- Account and admin state extraction: 6 core tests and 173 GPUI UI tests
  passed offline. The three original admin tests now run in the core crate.
- Command boundary extraction: 17 core tests and 164 GPUI UI tests passed
  offline; nine existing settings and key tests moved to the core crate.
- Gateway lifecycle routing extraction: 20 core tests and 10 existing binary
  bridge tests passed offline. Network and credential handling remain in the
  existing binary, and native live login remains disabled.
- Bridge behavior is fixture-only: snapshot, server selection, channel
  selection and shutdown. It is not a live session, message sender or
  production IPC protocol.
- The native frontend communicates with the offline Rust fixture sidecar.
  Bun integration and renderer compilation checks pass; Linux headless
  rendering is not available in the published native package.
- The Wayland native-window automation passed against a Rust fixture with
  messages on two local dates, checking both day separators and navigation.
- The native host passes five lifecycle tests (login refusal, READY,
  selection/history, logout isolation and reconnect) plus a process protocol
  test. The Svelte transport test covers unsolicited snapshot pushes and
  revision ordering. The host has not been run against a live account.
- No startup, memory, GPU or frame-time targets have been measured.

## Next steps

1. Add the native sign-in surface and exercise the executor-backed host in
   an authorized test environment.
2. Maintain the pinned renderer, native dependencies and Bun lockfile;
   validate packaging and runtime requirements.
3. Finish cancellation and stale-event coverage for background API tasks
   before enabling any real account or write operation.
4. Audit and migrate existing feature areas incrementally, retaining the
   original client until functional parity is established.
5. Measure performance on the target hardware under documented, repeatable
   conditions before claiming improvements.

The existing roadmap and its restrictions on Discord writes and gateway
identity remain applicable. Never read credentials or test against Discord
without explicit authorization.
