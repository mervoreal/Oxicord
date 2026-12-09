//! The serializable state the Svelte frontend draws. Nothing in here knows
//! about a window, a toolkit or the network, so the same snapshot is made on
//! every platform and tested without one.

use std::collections::HashSet;

use oxicord_media::cdn;
use oxicord_model::{
    Attachment, Channel, ChannelType, Embed, Message, MessageType, Permissions, Snowflake, Status,
    User,
};
use oxicord_store::{Entry, Store};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    LoggedOut,
    Connecting,
    Ready,
    Failed,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Self::LoggedOut => "logged_out",
            Self::Connecting => "connecting",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub status: &'static str,
    pub connection: String,
    pub error: Option<String>,
    pub me: Option<UserView>,
    pub selected_guild: Option<Snowflake>,
    pub guilds: Vec<GuildView>,
    pub channels: Vec<ChannelGroupView>,
    pub dms: Vec<DmView>,
    pub selected: Option<ChannelView>,
    pub members: Vec<MemberView>,
    pub member_list_loaded: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserView {
    pub id: Snowflake,
    pub username: String,
    pub display_name: String,
    pub avatar: String,
    pub color: Option<String>,
    pub bot: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuildView {
    pub id: Snowflake,
    pub name: String,
    pub icon: Option<String>,
    pub initials: String,
    pub unread: bool,
    pub mentions: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelGroupView {
    pub category: Option<String>,
    pub channels: Vec<ChannelRowView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelRowView {
    pub id: Snowflake,
    pub name: String,
    pub kind: u8,
    pub unread: bool,
    pub mentions: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DmView {
    pub id: Snowflake,
    pub name: String,
    pub avatar: String,
    pub group: bool,
    pub unread: bool,
    pub mentions: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelView {
    pub id: Snowflake,
    pub name: String,
    pub topic: Option<String>,
    pub guild_id: Option<Snowflake>,
    pub kind: u8,
    pub can_send: bool,
    pub has_more: bool,
    pub loading: bool,
    pub recipients: Vec<UserView>,
    pub messages: Vec<MessageView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    pub id: Snowflake,
    pub author: UserView,
    pub author_name: String,
    pub author_color: Option<String>,
    pub timestamp: String,
    pub edited: Option<String>,
    pub content: String,
    pub system: bool,
    pub pinned: bool,
    pub attachments: Vec<AttachmentView>,
    pub embeds: Vec<EmbedView>,
    pub reactions: Vec<ReactionView>,
    pub reply: Option<ReplyView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentView {
    pub id: Snowflake,
    pub filename: String,
    pub url: String,
    pub content_type: Option<String>,
    pub size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub description: Option<String>,
    pub is_image: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedView {
    pub title: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub color: Option<String>,
    pub image: Option<String>,
    pub thumbnail: Option<String>,
    pub author: Option<String>,
    pub footer: Option<String>,
    pub fields: Vec<EmbedFieldView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedFieldView {
    pub name: String,
    pub value: String,
    pub inline: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReactionView {
    pub emoji: String,
    pub image: Option<String>,
    pub count: u32,
    pub me: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyView {
    pub author_name: String,
    pub content: String,
    pub deleted: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberView {
    pub id: Snowflake,
    pub name: String,
    pub username: String,
    pub avatar: String,
    pub color: Option<String>,
    pub status: &'static str,
    pub bot: bool,
}

fn color(value: Option<u32>) -> Option<String> {
    value.filter(|c| *c != 0).map(|c| format!("#{c:06x}"))
}

fn status_name(status: Status) -> &'static str {
    match status {
        Status::Online => "online",
        Status::Idle => "idle",
        Status::Dnd => "dnd",
        Status::Offline => "offline",
    }
}

fn user_view(store: &Store, user: &User, guild: Option<Snowflake>) -> UserView {
    let (name, role_color) = match guild {
        Some(id) => store.member_look(id, user),
        None => (user.display_name().to_owned(), None),
    };
    UserView {
        id: user.id,
        username: user.username.clone(),
        display_name: name,
        avatar: cdn::user_avatar(user.id, user.avatar.as_deref(), 64),
        color: color(role_color),
        bot: user.bot,
    }
}

fn initials(name: &str) -> String {
    let mut out: String = name
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .collect();
    if out.is_empty() {
        out = name.trim().chars().take(2).collect();
    }
    out.to_uppercase()
}

fn guild_view(store: &Store, guild: &oxicord_model::Guild) -> GuildView {
    let mut unread = false;
    let mut mentions = 0;
    for group in store.channel_groups(guild.id) {
        for channel in group.channels {
            let state = store.unread(channel.id);
            unread |= state.unread;
            mentions += state.mentions;
        }
    }
    GuildView {
        id: guild.id,
        name: guild.name.clone(),
        icon: guild
            .icon
            .as_deref()
            .map(|hash| cdn::guild_icon(guild.id, hash, 96)),
        initials: initials(&guild.name),
        unread,
        mentions,
    }
}

fn channel_rows(store: &Store, guild: Snowflake) -> Vec<ChannelGroupView> {
    store
        .channel_groups(guild)
        .into_iter()
        .map(|group| ChannelGroupView {
            category: group.category.map(|c| c.name.clone().unwrap_or_default()),
            channels: group
                .channels
                .into_iter()
                .filter(|channel| channel.kind != ChannelType::GuildCategory)
                .map(|channel| {
                    let state = store.unread(channel.id);
                    ChannelRowView {
                        id: channel.id,
                        name: channel.name.clone().unwrap_or_else(|| "channel".into()),
                        kind: channel.kind as u8,
                        unread: state.unread,
                        mentions: state.mentions,
                    }
                })
                .collect(),
        })
        .collect()
}

fn dm_view(store: &Store, channel: &Channel) -> DmView {
    let group = channel.kind == ChannelType::GroupDm;
    let avatar = match channel.icon.as_deref() {
        Some(hash) => cdn::group_icon(channel.id, hash, 64),
        None => channel
            .recipients
            .first()
            .map(|user| cdn::user_avatar(user.id, user.avatar.as_deref(), 64))
            .unwrap_or_else(|| cdn::default_avatar(channel.id)),
    };
    let state = store.unread(channel.id);
    DmView {
        id: channel.id,
        name: store.dm_name(channel),
        avatar,
        group,
        unread: state.unread,
        mentions: state.mentions,
    }
}

fn attachment_view(attachment: &Attachment) -> AttachmentView {
    AttachmentView {
        id: attachment.id,
        filename: attachment.filename.clone(),
        url: attachment.url.clone(),
        content_type: attachment.content_type.clone(),
        size: attachment.size,
        width: attachment.width,
        height: attachment.height,
        description: attachment.description.clone(),
        is_image: attachment.is_image(),
    }
}

fn embed_view(embed: &Embed) -> EmbedView {
    EmbedView {
        title: embed.title.clone(),
        description: embed.description.clone(),
        url: embed.url.clone(),
        color: color(embed.color),
        image: embed.image.as_ref().and_then(|i| i.url.clone()),
        thumbnail: embed.thumbnail.as_ref().and_then(|t| t.url.clone()),
        author: embed.author.as_ref().map(|a| a.name.clone()),
        footer: embed.footer.as_ref().map(|f| f.text.clone()),
        fields: embed
            .fields
            .iter()
            .map(|field| EmbedFieldView {
                name: field.name.clone(),
                value: field.value.clone(),
                inline: field.inline,
            })
            .collect(),
    }
}

fn preview(text: &str, limit: usize) -> String {
    let text = text.trim();
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        out.push_str("...");
    }
    out
}

fn reply_view(
    store: &Store,
    message: &Message,
    guild: Option<Snowflake>,
) -> Option<ReplyView> {
    let reference = message.message_reference.as_ref()?;
    let target = message.referenced_message.as_deref().or_else(|| {
        reference
            .message_id
            .and_then(|id| store.timeline(message.channel_id)?.get(id))
    });
    match target {
        Some(target) => {
            let name = match guild {
                Some(id) => store.member_look(id, &target.author).0,
                None => target.author.display_name().to_owned(),
            };
            Some(ReplyView {
                author_name: name,
                content: preview(&target.content, 120),
                deleted: false,
            })
        }
        None => Some(ReplyView {
            author_name: String::new(),
            content: "Original message was deleted".into(),
            deleted: true,
        }),
    }
}

fn message_view(store: &Store, message: &Message, guild: Option<Snowflake>) -> MessageView {
    let (author_name, author_color) = match guild {
        Some(id) => store.member_look(id, &message.author),
        None => (message.author.display_name().to_owned(), None),
    };
    MessageView {
        id: message.id,
        author: user_view(store, &message.author, guild),
        author_name,
        author_color: color(author_color),
        timestamp: message.timestamp.to_rfc3339(),
        edited: message.edited_timestamp.map(|t| t.to_rfc3339()),
        content: message.content.clone(),
        system: !MessageType::is_regular(message.kind),
        pinned: message.pinned,
        attachments: message.attachments.iter().map(attachment_view).collect(),
        embeds: message.embeds.iter().map(embed_view).collect(),
        reactions: message
            .reactions
            .iter()
            .map(|reaction| ReactionView {
                emoji: reaction.emoji.name.clone().unwrap_or_default(),
                image: reaction
                    .emoji
                    .id
                    .map(|id| cdn::emoji(id, 32)),
                count: reaction.count,
                me: reaction.me,
            })
            .collect(),
        reply: reply_view(store, message, guild),
    }
}

fn channel_view(
    store: &Store,
    channel: &Channel,
    loading: bool,
) -> ChannelView {
    let guild = channel.guild_id;
    let timeline = store.timeline(channel.id);
    let messages = timeline
        .map(|timeline| {
            timeline
                .messages()
                .iter()
                .map(|message| message_view(store, message, guild))
                .collect()
        })
        .unwrap_or_default();
    let name = if channel.kind.is_dm() {
        store.dm_name(channel)
    } else {
        channel.name.clone().unwrap_or_else(|| "channel".into())
    };
    ChannelView {
        id: channel.id,
        name,
        topic: channel.topic.clone(),
        guild_id: guild,
        kind: channel.kind as u8,
        can_send: store.permissions_in(channel).contains(Permissions::SEND_MESSAGES),
        has_more: timeline.is_some_and(|t| t.has_more_before()),
        loading,
        recipients: channel
            .recipients
            .iter()
            .map(|user| user_view(store, user, None))
            .collect(),
        messages,
    }
}

fn member_views(store: &Store, guild: Snowflake) -> Vec<MemberView> {
    let Some(list) = store.member_list(guild) else {
        return Vec::new();
    };
    list.entries()
        .iter()
        .flatten()
        .filter_map(|entry| match entry {
            Entry::Member { user, nick, roles } => {
                let user = store.user(*user)?;
                let name = nick
                    .as_deref()
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| user.display_name())
                    .to_owned();
                Some(MemberView {
                    id: user.id,
                    name,
                    username: user.username.clone(),
                    avatar: cdn::user_avatar(user.id, user.avatar.as_deref(), 64),
                    color: color(store.member_color(guild, roles)),
                    status: status_name(store.presence(user.id)),
                    bot: user.bot,
                })
            }
            Entry::Group { .. } => None,
        })
        .collect()
}

/// Builds the whole frontend state from the store. The selected channel and
/// the guild whose sidebar is open are the only input the view needs beyond
/// the store itself.
pub fn snapshot(
    store: &Store,
    phase: Phase,
    connection: String,
    error: Option<String>,
    selected: Option<Snowflake>,
    selected_guild: Option<Snowflake>,
    loading: &HashSet<Snowflake>,
) -> Snapshot {
    let me = store.me().map(|user| user_view(store, user, None));
    let guilds = store.guilds().map(|guild| guild_view(store, guild)).collect();
    let channels = selected_guild
        .map(|guild| channel_rows(store, guild))
        .unwrap_or_default();
    let dms = store.dm_channels().into_iter().map(|c| dm_view(store, c)).collect();
    let selected_view = selected
        .and_then(|id| store.channel(id))
        .map(|channel| channel_view(store, channel, loading.contains(&channel.id)));
    let member_list_loaded = selected_guild
        .and_then(|guild| store.member_list(guild))
        .is_some();
    let members = selected_guild.map(|guild| member_views(store, guild)).unwrap_or_default();

    Snapshot {
        status: phase.as_str(),
        connection,
        error,
        me,
        selected_guild,
        guilds,
        channels,
        dms,
        selected: selected_view,
        members,
        member_list_loaded,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use oxicord_model::{Snowflake, gateway::DispatchEvent};
    use serde_json::{Value, json};

    use super::*;

    fn apply(store: &mut Store, name: &str, data: Value) {
        store.apply(DispatchEvent::parse(name, data).unwrap());
    }

    /// One guild with a category and a channel, plus a DM. Mirrors the
    /// fixture the store's reducer tests use.
    fn ready() -> Value {
        json!({
            "user": { "id": "1", "username": "me", "global_name": "Me" },
            "session_id": "s",
            "users": [{ "id": "2", "username": "ada", "global_name": "Ada" }],
            "guilds": [{
                "id": "100",
                "properties": { "name": "Home", "owner_id": "1" },
                "roles": [{
                    "id": "100",
                    "name": "@everyone",
                    "permissions": "3072"
                }],
                "channels": [
                    { "id": "10", "type": 4, "name": "Text", "position": 0 },
                    { "id": "11", "type": 0, "name": "general", "parent_id": "10",
                      "position": 1, "last_message_id": "600" }
                ]
            }],
            "private_channels": [{
                "id": "50", "type": 1, "recipient_ids": ["2"],
                "last_message_id": "900"
            }],
            "read_state": {
                "entries": [
                    { "id": "11", "last_message_id": "500", "mention_count": 2 },
                    { "id": "50", "last_message_id": "800", "mention_count": 0 }
                ]
            }
        })
    }

    fn message(channel: u64, id: u64, author: u64, content: &str) -> Value {
        json!({
            "id": id.to_string(),
            "channel_id": channel.to_string(),
            "guild_id": if channel == 50 { Value::Null } else { json!("100") },
            "author": { "id": author.to_string(), "username": format!("user{author}"), "global_name": "Ada" },
            "content": content,
            "timestamp": "2026-12-09T12:00:00+00:00"
        })
    }

    fn store_with_ready() -> Store {
        let mut store = Store::new();
        apply(&mut store, "READY", ready());
        store
    }

    #[test]
    fn ready_becomes_the_sidebar_and_the_dm_list() {
        let store = store_with_ready();
        let view = snapshot(
            &store,
            Phase::Ready,
            "connected".into(),
            None,
            None,
            Some(Snowflake(100)),
            &HashSet::new(),
        );

        assert_eq!(view.status, "ready");
        assert_eq!(view.guilds.len(), 1);
        assert_eq!(view.guilds[0].name, "Home");
        assert!(view.guilds[0].unread);
        assert_eq!(view.guilds[0].mentions, 2);
        assert_eq!(view.channels.len(), 1);
        assert_eq!(view.channels[0].category.as_deref(), Some("Text"));
        assert_eq!(view.channels[0].channels[0].name, "general");
        assert_eq!(view.channels[0].channels[0].kind, 0);
        assert_eq!(view.dms.len(), 1);
        assert_eq!(view.dms[0].name, "Ada");
        assert!(view.dms[0].unread);
    }

    #[test]
    fn a_selected_channel_carries_history_and_authors() {
        let mut store = store_with_ready();
        store.open_channel(Snowflake(11));
        let page: Vec<Message> = vec![serde_json::from_value(message(11, 700, 2, "hello **world**")).unwrap()];
        store.set_history(Snowflake(11), page, 50);

        let view = snapshot(
            &store,
            Phase::Ready,
            "connected".into(),
            None,
            Some(Snowflake(11)),
            Some(Snowflake(100)),
            &HashSet::new(),
        );

        let selected = view.selected.expect("the channel is open");
        assert_eq!(selected.name, "general");
        assert!(selected.can_send);
        assert_eq!(selected.messages.len(), 1);
        assert_eq!(selected.messages[0].author_name, "Ada");
        assert_eq!(selected.messages[0].content, "hello **world**");
        assert!(!selected.messages[0].system);
        assert!(view.member_list_loaded == false);
    }

    #[test]
    fn ids_and_author_fields_keep_their_frontend_names() {
        let store = store_with_ready();
        let view = snapshot(
            &store,
            Phase::Ready,
            "connected".into(),
            None,
            None,
            Some(Snowflake(100)),
            &HashSet::new(),
        );
        let json = serde_json::to_value(view).unwrap();
        assert_eq!(json["selectedGuild"], "100");
        assert_eq!(json["guilds"][0]["id"], "100");
        assert_eq!(json["status"], "ready");
        assert!(json.get("selected_guild").is_none());
    }

    #[test]
    fn loading_is_reported_on_the_open_channel() {
        let store = store_with_ready();
        let loading = HashSet::from([Snowflake(11)]);
        let view = snapshot(
            &store,
            Phase::Ready,
            "connected".into(),
            None,
            Some(Snowflake(11)),
            Some(Snowflake(100)),
            &loading,
        );
        assert!(view.selected.unwrap().loading);
    }

    #[test]
    fn preview_trims_and_marks_the_cut() {
        assert_eq!(preview("short", 20), "short");
        assert_eq!(preview("  a long message  ", 4), "a lo...");
    }

    #[test]
    fn initials_take_one_letter_per_word() {
        assert_eq!(initials("Low iq gaymers"), "LI");
        assert_eq!(initials("Oxicord"), "O");
        assert_eq!(initials("  "), "");
    }
}
