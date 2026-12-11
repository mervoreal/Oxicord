// Spawns the offline Rust JSONL sidecar (`crates/oxicord-native-bridge`) and
// exposes it through the same SessionBridge the fixture bridge uses. The
// sidecar owns the store, reads a local fixture and writes whole-state
// snapshots. This file only moves JSON lines over the child process pipes; it
// never opens a socket, reads a credential or issues a write command.

import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { existsSync } from "node:fs";
import { createInterface } from "node:readline";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  CHANNEL_VOICE,
  emptySnapshot,
  type BridgeCapabilities,
  type SessionBridge,
  type SettingsView,
  type Snapshot
} from "./types.ts";

interface BridgeErrorBody {
  code: string;
  message: string;
}

interface BridgeResponse {
  id: number | null;
  protocol: number;
  ok: boolean;
  snapshot?: Snapshot;
  error?: BridgeErrorBody;
  closing?: boolean;
  settings?: SettingsView;
}

interface PendingRequest {
  resolve: (response: BridgeResponse) => void;
  reject: (error: Error) => void;
  timer: NodeJS.Timeout;
}

export interface RustBridgeOptions {
  /**
   * How long a single request may wait for its response before the promise is
   * rejected. A wedged sidecar must not leave navigation promises unsettled
   * forever.
   */
  requestTimeoutMs?: number;
  /** Binary to run instead of the bundled offline fixture bridge. */
  sidecar?: string;
  /** Arguments for that binary. */
  args?: string[];
  /** Whether the sidecar can serve `loadOlder`. */
  loadOlder?: boolean;
  /** Whether the sidecar accepts `sendMessage`. */
  sendMessages?: boolean;
  /** Shown in the header so local-server state is never labeled as a fixture. */
  sourceLabel?: string;
}

const PROTOCOL_VERSION = 1;
const DEFAULT_REQUEST_TIMEOUT_MS = 10_000;
const DISPOSE_GRACE_MS = 750;
const DISPOSE_KILL_GRACE_MS = 1_500;
const SIDECAR_NAME =
  process.platform === "win32" ? "oxicord-native-bridge.exe" : "oxicord-native-bridge";
const FIXTURE_RELATIVE = "crates/oxicord-native-bridge/examples/demo.jsonl";

function repoRoot(): string {
  // src/lib/rust-bridge.ts -> frontend-native/src/lib -> frontend-native ->
  // repository root. A bundle may not live that deep, so cwd is also checked.
  return fileURLToPath(new URL("../../../", import.meta.url));
}

function candidates(relative: string): string[] {
  const roots = [repoRoot(), process.cwd(), resolve(process.cwd(), "..")];
  return roots.map((root) => resolve(root, relative));
}

function readEnvPath(name: string): string | null {
  const value = process.env[name];
  return value ? resolve(value) : null;
}

