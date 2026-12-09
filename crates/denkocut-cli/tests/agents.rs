// SPDX-License-Identifier: AGPL-3.0-only
//! The projects are empty (`init --new`), so these tests need no FFmpeg.
// Test helpers may unwrap and panic: a failing test is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

const SENTENCE: &str = "Claude, B-roll works on B-roll only. This change is a captions change. Ask a captions agent, or change its area.";

fn denkocut() -> Command {
    Command::new(env!("CARGO_BIN_EXE_denkocut"))
}

fn cli(args: &[&str]) -> (i32, Value) {
    let out = denkocut()
        .arg("--json")
        .args(args)
        .output()
        .expect("run denkocut");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let json = stdout
        .lines()
        .last()
        .and_then(|l| serde_json::from_str(l).ok())
        .unwrap_or(Value::Null);
    (out.status.code().unwrap_or(-1), json)
}

fn ok(args: &[&str]) -> Value {
    let (code, json) = cli(args);
    assert_eq!(json["ok"], true, "denkocut {args:?}: {json}");
    assert_eq!(code, 0);
    json["result"].clone()
}

/// An empty project with a B-roll agent, "Claude, B-roll", and a
/// captions agent, "Captioner".
fn project(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch folder");
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p, "--new"]);
    ok(&[
        "agent",
        &p,
        "--action",
        "add",
        "--name",
        "Claude, B-roll",
        "--runtime",
        "claude-terminal",
        "--area",
        "broll",
    ]);
    ok(&[
        "agent",
        &p,
        "--action",
        "add",
        "--name",
        "Captioner",
        "--runtime",
        "anthropic",
        "--area",
        "captions",
    ]);
    dir
}

fn listed<'a>(list: &'a Value, slug: &str) -> &'a Value {
    list["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .find(|a| a["slug"] == slug)
        .expect("the agent is listed")
}

#[test]
fn the_command_line_refuses_a_change_outside_the_agents_area() {
    let dir = project("agents-cli-area");
    let p = dir.to_string_lossy();
    let captions_off = ["captions", &p, "--enabled", "false", "--reason", "quiet"];

    let mut args = captions_off.to_vec();
    args.extend(["--as", "agent:claude-b-roll"]);
    let (code, json) = cli(&args);
    assert_eq!(code, 1);
    assert_eq!(
        json,
        json!({ "ok": false, "error": SENTENCE, "code": "conflict" })
    );

    ok(&[
        "graphics-style",
        &p,
        "--style",
        "punchy",
        "--reason",
        "loud",
        "--as",
        "agent:claude-b-roll",
    ]);
    for author in ["agent:captioner", "agent:claude-code", "human"] {
        let mut args = captions_off.to_vec();
        args.extend(["--as", author]);
        ok(&args);
    }
}

#[test]
fn an_agent_that_calls_the_command_line_shows_as_connected() {
    let dir = project("agents-cli-seen");
    let p = dir.to_string_lossy();
    let before = ok(&["agent", &p]);
    assert_eq!(listed(&before, "claude-b-roll")["connected"], false);

    ok(&["status", &p, "--as", "agent:claude-b-roll"]);
    let after = ok(&["agent", &p]);
    let agent = listed(&after, "claude-b-roll");
    assert_eq!(agent["connected"], true);
    let seen = agent["last_seen"].as_str().expect("an ISO time");
    assert!(seen.ends_with('Z') && seen.contains('T'), "{seen}");
    assert_eq!(listed(&after, "captioner")["connected"], false);

    ok(&["status", &p, "--as", "agent:claude-code"]);
    let seen: Value = serde_json::from_slice(
        &std::fs::read(dir.join(".denkocut").join("agents-seen.json")).expect("seen file"),
    )
    .expect("JSON");
    let slugs: Vec<&String> = seen["agents"].as_object().expect("agents").keys().collect();
    assert_eq!(slugs, ["claude-b-roll"]);
}

fn mcp(extra: &[&str], requests: &[Value]) -> Vec<Value> {
    let mut child = denkocut()
        .arg("mcp")
        .args(extra)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start denkocut mcp");
    let mut stdin = child.stdin.take().expect("stdin");
    for request in requests {
        writeln!(stdin, "{request}").expect("write request");
    }
    drop(stdin);
    let output = child.wait_with_output().expect("wait for denkocut mcp");
    assert!(output.status.success());
    String::from_utf8(output.stdout)
        .expect("utf-8 stdout")
        .lines()
        .map(|l| serde_json::from_str(l).expect("reply is JSON"))
        .collect()
}

fn initialize(client: &str) -> Value {
    json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "clientInfo": { "name": client } },
    })
}

fn call(id: u64, name: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0", "id": id, "method": "tools/call",
        "params": { "name": name, "arguments": arguments },
    })
}

