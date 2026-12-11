//! HTTP and WebSocket surface for the local server.

use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use axum::{
    Json, Router,
    extract::{
        FromRequestParts, Path, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{StatusCode, request::Parts},
    response::IntoResponse,
    routing::{get, post},
};
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::{
    auth,
    domain::{
        Account, ApiError, Channel, Envelope, Guild, Id, Invite, NewInvite, Provider, Role,
        StoreError,
    },
    store::Store,
};

pub const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
const DEFAULT_PAGE: u32 = 50;
const MAX_PAGE: u32 = 200;

pub struct ServerState {
    pub store: Arc<dyn Store>,
    pub events: broadcast::Sender<Envelope>,
}

impl ServerState {
    pub fn new(store: Arc<dyn Store>) -> Self {
        let (events, _) = broadcast::channel(512);
        Self { store, events }
    }
}

pub fn app(state: Arc<ServerState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/auth/register", post(register))
        .route("/auth/login", post(login))
        .route("/me", get(me))
        .route("/bootstrap", get(bootstrap))
        .route("/guilds", post(create_guild))
        .route("/guilds/:guild/channels", post(create_channel))
        .route("/guilds/:guild/invites", post(create_invite))
        .route("/invites/:code/accept", post(accept_invite))
        .route("/channels/:channel/messages", get(list_messages).post(send_message))
        .route("/events", get(events))
        .with_state(state)
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}

fn engine() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "status": "ok", "provider": "oxicord" }))
}

struct Auth(Account);

#[async_trait]
impl FromRequestParts<Arc<ServerState>> for Auth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<ServerState>,
    ) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or_else(|| ApiError::unauthorized("missing bearer token"))?;
        authenticate(state, token).await.map(Auth)
    }
}

async fn authenticate(
    state: &Arc<ServerState>,
    token: &str,
) -> Result<Account, ApiError> {
    let hash = auth::token_hash(token);
    state
        .store
        .account_for_token(&hash)
        .await?
        .ok_or_else(|| ApiError::unauthorized("invalid or expired token"))
}

#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
}

#[derive(Serialize)]
struct AuthResponse {
    account: Account,
    token: String,
}

fn valid_username(username: &str) -> bool {
    let len = username.chars().count();
    (3..=32).contains(&len)
        && username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

fn valid_password(password: &str) -> bool {
    (8..=256).contains(&password.chars().count())
}

async fn register(
    State(state): State<Arc<ServerState>>,
    Json(body): Json<Credentials>,
) -> Result<(StatusCode, Json<AuthResponse>), ApiError> {
    let username = body.username.trim();
    if !valid_username(username) {
        return Err(ApiError::bad_request(
            "invalid_username",
            "username must be 3-32 characters of letters, digits, '.', '_' or '-'",
        ));
    }
    if !valid_password(&body.password) {
        return Err(ApiError::bad_request(
            "invalid_password",
            "password must be 8-256 characters",
        ));
    }
    let hash = auth::hash_password(&body.password)
        .map_err(|error| ApiError::internal(format!("password hashing failed: {error}")))?;
    let account = match state.store.create_account(username, &hash, now_ms()).await {
        Ok(account) => account,
        Err(StoreError(message)) if message == "username_taken" => {
            return Err(ApiError::conflict("username is already registered"));
        }
        Err(error) => return Err(error.into()),
    };
    let (token, token_hash) = auth::new_token();
    state.store.add_session(&token_hash, account.id, now_ms()).await?;
    Ok((StatusCode::CREATED, Json(AuthResponse { account, token })))
}

async fn login(
    State(state): State<Arc<ServerState>>,
    Json(body): Json<Credentials>,
) -> Result<Json<AuthResponse>, ApiError> {
    let username = body.username.trim();
    let secret = state
        .store
        .account_auth(username)
        .await?
        .ok_or_else(|| ApiError::unauthorized("invalid username or password"))?;
    if !auth::verify_password(&body.password, &secret.password_hash) {
        return Err(ApiError::unauthorized("invalid username or password"));
    }
    let (token, token_hash) = auth::new_token();
    state.store.add_session(&token_hash, secret.account.id, now_ms()).await?;
    Ok(Json(AuthResponse { account: secret.account, token }))
}

async fn me(Auth(account): Auth) -> Json<Account> {
    Json(account)
}

#[derive(Serialize)]
struct BootstrapGuild {
    #[serde(flatten)]
    guild: Guild,
    role: Role,
    channels: Vec<Channel>,
    members: Vec<BootstrapMember>,
}

#[derive(Serialize)]
struct BootstrapMember {
    id: Id,
    username: String,
    role: Role,
}

#[derive(Serialize)]
struct Bootstrap {
    account: Account,
    guilds: Vec<BootstrapGuild>,
    provider: Provider,
}

async fn bootstrap(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
) -> Result<Json<Bootstrap>, ApiError> {
    let access = state.store.guilds_for(account.id).await?;
    let mut guilds = Vec::with_capacity(access.len());
    for entry in access {
        let members = state
            .store
            .members(entry.guild.id)
            .await?
            .into_iter()
            .map(|member| BootstrapMember {
                id: member.account.id,
                username: member.account.username,
                role: member.role,
            })
            .collect();
        guilds.push(BootstrapGuild {
            guild: entry.guild,
            role: entry.role,
            channels: entry.channels,
            members,
        });
    }
    Ok(Json(Bootstrap { account, guilds, provider: Provider::Oxicord }))
}

#[derive(Deserialize)]
struct NewGuild {
    name: String,
}

async fn create_guild(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Json(body): Json<NewGuild>,
) -> Result<(StatusCode, Json<Guild>), ApiError> {
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError::bad_request("invalid_name", "guild name must be 1-64 characters"));
    }
    let guild = state.store.create_guild(name, account.id, now_ms()).await?;
    Ok((StatusCode::CREATED, Json(guild)))
}

