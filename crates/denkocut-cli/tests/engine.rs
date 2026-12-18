//! The media is made from FFmpeg test sources, so FFmpeg must be on PATH.
// Test helpers may unwrap and panic: a failing test is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch folder");
    dir
}

fn make_clip(path: &Path, seconds: f64, fps: u32) {
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg(format!("testsrc=size=320x180:rate={fps}"))
        .args(["-f", "lavfi", "-i", "sine=frequency=300", "-t"])
        .arg(seconds.to_string())
        .args([
            "-shortest",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ])
        .arg(path)
        .status()
        .expect("run ffmpeg (these tests need it on PATH)");
    assert!(status.success(), "ffmpeg could not make {}", path.display());
}

struct Run {
    code: i32,
    json: Value,
    stdout: String,
}

fn cli(args: &[&str]) -> Run {
    let out = Command::new(env!("CARGO_BIN_EXE_denkocut"))
        .arg("--json")
        .args(args)
        .output()
        .expect("run denkocut");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let json = stdout
        .lines()
        .last()
        .and_then(|l| serde_json::from_str(l).ok())
        .unwrap_or(Value::Null);
    Run {
        code: out.status.code().unwrap_or(-1),
        json,
        stdout,
    }
}

fn ok(args: &[&str]) -> Value {
    let r = cli(args);
    assert_eq!(r.json["ok"], true, "denkocut {args:?}: {}", r.stdout);
    r.json["result"].clone()
}

/// A project with one clip whose length isn't a whole number of frames
/// (5.02 s at 30 fps).
fn odd_project(name: &str) -> PathBuf {
    let dir = scratch(name);
    make_clip(&dir.join("odd.mov"), 5.02, 30);
    ok(&["init", &dir.to_string_lossy()]);
    dir
}

/// A trim that succeeds moves its edge the way `--by` asked, never the
/// other way.
fn assert_no_panics(tries: &[Vec<&str>]) {
    for args in tries {
        let r = cli(args);
        assert_ne!(r.code, 101, "denkocut {args:?} panicked");
        assert!(r.json.get("ok").is_some(), "{args:?}: {}", r.stdout);
        if args[0] == "trim" && r.json["ok"] == true {
            let reason = r.json["result"]["proposal"]["reason"]
                .as_str()
                .unwrap_or("");
            let by = args[args.len() - 1];
            let sign = if by.starts_with('-') { "by -" } else { "by +" };
            assert!(
                reason.contains(sign),
                "{args:?} went the wrong way: {reason}"
            );
        }
    }
}

#[test]
fn editing_a_clip_that_is_not_a_whole_number_of_frames_never_panics() {
    let dir = odd_project("odd-length");
    let p = dir.to_string_lossy();
    let p = p.as_ref();
    assert_no_panics(&[
        vec!["slip", p, "--at", "1", "--by", "0.5"],
        vec!["slip", p, "--at", "1", "--by", "-0.5"],
        vec!["trim", p, "--at", "1", "--edge", "end", "--by", "-1"],
        vec!["trim", p, "--at", "1", "--edge", "start", "--by", "-1"],
        vec!["trim", p, "--at", "1", "--edge", "start", "--by", "1"],
        vec!["split", p, "--at", "2.5"],
        vec!["speed", p, "--at", "1", "--percent", "50"],
    ]);
    let r = cli(&["trim", p, "--at", "1", "--edge", "end", "--by", "1"]);
    assert_eq!(r.json["ok"], false, "{}", r.stdout);
    assert!(r.json["error"]
        .as_str()
        .unwrap_or("")
        .contains("can't be trimmed"));
}

#[test]
fn trimming_and_slipping_pieces_next_to_each_other_never_panics() {
    let dir = odd_project("short-pieces");
    let p = dir.to_string_lossy();
    let p = p.as_ref();
    // Two splits close together: a short piece between two others.
    ok(&["split", p, "--at", "1", "--apply"]);
    ok(&["split", p, "--at", "1.2", "--apply"]);
    let mut tries = Vec::new();
    for at in ["0.5", "1.1", "3"] {
        for (edge, by) in [
            ("start", "-0.3"),
            ("start", "0.3"),
            ("end", "-0.3"),
            ("end", "0.3"),
        ] {
            tries.push(vec!["trim", p, "--at", at, "--edge", edge, "--by", by]);
        }
        tries.push(vec!["slip", p, "--at", at, "--by", "0.3"]);
        tries.push(vec!["slip", p, "--at", at, "--by", "-0.3"]);
        tries.push(vec!["speed", p, "--at", at, "--percent", "200"]);
        tries.push(vec!["split", p, "--at", at]);
    }
    assert_no_panics(&tries);

    // A kept piece just long enough before frame snapping, shorter than the
    // shortest piece after it, right after another piece of the same clip.
    let dir = odd_project("snapped-short");
    let p = dir.to_string_lossy();
    let p = p.as_ref();
    ok(&[
        "cut", p, "--media", "m1", "--from", "1.02", "--to", "1.025", "--apply",
    ]);
    ok(&[
        "cut", p, "--media", "m1", "--from", "1.18", "--to", "5.02", "--apply",
    ]);
    let mut tries = Vec::new();
    for at in ["0.5", "1.1"] {
        for (edge, by) in [
            ("start", "-0.3"),
            ("start", "0.3"),
            ("end", "-0.3"),
            ("end", "0.3"),
        ] {
            tries.push(vec!["trim", p, "--at", at, "--edge", edge, "--by", by]);
        }
        tries.push(vec!["slip", p, "--at", at, "--by", "0.3"]);
        tries.push(vec!["slip", p, "--at", at, "--by", "-0.3"]);
    }
    assert_no_panics(&tries);
}

#[test]
fn cuts_from_several_processes_at_once_keep_the_history_whole() {
    let dir = odd_project("parallel-cuts");
    let p = dir.to_string_lossy().to_string();
    let workers: Vec<_> = (0..6)
        .map(|w| {
            let p = p.clone();
            std::thread::spawn(move || {
                for k in 0..5 {
                    let from = 0.1 + (w * 5 + k) as f64 * 0.15;
                    let (from, to) = (format!("{from:.3}"), format!("{:.3}", from + 0.05));
                    ok(&[
                        "cut", &p, "--media", "m1", "--from", &from, "--to", &to, "--apply",
                    ]);
                }
            })
        })
        .collect();
    for w in workers {
        w.join().expect("worker");
    }
    let history = std::fs::read_to_string(dir.join(".denkocut").join("history.jsonl")).unwrap();
    for line in history.lines() {
        serde_json::from_str::<Value>(line).expect("every history line is whole");
    }
    let all = ok(&["proposals", &p, "--all"]);
    let mut ids: Vec<&str> = all["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["id"].as_str())
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 30);
    assert_eq!(ok(&["status", &p])["pending_proposals"], 0);
}

#[test]
fn the_timeline_reports_a_dissolve_exactly_where_the_render_dissolves() {
    let dir = scratch("transition-handles");
    make_clip(&dir.join("a.mov"), 5.02, 30);
    make_clip(&dir.join("b.mov"), 5.02, 30);
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    // Two short pieces with a little footage past each side of their cut:
    // enough for the dissolve the render makes (shortened to fit the
    // pieces), not for the 2 s asked for.
    ok(&[
        "clip", &p, "--media", "m1", "--start", "3.9", "--end", "4.5", "--apply",
    ]);
    ok(&[
        "clip", &p, "--media", "m2", "--start", "0.5", "--end", "1.1", "--apply",
    ]);
    ok(&[
        "transition",
        &p,
        "add",
        "--at",
        "0.6",
        "--duration",
        "2",
        "--apply",
    ]);
    let timeline = ok(&["timeline", &p]);
    let transition = &timeline["cuts"][0]["transition"];
    assert_eq!(transition["kind"], "dissolve", "{timeline}");
    assert_eq!(transition["dips"], false, "{transition}");
}

