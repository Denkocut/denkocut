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
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("colour-{name}"));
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

fn clip(path: &Path, picture: &str) {
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        &format!("{picture}:s=320x180:r=30"),
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=300",
        "-t",
        "2",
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

fn near(v: &Value, want: f64, within: f64) -> bool {
    v.as_f64().is_some_and(|x| (x - want).abs() <= within)
}

#[test]
fn scopes_measure_known_colours_and_reuse_their_pictures() {
    let dir = scratch("scopes");
    clip(&dir.join("a.mov"), "color=c=gray");
    clip(&dir.join("b.mov"), "color=c=red");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440",
        "-t",
        "1",
        &dir.join("c.wav").to_string_lossy(),
    ]);
    let p = dir.to_string_lossy().to_string();
    ok("init", json!({ "folder": p }));

    // Mid-grey: luma about half, channels equal, nothing clipped, no skin.
    let grey = ok(
        "scopes",
        json!({ "project": p, "media": "m1", "time": 0.5 }),
    );
    let s = &grey["stats"];
    assert!(near(&s["luma"]["mean"], 50.2, 1.5), "{s}");
    let (r, g, b) = (
        &s["rgb_balance"]["r"],
        &s["rgb_balance"]["g"],
        &s["rgb_balance"]["b"],
    );
    assert!(
        near(r, 50.2, 1.5) && near(g, 50.2, 1.5) && near(b, 50.2, 1.5),
        "{s}"
    );
    assert_eq!(
        (
            &s["clipped"]["shadows_pct"],
            &s["clipped"]["highlights_pct"]
        ),
        (&json!(0.0), &json!(0.0))
    );
    // A flat grey frame: every pixel at the top, none clipped.
    assert_eq!(s["clipped"]["flat_top_pct"], 100.0);
    assert_eq!(s["clipped"]["channels"]["b"]["low_pct"], 0.0);
    assert!(near(&s["luma"]["p50"], 50.2, 1.5), "{s}");
    assert!(s["neutral_balance"]["midtones"].is_object(), "{s}");
    assert_eq!(s["skin_line_deg"], Value::Null);
    assert_eq!(s["face"], Value::Null);

    let images = grey["images"].as_object().unwrap().clone();
    assert_eq!(images.len(), 3, "{grey}");
    for kind in ["waveform", "parade", "vectorscope"] {
        let path = PathBuf::from(images[kind].as_str().unwrap());
        assert!(path.is_file(), "{kind}: {}", path.display());
        assert!(path.starts_with(dir.join(".denkocut").join("cache").join("scopes")));
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.ends_with(&format!("-{kind}-512.png")), "{name}");
        assert_eq!(&fs::read(&path).unwrap()[1..4], b"PNG");
    }

    let written = |kind: &str| {
        fs::metadata(images[kind].as_str().unwrap())
            .unwrap()
            .modified()
            .unwrap()
    };
    let before = written("waveform");
    let again = ok(
        "scopes",
        json!({ "project": p, "media": "m1", "time": 0.5 }),
    );
    assert_eq!(again, grey);
    assert_eq!(written("waveform"), before);

    let small = ok(
        "scopes",
        json!({ "project": p, "media": "m1", "time": 0.5, "kinds": ["vectorscope"], "width": 256 }),
    );
    assert_eq!(small["images"].as_object().unwrap().len(), 1);
    assert!(small["images"]["vectorscope"]
        .as_str()
        .unwrap()
        .ends_with("-vectorscope-256.png"));
    assert_eq!(small["stats"], grey["stats"]);

    // --at finds the main video's frame there: the red clip plays second.
    let red = ok(
        "scopes",
        json!({ "project": p, "at": 2.5, "kinds": ["parade"] }),
    );
    assert_eq!(red["media_id"], "m2");
    assert!(near(&red["time"], 0.5, 0.01), "{red}");
    let s = &red["stats"]["rgb_balance"];
    assert!(
        near(&s["r"], 100.0, 3.0) && near(&s["g"], 0.0, 3.0) && near(&s["b"], 0.0, 3.0),
        "{s}"
    );

    assert_eq!(
        fails("scopes", json!({ "project": p, "at": 60.0 })),
        "not_found"
    );
    assert_eq!(
        fails(
            "scopes",
            json!({ "project": p, "media": "m3", "time": 0.5 })
        ),
        "invalid_input"
    );
    assert_eq!(
        fails(
            "scopes",
            json!({ "project": p, "media": "m9", "time": 0.5 })
        ),
        "not_found"
    );
    assert_eq!(fails("scopes", json!({ "project": p })), "invalid_input");
    assert_eq!(
        fails("scopes", json!({ "project": p, "at": 1.0, "width": 20 })),
        "invalid_input"
    );
}

