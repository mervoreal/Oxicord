import { createFixtureBridge } from "./bridge.ts";
import { createHostBridge, createRustBridge } from "./rust-bridge.ts";
import type { SessionBridge } from "./types.ts";

/**
 * The primary demo runs the offline Rust JSONL sidecar. Set
 * `OXICORD_BRIDGE=fixture` only for UI work when a sidecar binary is not
 * available; `OXICORD_BRIDGE=host` uses the executor-backed host and stays
 * empty unless a live sign-in is explicitly authorized.
 */
export function createDemoBridge(): SessionBridge {
  if (process.env.OXICORD_NATIVE_LOCAL_URL) return createHostBridge(false);
  if (process.env.OXICORD_BRIDGE === "fixture") return createFixtureBridge();
  if (process.env.OXICORD_BRIDGE === "host") {
    return createHostBridge(process.env.OXICORD_NATIVE_LIVE === "1");
  }
  return createRustBridge();
}
