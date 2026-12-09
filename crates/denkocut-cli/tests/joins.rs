// SPDX-License-Identifier: AGPL-3.0-only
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

fn make_clip(path: &Path, seconds: f64, picture: &str, tone: u32) {
    let video = if picture == "testsrc" {
        "testsrc=size=320x180:rate=30".to_string()
    } else {
        format!("color=c={picture}:s=320x180:r=30")
    };
    let audio = if tone == 0 {
        "anullsrc=r=48000:cl=stereo".to_string()
    } else {
        format!("sine=frequency={tone}:sample_rate=48000")
    };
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
        .arg(video)
        .args(["-f", "lavfi", "-i"])
        .arg(audio)
        .args(["-t", &seconds.to_string()])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(path)
        .status()
        .expect("run ffmpeg (these tests need it on PATH)");
    assert!(status.success(), "ffmpeg could not make {}", path.display());
}

struct Run {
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
    Run { json, stdout }
}

fn ok(args: &[&str]) -> Value {
    let r = cli(args);
    assert_eq!(r.json["ok"], true, "denkocut {args:?}: {}", r.stdout);
    r.json["result"].clone()
}

fn code(args: &[&str]) -> String {
    let r = cli(args);
    assert_eq!(
        r.json["ok"], false,
        "denkocut {args:?} should fail: {}",
        r.stdout
    );
    r.json["code"].as_str().unwrap_or("").to_string()
}

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

fn silences(file: &str) -> Vec<(f64, f64)> {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostats", "-i", file])
        .args(["-af", "silencedetect=noise=-45dB:d=0.15", "-f", "null", "-"])
        .output()
        .expect("run ffmpeg");
    let log = String::from_utf8_lossy(&out.stderr);
    let value = |line: &str, key: &str| -> Option<f64> {
        let rest = &line[line.find(key)? + key.len()..];
        rest.split_whitespace()
            .next()?
            .trim_end_matches('|')
            .parse()
            .ok()
    };
    let mut out = Vec::new();
    let mut start = None;
    for line in log.lines() {
        if let Some(s) = value(line, "silence_start: ") {
            start = Some(s);
        }
        if let Some(e) = value(line, "silence_end: ") {
            out.push((start.take().unwrap_or(0.0).max(0.0), e));
        }
    }
    if let Some(s) = start {
        out.push((s.max(0.0), f64::INFINITY));
    }
    out
}

fn duration(file: &str) -> f64 {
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
        .expect("run ffprobe");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0.0)
}

fn colour(file: &str, t: f64, side: &str) -> (u8, u8, u8) {
    let x = if side == "left" { "0" } else { "iw*3/4" };
    let out = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            &t.to_string(),
            "-i",
            file,
        ])
        .args(["-frames:v", "1", "-vf"])
        .arg(format!("crop=iw/4:ih:{x}:0,scale=1:1"))
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .expect("run ffmpeg");
    let px = out.stdout;
    assert!(px.len() >= 3, "no frame at {t}");
    (px[0], px[1], px[2])
}

fn is_blue((r, _, b): (u8, u8, u8)) -> bool {
    b > 150 && r < 80
}
fn is_red((r, _, b): (u8, u8, u8)) -> bool {
    r > 150 && b < 80
}

/// Three 5 s clips trimmed to 3 s each, so every cut has a second of
/// footage cut away on each side: m1 0–3, m2 1–4, m3 1–4.
fn three_clips(name: &str, tones: [u32; 3], pictures: [&str; 3]) -> (PathBuf, String) {
    let dir = scratch(name);
    for (k, (tone, picture)) in tones.iter().zip(pictures).enumerate() {
        make_clip(&dir.join(format!("c{}.mov", k + 1)), 5.0, picture, *tone);
    }
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    for (m, a, b) in [("m1", "0", "3"), ("m2", "1", "4"), ("m3", "1", "4")] {
        ok(&[
            "clip", &p, "--media", m, "--start", a, "--end", b, "--apply",
        ]);
    }
    (dir, p)
}

