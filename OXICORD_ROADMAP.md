# Oxicord — Native Client First, Independent Network Later

**Status:** Implementation roadmap and agent runbook  
**Target branch:** `svelte-port` in `mervoreal/Oxicord`  
**Current authorization:** Offline development and local fixture testing only. No live sign-in, real account actions, credential inspection, remote deployment, or third-party API actions.  
**Primary objective:** Finish the existing native Svelte + Rust client before building Oxicord's independent communications infrastructure.

---

## 1. Product direction and non-negotiable sequencing

Oxicord is currently a native-client migration, not an independent messaging platform. The eventual product is a single native desktop application with two distinct communication domains:

- Ordinary Discord conversations through supported, authorized integrations, using the existing Discord networking implementation where appropriate.
- Native Oxicord conversations through independently operated infrastructure, with end-to-end encrypted direct messages, group messages, community channels, attachments and eventually media calls.

Users should be able to link a Discord identity and an independent Oxicord identity. Where permitted, the client can present a convenient switch between two separate conversations with the same person. Native Oxicord communities must remain usable without Discord. Ordinary Discord users do not automatically gain access to independent Oxicord communities.

The initial audience is the LWIQ friend group. Build a product they actually want to use, not a feature-count competitor to Discord. Preserve the existing native direction and work already completed.

### Development order

| Stage | Scope | Authorization |
|---|---|---|
| A | Stabilize and finish the native Svelte + Rust migration | **Current task** |
| B | Verify client readiness; review authorized integration options and any remaining client gaps | After A; explicit approval for live testing |
| C | Independent Oxicord messaging infrastructure and classical MLS E2EE | Local integration verified; see Stage C status |
| C2 | Post-quantum MLS migration and cryptographic agility | **Mandatory before first public release** |
| D | Integrate encrypted communities, media and hybrid experience | After C/C2 security gates |
| E | Voice, video, broader privacy hardening and private alpha | Future |
| F | Federation, platform expansion and public rollout | After C2, reviews and deployment approval |

### December 2026 post-quantum update (supersedes earlier sequencing)

Post-quantum security is now a **mandatory first-public-release requirement**,
not optional Stage F work. Stage C2 follows the classical Stage C integration
immediately. It must deliver:

- A complete MLS suite with post-quantum key establishment **and** post-quantum
  authentication. A hybrid KEM with Ed25519-only signatures is insufficient.
- Evaluation of ML-KEM-1024 + ML-DSA-87 + AES-256-GCM, ML-KEM-768 + ML-DSA-65 +
  AES-256-GCM, and reviewed standardized hybrids; benchmark before selection.
- A supported OpenMLS/RustCrypto/libcrux upgrade or a cleanly isolated provider.
  The current `davey` 0.2.0 dependency pins an older HPKE/libcrux/hax-lib graph
  that cannot coexist with OpenMLS 0.10 in one Cargo resolution.
- Versioned crypto state, suite identifiers, authenticated suite policy and
  downgrade prevention. No silent classical fallback.
- Fresh identities/groups where migration requires them; no claim that
  migration retroactively protects previously captured classical ciphertext.
- PQ multi-client tests against file storage and PostgreSQL, plus performance
  evaluation and independent security review before production claims.

`pq-research/` is an isolated workspace for version and suite evaluation. It is
not production code, and experimental draft support must never be advertised as
finalized production security.

**Hard boundary for the current agent run:** Do not build the independent backend, add MLS, provision R2, implement a remote media proxy, integrate real OAuth2, deploy to the VPS, or develop federation. Do not start these merely because some time remains. Finish the native client and return an evidence-based readiness report. If all current gates pass, stop at the client milestone and request a new task for the next stage.

Do not turn this roadmap into a speculative rewrite. A small, proven fix is better than a grand refactor. Where a future requirement would otherwise force immediate churn, document the seam or make a minimal, directly useful typed boundary. Do not introduce unused providers, empty services, mock cryptography, or pretend future features already exist.

---

## 2. Current baseline (reported, not independently audited)

The following comes from the owner's migration brief. Verify against the checked-out tree, current Git status and existing tests before relying on it. Do not assume the brief is still the exact HEAD.

### Technology and environment

- Native renderer: `gpuix-svelte` / GPUI, Bun, TypeScript, Svelte. No WebView, Tauri or Electron.
- Existing Rust crates are the backend of the desktop application. Do not duplicate their REST, gateway, voice, keyring or settings networking logic.
- Target: Nobara/Fedora, KDE Plasma, Wayland, AMD/Mesa; the owner's known desktop includes an RX 5700 XT, Ryzen 7 2700 and approximately 16 GB RAM. Verify the actual test environment rather than hard-coding assumptions.
- Xvfb is a useful isolated automation environment; it is not proof of Wayland production behavior.
- The original GPUI client must remain usable as a fallback and behavioral reference. Do not delete it or break its build.

### Existing architecture

| Component | Existing responsibility |
|---|---|
| `crates/oxicord-client-core` | UI-independent command/event types, settings, account/admin state, gateway lifecycle routing |
| `crates/oxicord-session-executor` | Existing REST, gateway, voice, keyring and settings logic extracted from GPUI |
| `crates/oxicord-native-host` | JSONL native host, snapshot projection, existing executor/store integration; live gated by `--live` |
| `crates/oxicord-native-bridge` | Offline fixture bridge |
| `frontend-native` | Native gpuix-svelte UI |
| `crates/oxicord` / `oxicord-ui` | Original GPUI application and reference |

