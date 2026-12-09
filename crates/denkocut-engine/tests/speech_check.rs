// SPDX-License-Identifier: AGPL-3.0-only
//! The clip is an FFmpeg tone, so FFmpeg must be on PATH; the test is skipped
//! when the speech check (whisper-vad-speech-segments and Silero VAD) isn't on
//! this computer.
// Test helpers may unwrap and panic: a failing test is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use denkocut_engine::commands::{run_json, Ctx};
use denkocut_engine::model::Author;
use denkocut_engine::tools::Tools;
use serde_json::{json, Value};

fn ok(name: &str, args: Value) -> Value {
    let ctx = Ctx::new(Author::parse("agent:test"), Arc::new(|_: &str| {}));
    run_json(name, args.clone(), &ctx).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

#[test]
fn a_clip_where_no_one_speaks_is_left_out_and_remembered() {
    if Tools::locate().speech_check().is_none() {
        eprintln!("skipped: the speech check isn't on this computer");
        return;
    }
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("speech-check");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let status = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30"])
        .args(["-f", "lavfi", "-i", "sine=frequency=220"])
        .args(["-t", "3", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .args(["-c:a", "aac"])
        .arg(dir.join("tone.mov"))
        .status()
        .expect("run ffmpeg (this test needs it on PATH)");
    assert!(status.success());
    let p = dir.to_string_lossy().to_string();
    ok("init", json!({ "folder": p }));

    // Before the check, a dry run can't know: it would transcribe the clip.
    let r = ok(
        "transcribe",
        json!({ "project": p, "speech_only": true, "dry_run": true }),
    );
    assert_eq!(r["would_transcribe"].as_array().map(Vec::len), Some(1));

    let r = ok(
        "transcribe",
        json!({ "project": p, "speech_only": true, "low_priority": true }),
    );
    let left_out = &r["transcribed"][0];
    assert_eq!(left_out["no_speech"], true, "{r}");
    assert_eq!(left_out["speech_seconds"], 0.0);

    let clip = &ok("status", json!({ "project": p }))["clips"][0];
    assert_eq!(clip["transcribed"], false);
    assert_eq!(clip["speech_seconds"], 0.0);
    let r = ok(
        "transcribe",
        json!({ "project": p, "speech_only": true, "dry_run": true }),
    );
    assert_eq!(r["would_transcribe"], json!([]));
}
