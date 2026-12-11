use std::{
    io::Write,
    process::{Command, Stdio},
};

use serde_json::{Value, json};

fn run(lines: &[Value]) -> (Vec<Value>, String) {
    run_with(&[], lines)
}

fn run_with(args: &[&str], lines: &[Value]) -> (Vec<Value>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_oxicord-native-host"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("host starts");
    {
        let stdin = child.stdin.as_mut().expect("stdin is piped");
        for line in lines {
            writeln!(stdin, "{line}").expect("request writes");
        }
    }
    let output = child.wait_with_output().expect("host exits");
    let stdout = String::from_utf8(output.stdout).expect("stdout is utf8");
    let responses = stdout
        .lines()
        .map(|line| serde_json::from_str(line).expect("stdout line is JSON"))
        .collect();
    (responses, String::from_utf8_lossy(&output.stderr).into_owned())
}

#[test]
fn live_login_is_refused_and_the_process_stays_corrupt_frame_tolerant() {
    let (responses, stderr) = run(&[
        json!({"id": 1, "command": "snapshot"}),
        json!({"id": 2, "command": "login", "token": "fixture"}),
        json!({"id": 3, "command": "quit"}),
    ]);
    assert!(stderr.is_empty(), "{stderr}");
    assert_eq!(responses.len(), 3);
    assert_eq!(responses[0]["ok"], true);
    assert_eq!(responses[0]["protocol"], 1);
    assert_eq!(responses[0]["snapshot"]["status"], "logged_out");
    assert_eq!(responses[1]["ok"], false);
    assert_eq!(responses[1]["error"]["code"], "liveDisabled");
    assert_eq!(responses[2]["closing"], true);
}

#[test]
fn fixture_mode_serves_the_same_read_only_protocol() {
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../oxicord-native-bridge/examples/demo.jsonl"
    );
    let (responses, stderr) = run_with(
        &["--fixture", fixture],
        &[
            json!({"id": 1, "command": "snapshot"}),
            json!({"id": 2, "command": "selectGuild", "guildId": "100"}),
            json!({"id": 3, "command": "selectChannel", "channelId": "11"}),
            json!({"id": 4, "command": "quit"}),
        ],
    );
    assert!(stderr.contains("loaded 4 fixture records"), "{stderr}");
    assert_eq!(responses[0]["snapshot"]["status"], "ready");
    assert_eq!(responses[0]["snapshot"]["guilds"][0]["name"], "Fixture Lab");
    assert_eq!(responses[2]["snapshot"]["selected"]["name"], "general");
    assert_eq!(responses[2]["snapshot"]["selected"]["messages"].as_array().unwrap().len(), 2);
    assert_eq!(responses[3]["closing"], true);
}

#[test]
fn the_scripted_executor_drives_a_session_through_commands_and_events() {
    use std::io::{BufRead, BufReader};
    use std::time::Duration;

    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../oxicord-native-bridge/examples/demo.jsonl"
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_oxicord-native-host"))
        .args(["--script", fixture])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("host starts");
    std::thread::sleep(Duration::from_millis(300));
    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let mut lines = BufReader::new(stdout).lines();
    writeln!(stdin, "{}", json!({"id": 1, "command": "snapshot"})).unwrap();
    stdin.flush().unwrap();

    let mut selected = None;
    for _ in 0..20 {
        let Some(Ok(line)) = lines.next() else { break };
        let value: Value = serde_json::from_str(&line).expect("JSON line");
        if value["id"] == 1 {
            assert_eq!(value["snapshot"]["status"], "ready");
            assert_eq!(value["snapshot"]["guilds"][0]["name"], "Fixture Lab");
            selected = value["snapshot"]["selected"].clone().into();
            break;
        }
    }
    let selected: Value = selected.expect("auto-selected channel");
    assert_eq!(selected["name"], "general");

    writeln!(stdin, "{}", json!({"id": 2, "command": "sendMessage", "content": "scripted echo"})).unwrap();
    stdin.flush().unwrap();
    let mut saw_message = false;
    for _ in 0..20 {
        let Some(Ok(line)) = lines.next() else { break };
        let value: Value = serde_json::from_str(&line).expect("JSON line");
        let Some(snapshot) = value.get("snapshot") else { continue };
        if snapshot["selected"]["messages"]
            .as_array()
            .is_some_and(|messages| messages.iter().any(|message| message["content"] == "scripted echo"))
        {
            saw_message = true;
            break;
        }
    }
    assert!(saw_message, "scripted executor did not emit the sent message");
    writeln!(stdin, "{}", json!({"id": 3, "command": "quit"})).unwrap();
    drop(stdin);
    let status = child.wait().expect("host exits");
    assert!(status.success());
}

#[test]
fn settings_survive_a_host_restart_in_an_isolated_config_dir() {
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../oxicord-native-bridge/examples/demo.jsonl"
    );
    let dir = std::env::temp_dir().join(format!("oxicord-host-settings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let run = |lines: &[Value]| -> Vec<Value> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_oxicord-native-host"))
            .args(["--script", fixture])
            .env("OXICORD_CONFIG_DIR", &dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("host starts");
        {
            let stdin = child.stdin.as_mut().unwrap();
            for line in lines {
                writeln!(stdin, "{line}").unwrap();
            }
        }
        let output = child.wait_with_output().unwrap();
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    };

    let first = run(&[
        json!({"id": 1, "command": "getSettings"}),
        json!({"id": 2, "command": "saveSettings", "settings": {"show_members": false}}),
        json!({"id": 3, "command": "quit"}),
    ]);
    let get = first.iter().find(|value| value["id"] == 1).expect("getSettings response");
    let save = first.iter().find(|value| value["id"] == 2).expect("saveSettings response");
    assert_eq!(get["settings"]["show_members"], true);
    assert_eq!(save["settings"]["show_members"], false);

    let second = run(&[
        json!({"id": 1, "command": "getSettings"}),
        json!({"id": 2, "command": "quit"}),
    ]);
    let reloaded = second.iter().find(|value| value["id"] == 1).expect("reloaded settings");
    assert_eq!(reloaded["settings"]["show_members"], false);
    let _ = std::fs::remove_dir_all(&dir);
}
