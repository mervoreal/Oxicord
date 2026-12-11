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
use ed25519_dalek::{Signature, VerifyingKey};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::{
    auth,
    domain::{
        Account, ApiError, Channel, Device, Envelope, Guild, GuildDevice, Id, Invite, NewInvite,
        Provider, Role, StoreError,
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
        .route("/guilds/:guild/devices", get(guild_devices))
        .route("/devices", get(own_devices).post(create_device))
        .route("/devices/:device/key-package", post(update_key_package))
        .route("/devices/:device/approve", post(approve_device))
        .route("/channels/:channel/mls/claim", post(claim_mls_owner))
        .route("/devices/:device", axum::routing::delete(revoke_device))
        .route("/guilds/:guild/invites", post(create_invite))
        .route("/invites/:code/accept", post(accept_invite))
        .route("/channels/:channel/messages", get(list_messages).post(send_message))
        .route("/channels/:channel/devices", get(channel_devices))
        .route(
            "/channels/:channel/devices/:device/key-package/reserve",
            post(reserve_key_package),
        )
        .route("/channels/:channel/members", post(add_channel_member))
        .route("/channels/:channel/members/:account", axum::routing::delete(remove_channel_member))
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

struct DeviceAuth(Device);

#[async_trait]
impl FromRequestParts<Arc<ServerState>> for DeviceAuth {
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
            .ok_or_else(|| ApiError::unauthorized("missing device token"))?;
        let hash = auth::token_hash(token);
        state
            .store
            .device_for_token(&hash)
            .await?
            .map(DeviceAuth)
            .ok_or_else(|| ApiError::unauthorized("invalid or unapproved device token"))
    }
}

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
    #[serde(default)]
    encrypted: bool,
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
        .create_channel(guild, name, body.readonly, body.encrypted, account.id, now_ms())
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
struct NewDevice {
    name: String,
    credential: String,
    key_package: String,
    signing_key: String,
}

#[derive(Serialize)]
struct CreatedDevice {
    #[serde(flatten)]
    device: Device,
    token: String,
}

fn pairing_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).expect("operating system randomness");
    bytes.iter().map(|byte| ALPHABET[*byte as usize % ALPHABET.len()] as char).collect()
}

fn valid_key_package(value: &str) -> bool {
    if value.len() > 48 * 1024 {
        return false;
    }
    engine()
        .decode(value.as_bytes())
        .map(|bytes| !bytes.is_empty() && bytes.len() <= 32 * 1024)
        .unwrap_or(false)
}

async fn own_devices(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
) -> Result<Json<Vec<Device>>, ApiError> {
    Ok(Json(state.store.devices_for_account(account.id).await?))
}

async fn create_device(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Json(body): Json<NewDevice>,
) -> Result<(StatusCode, Json<CreatedDevice>), ApiError> {
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError::bad_request("invalid_name", "device name must be 1-64 characters"));
    }
    let credential = body.credential.trim();
    if credential.is_empty() || credential.len() > 256 {
        return Err(ApiError::bad_request(
            "invalid_credential",
            "device credential must be 1-256 characters",
        ));
    }
    if !valid_key_package(&body.key_package) {
        return Err(ApiError::bad_request(
            "invalid_key_package",
            "key package must be valid base64 up to 32 KiB",
        ));
    }
    let signing_key = engine()
        .decode(body.signing_key.as_bytes())
        .ok()
        .filter(|bytes| bytes.len() == 32);
    let Some(signing_key) = signing_key else {
        return Err(ApiError::bad_request(
            "invalid_signing_key",
            "signing_key must be a base64 Ed25519 public key",
        ));
    };
    let existing = state.store.devices_for_account(account.id).await?;
    if existing.len() >= 10 {
        return Err(ApiError::conflict("an account may register at most 10 devices"));
    }
    let first = !existing.iter().any(|device| device.authorized);
    let device = Device {
        id: Id(0),
        account_id: account.id,
        name: name.to_owned(),
        credential: credential.to_owned(),
        key_package: body.key_package,
        signing_key: engine().encode(signing_key),
        reserved_channel: None,
        authorized: first,
        pairing_code: (!first).then(pairing_code),
        created_at: now_ms(),
    };
    let (token, token_hash) = auth::new_token();
    let device = state.store.create_device(device, &token_hash).await?;
    Ok((StatusCode::CREATED, Json(CreatedDevice { device, token })))
}

