// SPDX-License-Identifier: AGPL-3.0-only
//! The web view never reads or writes files itself:
//! - sharing reads only the logo and font file the brand kit on this
//!   computer names;
//! - using a shared kit writes its files into `shared-kits/<kit>/` in the
//!   settings folder, beside the brand kit, and nowhere else.

use std::fs;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use denkocut_engine::brand;
use serde_json::{json, Value};

/// The largest files the cloud keeps with a kit.
const MAX_LOGO: u64 = 512 * 1024;
const MAX_FONT: u64 = 5 * 512 * 1024;
const LOGO_FILES: [&str; 2] = ["png", "svg"];
const FONT_FILES: [&str; 4] = ["ttf", "otf", "woff", "woff2"];

#[tauri::command]
pub fn brand_kit_files() -> Result<Value, String> {
    let kit = brand::load()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    Ok(json!({
        "logo": read(kit.logo.as_deref(), MAX_LOGO, "logo", "512 KB")?,
        "font": read(kit.font_file(), MAX_FONT, "font file", "2.5 MB")?,
    }))
}

fn read(path: Option<&str>, max: u64, what: &str, most: &str) -> Result<Value, String> {
    let Some(path) = path else {
        return Ok(Value::Null);
    };
    let path = Path::new(path);
    let size = fs::metadata(path)
        .map_err(|_| {
            format!(
                "Couldn't find the brand kit's {what}, {}. Choose it again.",
                path.display()
            )
        })?
        .len();
    if size > max {
        return Err(format!("The {what} is too big to share: at most {most}."));
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    Ok(json!({ "name": name, "data": STANDARD.encode(bytes) }))
}

#[tauri::command]
pub fn save_shared_kit_file(kit: String, name: String, data: String) -> Result<String, String> {
    let dir = brand::config_dir().map_err(|e| e.to_string())?;
    let path = shared_file(&dir, &kit, &name)?;
    let bytes = STANDARD
        .decode(data.as_bytes())
        .map_err(|_| "The shared file was damaged on the way. Try again.".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

/// A kit id and file name that can't step out of `<settings>/shared-kits/<kit>/`.
fn shared_file(dir: &Path, kit: &str, name: &str) -> Result<PathBuf, String> {
    let id_ok = !kit.is_empty()
        && kit.len() <= 64
        && kit.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let name_ok = !name.is_empty()
        && name.len() <= 120
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._()-".contains(c))
        && (LOGO_FILES.contains(&ext.as_str()) || FONT_FILES.contains(&ext.as_str()));
    if !id_ok || !name_ok {
        return Err("DenkoCut cloud sent a kit file this app won't save.".into());
    }
    Ok(dir.join("shared-kits").join(kit).join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_files_stay_in_their_kits_folder() {
        let dir = Path::new("settings");
        assert_eq!(
            shared_file(dir, "0b9f-41", "Brand Sans.woff2").unwrap(),
            dir.join("shared-kits")
                .join("0b9f-41")
                .join("Brand Sans.woff2")
        );
        for (kit, name) in [
            ("..", "logo.png"),
            ("a/b", "logo.png"),
            ("k", "../logo.png"),
            ("k", "..\\logo.png"),
            ("k", ".hidden.png"),
            ("k", "logo.exe"),
            ("k", "C:logo.png"),
            ("", "logo.png"),
        ] {
            assert!(shared_file(dir, kit, name).is_err(), "{kit} {name}");
        }
    }
}