#[test]
fn a_j_cut_starts_the_next_sound_early_and_an_l_cut_carries_the_sound_on() {
    // Silence, a tone, silence: the tone's start and end are easy to find.
    let (_dir, p) = three_clips("j-and-l", [0, 1000, 0], ["testsrc"; 3]);
    ok(&["audio", &p, "--no-crossfade", "--apply"]);
    let j = ok(&[
        "audio-cut",
        &p,
        "--at",
        "3",
        "--kind",
        "j",
        "--seconds",
        "0.5",
        "--apply",
    ]);
    assert_eq!(j["seconds_used"], 0.5, "{j}");
    assert_eq!(j["shortened_because"], Value::Null);
    ok(&[
        "audio-cut",
        &p,
        "--at",
        "6.1",
        "--kind",
        "l",
        "--seconds",
        "0.5",
        "--apply",
    ]);
    let timeline = ok(&["timeline", &p]);
    assert_eq!(
        timeline["cuts"][0]["audio"]["kind"], "j",
        "{}",
        timeline["cuts"]
    );
    assert_eq!(timeline["cuts"][1]["audio"]["seconds"], 0.5);
    assert_eq!(timeline["audio_settings"]["crossfade_frames"], 0);
    assert_eq!(timeline["duration"], 9.0, "nothing changes length");

    let render = ok(&["render", &p, "--captions", "none"]);
    let file = render["output"].as_str().unwrap();
    assert!(near(duration(file), 9.0, 0.05), "{}", duration(file));
    let quiet = silences(file);
    // The tone plays from 2.5 s (half a second before its picture) to 6.5 s
    // (half a second after it).
    assert_eq!(quiet.len(), 2, "{quiet:?}");
    assert!(near(quiet[0].1, 2.5, 0.04), "the J cut: {quiet:?}");
    assert!(near(quiet[1].0, 6.5, 0.04), "the L cut: {quiet:?}");

    let long = ok(&[
        "audio-cut",
        &p,
        "--at",
        "3",
        "--kind",
        "j",
        "--seconds",
        "1.5",
    ]);
    assert_eq!(long["seconds_used"], 1.0, "{long}");
    assert!(long["shortened_because"]
        .as_str()
        .unwrap()
        .contains("footage"));
    ok(&[
        "audio-cut",
        &p,
        "--at",
        "3",
        "--kind",
        "straight",
        "--apply",
    ]);
    assert_eq!(
        code(&["audio-cut", &p, "--at", "3", "--kind", "straight"]),
        "conflict"
    );
    assert_eq!(
        code(&[
            "audio-cut",
            &p,
            "--at",
            "3",
            "--kind",
            "j",
            "--seconds",
            "3"
        ]),
        "invalid_input"
    );
}

#[test]
fn new_projects_crossfade_the_sound_and_it_can_be_set() {
    let (_dir, p) = three_clips("crossfade", [300, 500, 700], ["testsrc"; 3]);
    let timeline = ok(&["timeline", &p]);
    assert_eq!(timeline["audio_settings"]["crossfade_frames"], 2);
    let fade = timeline["cuts"][0]["audio"]["crossfade"].as_f64().unwrap();
    assert!(near(fade, 2.0 / 30.0, 0.002), "{fade}");
    let export = ok(&["export", &p, "--target", "16x9", "--captions", "none"]);
    assert_eq!(export["checks"]["passed"], true, "{}", export["checks"]);
    let set = ok(&["audio", &p, "--crossfade-frames", "6", "--apply"]);
    assert_eq!(set["audio_settings"]["crossfade_frames"], 6);
    assert_eq!(
        code(&["audio", &p, "--crossfade-frames", "13"]),
        "invalid_input"
    );
    assert_eq!(code(&["audio", &p]), "invalid_input");
    ok(&[
        "track", &p, "set", "--id", "a1", "--locked", "true", "--apply",
    ]);
    assert_eq!(code(&["audio", &p, "--no-crossfade"]), "locked");
    assert_eq!(
        code(&["audio-cut", &p, "--at", "3", "--kind", "l"]),
        "locked"
    );
}

