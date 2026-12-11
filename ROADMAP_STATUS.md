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

**Verdict: PASS (offline local server).**

### Verified

- `crates/oxicord-server`: Axum/Tokio API with registration/login, hashed
  Argon2 passwords, hashed bearer sessions, guilds, channels, owner/admin/member
  roles, invite codes with use/expiry limits, read-only channels and explicit
  authorization checks.
- Message storage is opaque base64 bytes in PostgreSQL `BYTEA` or the fsynced
  JSONL file store. The server never parses payloads.
- Durable delivery: monotonic message ids, newest-first history pages, `after`
  sync pages, per-(channel,author,nonce) deduplication, WebSocket broadcast.
- PostgreSQL 16 integration verified against a disposable local container:
  migrations, register, messages and persistence across a server restart.
- Two independent `oxicord-native-host` processes talk through the real server:
  live delivery both ways, 60-message pagination with no duplicates, read-only
  refusal surfaced in the host, message deduplication, server restart while
  connected followed by reconnect sync, and full history after restarting all
  clients and the server.
- The same end-to-end flow passes on PostgreSQL.
- The real native window runs against the local server: reads history, sends
  from the composer, receives a live message from a second client, and reloads
  both messages after closing and relaunching the window.
- Tests: `cargo test -p oxicord-server` (10 unit + 5 HTTP + PG-gated),
  `cargo test -p oxicord-e2e --test stage_b` (file + PG-gated), host 10 + 4,
  `bun run test:local-window` under Xvfb.
- Commands: `scripts/test-stage-b.sh`, `bun run test:local-window`.

### Limits / next Stage B work

- OAuth2/passkey provider mocks, quotas, edit/delete/reaction operations and
  multi-device token management are not implemented yet.
- The local adapter supports text send, history, live delivery and reconnect
  sync; other Discord-shaped actions report that they are unavailable.
- Payload format is application-defined text today but already opaque to the
  server, so Stage C can replace it without a storage migration.

## Stages C-F

Not started; they require the Stage B gate. Stage B server work may continue in
parallel with native UI wiring.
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
