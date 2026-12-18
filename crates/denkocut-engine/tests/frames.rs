//! Every frame of the footage carries its number as black and white squares.
//! It's made with FFmpeg, which must be on PATH.
// Test helpers may unwrap and panic: a failing test is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use denkocut_engine::commands::{run_json, Ctx};
use denkocut_engine::model::Author;
use serde_json::{json, Value};

const BITS: usize = 16;
/// The number of B-roll's first frame.
const BROLL: usize = 4096;
const BLACK: usize = 0;

fn ok(name: &str, args: Value) -> Value {
    let ctx = Ctx::new(Author::parse("agent:test"), Arc::new(|_: &str| {}));
    run_json(name, args.clone(), &ctx).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

fn footage(path: &Path, first: usize, seconds: u32) {
    let picture = format!(
        "nullsrc=s=320x180:r=30,format=gray,geq=lum='if(bitand(N+{first},pow(2,floor(X/20))),235,16)'"
    );
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-f", "lavfi", "-i", &picture])
        .args(["-f", "lavfi", "-i", "sine=440:r=48000"])
        .args(["-t", &seconds.to_string(), "-c:v", "libx264", "-g", "30"])
        .args(["-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(path)
        .status()
        .expect("run ffmpeg (these tests need it on PATH)");
    assert!(status.success());
}

/// The first clip is `seconds` long and the main video; m2 is B-roll.
fn whole(name: &str, seconds: u32) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    footage(&dir.join("a.mp4"), 1, seconds);
    ok("init", json!({ "folder": dir }));
    footage(&dir.join("b.mp4"), BROLL, 4);
    ok(
        "add",
        json!({ "project": dir, "paths": [dir.join("b.mp4")], "leave_out": true }),
    );
    dir
}

fn cut(dir: &Path, from: f64, to: f64) {
    ok(
        "cut",
        json!({ "project": dir, "media": "m1", "from": from / 30.0, "to": to / 30.0, "apply": true }),
    );
}

/// The main video is source frames 1-80, 130-199 and 210-300.
fn project(name: &str) -> PathBuf {
    let dir = whole(name, 10);
    cut(&dir, 80.0, 129.0);
    cut(&dir, 199.0, 209.0);
    dir
}

fn squares(video: &Path) -> Vec<[u8; BITS]> {
    columns(video, "null")
}

fn columns(video: &Path, first: &str) -> Vec<[u8; BITS]> {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(video)
        .args([
            "-vf",
            &format!("{first},scale={BITS}:1:flags=area,format=gray"),
        ])
        .args(["-fps_mode", "passthrough", "-f", "rawvideo", "-"])
        .output()
        .unwrap();
    out.stdout.as_chunks::<BITS>().0.to_vec()
}

fn preview(dir: &Path) -> Value {
    ok("render", json!({ "project": dir, "captions": "none" }))
}

fn render(dir: &Path) -> Vec<usize> {
    numbers(Path::new(preview(dir)["output"].as_str().unwrap()))
}

fn numbers(video: &Path) -> Vec<usize> {
    squares(video)
        .iter()
        .map(|row| (0..BITS).filter(|b| row[*b] > 128).map(|b| 1 << b).sum())
        .collect()
}

/// The total, and how many were rendered.
fn stretches(dir: &Path) -> (u64, u64) {
    let result = preview(dir);
    let n = |key: &str| result["stretches"][key].as_u64().unwrap();
    (n("total"), n("rendered"))
}

fn runs(frames: &[usize]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for &f in frames {
        match out.last_mut() {
            Some(last) if last.1 + 1 == f => last.1 = f,
            _ => out.push((f, f)),
        }
    }
    out
}

#[test]
fn a_picture_placed_on_a_cut_covers_it_from_its_first_frame_and_plays_every_frame() {
    let dir = project("frames-broll");
    let at = 80.0 / 30.0;
    ok(
        "place",
        json!({ "project": dir, "media": "m2", "track": "v2", "at": at, "length": 1.0, "apply": true }),
    );
    assert_eq!(
        runs(&render(&dir)),
        [(1, 80), (BROLL, BROLL + 29), (160, 199), (210, 300)]
    );
}

#[test]
fn a_blanked_stretch_is_black_from_its_first_frame_to_its_last() {
    let dir = project("frames-blank");
    ok(
        "side",
        json!({ "project": dir, "side": "picture", "media": "m1", "from": 20.0 / 30.0, "to": 50.0 / 30.0, "off": true, "apply": true }),
    );
    let shown = render(&dir);
    assert_eq!(runs(&shown[..20]), [(1, 20)]);
    assert!(shown[20..50].iter().all(|f| *f == BLACK), "{shown:?}");
    assert_eq!(runs(&shown[50..80]), [(51, 80)]);
}

#[test]
fn a_piece_drawn_in_layers_keeps_its_last_frame() {
    let dir = whole("frames-layers", 10);
    cut(&dir, 180.0, 200.0);
    ok(
        "grade",
        json!({ "project": dir, "at": 2.0, "vignette": "5", "apply": true }),
    );
    let exported = || {
        let export = ok("export", json!({ "project": dir, "captions": "none" }));
        numbers(Path::new(export["render"]["output"].as_str().unwrap()))
    };
    assert_eq!(runs(&exported()), [(1, 180), (201, 300)], "exported");
    assert_eq!(runs(&render(&dir)), [(1, 180), (201, 300)]);

    ok(
        "transition",
        json!({ "project": dir, "at": 6.0, "kind": "dissolve", "seconds": 0.4, "apply": true }),
    );
    for shown in [exported(), render(&dir)] {
        assert_eq!(shown.len(), 280);
        assert_eq!(runs(&shown[190..]), [(211, 300)], "after the dissolve");
    }
}

#[test]
fn a_preview_made_in_stretches_shows_what_the_export_shows() {
    let dir = whole("frames-stretches", 40);
    let change = |name: &str, args: Value| {
        let mut all = json!({ "project": dir, "apply": true });
        all.as_object_mut()
            .unwrap()
            .extend(args.as_object().unwrap().clone());
        ok(name, all)
    };
    cut(&dir, 80.0, 129.0);
    cut(&dir, 500.0, 611.0);
    cut(&dir, 700.0, 731.0);
    change("transition", json!({ "at": 80.0 / 30.0, "kind": "black" }));
    change(
        "transition",
        json!({ "at": 451.0 / 30.0, "kind": "dissolve" }),
    );
    change(
        "place",
        json!({ "media": "m2", "track": "v2", "at": 5.5, "length": 3.5 }),
    );
    change("split", json!({ "at": 27.0 }));
    change("speed", json!({ "at": 28.0, "percent": 150.0 }));
    let (total, rendered) = stretches(&dir);
    assert!(total >= 5 && rendered == total, "{rendered} of {total}");
    let export = ok("export", json!({ "project": dir, "captions": "none" }));
    let exported = squares(Path::new(export["render"]["output"].as_str().unwrap()));
    let made = squares(&dir.join(".denkocut/renders/preview-16x9.mp4"));
    assert_eq!(made.len(), exported.len());
    for (n, (a, b)) in made.iter().zip(&exported).enumerate() {
        let apart = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
        assert!(
            apart < 24,
            "frame {n}: {a:?} in the preview, {b:?} exported"
        );
    }
}

#[test]
fn only_the_stretches_a_change_touches_are_rendered_again() {
    let dir = whole("frames-again", 40);
    let (total, rendered) = stretches(&dir);
    assert!(total >= 5 && rendered == total, "{rendered} of {total}");
    assert_eq!(stretches(&dir), (total, 0));

    let placed = json!({ "project": dir, "media": "m2", "track": "v2", "at": 20.0, "length": 1.0, "apply": true });
    ok("place", placed);
    assert_eq!(stretches(&dir), (total, 1), "B-roll touches its own");

    cut(&dir, 40.0, 70.0);
    assert_eq!(stretches(&dir), (total, 1), "an early cut moves the rest");

    ok("undo", json!({ "project": dir }));
    assert_eq!(stretches(&dir), (total, 0), "what was there is still kept");
}

#[test]
fn footage_that_moves_aside_for_a_title_is_rendered_again_only_where_it_moves() {
    let dir = whole("frames-aside", 40);
    let file = fs::read_to_string(dir.join(".denkocut/project.json")).unwrap();
    let media: Value = serde_json::from_str::<Value>(&file).unwrap()["media"][0].clone();
    let print: String = media["fingerprint"]
        .as_str()
        .unwrap()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    let face = json!({ "x": 0.4, "y": 0.15, "w": 0.2, "h": 0.4, "score": 0.9 });
    let samples: Vec<Value> = (0..40)
        .map(|t| json!({ "t": f64::from(t), "faces": [face] }))
        .collect();
    let faces = json!({ "recipe": "faces-2", "every": 1.0, "samples": samples });
    fs::write(
        dir.join(format!(".denkocut/index/faces-m1-{print}.json")),
        faces.to_string(),
    )
    .unwrap();
    let (total, _) = stretches(&dir);
    let before = squares(&dir.join(".denkocut/renders/preview-16x9.mp4"));

    ok(
        "graphic",
        json!({ "project": dir, "at": 20.0, "layout": "title", "main": "Ship it", "seconds": 2.0, "apply": true }),
    );
    let (total_now, rendered) = stretches(&dir);
    assert_eq!(total_now, total);
    let after = squares(&dir.join(".denkocut/renders/preview-16x9.mp4"));
    assert_ne!(before[630], after[630], "the footage moved aside");
    assert_eq!(before[..540], after[..540]);
    assert_eq!(before[720..], after[720..]);
    assert!(rendered <= 2, "{rendered} of {total}");
}

/// Sound that starts late makes FFmpeg miss the flag on the first frames.
#[test]
fn a_phone_clip_is_upright_once_and_not_turned_again() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("frames-phone");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let flat = dir.with_extension("flat.mp4");
    footage(&flat, 1, 3);
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-display_rotation:v:0", "90", "-i"])
        .arg(&flat)
        .args(["-itsoffset", "1", "-i"])
        .arg(&flat)
        .args(["-map", "0:v", "-map", "1:a", "-c", "copy"])
        .arg(dir.join("phone.mp4"))
        .status()
        .unwrap();
    assert!(status.success());
    ok("init", json!({ "folder": dir }));
    let export = ok("export", json!({ "project": dir, "captions": "none" }));
    for file in [&export["render"]["output"], &preview(&dir)["output"]] {
        let turned = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0", "-of", "csv=p=0"])
            .args(["-show_entries", "stream_side_data=rotation"])
            .arg(file.as_str().unwrap())
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&turned.stdout).trim(), "", "{file}");
    }
}

