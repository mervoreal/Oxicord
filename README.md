# Oxicord

A Discord client written in Rust. A native Svelte frontend is under development.

The project is investigating a move from its Rust GPUI UI to gpuix-svelte.
The existing GPUI client remains the working implementation. The Rust core
(`oxicord-model`, `oxicord-api`, `oxicord-gateway`, `oxicord-store`,
`oxicord-media`, `oxicord-markdown`, `oxicord-voice`, `oxicord-settings`) is
unchanged and now powers `oxicord-engine`, a UI-agnostic session used by the
prototypes. See [docs/svelte-port.md](docs/svelte-port.md) for current status
and limitations.

## Native frontend status

`frontend-native/` and `crates/oxicord-native-bridge/` are offline prototypes,
not a replacement for the existing client. The bridge uses fixture data, not a
Discord account. The experimental engine's live login is under security review;
do not use it with real credentials.

## The old client

`crates/oxicord` is the existing GPUI desktop build. `docs/roadmap.md` remains
the feature inventory. The original implementation is being retained while
the native Svelte approach is evaluated.