function readEnvString(name: string): string | null {
  const value = process.env[name]?.trim();
  return value ? value : null;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function clipFrame(line: string, limit = 160): string {
  const text = line.trim();
  return text.length > limit ? `${text.slice(0, limit)}...` : text;
}

function readErrorBody(value: unknown): BridgeErrorBody {
  if (!isRecord(value)) {
    return { code: "bridgeError", message: "The Rust bridge reported an error." };
  }
  return {
    code: typeof value.code === "string" ? value.code : "bridgeError",
    message:
      typeof value.message === "string"
        ? value.message
        : "The Rust bridge reported an error."
  };
}

function findSidecar(): string {
  const fromEnv = readEnvPath("OXICORD_NATIVE_BRIDGE");
  if (fromEnv) return fromEnv;

  const found = candidates(`target/debug/${SIDECAR_NAME}`)
    .concat(candidates(`target/release/${SIDECAR_NAME}`))
    .find(existsSync);
  if (found) return found;

  throw new Error(
    `Rust sidecar not found. Build it with "cargo build -p oxicord-native-bridge" ` +
      `or set OXICORD_NATIVE_BRIDGE to the binary path.`
  );
}

function findFixture(): string {
  const fromEnv = readEnvPath("OXICORD_NATIVE_FIXTURE");
  if (fromEnv) return fromEnv;

  const found = candidates(FIXTURE_RELATIVE).find(existsSync);
  if (found) return found;

  throw new Error(
    `Rust fixture not found. Set OXICORD_NATIVE_FIXTURE to a JSON Lines fixture path.`
  );
}

function startingSnapshot(): Snapshot {
  return {
    ...emptySnapshot(),
    status: "connecting",
    connection: "rust-sidecar"
  };
}

export class RustBridge implements SessionBridge {
  readonly kind = "rust-jsonl" as const;
  readonly sourceLabel: string;
  readonly capabilities: BridgeCapabilities = {
    sendMessages: false,
    loadOlder: false
  };

  private current: Snapshot = startingSnapshot();
  private readonly listeners = new Set<(snapshot: Snapshot) => void>();
  private readonly pending = new Map<number, PendingRequest>();
  private readonly requestTimeoutMs: number;
  private readonly sidecar: string | null;
  private readonly args: string[] | null;
  private child: ChildProcessWithoutNullStreams | null = null;
  private stderr = "";
  private nextId = 0;
  private lastAppliedId = -1;
  private lastRevision = -1;
  private started = false;
  private closing = false;
  private disposed = false;
  private failed = false;
  private commanded = false;

  private readonly onProcessExit = (): void => {
    this.killChild();
  };

  constructor(options: RustBridgeOptions = {}) {
    const requested = options.requestTimeoutMs;
    this.requestTimeoutMs =
      typeof requested === "number" && Number.isFinite(requested) && requested > 0
        ? requested
        : DEFAULT_REQUEST_TIMEOUT_MS;
    this.sidecar = options.sidecar ?? null;
    this.args = options.args ?? null;
    this.sourceLabel = options.sourceLabel ?? "RUST FIXTURE";
    if (options.loadOlder) this.capabilities.loadOlder = true;
    if (options.sendMessages) this.capabilities.sendMessages = true;
    process.once("exit", this.onProcessExit);
    void this.start();
  }

  snapshot(): Snapshot {
    return this.current;
  }

  subscribe(listener: (snapshot: Snapshot) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  selectGuild(guildId: string | null): void {
    this.commanded = true;
    void this.requestSnapshot("selectGuild", { guildId }).catch((error: unknown) => {
      // A response error is already in snapshot.error from onLine; a timeout
      // or write failure has to be surfaced here.
      this.reportRequestError(error);
    });
  }

  selectChannel(channelId: string): void {
    this.commanded = true;
    void this.requestSnapshot("selectChannel", { channelId }).catch((error: unknown) => {
      this.reportRequestError(error);
    });
  }

  loadOlder(channelId: string): void {
    if (!this.capabilities.loadOlder) return;
    void this.requestSnapshot("loadOlder", { channelId }).catch((error: unknown) => {
      this.reportRequestError(error);
    });
  }

  sendMessage(channelId: string, content: string, replyTo?: string): void {
    if (!this.capabilities.sendMessages) {
      this.reportError("The offline Rust fixture bridge is read-only; sending is not implemented.");
      return;
    }
    void this.requestSnapshot("sendMessage", { channelId, content, replyTo }).catch((error: unknown) => {
      this.reportRequestError(error);
    });
  }

  async dispose(): Promise<void> {
    if (this.disposed) return;
    this.disposed = true;
    this.closing = true;
    process.off("exit", this.onProcessExit);
    this.rejectPending(new Error("The Rust bridge was disposed."));

    const child = this.child;
    if (!child || child.exitCode !== null || child.signalCode !== null) return;

    const exited = new Promise<void>((resolveExit) => {
      // Check again inside the executor: a child that died between the guard
      // above and this listener would otherwise never resolve dispose().
      if (child.exitCode !== null || child.signalCode !== null) {
        resolveExit();
        return;
      }
      child.once("exit", () => resolveExit());
    });

    try {
      child.stdin.write(`${JSON.stringify({ id: ++this.nextId, command: "quit" })}\n`);
      child.stdin.end();
    } catch {
      // A dead pipe is fine; the kill below finishes the job.
    }

    const terminate = setTimeout(() => {
      if (child.exitCode === null && child.signalCode === null) this.killChild();
    }, DISPOSE_GRACE_MS);
    terminate.unref();

    const force = setTimeout(() => {
      if (child.exitCode === null && child.signalCode === null) this.killChild("SIGKILL");
    }, DISPOSE_GRACE_MS + DISPOSE_KILL_GRACE_MS);
    force.unref();

    await exited;
    clearTimeout(terminate);
    clearTimeout(force);
  }

  private async start(): Promise<void> {
    if (this.started) return;
    this.started = true;

    try {
      const binary = this.sidecar ?? findSidecar();
      const args = this.args ?? ["--fixture", findFixture()];
      this.child = spawn(binary, args, {
        stdio: ["pipe", "pipe", "pipe"],
        windowsHide: true
      });
      this.attach(this.child);
    } catch (error) {
      this.fail(error);
      return;
    }

    try {
      const initial = await this.requestSnapshot("snapshot", {});
      await this.bootstrap(initial);
    } catch (error) {
      this.fail(error);
    }
  }

  async getSettings(): Promise<SettingsView | null> {
    const response = await this.send("getSettings", {});
    const raw = response.settings as Record<string, unknown> | undefined;
    if (!raw) return null;
    return {
      showMembers: Boolean(raw.showMembers ?? raw.show_members ?? true),
      desktopNotifications: Boolean(raw.desktopNotifications ?? raw.desktop_notifications ?? true),
      inputVolume: Number(raw.inputVolume ?? raw.input_volume ?? 100),
      noiseSuppression: Boolean(raw.noiseSuppression ?? raw.noise_suppression ?? false),
      pushToTalk: Boolean(raw.pushToTalk ?? raw.push_to_talk ?? false),
      pushToTalkKey: String(raw.pushToTalkKey ?? raw.push_to_talk_key ?? "")
    };
  }

  async saveSettings(settings: SettingsView): Promise<boolean> {
    const response = await this.send("saveSettings", {
      settings: {
        show_members: settings.showMembers,
        desktop_notifications: settings.desktopNotifications,
        input_volume: settings.inputVolume,
        noise_suppression: settings.noiseSuppression,
        push_to_talk: settings.pushToTalk,
        push_to_talk_key: settings.pushToTalkKey
      }
    });
    return response.ok;
  }

  editMessage(channelId: string, messageId: string, content: string): void {
    if (!this.capabilities.sendMessages) return;
    void this.requestSnapshot("editMessage", { channelId, messageId, content }).catch((error: unknown) => {
      this.reportRequestError(error);
    });
  }

  deleteMessage(channelId: string, messageId: string): void {
    if (!this.capabilities.sendMessages) return;
    void this.requestSnapshot("deleteMessage", { channelId, messageId }).catch((error: unknown) => {
      this.reportRequestError(error);
    });
  }

  react(channelId: string, messageId: string, emoji: string): void {
    if (!this.capabilities.sendMessages) return;
    void this.requestSnapshot("react", { channelId, messageId, emoji }).catch((error: unknown) => {
      this.reportRequestError(error);
    });
  }

  private attach(child: ChildProcessWithoutNullStreams): void {
    child.stdout.setEncoding("utf8");
    createInterface({ input: child.stdout }).on("line", (line) => {
      this.onLine(line);
    });

    child.stderr.setEncoding("utf8");
    child.stderr.on("data", (chunk: string) => {
      this.stderr = `${this.stderr}${chunk}`.slice(-4000);
      for (const line of chunk.split("\n")) {
        if (line.trim()) console.error(`[rust-bridge] ${line.trim()}`);
      }
    });

    // Stream errors must not become uncaught 'error' events. A write failure
    // means the child is gone, so it takes the same failure path as an exit.
    child.stdin.on("error", (error) => {
      this.fail(error);
    });
    child.stdout.on("error", (error) => {
      this.fail(error);
    });
    child.stderr.on("error", () => {
      // Diagnostics only; losing stderr does not change the protocol.
    });

    child.on("error", (error) => {
      this.fail(error);
    });

    // 'close' (not 'exit') is the failure point: it fires after stdout has
    // been drained, so a final response line without a trailing newline is
    // still parsed before the bridge reports that the sidecar exited.
    child.on("close", (code, signal) => {
      this.onExit(code, signal);
    });
  }

  /** Open the first guild and text channel once, so the demo lands on a chat. */
  private async bootstrap(initial: Snapshot): Promise<void> {
    if (initial.status !== "ready" || initial.selected || this.commanded) return;

    let snapshot = initial;
    if (!snapshot.selectedGuild) {
      const guild = snapshot.guilds[0];
      if (!guild) return;
      snapshot = await this.requestSnapshot("selectGuild", { guildId: guild.id });
      if (this.commanded) return;
    }

    if (!snapshot.selected && snapshot.selectedGuild) {
      const row = snapshot.channels
        .flatMap((group) => group.channels)
        .find((channel) => channel.kind !== CHANNEL_VOICE);
      if (row) await this.requestSnapshot("selectChannel", { channelId: row.id });
    }
  }

  private requestSnapshot(
    command: string,
    fields: Record<string, unknown>
  ): Promise<Snapshot> {
    return this.send(command, fields).then((response) => {
      if (!response.ok) {
        const code = response.error?.code ?? "bridgeError";
        const message = response.error?.message ?? `The Rust bridge rejected ${command}.`;
        throw new Error(`${code}: ${message}`);
      }
      if (!response.snapshot) {
        throw new Error(`The Rust bridge returned no snapshot for ${command}.`);
      }
      return response.snapshot;
    });
  }

  private send(command: string, fields: Record<string, unknown>): Promise<BridgeResponse> {
    const child = this.child;
    if (!child || this.disposed || this.failed || child.exitCode !== null) {
      return Promise.reject(new Error("The Rust sidecar is not running."));
    }

    const id = ++this.nextId;
    const line = `${JSON.stringify({ id, command, ...fields })}\n`;

    return new Promise<BridgeResponse>((resolveRequest, rejectRequest) => {
      const timer = setTimeout(() => {
        if (!this.pending.delete(id)) return;
        rejectRequest(
          new Error(
            `Rust bridge request "${command}" timed out after ${this.requestTimeoutMs} ms.`
          )
        );
      }, this.requestTimeoutMs);
      timer.unref();

      this.pending.set(id, { resolve: resolveRequest, reject: rejectRequest, timer });

      const failWrite = (error: Error): void => {
        const pending = this.pending.get(id);
        if (!pending) return;
        this.pending.delete(id);
        clearTimeout(pending.timer);
        rejectRequest(error);
      };

      try {
        child.stdin.write(line, (error) => {
          if (error) failWrite(error);
        });
      } catch (error) {
        failWrite(error instanceof Error ? error : new Error(String(error)));
      }
    });
  }

  private onLine(line: string): void {
    if (this.disposed || this.failed || !line.trim()) return;

    let parsed: unknown;
    try {
      parsed = JSON.parse(line);
    } catch (error) {
      this.reportError(`Rust bridge sent invalid JSON: ${errorText(error)}`);
      return;
    }

    if (!isRecord(parsed)) {
      this.reportError(`Rust bridge sent a non-object frame: ${clipFrame(line)}`);
      return;
    }

    if (typeof parsed.protocol !== "number") {
      this.reportError(`Rust bridge sent a frame without a protocol: ${clipFrame(line)}`);
      return;
    }

    if (parsed.protocol !== PROTOCOL_VERSION) {
      this.fail(new Error(`Unsupported Rust bridge protocol ${String(parsed.protocol)}.`));
      return;
    }

    if (typeof parsed.event === "string") {
      this.onPush(parsed);
      return;
    }

    let id: number | null = null;
    if (parsed.id !== undefined && parsed.id !== null) {
      if (typeof parsed.id !== "number" || !Number.isSafeInteger(parsed.id) || parsed.id < 0) {
        this.reportError(`Rust bridge sent a response with an invalid id: ${clipFrame(line)}`);
        return;
      }
      id = parsed.id;
    }

    const snapshot = isRecord(parsed.snapshot)
      ? (parsed.snapshot as unknown as Snapshot)
      : null;
    if (parsed.snapshot !== undefined && parsed.snapshot !== null && snapshot === null) {
      this.reportError(`Rust bridge sent a non-object snapshot for response ${String(id)}.`);
    }

    const response: BridgeResponse = {
      id,
      protocol: PROTOCOL_VERSION,
      ok: parsed.ok === true
    };
    if (snapshot) response.snapshot = snapshot;
    if (parsed.error !== undefined && parsed.error !== null) {
      response.error = readErrorBody(parsed.error);
    }
    if (parsed.closing === true) response.closing = true;
    if (isRecord(parsed.settings)) response.settings = parsed.settings as unknown as SettingsView;

    // Whole-state snapshots are ordered by revision when the host supplies one,
    // falling back to the request id for the older offline protocol. A response
    // that arrives late can never move the UI backwards over newer state.
    const revision =
      typeof parsed.revision === "number" && Number.isSafeInteger(parsed.revision) && parsed.revision >= 0
        ? parsed.revision
        : null;
    if (response.snapshot) {
      const newer =
        revision !== null
          ? revision >= this.lastRevision
          : id === null || id > this.lastAppliedId;
      if (newer) {
        if (revision !== null) this.lastRevision = revision;
        if (id !== null) this.lastAppliedId = id;
        this.applySnapshot(response.snapshot);
      }
    }

    if (response.error) {
      this.reportError(`${response.error.code}: ${response.error.message}`);
    }
    if (response.closing) {
      this.closing = true;
    }

    if (id !== null) {
      const pending = this.pending.get(id);
      if (pending) {
        this.pending.delete(id);
        clearTimeout(pending.timer);
        pending.resolve(response);
      }
    }
  }

  private onPush(frame: Record<string, unknown>): void {
    if (frame.event === "snapshot") {
      if (!isRecord(frame.snapshot)) {
        this.reportError("Rust bridge sent a push snapshot that is not an object.");
        return;
      }
      const revision =
        typeof frame.revision === "number" &&
        Number.isSafeInteger(frame.revision) &&
        frame.revision >= 0
          ? frame.revision
          : null;
      if (revision !== null) {
        if (revision < this.lastRevision) return;
        this.lastRevision = revision;
      }
      const snapshot = frame.snapshot as unknown as Snapshot;
      this.applySnapshot(snapshot);
      if (!this.commanded && snapshot.status === "ready" && !snapshot.selected) {
        void this.bootstrap(snapshot).catch((error: unknown) => this.reportRequestError(error));
      }
      return;
    }
    if (frame.event === "notice" && typeof frame.message === "string") {
      this.reportError(frame.message);
    }
  }

  private applySnapshot(snapshot: Snapshot): void {
    if (this.disposed) return;
    this.current = snapshot;
    this.notify();
  }

  private reportRequestError(error: unknown): void {
    if (this.disposed || this.failed) return;
    this.reportError(errorText(error));
  }

  private reportError(message: string): void {
    if (this.disposed || this.failed) return;
    if (this.current.error === message) return;
    this.current = { ...this.current, error: message };
    this.notify();
  }

  private fail(error: unknown): void {
    if (this.disposed || this.failed) return;
    this.failed = true;
    process.off("exit", this.onProcessExit);

    const message = errorText(error);
    const detail = this.stderr.trim();
    this.current = {
      ...this.current,
      status: "failed",
      connection: "rust-sidecar",
      error: detail ? `${message} (${detail})` : message
    };
    this.rejectPending(new Error(message));
    this.notify();
    this.killChild();
  }

  private onExit(code: number | null, signal: NodeJS.Signals | null): void {
    if (this.closing || this.disposed || this.failed) return;
    this.failed = true;
    process.off("exit", this.onProcessExit);

    const reason = signal ? `signal ${signal}` : `code ${code ?? "unknown"}`;
    const detail = this.stderr.trim();
    this.current = {
      ...this.current,
      status: "failed",
      connection: "rust-sidecar",
      error: detail
        ? `Rust sidecar exited (${reason}): ${detail}`
        : `Rust sidecar exited (${reason}).`
    };
    this.rejectPending(new Error(`Rust sidecar exited (${reason}).`));
    this.notify();
  }

  private rejectPending(error: Error): void {
    for (const pending of this.pending.values()) {
      clearTimeout(pending.timer);
      pending.reject(error);
    }
    this.pending.clear();
  }

  private killChild(signal: NodeJS.Signals = "SIGTERM"): void {
    try {
      this.child?.kill(signal);
    } catch {
      // Already gone.
    }
  }

  private notify(): void {
    for (const listener of [...this.listeners]) {
      try {
        listener(this.current);
      } catch (error) {
        console.error("[rust-bridge] snapshot listener failed:", error);
      }
    }
  }
}

export function createRustBridge(options: RustBridgeOptions = {}): RustBridge {
  return new RustBridge(options);
}

/**
 * The executor-backed host. It starts with live sign-in disabled unless
 * `live` is explicitly true; without a login command it stays empty.
 */
export function createHostBridge(live = false): RustBridge {
  const fromEnv = readEnvPath("OXICORD_NATIVE_HOST");
  const sidecar =
    fromEnv ??
    candidates(process.platform === "win32" ? "target/debug/oxicord-native-host.exe" : "target/debug/oxicord-native-host").find(
      existsSync
    );
  if (!sidecar) {
    throw new Error(
      'Native host not found. Build it with "cargo build -p oxicord-native-host" or set OXICORD_NATIVE_HOST.'
    );
  }
  const script = readEnvPath("OXICORD_NATIVE_SCRIPT");
  const local = readEnvString("OXICORD_NATIVE_LOCAL_URL");
  if (local) {
    const token = readEnvString("OXICORD_NATIVE_LOCAL_TOKEN");
    return new RustBridge({
      sidecar,
      args: token ? ["--local", local, "--token", token] : ["--local", local],
      loadOlder: true,
      sendMessages: true,
      sourceLabel: "OXICORD SERVER"
    });
  }
  return new RustBridge({
    sidecar,
    args: script
      ? ["--script", script]
      : live
        ? ["--live"]
        : ["--fixture", findFixture()],
    loadOlder: live || script !== null,
    sendMessages: true
  });
}