#[test]
fn a_usage_error_answers_in_json_with_exit_code_2() {
    for args in [
        vec!["cut"],
        vec!["status", "a", "b"],
        vec!["slip", "x", "--by", "many"],
    ] {
        let r = cli(&args);
        assert_eq!(r.code, 2, "{args:?}: {}", r.stdout);
        assert_eq!(r.json["ok"], false, "{args:?}: {}", r.stdout);
        assert!(!r.json["error"].as_str().unwrap_or("").is_empty());
    }
    // --json after the command counts too.
    let out = Command::new(env!("CARGO_BIN_EXE_denkocut"))
        .args(["cut", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stdout).contains("\"ok\":false"));
}

#[test]
fn failed_quality_checks_exit_with_code_3_and_still_report() {
    let dir = scratch("checks-fail");
    let file = dir.join("silent.mp4");
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
        ])
        .args([
            "testsrc=size=320x180:rate=30",
            "-t",
            "1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&file)
        .status()
        .unwrap();
    assert!(status.success());
    let r = cli(&["check", &file.to_string_lossy()]);
    assert_eq!(r.code, 3, "{}", r.stdout);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["result"]["passed"], false);
}

#[test]
fn dry_runs_say_what_would_happen_and_leave_no_trace() {
    let dir = odd_project("dry-runs");
    let p = dir.to_string_lossy().to_string();
    let project = dir.join(".denkocut");

    let t = ok(&["transcribe", &p, "--dry-run"]);
    assert_eq!(t["dry_run"], true);
    assert_eq!(t["would_transcribe"][0]["media"], "m1");
    assert_eq!(t["would_transcribe"][0]["duration"], 5.02);
    let a = ok(&["analyze", &p, "--dry-run"]);
    assert_eq!(a["dry_run"], true);
    assert_eq!(a["would_transcribe"][0]["media"], "m1");
    assert!(!project.join("index").join("transcript-m1.json").exists());
    assert!(!project.join("index").join("pauses-m1-v2.json").exists());
    assert_eq!(
        ok(&["proposals", &p, "--all"])["proposals"],
        serde_json::json!([])
    );

    let to = dir.join("copy-here");
    let c = ok(&["copy", &p, &to.to_string_lossy(), "--dry-run"]);
    assert_eq!(c["dry_run"], true);
    assert!(!to.exists());

    std::fs::remove_dir_all(project.join("renders")).unwrap();
    let out_dir = dir.join("finals");
    ok(&["render", &p, "--dry-run"]);
    ok(&[
        "export",
        &p,
        "--dry-run",
        "--out-dir",
        &out_dir.to_string_lossy(),
    ]);
    ok(&["export", &p, "--dry-run"]);
    assert!(!project.join("renders").exists());
    assert!(!out_dir.exists());
    assert!(!dir.join("exports").exists());

    let proxy = ok(&["proxy", &p, "--dry-run"]);
    assert_eq!(proxy["media"][0]["would_make"], true);
    assert_eq!(proxy["media"][0]["made"], false);
    assert!(!project.join("proxies").exists());
}

#[test]
fn unplace_takes_the_item_like_the_other_item_commands() {
    let dir = odd_project("unplace-item");
    let p = dir.to_string_lossy().to_string();
    let mut placed = Vec::new();
    for at in ["0", "2"] {
        let r = ok(&[
            "place", &p, "--media", "m1", "--track", "v2", "--at", at, "--length", "1", "--apply",
        ]);
        placed.push(r["proposal"]["id"].as_str().unwrap().to_string());
    }
    ok(&["unplace", &p, "--item", &placed[0], "--apply"]);
    ok(&["unplace", &p, "--id", &placed[1], "--apply"]);
    let timeline = ok(&["timeline", &p]);
    let v2 = timeline["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "v2")
        .unwrap()
        .clone();
    assert_eq!(v2["items"], serde_json::json!([]));
}

/// A clip folder with one clip at the top and copies in folders inside it.
fn nested_folder(name: &str) -> PathBuf {
    let dir = scratch(name);
    make_clip(&dir.join("top.mov"), 0.5, 30);
    for sub in ["sub", "sub/deeper", "day 2", ".hidden", "exports"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    for copy in [
        "sub/b.mov",
        "sub/deeper/c.mov",
        "day 2/d.mov",
        ".hidden/e.mov",
        "exports/f.mov",
    ] {
        std::fs::copy(dir.join("top.mov"), dir.join(copy)).unwrap();
    }
    std::fs::write(dir.join("sub").join("notes.txt"), b"not media").unwrap();
    dir
}

fn clip_files(status: &Value) -> Vec<String> {
    status["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["file"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn opening_or_adding_a_folder_takes_only_the_media_directly_inside_it() {
    let dir = nested_folder("folder-top-only");
    let p = dir.to_string_lossy().to_string();
    let init = ok(&["init", &p]);
    assert_eq!(clip_files(&init["status"]), vec!["top.mov"]);
    assert!(init.get("in_subfolders").is_none());

    let sub = dir.join("sub").to_string_lossy().to_string();
    let dry = ok(&["add", &p, &sub, "--dry-run"]);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["would_add"], serde_json::json!(["sub/b.mov"]));
    assert_eq!(ok(&["status", &p])["clips"].as_array().unwrap().len(), 1);

    let added = ok(&["add", &p, &sub]);
    assert_eq!(added["outcome"]["added"], serde_json::json!(["m2"]));
    assert_eq!(clip_files(&added["status"]), vec!["top.mov", "sub/b.mov"]);
    assert!(!dir.join(".denkocut").join("media").exists());
}

fn in_edit(status: &Value) -> Vec<bool> {
    status["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["in_edit"].as_bool().unwrap())
        .collect()
}

#[test]
fn videos_added_with_leave_out_wait_until_placed_in_the_main_video() {
    let dir = nested_folder("leave-out");
    let p = dir.to_string_lossy().to_string();
    let init = ok(&["init", &p, "--leave-out"]);
    assert_eq!(in_edit(&init["status"]), vec![false]);
    assert_eq!(init["status"]["edit"]["planned_duration"], 0.0);

    let sub = dir.join("sub").to_string_lossy().to_string();
    let added = ok(&["add", &p, &sub, "--leave-out"]);
    assert_eq!(in_edit(&added["status"]), vec![false, false]);

    ok(&["place", &p, "--media", "m2", "--track", "v1", "--apply"]);
    assert_eq!(in_edit(&ok(&["status", &p])), vec![false, true]);
}

#[test]
fn a_video_without_sound_says_so_on_the_timeline() {
    let dir = scratch("silent-video");
    let silent = dir.join("silent.mp4");
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg("testsrc=size=320x180:rate=30")
        .args(["-t", "2", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&silent)
        .status()
        .expect("run ffmpeg");
    assert!(status.success());
    make_clip(&dir.join("talking.mov"), 2.0, 30);
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    let timeline = ok(&["timeline", &p]);
    let sound: Vec<(String, bool)> = timeline["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["file"].as_str().unwrap().to_string(),
                s["has_audio"].as_bool().unwrap(),
            )
        })
        .collect();
    assert!(
        sound.contains(&("silent.mp4".to_string(), false)),
        "{sound:?}"
    );
    assert!(
        sound.contains(&("talking.mov".to_string(), true)),
        "{sound:?}"
    );
}

#[test]
fn spliced_in_footage_can_be_cut_and_deleted_in_part() {
    let dir = scratch("spliced-cut");
    make_clip(&dir.join("a.mov"), 6.0, 30);
    make_clip(&dir.join("b.mov"), 6.0, 30);
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p, "--leave-out"]);
    ok(&["place", &p, "--media", "m1", "--track", "v1", "--apply"]);
    ok(&[
        "insert",
        &p,
        "--at",
        "6",
        "--with-media",
        "m2",
        "--with-from",
        "0",
        "--with-to",
        "6",
        "--apply",
    ]);
    assert!((planned(&p) - 12.0).abs() < 0.05);
    ok(&[
        "cut", &p, "--media", "m2", "--from", "4", "--to", "6", "--apply",
    ]);
    assert!((planned(&p) - 10.0).abs() < 0.05, "got {}", planned(&p));
    ok(&["delete", &p, "--from", "5", "--to", "7", "--apply"]);
    assert!((planned(&p) - 8.0).abs() < 0.05, "got {}", planned(&p));
}

