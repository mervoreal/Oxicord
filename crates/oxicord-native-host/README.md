# oxicord-native-host

JSON Lines adapter around `oxicord-session-executor` for the native Svelte
frontend. The executor remains the only owner of networking, credentials, the
gateway and voice. This crate owns a `Store` and projects the same `Snapshot`
the native UI already consumes.

## Safety

- Live sign-in is refused unless the process starts with `--live`.
- The host never prints or stores a token itself. Credential reads and writes
  stay inside `oxicord-session-executor`.
- `--fixture <path>` loads local fixture JSON Lines and needs no account.
- A login generation in the executor invalidates older login results, and the
  host drops late history pages after logout or account replacement.

## Protocol

One JSON object per line. Responses:

```json
{"id":1,"protocol":1,"ok":true,"snapshot":{...},"revision":2}
{"id":2,"protocol":1,"ok":false,"error":{"code":"liveDisabled","message":"..."}}
```

Unsolicited pushes:

```json
{"event":"snapshot","protocol":1,"revision":3,"snapshot":{...}}
{"event":"notice","protocol":1,"message":"..."}
```

Commands: `snapshot`, `selectGuild` (`guildId` string or null),
`selectChannel` (`channelId`), `loadOlder`, `login` (`token`, live only),
`logout`, `quit`.

## Run

```bash
cargo run -p oxicord-native-host -- --fixture crates/oxicord-native-bridge/examples/demo.jsonl
```

The fixture mode is what the Svelte demo uses when `OXICORD_BRIDGE=host`.
