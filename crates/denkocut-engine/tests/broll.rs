//! Media is generated with FFmpeg (it must be on PATH); the transcript is
//! written by hand, so whisper isn't needed.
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
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("broll-{name}"));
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

fn ctx(author: &str) -> Ctx {
    // Graphics are never drawn in this computer's own brand kit here.
    static SETTINGS: std::sync::Once = std::sync::Once::new();
    SETTINGS.call_once(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("broll-settings");
        fs::create_dir_all(&dir).unwrap();
        std::env::set_var("DENKOCUT_CONFIG_DIR", dir);
    });
    Ctx::new(Author::parse(author), Arc::new(|_: &str| {}))
}

fn ok(name: &str, args: Value) -> Value {
    run_json(name, args.clone(), &ctx("agent:test"))
        .unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

fn fails(name: &str, args: Value) -> (String, String) {
    match run_json(name, args.clone(), &ctx("agent:test")) {
        Ok(v) => panic!("{name} {args} should fail: {v}"),
        Err(e) => (e.code().as_str().to_string(), e.to_string()),
    }
}

/// The words of the hand-written transcript, one every 0.5 s.
const WORDS: &[&str] = &[
    "Today", "we", "grew", "40%", "in", "a", "year.", "That", "is", "a", "lot.", "We", "also",
    "saved", "$5,000", "every", "month.", "Thanks",
];

/// A grey 10 s clip with a tone and the transcript above.
fn project(name: &str) -> String {
    project_in(name, "gray")
}

/// The same, in one colour (an FFmpeg colour, e.g. 0xc08048).
fn project_in(name: &str, color: &str) -> String {
    project_sized(name, color, "640x360")
}

fn project_sized(name: &str, color: &str, size: &str) -> String {
    let dir = scratch(name);
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        &format!("color=c={color}:size={size}:rate=30"),
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=300",
        "-t",
        "10",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        &dir.join("talk.mp4").to_string_lossy(),
    ]);
    let p = dir.to_string_lossy().to_string();
    ok("init", json!({ "folder": p }));
    let words: Vec<Value> = WORDS
        .iter()
        .enumerate()
        .map(|(i, w)| {
            json!({"id": format!("m1.w{i}"), "start": 0.5 * i as f64 + 0.05, "end": 0.5 * i as f64 + 0.4, "text": w})
        })
        .collect();
    let transcript = json!({"media_id": "m1", "language": "en", "model": "x", "words": words});
    fs::write(
        dir.join(".denkocut/index/transcript-m1.json"),
        transcript.to_string(),
    )
    .unwrap();
    p
}

fn moments(p: &str) -> Vec<Value> {
    ok("moments", json!({ "project": p }))["moments"]
        .as_array()
        .unwrap()
        .clone()
}

fn moment<'a>(list: &'a [Value], id: &str) -> &'a Value {
    list.iter().find(|m| m["id"] == id).unwrap()
}