#[test]
fn something_placed_longer_than_the_video_shows_whole_and_plays_to_its_end() {
    let dir = scratch("placed-past-end");
    make_clip(&dir.join("a.mov"), 4.0, 30);
    make_clip(&dir.join("b.mov"), 6.0, 30);
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p, "--leave-out"]);
    ok(&["place", &p, "--media", "m1", "--track", "v1", "--apply"]);
    ok(&[
        "place", &p, "--media", "m2", "--track", "v2", "--at", "0", "--apply",
    ]);
    let timeline = ok(&["timeline", &p]);
    let v2 = timeline["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "v2")
        .unwrap();
    let item = &v2["items"][0];
    assert!(
        (item["out_end"].as_f64().unwrap() - 6.0).abs() < 0.05,
        "{item}"
    );
    assert!(
        (item["plays_to"].as_f64().unwrap() - 4.0).abs() < 0.05,
        "{item}"
    );
    assert!((planned(&p) - 4.0).abs() < 0.05);
}

#[test]
fn a_poster_is_a_small_picture_of_a_video_made_once() {
    let dir = scratch("poster");
    make_clip(&dir.join("a.mov"), 3.0, 30);
    let sound = dir.join("tone.wav");
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg("sine=frequency=440")
        .args(["-t", "1"])
        .arg(&sound)
        .status()
        .expect("run ffmpeg");
    assert!(status.success());
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    let first = ok(&["poster", &p, "--media", "m1"]);
    let path = first["path"].as_str().unwrap().to_string();
    assert!(
        path.ends_with(".jpg") && Path::new(&path).is_file(),
        "{first}"
    );
    assert_eq!(ok(&["poster", &p, "--media", "m1"])["path"], path.as_str());
    let (code, refused) = failure(&["poster", &p, "--media", "m2"]);
    assert_eq!((code, refused.as_str()), (1, "invalid_input"));
}

/// A song that ticks quietly at 120 BPM for 12 s, then plays loud eighth notes.
fn make_song(path: &Path) {
    let expr = "if(lt(t,12),0.06*lt(mod(t,0.5),0.03),0.9*lt(mod(t,0.25),0.03))*sin(2*PI*880*t)";
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg(format!("aevalsrc='{expr}':s=44100:d=24"))
        .arg(path)
        .status()
        .expect("run ffmpeg");
    assert!(status.success());
}

#[test]
fn music_has_its_beats_and_where_it_takes_off_also_on_the_timeline() {
    let dir = scratch("music");
    make_clip(&dir.join("a.mov"), 6.0, 30);
    make_song(&dir.join("song.wav"));
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    let m = ok(&["music", &p, "--media", "m2"]);
    let tempo = m["tempo"].as_f64().unwrap();
    assert!((tempo - 120.0).abs() < 3.0, "{tempo}");
    let off = m["takes_off"].as_f64().unwrap();
    assert!((off - 12.0).abs() <= 1.0, "{off}");
    assert!(m["beats"].as_array().unwrap().len() > 30);
    // Placed from 10 s of the song at 1 s of the video, its takeoff is at 3 s there.
    let placed = ok(&[
        "place", &p, "--media", "m2", "--track", "a2", "--at", "1", "--from", "10", "--apply",
    ]);
    let id = placed["proposal"]["id"].as_str().unwrap().to_string();
    let on = ok(&["music", &p, "--item", &id]);
    let tl = &on["on_timeline"];
    let off = tl["takes_off"].as_f64().unwrap();
    assert!((off - (off_in_song(&m) - 10.0 + 1.0)).abs() < 0.01, "{tl}");
    let first = tl["beats"][0].as_f64().unwrap();
    assert!(first >= 1.0 - 0.01, "{tl}");
    let (code, refused) = failure(&["music", &p, "--media", "m1x"]);
    assert_eq!((code, refused.as_str()), (1, "not_found"));
}