Existing host commands include `snapshot`, `selectGuild`, `selectChannel`, `loadOlder`, `login`, `logout`, `sendMessage`, `editMessage`, `deleteMessage`, and `react`. Fixture mode already supports local-echo messages, replies, edits, deletes and reactions through the existing store. The UI has guild/channel/DM navigation, member list, composer, grouping and date dividers, partial-history indicators, reply flow and message actions. Snapshot pushes and revision ordering exist. Login-generation protection prevents superseded logins or logout races from saving credentials or publishing stale events.

Reported previous test results:

- Native host: 9 host tests and 2 process-protocol tests passed.
- Session executor: 17 tests passed.
- Original GPUI `cargo check` passed.
- Frontend bridge/timeline/sidecar/compile tests passed; typecheck 0 errors, 0 warnings.
- Xvfb window automation: fixture loading, navigation, send, reply and reaction passed. Edit timed out waiting for the editing bar. Delete is not yet window-verified.
- A minimal gpuix-svelte probe reproduced a Wayland automation stall, suggesting an environment/renderer interaction, not necessarily an Oxicord implementation defect.

Most recent reported pushed commit: `ecddd31` (native message actions and restored Xvfb window checks). Prior key checkpoints include `5809742` (shared executor), `62e5e0a` (host integration), `c6ef88e` (offline sends + window check), `185ba81` (reply), and `ba9e9e2` (edit/delete/reaction host operations).

The current immediate failure is **edit interaction in the native window**. Reported incomplete areas: edit/delete UI verification, Markdown/emoji, attachments/media, pagination/scroll anchoring, settings, packaging, performance baselines, and any authorized live account testing.

---

## 3. Execution model for the coding agent

### 3.1 Lead/orchestrator responsibilities

The primary agent owns the design, integration, quality, prioritization and final evidence. Use subagents adaptively for independent investigations, implementation or review when they materially reduce time or improve quality. Do not impose a fixed minimum or create idle agents. A useful split might be:

- Native interaction and renderer diagnosis.
- Rust host/protocol and store correctness.
- Timeline/text/media UI implementation.
- Packaging/performance and offline verification.
- Independent review of changes and regression coverage.

Avoid concurrent writes to the same files or overlapping refactors. Give each delegated task a scope, expected output, file ownership and verification command. Integrate small changes sequentially where they interact. Resolve contradictory findings with reproducible tests, not majority vote. The lead must independently review security-sensitive and integration-critical changes. Subagents inherit all safety and scope constraints.

### 3.2 Start-of-run checklist

1. Confirm repository root, actual branch, HEAD, worktree status and existing docs. Preserve uncommitted user work; never reset, force-push, clean, or discard unrelated changes. Do not switch branches or overwrite local files silently.
2. Locate the existing `OXICORD_OVERNIGHT.md` or other runbooks, if present; reconcile with this roadmap. Existing migration brief is the baseline; current tree is authoritative. Never read credentials, tokens, keyrings, private user config or account data.
3. Inspect existing frontend manifests, crate boundaries, test harness and fixture capabilities. Identify reusable behavior in the original GPUI app.
4. Capture baseline tests and the edit failure with exact commands, logs and any useful sanitized screenshots. Record which failures predate changes.
5. Create or update a concise tracked migration status document with actual state, next task and evidence links. Keep artifacts and logs free of credentials and real account data.

### 3.3 Safety and permissions

- Keep `--live` disabled. Do not read/use credentials, access real keyrings, send/edit/delete/react against real accounts, join servers, call real user endpoints, or use real Discord data for tests.
- Use synthetic users, messages, media, events and local transports. Local HTTP fixture servers and isolated loopback are acceptable for tests. Prefer offline Cargo commands; if dependencies are missing, report the exact blocker rather than silently bypassing offline constraints or fetching unapproved software.
- Do not use undocumented access, token extraction, normal-account automation, client masquerading or circumvention to solve platform limitations. Future Discord compatibility is conditional on authorized interfaces and appropriate permission.
- Do not deploy, provision cloud services, access the VPS, change external account settings, read secrets or upload user files.
- Keep unrelated work untouched; no destructive Git operations. Create narrowly scoped local commits if consistent with the repo workflow. Push only if the owner explicitly authorizes it.
- No new third-party telemetry, analytics, crash-upload SDKs, tracking pixels or uncontrolled network calls.
- Do not change renderer strategy to make tests easier. No WebView, Tauri, Electron or parallel duplicate networking stack.

---

## 4. Stage A — Native client migration (current implementation scope)

### A0. Fix the current edit/delete interaction regression first

**Goal:** A complete message-action lifecycle in the actual native window, backed by the existing Rust store.

