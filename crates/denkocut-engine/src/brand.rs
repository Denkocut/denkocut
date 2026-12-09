// SPDX-License-Identifier: AGPL-3.0-only
//! The personal brand kit, kept on this computer for every project, never
//! inside one. Files are referenced where they are, never copied.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{conflict, invalid, Result};
use crate::util::write_json;

pub const FILE: &str = "brand-kit.json";

const FONT_FILES: [&str; 4] = ["ttf", "otf", "woff", "woff2"];
const LOGO_FILES: [&str; 2] = ["png", "svg"];
pub const CAPTION_STYLES: [&str; 5] = ["outline", "shadow", "boxed", "highlight", "keywords"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BrandKit {
    /// A PNG or SVG file, by its absolute path.
    #[serde(default)]
    pub logo: Option<String>,
    /// A font file's absolute path, or the name of a font installed on
    /// this computer.
    #[serde(default)]
    pub font: Option<String>,
    /// Up to five colours as `#rrggbb`: the first is the accent, the second
    /// the text, the third the background.
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub caption_style: Option<String>,
}

impl BrandKit {
    pub fn is_empty(&self) -> bool {
        self == &BrandKit::default()
    }

    pub fn font_file(&self) -> Option<&str> {
        self.font.as_deref().filter(|f| is_font_file(f))
    }
}

pub fn is_font_file(font: &str) -> bool {
    extension(font).is_some_and(|e| FONT_FILES.contains(&e.as_str()))
}

fn extension(path: &str) -> Option<String> {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
}

pub fn config_dir() -> Result<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    if let Some(dir) = var("DENKOCUT_CONFIG_DIR") {
        return Ok(PathBuf::from(dir));
    }
    let found = if cfg!(windows) {
        var("APPDATA").map(|d| PathBuf::from(d).join("DenkoCut"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| PathBuf::from(h).join("Library/Application Support/DenkoCut"))
    } else {
        var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|d| d.join("denkocut"))
    };
    found.ok_or_else(|| {
        conflict("couldn't find this computer's settings folder (no APPDATA or HOME). Set DENKOCUT_CONFIG_DIR to a folder for DenkoCut's settings.")
    })
}

pub fn load_from(dir: &Path) -> Result<Option<BrandKit>> {
    let path = dir.join(FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let kit: BrandKit = serde_json::from_slice(&fs::read(&path)?).map_err(|e| {
        conflict(format!(
            "{} isn't a brand kit DenkoCut can read ({e}). Clear it with `brand-kit --clear`.",
            path.display()
        ))
    })?;
    Ok((!kit.is_empty()).then_some(kit))
}

pub fn load() -> Result<Option<BrandKit>> {
    load_from(&config_dir()?)
}

/// Values left out keep theirs.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub logo: Option<String>,
    pub font: Option<String>,
    pub colors: Option<String>,
    pub caption_style: Option<String>,
    pub clear: bool,
}

impl Change {
    fn changes_anything(&self) -> bool {
        self.clear
            || self.logo.is_some()
            || self.font.is_some()
            || self.colors.is_some()
            || self.caption_style.is_some()
    }
}

pub fn update_in(dir: &Path, change: &Change) -> Result<serde_json::Value> {
    let path = dir.join(FILE);
    if change.changes_anything() {
        let mut kit = if change.clear {
            BrandKit::default()
        } else {
            load_from(dir)?.unwrap_or_default()
        };
        if let Some(logo) = &change.logo {
            kit.logo = blank_or(logo, check_logo)?;
        }
        if let Some(font) = &change.font {
            kit.font = blank_or(font, check_font)?;
        }
        if let Some(colors) = &change.colors {
            kit.colors = parse_colors(colors)?;
        }
        if let Some(style) = &change.caption_style {
            kit.caption_style = blank_or(style, |s| {
                if CAPTION_STYLES.contains(&s) {
                    Ok(s.to_string())
                } else {
                    Err(invalid(format!(
                        "--caption-style is one of {}",
                        CAPTION_STYLES.join(", ")
                    )))
                }
            })?;
        }
        if kit.is_empty() {
            if path.is_file() {
                fs::remove_file(&path)?;
            }
        } else {
            fs::create_dir_all(dir)?;
            write_json(&path, &kit)?;
        }
    }
    kit_json(dir)
}

pub fn kit_json(dir: &Path) -> Result<serde_json::Value> {
    let kit = load_from(dir)?;
    let set_up = kit.is_some();
    let kit = kit.unwrap_or_default();
    Ok(serde_json::json!({
        "logo": kit.logo,
        "font": kit.font,
        "font_file": kit.font_file().is_some(),
        "colors": kit.colors,
        // A kit saved before the styles changed may hold an older name.
        "caption_style": kit.caption_style.as_deref().map(|s| match s {
            "bold" => "outline",
            "clean" | "minimal" => "shadow",
            other => other,
        }),
        "set_up": set_up,
        "path": dir.join(FILE).display().to_string(),
    }))
}

