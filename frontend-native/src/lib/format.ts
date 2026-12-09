import type { MemberView } from "./types.ts";

/** Two letters at most, for the local avatar fallback. */
export function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return "?";
  if (words.length === 1) return words[0].slice(0, 2).toUpperCase();
  return `${words[0][0]}${words[words.length - 1][0]}`.toUpperCase();
}

function pad(value: number): string {
  return value.toString().padStart(2, "0");
}

/** Fixture timestamps are ISO strings. Show a stable 24-hour clock. */
export function formatTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

const MONTHS = [
  "January",
  "February",
  "March",
  "April",
  "May",
  "June",
  "July",
  "August",
  "September",
  "October",
  "November",
  "December"
];

export function formatDate(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "Unknown date";
  return `${MONTHS[date.getMonth()]} ${date.getDate()}, ${date.getFullYear()}`;
}

export function statusColor(status: MemberView["status"]): string {
  switch (status) {
    case "online":
      return "#23a55a";
    case "idle":
      return "#f0b232";
    case "dnd":
      return "#f23f43";
    default:
      return "#80848e";
  }
}

export function fileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${Math.round((bytes / (1024 * 1024)) * 10) / 10} MB`;
}

export function channelIcon(kind: number): string {
  if (kind === 2) return "V";
  if (kind === 5) return "!";
  return "#";
}