#[test]
fn transitions_keep_the_length_and_wipes_and_pushes_come_in_from_the_left() {
    let (_dir, p) = three_clips("wipe-push", [300, 500, 700], ["red", "blue", "red"]);
    let wipe = ok(&[
        "transition",
        &p,
        "--at",
        "3",
        "--kind",
        "wipe",
        "--duration",
        "1",
        "--apply",
    ]);
    assert_eq!(wipe["seconds_used"], 1.0, "{wipe}");
    let push = ok(&[
        "transition",
        &p,
        "--at",
        "6",
        "--kind",
        "push",
        "--seconds",
        "1",
        "--apply",
    ]);
    assert_eq!(push["seconds_used"], 1.0, "{push}");
    let timeline = ok(&["timeline", &p]);
    assert_eq!(timeline["cuts"][0]["transition"]["kind"], "wipe");
    assert_eq!(timeline["cuts"][1]["transition"]["kind"], "push");
    let export = ok(&["export", &p, "--target", "16x9", "--captions", "none"]);
    assert_eq!(export["checks"]["passed"], true, "{}", export["checks"]);
    let file = export["render"]["output"].as_str().unwrap();
    assert!(near(duration(file), 9.0, 0.05), "{}", duration(file));
    assert!(is_blue(colour(file, 3.0, "left")) && is_red(colour(file, 3.0, "right")));
    assert!(is_red(colour(file, 6.0, "left")) && is_blue(colour(file, 6.0, "right")));

    // Only half a second of m2 cut away before its piece: shortened.
    ok(&[
        "clip", &p, "--media", "m2", "--start", "0.5", "--end", "3.5", "--apply",
    ]);
    let short = ok(&[
        "transition",
        &p,
        "--at",
        "3",
        "--kind",
        "dissolve",
        "--duration",
        "2",
    ]);
    assert_eq!(short["seconds_used"], 1.0, "{short}");
    assert!(short["shortened_because"]
        .as_str()
        .unwrap()
        .contains("before"));
    ok(&["transition", &p, "--at", "3", "--kind", "white", "--apply"]);
    assert_eq!(
        ok(&["timeline", &p])["cuts"][0]["transition"]["kind"],
        "white"
    );
    ok(&[
        "transition",
        &p,
        "add",
        "--at",
        "3",
        "--kind",
        "dip",
        "--apply",
    ]);
    assert_eq!(
        ok(&["timeline", &p])["cuts"][0]["transition"]["kind"],
        "black"
    );
    ok(&["transition", &p, "--at", "3", "--kind", "none", "--apply"]);
    assert_eq!(ok(&["timeline", &p])["cuts"][0]["transition"], Value::Null);
}

