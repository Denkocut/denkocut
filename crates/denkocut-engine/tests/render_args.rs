// SPDX-License-Identifier: AGPL-3.0-only
//! A project that uses none of the phase 3 features (J and L cuts, sound
//! crossfades, gaps, inserts, the new transition kinds, versions) renders
//! with exactly the FFmpeg arguments and filter graph it had before them.
//! `tests/fixtures/render-args.txt` was recorded before phase 3 and must not
//! change.
//!
//! No footage is needed for a dry run, so the test also runs without
//! whisper. FFmpeg must be on PATH.
// Test helpers may unwrap and panic: a failing test is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use denkocut_engine::project::Project;
use denkocut_engine::render::{render, CaptionsMode, RenderOptions};
use denkocut_engine::tools::Tools;

const MEDIA: &str = r#"[
  {"id":"m1","path":"talking.mp4","fingerprint":"","kind":"video","info":{"duration":23.04,"has_video":true,"has_audio":true,"width":1920,"height":1080,"fps":30.0,"variable_frame_rate":false,"rotation":0,"video_codec":"h264","audio_codec":"aac","sample_rate":48000,"channels":2,"is_still_image":false,"warnings":[]}},
  {"id":"m2","path":"broll.mp4","fingerprint":"","kind":"video","info":{"duration":4.0,"has_video":true,"has_audio":false,"width":1920,"height":1080,"fps":30.0,"variable_frame_rate":false,"rotation":0,"video_codec":"h264","audio_codec":null,"sample_rate":null,"channels":null,"is_still_image":false,"warnings":[]}},
  {"id":"m3","path":"still.png","fingerprint":"","kind":"image","info":{"duration":0.04,"has_video":true,"has_audio":false,"width":1920,"height":1080,"fps":25.0,"variable_frame_rate":false,"rotation":0,"video_codec":"png","audio_codec":null,"sample_rate":null,"channels":null,"is_still_image":true,"warnings":[]}},
  {"id":"m4","path":"music.mp3","fingerprint":"","kind":"audio","info":{"duration":30.0,"has_video":false,"has_audio":true,"width":null,"height":null,"fps":null,"variable_frame_rate":false,"rotation":0,"video_codec":null,"audio_codec":"mp3","sample_rate":44100,"channels":2,"is_still_image":false,"warnings":[]}}
]"#;

/// The golden flow: pauses, a filler word and a repeated take cut, the
/// B-roll clip left out.
const PLAIN: &[&str] = &[
    r#"{"event":"propose","id":"p1","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"remove_ranges","label":"pause","ranges":[{"media_id":"m1","start":1.91,"end":4.31},{"media_id":"m1","start":10.2,"end":10.9}]}}"#,
    r#"{"event":"propose","id":"p2","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"remove_ranges","label":"filler","ranges":[{"media_id":"m1","start":6.0,"end":6.3}]}}"#,
    r#"{"event":"propose","id":"p3","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"remove_ranges","label":"retake","ranges":[{"media_id":"m1","start":12.0,"end":14.5}]}}"#,
    r#"{"event":"propose","id":"p4","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"set_clip_enabled","media_id":"m2","enabled":false}}"#,
    r#"{"event":"apply","id":"p1","time":"t","author":{"kind":"human","name":"you"}}"#,
    r#"{"event":"apply","id":"p2","time":"t","author":{"kind":"human","name":"you"}}"#,
    r#"{"event":"apply","id":"p3","time":"t","author":{"kind":"human","name":"you"}}"#,
    r#"{"event":"apply","id":"p4","time":"t","author":{"kind":"human","name":"you"}}"#,
];

/// Every older feature at once: cuts, a split, a speed change, a dip, a
/// dissolve with footage to spare, silenced sound, a clip without sound,
/// a still on V2 and music on A2.
const FULL: &[&str] = &[
    r#"{"event":"propose","id":"p1","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"remove_ranges","label":"pause","ranges":[{"media_id":"m1","start":1.91,"end":4.31},{"media_id":"m1","start":10.2,"end":10.9}]}}"#,
    r#"{"event":"propose","id":"p2","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"split","at":{"media_id":"m1","time":8.0}}}"#,
    r#"{"event":"propose","id":"p3","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"set_speed","media_id":"m1","start":16.0,"end":18.0,"speed":0.5}}"#,
    r#"{"event":"propose","id":"p4","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"add_transition","at":{"media_id":"m1","time":4.31},"kind":"dip","duration":0.4}}"#,
    r#"{"event":"propose","id":"p5","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"add_transition","at":{"media_id":"m1","time":10.9},"kind":"dissolve","duration":0.5}}"#,
    r#"{"event":"propose","id":"p6","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"set_side","side":"sound","ranges":[{"media_id":"m1","start":7.0,"end":7.5}],"off":true}}"#,
    r#"{"event":"propose","id":"p7","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"place","track":"v2","new_track":false,"media_id":"m3","at":{"media_id":"m1","time":5.0},"src_in":0.0,"length":2.0,"gain_db":0.0,"leave_out_of_main":false}}"#,
    r#"{"event":"propose","id":"p8","time":"t","author":{"kind":"agent","name":"a"},"reason":"r","operation":{"type":"place","track":"a2","new_track":false,"media_id":"m4","at":{"media_id":"m1","time":0.0},"src_in":0.0,"length":10.0,"gain_db":-18.0,"leave_out_of_main":false}}"#,
    r#"{"event":"apply","id":"p1","time":"t","author":{"kind":"human","name":"you"}}"#,
    r#"{"event":"apply","id":"p2","time":"t","author":{"kind":"human","name":"you"}}"#,
    r#"{"event":"apply","id":"p3","time":"t","author":{"kind":"human","name":"you"}}"#,
    r#"{"event":"apply","id":"p4","time":"t","author":{"kind":"human","name":"you"}}"#,
    r#"{"event":"apply","id":"p5","time":"t","author":{"kind":"human","name":"you"}}"#,
    r#"{"event":"apply","id":"p6","time":"t","author":{"kind":"human","name":"you"}}"#,
    r#"{"event":"apply","id":"p7","time":"t","author":{"kind":"human","name":"you"}}"#,
    r#"{"event":"apply","id":"p8","time":"t","author":{"kind":"human","name":"you"}}"#,
];

