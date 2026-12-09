# Oxicord native frontend prototype

A gpuix-svelte 0.6.0 frontend for Oxicord, in its own directory. It renders a
guild rail, channel sidebar, message view and composer as native GPUI elements;
a member list appears when the snapshot carries members. The primary demo is
driven by the real offline Rust JSONL
sidecar in `crates/oxicord-native-bridge`: it loads local fixture records,
owns an `oxicord_store::Store`, projects the engine's `Snapshot` and speaks one
JSON object per line over stdin/stdout. There is no gateway socket, REST call,
token, credential access or live write.

This is an offline prototype, not a replacement for the existing GPUI client.
The earlier Tauri experiment is not the target architecture.

## Run

`gpuix-svelte` needs Bun 1.4 or newer (or Node 24 or newer). This machine has
Bun 1.4.5 at `~/.bun/bin/bun`; put it on `PATH` for the package scripts.

The Rust sidecar must be built once. The fixture is read from the repository,
so run from a checkout:

```sh
cd frontend-native
export PATH="$HOME/.bun/bin:$PATH"
bun install --frozen-lockfile
bun run sidecar:build
bun run start
```

`sidecar:build` runs `cargo build -p oxicord-native-bridge`; Cargo finds the
workspace in the parent directory. `start` then spawns
`target/debug/oxicord-native-bridge --fixture crates/oxicord-native-bridge/examples/demo.jsonl`.

The window opens at 1280x800. On connect the bridge asks for a snapshot, opens
the first guild and its first text channel, so the demo lands on `#general`
with the two fixture messages. Click the second channel to see the live-style
fixture message, click the home button for the DM list, then open Ada's DM.
Clicking a guild sends `selectGuild`, which intentionally clears the open
channel; the sidebar is then ready for a `selectChannel` click.

The composer is visible but disabled because the offline sidecar protocol has
no send command. The header chip says `RUST FIXTURE`, the source of the state.

To use the old in-memory fixture only for UI work, set
`OXICORD_BRIDGE=fixture`. It is never selected silently. The fixture bridge and
its tests remain in the tree for that fallback.

## Layout

```
frontend-native/
  app.ts                       render_hot entry, demo bridge as a prop
  standalone.ts                static entry used by the build
  build.ts                     gpuix-svelte/build packaging
  svelte.config.js             svelte-check config; no DOM a11y advice
  svelte.d.ts                  *.svelte module declaration
  src/App.svelte               window layout, bridge subscription, error banner
  src/lib/types.ts             Snapshot shape and the SessionBridge seam
  src/lib/rust-bridge.ts       spawns and speaks to the Rust JSONL sidecar
  src/lib/demo-bridge.ts       primary Rust bridge, optional fixture fallback
  src/lib/bridge.ts            FixtureBridge for UI-only work
  src/lib/fixtures.ts          three guilds, two DMs, messages and members
  src/lib/format.ts            initials, clock, file size and status colour
  src/lib/timeline.ts          local day separators and author-group rules
  src/components/              GuildRail, ChannelSidebar, ChatHeader,
                               MessageList, MessageRow, MemberList, Composer,
                               VoicePanel
  test/rust-bridge.test.ts     UI-to-Rust integration over the real sidecar
  test/bridge.test.ts          fixture-bridge regression tests
  test/timeline.test.ts        pure local-day and author-grouping checks
  test/compile.ts              import/compile check, headless mount on macOS
                               and Windows
  test/automation.ts           live Rust window navigation check (Linux)
```

## The bridge seam

`src/lib/types.ts` keeps the same camelCase `Snapshot` shape that
`crates/oxicord-engine/src/view.rs` serializes for `frontend/`. The views know
only this interface:

```ts
interface SessionBridge {
  readonly kind: "fixture" | "rust-jsonl";
  readonly capabilities: { sendMessages: boolean; loadOlder: boolean };
  snapshot(): Snapshot;
  subscribe(listener: (snapshot: Snapshot) => void): () => void;
  selectGuild(guildId: string | null): void;
  selectChannel(channelId: string): void;
  loadOlder(channelId: string): void;
  sendMessage(channelId: string, content: string): void;
  dispose?(): void | Promise<void>;
}
```

