// SPDX-License-Identifier: AGPL-3.0-only
//! Media is generated with FFmpeg test sources, so FFmpeg must be on PATH.
// Test helpers may unwrap and panic: a failing test is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use denkocut_engine::commands::{run_json, Ctx};
use denkocut_engine::model::Author;
use denkocut_engine::project::Project;
use denkocut_engine::render::{render, CaptionsMode, RenderOptions};
use denkocut_engine::tools::Tools;
use serde_json::{json, Value};

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("picture-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn ffmpeg(args: &[&str]) {
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(args)
        .status()
        .expect("run ffmpeg (these tests need it on PATH)");
    assert!(status.success(), "ffmpeg {args:?}");
}

fn clip(path: &Path, source: &str, seconds: f64) {
    let t = seconds.to_string();
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        &format!(
            "{source}{}size=320x180:rate=30",
            if source.contains('=') { ":" } else { "=" }
        ),
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=300",
        "-t",
        &t,
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        &path.to_string_lossy(),
    ]);
}

fn ctx() -> Ctx {
    Ctx::new(Author::parse("agent:test"), Arc::new(|_: &str| {}))
}

fn ok(name: &str, args: Value) -> Value {
    run_json(name, args.clone(), &ctx()).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

fn fails(name: &str, args: Value) -> String {
    match run_json(name, args.clone(), &ctx()) {
        Ok(v) => panic!("{name} {args} should fail: {v}"),
        Err(e) => e.code().as_str().to_string(),
    }
}

fn project(name: &str, sources: &[(&str, &str, f64)]) -> String {
    let dir = scratch(name);
    for (file, source, seconds) in sources {
        clip(&dir.join(file), source, *seconds);
    }
    let p = dir.to_string_lossy().to_string();
    ok("init", json!({ "folder": p }));
    p
}

fn timeline(p: &str) -> Value {
    ok("timeline", json!({ "project": p }))
}

fn close(a: &Value, b: f64) -> bool {
    a.as_f64().is_some_and(|x| (x - b).abs() < 0.002)
}

#[test]
fn transform_gain_speed_and_freeze_answer_with_their_contract() {
    let p = project("contract", &[("a.mov", "testsrc", 6.0)]);

    let r = ok(
        "transform",
        json!({ "project": p, "at": 1.0, "x": 50.0, "scale": 120.0, "apply": true }),
    );
    assert_eq!(r["proposal"]["operation"]["type"], "set_transform");
    assert_eq!(
        r["proposal"]["operation"]["values"],
        json!({ "x": 50.0, "scale": 120.0 })
    );
    ok(
        "transform",
        json!({ "project": p, "at": 1.0, "rotation": -15.0, "apply": true }),
    );
    let seg = &timeline(&p)["segments"][0];
    assert_eq!(seg["kind"], "piece");
    assert_eq!(
        seg["transform"],
        json!({ "x": 50.0, "y": 0.0, "scale": 120.0, "rotation": -15.0, "opacity": 100.0,
                "crop": { "left": 0.0, "right": 0.0, "top": 0.0, "bottom": 0.0 }, "blend": "normal" })
    );

    ok(
        "transform",
        json!({ "project": p, "at": 1.0, "key": 1.0, "opacity": 0.0, "apply": true }),
    );
    ok(
        "transform",
        json!({ "project": p, "at": 1.0, "key": 3.0, "opacity": 100.0, "apply": true }),
    );
    let keys = timeline(&p)["segments"][0]["keyframes"].clone();
    assert_eq!(keys.as_array().map(Vec::len), Some(2), "{keys}");
    assert!(
        close(&keys[0]["at"], 1.0) && close(&keys[1]["at"], 3.0),
        "{keys}"
    );
    assert_eq!(keys[0]["values"], json!({ "opacity": 0.0 }));
    ok(
        "transform",
        json!({ "project": p, "at": 1.0, "remove_key": 1.0, "apply": true }),
    );
    assert_eq!(
        timeline(&p)["segments"][0]["keyframes"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    let r = ok(
        "transform",
        json!({ "project": p, "at": 1.0, "key": 2.0, "dry_run": true }),
    );
    assert_eq!(r["dry_run"], true);
    assert_eq!(r["operation"]["values"]["x"], 50.0);

    assert_eq!(
        fails(
            "transform",
            json!({ "project": p, "at": 1.0, "remove_key": 2.5 })
        ),
        "not_found"
    );
    assert_eq!(
        fails(
            "transform",
            json!({ "project": p, "at": 1.0, "blend": "multiply" })
        ),
        "invalid_input"
    );
    assert_eq!(
        fails(
            "transform",
            json!({ "project": p, "at": 1.0, "crop_left": 50.0, "crop_right": 50.0 })
        ),
        "invalid_input"
    );
    assert_eq!(
        fails(
            "transform",
            json!({ "project": p, "at": 1.0, "key": 1.0, "crop_top": 5.0 })
        ),
        "invalid_input"
    );
    assert_eq!(
        fails(
            "transform",
            json!({ "project": p, "at": 1.0, "scale": 500.0 })
        ),
        "invalid_input"
    );
    assert_eq!(
        fails("transform", json!({ "project": p, "at": 1.0 })),
        "invalid_input"
    );
    assert_eq!(
        fails("transform", json!({ "project": p, "at": 99.0, "x": 1.0 })),
        "not_found"
    );

    ok(
        "gain",
        json!({ "project": p, "at": 1.0, "db": 6.0, "apply": true }),
    );
    assert_eq!(timeline(&p)["segments"][0]["gain_db"], 6.0);
    assert_eq!(
        fails("gain", json!({ "project": p, "at": 1.0, "db": 20.0 })),
        "invalid_input"
    );

    let before = ok("proposals", json!({ "project": p, "all": true }))["proposals"].clone();
    let dry = ok(
        "freeze",
        json!({ "project": p, "at": 2.0, "seconds": 1.5, "dry_run": true }),
    );
    assert_eq!(dry["dry_run"], true);
    assert!(
        close(&dry["before_seconds"], 6.0) && close(&dry["after_seconds"], 7.5),
        "{dry}"
    );
    assert_eq!(
        ok("proposals", json!({ "project": p, "all": true }))["proposals"],
        before
    );
    let r = ok(
        "freeze",
        json!({ "project": p, "at": 2.0, "seconds": 1.5, "apply": true }),
    );
    let id = r["proposal"]["id"].as_str().unwrap().to_string();
    let segs = timeline(&p)["segments"].clone();
    let freeze = segs
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == "freeze")
        .unwrap()
        .clone();
    assert!(
        close(&freeze["seconds"], 1.5) && close(&freeze["out_start"], 2.0),
        "{freeze}"
    );
    assert_eq!(freeze["freeze_id"], id.as_str());
    assert!(close(&timeline(&p)["duration"], 7.5));
    ok(
        "freeze",
        json!({ "project": p, "at": 2.5, "seconds": 3.0, "apply": true }),
    );
    assert!(close(&timeline(&p)["duration"], 9.0));

    let r = ok(
        "speed",
        json!({ "project": p, "at": 6.0, "percent": 50.0, "reverse": true, "apply": true }),
    );
    assert!(
        close(&r["before_seconds"], 4.0) && close(&r["after_seconds"], 8.0),
        "{r}"
    );
    let last = timeline(&p)["segments"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        (last["reverse"].clone(), last["speed"].clone()),
        (json!(true), json!(0.5))
    );
    assert_eq!(last["ramp"], Value::Null);
    assert_eq!(last["keep_pitch"], true);
    assert_eq!(
        fails("freeze", json!({ "project": p, "at": 6.0 })),
        "invalid_input"
    );
    ok(
        "speed",
        json!({ "project": p, "at": 6.0, "ramp_to": 200.0, "reverse": false, "apply": true }),
    );
    let last = timeline(&p)["segments"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["ramp"], json!({ "from": 0.5, "to": 2.0 }));
    assert_eq!(
        fails("speed", json!({ "project": p, "at": 1.0, "percent": 5.0 })),
        "invalid_input"
    );

    ok(
        "transform",
        json!({ "project": p, "at": 1.0, "reset": true, "key": 1.0, "apply": true }),
    );
    let first = &timeline(&p)["segments"][0];
    assert_eq!(first["transform"]["x"], 0.0);
    assert_eq!(first["keyframes"], json!([]));

    ok(
        "track",
        json!({ "project": p, "action": "set", "id": "v1", "locked": true, "apply": true }),
    );
    assert_eq!(
        fails("transform", json!({ "project": p, "at": 1.0, "x": 5.0 })),
        "locked"
    );
}

#[test]
fn the_edit_replays_from_the_history_and_round_trips_through_edit_json() {
    let p = project("replay", &[("a.mov", "testsrc", 4.0)]);
    ok(
        "transform",
        json!({ "project": p, "at": 1.0, "y": -20.0, "crop_top": 10.0, "apply": true }),
    );
    ok(
        "transform",
        json!({ "project": p, "at": 1.0, "key": 0.5, "scale": 150.0, "apply": true }),
    );
    ok(
        "speed",
        json!({ "project": p, "at": 1.0, "smooth": true, "keep_pitch": false, "apply": true }),
    );
    ok("freeze", json!({ "project": p, "at": 2.0, "apply": true }));
    let project = Project::open(Path::new(&p)).unwrap();
    let edit = project.edit().unwrap();
    let cached = fs::read_to_string(project.dir.join("edit.json")).unwrap();
    let parsed: denkocut_engine::model::Edit = serde_json::from_str(&cached).unwrap();
    assert_eq!(
        serde_json::to_value(&parsed).unwrap(),
        serde_json::to_value(&edit).unwrap()
    );
    assert_eq!(edit.attrs.len(), 1);
    assert_eq!(edit.keyframes.len(), 1);
    assert_eq!(edit.freezes.len(), 1);
    assert_eq!(project.file.format_version, 2);
    assert_eq!(timeline(&p), timeline(&p));
}

fn plan(p: &str) -> String {
    let project = Project::open(Path::new(p)).unwrap();
    let opts = RenderOptions {
        target: "16x9".into(),
        final_quality: false,
        high_quality: false,
        captions: CaptionsMode::None,
        output: None,
        output_dir: None,
        dry_run: true,
    };
    let report = render(&Tools::locate(), &project, &opts, &|_| {}).unwrap();
    format!("{}\n{}", report.ffmpeg_args.join("\n"), report.graph)
}

#[test]
fn settings_put_back_to_their_defaults_render_exactly_as_before() {
    let p = project(
        "defaults",
        &[("a.mov", "testsrc", 4.0), ("b.mov", "testsrc2", 3.0)],
    );
    ok(
        "cut",
        json!({ "project": p, "media": "m1", "from": 1.0, "to": 1.5, "apply": true }),
    );
    let before = plan(&p);
    ok(
        "transform",
        json!({ "project": p, "at": 0.5, "x": 30.0, "opacity": 50.0, "apply": true }),
    );
    ok(
        "gain",
        json!({ "project": p, "at": 4.0, "db": -3.0, "apply": true }),
    );
    ok(
        "speed",
        json!({ "project": p, "at": 4.0, "reverse": true, "keep_pitch": false, "apply": true }),
    );
    assert_ne!(plan(&p), before);
    ok(
        "transform",
        json!({ "project": p, "at": 0.5, "reset": true, "apply": true }),
    );
    ok(
        "gain",
        json!({ "project": p, "at": 4.0, "db": 0.0, "apply": true }),
    );
    ok(
        "speed",
        json!({ "project": p, "at": 4.0, "reverse": false, "keep_pitch": true, "apply": true }),
    );
    assert_eq!(plan(&p), before);
}

fn probe_duration(file: &str) -> f64 {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
            file,
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

/// One frame at `t` of a file, as 64x36 grey pixels.
fn grey_frame(file: &str, t: f64) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            &format!("{t:.3}"),
            "-i",
            file,
        ])
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=64:36",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output()
        .unwrap();
    assert_eq!(out.stdout.len(), 64 * 36 * 3, "a frame of {file} at {t}");
    // Through RGB, so a source and an export with different colour
    // matrices (BT.601 and BT.709) compare as pictures.
    out.stdout
        .chunks(3)
        .map(|c| ((u16::from(c[0]) + u16::from(c[1]) + u16::from(c[2])) / 3) as u8)
        .collect()
}

