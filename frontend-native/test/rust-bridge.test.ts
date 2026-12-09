// Integration test against the real offline Rust JSONL sidecar. It spawns the
// binary built from crates/oxicord-native-bridge, drives navigation and checks
// the projected snapshots. No network, credentials or write commands.
//
// The second half runs tiny local fake sidecars (written into a temp directory)
// to exercise transport failure modes the real fixture never produces: an
// unanswered request, out-of-order responses, malformed frames, a child that
// exits mid-request and dispose with a request in flight.
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  createRustBridge,
  type RustBridge,
  type RustBridgeOptions
} from "../src/lib/rust-bridge.ts";

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function waitFor(
  bridge: RustBridge,
  predicate: () => boolean,
  label: string,
  timeoutMs = 8000
): Promise<void> {
  const started = Date.now();
  while (!predicate()) {
    if (Date.now() - started > timeoutMs) {
      throw new Error(
        `timed out waiting for ${label}; last snapshot: ${JSON.stringify(bridge.snapshot()).slice(0, 1200)}`
      );
    }
    await delay(25);
  }
}

async function runRealSidecarTest(): Promise<string> {
  const bridge = createRustBridge();

  try {
    await waitFor(
      bridge,
      () => bridge.snapshot().status === "ready" && bridge.snapshot().selected?.id === "11",
      "initial guild and channel selection"
    );

    const initial = bridge.snapshot();
    assert.equal(bridge.kind, "rust-jsonl");
    assert.equal(bridge.capabilities.sendMessages, false);
    assert.equal(initial.connection, "fixture");
    assert.equal(initial.selectedGuild, "100");
    assert.equal(initial.guilds[0]?.name, "Fixture Lab");
    assert.equal(initial.selected?.name, "general");
    assert.equal(initial.selected?.messages[0]?.content, "first offline fixture message");
    assert.equal(initial.selected?.messages[1]?.authorName, "Amazing Grace");

    bridge.selectChannel("12");
    await waitFor(bridge, () => bridge.snapshot().selected?.id === "12", "selectChannel offtopic");
    assert.equal(
      bridge.snapshot().selected?.messages[0]?.content,
      "a live style fixture message with no history page"
    );

    bridge.selectGuild(null);
    await waitFor(
      bridge,
      () => bridge.snapshot().selectedGuild === null && bridge.snapshot().selected === null,
      "DM home"
    );
    assert.equal(bridge.snapshot().dms[0]?.name, "Ada");

    bridge.selectChannel("50");
    await waitFor(bridge, () => bridge.snapshot().selected?.id === "50", "select DM");
    const dm = bridge.snapshot().selected;
    assert.equal(dm?.name, "Ada");
    assert.equal(dm?.messages[0]?.content, "a direct message that never touched the network");

    const messageCount = dm?.messages.length ?? 0;
    bridge.sendMessage("50", "this must not leave the app");
    assert.equal(bridge.snapshot().selected?.messages.length, messageCount);
    assert.match(bridge.snapshot().error ?? "", /read-only/i);

    bridge.selectChannel("999");
    await waitFor(
      bridge,
      () => (bridge.snapshot().error ?? "").includes("unknownChannel"),
      "unknown channel error"
    );
    assert.equal(bridge.snapshot().selected?.id, "50", "a rejected selection keeps the open DM");

    bridge.selectChannel("11");
    await waitFor(
      bridge,
      () => bridge.snapshot().selected?.id === "11" && bridge.snapshot().error === null,
      "recovery after a rejected selection"
    );

    // Three navigations without waiting: the sidecar answers in order and the
    // last intent must win without leaving pending requests behind.
    bridge.selectChannel("12");
    bridge.selectChannel("11");
    bridge.selectChannel("12");
    await waitFor(
      bridge,
      () => bridge.snapshot().selected?.id === "12" && bridge.snapshot().error === null,
      "a burst of navigation settles on the last channel"
    );

    return `${initial.guilds.length} guild, ${initial.dms.length} DM, async navigation and read-only guard`;
  } finally {
    await bridge.dispose();
  }
}

type FakeMode =
  | "stall"
  | "out-of-order"
  | "framing"
  | "no-newline"
  | "exit-after-request"
  | "exit-on-navigation"
  | "protocol-mismatch"
  | "push";

