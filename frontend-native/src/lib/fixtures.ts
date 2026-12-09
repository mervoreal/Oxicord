// Local fixture data for the native prototype. Nothing here performs I/O, reads
// a token or knows a Discord URL: it is shaped exactly like an
// `oxicord-engine` snapshot so the same views can be pointed at the real
// session later.

import {
  CHANNEL_ANNOUNCEMENT,
  CHANNEL_DM,
  CHANNEL_GROUP_DM,
  CHANNEL_TEXT,
  CHANNEL_VOICE,
  type ChannelGroupView,
  type ChannelRowView,
  type DmView,
  type EmbedView,
  type GuildView,
  type MemberView,
  type MessageView,
  type ReactionView,
  type UserView
} from "./types.ts";

export interface FixtureChannel {
  id: string;
  guildId: string;
  name: string;
  kind: number;
  topic: string | null;
  unread: boolean;
  mentions: number;
  messages: MessageView[];
}

export interface FixtureGuild {
  view: GuildView;
  accent: string;
  groups: ChannelGroupView[];
  channels: FixtureChannel[];
  members: MemberView[];
}

export interface FixtureDm {
  view: DmView;
  recipients: UserView[];
  messages: MessageView[];
}

export interface FixtureWorld {
  me: UserView;
  guilds: FixtureGuild[];
  dms: FixtureDm[];
  initialGuildId: string;
  initialChannelId: string;
}

interface MessageSeed {
  id: string;
  author: UserView;
  at: string;
  content: string;
  system?: boolean;
  pinned?: boolean;
  edited?: string | null;
  reply?: { authorName: string; content: string; deleted?: boolean } | null;
  reactions?: ReactionView[];
  embeds?: EmbedView[];
  attachments?: MessageView["attachments"];
}

function message(seed: MessageSeed): MessageView {
  return {
    id: seed.id,
    author: seed.author,
    authorName: seed.author.displayName,
    authorColor: seed.author.color,
    timestamp: seed.at,
    edited: seed.edited ?? null,
    content: seed.content,
    system: seed.system ?? false,
    pinned: seed.pinned ?? false,
    attachments: seed.attachments ?? [],
    embeds: seed.embeds ?? [],
    reactions: seed.reactions ?? [],
    reply: seed.reply
      ? {
          authorName: seed.reply.authorName,
          content: seed.reply.content,
          deleted: seed.reply.deleted ?? false
        }
      : null
  };
}

function reaction(emoji: string, count: number, me = false): ReactionView {
  return { emoji, image: null, count, me };
}

function channel(
  guildId: string,
  id: string,
  name: string,
  kind: number,
  topic: string | null,
  messages: MessageView[],
  unread = false,
  mentions = 0
): FixtureChannel {
  return { id, guildId, name, kind, topic, messages, unread, mentions };
}

function row(channel: FixtureChannel): ChannelRowView {
  return {
    id: channel.id,
    name: channel.name,
    kind: channel.kind,
    unread: channel.unread,
    mentions: channel.mentions
  };
}

function group(category: string, channels: FixtureChannel[]): ChannelGroupView {
  return { category, channels: channels.map(row) };
}

/**
 * Build a fresh world on every call. `FixtureBridge` mutates the message arrays
 * when the local composer sends, so two bridges must not share them.
 */