- Reproduce the Xvfb edit timeout and trace the path: actual user interaction → Svelte callback → composer editing state → JSONL command → Rust executor/store → snapshot → UI. Do not assume the root cause from the timeout alone.
- Check whether hover/overlay action hit targets, focus, event propagation, selected message identity, conditional component lifecycle, or snapshot replacement are involved. Use sanitized instrumentation and minimal renderer probes where necessary; remove noisy diagnostics after fixing.
- Ensure editing begins on the intended message, prefills the composer correctly, supports cancel, submits once, displays the updated content and preserves normal compose behavior. Do not lose a separate draft unexpectedly.
- Verify delete confirmation/cancel and successful deletion. UI must not expose actions as available where fixture permissions disallow them. Backend validates actions too; UI is not a security boundary.
- Verify send, reply, reaction, edit and delete after channel switching, repeated interaction and snapshot updates. Verify stale event or revision cannot resurrect deleted content or overwrite newer state.
- Improve automation synchronization using observable state and stable semantic selectors where possible. If the renderer has a genuine accessibility limitation, use a documented native interaction method; do not make a test pass by bypassing the actual click or merely extending timeouts indefinitely.

**Gate A0:** Existing Rust tests plus a new regression test and native Xvfb scenario pass for all five message actions; verify cancel paths and capture a failure artifact if a real renderer blocker persists. No claims of window verification from backend-only tests.

### A1. Complete core navigation and message rendering

- Stabilize guild rail, channel sidebar, DMs, member panel, selected account/channel and empty/loading/error states. Ensure keyboard and mouse interaction work and selection cannot leak across conversations.
- Improve timeline grouping, per-day separators and timestamp handling, including local time boundaries, edits, replies, deletions, reactions and missing referenced messages.
- Implement the highest-value missing original-client text rendering: safe Markdown subset (emphasis, inline code, code blocks, quotes, links, lists, spoilers as supported), Unicode emoji and fixture custom emoji. Test long text, Unicode graphemes, malformed markup, long links and code wrapping.
- Do not use a raw HTML renderer, execute message content, load remote resources automatically or interpret unsupported markup as executable code. Do not reintroduce the native `<markdown>` element blindly: the prior attempt impaired automation/accessibility. Evaluate small native text-run implementations or existing safe parsing facilities that preserve layout and interaction.
- Preserve plain-text fallback if a rendering feature is unsupported; document the actual limitation. Ensure links have explicit safe handling and no accidental external requests during fixture tests.
- Improve empty/loading/disconnected/retry states, scroll-to-latest, unread markers and draft persistence where existing state permits. Make layout and focus robust when resizing or switching channels.

**Gate A1:** Fixture matrix covers text formatting, Unicode, group/date boundaries, mixed message actions and navigation. Native screenshots and interaction checks demonstrate actual rendering. No crash, lost composer input or cross-conversation content leak in tested flows.

### A2. Pagination, timeline stability and responsiveness

- Reuse the host's `loadOlder` and existing history abstractions. Deduplicate by stable message ID, handle overlapping or out-of-order results, terminal history, errors and retry; serialize or safely correlate concurrent page requests.
- Preserve viewport anchor when older messages are prepended, when reactions/edit events change item heights and when switching channels. New incoming messages should not force users reading older messages to jump to the bottom.
- Introduce bounded/virtualized rendering only after profiling or where fixture scale shows the need. Avoid recreating the entire timeline for a typing or presence update. Keep one coherent source of truth across frontend projections and Rust store.
- Add reproducible fixtures with hundreds and thousands of messages, different sizes, rapid edits/deletes, replies and simulated new-message pushes. Measure large-history navigation, scroll behavior and resource use. Distinguish total fixture history from loaded/rendered rows.

**Gate A2:** Native pagination verification demonstrates stable anchor, no duplicate/gap introduced by overlapping pages, controlled auto-scroll and correct empty/error states. A stress fixture exercises rapid switching and event bursts without stale cross-channel renders.

### A3. Native attachments and media UI (fixtures only)

The client must be designed to display attachments well before Oxicord operates any new media infrastructure.

- Establish a typed attachment view model (stable ID, display name, size, content type, safe local reference, dimensions/state when present). Reuse original attachment data and transport semantics; avoid duplicate upload/download logic.
- Support local fixture image previews, loading placeholders, broken-image handling, safe file cards and download/open intent. Implement composer selection/preview/remove and failure/cancel states with synthetic local files or a loopback mock adapter. If native renderer support limits a media feature, make the fallback honest and accessible.
- Validate size/type and safely bound image decoding; don't trust extension or supplied MIME alone. Don't execute attachments or auto-open external paths. Keep filenames/paths safely handled and do not read unrelated local files. Avoid auto-loading real CDN content during tests.
- Exercise avatars, emoji and server icons with local fixtures if needed. Prevent stale media after channel/account switches; enforce cache limits and dispose resources. Keep source identity associated with media references.
- A common attachment UI/view model is useful now; **the future media proxy, R2 client, upload authorization service and encrypted-file protocol are not**. Do not implement them in Stage A. Do not present fixture attachment behavior as working live uploads.

**Gate A3:** Native image/file rendering, composer attachment states, error/cancel handling and safe fixture storage are tested. Report actual media limitations, particularly video/animated images, rather than silently substituting an embedded browser.

### A4. Settings, account state, search and presence