#[test]
fn deleting_with_a_gap_leaves_black_and_silence_until_the_gap_is_closed() {
    let dir = scratch("gaps");
    make_clip(&dir.join("talk.mov"), 6.0, "testsrc", 440);
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    ok(&["split", &p, "--at", "2", "--apply"]);
    ok(&["split", &p, "--at", "4", "--apply"]);
    let dry = ok(&["delete", &p, "--at", "3", "--gap", "true", "--dry-run"]);
    assert_eq!(
        (dry["dry_run"].clone(), dry["planned_duration"].clone()),
        (Value::Bool(true), 6.0.into())
    );
    let gap = ok(&["delete", &p, "--at", "3", "--gap", "true", "--apply"]);
    assert_eq!(gap["seconds_removed"], 2.0, "{gap}");
    assert_eq!(gap["planned_duration"], 6.0, "a gap keeps the length");
    let timeline = ok(&["timeline", &p]);
    let kinds: Vec<&str> = timeline["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["kind"].as_str().unwrap_or("piece"))
        .collect();
    assert_eq!(kinds, ["piece", "gap", "piece"], "{}", timeline["segments"]);
    assert_eq!(timeline["segments"][1]["out_start"], 2.0);
    assert_eq!(timeline["segments"][1]["out_end"], 4.0);

    let export = ok(&["export", &p, "--target", "16x9", "--captions", "none"]);
    assert_eq!(export["checks"]["passed"], true, "{}", export["checks"]);
    let file = export["render"]["output"].as_str().unwrap();
    assert!(near(duration(file), 6.0, 0.05));
    let quiet = silences(file);
    assert_eq!(quiet.len(), 1, "{quiet:?}");
    assert!(
        near(quiet[0].0, 2.0, 0.04) && near(quiet[0].1, 4.0, 0.04),
        "{quiet:?}"
    );
    assert!(colour(file, 3.0, "left").0 < 20, "the gap is black");

    let closed = ok(&["close-gaps", &p, "--track", "v1", "--apply"]);
    assert_eq!(closed["planned_duration"], 4.0, "{closed}");
    assert_eq!(code(&["close-gaps", &p, "--track", "v1"]), "conflict");
    let closing = ok(&["delete", &p, "--from", "0.5", "--to", "1.5", "--apply"]);
    assert_eq!(closing["seconds_removed"], 1.0);
    assert_eq!(closing["planned_duration"], 3.0);
    assert_eq!(
        code(&["delete", &p, "--at", "1", "--from", "1", "--to", "2"]),
        "invalid_input"
    );
    assert_eq!(code(&["delete", &p, "--at", "30"]), "not_found");
}

#[test]
fn replace_and_insert_splice_footage_in_and_say_how_much() {
    let dir = scratch("splice");
    make_clip(&dir.join("a.mov"), 6.0, "red", 300);
    make_clip(&dir.join("b.mov"), 6.0, "blue", 600);
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    // Only m1 in the main video: m2 is the other take.
    ok(&["clip", &p, "--media", "m2", "--leave-out", "--apply"]);
    assert_eq!(ok(&["status", &p])["edit"]["planned_duration"], 6.0);

    let inserted = ok(&[
        "insert",
        &p,
        "--at",
        "2",
        "--with-media",
        "m2",
        "--with-from",
        "1",
        "--with-to",
        "3",
        "--apply",
    ]);
    assert_eq!(inserted["seconds_added"], 2.0, "{inserted}");
    assert_eq!(inserted["planned_duration"], 8.0);
    let id = inserted["proposal"]["id"].as_str().unwrap().to_string();
    let timeline = ok(&["timeline", &p]);
    let spliced = &timeline["segments"][1];
    assert_eq!(
        (spliced["kind"].clone(), spliced["insert"].clone()),
        ("insert".into(), id.clone().into())
    );
    assert_eq!(
        (spliced["out_start"].clone(), spliced["out_end"].clone()),
        (2.0.into(), 4.0.into())
    );

    let swapped = ok(&[
        "replace",
        &p,
        "--at",
        "3",
        "--with-media",
        "m2",
        "--with-from",
        "4",
        "--with-to",
        "5",
        "--apply",
    ]);
    assert_eq!(swapped["seconds_removed"], 2.0, "{swapped}");
    assert_eq!(swapped["seconds_added"], 1.0);
    assert_eq!(swapped["planned_duration"], 7.0);
    assert_eq!(swapped["proposal"]["operation"]["type"], "replace_range");
    let first = ok(&[
        "replace",
        &p,
        "--from",
        "0",
        "--to",
        "1",
        "--with-media",
        "m2",
        "--with-from",
        "0",
        "--with-to",
        "1.5",
        "--apply",
    ]);
    assert_eq!(
        (
            first["seconds_removed"].clone(),
            first["seconds_added"].clone()
        ),
        (1.0.into(), 1.5.into())
    );
    let render = ok(&["render", &p, "--captions", "none"]);
    let file = render["output"].as_str().unwrap();
    assert!(near(duration(file), 7.5, 0.05), "{}", duration(file));
    assert!(is_blue(colour(file, 0.5, "left")), "m2 plays first now");
    assert!(is_red(colour(file, 2.0, "left")));
    ok(&["undo", &p]);
    assert_eq!(ok(&["status", &p])["edit"]["planned_duration"], 7.0);
    let gone = ok(&["delete", &p, "--at", "2.5", "--apply"]);
    assert_eq!(gone["seconds_removed"], 1.0, "{gone}");
    assert_eq!(gone["planned_duration"], 6.0);
    assert_eq!(
        code(&[
            "insert",
            &p,
            "--at",
            "1",
            "--with-media",
            "m2",
            "--with-from",
            "1",
            "--with-to",
            "9"
        ]),
        "invalid_input"
    );
    assert_eq!(
        code(&[
            "insert",
            &p,
            "--at",
            "1",
            "--with-media",
            "m9",
            "--with-from",
            "1",
            "--with-to",
            "2"
        ]),
        "not_found"
    );
}

fn history(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(".denkocut").join("history.jsonl")).unwrap()
}

