import { render_hot } from "gpuix-svelte";
import { createDemoBridge } from "./src/lib/demo-bridge.ts";

// The primary bridge spawns the offline Rust JSONL sidecar. The bridge is a
// prop, so no view knows whether state comes from the sidecar or a future
// engine IPC channel. No socket, token or Discord URL is created here.
render_hot(new URL("./src/App.svelte", import.meta.url), {
  title: "Oxicord Native (Rust fixture)",
  width: 1280,
  height: 800,
  props: { bridge: createDemoBridge() },
  app: {
    name: "Oxicord Native",
    identifier: "dev.oxicord.native",
    version: "0.1.0"
  }
});