- Audit what settings already exist in `oxicord-client-core` and the original GPUI UI. Migrate high-value native controls using the shared store/executor: appearance, layout, font scaling, notification preferences, media preferences and other supported options. No duplicate configuration system.
- Ensure settings persist through restart in an isolated test directory with synthetic data. Never load the owner's real account or keyring during tests. Verify invalid/corrupt settings recover safely and unsupported settings are clearly identified.
- Represent logged-out, fixture-authenticated, loading, error and disconnected states accurately. Preserve generation-gate protections and login/logout behavior. Do not enable real sign-in; use fixtures to demonstrate account UI.
- Add message search and presence only through reusable supported abstractions. At this stage, search synthetic/local loaded data and label scope honestly, or exercise the existing interface with a fixture adapter. Do not claim server-wide search from partial history. Presence and typing must use fixture events, expire correctly, and not force expensive rerenders.
- Prioritize polished daily text use and clear keyboard shortcuts, focus restoration, navigation, context menus and notification/unread behavior. Native accessibility support should be improved and tested wherever renderer capabilities permit.

**Gate A4:** Essential settings and navigation states persist and work in native tests. Search/presence behavior is accurately scoped and covered. Original client remains buildable.

### A5. Rust host, protocol and application lifecycle hardening

This work is concurrent with A0–A4 only where ownership is clean and there is a concrete client need.

- Preserve the existing shared command/event boundary and executor. Keep business logic out of renderer-specific components where feasible.
- Test request correlation, malformed input, bounded messages, error propagation, revision ordering and unexpected process exit. Distinguish protocol data on stdout from sanitized diagnostics on stderr. Do not log message bodies, authentication material or private file paths unnecessarily.
- Ensure host startup/shutdown, restart, logout and rapid channel changes do not leave zombie processes, stale UI events or duplicated sends. Handle pending requests and state resynchronization explicitly. Enforce existing login generation checks.
- Check store consistency under interleaved snapshots and local actions. Keep full vs incremental snapshots based on measured needs, not speculative rewrites. Ensure session-local revisions cannot be confused with a restarted host's revisions.
- Use isolated temporary state, deterministic fixture data and process-protocol tests. Add focused Rust tests and frontend transport tests for each new failure case. Avoid architecture duplication or introducing future cloud protocols.
- If provider identity is genuinely needed to keep current IDs unambiguous or to prevent future churn, document the proposed network namespace or make a small typed change with current benefits and regression coverage. No second provider implementation now.

**Gate A5:** Rust host/core/executor and process tests pass; frontend transport tests cover relevant edge cases; original GPUI builds. No regressions in login generation, host shutdown or message state ordering.

### A6. Packaging and actual Linux usability

- Build a reproducible documented launch/package path for the native frontend + Rust host sidecar, honoring pinned dependencies and existing manifests. No alternative renderer or WebView.
- Package required frontend/runtime/assets with the host or define a clearly documented Bun dependency if bundling is not feasible. Resolve sidecar path robustly, work from a clean working directory, and handle missing dependencies with useful errors.
- Keep live mode off in distributed test packages. Avoid accidentally including fixtures with personal information, real credentials or secret configs. Provide a clear offline fixture launch mode and version/build information.
- Validate install/launch/close/relaunch in a clean isolated directory without relying on a development checkout. Add a desktop launcher only if appropriate to existing packaging conventions; no system-wide installation without approval.
- Verify native rendering, mouse/keyboard input, resizing, scaling and clipboard behavior on the intended environment when available. Run isolated Xvfb automation for determinism and separately document Wayland manual/automation results. Do not misrepresent Xvfb as Wayland validation.

**Gate A6:** A repeatable fixture package launches, uses the right Rust host, survives restart and closes without orphan processes. Document exact artifacts, commands, prerequisites and platform-specific blockers. If Wayland cannot be exercised in the available environment, report that explicitly.

### A7. Performance, resource use and final stabilization

Measure before optimizing. Collect comparable baseline and final data on the same host, build mode, renderer/display path, fixture and workload. Include process tree (Bun + host), not just one PID.

| Metric | Measurement |
|---|---|
| Startup | Cold and warm launch to usable initial snapshot, multiple runs; report median and range |
| Memory | RSS/PSS where supported, idle and active, process tree; note shared mappings |
| CPU | Idle and sustained scrolling/message activity; report interval and sampling method |
| GPU/frame time | Renderer-supported measurements or a documented proxy; report limitations |
| Timeline | Channel switch, initial history, pagination and large-history interaction latency |
| Lifecycle | Repeated open/close, channel switches, media preview churn, lingering processes |

Aspirational targets for the first native release (not requirements to fabricate or blindly optimize toward): sub-second to a few seconds usable startup, modest idle CPU, no unbounded memory growth, smooth scrolling at high refresh rates on supported hardware. Set numerical targets after collecting a baseline. Prefer correctness and responsiveness over cosmetic micro-optimizations. Avoid excessive profiler overhead or installing tools without permission. Do not claim exact 165 Hz performance without appropriate measurements.

**Gate A7:** Repeatable benchmarks and regression report exist, actionable bottlenecks are investigated, and major correctness/performance regressions are resolved or documented. Distinguish observed metrics from estimates and unavailable instrumentation.

### A8. Final client readiness gate

Run the full applicable test matrix, review changes and verify these conditions:

- Native send/reply/edit/delete/reaction, navigation, pagination, text rendering, fixture attachment UI, essential settings and lifecycle work in the actual native window or have an explicitly documented blocker and impact.
- Original GPUI client still checks successfully; no duplicate networking stack or renderer substitution.
- Rust, process protocol, frontend tests and typecheck pass with exact test counts recorded. New tests fail appropriately on regressions. No test skipping, weakened assertions or hidden failures.
- Packaged fixture application runs independently of the source checkout. Record platform verification, including the distinction between Xvfb and Wayland.
- Performance evidence exists; unresolved regressions are visible.
- Offline/live authorization boundary remains intact; no real credentials or account actions used.
- Future features are clearly labeled planned; no security or encryption claims for the current fixture client.

If a gate is blocked, investigate reproducibly, do other independent Stage A work that remains useful, and report exact blockers. Do not describe the migration as complete if essential gates fail. Do not unlock future stages automatically.

---

## 5. Verification commands and evidence

Use existing repository scripts where present. Adjust to the actual tree only when necessary and document any changes. The owner's reported commands are:

```bash
cargo test -p oxicord-session-executor -p oxicord-native-host --offline
cargo check -p oxicord --offline

cd frontend-native
PATH="$HOME/.bun/bin:$PATH" bun run test
PATH="$HOME/.bun/bin:$PATH" bun run typecheck
```

Run the native window scenario from the appropriate frontend working directory. Choose an unused isolated X display; manage the Xvfb lifecycle and clean up only the process started by this run. The previously used example:

```bash
Xvfb :99 -screen 0 1280x960x24 -nolisten tcp &
# Wait for the display to become ready; do not kill an existing user display.
env -u WAYLAND_DISPLAY DISPLAY=:99 PATH="$HOME/.bun/bin:$PATH" \
  TMPDIR=/tmp/opencode OXICORD_BRIDGE=host bun run test:window
```

Use a unique temporary directory where needed. If running headless or without Xvfb, preserve the native test plan and report the missing environment rather than inventing a pass. Avoid network calls, real session state and sensitive logs.

Suggested additional focused checks (adapt to actual crate/test names, not an instruction to create unnecessary tooling):

- Core/native bridge/host unit and integration tests; protocol child-process tests; targeted executor/store regressions.
- Frontend unit tests for timeline, revision handling, selection, drafts, pagination, text rendering and attachments.
- Native test scenarios for user interactions, repeated runs and restart.
- Clean package smoke test and performance scripts, with recorded build mode and machine information.
- Diff review for sensitive logging, real endpoint access, unintended behavior changes, dependency churn, and accidental removal of original client functionality.

### Reporting contract

Maintain a concise `OXICORD_MIGRATION_STATUS.md` in an appropriate existing docs location (or update the existing migration runbook if one already serves that purpose). Final report must include:

1. Baseline HEAD/branch and final local commits or diff summary.
2. Implemented behavior, actual tests and platform-specific results; separate backend-tested, UI-tested and unverified work.
3. Remaining blockers with exact reproducible commands and evidence, not vague promises.
4. Performance measurements before/after, with method and limitations.
5. Package/launch instructions and paths to sanitized logs/screenshots/test artifacts.
6. Confirmation of no credential access, live actions, cloud deployment or scope expansion, and disclosure of any deviations.
7. Clear readiness decision: **PASS (offline native client milestone)** or **BLOCKED** with the gates still failing. This does not certify real Discord compatibility or security.
8. The next recommended task; do not begin it automatically.

---

## 6. Stage B — Client readiness review (future task)

Before implementing the independent network, review the native client gate and decide what remaining features are genuinely needed for the friend group. Full Discord parity is not required, and unauthorized API access is not an acceptable release dependency.

- Confirm the client is comfortable to use for messaging, has reliable media UI, packages cleanly and has a stable host lifecycle.
- Review existing networking capabilities, licensing and applicable Discord API/developer terms. Official OAuth2 identity access does not imply unrestricted user DMs, servers or friends access. Do not treat the existing executor as proof of authorized interoperability.
- Decide whether any authorized test integration is possible. Any real sign-in/account/service testing requires a separate explicit authorization with defined scope; if unavailable, keep Discord integration disabled or provide an official-client handoff. Do not bypass limitations.
- Revisit native voice/video requirements. Existing Rust voice code may be reusable for authorized integrations, but native audio/video rendering, device selection, hardware acceleration and Wayland screen capture need dedicated client work. Voice/streaming need not block the first offline text-client milestone; their scope must be decided at the readiness review.
- Choose the minimal provider interface using evidence from the working client. Avoid creating a grand abstraction that cannot fit actual session behavior.

**Exit condition:** Owner explicitly accepts the client milestone and approves the scope of the next task. The independent native network can proceed even if ordinary Discord interoperability is unavailable, provided that limitation is understood and documented.

---

## 7. Future architecture — separate network, shared user experience

This section records the intended product direction only. It is not an implementation request for Stage A.

```mermaid
flowchart TD
  UI[Native gpuix-svelte UI] --> CORE[Rust client core / native host]
  CORE --> D[Discord provider: existing executor, authorized only]
  CORE --> O[Oxicord provider: independent session and crypto]
  D --> DISC[Discord services]
  D --> MP[Ordinary media gateway: conditional]
  MP --> CDN[Authorized Discord CDN fetches]
  MP --> COMP[Separate compatible media storage]
  O --> VAULT[Device keys / local encrypted vault]
  O --> API[Oxicord API + realtime gateway]
  API --> DB[(PostgreSQL: ciphertext and routing state)]
  API --> AUTH[Identity, device directory and channel authorization]
  API --> GRANT[Private attachment access grants]
  O --> R2[(Private R2 bucket: ciphertext only)]
  GRANT -. authorized upload/download .-> O
```

