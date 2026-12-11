import { launch } from "gpuix-svelte/automation";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = await mkdtemp(join(process.env.TMPDIR ?? tmpdir(), "oxicord-pagination-"));
const fixture = join(dir, "stress.jsonl");
const demo = await readFile("../crates/oxicord-native-bridge/examples/demo.jsonl", "utf8");
const ready = demo.split("\n").find((line) => line.includes('"READY"'))!;
const count = Number(process.env.OXICORD_STRESS_COUNT ?? 1200);
const messages = Array.from({ length: count }, (_, index) => ({
  id: String(1000 + index), channel_id: "11", guild_id: "100",
  author: { id: "2", username: "ada", global_name: "Ada" },
  content: `stress message ${1000 + index}`,
  timestamp: new Date(Date.UTC(2026, 11, 10, 12, 0, index)).toISOString()
}));
await writeFile(fixture, `${ready}\n${JSON.stringify({ event: "HISTORY", data: { channelId: "11", messages } })}\n`);

const app = await launch({
  entry: "app.ts", bun: true,
  env: { OXICORD_BRIDGE: "host", OXICORD_NATIVE_SCRIPT: fixture, OXICORD_NATIVE_FIXTURE: fixture }
});
try {
  const newest = String(1000 + count - 1);
  const older = String(1000 + count - 100);
  await app.getByTestId(`message-${newest}`).waitFor();
  await app.getByTestId("load-older").waitFor();
  let anchorId = String(1000 + count - 50);
  let before = await app.getByTestId(`message-${anchorId}`).bounds();
  if (before.y < 0 || before.y > 700) {
    let found = false;
    for (let offset = 1; offset < 50; offset++) {
      const id = String(1000 + count - 50 + offset);
      const bounds = await app.getByTestId(`message-${id}`).bounds();
      if (bounds.y >= 0 && bounds.y <= 700) {
        anchorId = id;
        before = bounds;
        found = true;
        break;
      }
    }
    if (!found) throw new Error("no visible message in the initial page");
  }
  await app.getByTestId("load-older").click();
  await new Promise((resolve) => setTimeout(resolve, 6000));
  if (count <= 10000) {
    const after = await app.getByTestId(`message-${anchorId}`).bounds();
    if (Math.abs(after.y - before.y) > 8) {
      throw new Error(`prepend moved ${anchorId} by ${after.y - before.y}px`);
    }
  }
  await app.getByTestId("message-scroller").wheel(0, -600);
  await app.getByTestId(`message-${older}`).waitFor();
  const duplicate = await app.getByTestId(`message-${newest}`).count();
  if (duplicate !== 1) throw new Error(`duplicate rows: ${duplicate}`);
  console.log(`pagination passed: ${count} messages, older page loaded, no duplicate${count <= 10000 ? ", anchor stable" : ""}`);
} finally {
  await app.close();
  await rm(dir, { recursive: true, force: true });
}