#[test]
fn a_placed_sound_fades_in_and_out_and_keeps_its_volume() {
    let dir = scratch("fades");
    make_clip(&dir.join("a.mov"), 6.0, 30);
    make_song(&dir.join("song.wav"));
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    let placed = ok(&[
        "place", &p, "--media", "m2", "--track", "a2", "--at", "0", "--length", "5", "--apply",
    ]);
    let id = placed["proposal"]["id"].as_str().unwrap().to_string();
    ok(&[
        "gain",
        &p,
        "--item",
        &id,
        "--fade-in",
        "1",
        "--fade-out",
        "2",
        "--apply",
    ]);
    let item = |p: &str| {
        let timeline = ok(&["timeline", p]);
        timeline["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|t| t["items"].as_array().unwrap().clone())
            .find(|i| i["id"] == id.as_str())
            .unwrap()
    };
    let it = item(&p);
    assert_eq!(
        (it["fade_in"].as_f64(), it["fade_out"].as_f64()),
        (Some(1.0), Some(2.0)),
        "{it}"
    );
    assert_eq!(it["gain_db"].as_f64(), Some(-18.0));
    ok(&["gain", &p, "--item", &id, "--fade-out", "9", "--apply"]);
    let it = item(&p);
    assert!(
        it["fade_in"].as_f64().unwrap() + it["fade_out"].as_f64().unwrap() <= 5.0 + 1e-6,
        "{it}"
    );
    let (code, refused) = failure(&["gain", &p, "--at", "1", "--fade-in", "1"]);
    assert_eq!((code, refused.as_str()), (1, "invalid_input"));
    let (code, refused) = failure(&["gain", &p, "--item", &id]);
    assert_eq!((code, refused.as_str()), (1, "invalid_input"));
    let dipped = ok(&["gain", &p, "--item", &id, "--duck", "-12", "--apply"]);
    assert!(
        dipped["proposal"]["summary"]
            .as_str()
            .unwrap()
            .contains("under speech"),
        "{dipped}"
    );
    let it = item(&p);
    assert_eq!(
        (it["duck_db"].as_f64(), it["gain_db"].as_f64()),
        (Some(-12.0), Some(-18.0)),
        "{it}"
    );
    ok(&["gain", &p, "--item", &id, "--duck", "0", "--apply"]);
    assert_eq!(item(&p)["duck_db"].as_f64(), Some(0.0));
    for bad in [
        ["--at", "1", "--duck", "-12"],
        ["--item", &id, "--duck", "-50"],
    ] {
        let mut args = vec!["gain", &p];
        args.extend(bad);
        let (code, refused) = failure(&args);
        assert_eq!((code, refused.as_str()), (1, "invalid_input"), "{bad:?}");
    }
}

/// A silent video with a shot change at 4 s: a test pattern, then colour bars.
fn make_two_shots(path: &Path) {
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-f", "lavfi", "-i", "testsrc=d=4:s=320x240:r=24"])
        .args(["-f", "lavfi", "-i", "smptebars=d=4:s=320x240:r=24"])
        .args([
            "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0[v]",
            "-map",
            "[v]",
        ])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(path)
        .status()
        .expect("run ffmpeg");
    assert!(status.success());
}

#[test]
fn cuts_that_leave_a_flash_or_a_jump_say_so_and_can_snap_to_the_shot() {
    let dir = scratch("cut-notes");
    make_two_shots(&dir.join("a.mp4"));
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    let kinds = |r: &Value| -> Vec<String> {
        r["notes"]
            .as_array()
            .map(|n| {
                n.iter()
                    .map(|x| x["kind"].as_str().unwrap().to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    // Cutting to 3.9 leaves 0.1 s of the first shot before the bars.
    let r = ok(&[
        "cut", &p, "--media", "m1", "--from", "1", "--to", "3.9", "--apply",
    ]);
    assert!(kinds(&r).contains(&"flash".to_string()), "{r}");
    ok(&["undo", &p]);
    let r = ok(&[
        "cut",
        &p,
        "--media",
        "m1",
        "--from",
        "1",
        "--to",
        "3.9",
        "--snap-to-shots",
        "--apply",
    ]);
    assert!(kinds(&r).is_empty(), "{r}");
    assert!((planned(&p) - 5.0).abs() < 0.1, "{}", planned(&p));
    let r = ok(&[
        "cut", &p, "--media", "m1", "--from", "5", "--to", "6", "--apply",
    ]);
    assert!(kinds(&r).contains(&"jump_cut".to_string()), "{r}");
    let shots = ok(&["shots", &p, "--from", "0", "--to", "4", "--sheet"]);
    let sheet = &shots["sheet"];
    assert!(
        Path::new(sheet["path"].as_str().unwrap()).is_file(),
        "{shots}"
    );
    assert_eq!(sheet["cells"].as_array().unwrap().len(), 24, "{shots}");
    assert_eq!(sheet["columns"], 6);
    assert!(shots["stills"].as_array().unwrap().is_empty());
}

fn off_in_song(m: &Value) -> f64 {
    m["takes_off"].as_f64().unwrap()
}

fn planned(p: &str) -> f64 {
    ok(&["status", p])["edit"]["planned_duration"]
        .as_f64()
        .unwrap()
}

#[test]
fn placing_a_deleted_clip_on_v1_again_brings_it_back_whole() {
    let dir = scratch("place-deleted");
    make_clip(&dir.join("a.mov"), 2.0, 30);
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p, "--leave-out"]);
    ok(&["place", &p, "--media", "m1", "--track", "v1", "--apply"]);
    assert!((planned(&p) - 2.0).abs() < 0.05);

    ok(&["delete", &p, "--at", "1", "--apply"]);
    assert_eq!(planned(&p), 0.0);

    ok(&["place", &p, "--media", "m1", "--track", "v1", "--apply"]);
    assert!((planned(&p) - 2.0).abs() < 0.05, "got {}", planned(&p));
}

fn failure(args: &[&str]) -> (i32, String) {
    let r = cli(args);
    assert_eq!(r.json["ok"], false, "denkocut {args:?}: {}", r.stdout);
    assert!(
        !r.json["error"].as_str().unwrap_or("").is_empty(),
        "{args:?}: {}",
        r.stdout
    );
    (r.code, r.json["code"].as_str().unwrap_or("").to_string())
}

#[test]
fn failures_carry_a_stable_error_code() {
    let dir = odd_project("error-codes");
    let p = dir.to_string_lossy().to_string();
    let nowhere = dir.join("no-project-here").to_string_lossy().to_string();
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["cut"], "invalid_input"),
        (vec!["slip", "x", "--by", "many"], "invalid_input"),
        (vec!["cut", &p], "invalid_input"),
        (vec!["call", "status", "--input", "{nope"], "invalid_input"),
        (vec!["call", "no-such-command"], "invalid_input"),
        (vec!["status", &nowhere], "not_found"),
        (vec!["apply", &p, "p99"], "not_found"),
        (vec!["unplace", &p, "--item", "p99"], "not_found"),
        (
            vec!["track", &p, "set", "--id", "v9", "--hidden", "true"],
            "not_found",
        ),
        (vec!["undo", &p], "conflict"),
        (vec!["redo", &p], "conflict"),
        (vec!["init", &p, "--new"], "conflict"),
    ];
    for (args, want) in &cases {
        let (exit, code) = failure(args);
        assert_eq!(code, *want, "denkocut {args:?}");
        let usage = args.len() == 1 || args[0] == "slip";
        assert_eq!(exit, if usage { 2 } else { 1 }, "denkocut {args:?}");
    }

    ok(&[
        "track", &p, "set", "--id", "v1", "--locked", "true", "--apply",
    ]);
    let (_, code) = failure(&["cut", &p, "--media", "m1", "--from", "1", "--to", "2"]);
    assert_eq!(code, "locked");
}

#[test]
fn a_placed_proposal_shows_as_proposed_on_the_timeline() {
    let dir = odd_project("placed-status");
    let p = dir.to_string_lossy().to_string();
    let placed = ok(&[
        "place", &p, "--media", "m1", "--track", "v2", "--at", "0", "--length", "1",
    ]);
    let status_on_v2 = || {
        let timeline = ok(&["timeline", &p]);
        let v2 = timeline["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == "v2")
            .unwrap()
            .clone();
        v2["items"][0]["status"].clone()
    };
    assert_eq!(status_on_v2(), "proposed");
    ok(&["apply", &p, placed["proposal"]["id"].as_str().unwrap()]);
    assert_eq!(status_on_v2(), "applied");
}

#[test]
fn clip_takes_from_and_to_like_the_other_range_commands() {
    let dir = odd_project("clip-from-to");
    let p = dir.to_string_lossy().to_string();
    let a = ok(&[
        "clip", &p, "--media", "m1", "--from", "1", "--to", "3", "--apply",
    ]);
    assert_eq!(a["planned_duration"], 2.0, "{a}");
    let b = ok(&["clip", &p, "--media", "m1", "--start", "0.5", "--end", "3"]);
    assert_eq!(b["planned_duration"], 2.0, "proposing changes nothing yet");
    let input =
        serde_json::json!({ "project": p, "media": "m1", "from": 0, "to": 4, "apply": true });
    let c = ok(&["call", "clip", "--input", &input.to_string()]);
    assert_eq!(c["planned_duration"], 4.0, "{c}");
}

#[test]
fn captions_take_enabled_true_or_false_like_the_other_switches() {
    let dir = odd_project("captions-enabled");
    let p = dir.to_string_lossy().to_string();
    let off = ok(&["captions", &p, "--enabled", "false"]);
    assert_eq!(off["proposal"]["operation"]["enabled"], false, "{off}");
    let on = ok(&["captions", &p, "--enabled", "true"]);
    assert_eq!(on["proposal"]["operation"]["enabled"], true, "{on}");
    let old = ok(&["captions", &p, "--off"]);
    assert_eq!(old["proposal"]["operation"]["enabled"], false, "{old}");
    for args in [
        vec!["captions", &p, "--on", "--off"],
        vec!["captions", &p, "--on", "--enabled", "false"],
    ] {
        assert_eq!(failure(&args).1, "invalid_input", "{args:?}");
    }
}

#[test]
fn captions_placed_by_hand_keep_their_place_per_shape_until_a_position_is_picked() {
    let dir = odd_project("captions-place");
    let p = dir.to_string_lossy().to_string();
    ok(&["captions", &p, "--place-vertical", "72.46", "--apply"]);
    let s = &ok(&["timeline", &p])["captions_settings"];
    assert_eq!(s["place_vertical"], 72.5, "{s}");
    assert_eq!(s["place_horizontal"], 0.0, "16:9 keeps its position: {s}");
    ok(&[
        "captions",
        &p,
        "--position",
        "top",
        "--place-vertical",
        "0",
        "--apply",
    ]);
    let s = &ok(&["timeline", &p])["captions_settings"];
    assert_eq!(
        (s["position"].as_str(), s["place_vertical"].as_f64()),
        (Some("top"), Some(0.0)),
        "{s}"
    );
    for y in ["3", "96", "-10"] {
        let args = ["captions", &p, "--place-horizontal", y];
        assert_eq!(failure(&args).1, "invalid_input", "{y}");
    }
}

#[test]
fn a_boxed_caption_takes_the_box_and_text_colours_given() {
    let dir = odd_project("captions-box-colours");
    let p = dir.to_string_lossy().to_string();
    let s = &ok(&["timeline", &p])["captions_settings"];
    assert_eq!(
        (s["box_color"].as_str(), s["box_text_color"].as_str()),
        (Some("#000000a6"), Some("#ffffff")),
        "the defaults: 65% black, white: {s}"
    );
    ok(&[
        "captions",
        &p,
        "--box-color",
        "#FFD400",
        "--box-text-color",
        "#101010cc",
        "--apply",
    ]);
    let s = &ok(&["timeline", &p])["captions_settings"];
    assert_eq!(
        (s["box_color"].as_str(), s["box_text_color"].as_str()),
        (Some("#ffd400"), Some("#101010cc")),
        "{s}"
    );
    for colour in ["yellow", "#ffd4", "ffd400", "#ffd40g", ""] {
        let args = ["captions", &p, "--box-color", colour];
        assert_eq!(failure(&args).1, "invalid_input", "{colour:?}");
    }
}

#[test]
fn preview_copies_made_at_once_by_several_processes_all_succeed() {
    let dir = odd_project("proxy-race");
    let p = dir.to_string_lossy().to_string();
    let workers: Vec<_> = (0..3)
        .map(|_| {
            let p = p.clone();
            std::thread::spawn(move || cli(&["proxy", &p]))
        })
        .collect();
    for w in workers {
        let r = w.join().expect("worker");
        assert_eq!(r.json["ok"], true, "{}", r.stdout);
    }
    let names: Vec<String> = std::fs::read_dir(dir.join(".denkocut").join("proxies"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(
        names.len(),
        1,
        "one finished copy and no leftovers: {names:?}"
    );
    assert!(names[0].ends_with(".mp4"), "{names:?}");
}

fn colour_tags(file: &str) -> String {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=color_range,color_space,color_transfer,color_primaries",
            "-of",
            "compact=p=0",
            file,
        ])
        .output()
        .expect("run ffprobe");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn preview_copies_are_tagged_bt709_and_untagged_old_ones_are_remade() {
    let dir = odd_project("proxy-tags");
    let p = dir.to_string_lossy().to_string();
    // A proxy from before the tags, under the old name.
    let planned = ok(&["proxy", &p, "--dry-run"]);
    let new_name = planned["media"][0]["proxy"].as_str().unwrap().to_string();
    assert!(new_name.ends_with("-v2.mp4"), "{planned}");
    let old = new_name.replace("-v2.mp4", ".mp4");
    std::fs::create_dir_all(Path::new(&old).parent().unwrap()).unwrap();
    std::fs::write(&old, b"an old, untagged proxy").unwrap();

    let made = ok(&["proxy", &p]);
    let entry = &made["media"][0];
    assert_eq!(entry["made"], true, "the old proxy isn't used: {made}");
    assert_eq!(entry["proxy"], new_name.as_str());
    assert_eq!(
        colour_tags(&new_name),
        "color_range=tv|color_space=bt709|color_transfer=bt709|color_primaries=bt709"
    );
    // The old file stays (a preview may still be playing it).
    assert!(Path::new(&old).is_file());
    assert_eq!(ok(&["proxy", &p])["media"][0]["made"], false);
}

/// `odd_project` with a transcript: two sentences of four words and two
/// words after them, one word every half second.
fn talking_project(name: &str) -> PathBuf {
    let dir = odd_project(name);
    let texts = [
        "Alpha", "bravo", "charlie", "delta.", "echo", "foxtrot", "golf", "hotel.", "india",
        "juliet",
    ];
    let words: Vec<Value> = texts
        .iter()
        .enumerate()
        .map(|(i, t)| {
            serde_json::json!({
                "id": format!("m1.w{i}"),
                "start": i as f64 * 0.5 + 0.05,
                "end": i as f64 * 0.5 + 0.35,
                "text": t,
            })
        })
        .collect();
    let transcript = serde_json::json!({
        "media_id": "m1", "language": "en", "model": "test", "words": words,
    });
    let index = dir.join(".denkocut").join("index");
    std::fs::create_dir_all(&index).unwrap();
    std::fs::write(index.join("transcript-m1.json"), transcript.to_string()).unwrap();
    dir
}

fn caption(p: &str, id: &str) -> Value {
    let t = ok(&["timeline", p, "--target", "9x16"]);
    t["captions"]["cues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .cloned()
        .unwrap_or(Value::Null)
}

#[test]
fn words_are_marked_for_emphasis_and_captions_end_where_set_by_hand() {
    let dir = talking_project("caption-emphasis");
    let p = dir.to_string_lossy().to_string();
    let p = p.as_str();
    let marked = ok(&["emphasis", p, "--words", "m1.w5..m1.w6", "--apply"]);
    assert_eq!(marked["proposal"]["operation"]["type"], "set_emphasis");
    assert_eq!(caption(p, "c-m1.w4")["emphasis"], serde_json::json!([1, 2]));
    assert_eq!(
        failure(&["emphasis", p, "--words", "m1.w5,m1.w6"]).1,
        "conflict"
    );
    assert_eq!(
        failure(&["emphasis", p, "--words", "m1.w999"]).1,
        "not_found"
    );
    ok(&["emphasis", p, "--words", "m1.w5", "--off", "--apply"]);
    assert_eq!(caption(p, "c-m1.w4")["emphasis"], serde_json::json!([2]));

    ok(&["caption-break", p, "--after", "m1.w5", "--apply"]);
    assert_eq!(caption(p, "c-m1.w4")["text"], "echo foxtrot");
    assert_eq!(caption(p, "c-m1.w6")["text"], "golf hotel.");
    assert_eq!(
        caption(p, "c-m1.w4")["breaks"],
        serde_json::json!([{ "word": "m1.w5", "join": false }])
    );
    ok(&[
        "caption-break",
        p,
        "--join",
        "c-m1.w4",
        "--target",
        "9x16",
        "--apply",
    ]);
    assert_eq!(caption(p, "c-m1.w4")["text"], "echo foxtrot golf hotel.");
    assert_eq!(
        caption(p, "c-m1.w4")["breaks"],
        serde_json::json!([{ "word": "m1.w5", "join": true }])
    );
    ok(&["caption-break", p, "--clear", "m1.w5", "--apply"]);
    assert!(caption(p, "c-m1.w4").get("breaks").is_none());
    assert_eq!(
        failure(&["caption-break", p, "--clear", "m1.w5"]).1,
        "conflict"
    );
    assert_eq!(failure(&["caption-break", p]).1, "invalid_input");

    ok(&["emphasis", p, "--words", "m1.w6", "--off", "--apply"]);
    ok(&[
        "word-text",
        p,
        "--word",
        "m1.w7",
        "--text",
        "70.",
        "--apply",
    ]);
    assert_eq!(
        failure(&["emphasis", p, "--words", "m1.w7", "--off"]).1,
        "conflict",
        "nothing is marked or picked yet"
    );
    ok(&["captions", p, "--style", "keywords", "--apply"]);
    assert_eq!(caption(p, "c-m1.w4")["emphasis"], serde_json::json!([3]));
    ok(&["emphasis", p, "--words", "m1.w7", "--off", "--apply"]);
    assert!(caption(p, "c-m1.w4").get("emphasis").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn caption_text_is_written_kept_through_cuts_elsewhere_and_reset() {
    let dir = talking_project("caption-text");
    let p = dir.to_string_lossy().to_string();
    let p = p.as_str();
    let before = caption(p, "c-m1.w4");
    assert_eq!(before["text"], "echo foxtrot golf hotel.", "{before}");
    assert_eq!(before["edited"], false);
    assert_eq!(
        before["words"],
        serde_json::json!(["m1.w4", "m1.w5", "m1.w6", "m1.w7"])
    );

    let written = ok(&[
        "caption-text",
        p,
        "--cue",
        "c-m1.w4",
        "--text",
        "Echo, fox!",
        "--target",
        "9x16",
        "--apply",
    ]);
    assert_eq!(written["proposal"]["operation"]["type"], "set_caption_text");
    let after = caption(p, "c-m1.w4");
    assert_eq!(after["text"], "Echo, fox!");
    assert_eq!(after["edited"], true);
    assert_eq!(
        after["start"], before["start"],
        "the caption keeps its time"
    );

    ok(&["cut", p, "--words", "m1.w1", "--apply"]);
    let moved = caption(p, "c-m1.w4");
    assert_eq!(moved["text"], "Echo, fox!", "{moved}");
    assert!(moved["start"].as_f64().unwrap() < before["start"].as_f64().unwrap());

    ok(&["cut", p, "--words", "m1.w5", "--apply"]);
    assert_eq!(caption(p, "c-m1.w4")["text"], "echo golf hotel.");
    let keep = ok(&["captions", p, "--follow-transcript", "false", "--apply"]);
    assert_eq!(keep["proposal"]["operation"]["follow_transcript"], false);
    let kept = caption(p, "c-m1.w4");
    assert_eq!(kept["text"], "Echo, fox!");
    assert_eq!(
        kept["words"],
        serde_json::json!(["m1.w4", "m1.w6", "m1.w7"])
    );

    ok(&["captions", p, "--case", "upper", "--apply"]);
    assert_eq!(caption(p, "c-m1.w4")["text"], "ECHO, FOX!");
    let settings = ok(&["timeline", p])["captions_settings"].clone();
    assert_eq!(settings["case"], "upper", "{settings}");
    assert_eq!(settings["follow_transcript"], false);
    assert_eq!(settings["style"], "outline");

    ok(&[
        "caption-text",
        p,
        "--cue",
        "c-m1.w4",
        "--reset",
        "--target",
        "9x16",
        "--apply",
    ]);
    let reset = caption(p, "c-m1.w4");
    assert_eq!(
        (reset["text"].as_str(), reset["edited"].as_bool()),
        (Some("ECHO GOLF HOTEL."), Some(false))
    );

    for (args, code) in [
        (
            vec![
                "caption-text",
                p,
                "--cue",
                "c-m1.w4",
                "--reset",
                "--target",
                "9x16",
            ],
            "conflict",
        ),
        (
            vec!["caption-text", p, "--cue", "c-m1.w99", "--text", "x"],
            "not_found",
        ),
        (
            vec!["caption-text", p, "--cue", "c-m1.w4", "--text", "  "],
            "invalid_input",
        ),
        (vec!["caption-text", p, "--cue", "c-m1.w4"], "invalid_input"),
        (vec!["captions", p, "--size", "300"], "invalid_input"),
        (vec!["captions", p, "--lines", "3"], "invalid_input"),
        (vec!["captions", p, "--style", "fancy"], "invalid_input"),
        (vec!["captions", p], "invalid_input"),
    ] {
        assert_eq!(failure(&args).1, code, "{args:?}");
    }
}

fn word_text(p: &str, id: &str) -> Value {
    let t = ok(&["transcript", p, "--format", "words"]);
    t["media"][0]["words"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["id"] == id)
        .map(|w| w["text"].clone())
        .unwrap_or(Value::Null)
}

#[test]
fn a_word_spelled_another_way_shows_in_the_transcript_and_captions_until_undone() {
    let dir = talking_project("word-text");
    let p = dir.to_string_lossy().to_string();
    let p = p.as_str();
    let made = ok(&[
        "word-text",
        p,
        "--word",
        "m1.w5",
        "--text",
        " Fox  Trot ",
        "--apply",
    ]);
    assert_eq!(made["proposal"]["operation"]["type"], "set_word_text");
    assert_eq!(made["proposal"]["operation"]["was"], "foxtrot");
    assert_eq!(word_text(p, "m1.w5"), "Fox Trot");
    assert_eq!(caption(p, "c-m1.w4")["text"], "echo Fox Trot golf hotel.");

    ok(&["undo", p]);
    assert_eq!(word_text(p, "m1.w5"), "foxtrot");
    ok(&["redo", p]);
    ok(&["word-text", p, "--word", "m1.w5", "--reset", "--apply"]);
    assert_eq!(word_text(p, "m1.w5"), "foxtrot");

    for (args, code) in [
        (
            vec!["word-text", p, "--word", "m1.w5", "--reset"],
            "conflict",
        ),
        (
            vec!["word-text", p, "--word", "m1.w5", "--text", "foxtrot"],
            "conflict",
        ),
        (
            vec!["word-text", p, "--word", "m1.w99", "--text", "x"],
            "not_found",
        ),
        (
            vec!["word-text", p, "--word", "m1.w5", "--text", "  "],
            "invalid_input",
        ),
        (vec!["word-text", p, "--word", "m1.w5"], "invalid_input"),
    ] {
        assert_eq!(failure(&args).1, code, "{args:?}");
    }
}

#[test]
fn presets_list_every_format_and_the_encoders() {
    let dir = odd_project("presets-list");
    let r = ok(&["presets", &dir.to_string_lossy()]);
    let ids: Vec<&str> = r["presets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        vec![
            "youtube",
            "vertical",
            "square",
            "instagram-feed",
            "youtube-4k",
            "master",
            "audio-mp3",
            "audio-wav",
            "custom"
        ]
    );
    assert_eq!(r["encoders"]["libx264"], true, "{}", r["encoders"]);
    // The master is the footage's size (320x180 here, raised to 360 lines).
    let master = &r["presets"][5];
    assert_eq!(
        (master["width"].as_u64(), master["height"].as_u64()),
        (Some(640), Some(360))
    );
    assert_eq!(master["codec"], "prores");
    let p = dir.to_string_lossy();
    for shape in ["16x9", "9x16", "1x1", "4x5"] {
        ok(&["timeline", &p, "--target", shape]);
    }
    assert_eq!(
        failure(&["timeline", &p, "--target", "2x1"]).1,
        "invalid_input"
    );
}

#[test]
fn export_presets_name_their_files_and_plan_without_making_anything() {
    let dir = odd_project("presets-plan");
    let p = dir.to_string_lossy().to_string();
    let plan = ok(&[
        "export",
        &p,
        "--preset",
        "instagram-feed,audio-mp3,reels",
        "--name",
        "Clip 1",
        "--dry-run",
    ]);
    assert_eq!(plan["dry_run"], true);
    let files = plan["files"].as_array().unwrap();
    let path = |i: usize| files[i]["path"].as_str().unwrap().replace('\\', "/");
    assert!(
        path(0).ends_with("/exports/Clip-1-instagram-feed.mp4"),
        "{}",
        path(0)
    );
    assert!(
        path(1).ends_with("/exports/Clip-1-audio-mp3.mp3"),
        "{}",
        path(1)
    );
    assert!(
        path(2).ends_with("/exports/Clip-1-vertical.mp4"),
        "{}",
        path(2)
    );
    assert!(
        files[0]["estimated_bytes"].as_u64().unwrap()
            > files[1]["estimated_bytes"].as_u64().unwrap()
    );
    let args = |i: usize| files[i]["ffmpeg_args"].to_string();
    assert!(args(0).contains("[vout]"));
    assert!(!args(1).contains("[vout]"), "sound only: {}", args(1));
    assert!(args(1).contains("libmp3lame"));
    assert!(!dir.join("exports").exists(), "a dry run makes nothing");

    for args in [
        vec!["export", &p, "--preset", "nope"],
        vec!["export", &p, "--preset", "shorts", "--target", "9x16"],
        vec!["export", &p, "--preset", "shorts", "--quality", "high"],
        vec!["export", &p, "--preset", "shorts,shorts"],
        // An older id is the preset it became, so this lists it twice.
        vec!["export", &p, "--preset", "vertical,tiktok"],
        vec![
            "export",
            &p,
            "--preset",
            "shorts",
            "--set",
            "shorts.quality=best",
        ],
        vec![
            "export",
            &p,
            "--preset",
            "shorts",
            "--set",
            "youtube.quality=high",
        ],
        vec!["export", &p, "--preset", "shorts", "--set", "shorts.fps"],
        vec!["export", &p, "--set", "shorts.quality=high"],
        vec!["export", &p, "--hardware"],
    ] {
        assert_eq!(failure(&args).1, "invalid_input", "{args:?}");
    }
}

#[test]
fn export_presets_make_a_4x5_video_and_sound_only_and_check_both() {
    let dir = odd_project("presets-export");
    let p = dir.to_string_lossy().to_string();
    let r = cli(&[
        "export",
        &p,
        "--preset",
        "instagram-feed",
        "--preset",
        "audio-mp3",
        "--set",
        "instagram-feed.quality=small",
    ]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let result = &r.json["result"];
    assert_eq!(result["checks"]["passed"], true, "{result}");
    let files = result["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    for f in files {
        assert!(f["size_bytes"].as_u64().unwrap() > 0, "{f}");
        assert_eq!(f["passed"], true);
    }
    let video = ok(&["probe", files[0]["path"].as_str().unwrap()]);
    assert_eq!(
        (video["width"].as_u64(), video["height"].as_u64()),
        (Some(1080), Some(1350)),
        "{video}"
    );
    assert_eq!(
        colour_tags(files[0]["path"].as_str().unwrap()),
        "color_range=tv|color_space=bt709|color_transfer=bt709|color_primaries=bt709"
    );
    let sound = ok(&["probe", files[1]["path"].as_str().unwrap()]);
    assert_eq!(sound["has_video"], false, "{sound}");
    let names: Vec<&str> = result["checks"]["files"][1]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["loudness", "true_peak"]);
    assert_eq!(result["checks"]["files"][1]["preset"], "audio-mp3");
}

#[test]
fn zoom_punches_in_at_jump_cuts_and_pushes_in_slowly() {
    let dir = scratch("zoom");
    make_clip(&dir.join("a.mov"), 8.0, 30);
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    let (code, refused) = failure(&["zoom", &p, "--jump-cuts"]);
    assert_eq!(
        (code, refused.as_str()),
        (1, "not_found"),
        "no jump cut yet"
    );
    // Two jump cuts: 0–2, 3–5, 6–8 of one take.
    ok(&[
        "cut", &p, "--media", "m1", "--from", "2", "--to", "3", "--apply",
    ]);
    ok(&[
        "cut", &p, "--media", "m1", "--from", "5", "--to", "6", "--apply",
    ]);
    ok(&["zoom", &p, "--jump-cuts", "--apply"]);
    let scales = |p: &str| -> Vec<f64> {
        ok(&["timeline", p])["segments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["transform"]["scale"].as_f64().unwrap())
            .collect()
    };
    assert_eq!(scales(&p), vec![100.0, 112.0, 100.0]);
    ok(&["zoom", &p, "--at", "5", "--kind", "push", "--apply"]);
    let tl = ok(&["timeline", &p]);
    let keys = tl["segments"][2]["keyframes"].as_array().unwrap();
    let key_scales: Vec<f64> = keys
        .iter()
        .map(|k| k["values"]["scale"].as_f64().unwrap())
        .collect();
    assert_eq!(key_scales, vec![100.0, 106.0], "{keys:?}");
    ok(&["zoom", &p, "--at", "5", "--kind", "reset", "--apply"]);
    let tl = ok(&["timeline", &p]);
    assert!(tl["segments"][2]["keyframes"]
        .as_array()
        .unwrap()
        .is_empty());
    let (code, refused) = failure(&["zoom", &p, "--at", "1"]);
    assert_eq!(
        (code, refused.as_str()),
        (1, "invalid_input"),
        "--at needs --kind"
    );
}

#[test]
fn cloud_transcription_sends_opus_with_the_sign_in_and_keeps_the_words_it_hears() {
    use std::io::{BufRead, BufReader, Read, Write};
    let dir = odd_project("cloud-speech");
    let p = dir.to_string_lossy().to_string();
    // A DenkoCut cloud on this computer that answers one request.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let (mut head, mut length) = (String::new(), 0);
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().unwrap();
            }
            if line.trim().is_empty() {
                break;
            }
            head.push_str(&line);
        }
        let mut sound = vec![0; length];
        reader.read_exact(&mut sound).unwrap();
        let body = r#"{"language":"en","words":[{"text":"Hello","start":0.5,"end":0.9},{"text":"there.","start":1.0,"end":1.6}],"seconds":5.02,"credits":1}"#;
        let answer = [
            "HTTP/1.1 200 OK".to_string(),
            "Content-Type: application/json".into(),
            format!("Content-Length: {}", body.len()),
            "Connection: close".into(),
            String::new(),
            body.into(),
        ]
        .join("\r\n");
        (&stream).write_all(answer.as_bytes()).unwrap();
        (head, sound)
    });
    let out = Command::new(env!("CARGO_BIN_EXE_denkocut"))
        .args([
            "--json",
            "--as",
            "human",
            "transcribe",
            &p,
            "--engine",
            "denkocut",
        ])
        .env("DENKOCUT_CLOUD_AI_URL", &url)
        .env("DENKOCUT_CLOUD_TOKEN", "tok-test")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let json: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    // Checked first: a run that failed never reached the cloud, which would wait for it forever.
    assert_eq!(json["ok"], true, "{stdout}");
    let (head, sound) = served.join().unwrap();
    assert!(head.starts_with("POST /v1/speech?seconds=5.0"), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("authorization: bearer tok-test"),
        "{head}"
    );
    // 16 kbps Opus: about 2 KB a second, not FLAC's 20 or so.
    assert!(sound.starts_with(b"OggS"), "the sound isn't Ogg");
    assert!(sound.len() < 20_000, "{} bytes for 5 s", sound.len());
    let words = ok(&["transcript", &p]);
    let text = words.to_string();
    assert!(text.contains("Hello") && text.contains("there."), "{text}");
}

#[test]
fn a_synced_project_tags_new_ids_with_the_computer_and_counts_past_other_computers() {
    let dir = odd_project("sync-ids");
    let p = dir.to_string_lossy().to_string();
    let cut = |from: f64| {
        let (from, to) = (format!("{from:.2}"), format!("{:.2}", from + 0.1));
        ok(&["cut", &p, "--media", "m1", "--from", &from, "--to", &to])["proposal"]["id"].clone()
    };
    assert_eq!(cut(0.5), "p1");
    assert_eq!(
        cli(&["--as", "agent:test", "sync", &p, "--on"]).json["code"],
        "conflict"
    );
    let on = ok(&["--as", "human", "sync", &p, "--on"]);
    let tag = on["computer"].as_str().unwrap().to_string();
    assert_eq!(
        (on["shared"].clone(), on["format_version"].clone()),
        (Value::Bool(true), Value::from(4))
    );
    assert_eq!(tag.len(), 6);
    assert_eq!(cut(1.5), format!("p2-{tag}"));
    // A change another computer made, synced in: numbering carries on past it.
    let history = dir.join(".denkocut").join("history.jsonl");
    let mut lines = std::fs::read_to_string(&history).unwrap();
    let theirs = lines
        .lines()
        .last()
        .unwrap()
        .replace(&format!("\"p2-{tag}\""), "\"p7-zzzzzz\"");
    lines.push_str(&theirs);
    lines.push('\n');
    std::fs::write(&history, lines).unwrap();
    assert_eq!(cut(2.5), format!("p8-{tag}"));
    let made = ok(&["version", &p, "--action", "new", "--name", "Short"]);
    assert_eq!(made["created"], format!("alt1-{tag}"));
    // The copy counts Main's lines and is a line of the new version, so it
    // reads the same wherever other computers' lines land in the file.
    let text = std::fs::read_to_string(&history).unwrap();
    let fork: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(
        (
            fork["event"].clone(),
            fork["version"].clone(),
            fork["lines"].clone()
        ),
        (
            "fork".into(),
            Value::from(format!("alt1-{tag}")),
            Value::from(4)
        )
    );
    assert_eq!(cut(3.5), format!("p9-{tag}"));
    let timeline = ok(&["proposals", &p, "--all"]).to_string();
    for id in [
        "p1",
        &format!("p2-{tag}"),
        "p7-zzzzzz",
        &format!("p8-{tag}"),
        &format!("p9-{tag}"),
    ] {
        assert!(
            timeline.contains(&format!("\"{id}\"")),
            "{id} in {timeline}"
        );
    }
    make_clip(&dir.join("second.mov"), 1.0, 30);
    let added = ok(&["add", &p, &dir.join("second.mov").to_string_lossy()]);
    assert_eq!(
        added["outcome"]["added"],
        serde_json::json!([format!("m2-{tag}")])
    );
    let words = ok(&["status", &p]).to_string();
    assert!(words.contains(&format!("m2-{tag}")), "{words}");
    assert_eq!(ok(&["sync", &p])["computer"], tag.as_str());
    // Someone editing Main on another computer, as the last sync heard:
    // changes to Main wait, and this computer's own version goes on.
    let state_path = dir.join(".denkocut").join("sync").join("state.json");
    let mut state: Value =
        serde_json::from_str(&std::fs::read_to_string(&state_path).unwrap()).unwrap();
    state["holds"] = serde_json::json!([{
        "version": "main", "computer": "elsewhere", "user": { "id": "u2", "name": "Sam" }, "until": 4_102_444_800u64
    }]);
    std::fs::write(&state_path, state.to_string()).unwrap();
    ok(&["version", &p, "--action", "switch", "--id", "main"]);
    let refused = cli(&["cut", &p, "--media", "m1", "--from", "4.5", "--to", "4.6"]).json;
    assert_eq!(refused["code"], "locked", "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .starts_with("Sam is editing Main"),
        "{refused}"
    );
    assert_eq!(ok(&["sync", &p])["sync"]["holds"][0]["user"]["name"], "Sam");
    ok(&[
        "version",
        &p,
        "--action",
        "switch",
        "--id",
        &format!("alt1-{tag}"),
    ]);
    assert_eq!(cut(4.5), format!("p10-{tag}"));
}

/// A DenkoCut cloud on this computer that keeps one synced project in memory
/// (its revision, project file and small files) and records each request.
fn fake_sync_cloud() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        let (mut rev, mut doc, mut files) = (0u64, serde_json::json!({}), serde_json::Map::new());
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut length) = (String::new(), 0);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let mut words = first.split_whitespace();
            let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
            let path = path.split('?').next().unwrap_or("");
            log.lock().unwrap().push(format!("{method} {path}"));
            let view = serde_json::json!({
                "syncId": "s", "rev": rev, "doc": doc, "counts": {}, "files": files,
                "footage": [], "holds": [], "storage": { "used": 0, "quota": 1000 }
            });
            let answer = match (method, path.rsplit('/').next().unwrap_or("")) {
                ("POST", "check") => {
                    serde_json::json!({ "known": [], "storage": { "used": 0, "quota": 1000 } })
                }
                ("PUT", "doc") => {
                    rev += 1;
                    doc = body["doc"].clone();
                    serde_json::json!({ "rev": rev })
                }
                ("PUT", "files") => {
                    files.insert(
                        body["name"].as_str().unwrap_or("").to_string(),
                        serde_json::json!({ "hash": body["hash"] }),
                    );
                    serde_json::json!({ "ok": true })
                }
                ("POST", "pull") => {
                    serde_json::json!({ "versions": {}, "holds": [], "more": false })
                }
                _ => view,
            }
            .to_string();
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
            (&stream).write_all(reply.as_bytes()).unwrap();
        }
    });
    (url, seen)
}

