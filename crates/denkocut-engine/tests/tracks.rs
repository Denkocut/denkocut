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
use serde_json::{json, Value};

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tracks-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A 2 s clip of an FFmpeg test source, with a tone.
fn clip(path: &Path) {
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30"])
        .args(["-f", "lavfi", "-i", "sine=frequency=300"])
        .args([
            "-t", "2", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac",
        ])
        .arg(path)
        .status()
        .expect("run ffmpeg (these tests need it on PATH)");
    assert!(status.success());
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

/// a, c and e in the main video (2 s each); b and d placed on V2.
fn project(name: &str) -> String {
    let dir = scratch(name);
    for f in ["a.mov", "b.mov", "c.mov", "d.mov", "e.mov"] {
        clip(&dir.join(f));
    }
    let p = dir.to_string_lossy().to_string();
    ok("init", json!({ "folder": p }));
    for (media, at) in [("m2", 0.5), ("m4", 3.0)] {
        ok(
            "place",
            json!({ "project": p, "media": media, "track": "v2", "at": at, "length": 1.0, "apply": true }),
        );
    }
    p
}

fn timeline(p: &str) -> Value {
    ok("timeline", json!({ "project": p }))
}

fn pieces(p: &str, field: &str) -> Vec<Value> {
    timeline(p)["segments"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["kind"] == "piece")
        .map(|s| s[field].clone())
        .collect()
}

fn items(p: &str) -> Vec<Value> {
    timeline(p)["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "v2")
        .unwrap()["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn steps(r: &Value) -> usize {
    let op = &r["proposal"]["operation"];
    assert_eq!(op["type"], "steps", "{op}");
    op["steps"].as_array().map_or(0, Vec::len)
}

fn length(p: &str) -> f64 {
    timeline(p)["duration"].as_f64().unwrap()
}

#[test]
fn a_track_takes_one_change_that_one_undo_takes_back() {
    let p = project("change");
    assert_eq!(pieces(&p, "media_id").len(), 3);

    let r = ok(
        "grade",
        json!({ "project": p, "track": "v1", "look": "film", "apply": true }),
    );
    assert_eq!(steps(&r), 3);
    assert!(r["proposal"]["operation"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["media"].is_string()));
    assert!(pieces(&p, "grade").iter().all(|g| g["look"] == "film"));
    let r = ok(
        "grade",
        json!({ "project": p, "track": "v2", "exposure": 0.5, "apply": true }),
    );
    assert_eq!(steps(&r), 2);
    assert!(items(&p).iter().all(|i| i["grade"]["exposure"] == 0.5));
    ok("undo", json!({ "project": p }));
    assert!(items(&p).iter().all(|i| i["grade"].is_null()));

    let r = ok(
        "transform",
        json!({ "project": p, "track": "v1", "scale": 110, "apply": true }),
    );
    assert_eq!(steps(&r), 3);
    assert_eq!(r["proposal"]["summary"], "Transformed 3 clips on V1");
    assert!(pieces(&p, "transform").iter().all(|t| t["scale"] == 110.0));
    ok("undo", json!({ "project": p }));
    assert!(pieces(&p, "transform").iter().all(|t| t["scale"] == 100.0));

    // Volume of the main video's sound (A1 and V1 both name its pieces).
    let r = ok(
        "gain",
        json!({ "project": p, "track": "a1", "db": -3, "apply": true }),
    );
    assert_eq!(steps(&r), 3);
    assert_eq!(
        r["proposal"]["summary"],
        "Set the volume of 3 clips on A1 to -3.0 dB"
    );

    let r = ok(
        "transition",
        json!({ "project": p, "track": "v1", "kind": "dissolve", "apply": true }),
    );
    assert_eq!(steps(&r), 2);
    assert_eq!(r["cuts"], 2);
    assert_eq!(
        fails("transition", json!({ "project": p, "track": "v1" })),
        "conflict"
    );
    let r = ok(
        "transition",
        json!({ "project": p, "track": "v1", "action": "remove", "apply": true }),
    );
    assert_eq!(steps(&r), 2);
    assert_eq!(
        fails(
            "transition",
            json!({ "project": p, "track": "v1", "action": "remove" })
        ),
        "not_found"
    );

    let r = ok(
        "voice",
        json!({ "project": p, "track": "v2", "clean": "noise", "dry_run": true }),
    );
    assert_eq!(r["operation"]["type"], "steps", "{r}");
    assert_eq!(r["operation"]["steps"].as_array().map(Vec::len), Some(2));
}

#[test]
fn speed_on_a_track_moves_each_item_from_where_the_last_left_it() {
    let p = project("speed");
    let before = length(&p);
    let r = ok(
        "speed",
        json!({ "project": p, "track": "v1", "percent": 200, "apply": true }),
    );
    assert_eq!(r["proposal"]["summary"], "Played 3 clips on V1 at 200%");
    assert!(
        (r["before_seconds"].as_f64().unwrap() - 6.0).abs() < 0.05,
        "{r}"
    );
    assert!(
        (r["after_seconds"].as_f64().unwrap() - 3.0).abs() < 0.05,
        "{r}"
    );
    assert!((length(&p) - before / 2.0).abs() < 0.05);
    ok("undo", json!({ "project": p }));

    // Half speed on V2: the first item grows by 1 s and the second, placed
    // after it, moves 1 s later and grows too.
    let start = |i: &Value| i["out_start"].as_f64().unwrap();
    let was = items(&p);
    ok(
        "speed",
        json!({ "project": p, "track": "v2", "percent": 50, "apply": true }),
    );
    let now = items(&p);
    assert!((start(&now[0]) - start(&was[0])).abs() < 0.01, "{now:?}");
    assert!(
        (start(&now[1]) - start(&was[1]) - 1.0).abs() < 0.01,
        "{now:?}"
    );
}

#[test]
fn track_inputs_say_what_is_wrong() {
    let p = project("errors");
    let code = |name: &str, args: Value| fails(name, args);
    assert_eq!(
        code(
            "transform",
            json!({ "project": p, "track": "v1", "at": 1.0, "x": 5 })
        ),
        "invalid_input"
    );
    assert_eq!(
        code(
            "transform",
            json!({ "project": p, "track": "v1", "key": 1.0, "x": 5 })
        ),
        "invalid_input"
    );
    assert_eq!(
        code(
            "grade",
            json!({ "project": p, "track": "c1", "exposure": 1 })
        ),
        "not_found",
        "there's no Captions track any more"
    );
    assert_eq!(
        code(
            "grade",
            json!({ "project": p, "track": "v9", "exposure": 1 })
        ),
        "not_found"
    );
    assert_eq!(
        code("gain", json!({ "project": p, "track": "a2", "db": -3 })),
        "not_found"
    );
    // Pictures have no volume: none on V2 takes it, so the first refusal answers.
    assert_eq!(
        code("gain", json!({ "project": p, "track": "v2", "db": -3 })),
        "invalid_input"
    );
    assert_eq!(
        code("transition", json!({ "project": p, "track": "v2" })),
        "invalid_input"
    );
    assert_eq!(
        code("voice", json!({ "project": p, "clean": "noise" })),
        "invalid_input"
    );
}
