// The real native window against the real local server.
//
// Starts crate `oxicord-server`, registers two accounts over its HTTP API,
// drives the window as the first account, injects a message from the second
// account, then relaunches the window to prove history persisted.
import { launch } from "gpuix-svelte/automation";
import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const root = join(process.cwd(), "..");
const serverBinary = join(root, "target/debug/oxicord-server");
const dataDir = await mkdtemp(join(process.env.TMPDIR ?? tmpdir(), "oxicord-local-ui-"));
const configDir = await mkdtemp(join(process.env.TMPDIR ?? tmpdir(), "oxicord-local-cfg-"));

const server = spawn(
  serverBinary,
  ["--bind", "127.0.0.1:0", "--data-dir", dataDir],
  { cwd: root, stdio: ["ignore", "pipe", "pipe"] }
);
const exited = new Promise<void>((resolve) => server.once("exit", () => resolve()));
const banner = await new Promise<string>((resolve, reject) => {
  let text = "";
  server.stdout.on("data", (chunk: Buffer) => {
    text += chunk.toString();
    if (text.includes("\n")) resolve(text);
  });
  server.once("exit", (code) => reject(new Error(`server exited (${code}): ${text}`)));
});
const base = banner.slice(banner.indexOf("http://")).trim();

async function api(path: string, token?: string, body?: unknown): Promise<any> {
  const response = await fetch(`${base}${path}`, {
    method: body === undefined ? "GET" : "POST",
    headers: {
      ...(body === undefined ? {} : { "content-type": "application/json" }),
      ...(token ? { authorization: `Bearer ${token}` } : {})
    },
    body: body === undefined ? undefined : JSON.stringify(body)
  });
  const payload = await response.json();
  if (!response.ok) throw new Error(`${path} failed: ${response.status} ${JSON.stringify(payload)}`);
  return payload;
}

async function register(name: string): Promise<{ token: string; id: string }> {
  const result = await api("/auth/register", undefined, {
    username: `${name}${Date.now() % 1_000_000}`,
    password: "local-window-password"
  });
  return { token: result.token, id: result.account.id };
}

let app: Awaited<ReturnType<typeof launch>> | undefined;
try {
  const alice = await register("alice");
  const bob = await register("bob");
  const guild = await api("/guilds", alice.token, { name: "Window Guild" });
  const channel = await api(`/guilds/${guild.id}/channels`, alice.token, { name: "general" });
  const invite = await api(`/guilds/${guild.id}/invites`, alice.token, { max_uses: 5 });
  await api(`/invites/${invite.code}/accept`, bob.token, {});

  const payload = Buffer.from(
    JSON.stringify({ v: 1, kind: "text", content: "history before launch" })
  ).toString("base64");
  await api(`/channels/${channel.id}/messages`, bob.token, { nonce: "seed-ui", payload });

  const env = {
    OXICORD_NATIVE_LOCAL_URL: base,
    OXICORD_NATIVE_LOCAL_TOKEN: alice.token,
    OXICORD_CONFIG_DIR: configDir
  };
  app = await launch({ entry: "app.ts", bun: true, env });
  await app.getByText("OXICORD SERVER").waitFor();
  await app.getByTestId(`channel-${channel.id}`).waitFor();
  await app.getByTestId(`channel-${channel.id}`).click();
  await app.getByTestId("composer-input").waitFor();
  await app.getByText("history before launch").waitFor();

  await app.getByTestId("composer-input").fill("hello from the native window");
  await app.getByTestId("composer-send").click();
  await app.getByText("hello from the native window").waitFor();

  const livePayload = Buffer.from(
    JSON.stringify({ v: 1, kind: "text", content: "reply from the second client" })
  ).toString("base64");
  await api(`/channels/${channel.id}/messages`, bob.token, {
    nonce: "live-ui",
    payload: livePayload
  });
  await app.getByText("reply from the second client").waitFor();

  await app.close();
  app = undefined;

  app = await launch({ entry: "app.ts", bun: true, env });
  await app.getByText("OXICORD SERVER").waitFor();
  await app.getByTestId(`channel-${channel.id}`).waitFor();
  await app.getByTestId(`channel-${channel.id}`).click();
  await app.getByText("hello from the native window").waitFor();
  await app.getByText("reply from the second client").waitFor();

  console.log("local server window passed: history, native send, live push, restart persistence");
} finally {
  await app?.close();
  server.kill();
  await exited;
  await rm(dataDir, { recursive: true, force: true });
  await rm(configDir, { recursive: true, force: true });
}
