//! The sound is made from FFmpeg noise, so FFmpeg must be on PATH.
// Test helpers may unwrap and panic: a failing test is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use denkocut_engine::commands::{run_json, Ctx};
use denkocut_engine::model::Author;
use serde_json::{json, Value};

fn ok(name: &str, args: Value) -> Value {
    let ctx = Ctx::new(Author::parse("agent:test"), Arc::new(|_: &str| {}));
    run_json(name, args.clone(), &ctx).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

/// A voice at 0-2 s and 4-6 s, and the room alone between them.
fn project(name: &str, voice: f64, room: f64) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let sound = format!("aevalsrc='(random(0)*2-1)*if(between(t,2,4),{room},{voice})':s=48000:d=6");
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30"])
        .args(["-f", "lavfi", "-i", &sound])
        .args(["-t", "6", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .args(["-c:a", "pcm_s16le"])
        .arg(dir.join("talk.mov"))
        .status()
        .expect("run ffmpeg (these tests need it on PATH)");
    assert!(status.success());
    ok("init", json!({ "folder": dir }));
    let word = |i: usize, start: f64, end: f64, text: &str| json!({ "id": format!("m1.w{i}"), "start": start, "end": end, "text": text });
    let index = dir.join(".denkocut").join("index");
    fs::create_dir_all(&index).unwrap();
    let transcript = json!({
        "media_id": "m1",
        "language": "en",
        "model": "test",
        "words": [
            word(0, 0.1, 1.0, "This"),
            word(1, 1.0, 2.0, "works"),
            word(2, 4.0, 5.0, "really"),
            word(3, 5.0, 5.9, "well."),
        ],
    });
    fs::write(index.join("transcript-m1.json"), transcript.to_string()).unwrap();
    dir
}

fn pause_cuts(dir: &Path) -> Vec<(f64, f64)> {
    ok("clean", json!({ "project": dir }));
    ok("proposals", json!({ "project": dir, "all": true }))["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["operation"]["label"] == "pause")
        .flat_map(|p| p["operation"]["ranges"].as_array().unwrap().clone())
        .map(|r| (r["start"].as_f64().unwrap(), r["end"].as_f64().unwrap()))
        .collect()
}

fn assert_cuts_the_middle(cuts: &[(f64, f64)]) {
    let [(start, end)] = cuts else {
        panic!("one pause, not {cuts:?}");
    };
    assert!((start - 2.15).abs() < 0.06, "{cuts:?}");
    assert!((end - 3.85).abs() < 0.06, "{cuts:?}");
}

#[test]
fn a_pause_is_found_over_a_loud_room() {
    assert_cuts_the_middle(&pause_cuts(&project("pauses-loud-room", 0.9, 0.05)));
}

#[test]
fn a_pause_is_found_in_a_quiet_recording() {
    assert_cuts_the_middle(&pause_cuts(&project("pauses-quiet", 0.03, 0.0002)));
}

#[test]
fn quieter_speech_is_not_a_pause() {
    assert_eq!(pause_cuts(&project("pauses-soft-voice", 0.9, 0.2)), []);
}

#[test]
fn pauses_measured_by_an_older_version_are_measured_again() {
    let dir = project("pauses-older", 0.9, 0.05);
    let old = dir.join(".denkocut").join("index").join("pauses-m1.json");
    fs::write(old, "[]").unwrap();
    assert_cuts_the_middle(&pause_cuts(&dir));
}
