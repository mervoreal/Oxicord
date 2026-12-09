// Optional live-window check for Linux, where the native addon has no headless
// renderer. It opens the real 1280x800 window, drives real hit testing against
// the offline Rust JSONL sidecar, and closes it. Needs a display (X11 or
// Wayland), the GPUI Linux libraries and a built sidecar.
import { launch } from "gpuix-svelte/automation";

const app = await launch({ entry: "app.ts", bun: true });

try {
  await app.getByText("first offline fixture message").waitFor();
  await app.getByText("RUST FIXTURE").waitFor();

  await app.getByTestId("channel-12").click();
  await app.getByText("a live style fixture message with no history page").waitFor();

  await app.getByTestId("guild-home").click();
  await app.getByText("Direct Messages").waitFor();

  await app.getByTestId("channel-50").click();
  await app.getByText("a direct message that never touched the network").waitFor();

  await app.getByTestId("guild-100").click();
  await app.getByTestId("channel-11").waitFor();
  await app.getByTestId("channel-11").click();
  await app.getByText("first offline fixture message").waitFor();

  console.log("live window automation passed: Rust guild, channel, home, DM, read-only UI");
} finally {
  await app.close();
}