#[derive(Deserialize)]
struct Approval {
    code: String,
    #[serde(default)]
    signature: String,
}

async fn approve_device(
    State(state): State<Arc<ServerState>>,
    DeviceAuth(approver): DeviceAuth,
    Path(device): Path<Id>,
    Json(body): Json<Approval>,
) -> Result<Json<Device>, ApiError> {
    let target = state
        .store
        .device(device)
        .await?
        .ok_or_else(|| ApiError::not_found("device not found"))?;
    if target.account_id != approver.account_id {
        return Err(ApiError::forbidden("a device can only approve its own account"));
    }
    let code = body.code.trim().to_uppercase();
    let message = format!("approve-device:{device}:{code}");
    let key_bytes = engine()
        .decode(approver.signing_key.as_bytes())
        .ok()
        .filter(|bytes| bytes.len() == 32)
        .and_then(|bytes| VerifyingKey::from_bytes(bytes.as_slice().try_into().ok()?).ok());
    let signature_bytes = engine()
        .decode(body.signature.as_bytes())
        .ok()
        .filter(|bytes| bytes.len() == 64)
        .and_then(|bytes| Signature::from_slice(&bytes).ok());
    let (Some(key), Some(signature)) = (key_bytes, signature_bytes) else {
        return Err(ApiError::bad_request(
            "invalid_signature",
            "approval needs a valid Ed25519 signature",
        ));
    };
    if key.verify_strict(message.as_bytes(), &signature).is_err() {
        return Err(ApiError::forbidden("approval signature is invalid"));
    }
    if !state.store.approve_device(device, &code).await? {
        return Err(ApiError::bad_request("invalid_pairing_code", "pairing code is wrong or expired"));
    }
    state
        .store
        .device(device)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("device not found"))
}

#[derive(Deserialize)]
struct KeyPackageBody {
    key_package: String,
}

async fn update_key_package(
    State(state): State<Arc<ServerState>>,
    DeviceAuth(device_auth): DeviceAuth,
    Path(device): Path<Id>,
    Json(body): Json<KeyPackageBody>,
) -> Result<Json<Device>, ApiError> {
    if device_auth.id != device {
        return Err(ApiError::forbidden("a device may only update its own key package"));
    }
    if !valid_key_package(&body.key_package) {
        return Err(ApiError::bad_request(
            "invalid_key_package",
            "key package must be valid base64 up to 32 KiB",
        ));
    }
    if !state
        .store
        .update_device_key_package(device, device_auth.account_id, &body.key_package)
        .await?
    {
        return Err(ApiError::not_found("device not found"));
    }
    state
        .store
        .device(device)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("device not found"))
}