The unified UI must not collapse trust domains. Every account/conversation/channel/message/attachment should carry an unambiguous network identity. The Discord provider must not be able to read private Oxicord keys or decrypted private history. Consider process boundaries and distinct storage/credentials where warranted. Never automatically route Oxicord content to Discord, even when the independent server fails. Switching networks means opening a different conversation with separate history. Make the active network and security state conspicuous and accessible, not color-only.

**Important distinction:** The existing `oxicord-session-executor` is client-side Rust networking and session logic. It is not the independent backend server. Reuse it for permitted Discord integration rather than reimplementing it. The independent network necessarily needs its own protocol and server, but only after the current client milestone.

---

## 8. Stage C — Independent backend and encryption-first messaging (local integration in progress)

### C0. Threat model and protocol design before implementation

Specify what the system protects, from whom, and what it cannot promise. Threats include a compromised VPS or object store, stolen OAuth2 account, malicious identity directory, unauthorized device registration, compromised software distribution, routing mistakes, stale membership, backups, traffic metadata, and compromised endpoints. Authorized members can always retain or disclose plaintext they legitimately see. No platform can promise protection from all malware or all traffic analysis.

Write versioned protocol and data model specs, trust boundaries, data retention rules and acceptance tests. Verify library support, maintenance, licensing, interoperability and available security review at that time. Treat RFC 9420 (MLS) and its architecture documentation as reference starting points. Use reviewed primitives; do not invent crypto, layer arbitrary ciphers for marketing, or ship unaudited experimental post-quantum schemes. Use explicit protocol versioning and fail-closed negotiation; no silent downgrades.

### C1. Minimal independent infrastructure

- Proposed backend: modular Rust monolith with Axum/Tokio, authenticated HTTP and WebSocket gateway, PostgreSQL, TLS reverse proxy, structured migrations, containerized development and deploy path.
- Use a separate independent Oxicord user ID and opt-in linked identity. Discord OAuth2 `identify` may be a convenient onboarding option; use official flows, state/CSRF protection, secure token handling, appropriate PKCE and minimal scopes where applicable. Do not request unnecessary information or retain provider tokens without a concrete need.
- Passkeys and independent account recovery should make the platform operable without Discord. Account recovery must not automatically grant cryptographic recovery.
- Implement invite-only friend-group onboarding, basic profiles, device enrollment/revocation, reliable ciphertext queues, authorization and account/session management. Start on local integration infrastructure and use synthetic accounts.
- Implement durable, idempotent delivery with bounded queues, reconnect/resume, explicit message identity, offline synchronization and consistent authorization. Do not start with Kubernetes, a federation network or a fleet of microservices.
- The first message flow must be encryption-first. Synthetic plaintext fixtures are fine for local protocol development, but never ship a plaintext messaging mode as a stepping stone for real private conversations.

### C1.1 End-to-end encrypted identity and DMs

Use MLS via an appropriately evaluated Rust implementation (OpenMLS is the proposed starting point), including a verified credential/identity model. For the initial release, prefer a supported standard cipher suite over bespoke choices; e.g., a supported classical suite using X25519, ChaCha20-Poly1305, SHA-256 and Ed25519 if library verification supports it. Evaluate version, suite and library security before fixing the choice. MLS provides group key establishment and message protection, not an entire application security architecture.

Separate three concepts:

1. Account authentication: access to the service.
2. Cryptographic identity and device authorization: ability to participate in protected conversations.
3. Local vault unlocking: protection of private keys/history at rest.

A stolen linked account must not silently add an authorized device. Use verified device credentials, existing-device approval or an independent recovery secret, identity-change warnings and appropriate device revocation. For the initial small trusted group, out-of-band fingerprint/QR verification can establish trust; a key transparency system is a later design goal and must be reviewed before claiming server-equivocation resistance. A local passphrase can wrap vault keys using appropriately tuned Argon2id and OS-backed storage where available. Never directly reuse an account password as a permanent channel key. A locked channel UI is not an extra cryptographic boundary unless its key handling actually enforces it.

Define state persistence, transactional updates, replay handling, group epoch ordering, concurrent commits, rejoin/resync, offline delivery, device addition, lost-device handling, backup/recovery and bounded retained keys. Test crash recovery with synthetic peers. Forward secrecy depends on key deletion; retained readable history and backups change the threat model. Post-compromise security requires the compromise to end and suitable key updates.

**Future gate C1.1:** Two independent synthetic clients exchange encrypted messages, verify device identity and reconnect without exposing plaintext or keys to the service. Account compromise and unapproved-device enrollment scenarios fail safely in controlled tests. No real sensitive use until review of protocol integration and identity assumptions.

### C1.2 Encrypted communities and channels

