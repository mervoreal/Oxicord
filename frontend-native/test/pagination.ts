import { launch } from "gpuix-svelte/automation";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

// Prepending a page must not move the row the reader is looking at. The page is
// scrolled a little way up from the bottom first: at the bottom, clamping hides
// an anchor error. The baseline is only trusted once two reads agree, rather
// than after a fixed "layout should be done by now" sleep.
const dir = await mkdtemp(join(process.env.TMPDIR ?? tmpdir(), "oxicord-pagination-"));
const fixture = join(dir, "stress.jsonl");
const demo = await readFile("../crates/oxicord-native-bridge/examples/demo.jsonl", "utf8");
const ready = demo.split("\n").find((line) => line.includes('"READY"'))!;
const count = Number(process.env.OXICORD_STRESS_COUNT ?? 1200);
const variable = process.env.OXICORD_STRESS_VARIABLE === "1";
const messages = Array.from({ length: count }, (_, index) => ({
  id: String(1000 + index), channel_id: "11", guild_id: "100",
  author: { id: "2", username: "ada", global_name: "Ada" },
  content: variable && index % 7 === 0
    ? `stress message ${1000 + index}\nsecond line with more words to wrap across the message body\nthird line`
    : `stress message ${1000 + index}`,
  timestamp: new Date(Date.UTC(2026, 11, 10, 12, 0, index)).toISOString()
}));
await writeFile(fixture, `${ready}\n${JSON.stringify({ event: "HISTORY", data: { channelId: "11", messages } })}\n`);

type Node = { id: number; testId?: string; children?: Node[] };
function find(node: Node | null, testId: string): Node | null {
  if (!node) return null;
  if (node.testId === testId) return node;
  for (const child of node.children ?? []) {
    const hit = find(child, testId);
    if (hit) return hit;
  }
  return null;
}
function rows(node: Node | null): number {
  if (!node) return 0;
  let total = /^message-\d+$/.test(node.testId ?? "") ? 1 : 0;
  for (const child of node.children ?? []) total += rows(child);
  return total;
}
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const app = await launch({
  entry: "app.ts", bun: true,
  env: { OXICORD_BRIDGE: "host", OXICORD_NATIVE_SCRIPT: fixture, OXICORD_NATIVE_FIXTURE: fixture }
});
try {
  const newest = String(1000 + count - 1);
  const older = String(1000 + count - 100);
  await app.getByTestId(`message-${newest}`).waitFor();
  await app.getByTestId("load-older").waitFor();

  const tree = async () => {
    const { tree } = (await app.call("getTree", {})) as unknown as { tree: Node | null };
    return tree;
  };
  const column = find(await tree(), "message-scroller");
  if (!column) throw new Error("message scroller is missing");
  const offset = async () => {
    const result = (await app.call("getScrollOffset", { elementId: column.id })) as { offset: number[] | null };
    return result.offset?.[1] ?? null;
  };
  // The reconnect banner moves the whole chat pane, not the timeline inside it.
  // Anchor in the scroller's own coordinates so that shift is not counted as a
  // prepend jump.
  const relative = async (id: string) => {
    const bounds = await app.getByTestId(`message-${id}`).bounds();
    const edge = (await app.call("getBounds", { elementId: column.id })) as {
      bounds: { y: number } | null;
    };
    if (!edge.bounds) throw new Error("message scroller has no bounds");
    return bounds.y - edge.bounds.y;
  };

  // The first follow-to-bottom can land before every row has its final height.
  for (let attempt = 0; attempt < 50; attempt++) {
    const first = await offset();
    await sleep(80);
    if (first !== null && first === (await offset())) break;
    if (attempt === 49) throw new Error("the initial scroll never settled");
  }

  const current = await offset();
  if (current === null) throw new Error("message scroller has no scroll offset");
  const target = current + 600; // move 600px up from the bottom
  await app.call("scrollTo", { elementId: column.id, x: 0, y: target });
  for (let attempt = 0; attempt < 50; attempt++) {
    if ((await offset()) === target) break;
    await sleep(80);
    if (attempt === 49) throw new Error("scrollTo did not reach its target");
  }

  // Pick a row comfortably inside the viewport, not one clipped by the top.
  let anchorId = "";
  let before = 0;
  for (let offsetFromNewest = 0; offsetFromNewest < 50 && !anchorId; offsetFromNewest++) {
    const id = String(1000 + count - 1 - offsetFromNewest);
    const bounds = await app.getByTestId(`message-${id}`).bounds();
    if (bounds.y >= 120 && bounds.y <= 520) {
      anchorId = id;
      before = await relative(id);
      // Trust the baseline only after two reads agree; the first rows can still
      // be settling when waitFor() returns.
      for (let attempt = 0; attempt < 20; attempt++) {
        await sleep(80);
        const again = await relative(id);
        if (Math.abs(again - before) <= 0.5) break;
        before = again;
        if (attempt === 19) throw new Error(`baseline for ${id} never settled`);
      }
    }
  }
  if (!anchorId) throw new Error("no message was visible after scrolling up");

  const beforeRows = rows(await tree());
  const clickedAt = Date.now();
  await app.getByTestId("load-older").click();

  // Watch the anchor rather than sleeping a fixed time: a late reflow that moves
  // it is exactly what this test is for. Hold the observation open for a moment
  // after the click so an early stable read cannot hide a later correction.
  let after = before;
  let stable = 0;
  for (let attempt = 0; attempt < 60; attempt++) {
    await sleep(100);
    const now = await relative(anchorId);
    if (Math.abs(now - after) <= 0.5) stable += 1;
    else stable = 0;
    after = now;
    if (stable >= 3 && Date.now() - clickedAt >= 700) break;
    if (attempt === 59) throw new Error(`message ${anchorId} never stopped moving`);
  }
  const moved = after - before;
  if (Math.abs(moved) > 2) {
    throw new Error(`prepend moved ${anchorId} by ${moved}px`);
  }

  await app.getByTestId(`message-${older}`).waitFor();
  const duplicate = await app.getByTestId(`message-${newest}`).count();
  if (duplicate !== 1) throw new Error(`duplicate rows: ${duplicate}`);

  const afterRows = rows(await tree());
  if (afterRows <= beforeRows) throw new Error(`no older rows mounted: ${beforeRows} -> ${afterRows}`);
  if (afterRows > beforeRows + 100) throw new Error(`prepend mounted ${afterRows - beforeRows} rows`);

  console.log(
    `pagination passed: ${count} messages${variable ? " (variable heights)" : ""}, older page loaded, ` +
    `no duplicate, anchor ${anchorId} moved ${moved.toFixed(1)}px, mounted ${beforeRows} -> ${afterRows}`
  );
} finally {
  await app.close();
  await rm(dir, { recursive: true, force: true });
}
