# oxicord-native-bridge

An offline prototype of the Rust side of the gpuix-svelte port. It owns an
`oxicord_store::Store`, fills it from local JSON Lines fixtures, and projects
the result with `oxicord_engine::view::snapshot`, the same whole-state view
`frontend/src-tauri` sends to the webview. A native Svelte renderer can
therefore be developed without a Discord session.

## Safety boundary

- No token field, no login command, no credential store access, no account
  writes and no network code. The crate never constructs `oxicord-engine`'s
  `Engine`, `ApiClient` or gateway; it only calls the engine's pure view
  function.
- Input is a fixture path and JSON Lines on stdin. Output is JSON Lines on
  stdout plus startup diagnostics on stderr. A fixture can contain Discord
  dispatch payloads, but nothing in the process can send them anywhere.
- No `unsafe` code (`#![forbid(unsafe_code)]` in both binary and library).

## Protocol

One JSON object per line. Requests without a blank-line separator; blank lines
are ignored. Every response is one line and carries `protocol: 1`.

Request fields:

| field | type | required | meaning |
|---|---|---|---|
| `id` | number or null | no | echoed in the response |
| `command` | string | yes | `snapshot`, `selectGuild`, `selectChannel` or `quit` |
| `guildId` | snowflake or null | no | guild to open; `null` or missing selects the DM home |
| `channelId` | snowflake | for `selectChannel` | channel to open |

Snowflakes are normally decimal strings (`"100"`); integers are accepted too
by the model. Responses:

```json
{"id":1,"protocol":1,"ok":true,"snapshot":{"status":"ready","connection":"fixture","selectedGuild":"100","channels":[]}}
{"id":2,"protocol":1,"ok":false,"error":{"code":"unknownGuild","message":"No guild 999 in this fixture."}}
{"id":3,"protocol":1,"ok":true,"closing":true}
```

`snapshot` is the serialized `oxicord_engine::view::Snapshot`: camelCase keys,
whole state, no deltas. `status` is `logged_out` before a fixture and `ready`
after one. `connection` is `offline` or `fixture`, never `connected`.

Error codes:

| code | cause |
|---|---|
| `invalidRequest` | line is not a request, is not UTF-8, or a snowflake is malformed |
| `unknownCommand` | command name is not in the table |
| `missingField` | `selectChannel` without `channelId` |
| `unknownGuild` | selected guild is not in the fixture |
| `unknownChannel` | selected channel is not in the fixture |
| `unsupportedChannel` | selected channel is a category (or another kind without a message timeline) |

A rejected selection does not change the current selection. Malformed lines and
non-UTF-8 lines get an `invalidRequest` response and the loop continues. A
malformed line that is still a JSON object with a numeric `id` echoes that `id`
so a shell waiting on the request can resolve it; otherwise the response has
`id: null`. `quit` replies with `closing: true`; the shell then stops. EOF on
stdin also exits with status 0.

Selection follows `oxicord-engine`: opening a channel sets its guild as the
open sidebar (a DM makes it `null`) and creates an empty timeline if needed.
`selectGuild` clears the open channel. Selecting a channel without messages,
such as a category (`type: 4`), is rejected with `unsupportedChannel`.

## Fixtures

Fixtures are JSON Lines with two record shapes.

A Discord dispatch record is parsed by `oxicord_model::gateway::DispatchEvent`
and folded into the store by the existing reducer:

```json
{"event":"READY","data":{"user":{"id":"1","username":"me"},"session_id":"fixture"}}
{"event":"MESSAGE_CREATE","data":{"id":"602","channel_id":"12", "...":"..."}}
```

A `MESSAGE_CREATE` record opens its channel's timeline before the reducer sees
it, so a fixture can carry live-style messages without a history page. Unknown
event names are rejected instead of silently becoming `DispatchEvent::Unknown`.

The second shape is a history page, applied with `Store::set_history`:

```json
{"event":"HISTORY","data":{"channelId":"11","messages":[{ "...": "..." }],"hasMoreBefore":false}}
```

`messages` are full `oxicord_model::Message` objects, oldest last or any order.
Every message must carry the record's `channelId`; a mismatch reports the
fixture line instead of filing one channel's history under another.
`hasMoreBefore` defaults to `false`. Records apply in file order and `READY`
resets the store, so put it first.

Loading is atomic: the new store is built aside and swapped in only after every
non-empty line parses. A bad line reports its 1-based line number and leaves
the previous state untouched. `examples/demo.jsonl` contains one guild with a
category, two text channels and a DM, plus history and one live-style message.

## Build and run

From the workspace root:

```bash
cargo test -p oxicord-native-bridge
cargo run -p oxicord-native-bridge -- --fixture crates/oxicord-native-bridge/examples/demo.jsonl
```

Then paste requests, or pipe a session:

```bash
printf '%s\n' \
  '{"id":1,"command":"snapshot"}' \
  '{"id":2,"command":"selectGuild","guildId":"100"}' \
  '{"id":3,"command":"selectChannel","channelId":"11"}' \
  '{"id":4,"command":"quit"}' \
  | cargo run -q -p oxicord-native-bridge -- \
      --fixture crates/oxicord-native-bridge/examples/demo.jsonl
```

`--help` prints the command summary. A missing or unreadable fixture exits 2
before any request is read. Requests keep going after recoverable errors.

## Files

| path | contents |
|---|---|
| `src/lib.rs` | protocol types, `Bridge` state, fixture parser, selection, view projection |
| `src/main.rs` | CLI, stdin/stdout loop, response writing |
| `examples/demo.jsonl` | offline READY, guild, channel, DM, history and message fixture |
| `tests/protocol.rs` | library-level protocol, snapshot and selection tests |
| `tests/process.rs` | binary-level JSON Lines, fixture and error tests |

## Limits of the prototype

This is transport, not a session: no send, no history paging, no gateway,
member list or voice. Real events still need the engine. Only selection and
whole-state snapshots are implemented so a native renderer can be wired up
first. The engine's view is reused as-is, so the bridge can be replaced by a
real engine session without changing the frontend's snapshot shape.
