// SPDX-License-Identifier: AGPL-3.0-only
//! Gathers what the hosted critic looks at, on this computer, and sends it
//! with the sign-in the desktop app keeps in the system keychain, so the app,
//! the command line and MCP all reach it. Stills go only when the person lets
//! agents see stills of this video. The rubric stays on the cloud.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use base64::Engine as _;
use serde_json::{json, Value};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::commands::Ctx;
use crate::error::{conflict, failed, invalid, Result};
use crate::model::{Edit, Transcript};
use crate::project::Project;
use crate::render::{self, LoudnessReport};
use crate::shots;
use crate::util::write_json;
use crate::versions;

const KEYCHAIN_SERVICE: &str = "DenkoCut";
const SESSION_ACCOUNT: &str = "cloud-session";
pub const MAX_VERSIONS: usize = 4;
/// Shared by the versions in one check: keeps a request under the 6 MB the
/// cloud takes.
const STILLS_PER_CHECK: usize = 60;
const MAX_BODY: usize = 5_800_000;
/// The timeline's text is cut here; the cloud takes at most 120,000 characters.
const MAX_TIMELINE: usize = 110_000;
/// A review can take a few minutes; the cloud gives up after fifteen.
const TIMEOUT: Duration = Duration::from_secs(16 * 60);

pub struct Packet {
    pub id: String,
    pub name: String,
    pub target: String,
    pub duration: f64,
    pub timeline: String,
    pub sound: String,
    pub stills_allowed: bool,
    /// Time in the finished video, a label, and the JPEG.
    pub stills: Vec<(f64, String, PathBuf)>,
    /// When it was read; its review is kept against it.
    pub revision: usize,
}

fn as_version(project: &Project, version: &str) -> Project {
    let mut view = project.clone();
    view.file.current_version = Some(version.to_string());
    view
}

/// Renders a half-resolution preview first when the edit changed since the
/// last one.
pub fn packet(
    ctx: &Ctx,
    project: &Project,
    version: &str,
    name: &str,
    target: &str,
    stills: usize,
) -> Result<Packet> {
    // Read before the edit, so changes made during a long check leave the review stale.
    let revision = revision(project, version)?;
    let view = as_version(project, version);
    let edit = view.edit()?;
    let segs = render::segments(&view, &edit);
    if segs.is_empty() {
        return Err(conflict(format!(
            "{name} has nothing in its main video to check yet"
        )));
    }
    let timeline = timeline_text(ctx, &view, &edit, target)?;
    ctx.say(&format!("Rendering a preview of {name} for the critic"));
    let (video, loudness) = shots::finished_video(&ctx.tools, &view, target)?;
    let stills_allowed = view.file.agents_see_stills;
    let stills = if stills_allowed && stills > 0 {
        shots::review_stills(&ctx.tools, &view, &edit, &video, stills)?
    } else {
        Vec::new()
    };
    Ok(Packet {
        id: version.to_string(),
        name: name.to_string(),
        target: target.to_string(),
        duration: segs.last().map_or(0.0, |s| s.out_end),
        timeline,
        sound: loudness.as_ref().map(sound_text).unwrap_or_default(),
        stills_allowed,
        stills,
        revision,
    })
}