#[test]
fn mcp_refuses_the_same_way_and_records_the_agent_and_its_client() {
    let dir = project("agents-mcp");
    let p = dir.to_string_lossy();
    let captions_off = json!({ "project": p, "enabled": false, "reason": "quiet" });

    let replies = mcp(
        &["--as", "agent:claude-b-roll"],
        &[
            initialize("claude-code"),
            call(2, "captions", captions_off.clone()),
        ],
    );
    let result = &replies[1]["result"];
    assert_eq!(result["isError"], true);
    assert_eq!(result["structuredContent"]["code"], "conflict");
    assert_eq!(result["structuredContent"]["error"], SENTENCE);
    let agent = listed(&ok(&["agent", &p]), "claude-b-roll").clone();
    assert_eq!(agent["connected"], true);
    assert_eq!(agent["client"], "claude-code");

    let replies = mcp(
        &[],
        &[initialize("Captioner"), call(2, "captions", captions_off)],
    );
    assert_eq!(replies[1]["result"]["isError"], false, "{}", replies[1]);
    assert_eq!(listed(&ok(&["agent", &p]), "captioner")["connected"], true);
}

fn status_of(reply: &Value) -> String {
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .expect("text");
    let result: Value = serde_json::from_str(text).expect("result is JSON");
    result["proposal"]["status"]
        .as_str()
        .expect("status")
        .to_string()
}

#[test]
fn auto_apply_applies_an_agents_changes_as_it_makes_them() {
    let dir = project("agents-auto-apply");
    let p = dir.to_string_lossy();
    let captions = |on: bool| json!({ "project": p, "enabled": on, "reason": "test" });

    let replies = mcp(
        &["--as", "agent:captioner", "--auto-apply", "all"],
        &[
            initialize("claude-code"),
            call(2, "captions", captions(false)),
        ],
    );
    assert_eq!(status_of(&replies[1]), "applied", "{}", replies[1]);

    let replies = mcp(
        &["--as", "agent:captioner", "--auto-apply", "small"],
        &[
            initialize("claude-code"),
            call(2, "captions", captions(true)),
        ],
    );
    assert_eq!(status_of(&replies[1]), "proposed", "{}", replies[1]);

    let result = ok(&[
        "--as",
        "agent:captioner",
        "--auto-apply",
        "all",
        "captions",
        &p,
        "--enabled",
        "true",
        "--reason",
        "test",
    ]);
    assert_eq!(result["proposal"]["status"], "applied");
}

#[test]
fn activity_follows_the_history_from_a_revision() {
    let dir = project("agents-activity");
    let p = dir.to_string_lossy();
    ok(&[
        "captions",
        &p,
        "--enabled",
        "false",
        "--reason",
        "quiet",
        "--as",
        "agent:captioner",
    ]);
    ok(&["apply", &p, "p1", "--as", "human"]);
    let all = ok(&["activity", &p]);
    assert_eq!(all["revision"], 2);
    assert_eq!(all["events"][0]["author"], "agent:captioner");
    assert_eq!(all["events"][0]["area"], "captions");
    assert_eq!(all["events"][1]["kind"], "applied");
    let later = ok(&["activity", &p, "--since", "1"]);
    assert_eq!(later["events"].as_array().map(Vec::len), Some(1));
}

#[test]
fn conversations_are_saved_on_the_command_line_and_over_mcp_without_keys() {
    let dir = project("agents-conversations");
    let p = dir.to_string_lossy();
    let made = ok(&[
        "conversation",
        &p,
        "--agent",
        "captioner",
        "--action",
        "append",
        "--entries",
        r#"[{"kind":"user","text":"Captions off","at":1}]"#,
        "--title",
        "Captions off",
    ]);
    assert_eq!(made["id"], "c1");

    // Over MCP the entries are the array itself.
    let entry = json!({ "kind": "assistant", "text": "Done.", "at": 2 });
    let args = json!({ "project": p, "agent": "captioner", "action": "append", "id": "c1", "entries": [entry] });
    let replies = mcp(&[], &[initialize("test"), call(2, "conversation", args)]);
    assert_eq!(replies[1]["result"]["isError"], false, "{}", replies[1]);

    let read = ok(&[
        "conversation",
        &p,
        "--agent",
        "captioner",
        "--action",
        "read",
        "--id",
        "c1",
    ]);
    assert_eq!(read["entries"].as_array().map(Vec::len), Some(2));
    assert_eq!(read["entries"][1], entry);

    let (code, refused) = cli(&[
        "conversation",
        &p,
        "--agent",
        "captioner",
        "--action",
        "append",
        "--id",
        "c1",
        "--entries",
        r#"[{"kind":"step","detail":{"headers":{"x-api-key":"sk-test"}}}]"#,
    ]);
    assert_eq!((code, refused["code"].as_str()), (1, Some("invalid_input")));
    let (code, refused) = cli(&["conversation", &p, "--agent", "../captioner"]);
    assert_eq!((code, refused["code"].as_str()), (1, Some("invalid_input")));
    let saved = std::fs::read_to_string(dir.join(".denkocut/conversations/captioner/c1.jsonl"))
        .expect("saved conversation");
    assert_eq!(saved.lines().count(), 2);
    assert!(!saved.contains("sk-test"));
}
