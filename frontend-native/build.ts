// `bun build.ts` produces one executable for the platform it runs on. This is
// the packaging smoke test for the native prototype.
import { build } from "gpuix-svelte/build";

await build({
  entry: "./standalone.ts"
});
