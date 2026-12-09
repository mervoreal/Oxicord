// The entry `bun run build` compiles. A standalone binary imports the component
// statically and mounts it with `render` instead of `render_hot`.
import { render } from "gpuix-svelte";
import App from "./src/App.svelte";
import { createDemoBridge } from "./src/lib/demo-bridge.ts";

render(App, {
  title: "Oxicord Native (Rust fixture)",
  width: 1280,
  height: 800,
  props: { bridge: createDemoBridge() },
  app: {
    name: "Oxicord Native",
    identifier: "dev.oxicord.native",
    version: "0.1.0",
    description: "Oxicord gpuix-svelte prototype with local fixture data"
  }
});
