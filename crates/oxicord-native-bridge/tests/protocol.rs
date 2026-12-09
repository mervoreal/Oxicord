use std::path::PathBuf;

use oxicord_native_bridge::{Bridge, PROTOCOL_VERSION};
use serde_json::{Value, json};

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/demo.jsonl")
}

fn loaded() -> Bridge {
    let mut bridge = Bridge::new();
    bridge.load_fixture(fixture_path()).expect("demo fixture loads");
    bridge
}

fn call(bridge: &mut Bridge, request: Value) -> Value {
    serde_json::to_value(bridge.handle_line(&request.to_string())).expect("response serializes")
}

#[test]
fn fixture_snapshot_matches_the_engine_view() {
    let mut bridge = loaded();
    let response = call(&mut bridge, json!({"id": 1, "command": "snapshot"}));

    assert_eq!(response["id"], 1);
    assert_eq!(response["protocol"], PROTOCOL_VERSION);
    assert_eq!(response["ok"], true);
    assert_eq!(response["snapshot"]["status"], "ready");
    assert_eq!(response["snapshot"]["connection"], "fixture");
    assert_eq!(response["snapshot"]["error"], Value::Null);
    assert_eq!(response["snapshot"]["me"]["displayName"], "You");
    assert_eq!(response["snapshot"]["guilds"][0]["name"], "Fixture Lab");
    assert_eq!(response["snapshot"]["guilds"][0]["initials"], "FL");
    assert_eq!(response["snapshot"]["dms"][0]["name"], "Ada");
    assert!(response["snapshot"]["selected"].is_null());
    assert!(response["snapshot"]["selectedGuild"].is_null());
}

#[test]
fn selecting_a_guild_then_a_channel_returns_history() {
    let mut bridge = loaded();
    let sidebar = call(
        &mut bridge,
        json!({"id": 2, "command": "selectGuild", "guildId": "100"}),
    );
    assert_eq!(sidebar["snapshot"]["selectedGuild"], "100");
    assert_eq!(sidebar["snapshot"]["channels"][0]["category"], "Text");
    assert_eq!(sidebar["snapshot"]["channels"][0]["channels"][0]["name"], "general");
    assert_eq!(sidebar["snapshot"]["channels"][0]["channels"][1]["name"], "offtopic");

    let opened = call(
        &mut bridge,
        json!({"id": 3, "command": "selectChannel", "channelId": "11"}),
    );
    let selected = &opened["snapshot"]["selected"];
    assert_eq!(selected["id"], "11");
    assert_eq!(selected["guildId"], "100");
    assert_eq!(selected["name"], "general");
    assert_eq!(selected["canSend"], true);
    assert_eq!(selected["hasMore"], false);
    assert_eq!(selected["messages"].as_array().unwrap().len(), 2);
    assert_eq!(selected["messages"][0]["authorName"], "Ada");
    assert_eq!(selected["messages"][0]["content"], "first offline fixture message");
    assert_eq!(selected["messages"][1]["authorName"], "Amazing Grace");
}

#[test]
fn a_fixture_message_create_opens_its_channel() {
    let mut bridge = loaded();
    let opened = call(
        &mut bridge,
        json!({"id": 1, "command": "selectChannel", "channelId": "12"}),
    );
    let selected = &opened["snapshot"]["selected"];
    assert_eq!(selected["name"], "offtopic");
    assert_eq!(selected["messages"].as_array().unwrap().len(), 1);
    assert_eq!(
        selected["messages"][0]["content"],
        "a live style fixture message with no history page"
    );
}

#[test]
fn selecting_a_dm_returns_to_the_dm_home() {
    let mut bridge = loaded();
    call(
        &mut bridge,
        json!({"id": 1, "command": "selectGuild", "guildId": "100"}),
    );
    let response = call(
        &mut bridge,
        json!({"id": 2, "command": "selectChannel", "channelId": "50"}),
    );

    assert!(response["snapshot"]["selectedGuild"].is_null());
    let selected = &response["snapshot"]["selected"];
    assert_eq!(selected["name"], "Ada");
    assert_eq!(selected["guildId"], Value::Null);
    assert_eq!(selected["messages"].as_array().unwrap().len(), 1);
    assert_eq!(
        selected["messages"][0]["content"],
        "a direct message that never touched the network"
    );
}