`RustBridge` implements the primary path:

- It resolves the sidecar binary and fixture from the repository root, with
  `OXICORD_NATIVE_BRIDGE` and `OXICORD_NATIVE_FIXTURE` as explicit overrides.
- It spawns the child with piped stdin/stdout/stderr and reads one JSON response
  per line with `readline`.
- Requests carry an incrementing `id`; responses are matched through a pending
  map, so navigation is asynchronous and never blocks the render loop.
- Snapshots are whole-state. Every response with a `snapshot` replaces the
  current one and notifies subscribers. A rejected command puts its error in
  `snapshot.error` and shows a banner; the next successful snapshot clears it.
- On startup, it requests a snapshot, selects the first guild and first text
  channel once, and leaves later navigation to the UI.
- It exposes `capabilities.sendMessages = false`, so the composer is disabled
  even though the engine's `ChannelView.canSend` permission is true.
- `dispose()` sends `quit`, ends stdin and kills the child after a timeout. A
  process-exit hook kills it if the app closes first.

A future live session can implement the same interface after credential,
session lifecycle, and transport safety are resolved. `App.svelte` takes the
bridge as a prop and every component below it reads only the snapshot.

## Checks

Run with Bun on `PATH`:

```sh
bun run sidecar:build
bun run typecheck    # tsc --noEmit + svelte-check, zero warnings
bun run test         # fixture tests + real Rust sidecar test + compile check
bun run test:window  # optional live-window automation on Linux
bun run build        # packages dist/oxicord-native with Bun
```

Results on this machine:

- `bun run typecheck`: 0 errors, 0 warnings.
- `bun run test:bridge`: passed. Covers the preserved in-memory fixture:
  initial state, guild navigation, channel navigation, unsubscribe, DM home,
  local send, blank send rejection and unknown channel rejection.
- `bun run test:timeline`: pure local-day and author-grouping checks. Covers
  local midnight, one separator per date, the seven-minute grouping window,
  reply and system-message group breaks, invalid timestamps and the intro copy
  used when history is partial or loading.
- `bun run test:rust`: passed against the real sidecar. It waited for the
  initial auto-selection, checked the engine snapshot and messages, navigated
  to `#offtopic`, went to the DM home, opened Ada's DM, confirmed the read-only
  send guard, checked the `unknownChannel` error kept the selection, and
  confirmed a later valid selection cleared the error.
- `bun run test:compile`: all components imported and compiled through the
  gpuix-svelte loader. The mount is skipped because the Linux native addon has
  no `TestGpuixRenderer`; that is a platform limitation of gpuix-svelte 0.6.0,
  not a compile failure.
- `bun run test:window`: passed on the live Wayland window against the Rust
  sidecar. It waited for the fixture message, checked the `RUST FIXTURE` chip,
  opened `#offtopic`, went home, opened Ada's DM, returned to the guild and
  reopened `#general`.
- `bun run build`: succeeded, `dist/oxicord-native` (about 154 MB) with app id
  `dev.oxicord.native`.

## Integration blockers and limits

- The packaged Bun binary does not embed the Rust sidecar. For a built app, set
  `OXICORD_NATIVE_BRIDGE` to the sidecar path and `OXICORD_NATIVE_FIXTURE` to a
  fixture path, or bundle the sidecar beside the executable in a later build
  step. Development from the checkout resolves both automatically.
- The offline protocol implements only `snapshot`, `selectGuild`,
  `selectChannel` and `quit`. There is no send, history paging, member list,
  typing, reactions, voice or gateway. The member list stays empty with this
  fixture; the disabled composer and read-only hint make the missing send path
  explicit.
- The sidecar creates CDN avatar URLs in its view, but this frontend never loads
  them. Avatars fall back to initials, so the window renders offline.
- Scroller, CSS variables, media queries and the component APIs are the ones
  documented for gpuix-svelte 0.6.0. Descendant CSS selectors were avoided
  because GPUI only accepts class, tag and the three pseudo-state rules.