fn graphics(timeline: &Value) -> Vec<Value> {
    timeline["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|t| t["items"].as_array().unwrap().clone())
        .filter(|i| i["kind"] == "graphic")
        .collect()
}

#[test]
fn moments_are_added_suggested_and_follow_the_edit() {
    let p = project("moments");
    assert!(moments(&p).is_empty());
    assert!(!Path::new(&p).join(".denkocut/index/moments.json").exists());

    let suggested = ok("moments", json!({ "project": p, "action": "suggest" }));
    assert_eq!(suggested["added"], json!(["mo1", "mo2"]));
    let list = suggested["moments"].as_array().unwrap();
    let mo1 = moment(list, "mo1");
    assert_eq!(mo1["words"], "m1.w3..m1.w6");
    assert_eq!(mo1["quote"], "40% in a year.");
    assert_eq!(mo1["brief"], "Stat: 40% in a year");
    assert_eq!(mo1["kind"], "graphic");
    assert_eq!(mo1["state"], "suggested");
    assert_eq!(mo1["item"], Value::Null);
    assert_eq!(mo1["at"], 1.55);
    assert_eq!(moment(list, "mo2")["brief"], "Stat: $5,000 every month");
    let again = ok("moments", json!({ "project": p, "action": "suggest" }));
    assert_eq!(again["added"], json!([]));

    let added = ok(
        "moments",
        json!({ "project": p, "action": "add", "words": "m1.w8..m1.w7", "kind": "clip", "brief": "A busy street" }),
    );
    assert_eq!(added["added"], json!(["mo3"]));
    let list = moments(&p);
    assert_eq!(moment(&list, "mo3")["words"], "m1.w7..m1.w8");
    assert_eq!(moment(&list, "mo3")["quote"], "That is");
    let order: Vec<&str> = list.iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(order, vec!["mo1", "mo3", "mo2"]);
    ok(
        "moments",
        json!({ "project": p, "action": "set", "id": "mo3", "kind": "graphic", "brief": "Street name" }),
    );
    assert_eq!(moment(&moments(&p), "mo3")["kind"], "graphic");

    let placed = ok(
        "graphic",
        json!({ "project": p, "moment": "mo1", "layout": "stat", "main": "40%", "small": "growth in a year" }),
    );
    let id = placed["item"].as_str().unwrap().to_string();
    assert_eq!(placed["proposal"]["status"], "proposed");
    let mo1 = moment(&moments(&p), "mo1").clone();
    assert_eq!(
        (mo1["state"].as_str(), mo1["item"].as_str()),
        (Some("waiting"), Some(id.as_str()))
    );
    ok("apply", json!({ "project": p, "ids": [id] }));
    let mo1 = moment(&moments(&p), "mo1").clone();
    assert_eq!(mo1["state"], "placed");
    assert_eq!(mo1["item"], id.as_str());

    ok(
        "cut",
        json!({ "project": p, "words": "m1.w3..m1.w6", "apply": true }),
    );
    let list = moments(&p);
    assert_eq!(moment(&list, "mo1")["at"], Value::Null);
    assert_eq!(list.last().unwrap()["id"], "mo1");
    let (code, _) = fails(
        "graphic",
        json!({ "project": p, "moment": "mo1", "main": "x" }),
    );
    assert_eq!(code, "conflict");

    ok(
        "moments",
        json!({ "project": p, "action": "remove", "id": "mo3" }),
    );
    let added = ok(
        "moments",
        json!({ "project": p, "action": "add", "words": "m1.w0" }),
    );
    assert_eq!(added["added"], json!(["mo4"]));
    assert_eq!(
        fails(
            "moments",
            json!({ "project": p, "action": "remove", "id": "mo3" })
        )
        .0,
        "not_found"
    );
    assert_eq!(
        fails("moments", json!({ "project": p, "action": "add" })).0,
        "invalid_input"
    );
    assert_eq!(
        fails(
            "moments",
            json!({ "project": p, "action": "add", "words": "m1.w99" })
        )
        .0,
        "not_found"
    );
}

#[test]
fn generated_footage_moments_are_gone_and_old_ones_read_as_clips() {
    let p = project("moments-footage");
    let (code, _) = fails(
        "moments",
        json!({ "project": p, "action": "add", "words": "m1.w0", "kind": "footage" }),
    );
    assert_eq!(code, "invalid_input");

    // An older project kept moments for generated footage.
    let index = Path::new(&p).join(".denkocut/index");
    fs::create_dir_all(&index).unwrap();
    fs::write(
        index.join("moments.json"),
        r#"{"last":1,"moments":[{"id":"mo1","words":"m1.w0","quote":"x","kind":"footage","brief":"A busy street"}]}"#,
    )
    .unwrap();
    let list = moments(&p);
    assert_eq!(moment(&list, "mo1")["kind"], "clip");
    assert_eq!(moment(&list, "mo1")["brief"], "A busy street");
}

#[test]
fn placing_a_graphic_shows_it_on_the_timeline_with_its_render() {
    let p = project("place");

    // Behind the speaker never drifts: the outline would slide off them.
    let (code, text) = fails(
        "graphic",
        json!({ "project": p, "at": 1.0, "main": "Hi", "blend": "behind,drift" }),
    );
    assert_eq!(code, "invalid_input");
    assert!(text.contains("can't drift"), "{text}");
    assert_eq!(
        fails("graphic", json!({ "project": p, "at": 1.0 })).0,
        "invalid_input"
    );
    for bad in [
        json!({ "project": p, "at": 1.0, "main": "x", "seconds": 30 }),
        json!({ "project": p, "at": 1.0, "main": "x", "track": "v1" }),
        json!({ "project": p, "at": 1.0, "main": "x", "layout": "custom" }),
    ] {
        assert_eq!(fails("graphic", bad).0, "invalid_input");
    }

    let dry = ok(
        "graphic",
        json!({ "project": p, "at": 2.0, "layout": "stat", "main": "40%", "dry_run": true }),
    );
    assert_eq!(dry["operation"]["type"], "place_graphic");
    assert!(ok("timeline", json!({ "project": p }))["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["items"].as_array().is_none_or(|i| i.is_empty())));

    let placed = ok(
        "graphic",
        json!({ "project": p, "at": 2.0, "layout": "stat", "main": "40%", "small": "growth in a year", "seconds": 3, "blend": "grain,grade", "apply": true }),
    );
    let id = placed["item"].as_str().unwrap().to_string();
    assert_eq!(placed["proposal"]["status"], "applied");
    let op = &placed["proposal"]["operation"];
    assert_eq!(op["graphic"]["layout"], "stat");
    assert_eq!(op["graphic"]["blend"], json!(["grade", "grain"]));

    let timeline = ok("timeline", json!({ "project": p }));
    assert_eq!(timeline["graphics_style"]["id"], "video");
    assert_eq!(timeline["graphics_style"]["name"], "Made for this video");
    let items = graphics(&timeline);
    assert_eq!(items.len(), 1);
    let g = &items[0];
    assert_eq!(g["id"], id.as_str());
    assert_eq!(g["track"], "v2");
    assert_eq!(g["media_id"], Value::Null);
    assert_eq!(
        (g["out_start"].as_f64(), g["out_end"].as_f64()),
        (Some(2.0), Some(5.0))
    );
    assert_eq!(g["graphic"]["seconds"], 3.0);
    assert_eq!(g["graphic"]["small"], "growth in a year");
    assert_eq!(g["render"]["status"], "missing");
    assert_eq!(
        (
            g["render"]["width"].as_u64(),
            g["render"]["height"].as_u64()
        ),
        (Some(1920), Some(1080))
    );
    assert_eq!(
        (g["render"]["fps"].as_u64(), g["render"]["frames"].as_u64()),
        (Some(30), Some(90))
    );
    let path16 = g["render"]["path"].as_str().unwrap().to_string();
    assert!(path16
        .replace('\\', "/")
        .contains(".denkocut/graphics/renders/"));
    assert!(path16.ends_with(".mov"));
    let vertical = ok("timeline", json!({ "project": p, "target": "9x16" }));
    let v = &graphics(&vertical)[0]["render"];
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64()),
        (Some(1080), Some(1920))
    );
    assert_ne!(
        v["path"].as_str().unwrap(),
        path16,
        "each target has its own render"
    );

    let dry = ok(
        "graphic-render",
        json!({ "project": p, "item": id, "dry_run": true }),
    );
    assert_eq!(dry["status"], "missing");
    assert_eq!(dry["path"], path16.as_str());
    assert_eq!(dry["checks"], Value::Null);
    assert!(!Path::new(&path16).exists());
    let drawn = ok("graphic-render", json!({ "project": p, "item": id }));
    assert_eq!(drawn["status"], "drawn");
    assert_eq!(
        (drawn["width"].as_u64(), drawn["frames"].as_u64()),
        (Some(1920), Some(90))
    );
    let checks = drawn["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 5, "{checks:?}");
    assert!(checks.iter().all(|c| c["passed"] == true), "{checks:?}");
    assert!(Path::new(&path16).is_file());
    assert_eq!(
        ok("graphic-render", json!({ "project": p, "id": id }))["status"],
        "ready"
    );
    assert_eq!(
        graphics(&ok("timeline", json!({ "project": p })))[0]["render"]["status"],
        "ready"
    );

    let changed = ok(
        "graphic",
        json!({ "project": p, "item": id, "layout": "title", "main": "Growth", "apply": true }),
    );
    assert_eq!(changed["item"], id.as_str());
    let g = &graphics(&ok("timeline", json!({ "project": p })))[0];
    assert_eq!(g["graphic"]["layout"], "title");
    assert_ne!(g["render"]["path"], path16.as_str(), "new text, new render");
    assert_eq!(g["render"]["status"], "missing");

    ok(
        "place",
        json!({ "project": p, "move": id, "at": 4.0, "apply": true }),
    );
    let g = &graphics(&ok("timeline", json!({ "project": p })))[0];
    assert_eq!(g["out_start"], 4.0);
    assert_eq!(
        fails(
            "transform",
            json!({ "project": p, "item": id, "scale": 50 })
        )
        .0,
        "invalid_input"
    );
    let deleted = ok("delete", json!({ "project": p, "item": id, "apply": true }));
    assert!(deleted["proposal"]["reason"]
        .as_str()
        .unwrap()
        .contains("title"));
    assert!(graphics(&ok("timeline", json!({ "project": p }))).is_empty());
}

#[test]
fn a_new_style_restyles_graphics_so_they_are_drawn_again() {
    let p = project("style");
    let shown = ok("graphics-style", json!({ "project": p }));
    assert_eq!(shown["graphics_style"]["id"], "editorial");
    assert_eq!(
        shown["graphics_style"]["look"]["display"]["family"],
        "Instrument Serif"
    );
    let placed = ok(
        "graphic",
        json!({ "project": p, "at": 1.0, "layout": "stat", "main": "40%", "apply": true }),
    );
    let id = placed["item"].as_str().unwrap().to_string();
    let path = ok(
        "graphic-render",
        json!({ "project": p, "item": id, "dry_run": true }),
    )["path"]
        .as_str()
        .unwrap()
        .to_string();
    fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
    fs::write(&path, b"rendered").unwrap();
    assert_eq!(
        graphics(&ok("timeline", json!({ "project": p })))[0]["render"]["status"],
        "ready"
    );

    let style = ok(
        "graphics-style",
        json!({ "project": p, "style": "punchy", "reason": "A fast, bold video", "apply": true }),
    );
    assert_eq!(
        style["proposal"]["operation"],
        json!({"type": "set_graphics_style", "style": "punchy"})
    );
    let look = &style["graphics_style"]["look"];
    assert_eq!(style["graphics_style"]["name"], "Bold and fast");
    assert_eq!(look["display"]["weight"], 800.0);
    assert_eq!(look["accent"], "#ffd60a");
    for key in ["text", "ink", "surface", "radius", "ease", "speed"] {
        assert!(look.get(key).is_some(), "{key}");
    }
    let timeline = ok("timeline", json!({ "project": p }));
    assert_eq!(timeline["graphics_style"]["id"], "punchy");
    let render = &graphics(&timeline)[0]["render"];
    assert_eq!(render["status"], "missing");
    assert_ne!(render["path"], path.as_str());

    ok("undo", json!({ "project": p }));
    assert_eq!(
        graphics(&ok("timeline", json!({ "project": p })))[0]["render"]["status"],
        "ready"
    );
}

fn png_size(path: &Value) -> (u32, u32) {
    let bytes = fs::read(path.as_str().unwrap()).unwrap();
    assert_eq!(&bytes[1..4], b"PNG", "{path}");
    let at = |i: usize| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap());
    (at(16), at(20))
}

fn modified(path: &Value) -> std::time::SystemTime {
    fs::metadata(path.as_str().unwrap())
        .unwrap()
        .modified()
        .unwrap()
}

#[test]
fn previews_are_small_pictures_of_the_frames_export_draws() {
    let p = project("preview");
    let placed = ok(
        "graphic",
        json!({ "project": p, "at": 1.0, "layout": "stat", "main": "40%", "small": "growth in a year", "seconds": 2.0, "apply": true }),
    );
    let id = placed["item"].as_str().unwrap().to_string();

    let all = ok(
        "graphic-preview",
        json!({ "project": p, "item": id, "size": 480 }),
    );
    assert_eq!((&all["item"], &all["target"]), (&json!(id), &json!("16x9")));
    assert_eq!(
        (&all["width"], &all["height"], &all["fps"]),
        (&json!(480), &json!(270), &json!(30))
    );
    let frames = all["frames"].as_array().unwrap().clone();
    assert_eq!(frames.len(), 60, "2 s at the edit's 30 fps");
    for f in &frames {
        assert_eq!(png_size(f), (480, 270));
    }
    // It starts clear (a picture of nothing is small), and everything is
    // on screen at `shown`.
    let shown = all["shown"].as_u64().unwrap() as usize;
    assert!(shown > 30 && shown < 60, "{shown}");
    let bytes = |v: &Value| fs::read(v.as_str().unwrap()).unwrap();
    assert!(bytes(&frames[0]).len() * 2 < bytes(&frames[shown]).len());

    let still = ok(
        "graphic-preview",
        json!({ "project": p, "item": id, "size": 480, "still": true }),
    );
    assert_eq!(still["still"], true);
    assert!(still.get("shown").is_none());
    assert_eq!(bytes(&still["frames"][0]), bytes(&frames[shown]));
    let before = modified(&frames[0]);
    let again = ok(
        "graphic-preview",
        json!({ "project": p, "item": id, "size": 480 }),
    );
    assert_eq!(again["frames"], json!(frames));
    assert_eq!(modified(&frames[0]), before);

    let early = ok(
        "graphic-preview",
        json!({ "project": p, "item": id, "size": 480, "still": true, "at": 0.5 }),
    );
    assert_eq!(bytes(&early["frames"][0]), bytes(&frames[15]));
    assert_ne!(early["frames"][0], still["frames"][0]);
    for (more, why) in [
        (json!({ "at": 0.5 }), "of a --still"),
        (json!({ "at": 9.0, "still": true }), "0 to 2 seconds"),
    ] {
        let mut args = json!({ "project": p, "item": id });
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let (code, message) = fails("graphic-preview", args);
        assert_eq!(code, "invalid_input");
        assert!(message.contains(why), "{message}");
    }

    let unplaced = ok(
        "graphic-preview",
        json!({ "project": p, "layout": "quote", "main": "Simple things, done well.", "small": "Ada", "still": true }),
    );
    assert!(unplaced.get("item").is_none());
    assert_eq!(png_size(&unplaced["frames"][0]), (960, 540));

    ok(
        "graphics-style",
        json!({ "project": p, "style": "punchy", "apply": true }),
    );
    let punchy = ok(
        "graphic-preview",
        json!({ "project": p, "item": id, "size": 480 }),
    );
    assert_ne!(punchy["frames"][0], frames[0]);
    assert!(!Path::new(frames[0].as_str().unwrap()).exists());
    assert!(
        Path::new(still["frames"][0].as_str().unwrap()).exists(),
        "stills stay"
    );

    for (args, code) in [
        (
            json!({ "project": p, "item": id, "main": "Hi" }),
            "invalid_input",
        ),
        (json!({ "project": p }), "invalid_input"),
        (
            json!({ "project": p, "item": id, "size": 10 }),
            "invalid_input",
        ),
        (json!({ "project": p, "item": "p99" }), "not_found"),
        (
            json!({ "project": p, "item": id, "target": "2x1" }),
            "invalid_input",
        ),
    ] {
        assert_eq!(fails("graphic-preview", args.clone()).0, code, "{args}");
    }
}

fn pixel(file: &str, t: f64, (x, y): (u32, u32)) -> [u8; 3] {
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
        // 2 × 2: a 4:2:0 picture can't be cropped to one pixel.
        .args([
            "-frames:v",
            "1",
            "-vf",
            &format!("crop=2:2:{x}:{y}"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output()
        .unwrap();
    assert_eq!(out.stdout.len(), 12, "a pixel of {file} at {t}");
    [out.stdout[0], out.stdout[1], out.stdout[2]]
}

fn is_plate(c: [u8; 3]) -> bool {
    c.iter().all(|v| *v < 70)
}

/// No seeking: FFmpeg reads nothing from a still it's asked to seek in.
fn picture_pixel(file: &str, (x, y): (u32, u32)) -> [u8; 3] {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i", file])
        .args(["-frames:v", "1", "-vf", &format!("crop=2:2:{x}:{y}")])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    assert_eq!(out.stdout.len(), 12, "a pixel of {file}");
    [out.stdout[0], out.stdout[1], out.stdout[2]]
}

fn rgb(hex: &Value) -> [u8; 3] {
    let h = hex.as_str().unwrap();
    let at = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap();
    [at(1), at(3), at(5)]
}

#[test]
fn a_look_made_for_the_video_takes_its_colours_from_its_frames() {
    // Grey footage has no colour cast: amber, on a dark grey plate.
    let grey = project("look-grey");
    let made = ok(
        "graphics-style",
        json!({ "project": grey, "style": "video", "apply": true }),
    );
    let style = &made["graphics_style"];
    assert_eq!(
        (&style["id"], &style["name"]),
        (&json!("video"), &json!("Made for this video"))
    );
    let parts = &style["parts"];
    assert_eq!(
        (&parts["type"], &parts["motion"], &parts["accent"]),
        (&json!("sans"), &json!("smooth"), &json!("#f0a645"))
    );
    let [r, g, b] = rgb(&parts["surface"]);
    assert!(
        r.max(g).max(b) < 40 && r.max(g).max(b) - r.min(g).min(b) < 4,
        "{parts}"
    );
    assert!(rgb(&parts["ink"]).iter().all(|c| *c > 230), "{parts}");
    assert_eq!(style["look"]["display"]["family"], "Geist");
    assert_eq!(
        made["proposal"]["summary"],
        "Graphics style: Made for this video (sans type, smooth motion, accent #f0a645)"
    );
    assert_eq!(style["look"]["ground"], "gradient");

    let serif = ok(
        "graphics-style",
        json!({ "project": grey, "style": "video", "type": "serif", "motion": "calm", "apply": true }),
    );
    let parts = &serif["graphics_style"]["parts"];
    assert_eq!(
        (&parts["type"], &parts["motion"], &parts["accent"]),
        (&json!("serif"), &json!("calm"), &json!("#f0a645"))
    );
    assert_eq!(
        serif["graphics_style"]["look"]["display"]["family"],
        "Instrument Serif"
    );
    let blue = ok(
        "graphics-style",
        json!({ "project": grey, "accent": "#3366ff", "apply": true }),
    );
    assert_eq!(
        (
            &blue["graphics_style"]["parts"]["type"],
            &blue["graphics_style"]["parts"]["accent"]
        ),
        (&json!("serif"), &json!("#3366ff"))
    );
    let back = ok(
        "graphics-style",
        json!({ "project": grey, "accent": "video", "apply": true }),
    );
    assert_eq!(back["graphics_style"]["parts"]["accent"], "#f0a645");
    let timeline = ok("timeline", json!({ "project": grey }));
    assert_eq!(timeline["graphics_style"]["parts"]["type"], "serif");

    let ground = |args: Value| {
        let out = ok("graphics-style", args);
        let look = &out["graphics_style"]["look"];
        (
            out["graphics_style"]["id"].as_str().unwrap().to_string(),
            look.get("ground")
                .map_or("flat".into(), |g| g.as_str().unwrap().to_string()),
            out["proposal"]["summary"].clone(),
        )
    };
    let (id, g, summary) = ground(json!({ "project": grey, "ground": "contour", "apply": true }));
    assert_eq!((id.as_str(), g.as_str()), ("video", "contour"));
    assert!(
        summary.as_str().unwrap().ends_with(", contour ground"),
        "{summary}"
    );
    let (_, g, _) = ground(json!({ "project": grey, "accent": "#3366ff", "apply": true }));
    assert_eq!(g, "contour");
    let (id, g, _) =
        ground(json!({ "project": grey, "style": "clean", "ground": "rays", "apply": true }));
    assert_eq!((id.as_str(), g.as_str()), ("clean", "rays"));
    let (id, g, _) = ground(json!({ "project": grey, "ground": "flat", "apply": true }));
    assert_eq!((id.as_str(), g.as_str()), ("clean", "flat"));
    let (id, g, _) = ground(json!({ "project": grey, "style": "editorial", "apply": true }));
    assert_eq!((id.as_str(), g.as_str()), ("editorial", "paper"));
    assert_eq!(
        ok("graphics-style", json!({ "project": grey }))["graphics_style"]["look"]["ground"],
        "paper"
    );
    for args in [
        json!({ "project": grey, "style": "punchy", "type": "bold" }),
        json!({ "project": grey, "accent": "blue" }),
        json!({ "project": grey, "type": "comic" }),
        json!({ "project": grey, "ground": "marble" }),
    ] {
        assert_eq!(
            fails("graphics-style", args.clone()).0,
            "invalid_input",
            "{args}"
        );
    }

    // Warm footage gets a cool accent and a plate tinted warm, like its
    // shadows; cool footage the other way round.
    let warm = project_in("look-warm", "0xc08048");
    let parts = ok(
        "graphics-style",
        json!({ "project": warm, "style": "video" }),
    )["graphics_style"]["parts"]
        .clone();
    assert!(
        ["#72a6ff", "#45d1e3"].contains(&parts["accent"].as_str().unwrap()),
        "{parts}"
    );
    let [r, _, b] = rgb(&parts["surface"]);
    assert!(r > b, "{parts}");
    let cool = project_in("look-cool", "0x3c6e8c");
    let parts = ok(
        "graphics-style",
        json!({ "project": cool, "style": "video" }),
    )["graphics_style"]["parts"]
        .clone();
    assert!(
        ["#f0a645", "#ff8a66"].contains(&parts["accent"].as_str().unwrap()),
        "{parts}"
    );
    let [r, _, b] = rgb(&parts["surface"]);
    assert!(b > r, "{parts}");
}

#[test]
fn a_videos_first_graphic_comes_with_a_look_made_for_it() {
    let p = project("first-look");
    let dry = ok(
        "graphic",
        json!({ "project": p, "at": 1.0, "layout": "stat", "main": "40%", "dry_run": true }),
    );
    assert_eq!(dry["graphics_style"]["id"], "video");
    assert_eq!(
        ok("proposals", json!({ "project": p }))["proposals"],
        json!([])
    );

    let first = ok(
        "graphic",
        json!({ "project": p, "at": 1.0, "layout": "stat", "main": "40%", "apply": true }),
    );
    assert_eq!(first["item"], "p2");
    assert_eq!(first["graphics_style"]["id"], "video");
    assert_eq!(first["graphics_style"]["parts"]["type"], "sans");
    assert_eq!(first["notes"][0]["kind"], "look");
    let text = first["notes"][0]["text"].as_str().unwrap();
    assert!(text.contains("p1 proposes one made for it"), "{text}");
    assert_eq!(
        ok("timeline", json!({ "project": p }))["graphics_style"]["id"],
        "video"
    );
    let second = ok(
        "graphic",
        json!({ "project": p, "at": 5.0, "layout": "title", "main": "Saved every month", "apply": true }),
    );
    assert!(second.get("graphics_style").is_none(), "{second}");
    assert!(second.get("notes").is_none(), "{second}");

    let q = project("first-look-rejected");
    let waiting = ok("graphic", json!({ "project": q, "at": 1.0, "main": "Hi" }));
    assert_eq!(waiting["proposal"]["status"], "proposed");
    ok("reject", json!({ "project": q, "ids": ["p1"] }));
    ok("apply", json!({ "project": q, "ids": ["p2"] }));
    let again = ok(
        "graphic",
        json!({ "project": q, "at": 5.0, "main": "Again", "apply": true }),
    );
    assert!(again.get("graphics_style").is_none(), "{again}");
    assert_eq!(
        ok("timeline", json!({ "project": q }))["graphics_style"]["id"],
        "editorial"
    );
}

fn note_kinds(result: &Value) -> Vec<String> {
    let mut kinds: Vec<String> = result["notes"]
        .as_array()
        .map(|n| {
            n.iter()
                .map(|x| x["kind"].as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default();
    kinds.sort();
    kinds
}

#[test]
fn graphics_that_say_the_voice_or_crowd_together_get_notes() {
    let p = project("notes");
    let graphic = |at: f64, layout: &str, main: &str, small: &str| {
        ok(
            "graphic",
            json!({ "project": p, "at": at, "layout": layout, "main": main, "small": small, "seconds": 1.5, "apply": true }),
        )
    };
    // "Today we grew 40% in a year." is said from 0.05 s to 3.4 s.
    let says = graphic(1.5, "title", "40% in a year", "");
    assert_eq!(note_kinds(&says), ["look", "says_voice"]);
    let text = says["notes"][1]["text"].as_str().unwrap();
    assert!(text.contains("shows \"40% in a year\""), "{text}");
    let adds = graphic(4.0, "stat", "$60,000", "a year saved");
    assert!(adds.get("notes").is_none(), "{adds}");
    let read = graphic(5.6, "quote", "We also saved $5,000 every month.", "");
    assert!(read.get("notes").is_none(), "{read}");

    graphic(7.2, "title", "Small team", "");
    graphic(8.0, "title", "Real numbers", "");
    let third = graphic(8.8, "title", "Next steps", "");
    assert_eq!(note_kinds(&third), ["same_layout", "too_many"], "{third}");
    let row = third["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["kind"] == "same_layout")
        .unwrap()
        .clone();
    assert_eq!(row["items"].as_array().map(Vec::len), Some(3), "{row}");
    assert!(
        row["text"]
            .as_str()
            .unwrap()
            .starts_with("3 title graphics in a row"),
        "{row}"
    );

    let q = project("notes-no-look");
    ok("graphic", json!({ "project": q, "at": 1.0, "main": "Hi" }));
    ok("reject", json!({ "project": q, "ids": ["p1"] }));
    let plain = ok(
        "graphic",
        json!({ "project": q, "at": 5.0, "main": "Again", "apply": true }),
    );
    assert_eq!(note_kinds(&plain), ["no_look"], "{plain}");
}

#[test]
fn captions_step_aside_while_a_phrase_graphic_shows_their_words() {
    let p = project("phrase-aside");
    let cues = || {
        ok("timeline", json!({ "project": p, "target": "9x16" }))["captions"]["cues"]
            .as_array()
            .unwrap()
            .clone()
    };
    let aside = |cues: &[Value]| -> Vec<String> {
        cues.iter()
            .filter(|c| c["under_graphic"] == true)
            .map(|c| c["text"].as_str().unwrap().to_string())
            .collect()
    };
    assert!(aside(&cues()).is_empty());
    // "Today we grew 40% in a year." is said from 0.05 s to 3.4 s.
    ok(
        "graphic",
        json!({ "project": p, "at": 0.5, "layout": "phrase", "main": "grew 40%", "seconds": 2.0, "apply": true }),
    );
    let all = cues();
    let hidden = aside(&all);
    assert_eq!(hidden.len(), 1, "{all:?}");
    assert!(hidden[0].contains("grew 40%"), "{hidden:?}");
    assert!(all.iter().any(|c| c["under_graphic"].is_null()));
}

/// How much of a picture is drawn: its mean alpha, 0 to 255.
fn drawn_share(file: &str) -> f64 {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i", file])
        .args([
            "-vf",
            "alphaextract,format=gray,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-",
        ])
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    text.split("YAVG=")
        .nth(1)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or_else(|| panic!("the alpha of {file}: {text}"))
}

fn drawn_at(p: &str, item: &str) -> impl Fn(f64) -> f64 {
    let preview = ok(
        "graphic-preview",
        json!({ "project": p, "item": item, "size": 480 }),
    );
    let fps = preview["fps"].as_f64().unwrap();
    let frames: Vec<String> = preview["frames"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap().to_string())
        .collect();
    move |t: f64| drawn_share(&frames[(t * fps).round() as usize])
}

#[test]
fn a_key_phrases_words_come_up_as_theyre_said_even_after_a_cut() {
    let p = project("phrase");
    // "we grew 40%" is said at 0.55, 1.05 and 1.55 s: 0.15, 0.65 and 1.15 s
    // into a phrase that starts at 0.4.
    let placed = ok(
        "graphic",
        json!({ "project": p, "at": 0.4, "layout": "phrase", "main": "we grew 40%", "small": "40%", "seconds": 3, "apply": true }),
    );
    let id = placed["item"].as_str().unwrap().to_string();
    let before = drawn_at(&p, &id);
    let (one, two, all) = (before(0.5), before(1.0), before(1.9));
    assert!(one > 0.0 && one < two && two < all, "{one} {two} {all}");

    // Cut "grew": "40%" is said half a second sooner, so it comes up sooner.
    ok(
        "cut",
        json!({ "project": p, "words": "m1.w2", "apply": true }),
    );
    let after = drawn_at(&p, &id);
    assert!(after(1.0) > two, "{} vs {two}", after(1.0));

    let (code, message) = fails(
        "graphic",
        json!({ "project": p, "at": 3.0, "layout": "phrase", "main": "a lot", "small": "plenty" }),
    );
    assert_eq!(code, "invalid_input");
    assert!(message.contains("\"plenty\" isn't in"), "{message}");
}

#[test]
fn a_drawing_is_placed_from_its_parts_and_given_back_to_change() {
    let p = project("drawing");
    let drawing = json!({ "parts": [
        { "rect": [200, 300, 600, 300], "radius": 24, "fill": "accent" },
        { "text": "Forty percent", "xy": [500, 450], "size": 60 },
    ]});
    let unplaced = ok(
        "graphic-preview",
        json!({ "project": p, "layout": "drawing", "drawing": drawing, "still": true }),
    );
    assert_eq!(png_size(&unplaced["frames"][0]), (960, 540));

    let placed = ok(
        "graphic",
        json!({ "project": p, "at": 0.4, "layout": "drawing", "drawing": drawing, "seconds": 3, "apply": true }),
    );
    assert_eq!(placed["warnings"], Value::Null);
    let id = placed["item"].as_str().unwrap().to_string();
    let g = &graphics(&ok("timeline", json!({ "project": p })))[0];
    assert_eq!(g["graphic"]["layout"], "drawing");
    assert_eq!(g["graphic"]["drawing"]["parts"][1]["text"], "Forty percent");
    let look = ok(
        "graphic-preview",
        json!({ "project": p, "item": id, "still": true }),
    );
    assert_eq!(look["stills"].as_array().unwrap().len(), 2);

    let wider = json!({ "parts": [{ "rect": [100.0, 300.0, 900.0, 300.0], "stroke": "ink" }] });
    ok(
        "graphic",
        json!({ "project": p, "item": id, "drawing": wider, "apply": true }),
    );
    let g = &graphics(&ok("timeline", json!({ "project": p })))[0];
    assert_eq!(g["id"], json!(id));
    assert_eq!(g["graphic"]["drawing"], wider);

    for (bad, why) in [
        (json!({ "layout": "drawing" }), "needs --drawing"),
        (
            json!({ "layout": "drawing", "drawing": { "parts": [{ "rect": [0, 0, 10, 10] }] } }),
            "part 1: give it a fill",
        ),
        (
            json!({ "layout": "drawing", "drawing": { "parts": [{ "rect": [0, 0, 10, 10], "colour": "ink" }] } }),
            "colour",
        ),
        (
            json!({ "layout": "title", "main": "Hi", "drawing": drawing }),
            "--layout drawing",
        ),
        (
            json!({ "layout": "drawing", "drawing": drawing, "main": "Hi" }),
            "no --main",
        ),
    ] {
        let mut args = bad.clone();
        args["project"] = json!(p);
        args["at"] = json!(5.0);
        let (code, message) = fails("graphic", args);
        assert_eq!(code, "invalid_input", "{bad}");
        assert!(message.contains(why), "{message}");
    }
}

#[test]
fn a_strip_shows_a_graphics_moments_and_a_sheet_shows_every_graphic() {
    let p = project("strip-sheet");
    let drawing = json!({ "parts": [{ "rect": [200, 300, 600, 300], "fill": "accent" }] });
    let first = ok(
        "graphic",
        json!({ "project": p, "at": 0.4, "layout": "drawing", "drawing": drawing, "seconds": 3, "apply": true }),
    );
    let second = ok(
        "graphic",
        json!({ "project": p, "at": 5.0, "layout": "title", "main": "Ship it", "seconds": 3, "apply": true }),
    );
    let looked = ok(
        "graphic-preview",
        json!({ "project": p, "item": first["item"], "still": true, "strip": true }),
    );
    let strip = &looked["strip"];
    assert_eq!(strip["times"].as_array().unwrap().len(), 8, "{looked}");
    assert_eq!(strip["footage"], false);
    assert_eq!(png_size(&strip["path"]), (1640, 474));

    let sheet = ok("graphic-preview", json!({ "project": p, "sheet": true }));
    assert_eq!(
        sheet["sheet"]["items"],
        json!([first["item"], second["item"]]),
        "in the order they play"
    );
    assert_eq!(
        png_size(&sheet["sheet"]["path"]),
        (2 * 480 + 3 * 12, 270 + 2 * 12)
    );
    let (code, _) = fails(
        "graphic-preview",
        json!({ "project": p, "sheet": true, "item": first["item"] }),
    );
    assert_eq!(code, "invalid_input");
}

#[test]
fn a_drawings_picture_is_a_projects_still_or_a_file_from_its_folder() {
    let p = project("drawing-picture");
    let shot = Path::new(&p).join("shot.jpg");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=0x00c000:size=320x180",
        "-frames:v",
        "1",
        &shot.to_string_lossy(),
    ]);
    ok("add", json!({ "project": p, "paths": [shot] }));
    let look = |image: &str| {
        let drawing =
            json!({ "parts": [{ "image": image, "rect": [480, 270, 960, 540], "radius": 30 }] });
        ok(
            "graphic-preview",
            json!({ "project": p, "layout": "drawing", "drawing": drawing, "still": true }),
        )
    };
    for given in ["m2", "shot.jpg"] {
        let still = look(given);
        let [r, g, b] = picture_pixel(still["frames"][0].as_str().unwrap(), (478, 268));
        assert!(g > 150 && r < 60 && b < 60, "{given}: {r},{g},{b}");
    }
    let bad = |image: &str| {
        let drawing = json!({ "parts": [{ "image": image, "rect": [0, 0, 100, 100] }] });
        fails(
            "graphic",
            json!({ "project": p, "at": 0.4, "layout": "drawing", "drawing": drawing, "apply": true }),
        )
    };
    let (code, why) = bad("gone.png");
    assert_eq!(code, "not_found", "{why}");
    assert!(why.starts_with("part 1: there's no picture at"), "{why}");
    let (code, why) = bad("m1");
    assert_eq!(code, "invalid_input", "{why}");
    assert!(why.contains("isn't a picture"), "{why}");
}

#[test]
fn a_drawings_parts_come_in_as_their_words_are_said_even_after_a_cut() {
    let p = project("drawing-words");
    // "grew" and "40%" are said at 1.05 and 1.55 s: 0.65 and 1.15 s into a
    // drawing that starts at 0.4.
    let block = |x: i32, on: &str| json!({ "rect": [x, 300, 400, 400], "fill": "ink", "enter": "cut", "on": on });
    let placed = ok(
        "graphic",
        json!({ "project": p, "at": 0.4, "layout": "drawing", "seconds": 3, "apply": true,
            "drawing": { "parts": [block(200, "grew"), block(1200, "40%")] } }),
    );
    assert_eq!(placed["warnings"], Value::Null);
    let id = placed["item"].as_str().unwrap().to_string();
    let before = drawn_at(&p, &id);
    let (none, one, both) = (before(0.5), before(0.9), before(1.5));
    assert!(
        none == 0.0 && one > 0.0 && both > one * 1.8,
        "{none} {one} {both}"
    );

    ok(
        "cut",
        json!({ "project": p, "words": "m1.w2", "apply": true }),
    );
    let after = drawn_at(&p, &id);
    assert!(
        after(0.5) > 0.0 && after(0.9) > one * 1.8,
        "{} {}",
        after(0.5),
        after(0.9)
    );

    let unsaid = ok(
        "graphic",
        json!({ "project": p, "at": 5.0, "layout": "drawing", "seconds": 2,
            "drawing": { "parts": [block(200, "banana")] } }),
    );
    let warning = unsaid["warnings"][0].as_str().unwrap();
    assert!(warning.contains("\"banana\""), "{warning}");
}

#[test]
fn a_drawings_own_step_waits_for_its_word_and_a_link_follows_its_parts() {
    let p = project("drawing-own-step");
    let drawing = json!({ "parts": [
            { "id": "a", "node": "Before", "fill": "ink", "enter": "cut" },
            { "id": "b", "node": "After", "fill": "ink", "enter": "cut" },
            { "row": ["a", "b"], "gap": 400, "every": 0 },
            { "link": ["a", "b"], "arrow": true, "at": 0, "enter": "cut" }],
        "then": [{ "on": "40%", "over": 0.1, "except": ["a"], "opacity": 0 }] });
    let placed = ok(
        "graphic",
        json!({ "project": p, "at": 0.4, "layout": "drawing", "seconds": 3, "apply": true, "drawing": drawing }),
    );
    assert_eq!(placed["warnings"], Value::Null);
    let id = placed["item"].as_str().unwrap().to_string();
    let drawn = drawn_at(&p, &id);
    let (all, spot) = (drawn(0.9), drawn(1.5));
    assert!(spot > 0.0 && all > spot * 1.8, "{all} {spot}");

    let unsaid = ok(
        "graphic",
        json!({ "project": p, "at": 5.0, "layout": "drawing", "seconds": 2,
            "drawing": { "parts": [{ "id": "a", "node": "A", "xy": [500, 500] }],
                "then": [{ "on": "banana", "opacity": 0 }] } }),
    );
    let warning = unsaid["warnings"][0].as_str().unwrap();
    assert!(warning.contains("\"banana\""), "{warning}");

    let (code, message) = fails(
        "graphic",
        json!({ "project": p, "at": 5.0, "layout": "drawing",
            "drawing": { "parts": [{ "link": ["a", "nobody"] }, { "id": "a", "node": "A", "xy": [500, 500] }] } }),
    );
    assert_eq!(code, "invalid_input");
    assert!(
        message.contains("part 1") && message.contains("\"nobody\""),
        "{message}"
    );
}

#[test]
fn a_lists_points_come_up_as_theyre_said() {
    let p = project("list");
    // "saved", "every" and "Thanks" are said at 6.55, 7.55 and 8.55 s.
    let placed = ok(
        "graphic",
        json!({ "project": p, "at": 5.9, "layout": "list", "main": "Saved; Every month; Thanks", "small": "Three things", "seconds": 4, "apply": true }),
    );
    assert_eq!(
        placed["proposal"]["summary"]
            .as_str()
            .map(|s| s.contains("list")),
        Some(true),
        "{placed}"
    );
    let id = placed["item"].as_str().unwrap().to_string();
    let at = drawn_at(&p, &id);
    // 0.65, 1.65 and 2.65 s in: each point takes its row as it's said, and
    // not before.
    let (one, two, three) = (at(1.5), at(2.1), at(3.3));
    assert!(two - one > 2.0 && three - two > 2.0, "{one} {two} {three}");

    for main in ["Just one", "a; b; c; d; e; f; g"] {
        let (code, message) = fails(
            "graphic",
            json!({ "project": p, "at": 1.0, "layout": "list", "main": main }),
        );
        assert_eq!(code, "invalid_input");
        assert!(message.contains("2 to 6 points"), "{message}");
    }
}

#[test]
fn a_mark_highlights_a_box_of_a_picture_where_it_lands_in_each_format() {
    let p = project("mark");
    // A white still, as a screenshot would be, placed on V2 from 1 s to 5 s.
    let still = Path::new(&p).join("screen.png");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=white:size=640x360",
        "-frames:v",
        "1",
        &still.to_string_lossy(),
    ]);
    ok("add", json!({ "project": p, "paths": [still] }));
    let placed = ok(
        "place",
        json!({ "project": p, "media": "m2", "track": "v2", "at": 1.0, "length": 4.0, "apply": true }),
    );
    let picture = placed["proposal"]["id"].as_str().unwrap().to_string();
    let marked = ok(
        "graphic",
        json!({ "project": p, "layout": "mark", "on": picture, "box": "0.25,0.5,0.5,0.1", "apply": true }),
    );
    let id = marked["item"].as_str().unwrap().to_string();

    let timeline = ok("timeline", json!({ "project": p }));
    let item = graphics(&timeline)
        .into_iter()
        .find(|g| g["id"] == id.as_str())
        .unwrap();
    assert_eq!(
        (
            item["track"].as_str(),
            item["out_start"].as_f64(),
            item["length"].as_f64()
        ),
        (Some("v3"), Some(1.0), Some(4.0)),
        "{item}"
    );
    assert_eq!(item["graphic"]["on"], picture.as_str());
    assert_eq!(item["graphic"]["box"], json!([0.25, 0.5, 0.5, 0.1]));

    // Seen on its picture: the box is tinted where it lands in each format
    // (across the whole width of the phone's frame, which crops the
    // picture's sides), and the rest of the picture is untouched.
    let preview = ok(
        "graphic-preview",
        json!({ "project": p, "item": id, "still": true }),
    );
    let stills = preview["stills"].as_array().unwrap();
    let still_of = |target: &str| {
        stills.iter().find(|s| s["target"] == target).unwrap()["path"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let white = |c: [u8; 3]| c.iter().all(|v| *v > 235);
    let wide = still_of("16x9");
    assert!(!white(picture_pixel(&wide, (320, 196))), "in the box");
    assert!(white(picture_pixel(&wide, (100, 196))), "beside it");
    assert!(white(picture_pixel(&wide, (320, 100))), "above it");
    let tall = still_of("9x16");
    assert!(!white(picture_pixel(&tall, (30, 350))), "in the box");
    assert!(white(picture_pixel(&tall, (180, 250))), "above it");

    let next = ok(
        "graphic",
        json!({ "project": p, "layout": "mark", "on": picture, "box": "0.25,0.2,0.5,0.1", "at": 3.0, "apply": true }),
    );
    let next = next["item"].as_str().unwrap().to_string();
    let timeline = ok("timeline", json!({ "project": p }));
    let span = |id: &str| {
        let g = graphics(&timeline)
            .into_iter()
            .find(|g| g["id"] == id)
            .unwrap();
        (
            g["track"].as_str().map(String::from),
            g["out_start"].as_f64(),
            g["out_end"].as_f64(),
        )
    };
    assert_eq!(span(&id), (Some("v3".into()), Some(1.0), Some(3.0)));
    assert_eq!(span(&next), (Some("v3".into()), Some(3.0), Some(5.0)));

    for (args, says) in [
        (
            json!({ "box": "0.8,0.5,0.5,0.1", "on": picture }),
            "isn't a box",
        ),
        (
            json!({ "box": "0.1,0.1,0.2" , "on": picture }),
            "isn't a box",
        ),
        (
            json!({ "box": "0.1,0.1,0.2,0.2", "on": id }),
            "isn't a picture",
        ),
        (json!({ "on": picture }), "needs --on"),
    ] {
        let mut args = args;
        args["project"] = json!(p);
        args["layout"] = json!("mark");
        let (code, message) = fails("graphic", args);
        assert_eq!(code, "invalid_input");
        assert!(message.contains(says), "{message}");
    }
}

fn jpeg_size(path: &Value) -> (u32, u32) {
    let bytes = fs::read(path.as_str().unwrap()).unwrap();
    assert_eq!(&bytes[..2], [0xff, 0xd8], "{path} is a JPEG");
    let at = bytes
        .windows(2)
        .position(|w| w[0] == 0xff && (0xc0..=0xc2).contains(&w[1]))
        .expect("a start-of-frame marker");
    let n = |i: usize| u16::from_be_bytes([bytes[at + i], bytes[at + i + 1]]) as u32;
    (n(7), n(5))
}

#[test]
fn an_agent_sees_a_graphic_over_the_video_in_each_format() {
    let p = project("over");
    let placed = ok(
        "graphic",
        json!({ "project": p, "at": 1.0, "layout": "stat", "main": "40%", "small": "growth in a year", "seconds": 2.0, "apply": true }),
    );
    let id = placed["item"].as_str().unwrap().to_string();
    let still = ok(
        "graphic-preview",
        json!({ "project": p, "item": id, "still": true }),
    );
    assert_eq!(still["stills_allowed"], true);
    let stills = still["stills"].as_array().unwrap();
    let targets: Vec<&str> = stills
        .iter()
        .map(|s| s["target"].as_str().unwrap())
        .collect();
    assert_eq!(targets, ["16x9", "9x16"]);
    // The grey shot shows around the stat's dark plate, which sits on the
    // left, low in the tall frame (sampled in its padding, left of the text).
    for (s, size, plate) in [
        (&stills[0], (640, 360), (50, 132)),
        (&stills[1], (360, 640), (38, 362)),
    ] {
        assert_eq!(jpeg_size(&s["path"]), size, "{s}");
        let file = s["path"].as_str().unwrap();
        let corner = picture_pixel(file, (size.0 - 12, 10));
        assert!(
            corner.iter().all(|v| (100..=160).contains(v)),
            "{s}: the video shows: {corner:?}"
        );
        assert!(is_plate(picture_pixel(file, plate)), "{s}: the plate");
    }

    let waiting = ok(
        "graphic",
        json!({ "project": p, "at": 5.0, "layout": "title", "main": "Saved every month" }),
    );
    assert_eq!(waiting["proposal"]["status"], "proposed");
    let wid = waiting["item"].as_str().unwrap();
    let seen = ok(
        "graphic-preview",
        json!({ "project": p, "item": wid, "still": true }),
    );
    assert_eq!(seen["stills"].as_array().map(Vec::len), Some(2));

    let unplaced = ok(
        "graphic-preview",
        json!({ "project": p, "layout": "title", "main": "Hi", "still": true }),
    );
    assert!(unplaced.get("stills").is_none());
}

#[test]
fn renders_draw_the_graphics_they_need_or_leave_them_out() {
    let p = project("composite");
    ok(
        "graphic",
        json!({ "project": p, "at": 2.0, "layout": "stat", "main": "40%", "small": "growth", "seconds": 3, "apply": true }),
    );
    let out = Path::new(&p)
        .join("preview.mp4")
        .to_string_lossy()
        .to_string();
    // In the stat's plate, left of its number, at half size (the preview's).
    let inside = (75, 270);

    let skipped = ok(
        "render",
        json!({ "project": p, "out": out, "skip_graphics": true, "captions": "none" }),
    );
    assert_eq!(skipped["layers"], 0);
    assert!(skipped["warnings"][0]
        .as_str()
        .unwrap()
        .contains("left out"));
    assert!(!is_plate(pixel(&out, 3.0, inside)));
    assert!(!Path::new(&p).join(".denkocut/graphics/renders").exists());

    let report = ok(
        "render",
        json!({ "project": p, "out": out, "captions": "none" }),
    );
    assert_eq!(report["layers"], 1);
    assert!(report.get("warnings").is_none(), "{report}");
    assert!(
        is_plate(pixel(&out, 3.0, inside)),
        "{:?}",
        pixel(&out, 3.0, inside)
    );
    // Away from the plate the graphic is transparent: the grey shot shows.
    let outside = pixel(&out, 3.0, (800, 450));
    assert!(
        outside.iter().all(|c| (100..160).contains(c)),
        "{outside:?}"
    );
    assert!(!is_plate(pixel(&out, 1.0, inside)), "before the graphic");
    assert!(!is_plate(pixel(&out, 6.0, inside)), "after the graphic");
}

#[test]
fn each_shape_has_its_own_render() {
    let p = project("feed");
    let placed = ok(
        "graphic",
        json!({ "project": p, "at": 2.0, "layout": "stat", "main": "40%", "seconds": 3, "apply": true }),
    );
    let id = placed["item"].as_str().unwrap().to_string();
    let render = |target: &str| {
        ok(
            "graphic-render",
            json!({ "project": p, "item": id, "target": target, "dry_run": true }),
        )
    };
    let (wide, feed) = (render("16x9"), render("4:5"));
    assert_eq!(feed["target"], "4x5");
    assert_eq!(
        (feed["width"].as_u64(), feed["height"].as_u64()),
        (Some(1080), Some(1350))
    );
    assert_ne!(feed["path"], wide["path"], "each shape has its own render");
    let square = render("1:1");
    assert_eq!(
        (square["width"].as_u64(), square["height"].as_u64()),
        (Some(1080), Some(1080))
    );
    assert_ne!(square["path"], feed["path"]);
    let (code, text) = fails(
        "graphic-render",
        json!({ "project": p, "item": id, "target": "2x1" }),
    );
    assert_eq!(code, "invalid_input");
    assert!(text.contains("16x9, 9x16, 1x1, 4x5"), "{text}");

    let dry = ok(
        "export",
        json!({ "project": p, "preset": ["instagram-feed"], "dry_run": true }),
    );
    assert!(
        dry.to_string().contains(
            &*Path::new(feed["path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
        ),
        "{dry}"
    );
    assert!(!Path::new(feed["path"].as_str().unwrap()).exists());
}

#[test]
fn blending_changes_the_graphics_filters_and_checks_join_the_export() {
    let p = project("blend");
    ok(
        "grade",
        json!({ "project": p, "media": "m1", "temperature": 30, "grain": 40, "apply": true }),
    );
    let placed = ok(
        "graphic",
        json!({ "project": p, "at": 1.0, "layout": "quote", "main": "Ship it", "seconds": 2, "apply": true }),
    );
    let id = placed["item"].as_str().unwrap().to_string();
    let drawn = ok("graphic-render", json!({ "project": p, "item": id }));
    let mov = drawn["path"].as_str().unwrap().to_string();

    let graph = |blend: &str| -> String {
        ok(
            "graphic",
            json!({ "project": p, "item": id, "blend": blend, "apply": true }),
        );
        ok("render", json!({ "project": p, "captions": "none" }));
        let opts = RenderOptions {
            target: "16x9".into(),
            final_quality: false,
            high_quality: false,
            captions: CaptionsMode::None,
            output: None,
            output_dir: None,
            dry_run: true,
        };
        let project = Project::open(Path::new(&p)).unwrap();
        let plan = render(&Tools::locate(), &project, &opts, &|_| {}).unwrap();
        assert!(plan.ffmpeg_args.contains(&mov), "the render is an input");
        plan.graph
    };
    let plain = graph("none");
    let line = |g: &str| g.lines().find(|l| l.contains("[ov0]")).unwrap().to_string();
    assert!(line(&plain).contains("format=yuva420p"), "{plain}");
    assert!(!line(&plain).contains("crop=w="));
    let all = graph("grade,drift,grain");
    let ov = line(&all);
    assert!(
        ov.contains("lut3d=file=../cache/luts/"),
        "the shot's LUT: {ov}"
    );
    assert!(
        ov.contains("scale=1000:562,crop=w=960:h=540"),
        "drift at preview size: {ov}"
    );
    assert!(ov.contains("noise=c0s=12:"), "the shot's grain: {ov}");

    let checks = mov.replace(".mov", ".checks.json");
    fs::write(
        &checks,
        json!({"checks": [{"name": "text_inside_frame", "passed": true, "detail": "ok"}, {"name": "contrast", "passed": true, "detail": "7.1:1"}]}).to_string(),
    )
    .unwrap();
    let export = ok("export", json!({ "project": p, "captions": "none" }));
    let item = export["checks"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "graphics")
        .unwrap()
        .clone();
    assert_eq!(
        (item["passed"].as_bool(), item["severity"].as_str()),
        (Some(true), Some("error"))
    );
    let notes = export["checks"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "graphic_notes")
        .unwrap()
        .clone();
    assert_eq!(notes["severity"], "warning", "{notes}");
    assert_eq!(export["checks"]["passed"], true, "{}", export["checks"]);
    fs::write(
        &checks,
        json!({"checks": [{"name": "contrast", "passed": false, "detail": "2.1:1 on the light sky"}]}).to_string(),
    )
    .unwrap();
    let export = ok("export", json!({ "project": p, "captions": "none" }));
    assert_eq!(export["checks"]["passed"], false);
    let item = export["checks"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "graphics")
        .unwrap()
        .clone();
    assert!(
        item["detail"].as_str().unwrap().contains("contrast: 2.1:1"),
        "{item}"
    );
}

#[test]
fn a_vertical_videos_graphic_checked_in_16x9_by_default_says_to_check_9x16() {
    let warned = |p: &str, target: Option<&str>| {
        let id = ok(
            "graphic",
            json!({ "project": p, "at": 1.0, "layout": "title", "main": "Hello", "apply": true }),
        )["item"]
            .as_str()
            .unwrap()
            .to_string();
        let mut args = json!({ "project": p, "item": id });
        if let Some(t) = target {
            args["target"] = json!(t);
        }
        ok("graphic-render", args)["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("--target 9x16"))
    };
    let tall = project_sized("tall-video-check", "gray", "360x640");
    assert!(warned(&tall, None));
    assert!(!warned(&tall, Some("16x9")), "asked for: nothing to add");
    assert!(!warned(&tall, Some("9x16")));
    let wide = project("wide-video-check");
    assert!(!warned(&wide, None));
}

#[test]
fn a_drawing_beside_the_speaker_takes_part_of_the_frame_and_moves_the_shot_aside() {
    let p = project("drawing-beside");
    let drawing = json!({ "backdrop": "surface", "parts": [
        { "node": "Build", "xy": [960, 540] }
    ]});
    let id = ok(
        "graphic",
        json!({ "project": p, "at": 1.0, "layout": "drawing", "drawing": drawing,
                "seconds": 4, "blend": "beside", "apply": true }),
    )["item"]
        .as_str()
        .unwrap()
        .to_string();
    let rendered = ok("graphic-render", json!({ "project": p, "item": id }));
    assert_eq!(
        rendered["place"],
        json!({ "beside": { "x": 420, "y": 0, "w": 580, "h": 1000 } }),
        "nobody found: the speaker is taken to be in the middle, the drawing on the right"
    );
    let looked = ok(
        "graphic-preview",
        json!({ "project": p, "item": id, "still": true }),
    );
    let room = &looked["stills"][0]["room"];
    assert_eq!(
        (room["x"].as_f64(), room["y"].as_f64()),
        (Some(-29.0), Some(0.0))
    );
    let (code, why) = fails(
        "graphic",
        json!({ "project": p, "at": 1.0, "layout": "title", "main": "Hi", "blend": "beside" }),
    );
    assert_eq!(code, "invalid_input");
    assert!(why.contains("beside is for a drawing"), "{why}");
}

fn face_through(p: &str, y: f64, h: f64) {
    let dir = Path::new(p).join(".denkocut");
    let file: Value =
        serde_json::from_str(&fs::read_to_string(dir.join("project.json")).unwrap()).unwrap();
    let print: String = file["media"][0]["fingerprint"]
        .as_str()
        .unwrap()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    let face = json!({ "x": 0.35, "y": y, "w": 0.3, "h": h, "score": 0.9 });
    let samples: Vec<Value> = (0..10)
        .map(|t| json!({ "t": f64::from(t), "faces": [face] }))
        .collect();
    fs::write(
        dir.join(format!("index/faces-m1-{print}.json")),
        json!({ "recipe": "faces-2", "every": 1.0, "samples": samples }).to_string(),
    )
    .unwrap();
}

#[test]
fn captions_keep_off_the_face_under_a_drawing_in_vertical_video() {
    let p = project_sized("captions-under-drawing", "gray", "360x640");
    let drawing = json!({ "backdrop": "surface", "parts": [
        { "node": "Build", "xy": [960, 540] }
    ]});
    ok(
        "graphic",
        json!({ "project": p, "at": 1.0, "layout": "drawing", "drawing": drawing,
                "seconds": 4, "blend": "beside", "apply": true }),
    );
    let middles = || -> Vec<(f64, f64)> {
        let t = ok("timeline", json!({ "project": p, "target": "9x16" }));
        t["captions"]["cues"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["start"].as_f64().unwrap(), c["y"].as_f64().unwrap()))
            .collect()
    };
    let during = |all: &[(f64, f64)]| -> Vec<f64> {
        all.iter()
            .filter(|(start, _)| (1.0..4.0).contains(start))
            .map(|(_, y)| *y)
            .collect()
    };

    // A face 30% of the frame tall moves down to 55-85%, its eyes near 67%:
    // two lines (10.5%) fit only between the drawing (47%) and the eyes.
    face_through(&p, 0.3, 0.3);
    let big = middles();
    assert!(!during(&big).is_empty(), "{big:?}");
    for y in during(&big) {
        assert!((49.0..=53.0).contains(&y), "{big:?}");
    }
    let after = big.iter().find(|(start, _)| *start > 5.0).unwrap();
    assert_eq!(after.1, 65.0, "under the face again: {big:?}");

    // A small one moves to 52-67%, which leaves room under it.
    face_through(&p, 0.2, 0.15);
    let small = middles();
    for y in during(&small) {
        assert!((72.0..=76.0).contains(&y), "{small:?}");
    }
}

#[test]
fn a_caption_put_on_the_face_a_drawing_moved_down_is_noted() {
    let p = project_sized("caption-note-under-drawing", "gray", "360x640");
    face_through(&p, 0.3, 0.3);
    ok(
        "captions",
        json!({ "project": p, "place_vertical": 68, "apply": true }),
    );
    let covered = || {
        let render = ok(
            "render",
            json!({ "project": p, "target": "9x16", "dry_run": true }),
        );
        render["checks"]
            .to_string()
            .matches("covers the face")
            .count()
    };
    assert_eq!(covered(), 0, "68% is under the face");
    let drawing = json!({ "parts": [{ "node": "Build", "xy": [960, 540] }] });
    ok(
        "graphic",
        json!({ "project": p, "at": 1.0, "layout": "drawing", "drawing": drawing,
                "seconds": 4, "blend": "beside", "apply": true }),
    );
    assert!(covered() > 0, "the shot moved the face onto it");
}
