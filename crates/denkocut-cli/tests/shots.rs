//! Needs FFmpeg on PATH.
// Test helpers may unwrap and panic: a failing test is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn denkocut() -> Command {
    Command::new(env!("CARGO_BIN_EXE_denkocut"))
}

fn cli(args: &[&str]) -> Value {
    let out = denkocut()
        .arg("--json")
        .args(args)
        .output()
        .expect("run denkocut");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .last()
        .and_then(|l| serde_json::from_str(l).ok())
        .unwrap_or(Value::Null)
}

/// A project whose main video is one 6-second clip: red, then blue at 3 s.
fn red_then_blue(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch folder");
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-f", "lavfi", "-i", "color=red:s=320x180:r=30:d=3"])
        .args(["-f", "lavfi", "-i", "color=blue:s=320x180:r=30:d=3"])
        .args(["-filter_complex", "[0][1]concat=n=2:v=1:a=0"])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(dir.join("clip.mp4"))
        .status()
        .expect("run ffmpeg (these tests need it on PATH)");
    assert!(status.success());
    let p = dir.to_string_lossy().to_string();
    assert_eq!(cli(&["init", &p])["ok"], true);
    dir
}

fn mcp(project: &str, author: &str) -> Value {
    mcp_with(author, json!({ "project": project }))
}

fn mcp_with(author: &str, arguments: Value) -> Value {
    mcp_tool(author, "shots", arguments)
}

fn mcp_tool(author: &str, tool: &str, arguments: Value) -> Value {
    let mut child = denkocut()
        .args(["--as", author, "mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start denkocut mcp");
    let mut stdin = child.stdin.take().expect("stdin");
    for request in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "clientInfo": { "name": "test" } } }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": tool, "arguments": arguments } }),
    ] {
        writeln!(stdin, "{request}").expect("write request");
    }
    drop(stdin);
    let output = child.wait_with_output().expect("wait for denkocut mcp");
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).expect("reply is JSON"))
        .find(|r| r["id"] == 2)
        .expect("the tool's reply")
}

fn images(reply: &Value) -> usize {
    reply["result"]["content"]
        .as_array()
        .expect("content")
        .iter()
        .filter(|c| c["type"] == "image")
        .count()
}

#[test]
fn a_change_of_picture_starts_a_shot_and_every_shot_gets_a_still() {
    let dir = red_then_blue("shots-red-blue");
    let p = dir.to_string_lossy().to_string();
    let found = cli(&["shots", &p]);
    assert_eq!(found["ok"], true, "{found}");
    let shots = found["result"]["shots"].as_array().expect("shots");
    let spans: Vec<(f64, f64)> = shots
        .iter()
        .map(|s| (s["from"].as_f64().unwrap(), s["to"].as_f64().unwrap()))
        .collect();
    assert_eq!(spans.len(), 2, "{found}");
    assert!(
        (spans[0].1 - 3.0).abs() < 0.05,
        "the cut is at 3 s: {spans:?}"
    );
    let stills = found["result"]["stills"].as_array().expect("stills");
    for n in [1, 2] {
        assert!(
            stills.iter().any(|s| s["shot"] == n),
            "shot {n} has a still"
        );
    }
    for s in stills {
        assert!(Path::new(s["path"].as_str().unwrap()).is_file());
    }
    let near = cli(&["shots", &p, "--from", "2", "--to", "4", "--every", "0.5"]);
    assert_eq!(
        near["result"]["stills"].as_array().unwrap().len(),
        4,
        "{near}"
    );
}

#[test]
fn stills_reach_agents_unless_a_person_turns_them_off() {
    let dir = red_then_blue("shots-stills");
    let p = dir.to_string_lossy().to_string();
    assert_eq!(cli(&["shots", &p])["result"]["stills_allowed"], true);
    assert!(
        images(&mcp(&p, "agent:claude")) >= 2,
        "one per shot at least"
    );
    let refused = cli(&[
        "--as",
        "agent:claude",
        "shots",
        &p,
        "--allow-stills",
        "false",
    ]);
    assert_eq!(refused["code"], "conflict", "{refused}");
    let off = cli(&["--as", "human", "shots", &p, "--allow-stills", "false"]);
    assert_eq!(off["result"]["stills_allowed"], false, "{off}");
    assert_eq!(images(&mcp(&p, "agent:claude")), 0);
    cli(&["--as", "human", "shots", &p, "--allow-stills", "true"]);
    assert!(images(&mcp(&p, "agent:claude")) >= 2);
}

#[test]
fn a_sheet_reaches_agents_as_one_picture_of_many_frames() {
    let dir = red_then_blue("sheet");
    let p = dir.to_string_lossy().to_string();
    let reply = mcp_with(
        "agent:claude",
        json!({ "project": p, "from": 0, "to": 2, "every": 0.25, "sheet": true }),
    );
    assert_eq!(images(&reply), 1, "{reply}");
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    let answer: Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        answer["sheet"]["cells"].as_array().unwrap().len(),
        8,
        "{answer}"
    );
}

#[test]
fn graphics_pictures_reach_agents_unless_they_hold_footage_and_stills_are_off() {
    let dir = red_then_blue("graphic-pictures");
    let p = dir.to_string_lossy().to_string();
    cli(&["--as", "human", "shots", &p, "--allow-stills", "false"]);
    let drawing = r#"{"parts":[{"rect":[200,200,600,300],"fill":"accent"}]}"#;
    let placed = cli(&[
        "graphic",
        &p,
        "--at",
        "0.5",
        "--layout",
        "drawing",
        "--drawing",
        drawing,
        "--apply",
    ]);
    assert_eq!(placed["ok"], true, "{placed}");
    let sheet = mcp_tool(
        "agent:claude",
        "graphic-preview",
        json!({ "project": p, "sheet": true }),
    );
    assert_eq!(images(&sheet), 1, "only drawn shapes: {sheet}");

    let still = dir.join("screen.png");
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "color=white:s=320x180",
            "-frames:v",
            "1",
        ])
        .arg(&still)
        .status()
        .expect("run ffmpeg");
    assert!(status.success());
    assert_eq!(cli(&["add", &p, &still.to_string_lossy()])["ok"], true);
    let with_picture = json!({
        "project": p,
        "layout": "drawing",
        "drawing": { "parts": [{ "image": "m2", "rect": [200, 200, 800, 450] }] },
        "still": true,
        "strip": true,
    });
    let strip = |reply: &Value| images(reply);
    assert_eq!(
        strip(&mcp_tool(
            "agent:claude",
            "graphic-preview",
            with_picture.clone()
        )),
        0,
        "the project's own picture waits for stills to be allowed"
    );
    cli(&["--as", "human", "shots", &p, "--allow-stills", "true"]);
    assert_eq!(
        strip(&mcp_tool("agent:claude", "graphic-preview", with_picture)),
        1
    );
}