- Each protected text channel has its own MLS group and cryptographic membership; group DMs use the same consistent model. A server role is not automatically a cryptographic key.
- Define who can authorize group changes and how clients validate application policy against group membership. Coordinate permission updates and cryptographic commits; fail closed when they disagree. Define concurrency, revocation and offline member handling explicitly.
- Remove or revoke member devices and rekey before sending subsequent protected messages. Former members may retain old plaintext; do not promise retroactive erasure.
- New members should not automatically receive old history. If sharing selected history is later supported, require explicit policy and client-side re-encryption by an authorized participant.
- Support invites, channel permissions, replies, reactions, mentions, edits, deletion semantics and local search without leaking content through secondary events, notifications or server-side indexing.
- Moderation relies on membership controls, rate limits, bans and voluntary reporting of selected evidence. Admins who are not cryptographic participants should not automatically read channel content. Abuse prevention and service availability still matter.

**Future gate C3:** Controlled integration tests verify channel isolation, removal, role changes, concurrent membership events, offline resync, no cross-group content leakage and explicit history behavior.

---

## 9. Stage D — Unified media UI, separated media infrastructure (future)

The owner wants all supported Discord attachment/image traffic **inside the Oxicord client** to be handled through Oxicord's media system, as well as native encrypted attachments. Implement only after evaluating authorized API access, privacy policy, CDN terms, permission enforcement and resource cost. The UI may be unified; ordinary and private media must be separate trust domains.

### D1. Native private media (preferred first independent media feature)

```mermaid
flowchart TD
  A[Sender selects file] --> E[Local authenticated streaming encryption]
  E --> B[Private R2: encrypted bytes only]
  E --> M[MLS message: encrypted file key, reference and metadata]
  M --> S[Oxicord gateway and ciphertext storage]
  S --> C[Authorized recipient client]
  B --> C
  C --> D[Verify and decrypt locally]
```

- Generate independent random file keys with a reviewed cryptographic RNG. Use a reviewed authenticated streaming encryption construction (e.g. vetted XChaCha20-Poly1305-based secretstream where supported), including integrity, ordering and truncation checks; avoid ad hoc chunk nonce schemes.
- Encrypt original bytes, thumbnails and sensitive metadata before upload. Deliver file key and object reference only inside the protected conversation. Never put decryption keys in URLs, headers, analytics, object metadata or server logs.
- Use private storage and separate scoped credentials. The backend authorizes operations and issues short-lived upload/download grants; direct uploads/downloads avoid sending large bytes through the VPS. Treat signed URLs as bearer credentials. Do not send long-lived R2 credentials to clients.
- Enforce quotas, file-size limits, bounded concurrency, upload finalization, cleanup of orphan objects, retention/deletion policy and authorization. Handle interrupted uploads and retries without corrupting data or reusing encryption nonces incorrectly. Provider cannot inspect private plaintext; do not claim server-side content scanning for ciphertext.
- On clients, bound resource consumption when decoding/decompressing files, verify integrity before display, isolate media handling, and avoid automatic execution. Explicitly control cached plaintext and exported files. Retain only the history/access material required by the chosen policy.
- Cloudflare R2 is the proposed official-instance storage provider; local disk and S3-compatible alternatives should be possible eventually. Verify current pricing, terms, API support and resource limits before provisioning. R2 can observe object sizes, access times, and direct client IP addresses. It cannot inherit Oxicord's zero-analytics guarantee.

### D2. Ordinary Discord media via Oxicord (conditional)

There are two distinct use cases:

- Incoming authorized Discord attachments/avatars/icons/emojis: a controlled Oxicord media gateway retrieves permitted content on demand and returns it to the client. A gateway can hide a client IP from the CDN for those particular requests, not hide all Discord activity. The gateway may see ordinary plaintext media.
- Outgoing ordinary Discord images: where supported, an Oxicord-hosted compatible-media link can be delivered through an authorized integration. This is not a native Discord attachment. Standard clients and preview services may fetch/cache it, and compatibility depends on platform and recipient access. Do not expose private content via public links merely to produce an inline preview. Keep ordinary attachment paths honest about privacy.

Do not build an open proxy, bulk CDN copier or unrestricted URL fetcher. Enforce permitted origins, authorization at retrieval, bounded fetches, safe destination handling, constrained redirects, content validation, isolation, rate limits, cache lifetime, deletion and no sensitive request logs. Re-check actual authorized access rules and signed URL expiration. Where an integration cannot safely or lawfully enforce authorization, disable that feature or use an explicit supported alternative. Never use private Oxicord file keys/objects in this ordinary pipeline.

### D3. GIFs and external media

Use optional licensed/authorized providers with transparent privacy behavior. Third-party GIF searches and direct fetches can expose search terms, IPs and timing. For protected conversations, selected media can be fetched under explicit policy and encrypted locally before being shared; avoid automatic recipient fetches that reveal their participation. Keep an option to disable third-party media entirely. Verify provider availability and terms at implementation time.

### D4. Hybrid experience

- Linked profile is a convenience, not proof of cryptographic identity. Offer opt-in identity discovery without unauthorized friend-list scraping. Support invitations if direct discovery is not permitted.
- Explicit conversation network selector: Discord vs Oxicord. Separate histories, message composer destinations, attachment handling and storage. No automatic fallback, cross-post, forwarding or silent migration. Deliberate user exports/shares should have an explicit warning when crossing the privacy boundary.
- Clearly indicate verified/unverified devices, encrypted vs ordinary messages, offline/rekeying states and provider errors. Do not use a lock icon to claim privacy that the selected transport doesn't provide.
- Independent Oxicord communities are visible to their own members; Discord users do not see them unless an explicitly designed authorized integration exposes separate information.

