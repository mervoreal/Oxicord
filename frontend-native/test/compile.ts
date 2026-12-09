// Importing App compiles every component and every <style> block through the
// package's custom-renderer loader. Headless mounting then exercises the real
// GPUI tree where the platform supports it. The Linux native addon has no
// headless renderer, so there we stop after the compile check and say why.
import { mount_headless, all_text, check, click_test_id, finish } from "gpuix-svelte/test";
import App from "../src/App.svelte";
import { createFixtureBridge } from "../src/lib/bridge.ts";

console.log("[compile] all Svelte components imported through gpuix-svelte");

let mounted: ReturnType<typeof mount_headless>;
try {
  mounted = mount_headless(App, {
    props: { bridge: createFixtureBridge() },
    width: 1280,
    height: 800
  });
} catch (error) {
  const message = error instanceof Error ? error.message : String(error);
  if (message.includes("no TestGpuixRenderer")) {
    console.log("[compile] Linux addon has no headless renderer, skipping mount");
    process.exit(0);
  }
  throw error;
}

const text = (): string => all_text().join(" | ");

check("initial guild renders", text().includes("Rust & Friends"));
check("initial channel renders", text().includes("Fixture conversation for the native frontend prototype."));

click_test_id("guild-102");
check("guild navigation swaps the channel groups", text().includes("Design Lounge") && text().includes("critique"));

click_test_id("channel-2101");
check("channel navigation swaps the message pane", text().includes("Screenshots, layouts and sharp eyes."));

click_test_id("guild-home");
check("home shows direct messages", text().includes("Direct Messages") && text().includes("Rust crew"));

click_test_id("channel-4101");
check("a DM renders through the same message view", text().includes("The fixture bridge looks good."));

await mounted.unmount();
finish("frontend-native compile and navigation", 5);