/// One pixel of a frame at `t`, as RGB, sampled at a fraction of the width
/// and height.
fn pixel(file: &str, t: f64, (fx, fy): (f64, f64)) -> [u8; 3] {
    let out = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            &format!("{t:.3}"),
            "-i",
            file,
        ])
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=100:100:flags=neighbor",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output()
        .unwrap();
    let (x, y) = ((fx * 100.0) as usize, (fy * 100.0) as usize);
    let i = (y * 100 + x) * 3;
    [out.stdout[i], out.stdout[i + 1], out.stdout[i + 2]]
}

fn difference(a: &[u8], b: &[u8]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (*x as f64 - *y as f64).abs())
        .sum::<f64>()
        / a.len() as f64
}

fn render_preview(p: &str) -> String {
    let r = ok("render", json!({ "project": p, "captions": "none" }));
    r["output"].as_str().unwrap().to_string()
}

#[test]
fn speed_and_freeze_renders_last_as_long_as_planned() {
    let p = project("lengths", &[("a.mov", "testsrc", 4.0)]);
    ok(
        "speed",
        json!({ "project": p, "at": 1.0, "percent": 50.0, "apply": true }),
    );
    ok(
        "freeze",
        json!({ "project": p, "at": 2.0, "seconds": 1.0, "apply": true }),
    );
    let planned = timeline(&p)["duration"].as_f64().unwrap();
    assert!((planned - 9.0).abs() < 0.001, "{planned}");
    let out = render_preview(&p);
    // FFmpeg writes the video at 25 fps (see the report), so within a frame of that.
    let measured = probe_duration(&out);
    assert!(
        (measured - planned).abs() <= 0.041,
        "{measured} vs {planned}"
    );
}