const TRANSCRIPT: &str = r#"{"media_id":"m1","language":"en","model":"x","words":[
  {"id":"m1.w0","start":0.2,"end":0.6,"text":"Welcome"},{"id":"m1.w1","start":0.7,"end":1.2,"text":"back."},
  {"id":"m1.w2","start":4.5,"end":5.0,"text":"Today"},{"id":"m1.w3","start":5.1,"end":5.6,"text":"we"},
  {"id":"m1.w4","start":6.4,"end":7.0,"text":"edit"},{"id":"m1.w5","start":8.2,"end":9.0,"text":"video."},
  {"id":"m1.w6","start":11.0,"end":11.8,"text":"Here's"},{"id":"m1.w7","start":15.0,"end":15.6,"text":"how."}]}"#;

fn project(name: &str, history: &[&str]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&root);
    let dir = root.join(".denkocut");
    fs::create_dir_all(dir.join("index")).unwrap();
    // Placed files must exist; the main video's files aren't read by a dry run.
    fs::write(root.join("still.png"), b"x").unwrap();
    fs::write(root.join("music.mp3"), b"x").unwrap();
    let file = format!(
        r#"{{"format_version":2,"name":"golden","engine_version":"0.1.0","created":"","media":{MEDIA},"targets":[{{"name":"16x9","width":1920,"height":1080,"fit":"fit"}},{{"name":"9x16","width":1080,"height":1920,"fit":"fill"}}]}}"#
    );
    fs::write(dir.join("project.json"), file).unwrap();
    fs::write(dir.join("history.jsonl"), history.join("\n") + "\n").unwrap();
    fs::write(dir.join("index").join("transcript-m1.json"), TRANSCRIPT).unwrap();
    root
}

/// The folder is written as `<root>`.
fn dry_run(root: &Path, target: &str, final_quality: bool) -> String {
    let p = Project::open(root).unwrap();
    let opts = RenderOptions {
        target: target.into(),
        final_quality,
        high_quality: false,
        captions: CaptionsMode::Burn,
        output: None,
        output_dir: None,
        dry_run: true,
    };
    let report = render(&Tools::locate(), &p, &opts, &|_| {}).unwrap();
    let text = format!(
        "{}\n{}",
        report.ffmpeg_args.join("\n"),
        report.graph.trim_end()
    );
    text.replace(&p.root.display().to_string(), "<root>")
        .replace('\\', "/")
}

fn all_renders() -> String {
    let mut out = String::new();
    for (name, history) in [("plain", PLAIN), ("full", FULL)] {
        let root = project(&format!("render-args-{name}"), history);
        for (target, final_quality) in [("16x9", false), ("9x16", true)] {
            out.push_str(&format!("=== {name} {target} final={final_quality}\n"));
            out.push_str(&dry_run(&root, target, final_quality));
            out.push('\n');
        }
    }
    out
}

#[test]
fn a_project_without_the_new_features_renders_exactly_as_before() {
    let actual = all_renders();
    for removed in ["-filter_complex_script", "-filter_script"] {
        assert!(
            !actual.lines().any(|l| l == removed),
            "FFmpeg 8 removed {removed}"
        );
    }
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/render-args.txt");
    let expected = fs::read_to_string(&fixture)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    if expected.is_empty() {
        fs::create_dir_all(fixture.parent().unwrap()).unwrap();
        fs::write(&fixture, &actual).unwrap();
        panic!("recorded {}; run again", fixture.display());
    }
    if actual != expected {
        let line = actual
            .lines()
            .zip(expected.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        panic!(
            "the render changed at line {}:\n  now:    {}\n  before: {}",
            line + 1,
            actual.lines().nth(line).unwrap_or(""),
            expected.lines().nth(line).unwrap_or("")
        );
    }
}