#[test]
fn selecting_null_guild_returns_to_the_dm_home() {
    let mut bridge = loaded();
    call(
        &mut bridge,
        json!({"id": 1, "command": "selectGuild", "guildId": "100"}),
    );
    call(
        &mut bridge,
        json!({"id": 2, "command": "selectChannel", "channelId": "11"}),
    );
    let response = call(
        &mut bridge,
        json!({"id": 3, "command": "selectGuild", "guildId": null}),
    );

    assert!(response["snapshot"]["selectedGuild"].is_null());
    assert!(response["snapshot"]["selected"].is_null());
    assert!(response["snapshot"]["channels"].as_array().unwrap().is_empty());
}

#[test]
fn a_rejected_selection_leaves_the_current_one_alone() {
    let mut bridge = loaded();
    call(
        &mut bridge,
        json!({"id": 1, "command": "selectGuild", "guildId": "100"}),
    );

    let bad_guild = call(
        &mut bridge,
        json!({"id": 2, "command": "selectGuild", "guildId": "999"}),
    );
    assert_eq!(bad_guild["ok"], false);
    assert_eq!(bad_guild["error"]["code"], "unknownGuild");
    assert!(bad_guild["error"]["message"].as_str().unwrap().contains("999"));

    let bad_channel = call(
        &mut bridge,
        json!({"id": 3, "command": "selectChannel", "channelId": "999"}),
    );
    assert_eq!(bad_channel["ok"], false);
    assert_eq!(bad_channel["error"]["code"], "unknownChannel");

    let snapshot = call(&mut bridge, json!({"id": 4, "command": "snapshot"}));
    assert_eq!(snapshot["snapshot"]["selectedGuild"], "100");
    assert!(snapshot["snapshot"]["selected"].is_null());
}

#[test]
fn malformed_requests_get_errors_without_ending_the_session() {
    let mut bridge = loaded();

    let invalid = bridge.handle_line("{not json");
    let invalid = serde_json::to_value(invalid).unwrap();
    assert_eq!(invalid["id"], Value::Null);
    assert_eq!(invalid["ok"], false);
    assert_eq!(invalid["error"]["code"], "invalidRequest");
    assert_eq!(invalid["protocol"], PROTOCOL_VERSION);

    let missing = call(
        &mut bridge,
        json!({"id": 2, "command": "selectChannel"}),
    );
    assert_eq!(missing["ok"], false);
    assert_eq!(missing["error"]["code"], "missingField");

    let unknown = call(&mut bridge, json!({"id": 3, "command": "dance"}));
    assert_eq!(unknown["ok"], false);
    assert_eq!(unknown["error"]["code"], "unknownCommand");

    let bad_id = call(
        &mut bridge,
        json!({"id": 4, "command": "selectChannel", "channelId": "not-a-snowflake"}),
    );
    assert_eq!(bad_id["id"], 4);
    assert_eq!(bad_id["ok"], false);
    assert_eq!(bad_id["error"]["code"], "invalidRequest");

    let still_alive = call(&mut bridge, json!({"id": 5, "command": "snapshot"}));
    assert_eq!(still_alive["ok"], true);
}