export function createFixtureWorld(): FixtureWorld {
  const me: UserView = {
    id: "9000",
    username: "rowan",
    displayName: "Rowan",
    avatar: "",
    color: null,
    bot: false
  };

  const maya: UserView = {
    id: "9001",
    username: "maya",
    displayName: "Maya",
    avatar: "",
    color: "#f2a65a",
    bot: false
  };

  const boris: UserView = {
    id: "9002",
    username: "boris",
    displayName: "Boris",
    avatar: "",
    color: "#7bd88f",
    bot: false
  };

  const cara: UserView = {
    id: "9003",
    username: "cara",
    displayName: "Cara",
    avatar: "",
    color: "#7aa2f7",
    bot: false
  };

  const dev: UserView = {
    id: "9004",
    username: "dev",
    displayName: "Dev",
    avatar: "",
    color: "#bb9af7",
    bot: false
  };

  const elena: UserView = {
    id: "9005",
    username: "elena",
    displayName: "Elena",
    avatar: "",
    color: "#f7768e",
    bot: false
  };

  const jun: UserView = {
    id: "9006",
    username: "jun",
    displayName: "Jun",
    avatar: "",
    color: "#e0af68",
    bot: false
  };

  const sol: UserView = {
    id: "9007",
    username: "sol",
    displayName: "Sol",
    avatar: "",
    color: "#2ac3de",
    bot: false
  };

  const finn: UserView = {
    id: "9008",
    username: "finn",
    displayName: "Finn",
    avatar: "",
    color: "#9ece6a",
    bot: false
  };

  const oxibuild: UserView = {
    id: "9010",
    username: "oxibuild",
    displayName: "Oxibuild",
    avatar: "",
    color: "#5865f2",
    bot: true
  };

  const welcome = channel(
    "101",
    "1101",
    "welcome",
    CHANNEL_TEXT,
    "Start here. A short tour of the fixture world.",
    [
      message({
        id: "1201",
        author: maya,
        at: "2026-12-09T08:58:00Z",
        content: "Welcome to Rust & Friends. This channel is fixture data, so it reads the same every launch."
      }),
      message({
        id: "1202",
        author: cara,
        at: "2026-12-09T09:00:00Z",
        content: "The rail on the left switches guilds. The sidebar switches channels. The message pane follows the selected channel.",
        reactions: [reaction("👍", 3)]
      })
    ]
  );

  const rules = channel(
    "101",
    "1102",
    "rules",
    CHANNEL_TEXT,
    "The short version.",
    [
      message({
        id: "1203",
        author: maya,
        at: "2026-12-09T09:01:00Z",
        content: "Be kind, keep it on topic, and do not paste tokens or private logs.",
        system: true
      })
    ]
  );

  const announcements = channel(
    "101",
    "1103",
    "announcements",
    CHANNEL_ANNOUNCEMENT,
    "Build notes and release news.",
    [
      message({
        id: "1204",
        author: cara,
        at: "2026-12-09T09:04:00Z",
        content: "Native preview: gpuix-svelte 0.6.0 on Bun 1.4.5. Guild rail, channel list and message view are rendering without a DOM.",
        reactions: [reaction("🎉", 5), reaction("👀", 2)]
      })
    ],
    true,
    2
  );

  const general = channel(
    "101",
    "1104",
    "general",
    CHANNEL_TEXT,
    "Fixture conversation for the native frontend prototype.",
    [
      message({
        id: "1210",
        author: maya,
        at: "2026-12-09T13:58:00Z",
        content: "Morning. The native shell is up: guild rail, channel list and message view all render through gpuix-svelte."
      }),
      message({
        id: "1211",
        author: boris,
        at: "2026-12-09T14:00:00Z",
        content: "Fixture data only, right? No gateway, no REST, no token?",
        reply: {
          authorName: "Maya",
          content: "The native shell is up: guild rail, channel list and message view all render through gpuix-svelte."
        }
      }),
      message({
        id: "1212",
        author: maya,
        at: "2026-12-09T14:01:00Z",
        content: "Correct. FixtureBridge implements the same session interface the engine bridge will use, so nothing here touches the network.",
        reply: {
          authorName: "Boris",
          content: "No gateway, no REST, no token?"
        }
      }),
      message({
        id: "1213",
        author: cara,
        at: "2026-12-09T14:03:00Z",
        content: "The layout is flexbox all the way down. Scroller owns the message pane and the channel list, and the rail is a fixed 72 px.",
        reactions: [reaction("👍", 2)]
      }),
      message({
        id: "1214",
        author: dev,
        at: "2026-12-09T14:05:00Z",
        content: "I clicked between the guilds. Channel selection stays local and the message pane swaps to the right fixture channel."
      }),
      message({
        id: "1215",
        author: maya,
        at: "2026-12-09T14:07:00Z",
        content: "Next step is a thin IPC bridge in the native shell. The views already accept a whole Snapshot, so that can land without touching the component tree.",
        pinned: true,
        reactions: [reaction("👍", 4), reaction("🚀", 2)]
      }),
      message({
        id: "1216",
        author: jun,
        at: "2026-12-09T14:08:00Z",
        content: "The composer appends a message to the fixture world only. Restarting the app resets it."
      }),
      message({
        id: "1217",
        author: oxibuild,
        at: "2026-12-09T14:09:00Z",
        content: "Build check queued: typecheck, fixture tests, compile check. No account writes.",
        edited: "2026-12-09T14:10:00Z",
        embeds: [
          {
            title: "oxicord-engine",
            description: "Whole-state snapshots, independent of the UI toolkit.",
            url: null,
            color: "#5865f2",
            image: null,
            thumbnail: null,
            author: "docs/svelte-port.md",
            footer: "crates/oxicord-engine",
            fields: [
              {
                name: "Commands",
                value: "select_guild, select_channel, send_message",
                inline: false
              }
            ]
          }
        ]
      })
    ]
  );

  const nativeUi = channel(
    "101",
    "1105",
    "native-ui",
    CHANNEL_TEXT,
    "Renderer notes and layout experiments.",
    [
      message({
        id: "1220",
        author: cara,
        at: "2026-12-09T12:20:00Z",
        content: "Rail selection, channel selection, member list, composer. The native prototype shows all of it without a DOM."
      }),
      message({
        id: "1221",
        author: dev,
        at: "2026-12-09T12:24:00Z",
        content: "Scroller draws a draggable thumb, so long message lists can grow without a browser scrollbar."
      }),
      message({
        id: "1222",
        author: maya,
        at: "2026-12-09T12:30:00Z",
        content: "Keep the shell thin. The engine owns state, the view owns layout."
      })
    ],
    true
  );

  const engine = channel(
    "101",
    "1106",
    "engine",
    CHANNEL_TEXT,
    "The Rust session behind the UI.",
    [
      message({
        id: "1230",
        author: boris,
        at: "2026-12-09T11:10:00Z",
        content: "Snapshot is whole-state for now. Deltas can arrive later without changing the view props."
      }),
      message({
        id: "1231",
        author: maya,
        at: "2026-12-09T11:14:00Z",
        content: "The bridge contract is snapshot, subscribe, then the command calls. FixtureBridge follows it exactly."
      })
    ]
  );

  const lounge = channel("101", "1107", "lounge", CHANNEL_VOICE, null, []);
  const pairRoom = channel("101", "1108", "pair-room", CHANNEL_VOICE, null, []);

  const guildOne: FixtureGuild = {
    view: {
      id: "101",
      name: "Rust & Friends",
      icon: null,
      initials: "RF",
      unread: true,
      mentions: 2
    },
    accent: "#5865f2",
    groups: [
      group("START HERE", [welcome, rules, announcements]),
      group("PROJECTS", [general, nativeUi, engine]),
      group("VOICE", [lounge, pairRoom])
    ],
    channels: [welcome, rules, announcements, general, nativeUi, engine, lounge, pairRoom],
    members: [
      member(maya, "online"),
      member(boris, "idle"),
      member(cara, "online"),
      member(dev, "dnd"),
      member(elena, "offline"),
      member(jun, "online"),
      member(oxibuild, "online")
    ]
  };

  const critique = channel(
    "102",
    "2101",
    "critique",
    CHANNEL_TEXT,
    "Screenshots, layouts and sharp eyes.",
    [
      message({
        id: "2201",
        author: sol,
        at: "2026-12-09T10:10:00Z",
        content: "The rail reads well at 72 px. The selected guild needs a stronger shape change, not just a colour change."
      }),
      message({
        id: "2202",
        author: cara,
        at: "2026-12-09T10:14:00Z",
        content: "Agreed. Rounded square while selected, circle while idle. One shape change is enough.",
        reactions: [reaction("👍", 3)]
      }),
      message({
        id: "2203",
        author: maya,
        at: "2026-12-09T10:18:00Z",
        content: "The fixture world in the prototype is intentionally small, so layout problems show up early."
      })
    ]
  );

  const resources = channel(
    "102",
    "2102",
    "resources",
    CHANNEL_TEXT,
    "Links and reference material.",
    [
      message({
        id: "2204",
        author: cara,
        at: "2026-12-09T10:22:00Z",
        content: "Styling reference is docs/styling.md in the gpuix-svelte package. Stick to flexbox and the listed properties.",
        attachments: [
          {
            id: "2301",
            filename: "native-layout-notes.txt",
            url: "",
            contentType: "text/plain",
            size: 4096,
            width: null,
            height: null,
            description: "Local fixture attachment, never fetched",
            isImage: false
          }
        ]
      })
    ]
  );

  const designGeneral = channel(
    "102",
    "2103",
    "general",
    CHANNEL_TEXT,
    "Design lounge chatter.",
    [
      message({
        id: "2205",
        author: sol,
        at: "2026-12-09T15:01:00Z",
        content: "Guild two exists so the rail has somewhere to go. Clicking it replaces the channel groups and members."
      }),
      message({
        id: "2206",
        author: elena,
        at: "2026-12-09T15:03:00Z",
        content: "Unread state is part of the fixture snapshot too. Nothing marks itself read yet."
      })
    ]
  );

  const assets = channel(
    "102",
    "2104",
    "assets",
    CHANNEL_TEXT,
    "Images, icons and type samples.",
    [
      message({
        id: "2207",
        author: sol,
        at: "2026-12-09T15:06:00Z",
        content: "No remote images in the prototype. Avatars and guild icons fall back to initials, so the window renders offline."
      })
    ]
  );

  const designVoice = channel("102", "2105", "studio", CHANNEL_VOICE, null, []);

  const guildTwo: FixtureGuild = {
    view: {
      id: "102",
      name: "Design Lounge",
      icon: null,
      initials: "DL",
      unread: false,
      mentions: 0
    },
    accent: "#eb459e",
    groups: [
      group("DESIGN", [critique, resources]),
      group("LOUNGE", [designGeneral, assets]),
      group("VOICE", [designVoice])
    ],
    channels: [critique, resources, designGeneral, assets, designVoice],
    members: [member(maya, "online"), member(cara, "online"), member(sol, "idle"), member(elena, "offline")]
  };

  const nightGeneral = channel(
    "103",
    "3101",
    "general",
    CHANNEL_TEXT,
    "Late shift only.",
    [
      message({
        id: "3201",
        author: boris,
        at: "2026-12-09T22:01:00Z",
        content: "Third guild, smaller fixture. It proves the rail selection is not hard-coded to two servers."
      }),
      message({
        id: "3202",
        author: finn,
        at: "2026-12-09T22:04:00Z",
        content: "The member list changes with the guild, and the DM home button clears the guild selection."
      })
    ]
  );

  const offTopic = channel(
    "103",
    "3102",
    "off-topic",
    CHANNEL_TEXT,
    "Anything but the build.",
    [
      message({
        id: "3203",
        author: dev,
        at: "2026-12-09T22:08:00Z",
        content: "Fixture data is faster than a staging account and cannot leak anything."
      })
    ]
  );

  const nightVoice = channel("103", "3103", "night-owl", CHANNEL_VOICE, null, []);

  const guildThree: FixtureGuild = {
    view: {
      id: "103",
      name: "Night Shift",
      icon: null,
      initials: "NS",
      unread: false,
      mentions: 0
    },
    accent: "#23a55a",
    groups: [
      group("THE SHOP", [nightGeneral, offTopic]),
      group("VOICE", [nightVoice])
    ],
    channels: [nightGeneral, offTopic, nightVoice],
    members: [member(boris, "dnd"), member(dev, "online"), member(finn, "offline")]
  };

  const mayaDm: FixtureDm = {
    view: {
      id: "4101",
      name: "Maya",
      avatar: "",
      group: false,
      unread: false,
      mentions: 0
    },
    recipients: [maya],
    messages: [
      message({
        id: "4201",
        author: maya,
        at: "2026-12-09T16:01:00Z",
        content: "The fixture bridge looks good. Does the UI care where snapshots come from?"
      }),
      message({
        id: "4202",
        author: me,
        at: "2026-12-09T16:02:00Z",
        content: "No. App takes a bridge prop and every view reads the snapshot."
      }),
      message({
        id: "4203",
        author: maya,
        at: "2026-12-09T16:03:00Z",
        content: "Then the IPC bridge can be swapped in underneath it."
      })
    ]
  };

  const crewDm: FixtureDm = {
    view: {
      id: "4102",
      name: "Rust crew",
      avatar: "",
      group: true,
      unread: true,
      mentions: 1
    },
    recipients: [boris, cara, maya],
    messages: [
      message({
        id: "4204",
        author: boris,
        at: "2026-12-09T17:01:00Z",
        content: "Group DMs use the same ChannelView and MessageView as a guild channel. Only the recipients differ."
      }),
      message({
        id: "4205",
        author: cara,
        at: "2026-12-09T17:02:00Z",
        content: "Home in the guild rail shows this list instead of channel groups."
      }),
      message({
        id: "4206",
        author: maya,
        at: "2026-12-09T17:03:00Z",
        content: "Good. One component tree, three navigation states: guild, channel, DM."
      })
    ]
  };

  return {
    me,
    guilds: [guildOne, guildTwo, guildThree],
    dms: [mayaDm, crewDm],
    initialGuildId: "101",
    initialChannelId: "1104"
  };
}

