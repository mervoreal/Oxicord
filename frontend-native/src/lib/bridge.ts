// A local implementation of the session bridge. It owns a fixture world, answers
// selection commands synchronously and emits whole-state snapshots, exactly the
// way a future native IPC bridge will forward `oxicord-engine` snapshots. No
// socket, token or Discord URL is touched.

import {
  createFixtureWorld,
  findChannel,
  findDm,
  findGuild,
  firstChannelId,
  type FixtureChannel,
  type FixtureDm,
  type FixtureWorld
} from "./fixtures.ts";
import {
  CHANNEL_DM,
  CHANNEL_GROUP_DM,
  CHANNEL_TEXT,
  type ChannelView,
  type MessageView,
  type SessionBridge,
  type SettingsView,
  type Snapshot
} from "./types.ts";

export class FixtureBridge implements SessionBridge {
  readonly kind = "fixture" as const;
  readonly capabilities = {
    sendMessages: true,
    loadOlder: false
  };

  private readonly world: FixtureWorld;
  private readonly listeners = new Set<(snapshot: Snapshot) => void>();
  private readonly lastChannelByGuild = new Map<string, string>();
  private selectedGuildId: string | null;
  private selectedChannelId: string;
  private sequence = 5000;
  private settings: SettingsView = {
    showMembers: true,
    desktopNotifications: true,
    inputVolume: 100,
    noiseSuppression: false,
    pushToTalk: false,
    pushToTalkKey: ""
  };

  constructor(world: FixtureWorld = createFixtureWorld()) {
    this.world = world;
    const guild = findGuild(world, world.initialGuildId);
    const channel = findChannel(world, world.initialChannelId);
    this.selectedGuildId = guild ? guild.view.id : null;
    this.selectedChannelId = channel
      ? channel.id
      : guild
        ? firstChannelId(guild)
        : world.dms[0]?.view.id ?? "";
    if (guild && channel) this.lastChannelByGuild.set(guild.view.id, channel.id);
  }

  snapshot(): Snapshot {
    const guild = this.selectedGuildId ? findGuild(this.world, this.selectedGuildId) : null;
    const channel = findChannel(this.world, this.selectedChannelId);
    const dm = findDm(this.world, this.selectedChannelId);

    return {
      status: "ready",
      connection: "fixture bridge, no network",
      error: null,
      me: this.world.me,
      selectedGuild: this.selectedGuildId,
      guilds: this.world.guilds.map((entry) => entry.view),
      channels: guild ? guild.groups : [],
      dms: this.world.dms.map((entry) => entry.view),
      selected: channel ? this.channelView(channel, []) : dm ? this.dmView(dm) : null,
      members: guild ? guild.members : [],
      memberListLoaded: true
    };
  }