#[test]
fn a_reversed_clip_starts_on_the_last_frame_of_its_footage() {
    let p = project("reverse", &[("a.mov", "testsrc", 3.0)]);
    ok(
        "speed",
        json!({ "project": p, "at": 1.0, "reverse": true, "apply": true }),
    );
    let out = render_preview(&p);
    let source = Path::new(&p).join("a.mov").to_string_lossy().to_string();
    let first = grey_frame(&out, 0.0);
    let last_of_source = grey_frame(&source, 2.95);
    let first_of_source = grey_frame(&source, 0.0);
    let to_last = difference(&first, &last_of_source);
    let to_first = difference(&first, &first_of_source);
    assert!(
        to_last < 6.0 && to_last < to_first / 2.0,
        "{to_last} vs {to_first}"
    );
}

#[test]
fn a_picture_moved_half_a_frame_right_leaves_black_on_the_left() {
    let p = project("moved", &[("white.mov", "color=c=white", 2.0)]);
    ok(
        "transform",
        json!({ "project": p, "at": 0.5, "x": 50.0, "apply": true }),
    );
    let out = render_preview(&p);
    let left = pixel(&out, 1.0, (0.25, 0.5));
    let right = pixel(&out, 1.0, (0.75, 0.5));
    assert!(left.iter().all(|c| *c < 40), "left {left:?}");
    assert!(right.iter().all(|c| *c > 200), "right {right:?}");
}