#[derive(Deserialize)]
struct NewChannel {
    name: String,
    #[serde(default)]
    readonly: bool,
}

async fn create_channel(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path(guild): Path<Id>,
    Json(body): Json<NewChannel>,
) -> Result<(StatusCode, Json<Channel>), ApiError> {
    require_manager(&state, guild, account.id).await?;
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError::bad_request("invalid_name", "channel name must be 1-64 characters"));
    }
    let channel = state
        .store
        .create_channel(guild, name, body.readonly, now_ms())
        .await?;
    Ok((StatusCode::CREATED, Json(channel)))
}

async fn require_manager(
    state: &Arc<ServerState>,
    guild: Id,
    account: Id,
) -> Result<Role, ApiError> {
    let role = state
        .store
        .role(guild, account)
        .await?
        .ok_or_else(|| ApiError::forbidden("not a member of this guild"))?;
    if !role.can_manage() {
        return Err(ApiError::forbidden("owner or admin role required"));
    }
    Ok(role)
}

#[derive(Deserialize)]
struct NewInviteBody {
    #[serde(default)]
    role: Option<Role>,
    #[serde(default)]
    max_uses: Option<u32>,
    #[serde(default)]
    expires_in_secs: Option<u64>,
}

fn invite_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("operating system randomness");
    bytes.iter().map(|byte| ALPHABET[*byte as usize % ALPHABET.len()] as char).collect()
}

