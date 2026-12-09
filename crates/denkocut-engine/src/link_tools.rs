// SPDX-License-Identifier: AGPL-3.0-only
//! The programs that download YouTube links (references.rs): yt-dlp, and
//! Deno, which runs YouTube's player script for it with no file or network
//! access. DenkoCut doesn't ship them, because yt-dlp has to keep up with
//! YouTube: `setup` fetches the latest release of each from GitHub, checks
//! it against the size and SHA-256 GitHub records for that release's file,
//! and only then puts it in place.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::error::{failed, Result};
use crate::speech_models::{self, local_data_dir, Want};
use crate::tools::{search_roots, version_line};

const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

pub struct LinkTool {
    pub name: &'static str,
    repo: &'static str,
    /// Its program's file name, without `.exe`; also its folder's name.
    pub program: &'static str,
}

pub const YT_DLP: LinkTool = LinkTool {
    name: "yt-dlp",
    repo: "yt-dlp/yt-dlp",
    program: "yt-dlp",
};

pub const DENO: LinkTool = LinkTool {
    name: "Deno",
    repo: "denoland/deno",
    program: "deno",
};

impl LinkTool {
    /// The release file for this computer, or `None` where there's none.
    fn asset(&self) -> Option<String> {
        let arch = if cfg!(target_arch = "x86_64") {
            "x86_64"
        } else if cfg!(target_arch = "aarch64") {
            "aarch64"
        } else {
            return None;
        };
        if self.program == "deno" {
            let target = if cfg!(windows) {
                "pc-windows-msvc"
            } else if cfg!(target_os = "macos") {
                "apple-darwin"
            } else if cfg!(target_os = "linux") {
                "unknown-linux-gnu"
            } else {
                return None;
            };
            return Some(format!("deno-{arch}-{target}.zip"));
        }
        let name = match (cfg!(windows), cfg!(target_os = "macos"), arch) {
            (true, _, "x86_64") => "yt-dlp.exe",
            (true, _, _) => "yt-dlp_arm64.exe",
            (_, true, _) => "yt-dlp_macos",
            (_, _, "x86_64") => "yt-dlp_linux",
            _ => "yt-dlp_linux_aarch64",
        };
        Some(name.to_string())
    }

    pub fn path_in(&self, tools: &Path) -> PathBuf {
        tools
            .join(self.program)
            .join(format!("{}{EXE}", self.program))
    }

    /// The version a copy reports, in the form its releases are tagged.
    fn version_of(&self, program: &Path) -> Option<String> {
        let line = version_line(program, "--version")?;
        // yt-dlp prints "2026.11.23"; Deno "deno 2.9.8 (stable, ...)".
        let word = line
            .split_whitespace()
            .nth(usize::from(self.program == "deno"))?;
        Some(if self.program == "deno" {
            format!("v{word}")
        } else {
            word.to_string()
        })
    }
}

/// Where `setup` puts the programs: `DENKOCUT_TOOLS_DIR`; else a `tools/`
/// folder that's already there beside the executable or in the checkout it
/// was built in (the dev layout); else the user's local data folder.
pub fn tools_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("DENKOCUT_TOOLS_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    if let Some(dev) = search_roots()
        .into_iter()
        .map(|r| r.join("tools"))
        .find(|d| d.is_dir())
    {
        return Ok(dev);
    }
    Ok(local_data_dir()?.join("tools"))
}

#[derive(Debug, Clone, Serialize)]
pub struct Release {
    pub tool: &'static str,
    pub version: String,
    pub bytes: u64,
    #[serde(skip)]
    url: String,
    #[serde(skip)]
    asset: String,
    #[serde(skip)]
    sha256: String,
}

pub fn latest(tool: &LinkTool) -> Result<Release> {
    let asset = tool.asset().ok_or_else(|| {
        failed(format!(
            "{} has no download for this kind of computer",
            tool.name
        ))
    })?;
    let api = format!("https://api.github.com/repos/{}/releases/latest", tool.repo);
    let response = speech_models::http()
        .get(&api)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "DenkoCut")
        .call()
        .map_err(|e| failed(format!("couldn't reach GitHub to find {}: {e}", tool.name)))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(failed(format!(
            "GitHub answered {status} when asked for {}'s latest release. Try again later.",
            tool.name
        )));
    }
    let mut text = String::new();
    response
        .into_body()
        .into_reader()
        .take(4_000_000)
        .read_to_string(&mut text)?;
    let release: Value = serde_json::from_str(&text).map_err(|e| {
        failed(format!(
            "GitHub's answer about {} couldn't be read: {e}",
            tool.name
        ))
    })?;
    release_from(tool, &asset, &release)
}

