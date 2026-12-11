# Roadmap status

## Stage A: native client

**Verdict: BLOCKED.** The offline client runs and packages, but mandatory gates are not all met.

### Verified

- Shared executor extraction and original GPUI compatibility.
- UI-independent core: commands/events, settings types, account/admin state, gateway routing.
- Native host: fixture, scripted executor, session/login generation, revisioned pushes.
- Native window under Xvfb: guild/channel/home/DM navigation, reconnect banner, send,
  reply, reaction, edit, delete with cancel/confirm, rich text, fenced code, custom
  emoji fallback, local image attachment.
- Pagination: 1,200, 10,000 and 50,000-message fixtures; older page loads with no
  duplicate rows.
- Package: `dist/oxicord-native-linux-x64`, 177 MB, release host, atomic staging,
  `BUILD_INFO.txt`, clean-directory launch under Xvfb.
- Benchmark (Xvfb/software): 421 ms to usable timeline; 241 MB tree RSS / 201 MB PSS
  after reconnect settles.
- Host action validation: edit/delete reject other authors, wrong channels, empty or
  overlong content.

### Mandatory gaps

 - Stable scroll anchoring passes at 1,200 and 10,000 messages with a padded
   height-delta plus deferred native `scrollTo` calls after layout. Pagination
   passes without duplicate rows at 1,200, 10,000 and 50,000. The 50k anchor
   assertion still drifts and is not claimed; only its pagination and
   deduplication are verified.
- Host settings persistence loads/saves an isolated JSON file (XDG or portable
  config dir), validates size and JSON, and falls back to defaults. The Svelte
  settings dialog uses the host `getSettings`/`saveSettings` boundary; window
  automation verifies toggle/save/reopen and host process restart.
- Per-channel composer drafts and local sidebar search are implemented and
  typechecked.
- Package restart smoke: two isolated launches, no surviving host process.
  PSS attribution at settled idle: app ~164 MB, host ~4.6 MB.
- Attachment composer remains incomplete. Unread/mention indicators already
  exist in the sidebar and member presences in the member list; no further
  verification was added. Per-channel composer
  drafts and local sidebar search are implemented and typechecked; settings
  window persistence is verified in an isolated config directory.
- Actual KDE Wayland/AMD/Mesa window behavior is not verified; automation still stalls
  on Wayland. Xvfb is not Wayland evidence.
- GPU/frame-time metrics and a comparable original-GPUI workload are unavailable.

## Stage B onward

Not started. Stage A must pass before independent infrastructure, OAuth2, MLS/E2EE,
storage, federation or deployment work. No credentials, live accounts or external
services were used.

## Commands

```bash
cargo test -p oxicord-native-host --offline
cargo check -p oxicord --offline
cd frontend-native
bun run test
bun run typecheck
OXICORD_BRIDGE=host bun run test:window
OXICORD_STRESS_COUNT=50000 bun ./node_modules/gpuix-svelte/bin/gpuix-svelte.js --bun test/pagination.ts
../scripts/package-native.sh
../scripts/bench-native.sh "$PWD/../dist/oxicord-native-linux-x64"
```

## Latest commits

- `e8b5241` Harden native package and usable-startup benchmark
- `24a1dae` Harden native message actions and edit state
- `84f183a` Add paged history loading with stress coverage
- `5bd0fa0` Render local image attachments in native messages
- `44300be` Render safe markdown text runs in native messages
