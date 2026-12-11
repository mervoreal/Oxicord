//! Real HTTP-level tests for accounts, invites, permissions, opaque payloads
//! and durable storage.

use std::{net::SocketAddr, sync::Arc};

use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use oxicord_server::{
    FileStore, Id, MemoryStore, PgStore, ServerState, Store, app,
};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

struct TestServer {
    base: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn spawn(store: Arc<dyn Store>) -> TestServer {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address: SocketAddr = listener.local_addr().unwrap();
    let state = Arc::new(ServerState::new(store));
    let task = tokio::spawn(async move {
        axum::serve(listener, app(state)).await.unwrap();
    });
    TestServer { base: format!("http://{address}"), task }
}

fn unique(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!(
        "{prefix}{}{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

async fn register(client: &Client, base: &str, name: &str) -> (String, Value) {
    let response = client
        .post(format!("{base}/auth/register"))
        .json(&json!({"username": name, "password": "correct horse battery"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED, "{}", response.text().await.unwrap());
    let body: Value = response.json().await.unwrap();
    (body["token"].as_str().unwrap().to_owned(), body["account"].clone())
}

async fn create_guild(client: &Client, base: &str, token: &str, name: &str) -> Id {
    let body: Value = client
        .post(format!("{base}/guilds"))
        .bearer_auth(token)
        .json(&json!({"name": name}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    Id(body["id"].as_str().unwrap().parse().unwrap())
}

async fn create_channel(
    client: &Client,
    base: &str,
    token: &str,
    guild: Id,
    name: &str,
    readonly: bool,
) -> Id {
    let body: Value = client
        .post(format!("{base}/guilds/{guild}/channels"))
        .bearer_auth(token)
        .json(&json!({"name": name, "readonly": readonly}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    Id(body["id"].as_str().unwrap().parse().unwrap())
}

fn public_key(key: &SigningKey) -> String {
    base64::engine::general_purpose::STANDARD.encode(key.verifying_key().to_bytes())
}

fn approval_signature(key: &SigningKey, device: &str, code: &str) -> String {
    base64::engine::general_purpose::STANDARD
        .encode(key.sign(format!("approve-device:{device}:{code}").as_bytes()).to_bytes())
}

fn test_public_key() -> String {
    public_key(&SigningKey::from_bytes(&[3u8; 32]))
}

async fn post(
    client: &Client,
    base: &str,
    token: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = client
        .post(format!("{base}{path}"))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = response.status();
    (status, response.json().await.unwrap_or(Value::Null))
}

fn payload(text: &str) -> String {
    base64::engine::general_purpose::STANDARD
        .encode(json!({"v": 1, "kind": "text", "content": text}).to_string())
}

async fn send(
    client: &Client,
    base: &str,
    token: &str,
    channel: Id,
    nonce: &str,
    text: &str,
) -> (StatusCode, Value) {
    let response = client
        .post(format!("{base}/channels/{channel}/messages"))
        .bearer_auth(token)
        .json(&json!({"nonce": nonce, "payload": payload(text)}))
        .send()
        .await
        .unwrap();
    let status = response.status();
    (status, response.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn registration_login_and_duplicate_username() {
    let server = spawn(Arc::new(MemoryStore::new().unwrap())).await;
    let client = Client::new();
    let name = unique("alice");
    let (token, account) = register(&client, &server.base, &name).await;
    assert_eq!(account["username"], name);

    let me: Value = client
        .get(format!("{}/me", server.base))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me["id"], account["id"]);

    let duplicate = client
        .post(format!("{}/auth/register", server.base))
        .json(&json!({"username": name, "password": "another password"}))
        .send()
        .await
        .unwrap();
    assert_eq!(duplicate.status(), StatusCode::CONFLICT);

    let wrong = client
        .post(format!("{}/auth/login", server.base))
        .json(&json!({"username": name, "password": "wrong password"}))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    let login = client
        .post(format!("{}/auth/login", server.base))
        .json(&json!({"username": name, "password": "correct horse battery"}))
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
}

#[tokio::test]
async fn invites_roles_and_read_only_permissions_are_enforced() {
    let server = spawn(Arc::new(MemoryStore::new().unwrap())).await;
    let client = Client::new();
    let (owner, _) = register(&client, &server.base, &unique("owner")).await;
    let (member, member_account) = register(&client, &server.base, &unique("member")).await;
    let (outsider, _) = register(&client, &server.base, &unique("outsider")).await;

    let guild = create_guild(&client, &server.base, &owner, "Test Guild").await;
    let general = create_channel(&client, &server.base, &owner, guild, "general", false).await;
    let notice = create_channel(&client, &server.base, &owner, guild, "notice", true).await;

    let (status, _) = send(&client, &server.base, &outsider, general, "n1", "nope").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let read = client
        .get(format!("{}/channels/{general}/messages", server.base))
        .bearer_auth(&outsider)
        .send()
        .await
        .unwrap();
    assert_eq!(read.status(), StatusCode::FORBIDDEN);

    let invite: Value = client
        .post(format!("{}/guilds/{guild}/invites", server.base))
        .bearer_auth(&owner)
        .json(&json!({"role": "member", "max_uses": 1}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let code = invite["code"].as_str().unwrap();

    let accepted = client
        .post(format!("{}/invites/{code}/accept", server.base))
        .bearer_auth(&member)
        .send()
        .await
        .unwrap();
    assert_eq!(accepted.status(), StatusCode::OK);

    let (status, body) = send(&client, &server.base, &member, general, "n2", "hello").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["message"]["author_id"], member_account["id"]);

    let (status, _) = send(&client, &server.base, &member, notice, "n3", "read only").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(&client, &server.base, &owner, notice, "n4", "owner post").await;
    assert_eq!(status, StatusCode::OK);

    // The single-use invite is spent.
    let (third, _) = register(&client, &server.base, &unique("third")).await;
    let again = client
        .post(format!("{}/invites/{code}/accept", server.base))
        .bearer_auth(&third)
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), StatusCode::NOT_FOUND);

    let bootstrap: Value = client
        .get(format!("{}/bootstrap", server.base))
        .bearer_auth(&member)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bootstrap["guilds"][0]["role"], "member");
    assert_eq!(bootstrap["guilds"][0]["members"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn payloads_are_opaque_deduplicated_and_syncable() {
    let server = spawn(Arc::new(MemoryStore::new().unwrap())).await;
    let client = Client::new();
    let (token, _) = register(&client, &server.base, &unique("sender")).await;
    let guild = create_guild(&client, &server.base, &token, "Payloads").await;
    let channel = create_channel(&client, &server.base, &token, guild, "general", false).await;

    let mut ids = Vec::new();
    for index in 0..5 {
        let (status, body) = send(
            &client,
            &server.base,
            &token,
            channel,
            &format!("nonce-{index}"),
            &format!("message {index}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        ids.push(body["message"]["id"].as_str().unwrap().to_owned());
    }

    let (status, body) = send(&client, &server.base, &token, channel, "nonce-2", "duplicate").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["created"], false);
    assert_eq!(body["message"]["id"], ids[2]);

    let page: Value = client
        .get(format!("{}/channels/{channel}/messages?limit=3", server.base))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let page = page["messages"].as_array().unwrap();
    assert_eq!(page.len(), 3);
    assert_eq!(page[2]["id"], ids[4]);
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(page[2]["payload"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&decoded).unwrap()["content"],
        "message 4"
    );

    let after: Value = client
        .get(format!(
            "{}/channels/{channel}/messages?after={}&limit=10",
            server.base, ids[2]
        ))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let after = after["messages"].as_array().unwrap();
    assert_eq!(after.len(), 2);
    assert_eq!(after[0]["id"], ids[3]);
}

#[tokio::test]
async fn file_store_replays_every_mutation_after_reopen() {
    let directory = std::env::temp_dir().join(unique("oxicord-server-file"));
    let _ = std::fs::remove_dir_all(&directory);
    let server = spawn(Arc::new(FileStore::open(&directory).unwrap())).await;
    let client = Client::new();
    let (token, account) = register(&client, &server.base, &unique("durable")).await;
    let guild = create_guild(&client, &server.base, &token, "Durable").await;
    let channel = create_channel(&client, &server.base, &token, guild, "general", false).await;
    let (_, sent) = send(&client, &server.base, &token, channel, "persist", "survives").await;
    drop(server);

    let reopened = FileStore::open(&directory).unwrap();
    let token_hash = oxicord_server::auth::token_hash(&token);
    let restored = reopened.account_for_token(&token_hash).await.unwrap().unwrap();
    assert_eq!(restored.id, Id(account["id"].as_str().unwrap().parse().unwrap()));
    let messages = reopened.messages_before(channel, None, 10).await.unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, Id(sent["message"]["id"].as_str().unwrap().parse().unwrap()));
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test]
async fn postgres_store_persists_when_configured() {
    let Some(url) = std::env::var("OXICORD_TEST_DATABASE_URL").ok() else {
        eprintln!("skipping PostgreSQL test: OXICORD_TEST_DATABASE_URL is not set");
        return;
    };
    let store = Arc::new(PgStore::connect(&url).await.unwrap());
    let server = spawn(store.clone()).await;
    let client = Client::new();
    let (token, _) = register(&client, &server.base, &unique("pg")).await;
    let guild = create_guild(&client, &server.base, &token, "Postgres").await;
    let channel = create_channel(&client, &server.base, &token, guild, "general", false).await;
    let (status, _) = send(&client, &server.base, &token, channel, "pg-nonce", "durable").await;
    assert_eq!(status, StatusCode::OK);
    drop(server);

    let reopened = PgStore::connect(&url).await.unwrap();
    let hash = oxicord_server::auth::token_hash(&token);
    assert!(reopened.account_for_token(&hash).await.unwrap().is_some());
    let messages = reopened.messages_before(channel, None, 10).await.unwrap();
    assert_eq!(messages.len(), 1);
}

#[tokio::test]
async fn devices_are_scoped_to_accounts_and_visible_to_guild_members() {
    let server = spawn(Arc::new(MemoryStore::new().unwrap())).await;
    let client = Client::new();
    let (owner, owner_account) = register(&client, &server.base, &unique("devowner")).await;
    let (outsider, _) = register(&client, &server.base, &unique("devoutsider")).await;
    let guild = create_guild(&client, &server.base, &owner, "Devices").await;

    let key_package = base64::engine::general_purpose::STANDARD.encode([9u8; 64]);
    let created = client
        .post(format!("{}/devices", server.base))
        .bearer_auth(&owner)
        .json(&json!({
            "name": "owner laptop",
            "credential": "cred-owner-1",
            "key_package": key_package,
            "signing_key": test_public_key(),
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let device: Value = created.json().await.unwrap();
    assert_eq!(device["account_id"], owner_account["id"]);
    let device_id = device["id"].as_str().unwrap().to_owned();

    let rejected = client
        .post(format!("{}/devices", server.base))
        .bearer_auth(&owner)
        .json(&json!({"name": "bad", "credential": "c", "key_package": "not base64!", "signing_key": test_public_key()}))
        .send()
        .await
        .unwrap();
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);

    let listed: Value = client
        .get(format!("{}/guilds/{guild}/devices", server.base))
        .bearer_auth(&owner)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["credential"], "cred-owner-1");
    assert_eq!(listed[0]["key_package"], key_package);

    let forbidden = client
        .get(format!("{}/guilds/{guild}/devices", server.base))
        .bearer_auth(&outsider)
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    let foreign_revoke = client
        .delete(format!("{}/devices/{device_id}", server.base))
        .bearer_auth(&outsider)
        .send()
        .await
        .unwrap();
    assert_eq!(foreign_revoke.status(), StatusCode::NOT_FOUND);

    let revoked = client
        .delete(format!("{}/devices/{device_id}", server.base))
        .bearer_auth(&owner)
        .send()
        .await
        .unwrap();
    assert_eq!(revoked.status(), StatusCode::NO_CONTENT);
    let listed: Value = client
        .get(format!("{}/guilds/{guild}/devices", server.base))
        .bearer_auth(&owner)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(listed.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn encrypted_channel_flag_round_trips() {
    let server = spawn(Arc::new(MemoryStore::new().unwrap())).await;
    let client = Client::new();
    let (token, _) = register(&client, &server.base, &unique("encflag")).await;
    let guild = create_guild(&client, &server.base, &token, "Encrypted").await;
    let body: Value = client
        .post(format!("{}/guilds/{guild}/channels", server.base))
        .bearer_auth(&token)
        .json(&json!({"name": "private", "encrypted": true}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["encrypted"], true);
    let bootstrap: Value = client
        .get(format!("{}/bootstrap", server.base))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bootstrap["guilds"][0]["channels"][0]["encrypted"], true);
}

#[tokio::test]
async fn new_devices_require_an_authorized_device_to_approve_them() {
    let server = spawn(Arc::new(MemoryStore::new().unwrap())).await;
    let client = Client::new();
    let (owner, _) = register(&client, &server.base, &unique("approver")).await;
    let (outsider, _) = register(&client, &server.base, &unique("otheraccount")).await;
    let guild = create_guild(&client, &server.base, &owner, "Approval").await;

    let key_package = base64::engine::general_purpose::STANDARD.encode([1u8; 64]);
    let approver_key = SigningKey::from_bytes(&[7u8; 32]);
    let first: Value = client
        .post(format!("{}/devices", server.base))
        .bearer_auth(&owner)
        .json(&json!({"name": "first", "credential": "cred-first", "key_package": key_package, "signing_key": public_key(&approver_key)}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(first["authorized"], true);
    assert!(first["pairing_code"].is_null());
    let first_token = first["token"].as_str().unwrap().to_owned();

    let second: Value = client
        .post(format!("{}/devices", server.base))
        .bearer_auth(&owner)
        .json(&json!({"name": "second", "credential": "cred-second", "key_package": key_package, "signing_key": test_public_key()}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(second["authorized"], false);
    let code = second["pairing_code"].as_str().unwrap().to_owned();
    let second_id = second["id"].as_str().unwrap().to_owned();
    let second_token = second["token"].as_str().unwrap().to_owned();

    // A pending device cannot update its key package or approve itself.
    let pending_update = client
        .post(format!("{}/devices/{second_id}/key-package", server.base))
        .bearer_auth(&second_token)
        .json(&json!({"key_package": key_package}))
        .send()
        .await
        .unwrap();
    assert_eq!(pending_update.status(), StatusCode::UNAUTHORIZED);
    let self_approve = client
        .post(format!("{}/devices/{second_id}/approve", server.base))
        .bearer_auth(&second_token)
        .json(&json!({"code": code}))
        .send()
        .await
        .unwrap();
    assert_eq!(self_approve.status(), StatusCode::UNAUTHORIZED);

    // A device of another account cannot approve it.
    let outsider_device: Value = client
        .post(format!("{}/devices", server.base))
        .bearer_auth(&outsider)
        .json(&json!({"name": "outsider", "credential": "cred-out", "key_package": key_package, "signing_key": test_public_key()}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let outsider_token = outsider_device["token"].as_str().unwrap();
    let foreign = client
        .post(format!("{}/devices/{second_id}/approve", server.base))
        .bearer_auth(outsider_token)
        .json(&json!({"code": code}))
        .send()
        .await
        .unwrap();
    let foreign_status = foreign.status();
    let foreign_body = foreign.text().await.unwrap_or_default();
    assert_eq!(foreign_status, StatusCode::FORBIDDEN, "{foreign_body}");

    let bad_signature = client
        .post(format!("{}/devices/{second_id}/approve", server.base))
        .bearer_auth(&first_token)
        .json(&json!({"code": code, "signature": base64::engine::general_purpose::STANDARD.encode([0u8; 64])}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_signature.status(), StatusCode::FORBIDDEN);

    let approved = client
        .post(format!("{}/devices/{second_id}/approve", server.base))
        .bearer_auth(&first_token)
        .json(&json!({"code": code, "signature": approval_signature(&approver_key, &second_id, &code)}))
        .send()
        .await
        .unwrap();
    assert_eq!(approved.status(), StatusCode::OK);
    let approved: Value = approved.json().await.unwrap();
    assert_eq!(approved["authorized"], true);

    let updated = client
        .post(format!("{}/devices/{second_id}/key-package", server.base))
        .bearer_auth(&second_token)
        .json(&json!({"key_package": base64::engine::general_purpose::STANDARD.encode([2u8; 64])}))
        .send()
        .await
        .unwrap();
    assert_eq!(updated.status(), StatusCode::OK);

    let listed: Value = client
        .get(format!("{}/guilds/{guild}/devices", server.base))
        .bearer_auth(&owner)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 2);
    assert!(listed[0].get("pairing_code").is_none());
}

#[tokio::test]
async fn mls_owner_claim_is_per_channel_and_requires_an_owned_credential() {
    let server = spawn(Arc::new(MemoryStore::new().unwrap())).await;
    let client = Client::new();
    let (owner, _) = register(&client, &server.base, &unique("claimowner")).await;
    let (outsider, _) = register(&client, &server.base, &unique("claimoutsider")).await;
    let guild = create_guild(&client, &server.base, &owner, "Claims").await;
    let first_channel = client
        .post(format!("{}/guilds/{guild}/channels", server.base))
        .bearer_auth(&owner)
        .json(&json!({"name": "one", "encrypted": true}))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let second_channel = client
        .post(format!("{}/guilds/{guild}/channels", server.base))
        .bearer_auth(&owner)
        .json(&json!({"name": "two", "encrypted": true}))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let first_id = first_channel["id"].as_str().unwrap();
    let second_id = second_channel["id"].as_str().unwrap();

    let key_package = base64::engine::general_purpose::STANDARD.encode([3u8; 64]);
    let claim_key = SigningKey::from_bytes(&[11u8; 32]);
    let device: Value = client
        .post(format!("{}/devices", server.base))
        .bearer_auth(&owner)
        .json(&json!({"name": "claim device", "credential": "cred-claim", "key_package": key_package, "signing_key": public_key(&claim_key)}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(device["authorized"], true);

    let second_device: Value = client
        .post(format!("{}/devices", server.base))
        .bearer_auth(&owner)
        .json(&json!({"name": "claim device 2", "credential": "cred-claim-2", "key_package": key_package, "signing_key": test_public_key()}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let second_device_id = second_device["id"].as_str().unwrap();
    let second_code = second_device["pairing_code"].as_str().unwrap();
    let first_token = device["token"].as_str().unwrap();
    let approved = client
        .post(format!("{}/devices/{second_device_id}/approve", server.base))
        .bearer_auth(first_token)
        .json(&json!({"code": second_code, "signature": approval_signature(&claim_key, second_device_id, second_code)}))
        .send()
        .await
        .unwrap();
    assert_eq!(approved.status(), StatusCode::OK);

    let claim = client
        .post(format!("{}/channels/{first_id}/mls/claim", server.base))
        .bearer_auth(&owner)
        .json(&json!({"credential": "cred-claim"}))
        .send()
        .await
        .unwrap();
    assert_eq!(claim.status(), StatusCode::OK);
    let claim: Value = claim.json().await.unwrap();
    assert_eq!(claim["owner"], "cred-claim");

    let second_claim = client
        .post(format!("{}/channels/{first_id}/mls/claim", server.base))
        .bearer_auth(&owner)
        .json(&json!({"credential": "cred-claim-2"}))
        .send()
        .await
        .unwrap();
    assert_eq!(second_claim.status(), StatusCode::OK);
    let second_claim: Value = second_claim.json().await.unwrap();
    assert_eq!(second_claim["owner"], "cred-claim");

    let other_channel = client
        .post(format!("{}/channels/{second_id}/mls/claim", server.base))
        .bearer_auth(&owner)
        .json(&json!({"credential": "cred-claim-2"}))
        .send()
        .await
        .unwrap();
    assert_eq!(other_channel.status(), StatusCode::OK);
    let other_channel: Value = other_channel.json().await.unwrap();
    assert_eq!(other_channel["owner"], "cred-claim-2");

    let foreign_credential = client
        .post(format!("{}/channels/{first_id}/mls/claim", server.base))
        .bearer_auth(&owner)
        .json(&json!({"credential": "not-my-device"}))
        .send()
        .await
        .unwrap();
    assert_eq!(foreign_credential.status(), StatusCode::FORBIDDEN);

    let nonmember = client
        .post(format!("{}/channels/{first_id}/mls/claim", server.base))
        .bearer_auth(&outsider)
        .json(&json!({"credential": "cred-claim"}))
        .send()
        .await
        .unwrap();
    assert_eq!(nonmember.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn encrypted_channels_require_explicit_channel_membership() {
    let server = spawn(Arc::new(MemoryStore::new().unwrap())).await;
    let client = Client::new();
    let (owner, _) = register(&client, &server.base, &unique("chanowner")).await;
    let (member, member_account) = register(&client, &server.base, &unique("chanmember")).await;
    let (outsider, _) = register(&client, &server.base, &unique("chanoutsider")).await;
    let guild = create_guild(&client, &server.base, &owner, "Scoped").await;
    let invite = client
        .post(format!("{}/guilds/{guild}/invites", server.base))
        .bearer_auth(&owner)
        .json(&json!({"max_uses": 5}))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    for token in [&member, &outsider] {
        let accepted = client
            .post(format!("{}/invites/{}/accept", server.base, invite["code"].as_str().unwrap()))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        assert_eq!(accepted.status(), StatusCode::OK);
    }
    let body: Value = client
        .post(format!("{}/guilds/{guild}/channels", server.base))
        .bearer_auth(&owner)
        .json(&json!({"name": "scoped", "encrypted": true}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let channel = body["id"].as_str().unwrap().to_owned();

    let added = client
        .post(format!("{}/channels/{channel}/members", server.base))
        .bearer_auth(&owner)
        .json(&json!({"account_id": member_account["id"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(added.status(), StatusCode::NO_CONTENT);

    let visible = |token: String| {
        let client = client.clone();
        let base = server.base.clone();
        let channel = channel.clone();
        async move {
            let body: Value = client
                .get(format!("{base}/bootstrap"))
                .bearer_auth(token)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            body["guilds"][0]["channels"]
                .as_array()
                .map(|channels| channels.iter().any(|entry| entry["id"] == channel.as_str()))
                .unwrap_or(false)
        }
    };
    assert!(visible(owner.clone()).await);
    assert!(visible(member.clone()).await);
    assert!(!visible(outsider.clone()).await);

    for token in [&member, &outsider] {
        let read = client
            .get(format!("{}/channels/{channel}/messages", server.base))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        assert_eq!(
            read.status(),
            if token == &member { StatusCode::OK } else { StatusCode::FORBIDDEN }
        );
    }
    let outsider_devices = client
        .get(format!("{}/channels/{channel}/devices", server.base))
        .bearer_auth(&outsider)
        .send()
        .await
        .unwrap();
    assert_eq!(outsider_devices.status(), StatusCode::FORBIDDEN);
    let member_devices = client
        .get(format!("{}/channels/{channel}/devices", server.base))
        .bearer_auth(&member)
        .send()
        .await
        .unwrap();
    assert_eq!(member_devices.status(), StatusCode::OK);

    let removed = client
        .delete(format!("{}/channels/{channel}/members/{}", server.base, member_account["id"].as_str().unwrap()))
        .bearer_auth(&owner)
        .send()
        .await
        .unwrap();
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);
    let read = client
        .get(format!("{}/channels/{channel}/messages", server.base))
        .bearer_auth(&member)
        .send()
        .await
        .unwrap();
    assert_eq!(read.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn key_packages_are_reserved_once_per_channel_and_rotate() {
    let server = spawn(Arc::new(MemoryStore::new().unwrap())).await;
    let client = Client::new();
    let (owner, _) = register(&client, &server.base, &unique("kpowner")).await;
    let guild = create_guild(&client, &server.base, &owner, "Packages").await;
    let first = post(
        &client,
        &server.base,
        &owner,
        &format!("/guilds/{guild}/channels"),
        json!({"name": "one", "encrypted": true}),
    )
    .await
    .1;
    let second = post(
        &client,
        &server.base,
        &owner,
        &format!("/guilds/{guild}/channels"),
        json!({"name": "two", "encrypted": true}),
    )
    .await
    .1;
    let (first_id, second_id) = (
        first["id"].as_str().unwrap().to_owned(),
        second["id"].as_str().unwrap().to_owned(),
    );
    let device: Value = client
        .post(format!("{}/devices", server.base))
        .bearer_auth(&owner)
        .json(&json!({
            "name": "kp",
            "credential": "kp-cred",
            "key_package": base64::engine::general_purpose::STANDARD.encode([8u8; 64]),
            "signing_key": test_public_key(),
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let device_id = device["id"].as_str().unwrap();
    let device_token = device["token"].as_str().unwrap();

    let reserve = |channel: String| {
        let client = client.clone();
        let base = server.base.clone();
        let token = owner.clone();
        let device_id = device_id.to_owned();
        async move {
            client
                .post(format!(
                    "{base}/channels/{channel}/devices/{device_id}/key-package/reserve"
                ))
                .bearer_auth(token)
                .send()
                .await
                .unwrap()
                .status()
        }
    };
    assert_eq!(reserve(first_id.clone()).await, StatusCode::OK);
    assert_eq!(reserve(first_id.clone()).await, StatusCode::OK);
    assert_eq!(reserve(second_id.clone()).await, StatusCode::CONFLICT);

    let updated = client
        .post(format!("{}/devices/{device_id}/key-package", server.base))
        .bearer_auth(device_token)
        .json(&json!({"key_package": base64::engine::general_purpose::STANDARD.encode([9u8; 64])}))
        .send()
        .await
        .unwrap();
    assert_eq!(updated.status(), StatusCode::OK);
    assert_eq!(reserve(second_id).await, StatusCode::OK);
}
