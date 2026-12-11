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
- Pagination at 1,200/10,000/50,000 with deduplication. Prepend anchoring is
  measured at 0.0px drift at 1,200, 10,000 and 50,000, including a 50,000
  variable-height run; mounted rows stay bounded by the 50-row page.
- Attachment composer: native picker, five-file limit, chips, remove, explicit
  upload-disabled error.
- Package 177 MB, release host, atomic staging, BUILD_INFO, clean-directory
  launch/restart without orphan host. PSS: app ~164 MB, host ~4.6 MB.
- Tests: 10 host + 4 process, frontend bridge/timeline/sidebar/compile, 0 type errors.

### Tracked noncritical / environment-limited

- Seam-row height changes can still move rows below the anchored message.
- Mounted rows grow with each loaded page; there is no windowed virtual list.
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
- Tests: `cargo test -p oxicord-server` (2 library + 11 HTTP + PG-gated),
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

## Stage C: private messaging (classical MLS baseline)

**Verdict: PASS for the local classical-MLS integration.** This is not a
production security claim and not the final release suite.

### Verified

- `crates/oxicord-mls` wraps OpenMLS 0.8.3 with the
  `MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519` suite and a passphrase-derived,
  ChaCha20-Poly1305-sealed vault (Argon2id key derivation). Tests cover
  two/three-member encryption, epoch gating, member removal, exact-ciphertext
  replay rejection, channel-scoped groups and vault reopen.
- MLS groups are per channel (`oxicord-channel-<id>`), not guild-wide.
- Encrypted channels require explicit channel membership. Non-members cannot
  see the channel in bootstrap, read/write messages, or fetch channel devices.
- Devices register independently, publish an Ed25519 signing key, and a new
  device is held pending until an already-authorized device approves it with a
  signature over `approve-device:<device>:<code>`. Self-approval and
  cross-account approval are rejected. The first device of an account is
  auto-approved by the account bearer.
- KeyPackages are reserved atomically per channel. A second channel receives a
  conflict until the device rotates its package; rotation clears the
  reservation.
- Raw plaintext never reaches server storage: payloads are MLS control or
  ciphertext. An unencrypted payload in an encrypted channel renders a rejection
  placeholder, never text. Unknown payload versions/suites are rejected.
- Decrypted history is cached only inside the vault, bound to the account via
  metadata, to the channel, and to the SHA-256 of the authenticated ciphertext.
- The MLS vault is versioned (version 1), atomically replaced (temp + fsync +
  rename), and refuses unknown versions, corrupt state, wrong passphrase or a
  vault belonging to another account.
- Outgoing ciphertext is persisted in the MLS vault before POST and removed only
  after acknowledgement; the same nonce is retried after a crash. (A send is
  still refused when the current authorized-device list cannot be fetched,
  because sending without a freshness check could target a revoked device.)
- `crates/oxicord-e2e/tests/stage_c.rs` drives two real native hosts through the
  real Axum server with signed device approval, concurrent first send, group
  delivery, downgrade rejection, replay, offline delivery, server restart,
  device revocation causing MLS removal, corrupted vault and interrupted temp
  write. It passes on both the durable file store and PostgreSQL.
- Server storage, server logs and host logs are inspected for synthetic
  plaintext and the vault passphrase. This is a leak check, not a proof.
- Commands:
  `cargo test -p oxicord-mls`,
  `cargo test -p oxicord-server --test http`,
  `cargo test -p oxicord-e2e --test stage_c`,
  with `OXICORD_TEST_DATABASE_URL` for PostgreSQL, or
  `scripts/test-stage-c.sh`.

### Limits / carried debt

- The suite is classical (X25519 + Ed25519). It does not satisfy the mandatory
  post-quantum first-release gate.
- Device approval is Ed25519, not ML-DSA. TLS deployment, signed updates and
  independent security review are outstanding.
- OpenMLS 0.8.3 is the stable version aligned with the existing `davey` voice
  dependency; it exposes one draft PQ suite only after upgrading.
- Only one KeyPackage is held per device at a time; rotation is verified, but a
  multi-package pool would reduce retry latency.
- The outbox does not let a client send while it cannot verify current channel
  membership.
- No formal verification, audit, metadata-protection proof or production
  deployment approval exists.

## Stage C2: post-quantum migration (mandatory before first public release)

**Status: IN PROGRESS / release gate.** `pq-research/` is an isolated Cargo
workspace using OpenMLS 0.10.0-rc.2 and `openmls_rust_crypto` 0.7.0-rc.2 with
the draft PQ ciphersuite feature. It is separate because `davey` 0.2.0 pins
OpenMLS 0.8.1 / rust_crypto 0.5.1 / HPKE 0.6, while OpenMLS 0.10 uses a newer
libcrux/hax-lib graph that Cargo cannot resolve in one lockfile.

Target evaluation suites:
- ML-KEM-1024 + ML-DSA-87 + AES-256-GCM.
- ML-KEM-768 + ML-DSA-65 + AES-256-GCM.
- Reviewed standardized hybrid KEM with post-quantum signatures.

OpenMLS 0.10-rc.2 as inspected exposes
`MLS_128_MLKEM768X25519_AES256GCM_SHA384_Ed25519` (hybrid KEM, classical
Ed25519 authentication). That is useful for KEM migration research but **does
not meet** the full PQ authentication target. No ML-DSA-authenticated MLS suite
is available in that release, so it must not be advertised as complete PQ MLS.

Gates before Stage C2 can pass:
1. A supported OpenMLS/provider release with an ML-DSA (or reviewed PQ
   signature) suite, or an audited provider path with key-establishment and
   authentication both post-quantum.
2. Resolve `davey`/HPKE/hax-lib by a supported upgrade or isolate voice into a
   separately built component; never patch crypto primitives ad hoc.
3. Versioned suite negotiation with authenticated downgrade rejection and no
   classical fallback.
4. Fresh identities/groups where migration requires; migration must not claim
   retroactive protection of captured classical ciphertext.
5. PQ multi-client tests on file storage and PostgreSQL, plus benchmarks for
   key generation, signatures, commits, latency, payload size, CPU and RAM.
6. Independent cryptographic review and production TLS/update-signing design.

## Later stages

Stage D and beyond remain gated on the security-critical local work and the PQ
release gate. Discord compatibility stays cryptographically isolated and never
inherits Oxicord E2EE claims.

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