fn timeline_text(ctx: &Ctx, view: &Project, edit: &Edit, target: &str) -> Result<String> {
    let mut out = String::from("Main video, piece by piece (seconds of the finished video):\n");
    let mut heard: HashMap<String, Option<Transcript>> = HashMap::new();
    let mut end = 0.0_f64;
    for s in render::segments(view, edit) {
        if s.out_start > end + 1e-3 {
            out.push_str(&format!(
                "{end:.2}-{:.2}  gap: black and silence\n",
                s.out_start
            ));
        }
        end = s.out_end;
        let media = view.media(&s.media_id)?;
        if !heard.contains_key(&s.media_id) {
            heard.insert(s.media_id.clone(), view.transcript_with(edit, &s.media_id)?);
        }
        let said: Vec<&str> = match heard.get(&s.media_id) {
            Some(Some(t)) if !s.freeze => t
                .words
                .iter()
                .filter(|w| w.start >= s.src_start - 0.02 && w.end <= s.src_end + 0.02)
                .map(|w| w.text.as_str())
                .collect(),
            _ => Vec::new(),
        };
        let how = match (s.freeze, (s.speed - 1.0).abs() > 1e-3) {
            (true, _) => ", held frame".to_string(),
            (false, true) => format!(", at {:.2}x speed", s.speed),
            _ => String::new(),
        };
        let words = if said.is_empty() {
            "(no words)".to_string()
        } else {
            format!("\"{}\"", said.join(" "))
        };
        out.push_str(&format!(
            "{:.2}-{:.2}  {} ({}, {:.2}-{:.2} s of the clip{how}): {words}\n",
            s.out_start, s.out_end, s.media_id, media.path, s.src_start, s.src_end
        ));
    }

    let t = crate::views::timeline_json(ctx, view, target)?;
    let times = |key: &str, field: &str| -> Vec<String> {
        t[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v[field].as_f64())
            .map(|x| format!("{x:.2}"))
            .collect()
    };
    let cuts = times("cuts", "at");
    if !cuts.is_empty() {
        out.push_str(&format!("\nCuts at: {}\n", cuts.join(", ")));
    }

    let mut placed = String::new();
    for track in t["tracks"].as_array().into_iter().flatten() {
        if track["hidden"] == json!(true) || track["muted"] == json!(true) {
            continue;
        }
        let name = track["name"].as_str().unwrap_or("?");
        for item in track["items"].as_array().into_iter().flatten() {
            if item["status"] != json!("applied") {
                continue;
            }
            let (from, to) = (
                item["out_start"].as_f64().unwrap_or(0.0),
                item["out_end"].as_f64().unwrap_or(0.0),
            );
            let plays_to = item["plays_to"].as_f64().unwrap_or(to);
            let what = if let Some(g) = item.get("graphic").filter(|g| !g.is_null()) {
                let words: Vec<&str> = ["main", "small"]
                    .iter()
                    .filter_map(|k| g[*k].as_str())
                    .filter(|s| !s.is_empty())
                    .collect();
                format!(
                    "graphic, {} layout: \"{}\"",
                    g["layout"].as_str().unwrap_or("?"),
                    words.join("\" / \"")
                )
            } else {
                let gain = item["gain_db"]
                    .as_f64()
                    .filter(|g| g.abs() > 0.05)
                    .map(|g| format!(", {g:+.1} dB"))
                    .unwrap_or_default();
                format!(
                    "{} {}{gain}",
                    item["media_kind"].as_str().unwrap_or("media"),
                    item["file"].as_str().unwrap_or("?")
                )
            };
            placed.push_str(&format!("{name} {from:.2}-{plays_to:.2}  {what}\n"));
        }
    }
    if !placed.is_empty() {
        out.push_str(&format!(
            "\nPlaced over the main video (track, time, what):\n{placed}"
        ));
    }

    let captions = &t["captions"];
    if captions["enabled"] == json!(true) {
        out.push_str(&format!("\nCaptions on, style {}:\n", captions["style"]));
        for cue in captions["cues"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "{:.2}-{:.2}  \"{}\"\n",
                cue["start"].as_f64().unwrap_or(0.0),
                cue["end"].as_f64().unwrap_or(0.0),
                cue["text"].as_str().unwrap_or("")
            ));
        }
    } else {
        out.push_str("\nCaptions off.\n");
    }

    let markers: Vec<String> = t["markers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| {
            format!(
                "{:.2} \"{}\"",
                m["at"].as_f64().unwrap_or(0.0),
                m["label"].as_str().unwrap_or("")
            )
        })
        .collect();
    if !markers.is_empty() {
        out.push_str(&format!("\nMarkers: {}\n", markers.join(", ")));
    }

    if out.len() > MAX_TIMELINE {
        let cut = (0..=MAX_TIMELINE)
            .rev()
            .find(|&i| out.is_char_boundary(i))
            .unwrap_or(0);
        out.truncate(cut);
        out.push_str("\n(The rest of this long timeline was left out.)\n");
    }
    Ok(out)
}