function fakeSidecarSource(mode: FakeMode): string {
  return `#!${process.execPath}
import fs from "node:fs";
import readline from "node:readline";

const MODE = ${JSON.stringify(mode)};
const INITIAL = "11";
let navCount = 0;

function snapshot(selectedId) {
  return {
    status: "ready",
    connection: "fixture",
    error: null,
    me: null,
    selectedGuild: "100",
    guilds: [],
    channels: [],
    dms: [],
    selected:
      selectedId === null
        ? null
        : {
            id: selectedId,
            name: "channel-" + selectedId,
            topic: null,
            guildId: "100",
            kind: 0,
            canSend: false,
            hasMore: false,
            loading: false,
            recipients: [],
            messages: []
          },
    members: [],
    memberListLoaded: false
  };
}

function writeLine(payload) {
  process.stdout.write(JSON.stringify(payload) + "\\n");
}

const lines = readline.createInterface({ input: process.stdin });
lines.on("line", (line) => {
  let request;
  try {
    request = JSON.parse(line);
  } catch {
    return;
  }
  const id = request.id === undefined ? null : request.id;

  if (request.command === "quit") {
    writeLine({ id, protocol: 1, ok: true, closing: true });
    process.exit(0);
  }

  if (MODE === "exit-after-request") {
    fs.writeSync(2, "boom from the fake sidecar\\n");
    process.exit(7);
  }

  if (MODE === "protocol-mismatch") {
    process.stdout.write(JSON.stringify({ id, protocol: 99, ok: true }) + "\\n");
    return;
  }

  if (MODE === "exit-on-navigation" && request.command !== "snapshot") {
    setTimeout(() => {
      fs.writeSync(2, "fake navigation crash\\n");
      process.exit(9);
    }, 40);
    return;
  }

  if (MODE === "framing") {
    process.stdout.write("not a json frame\\n");
    process.stdout.write("[1,2,3]\\n");
    process.stdout.write(
      JSON.stringify({ id, protocol: 1, ok: true, snapshot: snapshot(INITIAL) }) + "\\r\\n"
    );
    return;
  }

  if (MODE === "no-newline") {
    process.stdout.write(
      JSON.stringify({ id, protocol: 1, ok: true, snapshot: snapshot(INITIAL) })
    );
    process.exit(0);
  }

  if (request.command === "snapshot" && MODE === "push") {
    writeLine({ id, protocol: 1, ok: true, snapshot: snapshot(INITIAL), revision: 1 });
    setTimeout(() => {
      writeLine({ event: "snapshot", protocol: 1, revision: 3, snapshot: snapshot("77") });
      writeLine({ event: "snapshot", protocol: 1, revision: 2, snapshot: snapshot("88") });
    }, 60);
    return;
  }

  if (request.command === "snapshot") {
    writeLine({ id, protocol: 1, ok: true, snapshot: snapshot(INITIAL) });
    return;
  }

  if (MODE === "stall") return;

  if (MODE === "out-of-order" && request.command === "selectChannel") {
    navCount += 1;
    const channelId = request.channelId;
    const respond = () => {
      writeLine({ id, protocol: 1, ok: true, snapshot: snapshot(channelId) });
    };
    // Answer the first navigation after the second one, so its older snapshot
    // arrives late.
    if (navCount === 1) setTimeout(respond, 200);
    else respond();
    return;
  }

  const selectedId = request.command === "selectChannel" ? request.channelId : INITIAL;
  writeLine({ id, protocol: 1, ok: true, snapshot: snapshot(selectedId) });
});
`;
}

async function withFakeBridge(
  mode: FakeMode,
  options: RustBridgeOptions,
  run: (bridge: RustBridge) => Promise<void>
): Promise<void> {
  const directory = await mkdtemp(join(tmpdir(), "oxicord-rust-bridge-"));
  const binary = join(directory, "fake-sidecar.mjs");
  await writeFile(binary, fakeSidecarSource(mode), { mode: 0o755 });

  const previousBinary = process.env.OXICORD_NATIVE_BRIDGE;
  const previousFixture = process.env.OXICORD_NATIVE_FIXTURE;
  process.env.OXICORD_NATIVE_BRIDGE = binary;
  process.env.OXICORD_NATIVE_FIXTURE = join(directory, "fixture.jsonl");

  const bridge = createRustBridge(options);
  try {
    await run(bridge);
  } finally {
    try {
      await bridge.dispose();
    } finally {
      if (previousBinary === undefined) delete process.env.OXICORD_NATIVE_BRIDGE;
      else process.env.OXICORD_NATIVE_BRIDGE = previousBinary;
      if (previousFixture === undefined) delete process.env.OXICORD_NATIVE_FIXTURE;
      else process.env.OXICORD_NATIVE_FIXTURE = previousFixture;
      await rm(directory, { recursive: true, force: true });
    }
  }
}

