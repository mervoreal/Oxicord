import { createFixtureBridge } from "./bridge.ts";
import { createRustBridge } from "./rust-bridge.ts";
import type { SessionBridge } from "./types.ts";

/**
 * The primary demo runs the offline Rust JSONL sidecar. Set
 * `OXICORD_BRIDGE=fixture` only for UI work when a sidecar binary is not
 * available; it is never selected silently.
 */
export function createDemoBridge(): SessionBridge {
  if (process.env.OXICORD_BRIDGE === "fixture") return createFixtureBridge();
  return createRustBridge();
}