#[test]
fn versions_keep_their_own_changes_in_one_append_only_history() {
    let dir = scratch("versions");
    make_clip(&dir.join("talk.mov"), 6.0, "testsrc", 440);
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    let list = ok(&["version", &p]);
    assert_eq!(list["current"], "main");
    assert_eq!(list["versions"][0]["name"], "Main");
    ok(&[
        "cut", &p, "--media", "m1", "--from", "1", "--to", "2", "--apply",
    ]);
    let before = history(&dir);

    let made = ok(&["version", &p, "--action", "new", "--name", "Short"]);
    assert_eq!(made["created"], "alt1", "{made}");
    assert_eq!(made["current"], "alt1");
    let alt = &made["versions"][1];
    assert_eq!(
        (
            alt["name"].clone(),
            alt["from"].clone(),
            alt["current"].clone()
        ),
        ("Short".into(), "main".into(), true.into())
    );
    assert_eq!(ok(&["status", &p])["edit"]["planned_duration"], 5.0);
    let cut = ok(&[
        "cut", &p, "--media", "m1", "--from", "3", "--to", "4", "--apply",
    ]);
    assert_eq!(cut["planned_duration"], 4.0);
    assert_eq!(ok(&["status", &p])["version"]["id"], "alt1");

    ok(&["version", &p, "--action", "switch", "--id", "main"]);
    assert_eq!(ok(&["status", &p])["edit"]["planned_duration"], 5.0);
    let ids: Vec<String> = ok(&["proposals", &p, "--all"])["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, ["p1"]);
    let main_cut = ok(&[
        "cut", &p, "--media", "m1", "--from", "0", "--to", "0.5", "--apply",
    ]);
    assert_eq!(
        main_cut["proposal"]["id"], "p3",
        "ids stay unique across versions"
    );
    assert_eq!(main_cut["planned_duration"], 4.5);
    ok(&["version", &p, "--action", "switch", "--id", "alt1"]);
    assert_eq!(ok(&["status", &p])["edit"]["planned_duration"], 4.0);
    ok(&["undo", &p]);
    assert_eq!(ok(&["status", &p])["edit"]["planned_duration"], 5.0);
    ok(&["version", &p, "--action", "switch", "--id", "main"]);
    assert_eq!(ok(&["status", &p])["edit"]["planned_duration"], 4.5);

    ok(&[
        "version", &p, "--action", "rename", "--id", "alt1", "--name", "Tight",
    ]);
    let list = ok(&["version", &p]);
    assert_eq!(list["versions"][1]["name"], "Tight");
    assert_eq!(list["versions"][0]["changes"], 2);
    assert_eq!(list["versions"][1]["changes"], 1);

    let after = history(&dir);
    assert!(after.starts_with(&before), "the history was rewritten");
    for line in after.lines() {
        let v: Value = serde_json::from_str(line).unwrap();
        let tagged = v.get("version").is_some();
        let alt1 = v["version"] == "alt1";
        assert!(!tagged || alt1, "{line}");
    }
    let file: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join(".denkocut").join("project.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(file["format_version"], 3);
    assert_eq!(file.get("current_version"), None, "Main is the default");
    assert_eq!(
        code(&["version", &p, "--action", "switch", "--id", "alt9"]),
        "not_found"
    );
    assert_eq!(
        code(&["version", &p, "--action", "switch", "--id", "main"]),
        "conflict"
    );
    assert_eq!(
        code(&["version", &p, "--action", "rename", "--id", "alt1"]),
        "invalid_input"
    );
}

#[test]
fn delete_at_a_gap_closes_that_gap_and_a_range_closes_the_gaps_inside_it() {
    let dir = scratch("gap-delete");
    make_clip(&dir.join("talk.mov"), 8.0, "testsrc", 440);
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    for at in ["2", "3", "5", "6"] {
        ok(&["split", &p, "--at", at, "--apply"]);
    }
    // Two gaps: 2–3 and 5–6.
    ok(&["delete", &p, "--at", "2.5", "--gap", "true", "--apply"]);
    ok(&["delete", &p, "--at", "5.5", "--gap", "true", "--apply"]);
    assert_eq!(ok(&["status", &p])["edit"]["planned_duration"], 8.0);

    let dry = ok(&["delete", &p, "--at", "5.5", "--dry-run"]);
    assert_eq!(dry["planned_duration"], 7.0, "{dry}");
    assert_eq!(dry["seconds_removed"], 1.0, "{dry}");
    assert_eq!(
        code(&["delete", &p, "--at", "5.5", "--gap", "true"]),
        "conflict"
    );
    ok(&["delete", &p, "--at", "5.5", "--apply"]);
    let timeline = ok(&["timeline", &p]);
    let gaps: Vec<f64> = timeline["cuts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["gap"].as_f64().filter(|g| *g > 0.0))
        .collect();
    assert_eq!(gaps, [1.0], "the gap at 2–3 is still there");

    let range = ok(&["delete", &p, "--from", "1.5", "--to", "3.5", "--dry-run"]);
    assert_eq!(range["seconds_removed"], 2.0, "{range}");
    assert_eq!(range["planned_duration"], 5.0, "{range}");
    let only = ok(&["delete", &p, "--from", "2", "--to", "3", "--apply"]);
    assert_eq!(only["planned_duration"], 6.0, "{only}");
    ok(&["delete", &p, "--at", "3", "--gap", "true", "--apply"]);
    assert_eq!(
        code(&["delete", &p, "--from", "1", "--to", "3"]),
        "invalid_input"
    );
}

#[test]
fn insert_at_a_cut_lands_at_the_cut_whichever_way_its_ends_snap() {
    let dir = scratch("insert-at-cut");
    make_clip(&dir.join("a.mov"), 8.0, "red", 300);
    make_clip(&dir.join("b.mov"), 3.0, "blue", 600);
    let p = dir.to_string_lossy().to_string();
    ok(&["init", &p]);
    ok(&["clip", &p, "--media", "m2", "--leave-out", "--apply"]);
    // Cut ends off the frame grid, as pause removals leave them: m1 2–3.987
    // keeps from 3.987 (4.0 on the grid, later) and 5–6.01 keeps from 6.01
    // (6.0 on the grid, earlier). So: m1 0–2, 4–5, 6–8; cuts at 2 and 3.
    ok(&[
        "cut", &p, "--media", "m1", "--from", "2", "--to", "3.987", "--apply",
    ]);
    ok(&[
        "cut", &p, "--media", "m1", "--from", "5", "--to", "6.01", "--apply",
    ]);
    let pieces = |p: &str| -> Vec<(String, f64, f64)> {
        ok(&["timeline", p])["segments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["media_id"].as_str().unwrap_or("").to_string(),
                    s["src_start"].as_f64().unwrap_or(-1.0),
                    s["out_start"].as_f64().unwrap_or(-1.0),
                )
            })
            .collect()
    };
    let m = |id: &str, src: f64, out: f64| (id.to_string(), src, out);
    assert_eq!(
        pieces(&p),
        [m("m1", 0.0, 0.0), m("m1", 4.0, 2.0), m("m1", 6.0, 3.0)]
    );
    for (at, expected) in [
        (
            "2",
            vec![
                m("m1", 0.0, 0.0),
                m("m2", 0.0, 2.0),
                m("m1", 4.0, 3.0),
                m("m1", 6.0, 4.0),
            ],
        ),
        (
            "3",
            vec![
                m("m1", 0.0, 0.0),
                m("m1", 4.0, 2.0),
                m("m2", 0.0, 3.0),
                m("m1", 6.0, 4.0),
            ],
        ),
        (
            "1",
            vec![
                m("m1", 0.0, 0.0),
                m("m2", 0.0, 1.0),
                m("m1", 1.0, 2.0),
                m("m1", 4.0, 3.0),
                m("m1", 6.0, 4.0),
            ],
        ),
    ] {
        ok(&[
            "insert",
            &p,
            "--at",
            at,
            "--with-media",
            "m2",
            "--with-from",
            "0",
            "--with-to",
            "1",
            "--apply",
        ]);
        assert_eq!(pieces(&p), expected, "inserted at {at}");
        ok(&["undo", &p]);
    }
}
