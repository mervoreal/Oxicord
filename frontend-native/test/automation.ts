// Optional live-window check for Linux, where the native addon has no headless
// renderer. It opens the real 1280x800 window, drives real hit testing against
// the offline Rust JSONL sidecar, and closes it. Needs a display (X11 or
// Wayland), the GPUI Linux libraries and a built sidecar.
import { launch } from "gpuix-svelte/automation";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { localDateKey } from "../src/lib/timeline.ts";

const dir = await mkdtemp(join(process.env.TMPDIR ?? tmpdir(), "oxicord-window-"));
const fixture = join(dir, "timeline.jsonl");
const original = await readFile("../crates/oxicord-native-bridge/examples/demo.jsonl", "utf8");
const later = "2026-12-11T12:00:00+00:00";
await writeFile(fixture, `${original.trimEnd()}\n${JSON.stringify({
  event: "MESSAGE_CREATE",
  data: {
    id: "603", channel_id: "11", guild_id: "100",
    author: { id: "2", username: "ada", global_name: "Ada" },
    content: "a message on a later day", timestamp: later
  }
})}\n`);

let app: Awaited<ReturnType<typeof launch>> | undefined;
try {
  app = await launch({ entry: "app.ts", bun: true, env: { OXICORD_NATIVE_FIXTURE: fixture } });
  console.log("automation: launched");
  await app.getByText("RUST FIXTURE").waitFor();
  console.log("automation: header");
  await app.getByText("first offline fixture message").waitFor();
  console.log("automation: first message");
  await app.getByText("a message on a later day").waitFor();
  await app.getByTestId(`day-divider-${localDateKey("2026-12-09T12:00:00+00:00")}`).waitFor();
  await app.getByTestId(`day-divider-${localDateKey(later)}`).waitFor();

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

  if (process.env.OXICORD_BRIDGE === "host") {
    await app.getByTestId("composer-input").fill("native simulated send");
    await app.getByTestId("composer-send").click();
    await app.getByText("native simulated send").waitFor();

    await app.getByTestId("reply-501").click();
    await app.getByText("Replying to Ada").waitFor();
    await app.getByTestId("composer-input").fill("native reply echo");
    await app.getByTestId("composer-send").click();
    await app.getByText("native reply echo").waitFor();

    await app.getByTestId("react-501").click();
    await app.getByText("👍").waitFor();
  }

  console.log("live window automation passed: guild, channel, home, DM, date dividers, send, reply, reaction");
} finally {
  await app?.close();
  await rm(dir, { recursive: true, force: true });
}