fn sound_text(l: &LoudnessReport) -> String {
    let mut out = format!(
        "The mix before levelling: {:.1} LUFS, true peak {:.1} dBTP, loudness range {:.1} LU.\nLevelled to {:.0} LUFS {}.\n",
        l.measured_lufs,
        l.measured_true_peak_dbtp,
        l.measured_range_lu,
        l.target_lufs,
        if l.plain_gain {
            "with one steady gain"
        } else {
            "by riding the volume up and down, which lifts quiet stretches"
        }
    );
    if let Some(speech) = l.speech_lufs {
        out.push_str(&format!(
            "Where words play, the mix measures {speech:.1} LUFS.\n"
        ));
    }
    if !l.flags.is_empty() {
        out.push_str("What a listener would notice:\n");
        for f in &l.flags {
            let what = match f.kind.as_str() {
                "quiet_words" => format!(
                    "words {:.1} dB quieter than the talk around them",
                    f.db.abs()
                ),
                "music_close" => format!("music only {:.1} dB under the voice", f.db.abs()),
                "loud_stretch" => format!("a stretch {:.1} dB louder than the talk", f.db.abs()),
                "hole" => format!("a drop {:.1} dB under the room sound", f.db.abs()),
                "jump_at_cut" => format!("the room sound steps {:.1} dB at a cut", f.db.abs()),
                other => format!("{other} ({:+.1} dB)", f.db),
            };
            out.push_str(&format!("- {:.2}-{:.2} s: {what}\n", f.from, f.to));
        }
    }
    out
}

fn request_body(
    packets: &[Packet],
    notes: Option<&str>,
    focus: Option<&str>,
    per_version: usize,
) -> Result<Value> {
    let mut versions = Vec::with_capacity(packets.len());
    for p in packets {
        let mut stills = Vec::new();
        let n = p.stills.len();
        let keep = per_version.min(n);
        for i in 0..keep {
            let (at, label, path) = &p.stills[i * n / keep.max(1)];
            let jpeg = base64::engine::general_purpose::STANDARD.encode(fs::read(path)?);
            stills.push(json!({ "at": at, "label": label, "jpeg": jpeg }));
        }
        versions.push(json!({
            "id": p.id,
            "name": p.name,
            "target": p.target,
            "duration": (p.duration * 1000.0).round() / 1000.0,
            "timeline": p.timeline,
            "sound": p.sound,
            "stills_allowed": p.stills_allowed,
            "stills": stills,
        }));
    }
    Ok(json!({ "versions": versions, "notes": notes, "focus": focus }))
}

pub fn fitting_body(
    packets: &[Packet],
    notes: Option<&str>,
    focus: Option<&str>,
) -> Result<(Value, usize)> {
    let mut per_version = packets.iter().map(|p| p.stills.len()).max().unwrap_or(0);
    loop {
        let body = request_body(packets, notes, focus, per_version)?;
        if body.to_string().len() <= MAX_BODY || per_version == 0 {
            let sent = body["versions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|v| v["stills"].as_array().map_or(0, Vec::len))
                .sum();
            return Ok((body, sent));
        }
        per_version /= 2;
    }
}

/// As the app keeps it. Only https, or plain http to this computer.
fn origin(raw: &str) -> Option<String> {
    let uri: ureq::http::Uri = raw.trim().trim_end_matches('/').parse().ok()?;
    let scheme = uri.scheme_str()?.to_ascii_lowercase();
    let host = uri.host()?.to_ascii_lowercase();
    let loopback = matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]");
    if !(scheme == "https" || (scheme == "http" && loopback)) {
        return None;
    }
    let port = match uri.port_u16() {
        Some(p) if !((scheme == "https" && p == 443) || (scheme == "http" && p == 80)) => {
            format!(":{p}")
        }
        _ => String::new(),
    };
    Some(format!("{scheme}://{host}{port}"))
}

/// Only for the cloud the token was issued by.
fn token_for(entry: &str, origin: &str) -> Option<String> {
    let saved: Value = serde_json::from_str(entry).ok()?;
    (saved["origin"].as_str() == Some(origin))
        .then(|| saved["token"].as_str().map(str::to_string))
        .flatten()
}

/// A release build never reads the environment, so a variable can't send the
/// person's sign-in to a look-alike.
fn built_in(name: &str, built: Option<&'static str>) -> Option<String> {
    let from_env = cfg!(debug_assertions)
        .then(|| std::env::var(name).ok())
        .flatten()
        .filter(|v| !v.trim().is_empty());
    from_env.or(built.map(str::to_string))
}