#[test]
fn match_warms_and_brightens_a_darker_bluer_take() {
    let dir = scratch("match");
    // m1 is the take: darker and bluer than m2, the reference (within what
    // the grade's temperature can reach).
    clip(&dir.join("a.mov"), "color=c=0x5C5C64");
    clip(&dir.join("b.mov"), "color=c=0x807C76");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440",
        "-t",
        "1",
        &dir.join("c.wav").to_string_lossy(),
    ]);
    let p = dir.to_string_lossy().to_string();
    ok("init", json!({ "folder": p }));

    let dry = ok(
        "match",
        json!({ "project": p, "to": "m2", "dry_run": true }),
    );
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["reference"]["media_id"], "m2");
    let list = dry["corrections"].as_array().unwrap();
    assert_eq!(list.len(), 1, "every other video in the main video: {dry}");
    let c = &list[0];
    assert_eq!(c["media_id"], "m1");
    assert!(c["values"]["exposure"].as_f64().unwrap() > 0.5, "{c}");
    assert!(c["values"]["temperature"].as_f64().unwrap() > 10.0, "{c}");
    let measured = &c["measured"]["rgb_balance"];
    assert!(measured["b"].as_f64() > measured["r"].as_f64(), "{c}");
    let reference = &dry["reference"]["measured"];
    let landed = |look: &Value| {
        near(
            &look["luma_mean"],
            reference["luma_mean"].as_f64().unwrap(),
            1.5,
        ) && ["r", "g", "b"].iter().all(|ch| {
            near(
                &look["rgb_balance"][ch],
                reference["rgb_balance"][ch].as_f64().unwrap(),
                2.0,
            )
        })
    };
    assert!(landed(&c["after"]), "after {} vs {reference}", c["after"]);
    let proposals = ok("proposals", json!({ "project": p }));
    assert_eq!(proposals["proposals"], json!([]), "{proposals}");

    let done = ok("match", json!({ "project": p, "to": "m2", "apply": true }));
    let op = &done["proposal"]["operation"];
    assert_eq!(op["type"], "steps", "{op}");
    assert_eq!(op["label"], "Match all takes to b.mov");
    assert_eq!(op["steps"].as_array().map(Vec::len), Some(1), "{op}");
    assert_eq!(op["steps"][0]["type"], "set_grade");
    assert_eq!(op["steps"][0]["media"], "m1");
    assert_eq!(op["steps"][0]["grade"]["exposure"], c["values"]["exposure"]);

    let graded = ok(
        "scopes",
        json!({ "project": p, "media": "m1", "time": 1.0 }),
    );
    let s = &graded["stats"];
    let look = json!({ "luma_mean": s["luma"]["mean"], "rgb_balance": s["rgb_balance"] });
    assert!(landed(&look), "graded {s} vs {reference}");
    let shot = ok(
        "scopes",
        json!({ "project": p, "media": "m1", "time": 1.0, "graded": false }),
    );
    assert_ne!(
        shot["images"], graded["images"],
        "a grade is another picture"
    );
    assert!(
        near(
            &shot["stats"]["luma"]["mean"],
            c["measured"]["luma_mean"].as_f64().unwrap(),
            0.5
        ),
        "{shot}"
    );

    let again = ok(
        "match",
        json!({ "project": p, "to": "m2", "dry_run": true }),
    );
    let v = &again["corrections"][0]["values"];
    assert!(
        near(
            &v["exposure"],
            c["values"]["exposure"].as_f64().unwrap(),
            0.1
        ),
        "{v}"
    );
    assert!(
        near(
            &v["temperature"],
            c["values"]["temperature"].as_f64().unwrap(),
            3.0
        ),
        "{v}"
    );

    let chosen = ok(
        "match",
        json!({ "project": p, "to": "m2", "media": ["m1"] }),
    );
    assert_eq!(
        chosen["proposal"]["summary"], "Match a.mov to b.mov",
        "{chosen}"
    );

    assert_eq!(
        fails("match", json!({ "project": p, "to": "m9" })),
        "not_found"
    );
    assert_eq!(
        fails("match", json!({ "project": p, "to": "m3" })),
        "invalid_input"
    );
    assert_eq!(
        fails(
            "match",
            json!({ "project": p, "to": "m2", "media": ["m2"] })
        ),
        "invalid_input"
    );
}

