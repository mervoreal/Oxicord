#![allow(dead_code)]

use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use base64::Engine;
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use tokio::sync::mpsc;

static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn binary(name: &str) -> PathBuf {
    let test = std::env::current_exe().expect("test path");
    let target = test.parent().and_then(|path| path.parent()).expect("target directory");
    let path = target.join(name);
    assert!(
        path.exists(),
        "{} is missing; run cargo build -p oxicord-server -p oxicord-native-host",
        path.display()
    );
    path
}

pub fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    format!(
        "{prefix}{}{}",
        nanos % 1_000_000,
        SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 100
    )
}

#[derive(Clone)]
pub struct ServerConfig {
    pub port: Option<u16>,
    pub data_dir: Option<PathBuf>,
    pub database_url: Option<String>,
}

pub struct Server {
    child: Child,
    pub base: String,
    pub port: u16,
    config: ServerConfig,
    pub logs: Arc<Mutex<Vec<String>>>,
}

fn launch(config: &ServerConfig) -> (Child, String, Arc<Mutex<Vec<String>>>) {
    let port = config.port.expect("port");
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
    let logs = Arc::new(Mutex::new(Vec::new()));
    let logs_thread = logs.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            eprintln!("[server] {line}");
            if let Ok(mut logs) = logs_thread.lock() {
                logs.push(line);
            }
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
    (child, base, logs)
}

impl Server {
    pub fn spawn(mut config: ServerConfig) -> Self {
        let port = config.port.unwrap_or_else(|| {
            let listener = TcpListener::bind("127.0.0.1:0").expect("free port");
            let port = listener.local_addr().unwrap().port();
            drop(listener);
            port
        });
        config.port = Some(port);
        let (child, base, logs) = launch(&config);
        Self { child, base, port, config, logs }
    }

    pub fn restart(&mut self) {
        self.stop();
        for _ in 0..20 {
            let (child, _, logs) = launch(&self.config);
            self.child = child;
            self.logs = logs;
            return;
        }
    }

    pub fn stop(&mut self) {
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

pub struct Host {
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::UnboundedReceiver<Value>,
    pub pushes: Vec<Value>,
    seq: u64,
    pub label: String,
    pub logs: Arc<Mutex<Vec<String>>>,
}

impl Host {
    pub fn start(base: &str, token: &str, label: &str, extra_env: &[(&str, String)]) -> Self {
        let mut command = Command::new(binary("oxicord-native-host"));
        command
            .args(["--local", base, "--token", token])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (name, value) in extra_env {
            command.env(name, value);
        }
        let mut child = command.spawn().expect("native host starts");
        let stdin = child.stdin.take().expect("host stdin");
        let stdout = child.stdout.take().expect("host stdout");
        let stderr = child.stderr.take().expect("host stderr");
        let label_owned = label.to_owned();
        let logs = Arc::new(Mutex::new(Vec::new()));
        let logs_thread = logs.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                eprintln!("[{label_owned}] {line}");
                if let Ok(mut logs) = logs_thread.lock() {
                    logs.push(line);
                }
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
        Self { child, stdin, rx, pushes: Vec::new(), seq: 0, label: label.to_owned(), logs }
    }

    pub async fn request(&mut self, mut body: Value) -> Value {
        self.seq += 1;
        body["id"] = json!(self.seq);
        writeln!(self.stdin, "{body}").expect("host request write");
        self.stdin.flush().expect("host request flush");
        let deadline = Instant::now() + Duration::from_secs(40);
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

    pub async fn wait_for<F>(&mut self, predicate: F, timeout: Duration) -> Value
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

    pub async fn ready(&mut self) {
        self.wait_for(
            |value| {
                value["event"] == "snapshot"
                    && value["snapshot"]["guilds"]
                        .as_array()
                        .is_some_and(|guilds| !guilds.is_empty())
            },
            Duration::from_secs(45),
        )
        .await;
    }

    pub async fn select(&mut self, guild: &str, channel: &str) {
        let response = self.request(json!({"command": "selectGuild", "guildId": guild})).await;
        assert!(response["ok"].as_bool().unwrap_or(false), "selectGuild: {response}");
        let response = self
            .request(json!({"command": "selectChannel", "channelId": channel}))
            .await;
        assert!(response["ok"].as_bool().unwrap_or(false), "selectChannel: {response}");
    }

    pub async fn send(&mut self, channel: &str, content: &str) {
        let response = self
            .request(json!({"command": "sendMessage", "channelId": channel, "content": content}))
            .await;
        assert!(response["ok"].as_bool().unwrap_or(false), "sendMessage: {response}");
    }

    pub async fn wait_message(&mut self, content: &str) {
        let current = self.snapshot().await;
        if current["selected"]["messages"]
            .as_array()
            .is_some_and(|messages| {
                messages.iter().any(|message| message["content"] == content)
            })
        {
            return;
        }
        self.wait_for(
            |value| {
                value["event"] == "snapshot"
                    && value["snapshot"]["selected"]["messages"]
                        .as_array()
                        .is_some_and(|messages| {
                            messages.iter().any(|message| message["content"] == content)
                        })
            },
            Duration::from_secs(30),
        )
        .await;
    }

    pub fn messages(&self, value: &Value) -> Vec<Value> {
        value["snapshot"]["selected"]["messages"].as_array().cloned().unwrap_or_default()
    }

    pub async fn snapshot(&mut self) -> Value {
        let response = self.request(json!({"command": "snapshot"})).await;
        response["snapshot"].clone()
    }

    pub fn stop(mut self) {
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

pub async fn register(client: &Client, base: &str, name: &str) -> (String, Value) {
    let response = client
        .post(format!("{base}/auth/register"))
        .json(&json!({"username": name, "password": "stage-c-password"}))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let body: Value = response.json().await.unwrap();
    assert_eq!(status, StatusCode::CREATED, "register {name}: {body}");
    (body["token"].as_str().unwrap().to_owned(), body["account"].clone())
}

pub async fn post(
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

pub fn base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub async fn send_payload(
    client: &Client,
    base: &str,
    token: &str,
    channel: &str,
    nonce: &str,
    payload: &Value,
) -> (StatusCode, Value) {
    post(
        client,
        base,
        token,
        &format!("/channels/{channel}/messages"),
        json!({"nonce": nonce, "payload": base64(payload.to_string().as_bytes())}),
    )
    .await
}

pub fn decode_payload(envelope: &Value) -> Option<Value> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(envelope["payload"].as_str()?)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn count_messages(snapshot: &Value, content: &str) -> usize {
    snapshot["selected"]["messages"]
        .as_array()
        .map(|messages| messages.iter().filter(|message| message["content"] == content).count())
        .unwrap_or_default()
}