fn session() -> Result<(String, String)> {
    let cloud = built_in("DENKOCUT_CLOUD_URL", option_env!("DENKOCUT_CLOUD_URL"))
        .and_then(|c| origin(&c))
        .ok_or_else(|| conflict("this version of DenkoCut has no cloud, so the critic can't run here. Everything on this computer works without it."))?;
    let ai = built_in(
        "DENKOCUT_CLOUD_AI_URL",
        option_env!("DENKOCUT_CLOUD_AI_URL"),
    )
    .and_then(|a| origin(&a))
    .unwrap_or_else(|| cloud.clone());
    let signed_out = || {
        conflict("sign in to DenkoCut in the app first: the critic runs on DenkoCut's cloud with your account (Creator and up).")
    };
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, SESSION_ACCOUNT).map_err(|_| signed_out())?;
    let token = entry
        .get_password()
        .ok()
        .and_then(|e| token_for(&e, &cloud))
        .ok_or_else(signed_out)?;
    Ok((format!("{ai}/v1/critic"), token))
}

pub fn ready() -> Result<()> {
    session().map(|_| ())
}

pub fn send(body: &Value) -> Result<Value> {
    let (url, token) = session()?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = agent
        .post(&url)
        .header("authorization", &format!("Bearer {token}"))
        .send_json(body)
        .map_err(|e| failed(format!("couldn't reach the critic: {e}")))?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(10 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| failed(format!("the critic's answer couldn't be read: {e}")))?;
    let reply: Value = serde_json::from_str(&text).map_err(|_| {
        failed(format!(
            "the critic answered {status} with something that isn't JSON"
        ))
    })?;
    if (200..300).contains(&status) {
        return Ok(reply);
    }
    let message = reply["error"]["message"]
        .as_str()
        .unwrap_or("the critic couldn't review this cut")
        .to_string();
    Err(match reply["error"]["code"].as_str() {
        Some("invalid_input") => invalid(message),
        Some("signed_out" | "not_in_plan" | "balance" | "rate_limited") => conflict(message),
        _ => failed(message),
    })
}

fn saved_dir(project: &Project) -> PathBuf {
    project.dir.join("cache").join("critiques")
}

/// A review of an older revision is stale.
pub fn revision(project: &Project, version: &str) -> Result<usize> {
    let lines = project.lines_checked()?.0;
    Ok(versions::line_indexes(&lines, version)?
        .last()
        .map_or(0, |i| i + 1))
}

pub fn save(project: &Project, packets: &[Packet], reply: &Value) -> Result<()> {
    let dir = saved_dir(project);
    fs::create_dir_all(&dir)?;
    for (p, review) in packets
        .iter()
        .zip(reply["versions"].as_array().into_iter().flatten())
    {
        let compared: Vec<&str> = packets
            .iter()
            .map(|x| x.id.as_str())
            .filter(|id| *id != p.id)
            .collect();
        let mut kept = json!({
            "version": p.id,
            "name": p.name,
            "target": p.target,
            "revision": p.revision,
            "rubric": reply["rubric"],
            "score": review["score"],
            "verdict": review["verdict"],
            "summary": review["summary"],
            "notes": review["notes"],
        });
        if !compared.is_empty() {
            kept["compared"] =
                json!({ "with": compared, "best": reply["best"], "why_best": reply["why_best"] });
        }
        write_json(&dir.join(format!("{}.json", p.id)), &kept)?;
    }
    Ok(())
}

pub fn saved(project: &Project) -> Result<Vec<Value>> {
    let Ok(entries) = fs::read_dir(saved_dir(project)) else {
        return Ok(Vec::new());
    };
    let mut reviews = Vec::new();
    for entry in entries.flatten() {
        let Ok(mut review) = fs::read(entry.path())
            .map_err(|_| ())
            .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|_| ()))
        else {
            continue;
        };
        let Some(version) = review["version"].as_str().map(str::to_string) else {
            continue;
        };
        // A version that's gone has nothing to be stale against.
        let Ok(now) = revision(project, &version) else {
            continue;
        };
        review["stale"] = json!(review["revision"].as_u64() != Some(now as u64));
        reviews.push(review);
    }
    reviews.sort_by(|a, b| a["version"].as_str().cmp(&b["version"].as_str()));
    Ok(reviews)
}

