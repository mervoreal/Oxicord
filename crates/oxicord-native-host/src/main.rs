//! JSON Lines host around `oxicord-session-executor`.
//!
//! It never starts a Discord session unless both `--live` is passed and a
//! `login` request arrives. Without `--live`, login is refused and the process
//! only answers snapshot/navigation requests against an empty session.
//!
//! `--local URL` selects Oxicord's own loopback server instead of Discord and
//! reuses the same command/event host boundary.

#![forbid(unsafe_code)]

use std::{
    io::{self, BufRead, Write},
    sync::Arc,
};

use oxicord_native_host::{Host, Push, Request, Response};
use tokio::sync::Mutex;

fn main() {
    let mut live = false;
    let mut fixture = None;
    let mut script = None;
    let mut local = None;
    let mut token = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--live" => live = true,
            "--fixture" => {
                let Some(path) = args.next() else {
                    eprintln!("--fixture needs a path");
                    std::process::exit(2);
                };
                fixture = Some(path);
            }
            "--script" => {
                let Some(path) = args.next() else {
                    eprintln!("--script needs a path");
                    std::process::exit(2);
                };
                script = Some(path);
            }
            "--local" => {
                let Some(url) = args.next() else {
                    eprintln!("--local needs a URL");
                    std::process::exit(2);
                };
                if !is_loopback(&url) {
                    eprintln!("--local only accepts a loopback http URL, not {url}");
                    std::process::exit(2);
                }
                local = Some(url);
            }
            "--token" => {
                let Some(value) = args.next() else {
                    eprintln!("--token needs a value");
                    std::process::exit(2);
                };
                token = Some(value);
            }
            "-h" | "--help" => {
                print!("{}", help());
                return;
            }
            other => {
                eprintln!("unknown argument {other}");
                std::process::exit(2);
            }
        }
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("failed to start the host runtime");
    if local.is_some() && script.is_some() {
        eprintln!("--local and --script are mutually exclusive");
        std::process::exit(2);
    }
    let token = token.or_else(|| std::env::var("OXICORD_LOCAL_TOKEN").ok());
    if let Err(error) = runtime.block_on(run(live, fixture, script, local, token)) {
        eprintln!("oxicord-native-host: {error}");
        std::process::exit(2);
    }
}

async fn run(
    live: bool,
    fixture: Option<String>,
    script_path: Option<String>,
    local: Option<String>,
    token: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let scripted = script_path.is_some();
    let local_mode = local.is_some();
    let (commands, events) = match (script_path, local) {
        (Some(path), _) => {
            let script = oxicord_native_host::script::Script::load(&path)?;
            let (commands, command_rx) = async_channel::unbounded();
            let (event_tx, events) = async_channel::unbounded();
            script.spawn(command_rx, event_tx);
            eprintln!("scripted executor loaded from {path}");
            (commands, events)
        }
        (None, Some(url)) => {
            let backend = oxicord_local_provider::start(url.clone());
            eprintln!("local provider connected to {url}");
            (backend.commands, backend.events)
        }
        (None, None) => {
            let backend = oxicord_session_executor::start();
            (backend.commands, backend.events)
        }
    };
    let (request_tx, requests) = async_channel::unbounded();
    std::thread::Builder::new()
        .name("native-host-stdin".into())
        .spawn(move || read_requests(request_tx))
        .expect("failed to spawn stdin reader");

    let out = Arc::new(Mutex::new(io::stdout()));
    let mut host = match fixture {
        Some(path) => {
            let mut bridge = oxicord_native_bridge::Bridge::new();
            let count = bridge.load_fixture(&path)?;
            eprintln!("loaded {count} fixture records from {path}");
            Host::from_fixture(commands.clone(), bridge.into_store())
        }
        None => Host::new(commands.clone(), live || scripted || local_mode),
    };
    if scripted || (local_mode && token.is_some()) {
        let response = host.handle(Request {
            id: None,
            command: "login".into(),
            guild_id: None,
            channel_id: None,
            token: Some(token.clone().unwrap_or_else(|| "scripted".into())),
            content: None,
            reply_to: None,
            message_id: None,
            emoji: None,
            settings: None,
        });
        if !response.ok {
            eprintln!("login refused: {}", response.error.map(|error| error.message).unwrap_or_default());
        }
    }

    loop {
        tokio::select! {
            request = requests.recv() => {
                let Ok(line) = request else { break };
                let (response, closing) = handle_line(&mut host, &line);
                write(&out, &response).await?;
                if closing {
                    let _ = commands.try_send(oxicord_client_core::Command::Logout);
                    break;
                }
            }
            event = events.recv() => {
                let Ok(event) = event else { break };
                if host.apply_event(event) {
                    let revision = host.revision();
                    let snapshot = host.snapshot();
                    write(&out, &Push::Snapshot {
                        protocol: oxicord_native_host::PROTOCOL,
                        revision,
                        snapshot,
                    }).await?;
                }
                if let Some(notice) = host.take_notice() {
                    write(&out, &Push::Notice {
                        protocol: oxicord_native_host::PROTOCOL,
                        message: notice,
                    }).await?;
                }
            }
        }
    }
    Ok(())
}

fn read_requests(tx: async_channel::Sender<String>) {
    let stdin = io::stdin();
    let mut lock = stdin.lock();
    let mut line = String::new();
    loop {
        line.clear();
        match lock.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                if !line.trim().is_empty() && tx.try_send(line.clone()).is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
}

fn handle_line(host: &mut Host, line: &str) -> (Response, bool) {
    let value: serde_json::Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(error) => {
            return (
                Response {
                    id: None,
                    protocol: oxicord_native_host::PROTOCOL,
                    ok: false,
                    snapshot: None,
                    revision: Some(host.revision()),
                    error: Some(oxicord_native_host::ProtocolError {
                        code: "invalidRequest",
                        message: format!("Request is not JSON: {error}"),
                    }),
                    closing: None,
                    settings: None,
                },
                false,
            );
        }
    };
    let id = value.get("id").and_then(|id| id.as_u64());
    match serde_json::from_value::<Request>(value) {
        Ok(request) => {
            let closing = request.command == "quit";
            (host.handle(request), closing)
        }
        Err(error) => (
            Response {
                id,
                protocol: oxicord_native_host::PROTOCOL,
                ok: false,
                snapshot: None,
                revision: Some(host.revision()),
                error: Some(oxicord_native_host::ProtocolError {
                    code: "invalidRequest",
                    message: error.to_string(),
                }),
                closing: None,
                settings: None,
            },
            false,
        ),
    }
}

async fn write(out: &Arc<Mutex<io::Stdout>>, value: &impl serde::Serialize) -> io::Result<()> {
    let mut out = out.lock().await;
    serde_json::to_writer(&mut *out, value)?;
    out.write_all(b"\n")?;
    out.flush()
}

fn is_loopback(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
    else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or_default();
    host == "127.0.0.1"
        || host.starts_with("127.0.0.1:")
        || host == "localhost"
        || host.starts_with("localhost:")
        || host.starts_with("[::1]")
}

fn help() -> &'static str {
    "\
oxicord-native-host - JSON Lines host for the native Oxicord frontend

Without --live, Discord sign-in is refused and the process never opens a
session. --local URL selects Oxicord's own loopback server and reuses the same
host boundary; --token supplies its bearer token (or OXICORD_LOCAL_TOKEN).

Commands: snapshot, selectGuild, selectChannel, loadOlder, login, logout, quit.
"
}
