//! Real HTTP-level tests for accounts, invites, permissions, opaque payloads
//! and durable storage.

use std::{net::SocketAddr, sync::Arc};

use base64::Engine;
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