#[test]
fn a_placed_picture_in_screen_mode_lightens_what_is_under_it() {
    let p = project("screen", &[("blue.mov", "color=c=blue", 3.0)]);
    let red = Path::new(&p).join("red.png");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=red:size=320x180",
        "-frames:v",
        "1",
        "-update",
        "1",
        &red.to_string_lossy(),
    ]);
    ok(
        "add",
        json!({ "project": p, "paths": [red.to_string_lossy()] }),
    );
    let placed = ok(
        "place",
        json!({ "project": p, "media": "m2", "at": 0.5, "length": 2.0, "apply": true }),
    );
    let id = placed["proposal"]["id"].as_str().unwrap().to_string();
    // Screen: red over blue gives magenta; the right half, uncovered, stays blue.
    ok(
        "transform",
        json!({ "project": p, "item": id, "blend": "screen", "x": -25.0, "scale": 50.0, "apply": true }),
    );
    let out = render_preview(&p);
    let [r, g, b] = pixel(&out, 1.5, (0.25, 0.5));
    assert!(r > 200 && g < 60 && b > 200, "covered {:?}", [r, g, b]);
    let [r, _, b] = pixel(&out, 1.5, (0.75, 0.5));
    assert!(r < 60 && b > 200, "uncovered {:?}", [r, b]);
    let [r, _, b] = pixel(&out, 0.2, (0.25, 0.5));
    assert!(r < 60 && b > 200, "before {:?}", [r, b]);
}

#[test]
fn a_freeze_before_a_short_piece_keeps_its_length_when_the_sound_crossfades() {
    // The freeze's silence reads footage past the end of the short piece
    // after it.
    let p = project("freeze-crossfade", &[("a.mov", "testsrc", 5.0)]);
    ok(
        "freeze",
        json!({ "project": p, "at": 2.0, "seconds": 1.0, "apply": true }),
    );
    ok(
        "cut",
        json!({ "project": p, "media": "m1", "from": 2.6, "to": 4.0, "apply": true }),
    );
    let planned = timeline(&p)["duration"].as_f64().unwrap();
    assert!((planned - 4.6).abs() < 0.001, "{planned}");
    let out = render_preview(&p);
    let measured = probe_duration(&out);
    assert!(
        (measured - planned).abs() <= 0.041,
        "{measured} vs {planned}"
    );
}