/// The release's file for this computer, from GitHub's answer. Its address
/// must be in the tool's own repository, and GitHub must give its SHA-256.
fn release_from(tool: &LinkTool, asset: &str, release: &Value) -> Result<Release> {
    let version = release["tag_name"]
        .as_str()
        .ok_or_else(|| failed(format!("GitHub didn't say {}'s latest version", tool.name)))?;
    let file = release["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|f| f["name"].as_str() == Some(asset)))
        .ok_or_else(|| {
            failed(format!(
                "{}'s latest release ({version}) has no {asset}",
                tool.name
            ))
        })?;
    let url = file["browser_download_url"].as_str().unwrap_or_default();
    let ours = format!("https://github.com/{}/releases/download/", tool.repo);
    let sha256 = file["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase);
    let bytes = file["size"].as_u64().unwrap_or(0);
    match sha256 {
        Some(sha256) if url.starts_with(&ours) && bytes > 0 => Ok(Release {
            tool: tool.name,
            version: version.to_string(),
            bytes,
            url: url.to_string(),
            asset: asset.to_string(),
            sha256,
        }),
        _ => Err(failed(format!(
            "GitHub didn't give a checksum and address for {asset}, so it wasn't downloaded"
        ))),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SetUp {
    pub tool: &'static str,
    pub version: String,
    pub path: String,
    /// It was already the latest: nothing was downloaded.
    pub kept: bool,
}

pub fn is_current(tool: &LinkTool, release: &Release, tools: &Path) -> bool {
    let dest = tool.path_in(tools);
    dest.is_file() && tool.version_of(&dest).as_deref() == Some(release.version.as_str())
}

/// `before` and `total` are the bytes of the whole setup, for one running
/// count across both tools.
pub fn set_up(
    tool: &LinkTool,
    release: &Release,
    tools: &Path,
    before: u64,
    total: u64,
    say: &dyn Fn(&str),
) -> Result<SetUp> {
    let dest = tool.path_in(tools);
    let done = |kept| SetUp {
        tool: tool.name,
        version: release.version.clone(),
        path: dest.display().to_string(),
        kept,
    };
    if is_current(tool, release, tools) {
        return Ok(done(true));
    }
    let dir = dest.parent().map(Path::to_path_buf).unwrap_or_default();
    fs::create_dir_all(&dir)?;
    let want = Want {
        name: &release.asset,
        bytes: release.bytes,
        sha256: &release.sha256,
    };
    let progress = |got: u64| {
        say(&format!(
            "Downloading {}: {} of {} MB",
            tool.name,
            (before + got) / 1_000_000,
            total.div_ceil(1_000_000)
        ))
    };
    let file = dir.join(&release.asset);
    speech_models::download_file(
        &speech_models::http(),
        &release.url,
        "GitHub",
        &want,
        &file,
        &progress,
    )?;
    if release.asset.ends_with(".zip") {
        let unpacked = unzip_program(&file, &format!("{}{EXE}", tool.program), &dir);
        let _ = fs::remove_file(&file);
        replace(&unpacked?, &dest)?;
    } else {
        replace(&file, &dest)?;
    }
    Ok(done(false))
}

/// Take the program out of a downloaded zip: the one file named `name` at
/// its top. Returns where it was put, beside `dest`'s final place.
fn unzip_program(zip: &Path, name: &str, dir: &Path) -> Result<PathBuf> {
    let mut archive = zip::ZipArchive::new(fs::File::open(zip)?)
        .map_err(|e| failed(format!("the download couldn't be opened: {e}")))?;
    let mut entry = archive
        .by_name(name)
        .map_err(|_| failed(format!("the download has no {name}")))?;
    let out = dir.join(format!("{name}.new"));
    let mut file = fs::File::create(&out)?;
    std::io::copy(&mut entry, &mut file)?;
    Ok(out)
}

fn replace(file: &Path, dest: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(file, fs::Permissions::from_mode(0o755))?;
    }
    if file != dest {
        if dest.is_file() {
            fs::remove_file(dest)?;
        }
        fs::rename(file, dest)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answer(url: &str, digest: Option<&str>) -> Value {
        json!({
            "tag_name": "2026.11.23",
            "assets": [{
                "name": "yt-dlp.exe",
                "size": 23_627_865,
                "browser_download_url": url,
                "digest": digest,
            }],
        })
    }
    const SHA: &str = "sha256:622ED48023cac1daa52a3bf3a6ac38f03514de214b5f0fa069389fd0f6d17e5c";
    const URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/download/2026.11.23/yt-dlp.exe";

    #[test]
    fn a_release_needs_its_checksum_and_an_address_in_its_own_repository() {
        let r = release_from(&YT_DLP, "yt-dlp.exe", &answer(URL, Some(SHA))).unwrap();
        assert_eq!(r.version, "2026.11.23");
        assert_eq!(r.bytes, 23_627_865);
        assert_eq!(&r.sha256[..6], "622ed4");
        assert!(release_from(&YT_DLP, "yt-dlp.exe", &answer(URL, None)).is_err());
        assert!(release_from(&YT_DLP, "yt-dlp.exe", &answer(URL, Some("sha256:abc"))).is_err());
        let elsewhere = "https://github.com/someone/yt-dlp/releases/download/x/yt-dlp.exe";
        assert!(release_from(&YT_DLP, "yt-dlp.exe", &answer(elsewhere, Some(SHA))).is_err());
        assert!(release_from(&YT_DLP, "yt-dlp_macos", &answer(URL, Some(SHA))).is_err());
    }

    #[test]
    fn each_tool_has_a_file_for_this_computer() {
        let yt = YT_DLP.asset().unwrap();
        let deno = DENO.asset().unwrap();
        assert!(yt.starts_with("yt-dlp"));
        assert!(deno.starts_with("deno-") && deno.ends_with(".zip"));
        if cfg!(windows) {
            assert!(yt.ends_with(".exe") && deno.contains("windows"));
        }
        let tools = Path::new("t");
        assert_eq!(
            DENO.path_in(tools),
            tools.join("deno").join(format!("deno{EXE}"))
        );
    }

    #[test]
    fn the_program_comes_out_of_its_zip() {
        let dir = std::env::temp_dir().join(format!("denkocut-unzip-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("deno.zip");
        {
            let mut w = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
            w.start_file::<_, ()>("deno.exe", zip::write::FileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut w, b"program").unwrap();
            w.finish().unwrap();
        }
        let out = unzip_program(&zip_path, "deno.exe", &dir).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"program");
        assert!(unzip_program(&zip_path, "other", &dir).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
