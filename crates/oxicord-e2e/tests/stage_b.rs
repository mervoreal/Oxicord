//! Two independent native hosts against a real server process.
//!
//! Run with:
//!   cargo build -p oxicord-server -p oxicord-native-host
//!   cargo test -p oxicord-e2e --test stage_b -- --nocapture
//!
//! Set `OXICORD_TEST_DATABASE_URL` to also run the PostgreSQL variant.

use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use base64::Engine;
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use tokio::sync::mpsc;

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn binary(name: &str) -> PathBuf {
    let test = std::env::current_exe().expect("test path");
    let target = test
        .parent()
        .and_then(|path| path.parent())
        .expect("target directory");
    let path = target.join(name);
    assert!(
        path.exists(),
        "{} is missing; run cargo build -p oxicord-server -p oxicord-native-host",
        path.display()
    );
    path
}

#[derive(Clone)]
struct ServerConfig {
    port: Option<u16>,
    data_dir: Option<PathBuf>,
    database_url: Option<String>,
}

struct Server {
    child: Child,
    base: String,
    config: ServerConfig,
}

fn launch(config: &ServerConfig) -> (Child, String) {
    let port = config.port.expect("port assigned before launch");
    let mut command = Command::new(binary("oxicord-server"));
    command.args(["--bind", &format!("127.0.0.1:{port}")]);
    if let Some(directory) = &config.data_dir {
        command.args(["--data-dir", directory.to_str().unwrap()]);
    }
    if let Some(url) = &config.database_url {
        command.args(["--database-url", url]);
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("server starts");
    let stdout = child.stdout.take().expect("server stdout");
    let stderr = child.stderr.take().expect("server stderr");
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            eprintln!("[server] {line}");
        }
    });
    let mut line = String::new();
    BufReader::new(stdout).read_line(&mut line).expect("server banner");
    let base = format!(
        "http://{}",
        line.split("http://")
            .nth(1)
            .unwrap_or_else(|| panic!("server did not print a URL: {line:?}"))
            .trim()
    );
    assert!(base.ends_with(&port.to_string()), "unexpected server URL {base}");
    (child, base)
}

impl Server {
    fn spawn(mut config: ServerConfig) -> Self {
        let port = config.port.unwrap_or_else(|| {
            let listener = TcpListener::bind("127.0.0.1:0").expect("free port");
            let port = listener.local_addr().unwrap().port();
            drop(listener);
            port
        });
        config.port = Some(port);
        let (child, base) = launch(&config);
        Self { child, base, config }
    }

    fn restart(&mut self) {
        self.stop();
        for _ in 0..20 {
            let (child, _) = launch(&self.config);
            self.child = child;
            return;
        }
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        std::thread::sleep(Duration::from_millis(300));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Host {
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::UnboundedReceiver<Value>,
    pushes: Vec<Value>,
    seq: u64,
    label: String,
}

impl Host {
    fn start(base: &str, token: &str, label: &str) -> Self {
        let mut child = Command::new(binary("oxicord-native-host"))
            .args(["--local", base, "--token", token])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("native host starts");
        let stdin = child.stdin.take().expect("host stdin");
        let stdout = child.stdout.take().expect("host stdout");
        let stderr = child.stderr.take().expect("host stderr");
        let label_owned = label.to_owned();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                eprintln!("[{label_owned}] {line}");
            }
        });
        let (tx, rx) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    let _ = tx.send(value);
                }
            }
        });
        Self { child, stdin, rx, pushes: Vec::new(), seq: 0, label: label.to_owned() }
    }

    async fn request(&mut self, mut body: Value) -> Value {
        self.seq += 1;
        body["id"] = json!(self.seq);
        writeln!(self.stdin, "{body}").expect("host request write");
        self.stdin.flush().expect("host request flush");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let next = tokio::time::timeout(remaining, self.rx.recv())
                .await
                .unwrap_or_else(|_| panic!("{}: response timeout for {body}", self.label))
                .unwrap_or_else(|| panic!("{}: host exited", self.label));
            if next["id"] == json!(self.seq) {
                return next;
            }
            self.pushes.push(next);
        }
    }

    async fn wait_for<F>(&mut self, predicate: F, timeout: Duration) -> Value
    where
        F: Fn(&Value) -> bool,
    {
        if let Some(found) = self.pushes.iter().find(|value| predicate(value)) {
            return found.clone();
        }
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let next = tokio::time::timeout(remaining, self.rx.recv())
                .await
                .unwrap_or_else(|_| panic!("{}: push timeout", self.label))
                .unwrap_or_else(|| panic!("{}: host exited", self.label));
            if predicate(&next) {
                return next;
            }
            self.pushes.push(next);
        }
    }

    async fn ready(&mut self) {
        self.wait_for(
            |value| {
                value["event"] == "snapshot"
                    && value["snapshot"]["guilds"]
                        .as_array()
                        .is_some_and(|guilds| !guilds.is_empty())
            },
            Duration::from_secs(15),
        )
        .await;
    }

    async fn select(&mut self, guild: &str, channel: &str) {
        let response = self
            .request(json!({"command": "selectGuild", "guildId": guild}))
            .await;
        assert!(response["ok"].as_bool().unwrap_or(false), "selectGuild: {response}");
        let response = self
            .request(json!({"command": "selectChannel", "channelId": channel}))
            .await;
        assert!(response["ok"].as_bool().unwrap_or(false), "selectChannel: {response}");
    }

    async fn send(&mut self, channel: &str, content: &str) {
        let response = self
            .request(json!({"command": "sendMessage", "channelId": channel, "content": content}))
            .await;
        assert!(response["ok"].as_bool().unwrap_or(false), "sendMessage: {response}");
    }

    async fn wait_message(&mut self, content: &str) {
        self.wait_for(
            |value| {
                value["event"] == "snapshot"
                    && value["snapshot"]["selected"]["messages"]
                        .as_array()
                        .is_some_and(|messages| {
                            messages.iter().any(|message| message["content"] == content)
                        })
            },
            Duration::from_secs(20),
        )
        .await;
    }

    async fn snapshot(&mut self) -> Value {
        let response = self.request(json!({"command": "snapshot"})).await;
        response["snapshot"].clone()
    }

    fn stop(mut self) {
        let _ = writeln!(self.stdin, "{{\"id\":999999,\"command\":\"quit\"}}");
        let _ = self.stdin.flush();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    format!(
        "{prefix}{}{}",
        nanos % 1_000_000,
        SEQUENCE.fetch_add(1, Ordering::Relaxed) % 100
    )
}