fn captioned(video: &Path) -> Vec<(usize, usize)> {
    let lit: Vec<usize> = columns(video, "crop=iw/4:ih/4:iw*3/8:ih*3/4")
        .iter()
        .enumerate()
        .filter(|(_, row)| row.iter().any(|x| *x > 5))
        .map(|(n, _)| n)
        .collect();
    runs(&lit)
}

/// `00:00:01,500` in seconds.
fn srt_time(text: &str) -> f64 {
    text.trim()
        .replace(',', ".")
        .split(':')
        .fold(0.0, |all, part| all * 60.0 + part.parse::<f64>().unwrap())
}

#[test]
fn captions_are_on_the_frames_their_times_say_in_a_preview_and_an_export() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("frames-captions");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".denkocut/index")).unwrap();
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-f", "lavfi", "-i", "color=black:s=320x180:r=30"])
        .args(["-f", "lavfi", "-i", "sine=440:r=48000", "-t", "14"])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(dir.join("a.mp4"))
        .status()
        .unwrap();
    assert!(status.success());
    ok("init", json!({ "folder": dir }));
    // The third is on screen where one stretch ends and the next begins.
    let words: Vec<Value> = [(1.1, 2.2), (4.1, 4.4), (5.6, 6.8), (8.2, 8.7), (11.6, 12.9)]
        .iter()
        .enumerate()
        .map(|(i, (a, b))| json!({ "id": format!("m1.w{i}"), "start": a, "end": b, "text": "Word." }))
        .collect();
    let transcript = json!({ "media_id": "m1", "language": "en", "model": "test", "words": words });
    fs::write(
        dir.join(".denkocut/index/transcript-m1.json"),
        transcript.to_string(),
    )
    .unwrap();

    let export = ok("export", json!({ "project": dir }));
    let srt = fs::read_to_string(export["render"]["srt"].as_str().unwrap()).unwrap();
    let said: Vec<(usize, usize)> = srt
        .lines()
        .filter_map(|l| l.split_once(" --> "))
        .map(|(a, b)| {
            let frame = |t: &str| (srt_time(t) * 30.0).round() as usize;
            (frame(a), frame(b) - 1)
        })
        .collect();
    assert_eq!(said.len(), 5, "{srt}");
    let exported = Path::new(export["render"]["output"].as_str().unwrap());
    assert_eq!(captioned(exported), said, "exported");
    let preview = ok("render", json!({ "project": dir }));
    assert!(preview["stretches"]["total"].as_u64().unwrap() > 1);
    let previewed = Path::new(preview["output"].as_str().unwrap());
    assert_eq!(captioned(previewed), said, "in the preview");
}