function member(user: UserView, status: MemberView["status"]): MemberView {
  return {
    id: user.id,
    name: user.displayName,
    username: user.username,
    avatar: user.avatar,
    color: user.color,
    status,
    bot: user.bot
  };
}

export function allChannels(world: FixtureWorld): FixtureChannel[] {
  return world.guilds.flatMap((guild) => guild.channels);
}

export function findChannel(world: FixtureWorld, id: string): FixtureChannel | null {
  return allChannels(world).find((entry) => entry.id === id) ?? null;
}

export function findGuild(world: FixtureWorld, id: string): FixtureGuild | null {
  return world.guilds.find((entry) => entry.view.id === id) ?? null;
}

export function findDm(world: FixtureWorld, id: string): FixtureDm | null {
  return world.dms.find((entry) => entry.view.id === id) ?? null;
}

export function firstChannelId(guild: FixtureGuild): string {
  for (const group of guild.groups) {
    const text = group.channels.find((entry) => entry.kind !== CHANNEL_VOICE);
    if (text) return text.id;
  }
  return guild.channels[0]?.id ?? "";
}

export function channelKindLabel(kind: number): string {
  if (kind === CHANNEL_VOICE) return "voice";
  if (kind === CHANNEL_ANNOUNCEMENT) return "announcement";
  if (kind === CHANNEL_DM || kind === CHANNEL_GROUP_DM) return "direct message";
  return "text";
}
