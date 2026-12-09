// SPDX-License-Identifier: AGPL-3.0-only
//! The kit lives in DENKOCUT_CONFIG_DIR here, so the real settings folder is
//! never touched. No media or FFmpeg needed.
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

fn cli(config: &Path, args: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_denkocut"))
        .env("DENKOCUT_CONFIG_DIR", config)
        .arg("--json")
        .args(args)
        .output()
        .expect("run denkocut");
    let stdout = String::from_utf8(out.stdout).expect("utf-8");
    serde_json::from_str(stdout.trim()).unwrap_or_else(|_| panic!("JSON from {args:?}: {stdout}"))
}

#[test]
fn the_brand_kit_lives_on_this_computer_and_the_brand_style_uses_it() {
    let root = scratch("brand-kit");
    let config = root.join("settings");
    let project = root.join("project");
    let p = project.to_string_lossy().to_string();
    assert_eq!(cli(&config, &["init", &p, "--new"])["ok"], true);

    let empty = cli(&config, &["brand-kit"]);
    assert_eq!(empty["result"]["set_up"], false);
    assert!(!config.exists(), "showing the kit writes nothing");
    let refused = cli(&config, &["graphics-style", &p, "--style", "brand"]);
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["code"], "conflict");

    let logo = root.join("logo.svg");
    std::fs::write(&logo, "<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
    let kit = cli(
        &config,
        &[
            "brand-kit",
            "--logo",
            &logo.to_string_lossy(),
            "--font",
            "Inter",
            "--colors",
            "#FF5500,#fff",
            "--caption-style",
            "boxed",
        ],
    );
    let kit = &kit["result"];
    assert_eq!(kit["set_up"], true);
    assert_eq!(kit["font"], "Inter");
    assert_eq!(kit["colors"], serde_json::json!(["#ff5500", "#ffffff"]));
    assert_eq!(kit["caption_style"], "boxed");
    assert!(kit["logo"].as_str().unwrap().ends_with("/logo.svg"));
    let file = config.join("brand-kit.json");
    assert!(file.is_file());
    assert_eq!(
        Path::new(kit["path"].as_str().unwrap()),
        file.as_path(),
        "the kit's file"
    );
    assert!(!project.join(".denkocut").join("brand-kit.json").exists());

    let bad = cli(&config, &["brand-kit", "--colors", "orange"]);
    assert_eq!(bad["code"], "invalid_input");

    let style = cli(
        &config,
        &["graphics-style", &p, "--style", "brand", "--apply"],
    );
    let s = &style["result"]["graphics_style"];
    assert_eq!(s["name"], "Your brand");
    // The kit's colours in order are the accent and the text; its font
    // draws both type roles.
    assert_eq!(s["look"]["accent"], "#ff5500");
    assert_eq!(s["look"]["ink"], "#ffffff");
    assert_eq!(s["look"]["display"]["family"], "Inter");
    assert_eq!(s["look"]["text"]["family"], "Inter");
    assert_eq!(style["result"]["proposal"]["status"], "applied");
    let timeline = cli(&config, &["timeline", &p]);
    assert_eq!(timeline["result"]["graphics_style"]["id"], "brand");

    let cleared = cli(&config, &["brand-kit", "--clear"]);
    assert_eq!(cleared["result"]["set_up"], false);
    let timeline = cli(&config, &["timeline", &p]);
    let style = &timeline["result"]["graphics_style"];
    assert_eq!(style["id"], "brand");
    assert!(style["warning"]
        .as_str()
        .unwrap()
        .contains("Clean and clear"));
}
