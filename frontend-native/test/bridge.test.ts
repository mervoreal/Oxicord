// Pure fixture and bridge checks. This is the test that runs on every platform;
// the headless UI check in test/compile.ts needs macOS or Windows.
import assert from "node:assert/strict";
import { createFixtureBridge } from "../src/lib/bridge.ts";

const bridge = createFixtureBridge();
const initial = bridge.snapshot();

assert.equal(initial.status, "ready");
assert.equal(initial.error, null);
assert.equal(initial.connection, "fixture bridge, no network");
assert.equal(initial.selectedGuild, "101");
assert.equal(initial.selected?.id, "1104");
assert.equal(initial.selected?.name, "general");
assert.ok(initial.guilds.length >= 3, "three guilds for rail navigation");
assert.ok(initial.channels.length >= 2, "channel groups are present");
assert.ok((initial.selected?.messages.length ?? 0) > 0, "general has fixture messages");
assert.ok(initial.members.length > 0, "the member list is populated");

let updates = 0;
const stop = bridge.subscribe(() => {
  updates += 1;
});

bridge.selectGuild("102");
const design = bridge.snapshot();
assert.equal(updates, 1, "selectGuild emits a snapshot");
assert.equal(design.selectedGuild, "102");
assert.equal(design.selected?.guildId, "102");
assert.equal(design.guilds.find((guild) => guild.id === "102")?.name, "Design Lounge");
assert.ok(design.channels.length >= 2, "the second guild has its own groups");
assert.ok((design.selected?.messages.length ?? 0) > 0, "the second guild has messages");

stop();
bridge.selectGuild("103");
assert.equal(updates, 1, "unsubscribe stops snapshot delivery");

const night = bridge.snapshot();
assert.equal(night.selectedGuild, "103");
assert.equal(night.guilds.find((guild) => guild.id === "103")?.name, "Night Shift");

bridge.selectChannel("2101");
const critique = bridge.snapshot();
assert.equal(critique.selectedGuild, "102");
assert.equal(critique.selected?.name, "critique");
assert.equal(critique.members.length, 4, "member list follows the guild");

bridge.selectGuild(null);
const home = bridge.snapshot();
assert.equal(home.selectedGuild, null);
assert.equal(home.selected?.guildId, null);
assert.ok(home.dms.length >= 2, "home shows direct messages");
assert.equal(home.selected?.id, "4101");
assert.equal(home.members.length, 0);

const before = home.selected?.messages.length ?? 0;
bridge.sendMessage("4101", "  local echo  ");
const after = bridge.snapshot();
assert.equal(after.selected?.messages.length, before + 1);
assert.equal(after.selected?.messages.at(-1)?.content, "local echo");
assert.equal(after.selected?.messages.at(-1)?.author.id, "9000");

bridge.sendMessage("4101", "   ");
assert.equal(bridge.snapshot().selected?.messages.length, before + 1, "blank sends are ignored");

bridge.selectChannel("3102");
const offTopic = bridge.snapshot();
assert.equal(offTopic.selectedGuild, "103");
assert.equal(offTopic.selected?.name, "off-topic");

bridge.selectChannel("missing-channel");
assert.equal(bridge.snapshot().selected?.name, "off-topic", "unknown channels are ignored");

console.log(
  `fixture bridge tests passed: ${initial.guilds.length} guilds, ${initial.dms.length} DMs, navigation + local send`
);