#[test]
fn footage_from_earlier_in_the_file_keeps_its_length_when_the_sound_crossfades() {
    // The spliced-in second comes from earlier in the file than the piece
    // before it, so its sound finishes first. FFmpeg's acrossfade then ended
    // the whole sound there, and the render came out short.
    let p = project("crossfade-order", &[("a.mov", "testsrc", 5.0)]);
    ok(
        "cut",
        json!({ "project": p, "media": "m1", "from": 1.0, "to": 2.0, "apply": true }),
    );
    ok(
        "insert",
        json!({ "project": p, "at": 3.5, "with_media": "m1", "with_from": 1.0, "with_to": 2.0, "apply": true }),
    );
    let planned = timeline(&p)["duration"].as_f64().unwrap();
    assert!((planned - 5.0).abs() < 0.001, "{planned}");
    let out = render_preview(&p);
    let measured = probe_duration(&out);
    assert!(
        (measured - planned).abs() <= 0.041,
        "{measured} vs {planned}"
    );
}

#[test]
fn a_freeze_frames_edges_are_splits_everywhere_and_its_sound_fades_there() {
    let p = project("freeze-edges", &[("a.mov", "testsrc", 4.0)]);
    ok(
        "freeze",
        json!({ "project": p, "at": 2.0, "seconds": 1.0, "apply": true }),
    );
    let cuts = timeline(&p)["cuts"].as_array().unwrap().clone();
    assert_eq!(cuts.len(), 2, "{cuts:?}");
    assert!(cuts.iter().all(|c| c["continuous"] == true), "{cuts:?}");
    assert_eq!(
        fails(
            "transition",
            json!({ "project": p, "at": 2.0, "kind": "dissolve" })
        ),
        "conflict"
    );
    assert_eq!(
        fails("audio-cut", json!({ "project": p, "at": 3.0, "kind": "j" })),
        "not_found"
    );
    let graph = plan(&p);
    let line = |label: &str| {
        graph
            .lines()
            .find(|l| l.ends_with(&format!("[{label}];")))
            .unwrap_or_else(|| panic!("no {label} in {graph}"))
            .to_string()
    };
    assert!(line("sa0").contains("afade=t=out"), "{graph}");
    assert!(line("sa2").contains("afade=t=in"), "{graph}");
    assert!(
        !graph.contains("xfade") && !graph.contains("[ax"),
        "{graph}"
    );
}

#[test]
fn remove_key_with_only_takes_some_values_out_of_a_keyframe() {
    let p = project("remove-only", &[("a.mov", "testsrc", 4.0)]);
    ok(
        "transform",
        json!({ "project": p, "at": 1.0, "key": 1.0, "x": 20.0, "y": 10.0, "scale": 150.0, "apply": true }),
    );
    let keys = || timeline(&p)["segments"][0]["keyframes"].clone();
    let r = ok(
        "transform",
        json!({ "project": p, "at": 1.0, "remove_key": 1.0, "only": ["x", "y"], "apply": true }),
    );
    assert_eq!(r["proposal"]["operation"]["only"], json!(["x", "y"]));
    assert_eq!(keys()[0]["values"], json!({ "scale": 150.0 }), "{}", keys());
    assert_eq!(
        fails(
            "transform",
            json!({ "project": p, "at": 1.0, "remove_key": 1.0, "only": ["opacity"] })
        ),
        "not_found"
    );
    assert_eq!(
        fails(
            "transform",
            json!({ "project": p, "at": 1.0, "key": 1.0, "x": 5.0, "only": ["x"] })
        ),
        "invalid_input"
    );
    ok(
        "transform",
        json!({ "project": p, "at": 1.0, "remove_key": 1.0, "only": ["scale"], "apply": true }),
    );
    assert_eq!(keys(), json!([]));

    let still = Path::new(&p).join("still.png");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=red:size=320x180",
        "-frames:v",
        "1",
        "-update",
        "1",
        &still.to_string_lossy(),
    ]);
    ok(
        "add",
        json!({ "project": p, "paths": [still.to_string_lossy()] }),
    );
    let placed = ok(
        "place",
        json!({ "project": p, "media": "m2", "at": 0.5, "length": 2.0, "apply": true }),
    );
    let id = placed["proposal"]["id"].as_str().unwrap().to_string();
    ok(
        "transform",
        json!({ "project": p, "item": id, "key": 1.0, "rotation": 30.0, "opacity": 50.0, "apply": true }),
    );
    ok(
        "transform",
        json!({ "project": p, "item": id, "remove_key": 1.0, "only": ["opacity"], "apply": true }),
    );
    let tracks = timeline(&p)["tracks"].clone();
    let item = tracks
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|t| t["items"].as_array().cloned().unwrap_or_default())
        .find(|x| x["id"] == id.as_str())
        .unwrap();
    assert_eq!(
        item["keyframes"][0]["values"],
        json!({ "rotation": 30.0 }),
        "{item}"
    );
}