async fn create_invite(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path(guild): Path<Id>,
    Json(body): Json<NewInviteBody>,
) -> Result<(StatusCode, Json<Invite>), ApiError> {
    require_manager(&state, guild, account.id).await?;
    let role = body.role.unwrap_or(Role::Member);
    if role == Role::Owner {
        return Err(ApiError::bad_request("invalid_role", "invites cannot grant ownership"));
    }
    if body.max_uses.unwrap_or(0) > 1000 {
        return Err(ApiError::bad_request("invalid_uses", "max_uses must be 0-1000"));
    }
    let expires_at = body
        .expires_in_secs
        .map(|seconds| now_ms() + (seconds.min(60 * 60 * 24 * 365) as i64) * 1000);
    for _ in 0..4 {
        let invite = NewInvite {
            code: invite_code(),
            guild_id: guild,
            role,
            created_by: account.id,
            max_uses: body.max_uses.unwrap_or(0),
            expires_at,
            channel_id: None,
            provider: Provider::Oxicord,
        };
        match state.store.create_invite(invite).await {
            Ok(invite) => return Ok((StatusCode::CREATED, Json(invite))),
            Err(StoreError(message)) if message == "invite_exists" => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(ApiError::internal("could not allocate an invite code"))
}

#[derive(Serialize)]
struct AcceptedInvite {
    invite: Invite,
}

async fn accept_invite(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path(code): Path<String>,
) -> Result<Json<AcceptedInvite>, ApiError> {
    let invite = state
        .store
        .redeem_invite(&code, account.id, now_ms())
        .await?
        .ok_or_else(|| ApiError::not_found("invite is invalid, expired or used up"))?;
    Ok(Json(AcceptedInvite { invite }))
}

#[derive(Deserialize)]
struct MessageQuery {
    before: Option<Id>,
    after: Option<Id>,
    limit: Option<u32>,
}

#[derive(Serialize)]
struct Messages {
    messages: Vec<Envelope>,
    provider: Provider,
}

async fn list_messages(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path(channel): Path<Id>,
    Query(query): Query<MessageQuery>,
) -> Result<Json<Messages>, ApiError> {
    let channel = readable_channel(&state, channel, account.id).await?;
    let limit = query.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let messages = if query.after.is_some() {
        state.store.messages_after(channel.id, query.after, limit).await?
    } else {
        state.store.messages_before(channel.id, query.before, limit).await?
    };
    Ok(Json(Messages { messages, provider: Provider::Oxicord }))
}

async fn readable_channel(
    state: &Arc<ServerState>,
    channel: Id,
    account: Id,
) -> Result<Channel, ApiError> {
    let channel = state
        .store
        .channel(channel)
        .await?
        .ok_or_else(|| ApiError::not_found("channel not found"))?;
    if channel.provider != Provider::Oxicord {
        return Err(ApiError::forbidden("this server does not serve that provider"));
    }
    state
        .store
        .role(channel.guild_id, account)
        .await?
        .ok_or_else(|| ApiError::forbidden("not a member of this guild"))?;
    Ok(channel)
}

#[derive(Deserialize)]
struct NewMessage {
    nonce: String,
    payload: String,
    #[serde(default)]
    payload_encoding: Option<String>,
}

#[derive(Serialize)]
struct SentMessage {
    message: Envelope,
    created: bool,
}

async fn send_message(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path(channel): Path<Id>,
    Json(body): Json<NewMessage>,
) -> Result<Json<SentMessage>, ApiError> {
    let channel = readable_channel(&state, channel, account.id).await?;
    let role = state
        .store
        .role(channel.guild_id, account.id)
        .await?
        .ok_or_else(|| ApiError::forbidden("not a member of this guild"))?;
    if !role.can_send(channel.readonly) {
        return Err(ApiError::forbidden("this channel is read-only"));
    }
    if body.payload_encoding.as_deref().is_some_and(|value| value != "base64") {
        return Err(ApiError::bad_request(
            "invalid_encoding",
            "only base64 payloads are accepted",
        ));
    }
    let nonce = body.nonce.trim();
    if nonce.is_empty() || nonce.len() > 64 {
        return Err(ApiError::bad_request("invalid_nonce", "nonce must be 1-64 bytes"));
    }
    if body.payload.len() > MAX_PAYLOAD_BYTES * 2 {
        return Err(ApiError::bad_request("payload_too_large", "payload is too large"));
    }
    let decoded = engine()
        .decode(body.payload.as_bytes())
        .map_err(|_| ApiError::bad_request("invalid_payload", "payload is not base64"))?;
    if decoded.len() > MAX_PAYLOAD_BYTES {
        return Err(ApiError::bad_request(
            "payload_too_large",
            "payload exceeds 64 KiB",
        ));
    }
    let (message, created) = state
        .store
        .append_message(channel.id, account.id, nonce, &body.payload, now_ms())
        .await?;
    if created {
        let _ = state.events.send(message.clone());
    }
    Ok(Json(SentMessage { message, created }))
}

#[derive(Deserialize)]
struct EventsQuery {
    token: String,
}

async fn events(
    State(state): State<Arc<ServerState>>,
    Query(query): Query<EventsQuery>,
    upgrade: WebSocketUpgrade,
) -> Result<impl IntoResponse, ApiError> {
    let account = authenticate(&state, &query.token).await?;
    Ok(upgrade.on_upgrade(move |socket| socket_loop(socket, state, account)))
}

async fn allowed_channels(
    state: &Arc<ServerState>,
    account: Id,
) -> Result<HashSet<Id>, StoreError> {
    let mut allowed = HashSet::new();
    for access in state.store.guilds_for(account).await? {
        for channel in access.channels {
            allowed.insert(channel.id);
        }
    }
    Ok(allowed)
}

async fn socket_loop(socket: WebSocket, state: Arc<ServerState>, account: Account) {
    let (mut sink, mut stream) = socket.split();
    let mut events = state.events.subscribe();
    let mut allowed = allowed_channels(&state, account.id).await.unwrap_or_default();
    let ready = serde_json::json!({
        "type": "ready",
        "account": account,
        "provider": "oxicord",
    });
    if sink.send(Message::Text(ready.to_string())).await.is_err() {
        return;
    }
    let mut refresh = tokio::time::interval(Duration::from_secs(5));
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    None | Some(Err(_)) => break,
                    Some(Ok(Message::Close(_))) => break,
                    Some(Ok(Message::Ping(payload))) => {
                        if sink.send(Message::Pong(payload)).await.is_err() { break; }
                    }
                    Some(Ok(_)) => {}
                }
            }
            event = events.recv() => {
                let Ok(envelope) = event else { continue };
                if !allowed.contains(&envelope.channel_id) { continue; }
                let payload = serde_json::json!({"type": "message", "envelope": envelope});
                if sink.send(Message::Text(payload.to_string())).await.is_err() { break; }
            }
            _ = refresh.tick() => {
                if let Ok(next) = allowed_channels(&state, account.id).await {
                    allowed = next;
                }
            }
        }
    }
}