async fn revoke_device(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path(device): Path<Id>,
) -> Result<StatusCode, ApiError> {
    if !state.store.revoke_device(device, account.id).await? {
        return Err(ApiError::not_found("device not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ClaimOwner {
    credential: String,
}

async fn claim_mls_owner(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path(channel): Path<Id>,
    Json(body): Json<ClaimOwner>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let channel = state
        .store
        .channel(channel)
        .await?
        .ok_or_else(|| ApiError::not_found("channel not found"))?;
    if !channel.encrypted {
        return Err(ApiError::bad_request("not_encrypted", "channel is not encrypted"));
    }
    state
        .store
        .role(channel.guild_id, account.id)
        .await?
        .ok_or_else(|| ApiError::forbidden("not a member of this guild"))?;
    if !state.store.is_channel_member(channel.id, account.id).await? {
        return Err(ApiError::forbidden("not a member of this encrypted channel"));
    }
    let owns_credential = state
        .store
        .devices_for_account(account.id)
        .await?
        .iter()
        .any(|device| device.authorized && device.credential == body.credential);
    if !owns_credential {
        return Err(ApiError::forbidden("credential does not belong to this account"));
    }
    let owner = state
        .store
        .claim_mls_owner(channel.id, &body.credential)
        .await?
        .ok_or_else(|| ApiError::not_found("channel not found"))?;
    Ok(Json(serde_json::json!({ "owner": owner })))
}

async fn channel_devices(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path(channel): Path<Id>,
) -> Result<Json<Vec<GuildDevice>>, ApiError> {
    let channel = readable_channel(&state, channel, account.id).await?;
    let devices = state
        .store
        .devices_for_channel(channel.id)
        .await?
        .into_iter()
        .map(|(device, account)| GuildDevice {
            id: device.id,
            account_id: device.account_id,
            username: account.username,
            name: device.name,
            credential: device.credential,
            key_package: device.key_package,
            created_at: device.created_at,
        })
        .collect();
    Ok(Json(devices))
}

async fn reserve_key_package(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path((channel, device)): Path<(Id, Id)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let channel = readable_channel(&state, channel, account.id).await?;
    if !channel.encrypted {
        return Err(ApiError::bad_request("not_encrypted", "channel is not encrypted"));
    }
    if !state
        .store
        .devices_for_channel(channel.id)
        .await?
        .iter()
        .any(|(entry, _)| entry.id == device)
    {
        return Err(ApiError::not_found("device is not in this channel"));
    }
    let package = state
        .store
        .reserve_key_package(device, channel.id)
        .await?
        .ok_or_else(|| {
            ApiError::conflict("this KeyPackage is already reserved for another channel")
        })?;
    Ok(Json(serde_json::json!({ "key_package": package })))
}

#[derive(Deserialize)]
struct ChannelMemberBody {
    account_id: Id,
}

async fn add_channel_member(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path(channel): Path<Id>,
    Json(body): Json<ChannelMemberBody>,
) -> Result<StatusCode, ApiError> {
    let channel = state
        .store
        .channel(channel)
        .await?
        .ok_or_else(|| ApiError::not_found("channel not found"))?;
    if !channel.encrypted {
        return Err(ApiError::bad_request("not_encrypted", "channel is not encrypted"));
    }
    require_manager(&state, channel.guild_id, account.id).await?;
    if state
        .store
        .role(channel.guild_id, body.account_id)
        .await?
        .is_none()
    {
        return Err(ApiError::bad_request("not_guild_member", "account is not in this guild"));
    }
    state
        .store
        .add_channel_member(channel.id, body.account_id, now_ms())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_channel_member(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path((channel, member)): Path<(Id, Id)>,
) -> Result<StatusCode, ApiError> {
    let channel = state
        .store
        .channel(channel)
        .await?
        .ok_or_else(|| ApiError::not_found("channel not found"))?;
    require_manager(&state, channel.guild_id, account.id).await?;
    if !state.store.remove_channel_member(channel.id, member).await? {
        return Err(ApiError::not_found("account is not in this channel"));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn guild_devices(
    State(state): State<Arc<ServerState>>,
    Auth(account): Auth,
    Path(guild): Path<Id>,
) -> Result<Json<Vec<GuildDevice>>, ApiError> {
    state
        .store
        .role(guild, account.id)
        .await?
        .ok_or_else(|| ApiError::forbidden("not a member of this guild"))?;
    let devices = state
        .store
        .devices_for_guild(guild)
        .await?
        .into_iter()
        .map(|(device, account)| GuildDevice {
            id: device.id,
            account_id: device.account_id,
            username: account.username,
            name: device.name,
            credential: device.credential,
            key_package: device.key_package,
            created_at: device.created_at,
        })
        .collect();
    Ok(Json(devices))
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
    if channel.encrypted && !state.store.is_channel_member(channel.id, account).await? {
        return Err(ApiError::forbidden("not a member of this encrypted channel"));
    }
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
