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
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("grade-{name}"));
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

fn clip(path: &Path, source: &str, size: &str, seconds: f64) {
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        &format!(
            "{source}{}size={size}:rate=30",
            if source.contains('=') { ":" } else { "=" }
        ),
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=300",
        "-t",
        &seconds.to_string(),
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

fn project(name: &str, sources: &[(&str, &str, &str, f64)]) -> String {
    let dir = scratch(name);
    for (file, source, size, seconds) in sources {
        clip(&dir.join(file), source, size, *seconds);
    }
    let p = dir.to_string_lossy().to_string();
    ok("init", json!({ "folder": p }));
    p
}

fn preview(p: &str, name: &str) -> String {
    let project = Project::open(Path::new(p)).unwrap();
    let out = Path::new(p).join(format!("{name}.mp4"));
    let opts = RenderOptions {
        target: "16x9".into(),
        final_quality: false,
        high_quality: false,
        captions: CaptionsMode::None,
        output: Some(out.clone()),
        output_dir: None,
        dry_run: false,
    };
    render(&Tools::locate(), &project, &opts, &|_| {}).unwrap();
    out.to_string_lossy().to_string()
}

/// The frame at `t` as RGB, `w` × `h` (area-averaged).
fn frame(file: &str, t: f64, (w, h): (u32, u32)) -> Vec<u8> {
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
            &format!("scale={w}:{h}:flags=area"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.stdout.len(),
        (w * h * 3) as usize,
        "a frame of {file} at {t}"
    );
    out.stdout
}

fn mean_channel(rgb: &[u8], c: usize) -> f64 {
    let n = rgb.len() / 3;
    rgb.chunks(3).map(|p| p[c] as f64).sum::<f64>() / n as f64
}

fn difference(a: &[u8], b: &[u8]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (*x as f64 - *y as f64).abs())
        .sum::<f64>()
        / a.len() as f64
}