pub fn stills_each(versions: usize) -> usize {
    STILLS_PER_CHECK / versions.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::run_json;
    use crate::error::Code;
    use crate::model::{default_targets, Author, MediaItem, MediaKind};
    use crate::project::ProjectFile;
    use std::sync::Arc;

    fn project(name: &str) -> Project {
        let root =
            std::env::temp_dir().join(format!("denkocut-critique-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.mp4"), b"not really a video").unwrap();
        let p = Project {
            dir: root.join(".denkocut"),
            root,
            file: ProjectFile {
                format_version: 2,
                name: name.into(),
                engine_version: crate::ENGINE_VERSION.into(),
                created: String::new(),
                media: vec![MediaItem {
                    id: "m1".into(),
                    path: "a.mp4".into(),
                    fingerprint: String::new(),
                    kind: MediaKind::Video,
                    starts_left_out: false,
                    info: crate::probe::MediaInfo::default(),
                }],
                targets: default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: true,
            },
        };
        p.save().unwrap();
        p
    }

    fn critique(p: &Project, mut args: Value) -> Result<Value> {
        args["project"] = json!(p.root);
        run_json(
            "critique",
            args,
            &Ctx::new(Author::parse("agent:claude-code"), Arc::new(|_: &str| {})),
        )
    }

    #[test]
    fn a_dry_run_says_what_would_be_checked_and_sends_nothing() {
        let p = project("dry");
        let dry = critique(&p, json!({ "dry_run": true })).unwrap();
        assert_eq!(dry["versions"], json!([{ "id": "main", "name": "Main" }]));
        assert_eq!(dry["target"], json!(p.file.targets[0].name));
        assert_eq!(dry["stills_each"], json!(STILLS_PER_CHECK));
        assert_eq!(dry["notes"], json!(false));
        assert!(dry["signed_in"].is_boolean());
        assert!(!saved_dir(&p).exists(), "a dry run keeps nothing");
        assert_eq!(
            critique(&p, json!({ "saved": true })).unwrap(),
            json!({ "reviews": [] })
        );
    }

    #[test]
    fn versions_are_named_once_known_and_at_most_four() {
        let p = project("versions");
        let e = critique(&p, json!({ "version": ["alt9"], "dry_run": true })).unwrap_err();
        assert_eq!(e.code(), Code::NotFound);
        let e = critique(&p, json!({ "version": ["main", "main"], "dry_run": true })).unwrap_err();
        assert_eq!(e.code(), Code::InvalidInput);
        let five = json!({ "version": ["main", "a", "b", "c", "d"], "dry_run": true });
        assert_eq!(critique(&p, five).unwrap_err().code(), Code::InvalidInput);
    }

    #[test]
    fn a_cloud_address_keeps_only_its_origin_and_refuses_plain_http_elsewhere() {
        assert_eq!(
            origin("https://API.denkocut.com/").as_deref(),
            Some("https://api.denkocut.com")
        );
        assert_eq!(
            origin("https://api.denkocut.com:443/x").as_deref(),
            Some("https://api.denkocut.com")
        );
        assert_eq!(
            origin("http://127.0.0.1:8787").as_deref(),
            Some("http://127.0.0.1:8787")
        );
        assert_eq!(origin("http://api.denkocut.com"), None);
        assert_eq!(origin("not a url"), None);
    }

    #[test]
    fn the_sign_in_is_used_only_for_the_cloud_that_issued_it() {
        let entry = r#"{"origin":"https://api.denkocut.com","token":"t1"}"#;
        assert_eq!(
            token_for(entry, "https://api.denkocut.com").as_deref(),
            Some("t1")
        );
        assert_eq!(token_for(entry, "https://evil.test"), None);
        assert_eq!(token_for("not json", "https://api.denkocut.com"), None);
    }

    #[test]
    fn sound_is_described_in_words_with_its_times() {
        let l = LoudnessReport {
            target_lufs: -14.0,
            measured_lufs: -19.24,
            measured_true_peak_dbtp: -0.4,
            measured_range_lu: 9.1,
            speech_lufs: Some(-18.5),
            plain_gain: false,
            flags: vec![crate::mix_report::MixFlag {
                kind: "music_close".into(),
                from: 12.0,
                to: 18.5,
                db: -4.2,
            }],
        };
        let text = sound_text(&l);
        assert!(text.contains("-19.2 LUFS"), "{text}");
        assert!(text.contains("riding the volume"), "{text}");
        assert!(
            text.contains("12.00-18.50 s: music only 4.2 dB under the voice"),
            "{text}"
        );
    }

    #[test]
    fn checks_share_their_stills_between_versions() {
        assert_eq!(stills_each(1), 60);
        assert_eq!(stills_each(3), 20);
        assert_eq!(stills_each(4), 15);
    }
}
