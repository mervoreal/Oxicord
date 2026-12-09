// Turns a channel's messages into the rows the list draws: a separator before
// the first message of each local day, and messages whose author header is
// folded into the previous row. This mirrors the rules in
// `crates/oxicord-ui/src/chat/rows.rs`: messages from one author share a header
// only while they are close together, neither is a system notice, the newer one
// is not a reply, and both fall on the same local date.

import type { MessageView } from "./types.ts";

/** Messages from one author closer together than this share a header. */
export const GROUP_WINDOW_MS = 7 * 60 * 1000;

export interface TimelineDividerRow {
  kind: "divider";
  /** Stable list key, taken from the first message of the day. */
  key: string;
  /** Local calendar date as `YYYY-MM-DD`. */
  day: string;
  /** Timestamp of the first message of the day, for the label. */
  timestamp: string;
}

export interface TimelineMessageRow {
  kind: "message";
  key: string;
  message: MessageView;
  grouped: boolean;
}

export type TimelineRow = TimelineDividerRow | TimelineMessageRow;

/** `YYYY-MM-DD` on the viewer's local calendar, or null for an invalid time. */
export function localDateKey(timestamp: string): string | null {
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return null;
  const month = `${date.getMonth() + 1}`.padStart(2, "0");
  const day = `${date.getDate()}`.padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day}`;
}

/**
 * Whether `current` may hide its avatar and name under `previous`. A reply
 * carries its own header line, so it starts a new group even when it follows
 * the same author within the window. A new local day always starts one too.
 */
export function sharesHeader(previous: MessageView, current: MessageView): boolean {
  if (previous.system || current.system) return false;
  if (previous.author.id !== current.author.id) return false;
  if (current.reply !== null) return false;

  const before = Date.parse(previous.timestamp);
  const after = Date.parse(current.timestamp);
  if (!Number.isFinite(before) || !Number.isFinite(after)) return false;

  const delta = after - before;
  if (delta < 0 || delta >= GROUP_WINDOW_MS) return false;
  return localDateKey(previous.timestamp) === localDateKey(current.timestamp);
}

/** Build the divider and message rows for one channel, in display order. */
export function buildTimeline(messages: readonly MessageView[]): TimelineRow[] {
  const rows: TimelineRow[] = [];
  let previous: MessageView | null = null;
  let previousDay: string | null = null;

  for (const message of messages) {
    const day = localDateKey(message.timestamp);
    const startsDay = day !== null && day !== previousDay;

    if (startsDay) {
      rows.push({
        kind: "divider",
        key: `divider-${message.id}`,
        day,
        timestamp: message.timestamp
      });
    }

    rows.push({
      kind: "message",
      key: `message-${message.id}`,
      message,
      grouped: !startsDay && previous !== null && sharesHeader(previous, message)
    });

    previous = message;
    if (day !== null) previousDay = day;
  }

  return rows;
}

/**
 * How much of the channel's history is in hand. `loading` wins over `hasMore`
 * because a page in flight still means the beginning is not loaded.
 */
export type HistoryState = "complete" | "partial" | "loading";

export function historyState(channel: {
  hasMore: boolean;
  loading: boolean;
}): HistoryState {
  if (channel.loading) return "loading";
  if (channel.hasMore) return "partial";
  return "complete";
}

/**
 * Subtitle for the channel intro. Only a complete history may call itself the
 * start; a partial page or one still loading says so plainly.
 */
export function historyNotice(state: HistoryState, direct: boolean): string {
  const noun = direct ? "conversation" : "channel";
  switch (state) {
    case "loading":
      return `Loading earlier fixture messages. This is not the beginning of the ${noun}.`;
    case "partial":
      return `Earlier fixture messages are not loaded. This is not the beginning of the ${noun}.`;
    default:
      return direct
        ? "This is the start of the fixture direct message."
        : "This is the start of the fixture channel. Messages below are local data, not a gateway feed.";
  }
}