/// A 2-second clip, half a skin tone and half its opposite about grey (so
/// the picture as a whole is neutral), its colours turned by `turn` degrees
/// (FFmpeg's hue filter), with a tone.
fn skin_clip(path: &Path, turn: f64) {
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=300",
        "-filter_complex",
        &format!(
            "color=c=0xD89878:s=160x180:r=30:d=2[a];color=c=0x4080A0:s=160x180:r=30:d=2[b];[a][b]hstack,hue=h={turn},format=yuv420p[v]"
        ),
        "-map",
        "[v]",
        "-map",
        "0:a",
        "-t",
        "2",
        "-c:v",
        "libx264",
        "-c:a",
        "aac",
        &path.to_string_lossy(),
    ]);
}

#[test]
fn match_turns_skin_towards_the_reference_skin() {
    let dir = scratch("match-skin");
    // m1's skin (and everything else) is turned 12 degrees from m2's.
    skin_clip(&dir.join("a.mov"), 12.0);
    skin_clip(&dir.join("b.mov"), 0.0);
    let p = dir.to_string_lossy().to_string();
    ok("init", json!({ "folder": p }));

    let dry = ok(
        "match",
        json!({ "project": p, "to": "m2", "dry_run": true }),
    );
    let reference = dry["reference"]["measured"]["skin_line_deg"]
        .as_f64()
        .unwrap_or_else(|| panic!("the reference shows skin: {dry}"));
    let c = &dry["corrections"][0];
    assert_eq!(c["skin"], true, "{c}");
    let before = c["measured"]["skin_line_deg"].as_f64().unwrap();
    let after = c["after"]["skin_line_deg"].as_f64().unwrap();
    assert!((before - reference).abs() > 8.0, "{c}");
    let turn = c["values"]["skin_hue"].as_f64().unwrap();
    assert!(
        turn.signum() == (reference - before).signum() && turn.abs() <= 30.0,
        "{c}"
    );
    assert!(
        (after - reference).abs() < 2.5,
        "after {after}, reference {reference}: {c}"
    );

    let done = ok("match", json!({ "project": p, "to": "m2", "apply": true }));
    let grade = &done["proposal"]["operation"]["steps"][0]["grade"];
    assert_eq!(
        grade["hsl"],
        json!([
            { "range": "reds", "h": turn, "s": 0.0, "l": 0.0 },
            { "range": "oranges", "h": turn, "s": 0.0, "l": 0.0 }
        ]),
        "{grade}"
    );
    assert!(grade.get("skin_protect").is_none(), "{grade}");
    ok("undo", json!({ "project": p }));

    ok(
        "grade",
        json!({ "project": p, "media": "m1", "skin_protect": true, "apply": true }),
    );
    let kept = ok(
        "match",
        json!({ "project": p, "to": "m2", "dry_run": true }),
    );
    let c = &kept["corrections"][0];
    assert_eq!(c["skin"], true, "{c}");
    assert!(c["values"].get("skin_hue").is_none(), "{c}");
}