**Future gate D:** Isolated media tests and cross-provider routing tests show that private plaintext/keys cannot reach ordinary media or Discord paths. Verify access-grant limits, ciphertext integrity, object cleanup, membership policy, UI network indicators and failure behavior with controlled fixtures.

---

## 10. Stage E — Media calls, infrastructure privacy and private alpha (future)

### E1. Voice, video and gaming usability

Reuse appropriate native client audio/video components after checking capabilities. The proposed independent media stack is WebRTC with an SFU/TURN relay and a reviewed E2EE framing/key-distribution scheme (SFrame is the candidate). TLS/DTLS-SRTP to a media server alone does not establish end-to-end confidentiality through an SFU. Verify protocol/library support, media participant identity, key rotation, membership and downgrade resistance before claiming E2EE.

Test audio device selection, push-to-talk, mute/deafen, reconnect, noise suppression, voice activity, simultaneous speakers, latency, video, screen sharing and bandwidth. Native Wayland screen capture should use appropriate portal/PipeWire paths where supported, with user permission. Avoid arbitrary desktop capture or switching to a browser renderer as a shortcut. Screen capture, hardware acceleration and codec support must be tested on target systems.

### E2. Zero behavioral telemetry and operational transparency

- No advertising, behavioral analytics, tracking pixels, device fingerprinting, automatic crash uploads, or unnecessary third-party connections in Oxicord code.
- No persistent request/IP logs by default, where operationally and legally appropriate. Connection handling necessarily sees IP addresses; identity, delivery, membership and routing records may be needed. Maintain an explicit retention/deletion policy and minimal security-critical events with no sensitive content. Distinguish user-facing audit state (e.g. device changes) from analytics.
- Optional aggregate, self-hosted operational metrics: CPU, memory, disk, gateway health, connection count and error totals. Avoid user-level profiling, high-cardinality personal labels and exported metrics with identifiers. Manual opt-in sanitized crash reports only.
- Test outbound network allowlists and telemetry absence. Review dependencies, server/reverse proxy, storage, voice infrastructure, logs, backups and crash dumps. Document third-party data exposure. No promise of absolute zero metadata or anonymity.
- Protect release distribution with signed updates and appropriately separated signing keys. Work toward reproducible builds, dependency review, minimal privilege and isolated services. A malicious delivered client can defeat E2EE, so protect the update path.

### E3. Deployment and security acceptance

Owner's reported Contabo VPS: 6 vCores, 12 GB RAM, 100 GB NVMe, with some existing services. No measured spare capacity or bandwidth is established. Initial plan: one modular Rust backend, PostgreSQL, TLS reverse proxy, private storage grants and optional aggregate metrics; add media infrastructure when measured need justifies it. R2 may reduce disk/bandwidth needs. Load test controlled local instances, set storage/CPU/RAM budgets, back up and restore, and review secrets and isolation before authorized deployment. Do not provision anything without explicit approval.

Before real use, establish protocol/identity review and security tests for account compromise, key substitution, device enrollment/revocation, cross-domain routing, group epoch consistency, attachment confidentiality/integrity, update integrity, backups and unexpected telemetry. Test crash/restart, abuse limits, error paths and availability. Independent review is necessary before promoting the platform for highly sensitive communication. E2EE cannot prevent authorized recipients from sharing content or guarantee service availability.

Private alpha: invite-only, clear experimental-security notice, reliable account recovery instructions, feedback channel, simple migration/invitation flow, and enough functionality for the friend group. Avoid public scaling and marketing until real usability, reliability and security are demonstrated.

---

## 11. Stage F — Optional long-term expansion

- Federation-ready identities and protocol versioning, then actual federation only after a stable single-instance design. Federation introduces remote trust, identity portability, membership consistency, abuse, availability and metadata trade-offs. Do not assume every remote operator can be trusted or that migration is automatic.
- Post-quantum key establishment and signatures using finalized, reviewed protocols/library support. Evaluate hybrid ML-KEM approaches when appropriate; do not claim complete quantum resistance from a key exchange alone. Plan authenticated suite transitions and downgrade protections.
- Advanced metadata privacy: carefully evaluated padding, routing relays, private contact discovery and retention minimization. Discuss costs and limitations; do not promise anonymity.
- Mobile or additional platforms only as separately scoped products. The desktop native renderer remains gpuix-svelte; no WebView fallback introduced by this roadmap.
- Optional open-source release, documentation, self-hosting and donations. Verify licenses, release obligations and funding/payment eligibility when relevant. Do not make security a paid tier or promise donation income. Transparently describe infrastructure cost and limitations.

---

## 12. The definition of success

**Current success:** a stable, packaged, performant, Rust-backed native Svelte client with verified offline workflows, no renderer substitution, no credentials/live actions, and a clear readiness report. Resolve the real edit/delete failure first. Finish user-facing behavior and verification before inventing new infrastructure.

**Future success:** your friend group can choose independent encrypted Oxicord conversations and communities, with ordinary Discord compatibility only where authorized, independent cryptographic access, client-encrypted attachments, and no behavioral telemetry by design. Each security promise is earned through implementation, threat modeling, review and evidence.

**Stop condition:** The current `/goal` authorizes Stage A only. When Stage A is complete or genuinely blocked after meaningful work, report the results. Do not start Stage C or later without a separate explicit task.
