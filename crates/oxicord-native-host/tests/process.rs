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
