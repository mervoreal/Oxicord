// Optional live-window check for Linux, where the native addon has no headless
// renderer. It opens the real 1280x800 window, drives real hit testing against
// the offline Rust JSONL sidecar, and closes it. Needs a display (X11 or
// Wayland), the GPUI Linux libraries and a built sidecar.
import { launch } from "gpuix-svelte/automation";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = await mkdtemp(join(process.env.TMPDIR ?? tmpdir(), "oxicord-window-"));
const fixture = join(dir, "timeline.jsonl");
const original = await readFile("../crates/oxicord-native-bridge/examples/demo.jsonl", "utf8");
const code = JSON.stringify({ event: "MESSAGE_CREATE", data: { id: "607", channel_id: "11", guild_id: "100", author: { id: "2", username: "ada", global_name: "Ada" }, content: "```js\nconst x = 1;\n```\n<:party:123>", timestamp: "2026-12-09T12:07:00+00:00" } });
const image = JSON.stringify({ event: "MESSAGE_CREATE", data: { id: "606", channel_id: "11", guild_id: "100", author: { id: "2", username: "ada", global_name: "Ada" }, content: "", timestamp: "2026-12-09T12:06:00+00:00", attachments: [{ id: "900", filename: "dot.png", size: 68, url: "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==", content_type: "image/png", width: 1, height: 1 }] } });
const markdown = JSON.stringify({ event: "MESSAGE_CREATE", data: { id: "605", channel_id: "11", guild_id: "100", author: { id: "2", username: "ada", global_name: "Ada" }, content: "**bold** and *italic* and `code`", timestamp: "2026-12-09T12:05:00+00:00" } });
const own = JSON.stringify({ event: "MESSAGE_CREATE", data: { id: "604", channel_id: "11", guild_id: "100", author: { id: "1", username: "you", global_name: "You" }, content: "my fixture message", timestamp: "2026-12-09T12:04:00+00:00" } });
await writeFile(fixture, `${original.trimEnd()}\n${own}\n${markdown}\n${image}\n${code}\n`);

let app: Awaited<ReturnType<typeof launch>> | undefined;
try {
  app = await launch({ entry: "app.ts", bun: true, env: { OXICORD_BRIDGE: "host", OXICORD_NATIVE_FIXTURE: fixture, OXICORD_NATIVE_SCRIPT: fixture, OXICORD_CONFIG_DIR: dir } });
    await app.getByText("RUST FIXTURE").waitFor();
    await app.getByTestId("message-501").waitFor();
    await app.getByTestId("settings-open").click();
    await app.getByTestId("settings-dialog").waitFor();
    await app.getByTestId("settings-show-members").click();
    let dialogCount = await app.getByTestId("settings-dialog").count();
    for (let attempt = 0; attempt < 40 && dialogCount !== 0; attempt++) {
      await new Promise((resolve) => setTimeout(resolve, 50));
      dialogCount = await app.getByTestId("settings-dialog").count();
    }
    if (dialogCount !== 0) throw new Error("settings did not save and close");
    await app.getByTestId("settings-open").click();
    await new Promise((resolve) => setTimeout(resolve, 150));
    const reopened = await app.getByTestId("settings-show-members-value").textContent();
    if (!reopened.includes("Off")) throw new Error("settings did not persist in the host");
    await app.getByTestId("settings-cancel").click();
    await app.getByTestId("connection-banner").waitFor();
  const reconnectDeadline = Date.now() + 12000;
  while ((await app.getByTestId("connection-banner").count()) !== 0) {
    if (Date.now() > reconnectDeadline) throw new Error("reconnect banner stayed visible");
    await new Promise((resolve) => setTimeout(resolve, 100));
  }

    await app.getByTestId("channel-12").click();
  await app.getByTestId("message-602").waitFor();

  await app.getByTestId("guild-home").click();
  await app.getByText("Direct Messages").waitFor();

  await app.getByTestId("channel-50").click();
  await app.getByText("a direct message that never touched the network").waitFor();

  await app.getByTestId("guild-100").click();
  await app.getByTestId("channel-11").waitFor();
  await app.getByTestId("channel-11").click();
    await app.getByTestId("message-501").waitFor();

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

    await app.getByTestId("message-scroller").wheel(0, 500);
    await new Promise((resolve) => setTimeout(resolve, 100));
      await app.getByTestId("edit-604").click();
    await app.getByTestId("editing-bar").waitFor();
    await app.getByTestId("composer-input").fill("fixture message edited");
    await app.getByTestId("composer-send").click();
    const editedText = await app.getByTestId("message-604").textContent();
    if (!editedText.includes("fixture message edited")) {
      throw new Error(`edit did not apply: ${editedText}`);
    }

    const rich = await app.getByTestId("message-605").textContent();
    if (!rich.includes("bold") || !rich.includes("italic") || !rich.includes("code")) {
      throw new Error(`markdown text missing: ${rich}`);
    }

    await app.getByTestId("message-scroller").wheel(0, 500);
    await new Promise((resolve) => setTimeout(resolve, 150));
    await app.getByTestId("attachment-900").waitFor();
    await app.getByTestId("message-scroller").wheel(0, 400);
    await new Promise((resolve) => setTimeout(resolve, 150));
    const codeText = await app.getByTestId("message-607").textContent();
    if (!codeText.includes("const x") || !codeText.includes(":party:")) {
      throw new Error(`code/custom emoji text missing: ${codeText}`);
    }

    await app.getByTestId("delete-604").click();
    await app.getByTestId("delete-cancel-604").click();
    if ((await app.getByTestId("message-604").count()) !== 1) {
      throw new Error("delete cancel removed the message");
    }
    await app.getByTestId("delete-604").click();
    await app.getByTestId("delete-confirm-604").click();
    await new Promise((resolve) => setTimeout(resolve, 250));
    if ((await app.getByTestId("message-604").count()) !== 0) {
      throw new Error("deleted message is still visible");
    }
  }

  console.log("live window automation passed: guild, channel, home, DM, reconnect, send, reply, reaction, edit, delete, settings, markdown, image attachment, code block");
} finally {
  await app?.close();
  await rm(dir, { recursive: true, force: true });
}
