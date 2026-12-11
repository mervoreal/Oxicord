// A small, safe markdown splitter for GPUI text runs. It never produces HTML:
// each segment becomes a native text element with a style class.
export type SegmentKind = "text" | "bold" | "italic" | "strike" | "code" | "link";

export interface Segment {
  kind: SegmentKind;
  text: string;
}

const TOKEN =
  /\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)|\*\*([^*\n]+)\*\*|~~([^~\n]+)~~|`([^`\n]+)`|\*([^*\n]+)\*|(https?:\/\/[^\s<]+)/g;

export function parseMarkdown(input: string): Segment[] {
  const segments: Segment[] = [];
  let cursor = 0;
  TOKEN.lastIndex = 0;
  for (let match = TOKEN.exec(input); match; match = TOKEN.exec(input)) {
    if (match.index > cursor) segments.push({ kind: "text", text: input.slice(cursor, match.index) });
    const [, link, , bold, strike, code, italic, bare] = match;
    if (link !== undefined) segments.push({ kind: "link", text: link });
    else if (bold !== undefined) segments.push({ kind: "bold", text: bold });
    else if (strike !== undefined) segments.push({ kind: "strike", text: strike });
    else if (code !== undefined) segments.push({ kind: "code", text: code });
    else if (italic !== undefined) segments.push({ kind: "italic", text: italic });
    else if (bare !== undefined) segments.push({ kind: "link", text: bare });
    cursor = match.index + match[0].length;
  }
  if (cursor < input.length) segments.push({ kind: "text", text: input.slice(cursor) });
  return segments;
}