async function runFakeSidecarTests(): Promise<string[]> {
  const covered: string[] = [];

  await withFakeBridge("stall", { requestTimeoutMs: 250 }, async (bridge) => {
    await waitFor(
      bridge,
      () => bridge.snapshot().status === "ready" && bridge.snapshot().selected?.id === "11",
      "fake sidecar ready"
    );

    bridge.selectChannel("50");
    await waitFor(
      bridge,
      () => (bridge.snapshot().error ?? "").includes("timed out"),
      "pending request timeout"
    );
    assert.equal(bridge.snapshot().status, "ready", "a navigation timeout does not kill the bridge");
    assert.equal(bridge.snapshot().selected?.id, "11", "the open channel is unchanged");
  });
  covered.push("pending timeout");

  await withFakeBridge("out-of-order", { requestTimeoutMs: 3000 }, async (bridge) => {
    await waitFor(
      bridge,
      () => bridge.snapshot().status === "ready" && bridge.snapshot().selected?.id === "11",
      "fake sidecar ready"
    );

    bridge.selectChannel("12");
    bridge.selectChannel("50");
    await waitFor(
      bridge,
      () => bridge.snapshot().selected?.id === "50",
      "second navigation applied"
    );
    await delay(350);
    assert.equal(
      bridge.snapshot().selected?.id,
      "50",
      "a late response must not overwrite newer navigation"
    );
    assert.equal(bridge.snapshot().error, null);
  });
  covered.push("out-of-order navigation");

  await withFakeBridge("push", { requestTimeoutMs: 2000 }, async (bridge) => {
    await waitFor(
      bridge,
      () => bridge.snapshot().status === "ready" && bridge.snapshot().selected?.id === "77",
      "push snapshot applied"
    );
    await delay(150);
    assert.equal(
      bridge.snapshot().selected?.id,
      "77",
      "an older push revision must not replace newer state"
    );
    assert.equal(bridge.snapshot().error, null);
  });
  covered.push("revisioned push snapshots");

  await withFakeBridge("framing", { requestTimeoutMs: 2000 }, async (bridge) => {
    await waitFor(
      bridge,
      () => bridge.snapshot().status === "ready" && bridge.snapshot().selected?.id === "11",
      "recovery after malformed frames"
    );
    assert.equal(bridge.snapshot().error, null);
  });
  covered.push("response framing");

  await withFakeBridge("no-newline", { requestTimeoutMs: 2000 }, async (bridge) => {
    await waitFor(
      bridge,
      () => bridge.snapshot().status === "failed",
      "sidecar exit after a newline-less final frame"
    );
    assert.equal(
      bridge.snapshot().selected?.id,
      "11",
      "the final frame without a trailing newline is still applied"
    );
    assert.match(bridge.snapshot().error ?? "", /code 0/);
  });
  covered.push("newline-less final frame");

  await withFakeBridge("exit-after-request", { requestTimeoutMs: 2000 }, async (bridge) => {
    await waitFor(bridge, () => bridge.snapshot().status === "failed", "child failure");
    assert.match(bridge.snapshot().error ?? "", /code 7/);
    assert.match(bridge.snapshot().error ?? "", /boom from the fake sidecar/);
  });
  covered.push("child failure cleanup");

  await withFakeBridge("protocol-mismatch", { requestTimeoutMs: 2000 }, async (bridge) => {
    await waitFor(bridge, () => bridge.snapshot().status === "failed", "protocol mismatch");
    assert.match(bridge.snapshot().error ?? "", /protocol 99/);
  });
  covered.push("protocol mismatch");

  await withFakeBridge("exit-on-navigation", { requestTimeoutMs: 2000 }, async (bridge) => {
    await waitFor(
      bridge,
      () => bridge.snapshot().status === "ready" && bridge.snapshot().selected?.id === "11",
      "ready before the child exits"
    );

    bridge.selectChannel("50");
    await waitFor(
      bridge,
      () => bridge.snapshot().status === "failed",
      "pending request rejection when the child exits"
    );
    assert.match(bridge.snapshot().error ?? "", /code 9/);
    assert.equal(bridge.snapshot().selected?.id, "11");
  });
  covered.push("pending rejection on exit");

  await withFakeBridge("stall", { requestTimeoutMs: 10_000 }, async (bridge) => {
    await waitFor(
      bridge,
      () => bridge.snapshot().status === "ready" && bridge.snapshot().selected?.id === "11",
      "fake sidecar ready before dispose"
    );

    bridge.selectChannel("50");
    const started = Date.now();
    await bridge.dispose();
    const elapsed = Date.now() - started;
    assert.ok(elapsed < 3000, `dispose took ${elapsed} ms with a request in flight`);
    assert.equal(bridge.snapshot().status, "ready");
    assert.equal(bridge.snapshot().error, null);

    // Commands after dispose are ignored by the bridge, not thrown into a
    // timer or an unhandled rejection.
    bridge.selectChannel("12");
    await delay(250);
    assert.equal(bridge.snapshot().error, null);
  });
  covered.push("dispose with a pending request");

  return covered;
}

const realSummary = await runRealSidecarTest();
const fakeSummary =
  process.platform === "win32"
    ? ["fake sidecar failure tests skipped on win32"]
    : await runFakeSidecarTests();

console.log(
  `Rust JSONL bridge tests passed: ${realSummary}; ${fakeSummary.join(", ")}`
);