#[test]
fn an_idle_sync_is_one_call_and_footage_waits_for_its_own_run() {
    let dir = odd_project("sync-idle");
    let p = dir.to_string_lossy().to_string();
    let (url, seen) = fake_sync_cloud();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_denkocut"))
            .args(["--json", "--as", "human"])
            .args(args)
            .env("DENKOCUT_CLOUD_URL", &url)
            .env("DENKOCUT_CLOUD_TOKEN", "tok-test")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let json: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
        assert_eq!(json["ok"], true, "{args:?}: {stdout}");
        json["result"].clone()
    };
    let calls = |seen: &std::sync::Arc<std::sync::Mutex<Vec<String>>>| {
        std::mem::take(&mut *seen.lock().unwrap())
    };

    let preview = run(&["sync", &p, "--on", "--dry-run"]);
    let size = std::fs::metadata(dir.join("odd.mov")).unwrap().len();
    assert_eq!(
        preview["would_upload"],
        serde_json::json!({ "files": 1, "bytes": size })
    );
    assert_eq!(preview["storage"]["quota"], 1000);
    assert_eq!(calls(&seen), ["POST /v1/sync/check"]);
    assert_eq!(ok(&["sync", &p])["shared"], false);

    run(&["sync", &p, "--on"]);
    let first = run(&["sync", &p, "--now"]);
    assert!(calls(&seen).len() > 1);
    assert_eq!(first["synced"]["footage_pending"], 1, "{first}");
    assert_eq!(first["synced"]["footage_sent"], serde_json::json!([]));

    let idle = run(&["sync", &p, "--now"]);
    assert_eq!(calls(&seen).len(), 1, "{idle}");
    assert_eq!(idle["synced"]["footage_pending"], 1);
}