#[test]
fn grade_and_lut_answer_with_their_contract() {
    let p = project(
        "contract",
        &[
            ("a.mov", "testsrc2", "320x180", 4.0),
            ("b.mov", "testsrc", "320x180", 2.0),
        ],
    );

    let r = ok(
        "grade",
        json!({ "project": p, "at": 1.0, "exposure": 0.5, "look": "warm", "wheel": ["shadows:0.1,-0.1,0"], "apply": true }),
    );
    let op = &r["proposal"]["operation"];
    assert_eq!(op["type"], "set_grade");
    assert_eq!(op["range"]["media_id"], "m1");
    assert_eq!(
        op["grade"],
        json!({ "look": "warm", "exposure": 0.5, "wheels": [{ "zone": "shadows", "x": 0.1, "y": -0.1, "l": 0.0 }] })
    );
    ok(
        "grade",
        json!({ "project": p, "at": 1.0, "curve": ["luma:25/20,75/80"], "hsl": ["blues:5,-20,0"], "skin_protect": true, "apply": true }),
    );
    let tl = ok("timeline", json!({ "project": p }));
    let seg = &tl["segments"][0];
    assert_eq!(seg["graded"], true);
    assert_eq!(
        seg["grade"],
        json!({
            "look": "warm",
            "exposure": 0.5,
            "wheels": { "shadows": { "x": 0.1, "y": -0.1, "l": 0.0 } },
            "curves": { "luma": [[25.0, 20.0], [75.0, 80.0]] },
            "hsl": { "blues": { "h": 5.0, "s": -20.0, "l": 0.0 } },
            "skin_protect": true
        })
    );
    let other = tl["segments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["media_id"] == "m2")
        .unwrap();
    assert_eq!(
        (other["graded"].clone(), other["grade"].clone()),
        (json!(false), Value::Null)
    );

    let a = ok("lut", json!({ "project": p, "at": 1.0 }));
    assert_eq!(a["size"], 33);
    assert_eq!(a["graded"], true);
    let path = a["path"].as_str().unwrap().to_string();
    assert!(
        path.replace('\\', "/").contains(".denkocut/cache/luts/") && path.ends_with(".cube"),
        "{path}"
    );
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("TITLE \"DenkoCut grade\"\nLUT_3D_SIZE 33\nDOMAIN_MIN 0.0 0.0 0.0\nDOMAIN_MAX 1.0 1.0 1.0\n"));
    assert_eq!(text.lines().count(), 4 + 33 * 33 * 33);
    let again = ok("lut", json!({ "project": p, "media": "m1" }));
    assert_eq!(again["path"], a["path"]);
    let small = ok("lut", json!({ "project": p, "at": 1.0, "size": 17 }));
    assert_ne!(small["path"], a["path"]);
    assert_eq!(
        fails("lut", json!({ "project": p, "at": 1.0, "size": 20 })),
        "invalid_input"
    );
    let plain = ok("lut", json!({ "project": p, "media": "m2" }));
    assert_eq!(
        (plain["graded"].clone(), plain["grade"].clone()),
        (json!(false), Value::Null)
    );

    ok(
        "grade",
        json!({ "project": p, "media": "m2", "vignette": "40,50,100", "grain": 20, "apply": true }),
    );
    let s = ok("lut", json!({ "project": p, "media": "m2" }));
    assert_eq!(
        s["path"], plain["path"],
        "vignette and grain aren't in the LUT"
    );
    assert_eq!(s["spatial"]["vignette"]["amount"], 40.0);
    assert_eq!(s["spatial"]["grain"], 20.0);
    let filters = s["spatial"]["filters"].as_str().unwrap();
    assert!(filters.starts_with("split[vgc][vgr];movie=filename="));
    assert!(filters.ends_with("overlay=format=yuv420,noise=c0s=6:c0f=t:all_seed=123457"));
    let masks = std::fs::read_dir(std::path::Path::new(&p).join(".denkocut/cache/luts"))
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "pam")
        })
        .count();
    assert_eq!(masks, 1);

    ok(
        "grade",
        json!({ "project": p, "media": "m2", "copy_from_at": 1.0, "apply": true }),
    );
    let copied = ok("lut", json!({ "project": p, "media": "m2" }));
    assert_eq!(
        copied["path"], a["path"],
        "a copied grade makes the same LUT"
    );
    assert_eq!(copied["grade"], seg["grade"]);
    ok(
        "grade",
        json!({ "project": p, "media": "m2", "reset": true, "apply": true }),
    );
    assert_eq!(
        ok("lut", json!({ "project": p, "media": "m2" }))["graded"],
        false
    );

    let cube = Path::new(&p).join("looks").join("invert.cube");
    fs::create_dir_all(cube.parent().unwrap()).unwrap();
    fs::write(
        &cube,
        "LUT_3D_SIZE 2\n1 1 1\n0 1 1\n1 0 1\n0 0 1\n1 1 0\n0 1 0\n1 0 0\n0 0 0\n",
    )
    .unwrap();
    let r = ok(
        "grade",
        json!({ "project": p, "media": "m2", "lut": cube.to_string_lossy(), "dry_run": true }),
    );
    assert_eq!(r["dry_run"], true);
    assert_eq!(r["operation"]["grade"]["lut"], "looks/invert.cube");
    let broken = Path::new(&p).join("broken.cube");
    fs::write(&broken, "LUT_3D_SIZE 2\n0 0 0\n").unwrap();
    for bad in [
        broken.to_string_lossy().to_string(),
        "missing.cube".to_string(),
    ] {
        assert_eq!(
            fails("grade", json!({ "project": p, "at": 1.0, "lut": bad })),
            "invalid_input"
        );
    }

    for bad in [
        json!({ "exposure": 5.0 }),
        json!({ "contrast": -101.0 }),
        json!({ "wheel": ["mids:0,0,0"] }),
        json!({ "curve": ["luma:50"] }),
        json!({ "hsl": ["reds:45,0,0"] }),
        json!({ "vignette": "120" }),
        json!({}),
    ] {
        let mut args = bad.clone();
        args["project"] = json!(p);
        args["at"] = json!(1.0);
        assert_eq!(fails("grade", args), "invalid_input", "{bad}");
    }
    assert_eq!(
        fails(
            "grade",
            json!({ "project": p, "item": "p99", "exposure": 1.0 })
        ),
        "not_found"
    );
    assert_eq!(
        fails("grade", json!({ "project": p, "exposure": 1.0 })),
        "invalid_input",
        "no place to grade"
    );
    ok(
        "track",
        json!({ "project": p, "action": "set", "id": "v1", "locked": true, "apply": true }),
    );
    assert_eq!(
        fails("grade", json!({ "project": p, "at": 1.0, "exposure": 1.0 })),
        "locked"
    );
}

