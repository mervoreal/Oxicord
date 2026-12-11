# Overnight runbook and checkpoint

The requested `OXICORD_OVERNIGHT.md` was absent from the checkout at the start
of the unattended session. This file records the operating limits used instead:
offline fixtures only, live access disabled, no credentials or real account
actions, no destructive Git operations.

## Branch

- Branch: `svelte-port`, tracking `mervoreal/svelte-port`.
- Base: `62e5e0a Connect native host to shared executor`.
- Original GPUI client remains intact and builds separately.

## Current slice

- `crates/oxicord-session-executor`: shared networking, credentials, voice.
  Login is generation-gated so a superseded login cannot save credentials or
  publish events.
- `crates/oxicord-native-host`: JSONL host over the executor and store. Live
  login is refused without `--live`; `--fixture` serves deterministic data.
- `frontend-native`: gpuix-svelte views over the JSONL host. Fixture host mode
  is selected with `OXICORD_BRIDGE=host`; otherwise the older fixture bridge
  runs.
- Native host forwards `sendMessage` to the executor when live. Fixture mode
  now creates a local echo, including replies, so the composer works offline.
- The Svelte composer supports reply targets; the host handles `replyTo`.
- Native-window automation passed for host fixture navigation and composer
  send before the latest reply-UI change. A later run timed out in the
  automation bounds query while the desktop was busy; the app itself launched.
  Treat the latest reply interaction as compile/typecheck verified but window
  verification pending.
- Fixture host supports local edit, delete and reaction commands with store
  updates and tests. Send, reply, reaction, edit and delete are window-verified.
- `oxicord-native-host --script <fixture>` runs a deterministic executor over
  the real `Command`/`Event` values. A process test verifies login, READY,
  auto-selection, history and a scripted send response.
- The Svelte UI in `OXICORD_NATIVE_SCRIPT` mode passed the isolated Xvfb
  window check through that transport: guild/channel/home/DM navigation,
  incoming fixture message, reconnect banner appearance/clear, send, reply,
  reaction, edit, delete with cancel/confirm, safe rich text, fenced code and
  a local image attachment.
- Native-window automation runs on an isolated Xvfb display (`Xvfb :99`).
  The host fixture window passed guild/channel/home/DM navigation, send,
  reply and reaction. Edit/delete actions are backend-tested but not yet
  exercised in the window.

## Verification commands

```bash
cargo test -p oxicord-session-executor -p oxicord-native-host --offline
cargo check -p oxicord --offline
cd frontend-native
PATH="$HOME/.bun/bin:$PATH" bun run test
PATH="$HOME/.bun/bin:$PATH" bun run typecheck
PATH="$HOME/.bun/bin:$PATH" OXICORD_BRIDGE=host bun run test:window
```

## Known limits

- No live Discord session was authorized or attempted.
- Linux headless rendering is unavailable in the published gpuix-svelte addon;
  native-window automation is used instead.
- Pagination: scripted host pages 50 older messages at a time; native window
  checks passed at 1,200, 10,000 and 50,000 fixture messages, with no duplicate
  rows after prepending. Stable scroll anchoring is not yet automated.
- Package: `dist/oxicord-native-linux-x64` (177 MB) contains the Bun app, a
  23 MB release host, the fixture, `run-oxcord.sh` and `BUILD_INFO.txt`.
  A clean-directory launch mounted under Xvfb. Bench: 421 ms to usable first
  timeline, 241 MB tree RSS / 201 MB PSS after reconnect settles. Wayland
  production and frame/GPU metrics are not measured.
- Packaging for the Bun frontend plus Rust host is not implemented.
