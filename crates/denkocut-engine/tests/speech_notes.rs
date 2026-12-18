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

fn as_author(author: &str, name: &str, args: Value) -> Value {
    let ctx = Ctx::new(Author::parse(author), Arc::new(|_: &str| {}));
    run_json(name, args.clone(), &ctx).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

fn ok(name: &str, args: Value) -> Value {
    as_author("agent:test", name, args)
}

/// Ten seconds of one take, sounding only where its words are.
fn project(name: &str, words: &[(f64, f64, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let spoken: String = words
        .iter()
        .map(|(a, b, _)| format!("between(t,{a},{b})+"))
        .collect();
    let sound = format!("aevalsrc='(random(0)*2-1)*if({spoken}0,0.8,0.01)':s=48000:d=10");
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30"])
        .args(["-f", "lavfi", "-i", &sound])
        .args(["-t", "10", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .args(["-c:a", "pcm_s16le"])
        .arg(dir.join("talk.mov"))
        .status()
        .expect("run ffmpeg (these tests need it on PATH)");
    assert!(status.success());
    ok("init", json!({ "folder": dir }));
    let index = dir.join(".denkocut").join("index");
    fs::create_dir_all(&index).unwrap();
    let words: Vec<Value> = words
        .iter()
        .enumerate()
        .map(|(i, (a, b, text))| json!({ "id": format!("m1.w{i}"), "start": a, "end": b, "text": text }))
        .collect();
    let transcript = json!({ "media_id": "m1", "language": "en", "model": "test", "words": words });
    fs::write(index.join("transcript-m1.json"), transcript.to_string()).unwrap();
    ok("clean", json!({ "project": dir }));
    dir
}

fn speech_notes(dir: &Path) -> Option<String> {
    let plan = ok("render", json!({ "project": dir, "dry_run": true }));
    let checks = plan["checks"].as_array().unwrap();
    let check = checks.iter().find(|c| c["name"] == "speech_notes")?;
    assert_eq!(check["severity"], "warning");
    Some(check["detail"].as_str().unwrap().to_string())
}

const STARE: [(f64, f64, &str); 4] = [
    (0.1, 1.0, "Watch"),
    (1.0, 2.0, "this."),
    (6.0, 8.0, "There"),
    (8.0, 9.9, "it is."),
];

#[test]
fn a_long_silence_left_in_is_noted_with_how_to_take_it_out() {
    let dir = project("notes-silence", &STARE);
    let detail = speech_notes(&dir).unwrap();
    assert_eq!(detail, "4.0 s of silence at 0:02.02 (cut 2.17 to 5.83).");
    ok(
        "delete",
        json!({ "project": dir, "from": 2.17, "to": 5.83, "apply": true }),
    );
    assert_eq!(speech_notes(&dir), None);
}

#[test]
fn a_silence_marked_as_a_hold_is_wanted() {
    let dir = project("notes-hold", &STARE);
    ok(
        "marker",
        json!({ "project": dir, "action": "add", "word": "m1.w2", "label": "Hold: the reveal", "apply": true }),
    );
    assert_eq!(speech_notes(&dir), None);
}

#[test]
fn a_silence_a_person_chose_to_keep_is_wanted() {
    let dir = project("notes-kept", &STARE);
    let reject = json!({ "project": dir, "ids": ["p1"] });
    as_author("agent:test", "reject", reject.clone());
    assert!(
        speech_notes(&dir).is_some(),
        "an agent's no isn't a person's"
    );

    let dir = project("notes-kept-by-a-person", &STARE);
    as_author("human", "reject", json!({ "project": dir, "ids": ["p1"] }));
    assert_eq!(speech_notes(&dir), None);
}

#[test]
fn a_repeat_turned_down_before_is_not_noted_again() {
    let twice = [
        (0.1, 1.0, "Today we"),
        (1.0, 2.0, "are"),
        (2.0, 3.0, "going"),
        (3.0, 4.0, "to"),
        (4.0, 5.0, "Today we"),
        (5.0, 6.0, "are"),
        (6.0, 7.0, "going"),
        (7.0, 9.9, "home."),
    ];
    let dir = project("notes-meant", &twice);
    assert!(speech_notes(&dir)
        .unwrap()
        .contains("is said twice at 0:00"));
    ok("reject", json!({ "project": dir, "ids": ["p1"] }));
    assert_eq!(speech_notes(&dir), None);
}

#[test]
fn a_silence_with_a_picture_over_it_is_wanted() {
    let dir = project("notes-covered", &STARE);
    let still = dir.join("slide.png");
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-f", "lavfi", "-i", "color=c=blue:size=320x180"])
        .args(["-frames:v", "1"])
        .arg(&still)
        .status()
        .unwrap();
    assert!(status.success());
    ok("add", json!({ "project": dir, "paths": [still] }));
    ok(
        "place",
        json!({ "project": dir, "media": "m2", "track": "v2", "at": 2.0, "length": 4.0, "apply": true }),
    );
    assert_eq!(speech_notes(&dir), None);
}

#[test]
fn words_said_twice_are_noted() {
    let dir = project(
        "notes-repeats",
        &[
            (0.1, 0.5, "for"),
            (0.5, 1.0, "you"),
            (1.0, 1.5, "so"),
            (1.7, 2.0, "so"),
            (2.0, 2.5, "this"),
            (2.5, 3.0, "sounds"),
            (3.0, 3.5, "very"),
            (3.5, 4.0, "very"),
            (4.0, 4.5, "good."),
            (4.5, 5.0, "We"),
            (5.0, 5.5, "have"),
            (5.5, 6.0, "we"),
            (6.0, 6.5, "have"),
            (6.5, 9.9, "time."),
        ],
    );
    let detail = speech_notes(&dir).unwrap();
    assert_eq!(
        detail,
        "\"so\" is said twice at 0:01.00 (cut 1.00 to 1.70). \"We have\" is said twice at 0:04.50 (cut 4.50 to 5.50)."
    );
}

#[test]
fn a_video_where_no_one_speaks_gets_no_speech_notes() {
    assert_eq!(speech_notes(&project("notes-no-words", &[])), None);
}
