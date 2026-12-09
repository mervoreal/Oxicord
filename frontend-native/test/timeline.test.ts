// Pure timeline checks for local day separators and author grouping. This
// runs directly under Bun with no gpuix renderer, sidecar, network or account,
// so it also runs on Linux where the headless mount is unavailable.
import assert from "node:assert/strict";
import {
  GROUP_WINDOW_MS,
  buildTimeline,
  historyNotice,
  historyState,
  localDateKey,
  sharesHeader,
  type TimelineDividerRow,
  type TimelineMessageRow,
  type TimelineRow
} from "../src/lib/timeline.ts";
import type { MessageView, UserView } from "../src/lib/types.ts";

const alice: UserView = {
  id: "1",
  username: "alice",
  displayName: "Alice",
  avatar: "",
  color: null,
  bot: false
};

const bob: UserView = {
  id: "2",
  username: "bob",
  displayName: "Bob",
  avatar: "",
  color: null,
  bot: false
};

/** Build an ISO timestamp from local calendar parts, so tests are timezone-free. */
function local(
  year: number,
  month: number,
  day: number,
  hour: number,
  minute: number,
  second = 0,
  millisecond = 0
): string {
  return new Date(year, month - 1, day, hour, minute, second, millisecond).toISOString();
}

function message(
  id: string,
  author: UserView,
  timestamp: string,
  extra: Partial<MessageView> = {}
): MessageView {
  return {
    id,
    author,
    authorName: author.displayName,
    authorColor: author.color,
    timestamp,
    edited: null,
    content: id,
    system: false,
    pinned: false,
    attachments: [],
    embeds: [],
    reactions: [],
    reply: null,
    ...extra
  };
}

function messageRows(rows: TimelineRow[]): TimelineMessageRow[] {
  return rows.filter((row): row is TimelineMessageRow => row.kind === "message");
}

function dividerRows(rows: TimelineRow[]): TimelineDividerRow[] {
  return rows.filter((row): row is TimelineDividerRow => row.kind === "divider");
}

function groupedFlags(rows: TimelineRow[]): boolean[] {
  return messageRows(rows).map((row) => row.grouped);
}

// Local date keys follow the calendar day, not UTC.
assert.equal(localDateKey(local(2024, 6, 15, 23, 59)), "2024-06-15");
assert.equal(localDateKey(local(2024, 6, 16, 0, 0)), "2024-06-16");
assert.equal(localDateKey("not a timestamp"), null);

// Same author inside the window folds the header; a gap of the full window,
// a different author, and a system notice each start a new group.
{
  const rows = buildTimeline([
    message("1", alice, local(2024, 6, 15, 10, 0)),
    message("2", alice, local(2024, 6, 15, 10, 3)),
    message("3", alice, local(2024, 6, 15, 10, 20)),
    message("4", bob, local(2024, 6, 15, 10, 21))
  ]);
  assert.deepEqual(groupedFlags(rows), [false, true, false, false]);

  assert.equal(
    sharesHeader(
      message("a", alice, local(2024, 6, 15, 10, 0)),
      message("b", alice, local(2024, 6, 15, 10, 6, 59, 999))
    ),
    true,
    "6:59.999 is inside the 7-minute window"
  );
  assert.equal(
    sharesHeader(
      message("a", alice, local(2024, 6, 15, 10, 0)),
      message("b", alice, local(2024, 6, 15, 10, 7))
    ),
    false,
    "the full window starts a new group"
  );
  assert.equal(GROUP_WINDOW_MS, 7 * 60 * 1000);

  assert.equal(
    sharesHeader(
      message("a", alice, local(2024, 6, 15, 10, 0)),
      message("b", alice, local(2024, 6, 15, 10, 1), { system: true })
    ),
    false,
    "system notices never share a header"
  );
}

// A reply carries its own header line. The next ordinary message from the same
// author may fold under it, matching rows.rs treating a reply as the previous
// regular row.
{
  const first = message("1", alice, local(2024, 6, 15, 10, 0));
  const reply = message("2", alice, local(2024, 6, 15, 10, 1), {
    reply: { authorName: "Bob", content: "earlier", deleted: false }
  });
  const after = message("3", alice, local(2024, 6, 15, 10, 2));

  assert.equal(sharesHeader(first, reply), false);
  const rows = buildTimeline([first, reply, after]);
  assert.deepEqual(groupedFlags(rows), [false, false, true]);
}

// A reply at midnight must break both the window and the day boundary.
{
  const rows = buildTimeline([
    message("1", alice, local(2024, 6, 15, 23, 58)),
    message("2", alice, local(2024, 6, 16, 0, 1), {
      reply: { authorName: "Bob", content: "late", deleted: false }
    })
  ]);
  assert.deepEqual(groupedFlags(rows), [false, false]);
  assert.deepEqual(
    dividerRows(rows).map((row) => row.day),
    ["2024-06-15", "2024-06-16"]
  );
}

// Messages a few minutes apart but on different local dates never share a
// header, and every distinct local date gets exactly one separator.
{
  const first = message("1", alice, local(2024, 6, 15, 23, 58));
  const midnight = message("2", alice, local(2024, 6, 16, 0, 1));
  assert.equal(sharesHeader(first, midnight), false);

  const rows = buildTimeline([
    first,
    midnight,
    message("3", alice, local(2024, 6, 17, 12, 0))
  ]);
  assert.deepEqual(groupedFlags(rows), [false, false, false]);
  assert.deepEqual(
    dividerRows(rows).map((row) => row.day),
    ["2024-06-15", "2024-06-16", "2024-06-17"]
  );
  assert.deepEqual(
    dividerRows(rows).map((row) => row.key),
    ["divider-1", "divider-2", "divider-3"]
  );
}

// Invalid timestamps cannot group and never invent a separator; the first
// parseable message still starts its day.
{
  const rows = buildTimeline([
    message("bad", alice, "not a timestamp"),
    message("2", alice, local(2024, 6, 15, 10, 0))
  ]);
  assert.deepEqual(groupedFlags(rows), [false, false]);
  assert.deepEqual(
    dividerRows(rows).map((row) => row.day),
    ["2024-06-15"]
  );

  // An invalid row between two messages on the same local day does not add a
  // second separator for that date.
  const sameDay = buildTimeline([
    message("1", alice, local(2024, 6, 15, 10, 0)),
    message("bad", alice, "not a timestamp"),
    message("3", alice, local(2024, 6, 15, 10, 1))
  ]);
  assert.equal(dividerRows(sameDay).length, 1);
  assert.deepEqual(groupedFlags(sameDay), [false, false, false]);
}

// Empty input has no rows rather than an empty divider.
assert.deepEqual(buildTimeline([]), []);

// The intro may only claim the beginning when the history is complete.
assert.equal(historyState({ hasMore: false, loading: false }), "complete");
assert.equal(historyState({ hasMore: true, loading: false }), "partial");
assert.equal(historyState({ hasMore: false, loading: true }), "loading");
assert.equal(historyState({ hasMore: true, loading: true }), "loading");

const partial = historyNotice("partial", false);
assert.ok(partial.includes("not the beginning of the channel"));
assert.ok(!partial.includes("This is the start"));

const loading = historyNotice("loading", true);
assert.ok(loading.includes("not the beginning of the conversation"));
assert.ok(!loading.includes("This is the start"));

const complete = historyNotice("complete", false);
assert.ok(complete.startsWith("This is the start of the fixture channel"));
assert.ok(complete.includes("local data"));
assert.ok(historyNotice("complete", true).includes("fixture direct message"));

console.log(
  "timeline tests passed: local day separators, reply/day grouping breaks, history boundary labels"
);
