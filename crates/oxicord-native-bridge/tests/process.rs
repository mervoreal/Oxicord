use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use serde_json::{Value, json};

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/demo.jsonl")
}

fn run(args: &[&str], requests: &[Value]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_oxicord-native-bridge"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("bridge starts");

    {
        let stdin = child.stdin.as_mut().expect("stdin is piped");
        for request in requests {
            writeln!(stdin, "{request}").expect("request writes");
        }
    }

    child.wait_with_output().expect("bridge exits")
}

fn responses(output: &Output) -> Vec<Value> {
    let text = String::from_utf8(output.stdout.clone()).expect("stdout is utf8");
    text.lines()
        .map(|line| serde_json::from_str(line).expect("every stdout line is JSON"))
        .collect()
}

#[test]
fn json_lines_flow_over_stdin_and_stdout() {
    let fixture = fixture_path();
    let output = run(
        &["--fixture", fixture.to_str().unwrap()],
        &[
            json!({"id": 1, "command": "snapshot"}),
            json!({"id": 2, "command": "selectGuild", "guildId": "100"}),
            json!({"id": 3, "command": "selectChannel", "channelId": "11"}),
            json!({"id": 4, "command": "quit"}),
        ],
    );

    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    let lines = responses(&output);
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[0]["snapshot"]["guilds"][0]["name"], "Fixture Lab");
    assert_eq!(lines[1]["snapshot"]["selectedGuild"], "100");
    assert_eq!(lines[2]["snapshot"]["selected"]["messages"].as_array().unwrap().len(), 2);
    assert_eq!(lines[3]["closing"], true);

    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("loaded 4 fixture records from "));
    assert_eq!(stderr.lines().count(), 1);
}

#[test]
fn without_a_fixture_the_bridge_reports_logged_out() {
    let output = run(
        &[],
        &[
            json!({"id": 1, "command": "snapshot"}),
            json!({"id": 2, "command": "quit"}),
        ],
    );

    assert!(output.status.success());
    let lines = responses(&output);
    assert_eq!(lines[0]["snapshot"]["status"], "logged_out");
    assert_eq!(lines[0]["snapshot"]["connection"], "offline");
    assert!(lines[0]["snapshot"]["guilds"].as_array().unwrap().is_empty());
    assert!(output.stderr.is_empty());
}

#[test]
fn a_bad_line_does_not_close_the_pipe() {
    let fixture = fixture_path();
    let mut child = Command::new(env!("CARGO_BIN_EXE_oxicord-native-bridge"))
        .args(["--fixture", fixture.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("bridge starts");

    {
        let stdin = child.stdin.as_mut().expect("stdin is piped");
        writeln!(stdin, "not json").unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"id": 2, "command": "selectChannel", "channelId": "not-a-snowflake"})
        )
        .unwrap();
        writeln!(stdin, "{}", json!({"id": 3, "command": "snapshot"})).unwrap();
        writeln!(stdin, "{}", json!({"id": 4, "command": "quit"})).unwrap();
    }

    let output = child.wait_with_output().expect("bridge exits");
    assert!(output.status.success());
    let lines = responses(&output);
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["id"], Value::Null);
    assert_eq!(lines[0]["error"]["code"], "invalidRequest");
    assert_eq!(lines[1]["id"], 2);
    assert_eq!(lines[1]["error"]["code"], "invalidRequest");
    assert_eq!(lines[2]["ok"], true);
    assert_eq!(lines[3]["closing"], true);
}

#[test]
fn invalid_utf8_on_stdin_does_not_end_the_loop() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_oxicord-native-bridge"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("bridge starts");

    {
        let stdin = child.stdin.as_mut().expect("stdin is piped");
        stdin
            .write_all(b"{\"id\":1,\"command\":\"snapshot\"}\n")
            .unwrap();
        stdin.write_all(b"\xff\xfe not utf-8\n").unwrap();
        stdin
            .write_all(b"{\"id\":3,\"command\":\"quit\"}\n")
            .unwrap();
    }

    let output = child.wait_with_output().expect("bridge exits");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lines = responses(&output);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["ok"], true);
    assert_eq!(lines[1]["id"], Value::Null);
    assert_eq!(lines[1]["error"]["code"], "invalidRequest");
    assert_eq!(lines[2]["closing"], true);
}

#[test]
fn a_missing_fixture_exits_before_serving() {
    let missing = std::env::temp_dir().join(format!(
        "oxicord-native-bridge-missing-{}.jsonl",
        std::process::id()
    ));
    let output = run(&["--fixture", missing.to_str().unwrap()], &[]);

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("oxicord-native-bridge: could not read fixture "));
}