/// An empty value (or "none") takes the setting away.
fn blank_or(value: &str, check: impl Fn(&str) -> Result<String>) -> Result<Option<String>> {
    let v = value.trim();
    if v.is_empty() || v == "none" {
        Ok(None)
    } else {
        check(v).map(Some)
    }
}

fn existing_file(path: &str, what: &str) -> Result<String> {
    let p = Path::new(path);
    if !p.is_file() {
        return Err(invalid(format!(
            "{what} {path} isn't a file on this computer"
        )));
    }
    let full = fs::canonicalize(p)?;
    let text = full.display().to_string();
    // Windows' long-path prefix isn't something people or the app expect.
    Ok(text
        .strip_prefix(r"\\?\")
        .unwrap_or(&text)
        .replace('\\', "/"))
}

fn check_logo(path: &str) -> Result<String> {
    if !extension(path).is_some_and(|e| LOGO_FILES.contains(&e.as_str())) {
        return Err(invalid("--logo is a .png or .svg file"));
    }
    existing_file(path, "the logo")
}

fn check_font(font: &str) -> Result<String> {
    if is_font_file(font) {
        return existing_file(font, "the font");
    }
    // An installed font's name goes into CSS, so it stays plain.
    let plain = font.len() <= 64
        && font
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'));
    if !plain {
        return Err(invalid(
            "--font is a .ttf, .otf, .woff or .woff2 file, or an installed font's name (letters, digits, spaces, '-', '_' or '.', up to 64)",
        ));
    }
    Ok(font.to_string())
}

/// "#112233,#abc" → ["#112233", "#aabbcc"]: one to five colours.
pub fn parse_colors(text: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for c in text.split(',').map(str::trim).filter(|c| !c.is_empty()) {
        out.push(normalize_color(c).ok_or_else(|| {
            invalid(format!(
                "'{c}' isn't a colour: give #rrggbb or #rgb, separated by commas"
            ))
        })?);
    }
    if out.len() > 5 {
        return Err(invalid("--colors takes up to five colours"));
    }
    Ok(out)
}

fn normalize_color(c: &str) -> Option<String> {
    let hex = c.strip_prefix('#')?;
    if !hex.chars().all(|x| x.is_ascii_hexdigit()) {
        return None;
    }
    let full = match hex.len() {
        3 => hex.chars().flat_map(|x| [x, x]).collect(),
        6 => hex.to_string(),
        _ => return None,
    };
    Some(format!("#{}", full.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("denkocut-brand-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn colours_are_checked_and_written_in_full() {
        assert_eq!(
            parse_colors("#ABC, #112233").unwrap(),
            vec!["#aabbcc", "#112233"]
        );
        assert!(parse_colors("red").is_err());
        assert!(parse_colors("#12345").is_err());
        assert!(parse_colors("#111,#222,#333,#444,#555,#666").is_err());
    }

    #[test]
    fn a_kit_is_kept_in_its_folder_and_files_are_referenced_not_copied() {
        let d = dir("kit");
        let logo = d.join("logo.svg");
        fs::write(&logo, "<svg/>").unwrap();
        let kit = update_in(
            &d,
            &Change {
                logo: Some(logo.display().to_string()),
                font: Some("Inter".into()),
                colors: Some("#ff5500,#ffffff".into()),
                caption_style: Some("boxed".into()),
                clear: false,
            },
        )
        .unwrap();
        assert_eq!(kit["set_up"], true);
        assert!(kit["logo"].as_str().unwrap().ends_with("/logo.svg"));
        assert_eq!(kit["font"], "Inter");
        assert_eq!(kit["font_file"], false);
        assert_eq!(kit["colors"], serde_json::json!(["#ff5500", "#ffffff"]));
        assert!(d.join(FILE).is_file());
        // Only the kit file is written: the logo isn't copied anywhere.
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2);
        let kit = update_in(
            &d,
            &Change {
                caption_style: Some("shadow".into()),
                ..Change::default()
            },
        )
        .unwrap();
        assert_eq!(kit["font"], "Inter");
        assert_eq!(kit["caption_style"], "shadow");
        let bad = Change {
            logo: Some(d.join("missing.png").display().to_string()),
            ..Change::default()
        };
        assert_eq!(
            update_in(&d, &bad).unwrap_err().code(),
            crate::error::Code::InvalidInput
        );
        assert!(update_in(
            &d,
            &Change {
                font: Some("Bad;Font{}".into()),
                ..Change::default()
            }
        )
        .is_err());
        let cleared = update_in(
            &d,
            &Change {
                clear: true,
                ..Change::default()
            },
        )
        .unwrap();
        assert_eq!(cleared["set_up"], false);
        assert!(!d.join(FILE).exists());
        assert!(load_from(&d).unwrap().is_none());
    }
}