#[test]
fn a_malformed_request_echoes_its_id_so_the_caller_does_not_hang() {
    let mut bridge = loaded();

    let bad_field = bridge.handle_line(
        r#"{"id":9,"command":"selectChannel","channelId":"not-a-snowflake"}"#,
    );
    let bad_field = serde_json::to_value(bad_field).unwrap();
    assert_eq!(bad_field["id"], 9);
    assert_eq!(bad_field["ok"], false);
    assert_eq!(bad_field["error"]["code"], "invalidRequest");

    let bad_command = bridge.handle_line(r#"{"id":10,"command":7}"#);
    let bad_command = serde_json::to_value(bad_command).unwrap();
    assert_eq!(bad_command["id"], 10);
    assert_eq!(bad_command["error"]["code"], "invalidRequest");

    // A line that is not JSON at all has no id to recover.
    let not_json = bridge.handle_line("{not json");
    let not_json = serde_json::to_value(not_json).unwrap();
    assert_eq!(not_json["id"], Value::Null);
    assert_eq!(not_json["error"]["code"], "invalidRequest");
}

#[test]
fn a_category_cannot_be_opened_as_a_timeline() {
    let mut bridge = loaded();
    call(
        &mut bridge,
        json!({"id": 1, "command": "selectGuild", "guildId": "100"}),
    );

    let category = call(
        &mut bridge,
        json!({"id": 2, "command": "selectChannel", "channelId": "10"}),
    );
    assert_eq!(category["id"], 2);
    assert_eq!(category["ok"], false);
    assert_eq!(category["error"]["code"], "unsupportedChannel");
    assert!(category["error"]["message"]
        .as_str()
        .unwrap()
        .contains("10"));

    let snapshot = call(&mut bridge, json!({"id": 3, "command": "snapshot"}));
    assert_eq!(snapshot["snapshot"]["selectedGuild"], "100");
    assert!(snapshot["snapshot"]["selected"].is_null());

    let channel = call(
        &mut bridge,
        json!({"id": 4, "command": "selectChannel", "channelId": "11"}),
    );
    assert_eq!(channel["ok"], true);
    assert_eq!(channel["snapshot"]["selected"]["name"], "general");
}

#[test]
fn a_history_page_must_belong_to_its_channel() {
    let mut bridge = Bridge::new();
    let error = bridge
        .load_fixture_str(
            "{\"event\":\"READY\",\"data\":{\"user\":{\"id\":\"1\",\"username\":\"me\"},\"session_id\":\"s\"}}\n\
             {\"event\":\"HISTORY\",\"data\":{\"channelId\":\"11\",\"messages\":[{\"id\":\"1\",\"channel_id\":\"12\",\"author\":{\"id\":\"2\",\"username\":\"ada\"},\"timestamp\":\"2026-12-09T12:00:00+00:00\"}]}}",
        )
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "fixture line 2: history for channel 11 contains a message for channel 12"
    );
    assert_eq!(bridge.snapshot().status, "logged_out");
}

#[test]
fn invalid_utf8_lines_are_rejected_without_ending_the_session() {
    let mut bridge = loaded();

    let invalid = bridge.handle_bytes(b"{\"id\":1,\"command\":\"snapshot\"}\xff\n");
    let invalid = serde_json::to_value(invalid).unwrap();
    assert_eq!(invalid["id"], Value::Null);
    assert_eq!(invalid["ok"], false);
    assert_eq!(invalid["error"]["code"], "invalidRequest");

    let next = bridge.handle_bytes(b"{\"id\":2,\"command\":\"snapshot\"}\r\n");
    let next = serde_json::to_value(next).unwrap();
    assert_eq!(next["id"], 2);
    assert_eq!(next["ok"], true);
}


#[test]
fn quit_asks_the_shell_to_close() {
    let mut bridge = loaded();
    let response = call(&mut bridge, json!({"id": 7, "command": "quit"}));

    assert_eq!(response["id"], 7);
    assert_eq!(response["ok"], true);
    assert_eq!(response["closing"], true);
    assert!(response["snapshot"].is_null());
}

#[test]
fn a_bad_fixture_line_reports_its_number() {
    let mut bridge = Bridge::new();
    let error = bridge
        .load_fixture_str(
            "{\"event\":\"READY\",\"data\":{\"user\":{\"id\":\"1\",\"username\":\"me\"},\"session_id\":\"s\"}}\n\
             {\"event\":\"HISTORY\",\"data\":{\"channelId\":\"11\",\"messages\":\"nope\"}}",
        )
        .unwrap_err();

    assert!(error.to_string().starts_with("fixture line 2:"));
    assert_eq!(bridge.snapshot().status, "logged_out");
}