async fn register(client: &Client, base: &str, name: &str) -> (String, Value) {
    let response = client
        .post(format!("{base}/auth/register"))
        .json(&json!({"username": name, "password": "stage-b-password"}))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let body: Value = response.json().await.unwrap();
    assert_eq!(status, StatusCode::CREATED, "register {name}: {body}");
    (body["token"].as_str().unwrap().to_owned(), body["account"].clone())
}

async fn post(client: &Client, base: &str, token: &str, path: &str, body: Value) -> (StatusCode, Value) {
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

fn payload(content: &str) -> String {
    base64::engine::general_purpose::STANDARD
        .encode(json!({"v": 1, "kind": "text", "content": content}).to_string())
}

async fn send_http(
    client: &Client,
    base: &str,
    token: &str,
    channel: &str,
    nonce: &str,
    content: &str,
) -> (StatusCode, Value) {
    post(
        client,
        base,
        token,
        &format!("/channels/{channel}/messages"),
        json!({"nonce": nonce, "payload": payload(content)}),
    )
    .await
}

async fn run_stage_b(config: ServerConfig) {
    let mut server = Server::spawn(config);
    let client = Client::new();
    let base = server.base.clone();
    let suffix = unique("e");

    let alice_name = format!("alice{suffix}");
    let bob_name = format!("bob{suffix}");
    let mallory_name = format!("mallory{suffix}");
    let (alice_token, alice) = register(&client, &base, &alice_name).await;
    let (bob_token, bob) = register(&client, &base, &bob_name).await;
    let (mallory_token, _mallory) = register(&client, &base, &mallory_name).await;

    let duplicate = client
        .post(format!("{base}/auth/register"))
        .json(&json!({"username": alice_name, "password": "stage-b-password"}))
        .send()
        .await
        .unwrap();
    assert_eq!(duplicate.status(), StatusCode::CONFLICT);
    let wrong = client
        .post(format!("{base}/auth/login"))
        .json(&json!({"username": alice_name, "password": "wrong-password"}))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    let (status, guild) = post(
        &client,
        &base,
        &alice_token,
        "/guilds",
        json!({"name": format!("Guild {suffix}")}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let guild_id = guild["id"].as_str().unwrap().to_owned();
    let (status, general) = post(
        &client,
        &base,
        &alice_token,
        &format!("/guilds/{guild_id}/channels"),
        json!({"name": "general"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let general_id = general["id"].as_str().unwrap().to_owned();
    let (status, readonly) = post(
        &client,
        &base,
        &alice_token,
        &format!("/guilds/{guild_id}/channels"),
        json!({"name": "announcements", "readonly": true}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let readonly_id = readonly["id"].as_str().unwrap().to_owned();

    // Seed enough history that the first page and an older page are distinct.
    for index in 0..60 {
        let (status, _) = send_http(
            &client,
            &base,
            &alice_token,
            &general_id,
            &format!("seed-{index}"),
            &format!("seed message {index}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    // A non-member cannot read or write, even with a valid account token.
    let denied = client
        .get(format!("{base}/channels/{general_id}/messages"))
        .bearer_auth(&mallory_token)
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    let (status, _) = send_http(
        &client,
        &base,
        &mallory_token,
        &general_id,
        "mallory",
        "not allowed",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, invite) = post(
        &client,
        &base,
        &alice_token,
        &format!("/guilds/{guild_id}/invites"),
        json!({"role": "member", "max_uses": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let code = invite["code"].as_str().unwrap().to_owned();
    let accepted = client
        .post(format!("{base}/invites/{code}/accept"))
        .bearer_auth(&bob_token)
        .send()
        .await
        .unwrap();
    assert_eq!(accepted.status(), StatusCode::OK);
    let bootstrap: Value = client
        .get(format!("{base}/bootstrap"))
        .bearer_auth(&bob_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bootstrap["guilds"][0]["role"], "member");

    let mut alice_host = Host::start(&base, &alice_token, "alice");
    let mut bob_host = Host::start(&base, &bob_token, "bob");
    alice_host.ready().await;
    bob_host.ready().await;
    alice_host.select(&guild_id, &general_id).await;
    bob_host.select(&guild_id, &general_id).await;

    alice_host.send(&general_id, "hello bob").await;
    bob_host.wait_message("hello bob").await;
    bob_host.send(&general_id, "hello alice").await;
    alice_host.wait_message("hello alice").await;

    // The first page is the newest 50; one older page reaches the start.
    let before = alice_host.snapshot().await;
    let before_count = before["selected"]["messages"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    assert!(before_count >= 50, "expected at least a full first page, got {before_count}");
    let response = alice_host
        .request(json!({"command": "loadOlder"}))
        .await;
    assert!(response["ok"].as_bool().unwrap_or(false), "loadOlder: {response}");
    tokio::time::sleep(Duration::from_millis(600)).await;
    let after = alice_host.snapshot().await;
    let messages = after["selected"]["messages"].as_array().cloned().unwrap_or_default();
    assert!(
        messages.len() > before_count,
        "older page did not arrive: {before_count} -> {}",
        messages.len()
    );
    let mut ids: Vec<_> = messages.iter().map(|message| message["id"].clone()).collect();
    let total = ids.len();
    ids.sort_by_key(|id| id.as_str().unwrap_or_default().to_owned());
    ids.dedup();
    assert_eq!(ids.len(), total, "pagination returned duplicate rows");

    // A repeated nonce is one stored message; the live broadcast also fires once.
    let (status, first) = send_http(
        &client,
        &base,
        &alice_token,
        &general_id,
        "dedup-nonce",
        "deduplicated payload",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["created"], true);
    let (status, second) = send_http(
        &client,
        &base,
        &alice_token,
        &general_id,
        "dedup-nonce",
        "deduplicated payload",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["created"], false);
    assert_eq!(first["message"]["id"], second["message"]["id"]);
    alice_host.wait_message("deduplicated payload").await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let snapshot = alice_host.snapshot().await;
    let copies = count_messages(&snapshot, "deduplicated payload");
    assert_eq!(copies, 1, "deduplicated message rendered {copies} times");

    // A member may not post to a read-only channel; the host surfaces the
    // server's refusal instead of pretending it succeeded.
    bob_host.select(&guild_id, &readonly_id).await;
    bob_host.send(&readonly_id, "should be refused").await;
    bob_host
        .wait_for(
            |value| value["event"] == "notice" && value["message"].as_str().is_some_and(|text| text.contains("refused")),
            Duration::from_secs(10),
        )
        .await;

    // Take the server away, bring it back on the same port, and let the
    // client's reconnect sync fill the gap.
    bob_host.select(&guild_id, &general_id).await;
    bob_host.wait_message("hello alice").await;
    server.stop();
    tokio::time::sleep(Duration::from_millis(700)).await;
    server.restart();
    let (status, sent) = send_http(
        &client,
        &base,
        &alice_token,
        &general_id,
        "offline-gap",
        "while you were away",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    bob_host.wait_message("while you were away").await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let snapshot = bob_host.snapshot().await;
    assert_eq!(count_messages(&snapshot, "while you were away"), 1);

    // Dropping every client and restarting the server keeps the timeline.
    alice_host.stop();
    bob_host.stop();
    server.stop();
    server.restart();
    let mut restored = Host::start(&base, &bob_token, "bob-restored");
    restored.ready().await;
    restored.select(&guild_id, &general_id).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let snapshot = restored.snapshot().await;
    let contents: Vec<_> = snapshot["selected"]["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|message| message["content"].as_str())
        .collect();
    assert!(contents.contains(&"hello bob"), "missing hello bob");
    assert!(contents.contains(&"while you were away"), "missing offline message");
    assert_eq!(count_messages(&snapshot, "deduplicated payload"), 1);
    restored.stop();

    let _ = (alice, bob);
}

fn count_messages(snapshot: &Value, content: &str) -> usize {
    snapshot["selected"]["messages"]
        .as_array()
        .map(|messages| {
            messages
                .iter()
                .filter(|message| message["content"] == content)
                .count()
        })
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_native_hosts_share_durable_permissioned_history() {
    let directory = std::env::temp_dir().join(unique("oxicord-e2e-"));
    let _ = std::fs::remove_dir_all(&directory);
    run_stage_b(ServerConfig {
        port: None,
        data_dir: Some(directory.clone()),
        database_url: None,
    })
    .await;
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn postgres_backend_passes_the_same_end_to_end_flow() {
    let Ok(url) = std::env::var("OXICORD_TEST_DATABASE_URL") else {
        eprintln!("skipping PostgreSQL end-to-end test: OXICORD_TEST_DATABASE_URL is not set");
        return;
    };
    run_stage_b(ServerConfig { port: None, data_dir: None, database_url: Some(url) }).await;
}
