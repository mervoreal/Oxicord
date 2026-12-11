// A small, safe markdown splitter for GPUI text runs. It never produces HTML:
// inline segments become native text elements; fenced blocks become GPUI's
// native code element. Custom emoji fall back to their name, never a remote
// fetch from message text.

export type SegmentKind = "text" | "bold" | "italic" | "strike" | "code" | "link";

export interface Segment {
  kind: SegmentKind;
  text: string;
}

export type Block =
  | { kind: "text"; text: string }
  | { kind: "code"; text: string; language: string };

const TOKEN =
  /\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)|\*\*([^*\n]+)\*\*|~~([^~\n]+)~~|`([^`\n]+)`|\*([^*\n]+)\*|(https?:\/\/[^\s<]+)/g;

function plain(text: string): string {
  return text.replace(/<a?:([A-Za-z0-9_]+):\d+>/g, ":$1:");
}

export function parseMarkdown(input: string): Segment[] {
  const segments: Segment[] = [];
  let cursor = 0;
  TOKEN.lastIndex = 0;
  for (let match = TOKEN.exec(input); match; match = TOKEN.exec(input)) {
    if (match.index > cursor) segments.push({ kind: "text", text: plain(input.slice(cursor, match.index)) });
    const [, link, , bold, strike, code, italic, bare] = match;
    if (link !== undefined) segments.push({ kind: "link", text: link });
    else if (bold !== undefined) segments.push({ kind: "bold", text: bold });
    else if (strike !== undefined) segments.push({ kind: "strike", text: strike });
    else if (code !== undefined) segments.push({ kind: "code", text: code });
    else if (italic !== undefined) segments.push({ kind: "italic", text: italic });
    else if (bare !== undefined) segments.push({ kind: "link", text: bare });
    cursor = match.index + match[0].length;
  }
  if (cursor < input.length) segments.push({ kind: "text", text: plain(input.slice(cursor)) });
  return segments;
}

export function parseBlocks(input: string): Block[] {
  const blocks: Block[] = [];
  const fence = /```([A-Za-z0-9_+-]*)\n?([\s\S]*?)```/g;
  let cursor = 0;
  for (let match = fence.exec(input); match; match = fence.exec(input)) {
    if (match.index > cursor) blocks.push({ kind: "text", text: input.slice(cursor, match.index) });
    blocks.push({ kind: "code", language: match[1] || "text", text: match[2].replace(/\n$/, "") });
    cursor = match.index + match[0].length;
  }
  if (cursor < input.length) blocks.push({ kind: "text", text: input.slice(cursor) });
  return blocks;
}