  subscribe(listener: (snapshot: Snapshot) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  selectGuild(guildId: string | null): void {
    if (guildId === null) {
      this.selectedGuildId = null;
      const dm = this.world.dms[0];
      if (dm) this.selectedChannelId = dm.view.id;
      this.emit();
      return;
    }

    const guild = findGuild(this.world, guildId);
    if (!guild) return;

    this.selectedGuildId = guild.view.id;
    const remembered = this.lastChannelByGuild.get(guild.view.id);
    const channel = remembered ? findChannel(this.world, remembered) : null;
    this.selectedChannelId = channel ? channel.id : firstChannelId(guild);
    this.lastChannelByGuild.set(guild.view.id, this.selectedChannelId);
    this.emit();
  }

  selectChannel(channelId: string): void {
    const guild = this.world.guilds.find((entry) =>
      entry.channels.some((channel) => channel.id === channelId)
    );

    if (guild) {
      this.selectedGuildId = guild.view.id;
      this.selectedChannelId = channelId;
      this.lastChannelByGuild.set(guild.view.id, channelId);
      this.emit();
      return;
    }

    const dm = findDm(this.world, channelId);
    if (dm) {
      this.selectedGuildId = null;
      this.selectedChannelId = dm.view.id;
      this.emit();
    }
  }

  loadOlder(_channelId: string): void {
    // The fixture is short enough to fit in one page. The real bridge forwards
    // `load_older` and waits for the next snapshot.
  }

  async getSettings(): Promise<SettingsView | null> {
    return this.settings;
  }

  async saveSettings(settings: SettingsView): Promise<boolean> {
    this.settings = settings;
    return true;
  }

  editMessage(channelId: string, messageId: string, content: string): void {
    const message = this.message(channelId, messageId);
    if (!message) return;
    message.content = content;
    message.edited = new Date().toISOString();
    this.emit();
  }

  deleteMessage(channelId: string, messageId: string): void {
    const channel = findChannel(this.world, channelId);
    const dm = findDm(this.world, channelId);
    const messages = channel ? channel.messages : dm?.messages;
    if (!messages) return;
    const index = messages.findIndex((message) => message.id === messageId);
    if (index >= 0) messages.splice(index, 1);
    this.emit();
  }

  react(channelId: string, messageId: string, emoji: string): void {
    const message = this.message(channelId, messageId);
    if (!message) return;
    const existing = message.reactions.find((reaction) => reaction.emoji === emoji);
    if (existing) {
      existing.count += 1;
      existing.me = true;
    } else {
      message.reactions.push({ emoji, image: null, count: 1, me: true });
    }
    this.emit();
  }

  private message(channelId: string, messageId: string): MessageView | undefined {
    const channel = findChannel(this.world, channelId);
    const dm = findDm(this.world, channelId);
    return (channel ? channel.messages : dm?.messages)?.find((message) => message.id === messageId);
  }

  sendMessage(channelId: string, content: string, replyTo?: string): void {
    const text = content.trim();
    if (!text) return;

    const channel = findChannel(this.world, channelId);
    const dm = findDm(this.world, channelId);
    if (!channel && !dm) return;

    const messages = channel ? channel.messages : dm!.messages;
    const target = replyTo ? messages.find((message) => message.id === replyTo) : undefined;
    const outgoing: MessageView = {
      id: `local-${++this.sequence}`,
      author: this.world.me,
      authorName: this.world.me.displayName,
      authorColor: this.world.me.color,
      timestamp: new Date().toISOString(),
      edited: null,
      content: text,
      system: false,
      pinned: false,
      attachments: [],
      embeds: [],
      reactions: [],
      reply: target
        ? { authorName: target.authorName, content: target.content, deleted: false }
        : null
    };

    messages.push(outgoing);
    this.emit();
  }

  private channelView(channel: FixtureChannel, recipients: ChannelView["recipients"]): ChannelView {
    return {
      id: channel.id,
      name: channel.name,
      topic: channel.topic,
      guildId: channel.guildId,
      kind: channel.kind,
      canSend: true,
      hasMore: false,
      loading: false,
      recipients,
      // A new array per snapshot, so Svelte sees a send without subscribing to
      // the mutable fixture array itself.
      messages: [...channel.messages]
    };
  }

  private dmView(dm: FixtureDm): ChannelView {
    return {
      id: dm.view.id,
      name: dm.view.name,
      topic: null,
      guildId: null,
      kind: dm.view.group ? CHANNEL_GROUP_DM : CHANNEL_DM,
      canSend: true,
      hasMore: false,
      loading: false,
      recipients: dm.recipients,
      messages: [...dm.messages]
    };
  }

  private emit(): void {
    const next = this.snapshot();
    for (const listener of [...this.listeners]) listener(next);
  }
}

export function createFixtureBridge(world?: FixtureWorld): FixtureBridge {
  return new FixtureBridge(world);
}

export function isDm(channel: ChannelView | null): boolean {
  return channel !== null && (channel.kind === CHANNEL_DM || channel.kind === CHANNEL_GROUP_DM);
}

export function isTextChannel(channel: ChannelView | null): boolean {
  return channel !== null && channel.kind === CHANNEL_TEXT;
}
