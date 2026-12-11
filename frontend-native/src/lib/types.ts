// The shapes of `oxicord-engine`'s snapshots, as serialized for the Tauri
// frontend. Ids are snowflakes, which the engine serializes as decimal strings,
// so they survive JavaScript. Keeping the prototype on the same camelCase shape
// is what lets a real IPC bridge replace `FixtureBridge` without changing a
// single view. See `crates/oxicord-engine/src/view.rs`.

export type Phase = "logged_out" | "connecting" | "ready" | "failed";

export interface UserView {
  id: string;
  username: string;
  displayName: string;
  avatar: string;
  color: string | null;
  bot: boolean;
}

export interface GuildView {
  id: string;
  name: string;
  icon: string | null;
  initials: string;
  unread: boolean;
  mentions: number;
}

export interface ChannelRowView {
  id: string;
  name: string;
  kind: number;
  unread: boolean;
  mentions: number;
}

export interface ChannelGroupView {
  category: string | null;
  channels: ChannelRowView[];
}

export interface DmView {
  id: string;
  name: string;
  avatar: string;
  group: boolean;
  unread: boolean;
  mentions: number;
}

export interface AttachmentView {
  id: string;
  filename: string;
  url: string;
  contentType: string | null;
  size: number;
  width: number | null;
  height: number | null;
  description: string | null;
  isImage: boolean;
}

export interface EmbedFieldView {
  name: string;
  value: string;
  inline: boolean;
}

export interface EmbedView {
  title: string | null;
  description: string | null;
  url: string | null;
  color: string | null;
  image: string | null;
  thumbnail: string | null;
  author: string | null;
  footer: string | null;
  fields: EmbedFieldView[];
}

export interface ReactionView {
  emoji: string;
  image: string | null;
  count: number;
  me: boolean;
}

export interface ReplyView {
  authorName: string;
  content: string;
  deleted: boolean;
}

export interface MessageView {
  id: string;
  author: UserView;
  authorName: string;
  authorColor: string | null;
  timestamp: string;
  edited: string | null;
  content: string;
  system: boolean;
  pinned: boolean;
  attachments: AttachmentView[];
  embeds: EmbedView[];
  reactions: ReactionView[];
  reply: ReplyView | null;
}

export interface ChannelView {
  id: string;
  name: string;
  topic: string | null;
  guildId: string | null;
  kind: number;
  canSend: boolean;
  hasMore: boolean;
  loading: boolean;
  recipients: UserView[];
  messages: MessageView[];
}

export interface MemberView {
  id: string;
  name: string;
  username: string;
  avatar: string;
  color: string | null;
  status: "online" | "idle" | "dnd" | "offline";
  bot: boolean;
}

export interface SettingsView {
  showMembers: boolean;
  desktopNotifications: boolean;
  inputVolume: number;
  noiseSuppression: boolean;
  pushToTalk: boolean;
  pushToTalkKey: string;
}

export interface Snapshot {
  status: Phase;
  connection: string;
  error: string | null;
  me: UserView | null;
  selectedGuild: string | null;
  guilds: GuildView[];
  channels: ChannelGroupView[];
  dms: DmView[];
  selected: ChannelView | null;
  members: MemberView[];
  memberListLoaded: boolean;
}

export function emptySnapshot(): Snapshot {
  return {
    status: "logged_out",
    connection: "logged_out",
    error: null,
    me: null,
    selectedGuild: null,
    guilds: [],
    channels: [],
    dms: [],
    selected: null,
    members: [],
    memberListLoaded: false
  };
}

// Channel types from `oxicord-model::ChannelType`. The end-to-end fixture only
// uses text and voice rows, but the bridge keeps the same numbers.
export const CHANNEL_TEXT = 0;
export const CHANNEL_DM = 1;
export const CHANNEL_VOICE = 2;
export const CHANNEL_GROUP_DM = 3;
export const CHANNEL_CATEGORY = 4;
export const CHANNEL_ANNOUNCEMENT = 5;

export type BridgeKind = "fixture" | "rust-jsonl";

/**
 * What a bridge can actually do, independent of what a snapshot claims. The
 * real engine's `ChannelView.canSend` is a permission, not proof that this
 * transport implements a write.
 */
export interface BridgeCapabilities {
  sendMessages: boolean;
  loadOlder: boolean;
}

/**
 * The seam between the UI and whatever owns the session.
 *
 * The primary implementation (`RustBridge`) spawns the offline Rust JSONL
 * sidecar in `crates/oxicord-native-bridge`. A later Tauri or engine bridge can
 * implement the same interface over `invoke` plus a snapshot event. `snapshot()`
 * returns the last whole-state snapshot, `subscribe()` hears every new one, and
 * the navigation methods mirror `select_guild` and `select_channel`.
 */
export interface SessionBridge {
  readonly kind: BridgeKind;
  /** Short truthful description of where this state comes from. */
  readonly sourceLabel?: string;
  readonly capabilities: BridgeCapabilities;
  snapshot(): Snapshot;
  subscribe(listener: (snapshot: Snapshot) => void): () => void;
  selectGuild(guildId: string | null): void;
  selectChannel(channelId: string): void;
  loadOlder(channelId: string): void;
  sendMessage(channelId: string, content: string, replyTo?: string): void;
  editMessage(channelId: string, messageId: string, content: string): void;
  deleteMessage(channelId: string, messageId: string): void;
  react(channelId: string, messageId: string, emoji: string): void;
  getSettings(): Promise<SettingsView | null>;
  saveSettings(settings: SettingsView): Promise<boolean>;
  dispose?(): void | Promise<void>;
}
