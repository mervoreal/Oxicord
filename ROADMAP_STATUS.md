# Roadmap status

## Stage A: native client

**Verdict: PASS (offline local client).** Core functionality is stable and packaged.

### Verified

- Shared executor/core extraction, login-generation guards, original GPUI check.
- Native window under Xvfb: navigation, reconnect, send, reply, reaction, edit,
  delete with cancel/confirm, settings, Markdown/code, local image attachment.
- Settings dialog over host get/save with XDG/portable config dir, atomic writes,
  validation, restart persistence and isolated test config.
- Per-channel drafts and local sidebar search.
- Pagination at 1,200/10,000/50,000 with deduplication; prepend anchoring
  verified at 1,200 and 10,000. 50k anchor is tracked NONCRITICAL.
- Attachment composer: native picker, five-file limit, chips, remove, explicit
  upload-disabled error.
- Package 177 MB, release host, atomic staging, BUILD_INFO, clean-directory
  launch/restart without orphan host. PSS: app ~164 MB, host ~4.6 MB.
- Tests: 10 host + 4 process, frontend bridge/timeline/sidebar/compile, 0 type errors.

### Tracked noncritical / environment-limited

- 50k prepend anchoring under variable-height/incoming stress.
- Variable-height virtualization; mounted-row bounds.
- Real KDE Wayland/AMD verification (Wayland automation still stalls).
- GPU/frame metrics and equivalent GPUI comparison.
- Unread/search/presence beyond existing fixture behavior.

## Stage B: local infrastructure

**IN PROGRESS.** `crates/oxicord-server` now has an Axum/Tokio health,
account and channel-message API, WebSocket broadcast and the initial PostgreSQL
migration (`migrations/0001_init.sql`). Two server tests pass. PostgreSQL
integration, durable delivery, invites/roles/quotas, OAuth2 mocks and multi-client
replication are not implemented yet. No external service or credential was used.

## Stages C-F

Not started; they require the Stage B gate.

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
