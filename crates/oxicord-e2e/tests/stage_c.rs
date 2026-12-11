//! Stage C end-to-end: encrypted channels through the real server, with
//! device approval, restart/offline recovery, revocation, concurrency and
//! corruption cases.

#[path = "common.rs"]
mod common;

use std::{
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use common::{
    Host, Server, ServerConfig, base64, count_messages, decode_payload, post, register,
    send_payload, unique,
};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

const PASSPHRASE: &str = "stage-c-local-passphrase";

fn envs(vault: &PathBuf, config: &PathBuf) -> Vec<(&'static str, String)> {
    vec![
        ("OXICORD_MLS_VAULT", vault.display().to_string()),
        ("OXICORD_MLS_PASSPHRASE", PASSPHRASE.to_owned()),
        ("OXICORD_CONFIG_DIR", config.display().to_string()),
    ]
}

async fn wait_until<F, Fut>(mut check: F, timeout: Duration, label: &str)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if check().await {
            return;
        }
        if std::time::Instant::now() > deadline {
            panic!("timed out waiting for {label}");
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

struct Fixture {
    server: Server,
    directory: PathBuf,
    client: Client,
    alice: String,
    bob: String,
    guild: String,
    channel: String,
    race_channel: String,
    alice_vault: PathBuf,
    bob_vault: PathBuf,
    alice_config: PathBuf,
    bob_config: PathBuf,
}

async fn fixture(mut config: ServerConfig) -> Fixture {
    let directory = std::env::temp_dir().join(unique("oxicord-stagec-"));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    config.data_dir = Some(directory.join("server"));
    config.port = None;
    let server = Server::spawn(config);
    let client = Client::new();
    let base = server.base.clone();
    let suffix = unique("c");

    let (alice, _) = register(&client, &base, &format!("alice{suffix}")).await;
    let (bob, bob_account) = register(&client, &base, &format!("bob{suffix}")).await;
    let bob_id = bob_account["id"].as_str().unwrap().to_owned();
    let guild = post(
        &client,
        &base,
        &alice,
        "/guilds",
        json!({"name": format!("Encrypted {suffix}")}),
    )
    .await
    .1["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let channel = post(
        &client,
        &base,
        &alice,
        &format!("/guilds/{guild}/channels"),
        json!({"name": "private", "encrypted": true}),
    )
    .await
    .1["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let race_channel = post(
        &client,
        &base,
        &alice,
        &format!("/guilds/{guild}/channels"),
        json!({"name": "race", "encrypted": true}),
    )
    .await
    .1["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let invite = post(
        &client,
        &base,
        &alice,
        &format!("/guilds/{guild}/invites"),
        json!({"max_uses": 5}),
    )
    .await
    .1;
    let accepted = client
        .post(format!("{}/invites/{}/accept", base, invite["code"].as_str().unwrap()))
        .bearer_auth(&bob)
        .send()
        .await
        .unwrap();
    assert_eq!(accepted.status(), StatusCode::OK);
    for encrypted in [&channel, &race_channel] {
        let added = post(
            &client,
            &base,
            &alice,
            &format!("/channels/{encrypted}/members"),
            json!({"account_id": bob_id}),
        )
        .await;
        assert_eq!(added.0, StatusCode::NO_CONTENT, "{:?}", added.1);
    }

    Fixture {
        server,
        directory: directory.clone(),
        client,
        alice,
        bob,
        guild,
        channel,
        race_channel,
        alice_vault: directory.join("alice.mls"),
        bob_vault: directory.join("bob.mls"),
        alice_config: directory.join("alice-config"),
        bob_config: directory.join("bob-config"),
    }
}

/// Creates an authorized dummy device that can approve the real host device.
/// It is revoked before the MLS group is created.
async fn approver_device(fixture: &Fixture) -> (String, String, SigningKey) {
    let key = SigningKey::from_bytes(&[21u8; 32]);
    let public = base64(&key.verifying_key().to_bytes());
    let response = post(
        &fixture.client,
        &fixture.server.base,
        &fixture.bob,
        "/devices",
        json!({
            "name": "bootstrap approver",
            "credential": format!("approver-{}", unique("dev")),
            "key_package": base64(&[7u8; 64]),
            "signing_key": public,
        }),
    )
    .await;
    assert_eq!(response.0, StatusCode::CREATED, "{:?}", response.1);
    (
        response.1["id"].as_str().unwrap().to_owned(),
        response.1["token"].as_str().unwrap().to_owned(),
        key,
    )
}

async fn approve_pending(fixture: &Fixture, approver_token: &str, key: &SigningKey) {
    wait_until(
        || async {
            let response = fixture
                .client
                .get(format!("{}/devices", fixture.server.base))
                .bearer_auth(&fixture.bob)
                .send()
                .await
                .unwrap();
            let Ok(listed) = response.json::<Value>().await else {
                return false;
            };
            let Some(pending) = listed
                .as_array()
                .into_iter()
                .flatten()
                .find(|entry| entry["authorized"] == false)
            else {
                return false;
            };
            let id = pending["id"].as_str().unwrap_or_default();
            let code = pending["pairing_code"].as_str().unwrap_or_default();
            let signature = base64(
                &key.sign(format!("approve-device:{id}:{code}").as_bytes()).to_bytes(),
            );
            let result = fixture
                .client
                .post(format!("{}/devices/{id}/approve", fixture.server.base))
                .bearer_auth(approver_token)
                .json(&json!({"code": code, "signature": signature}))
                .send()
                .await
                .unwrap();
            if result.status() == StatusCode::OK {
                return true;
            }
            false
        },
        Duration::from_secs(30),
        "the host device to appear and be approved",
    )
    .await;
}

async fn bob_device(fixture: &Fixture) -> Value {
    let listed: Value = fixture
        .client
        .get(format!("{}/guilds/{}/devices", fixture.server.base, fixture.guild))
        .bearer_auth(&fixture.alice)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    listed
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["username"].as_str().is_some_and(|name| name.starts_with("bob")))
        .cloned()
        .expect("bob device is listed")
}

async fn channel_messages(fixture: &Fixture, channel: &str) -> Vec<Value> {
    let body: Value = fixture
        .client
        .get(format!(
            "{}/channels/{channel}/messages?limit=200",
            fixture.server.base
        ))
        .bearer_auth(&fixture.alice)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    body["messages"].as_array().cloned().unwrap_or_default()
}

async fn run_encrypted(config: ServerConfig, postgres: bool) {
    let mut fixture = fixture(config).await;
    let (approver_id, approver_token, approver_key) = approver_device(&fixture).await;

    let mut bob = Host::start(
        &fixture.server.base,
        &fixture.bob,
        "bob",
        &envs(&fixture.bob_vault, &fixture.bob_config),
    );
    approve_pending(&fixture, &approver_token, &approver_key).await;
    bob.ready().await;
    let revoked = fixture
        .client
        .delete(format!("{}/devices/{approver_id}", fixture.server.base))
        .bearer_auth(&fixture.bob)
        .send()
        .await
        .unwrap();
    assert_eq!(revoked.status(), StatusCode::NO_CONTENT);

    let mut alice = Host::start(
        &fixture.server.base,
        &fixture.alice,
        "alice",
        &envs(&fixture.alice_vault, &fixture.alice_config),
    );
    let alice_logs = alice.logs.clone();
    alice.ready().await;
    alice.select(&fixture.guild, &fixture.channel).await;
    bob.select(&fixture.guild, &fixture.channel).await;

    let bob_before = bob_device(&fixture).await;
    let old_key_package = bob_before["key_package"].as_str().unwrap().to_owned();

    alice.send(&fixture.channel, "secret hello").await;
    bob.wait_message("secret hello").await;
    bob.send(&fixture.channel, "secret reply").await;
    alice.wait_message("secret reply").await;

    // Joining consumed Bob's key package; a fresh one must be published.
    wait_until(
        || async {
            let current = bob_device(&fixture).await;
            current["key_package"].as_str() != Some(old_key_package.as_str())
        },
        Duration::from_secs(20),
        "a rotated key package",
    )
    .await;

    let mut payloads = channel_messages(&fixture, &fixture.channel).await;
    for envelope in &payloads {
        let payload = decode_payload(envelope).expect("base64 JSON payload");
        assert!(
            payload["kind"].as_str().is_some_and(|kind| kind.starts_with("mls")),
            "encrypted channel stored a non-MLS payload: {payload}"
        );
    }
    let storage = serde_json::to_string(&payloads).unwrap();
    assert!(!storage.contains("secret hello"));
    assert!(!storage.contains("secret reply"));
    assert!(!storage.contains(PASSPHRASE));

    // A plaintext payload in an encrypted channel must never render as text.
    let downgrade = send_payload(
        &fixture.client,
        &fixture.server.base,
        &fixture.alice,
        &fixture.channel,
        "downgrade",
        &json!({"v": 1, "kind": "text", "content": "DOWNGRADE_ATTEMPT"}),
    )
    .await;
    assert_eq!(downgrade.0, StatusCode::OK);
    bob.wait_for(
        |value| {
            value["event"] == "snapshot"
                && value["snapshot"]["selected"]["messages"]
                    .as_array()
                    .is_some_and(|messages| {
                        messages
                            .iter()
                            .any(|message| message["content"]
                                .as_str()
                                .is_some_and(|text| text.contains("Rejected unencrypted")))
                    })
        },
        Duration::from_secs(15),
    )
    .await;

    // Replaying a captured ciphertext as a new message must not reveal plaintext again.
    let me = channel_messages(&fixture, &fixture.channel).await;
    let replayed = me
        .iter()
        .find(|envelope| {
            decode_payload(envelope)
                .is_some_and(|payload| payload["kind"] == "mls")
        })
        .cloned()
        .expect("an MLS application message");
    let replayed_payload = decode_payload(&replayed).unwrap();
    let (status, _) = send_payload(
        &fixture.client,
        &fixture.server.base,
        &fixture.alice,
        &fixture.channel,
        "replay-nonce",
        &replayed_payload,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    tokio::time::sleep(Duration::from_millis(700)).await;
    let snapshot = bob.snapshot().await;
    assert_eq!(count_messages(&snapshot, "secret hello"), 1);
    assert_eq!(count_messages(&snapshot, "DOWNGRADE_ATTEMPT"), 0);

    // Concurrent first send on a fresh encrypted channel: one owner, then both.
    let second_id = fixture.race_channel.clone();
    alice.select(&fixture.guild, &second_id).await;
    bob.select(&fixture.guild, &second_id).await;
    let (a_race, b_race) = tokio::join!(
        alice.request(json!({"command": "sendMessage", "channelId": second_id, "content": "race from alice"})),
        bob.request(json!({"command": "sendMessage", "channelId": second_id, "content": "race from bob"})),
    );
    assert!(a_race["ok"].as_bool().unwrap_or(false));
    assert!(b_race["ok"].as_bool().unwrap_or(false));
    tokio::time::sleep(Duration::from_millis(1200)).await;
    for host in [&mut alice, &mut bob] {
        host.wait_for(
            |value| {
                value["event"] == "snapshot"
                    && value["snapshot"]["selected"]["messages"]
                        .as_array()
                        .is_some_and(|messages| {
                            messages.iter().any(|message| {
                                message["content"].as_str().is_some_and(|text| text.starts_with("race from"))
                            })
                        })
            },
            Duration::from_secs(20),
        )
        .await;
    }
    tokio::time::sleep(Duration::from_millis(800)).await;
    alice.send(&second_id, "after race alice").await;
    bob.send(&second_id, "after race bob").await;
    alice.wait_message("after race bob").await;
    bob.wait_message("after race alice").await;

    // Offline delivery across a server restart.
    bob.stop();
    alice.select(&fixture.guild, &fixture.channel).await;
    alice.send(&fixture.channel, "while bob was offline").await;
    alice.wait_message("while bob was offline").await;
    alice.stop();
    fixture.server.restart();
    let mut bob = Host::start(
        &fixture.server.base,
        &fixture.bob,
        "bob-restored",
        &envs(&fixture.bob_vault, &fixture.bob_config),
    );
    bob.ready().await;
    bob.select(&fixture.guild, &fixture.channel).await;
    bob.wait_message("secret hello").await;
    bob.wait_message("while bob was offline").await;
    let mut alice = Host::start(
        &fixture.server.base,
        &fixture.alice,
        "alice-restored",
        &envs(&fixture.alice_vault, &fixture.alice_config),
    );
    alice.ready().await;
    alice.select(&fixture.guild, &fixture.channel).await;
    alice.wait_message("secret hello").await;

    // Revoke Bob's device; Alice's next send must remove it from the MLS group.
    let real_bob = bob_device(&fixture).await;
    let bob_device_id = real_bob["id"].as_str().unwrap().to_owned();
    let revoked = fixture
        .client
        .delete(format!("{}/devices/{bob_device_id}", fixture.server.base))
        .bearer_auth(&fixture.bob)
        .send()
        .await
        .unwrap();
    assert_eq!(revoked.status(), StatusCode::NO_CONTENT);
    alice.send(&fixture.channel, "after bob was removed").await;
    alice.wait_message("after bob was removed").await;
    bob.wait_for(
        |value| {
            value["event"] == "snapshot"
                && value["snapshot"]["selected"]["messages"]
                    .as_array()
                    .is_some_and(|messages| {
                        messages.iter().any(|message| {
                            message["content"]
                                .as_str()
                                .is_some_and(|text| text.contains("Encrypted message unavailable"))
                        })
                    })
        },
        Duration::from_secs(20),
    )
    .await;
    let snapshot = bob.snapshot().await;
    assert_eq!(count_messages(&snapshot, "after bob was removed"), 0);

    // A revoked device cannot reopen its vault into a working MLS session.
    bob.stop();
    let mut revoked_bob = Host::start(
        &fixture.server.base,
        &fixture.bob,
        "bob-revoked",
        &envs(&fixture.bob_vault, &fixture.bob_config),
    );
    revoked_bob
        .wait_for(
            |value| {
                value["event"] == "notice"
                    && value["message"]
                        .as_str()
                        .is_some_and(|text| text.contains("revoked"))
            },
            Duration::from_secs(30),
        )
        .await;
    revoked_bob.select(&fixture.guild, &fixture.channel).await;
    let snapshot = revoked_bob.snapshot().await;
    assert_eq!(count_messages(&snapshot, "after bob was removed"), 0);
    revoked_bob.stop();
    alice.stop();

    // Corrupted vault: no MLS identity, notices instead of plaintext fallback.
    let corrupt_vault = fixture.alice_vault.with_file_name("corrupt.mls");
    let corrupt_meta = corrupt_vault.with_extension("meta.json");
    std::fs::copy(&fixture.alice_vault, &corrupt_vault).unwrap();
    std::fs::copy(
        fixture.alice_vault.with_extension("meta.json"),
        &corrupt_meta,
    )
    .unwrap();
    std::fs::write(&corrupt_vault, b"truncated").unwrap();
    let mut corrupt = Host::start(
        &fixture.server.base,
        &fixture.alice,
        "alice-corrupt",
        &envs(&corrupt_vault, &fixture.alice_config),
    );
    corrupt
        .wait_for(
            |value| {
                value["event"] == "notice"
                    && value["message"].as_str().is_some_and(|text| {
                        text.contains("corrupted") || text.contains("could not be opened")
                    })
            },
            Duration::from_secs(30),
        )
        .await;
    corrupt.select(&fixture.guild, &fixture.channel).await;
    let before = channel_messages(&fixture, &fixture.channel).await.len();
    corrupt
        .send(&fixture.channel, "corrupt device must not send")
        .await;
    corrupt
        .wait_for(
            |value| {
                value["event"] == "notice"
                    && value["message"].as_str().is_some_and(|text| {
                        text.contains("Encrypted channels need an MLS device")
                            || text.contains("nothing was sent")
                    })
            },
            Duration::from_secs(15),
        )
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(channel_messages(&fixture, &fixture.channel).await.len(), before);
    corrupt.stop();

    // An interrupted temporary write is ignored; the real vault still opens.
    std::fs::write(fixture.alice_vault.with_extension("tmp"), b"partial").unwrap();
    let mut reopened = Host::start(
        &fixture.server.base,
        &fixture.alice,
        "alice-reopened",
        &envs(&fixture.alice_vault, &fixture.alice_config),
    );
    reopened.ready().await;
    reopened.select(&fixture.guild, &fixture.channel).await;
    reopened.wait_message("secret hello").await;
    reopened.stop();

    // Server-side storage, logs and device records must not contain plaintext
    // or private key material.
    let mut blobs = Vec::new();
    blobs.push(serde_json::to_string(&channel_messages(&fixture, &fixture.channel).await).unwrap());
    if postgres {
        let url = std::env::var("OXICORD_TEST_DATABASE_URL").unwrap();
        let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .unwrap();
        tokio::spawn(connection);
        let rows = client
            .query(
                "SELECT encode(payload, 'escape') AS payload FROM messages WHERE channel_id = $1",
                &[&fixture.channel.parse::<i64>().unwrap()],
            )
            .await
            .unwrap();
        for row in rows {
            blobs.push(row.get::<_, String>("payload"));
        }
    } else {
        blobs.push(
            std::fs::read_to_string(fixture.directory.join("server").join("server.jsonl"))
                .unwrap_or_default(),
        );
    }
    for blob in &blobs {
        assert!(!blob.contains("secret hello"), "plaintext leaked to storage");
        assert!(!blob.contains("secret reply"));
        assert!(!blob.contains("while bob was offline"));
        assert!(!blob.contains(PASSPHRASE));
    }
    for line in fixture.server.logs.lock().unwrap().iter() {
        assert!(!line.contains("secret hello"), "plaintext leaked to server log");
        assert!(!line.contains(PASSPHRASE));
    }
    for line in alice_logs.lock().unwrap().iter() {
        assert!(!line.contains("secret hello"), "plaintext leaked to host log");
        assert!(!line.contains(PASSPHRASE));
    }
    let _ = fixture;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn encrypted_channels_through_the_file_store() {
    run_encrypted(
        ServerConfig { port: None, data_dir: None, database_url: None },
        false,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn encrypted_channels_through_postgres() {
    let Ok(url) = std::env::var("OXICORD_TEST_DATABASE_URL") else {
        eprintln!("skipping PostgreSQL Stage C: OXICORD_TEST_DATABASE_URL is not set");
        return;
    };
    run_encrypted(
        ServerConfig { port: None, data_dir: None, database_url: Some(url) },
        true,
    )
    .await;
}