#[test]
fn a_placed_picture_is_graded_on_its_own() {
    let p = project(
        "placed",
        &[
            ("a.mov", "testsrc2", "320x180", 3.0),
            ("b.mov", "testsrc", "320x180", 2.0),
        ],
    );
    let placed = ok(
        "place",
        json!({ "project": p, "media": "m2", "track": "v2", "at": 0.5, "length": 1.0, "apply": true }),
    );
    let id = placed["proposal"]["id"].as_str().unwrap().to_string();
    ok(
        "grade",
        json!({ "project": p, "item": id, "saturation": -100, "apply": true }),
    );
    let tl = ok("timeline", json!({ "project": p }));
    let v2 = tl["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "v2")
        .unwrap();
    assert_eq!(v2["items"][0]["grade"], json!({ "saturation": -100.0 }));
    assert!(tl["segments"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["graded"] == false));
    let project = Project::open(Path::new(&p)).unwrap();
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
    assert!(
        report
            .graph
            .contains("format=gbrap,lut3d=file=../cache/luts/"),
        "{}",
        report.graph
    );
    assert_eq!(report.graph.matches("lut3d").count(), 1);
    assert!(!Path::new(&p).join(".denkocut/cache/luts").exists());
    let out = preview(&p, "placed");
    let f = frame(&out, 1.0, (16, 9));
    let sat: f64 = f
        .chunks(3)
        .map(|c| (*c.iter().max().unwrap() as f64) - (*c.iter().min().unwrap() as f64))
        .sum::<f64>()
        / 144.0;
    assert!(sat < 6.0, "{sat}");
}

fn piece_grades(p: &str) -> Vec<Value> {
    ok("timeline", json!({ "project": p }))["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["grade"].clone())
        .collect()
}

#[test]
fn several_clips_grade_in_one_change_that_one_undo_takes_back() {
    let p = project(
        "several",
        &[
            ("a.mov", "testsrc2", "320x180", 2.0),
            ("b.mov", "testsrc", "320x180", 2.0),
            ("c.mov", "testsrc2", "320x180", 2.0),
        ],
    );
    let placed = ok(
        "place",
        json!({ "project": p, "media": "m2", "track": "v2", "at": 0.5, "length": 1.0, "apply": true }),
    );
    let item = placed["proposal"]["id"].as_str().unwrap().to_string();

    // The main video is a.mov then c.mov (b.mov is placed on V2).
    let r = ok(
        "grade",
        json!({ "project": p, "at": [1.0, 3.0], "item": item, "exposure": 0.5, "apply": true }),
    );
    let proposal = &r["proposal"];
    let op = &proposal["operation"];
    assert_eq!(op["type"], "steps", "{op}");
    assert_eq!(op["steps"].as_array().map(Vec::len), Some(3), "{op}");
    assert!(op["steps"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["type"] == "set_grade" && s["grade"] == json!({ "exposure": 0.5 })));
    assert_eq!(proposal["summary"], "Grade 3 clips: exposure +0.50");
    let graded = json!({ "exposure": 0.5 });
    assert_eq!(piece_grades(&p), vec![graded.clone(), graded]);
    let placed_grade = |p: &str| {
        ok("timeline", json!({ "project": p }))["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == "v2")
            .unwrap()["items"][0]["grade"]
            .clone()
    };
    assert_eq!(placed_grade(&p), json!({ "exposure": 0.5 }));
    ok("undo", json!({ "project": p }));
    assert_eq!(piece_grades(&p), vec![Value::Null; 2]);
    assert_eq!(placed_grade(&p), Value::Null);
    ok("redo", json!({ "project": p }));

    let twice = ok(
        "grade",
        json!({ "project": p, "at": [1.0, 1.5], "contrast": 10, "dry_run": true }),
    );
    assert_eq!(twice["operation"]["type"], "set_grade", "{twice}");

    ok(
        "grade",
        json!({ "project": p, "at": 1.0, "look": "warm", "saturation": 20, "curve": ["luma:25/20,75/80"], "apply": true }),
    );
    let pasted = ok(
        "grade",
        json!({ "project": p, "at": 3.0, "item": [item], "copy_from_at": 1.0, "apply": true }),
    );
    assert_eq!(
        pasted["proposal"]["summary"],
        "Copy the grade of a.mov at 0:01.00 onto 2 clips"
    );
    let source = piece_grades(&p)[0].clone();
    assert_eq!(piece_grades(&p), vec![source.clone(), source.clone()]);
    assert_eq!(placed_grade(&p), source);
    ok("undo", json!({ "project": p }));
    assert_eq!(piece_grades(&p)[1], json!({ "exposure": 0.5 }));
    assert_eq!(placed_grade(&p), json!({ "exposure": 0.5 }));
    let one = ok(
        "grade",
        json!({ "project": p, "at": 3.0, "copy_from_item": item, "tint": 5, "dry_run": true }),
    );
    assert_eq!(one["operation"]["type"], "steps", "{one}");
    assert_eq!(
        one["operation"]["label"],
        "Copy the grade of b.mov, with tint +5"
    );
}

#[test]
fn grade_summaries_name_three_values_at_most() {
    let p = project("summaries", &[("a.mov", "testsrc2", "320x180", 2.0)]);
    let done = ok(
        "grade",
        json!({ "project": p, "at": 1.0, "look": "warm", "exposure": 0.5, "contrast": 10, "tint": -4, "grain": 20 }),
    );
    assert_eq!(
        done["proposal"]["summary"],
        "Grade the main video: warm look, exposure +0.50, contrast +10 and 2 more"
    );
    assert_eq!(
        done["proposal"]["reason"],
        "Grade a.mov from 0:00.00: warm look, exposure +0.50, contrast +10 and 2 more"
    );
    let three = ok(
        "grade",
        json!({ "project": p, "at": 1.0, "exposure": 0.5, "contrast": 10, "tint": -4 }),
    );
    assert_eq!(
        three["proposal"]["summary"],
        "Grade the main video: exposure +0.50, contrast +10, tint -4"
    );
}

#[test]
fn a_warmer_grade_exports_measurably_warmer_grey() {
    let p = project("warm", &[("grey.mov", "color=c=0x808080", "320x180", 2.0)]);
    let file = |r: &Value| -> String {
        r["render"]["output"]
            .as_str()
            .or_else(|| r["files"][0]["path"].as_str())
            .unwrap_or_else(|| panic!("{r}"))
            .to_string()
    };
    let plain = ok("export", json!({ "project": p, "target": "16x9" }));
    let a = frame(&file(&plain), 1.0, (16, 9));
    ok(
        "grade",
        json!({ "project": p, "media": "m1", "temperature": 50, "apply": true }),
    );
    let warm = ok("export", json!({ "project": p, "target": "16x9" }));
    let b = frame(&file(&warm), 1.0, (16, 9));
    let (ra, ba) = (mean_channel(&a, 0), mean_channel(&a, 2));
    let (rb, bb) = (mean_channel(&b, 0), mean_channel(&b, 2));
    eprintln!("grey red/blue: plain {ra:.1}/{ba:.1}, warm {rb:.1}/{bb:.1}");
    assert!((ra - ba).abs() < 3.0, "the plain export is grey: {ra} {ba}");
    assert!(rb - bb > 10.0, "warmer: red {rb} blue {bb}");
    assert!(rb > ra + 3.0 && bb < ba - 5.0, "{ra} {ba} -> {rb} {bb}");
}

#[test]
fn a_vignette_darkens_the_edges_and_leaves_the_middle() {
    let p = project(
        "vignette",
        &[
            ("a.mov", "color=c=0xb0b0b0", "320x180", 2.0),
            ("b.mov", "testsrc", "320x180", 2.0),
        ],
    );
    let plain = frame(&preview(&p, "plain"), 1.0, (32, 18));
    ok(
        "grade",
        json!({ "project": p, "media": "m1", "vignette": "40,50,0", "apply": true }),
    );
    let out = preview(&p, "vignette");
    let f = frame(&out, 1.0, (32, 18));
    // The render goes on past the vignetted piece (a looped mask once ended it early).
    frame(&out, 3.5, (32, 18));
    let luma = |rgb: &[u8], x: usize, y: usize| rgb[(y * 32 + x) * 3 + 1] as f64;
    let (middle, side) = (luma(&f, 16, 9), luma(&f, 10, 9));
    let (corner, plain_corner) = (luma(&f, 0, 0), luma(&plain, 0, 0));
    eprintln!("middle {middle}, side {side}, corner {corner} (plain {plain_corner})");
    assert!(
        (middle - luma(&plain, 16, 9)).abs() <= 2.0,
        "the middle is left alone"
    );
    assert!(
        (side - luma(&plain, 10, 9)).abs() <= 2.0,
        "so is the area round it"
    );
    assert!(
        corner < plain_corner * 0.75,
        "the corners darken: {corner} from {plain_corner}"
    );
    let placed = ok(
        "place",
        json!({ "project": p, "media": "m2", "track": "v2", "at": 0.2, "length": 0.5, "apply": true }),
    );
    let id = placed["proposal"]["id"].as_str().unwrap().to_string();
    ok(
        "grade",
        json!({ "project": p, "item": id, "vignette": "60", "apply": true }),
    );
    frame(&preview(&p, "placed"), 0.4, (16, 9));
    let scopes = ok("scopes", json!({ "project": p, "at": 1.0 }));
    assert!(
        scopes["stats"]["luma"]["min"].as_f64().unwrap() < 50.0,
        "{scopes}"
    );
}

#[test]
fn the_export_applies_exactly_the_lut_the_preview_gets() {
    let p = project("round-trip", &[("a.mov", "testsrc2", "320x180", 2.0)]);
    let plain = preview(&p, "plain");
    ok(
        "grade",
        json!({ "project": p, "at": 1.0, "look": "film", "exposure": 0.8, "saturation": -50, "temperature": -20, "curve": ["luma:25/18,75/85"], "apply": true }),
    );
    let lut = ok("lut", json!({ "project": p, "at": 1.0 }));
    let path = PathBuf::from(lut["path"].as_str().unwrap());
    let before = fs::read(&path).unwrap();
    let graded = preview(&p, "graded");
    let record = fs::read_to_string(Path::new(&p).join("graded.render.json")).unwrap();
    let name = path.file_name().unwrap().to_string_lossy().to_string();
    let graph_file = Path::new(&p).join(".denkocut/renders/graph-16x9-preview.txt");
    let graph = fs::read_to_string(graph_file).unwrap();
    assert!(
        graph.contains(&format!(
            "lut3d=file=../cache/luts/{name}:interp=tetrahedral"
        )),
        "{graph}"
    );
    assert!(record.contains("16x9"));
    assert_eq!(fs::read(&path).unwrap(), before);

    // Apply the .cube to the ungraded render the way the preview does.
    let by_hand = Path::new(&p).join("by-hand.mp4");
    let status = Command::new("ffmpeg")
        .current_dir(path.parent().unwrap())
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i", &plain, "-vf"])
        .arg(format!(
            "scale=in_color_matrix=bt709:in_range=tv,format=gbrp,lut3d=file={name}:interp=tetrahedral,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p"
        ))
        .args(["-c:v", "libx264", "-crf", "12", "-an"])
        .arg(&by_hand)
        .status()
        .unwrap();
    assert!(status.success());
    let (g, h, u) = (
        frame(&graded, 1.0, (64, 36)),
        frame(&by_hand.to_string_lossy(), 1.0, (64, 36)),
        frame(&plain, 1.0, (64, 36)),
    );
    eprintln!(
        "graded vs ungraded {:.2}, export vs the LUT by hand {:.2}",
        difference(&g, &u),
        difference(&g, &h)
    );
    assert!(
        difference(&g, &u) > 8.0,
        "the grade changes the picture: {}",
        difference(&g, &u)
    );
    assert!(
        difference(&g, &h) < 2.5,
        "export and LUT agree: {}",
        difference(&g, &h)
    );
}

#[test]
fn letterbox_bars_stay_black_under_a_grade() {
    // A tall clip in a 16:9 frame: bars left and right.
    let p = project("bars", &[("tall.mov", "color=c=0x808080", "180x320", 2.0)]);
    ok(
        "grade",
        json!({ "project": p, "media": "m1", "fade": 100, "temperature": 40, "apply": true }),
    );
    let out = preview(&p, "bars");
    let f = frame(&out, 1.0, (32, 18));
    let px = |x: usize, y: usize| &f[(y * 32 + x) * 3..(y * 32 + x) * 3 + 3];
    assert!(px(1, 9).iter().all(|v| *v <= 18), "bar {:?}", px(1, 9));
    assert!(px(16, 9)[0] > 140, "picture {:?}", px(16, 9));
}
