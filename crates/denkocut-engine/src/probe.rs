use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Result;
use crate::tools::Tools;
use crate::util::{command, round3, run};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MediaInfo {
    /// Seconds.
    pub duration: f64,
    pub has_video: bool,
    pub has_audio: bool,
    /// After rotation.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Average frames per second.
    pub fps: Option<f64>,
    pub variable_frame_rate: bool,
    /// Degrees.
    pub rotation: i64,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub is_still_image: bool,
    /// The colour fields are as ffprobe names them, when the file says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pix_fmt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_matrix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_range: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_transfer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_primaries: Option<String>,
    pub warnings: Vec<String>,
}

impl MediaInfo {
    pub fn hdr(&self) -> Option<&'static str> {
        match self.color_transfer.as_deref() {
            Some("arib-std-b67") => Some("hlg"),
            Some("smpte2084") => Some("pq"),
            _ => None,
        }
    }

    /// Every filter after these assumes Rec. 709 video range. An untagged
    /// video is read as players read it: Rec. 709 from 720 lines up, the
    /// older SD matrix below (FFmpeg alone assumes SD for both and shifts HD
    /// colours); a JPEG as full-range SD, as the format says.
    pub fn to_rec709(&self) -> String {
        let fmt = self.pix_fmt.as_deref().unwrap_or("");
        let jpeg = fmt.starts_with("yuvj");
        let sd = self.height.unwrap_or(1080).min(self.width.unwrap_or(1920)) < 720;
        let matrix = match self.color_matrix.as_deref() {
            Some("bt2020nc" | "bt2020c") => "bt2020",
            Some("smpte170m" | "bt470bg") => "bt601",
            Some("fcc") => "fcc",
            Some("smpte240m") => "smpte240m",
            Some(_) => "bt709",
            None if jpeg || sd => "bt601",
            None => "bt709",
        };
        let range = match self.color_range.as_deref() {
            Some("pc") => "pc",
            Some(_) => "tv",
            None if jpeg => "pc",
            None => "tv",
        };
        // Without exact rounding, swscale's fast path loses a few levels
        // when a later filter converts again (grey 128 came back 124).
        format!("scale=in_color_matrix={matrix}:in_range={range}:out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int")
    }
}

pub fn probe(tools: &Tools, path: &Path) -> Result<MediaInfo> {
    let ffprobe = tools.ffprobe()?;
    let out = run(
        command(ffprobe)
            .args([
                "-v",
                "error",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
            ])
            .arg(path),
        "ffprobe",
    )?;
    let value: Value = serde_json::from_slice(&out.stdout)?;
    Ok(parse_probe(&value))
}

/// Seconds into the file, whose sound may start first.
pub(crate) fn picture_start(tools: &Tools, path: &Path) -> Result<Option<f64>> {
    let out = run(
        command(tools.ffprobe()?)
            .args(["-v", "error", "-print_format", "json"])
            .args(["-select_streams", "v:0"])
            .args(["-show_entries", "stream=start_time:format=start_time"])
            .arg(path),
        "ffprobe",
    )?;
    let value: Value = serde_json::from_slice(&out.stdout)?;
    let at = |pointer: &str| as_f64(value.pointer(pointer));
    Ok(at("/streams/0/start_time")
        .zip(at("/format/start_time"))
        .map(|(picture, file)| picture - file))
}

fn parse_rate(text: Option<&str>) -> Option<f64> {
    let text = text?;
    let mut parts = text.split('/');
    let num: f64 = parts.next()?.trim().parse().ok()?;
    let den: f64 = parts.next().unwrap_or("1").trim().parse().ok()?;
    if num <= 0.0 || den <= 0.0 {
        None
    } else {
        Some(num / den)
    }
}

fn as_f64(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

const IMAGE_CODECS: [&str; 7] = ["png", "mjpeg", "bmp", "webp", "tiff", "gif", "jpegls"];

pub(crate) fn parse_probe(v: &Value) -> MediaInfo {
    let streams = v
        .get("streams")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let is_attached_pic = |s: &Value| {
        s.pointer("/disposition/attached_pic")
            .and_then(Value::as_i64)
            == Some(1)
    };
    let video = streams.iter().find(|s| {
        s.get("codec_type").and_then(Value::as_str) == Some("video") && !is_attached_pic(s)
    });
    let audio = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(Value::as_str) == Some("audio"));

    let mut duration = as_f64(v.pointer("/format/duration")).unwrap_or(0.0);
    if duration <= 0.0 {
        duration = streams
            .iter()
            .filter_map(|s| as_f64(s.get("duration")))
            .fold(0.0, f64::max);
    }

    let mut warnings = Vec::new();
    let mut info = MediaInfo {
        duration: round3(duration),
        has_video: video.is_some(),
        has_audio: audio.is_some(),
        width: None,
        height: None,
        fps: None,
        variable_frame_rate: false,
        rotation: 0,
        video_codec: None,
        audio_codec: audio
            .and_then(|a| a.get("codec_name"))
            .and_then(Value::as_str)
            .map(String::from),
        sample_rate: audio
            .and_then(|a| as_f64(a.get("sample_rate")))
            .map(|r| r as u32),
        channels: audio
            .and_then(|a| a.get("channels"))
            .and_then(Value::as_u64)
            .map(|c| c as u32),
        is_still_image: false,
        pix_fmt: None,
        color_matrix: None,
        color_range: None,
        color_transfer: None,
        color_primaries: None,
        warnings: Vec::new(),
    };

    if let Some(vs) = video {
        let codec = vs
            .get("codec_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let r_rate = parse_rate(vs.get("r_frame_rate").and_then(Value::as_str));
        let avg_rate = parse_rate(vs.get("avg_frame_rate").and_then(Value::as_str));

        let rotation = vs
            .get("side_data_list")
            .and_then(Value::as_array)
            .and_then(|list| {
                list.iter()
                    .find_map(|sd| sd.get("rotation").and_then(Value::as_i64))
            })
            .or_else(|| {
                vs.pointer("/tags/rotate")
                    .and_then(|r| as_f64(Some(r)))
                    .map(|r| r as i64)
            })
            .unwrap_or(0);

        let (mut w, mut h) = (
            vs.get("width").and_then(Value::as_u64).map(|x| x as u32),
            vs.get("height").and_then(Value::as_u64).map(|x| x as u32),
        );
        if rotation.rem_euclid(180) == 90 {
            std::mem::swap(&mut w, &mut h);
        }

        let still = IMAGE_CODECS.contains(&codec.as_str()) && duration < 0.2;
        let vfr = match (r_rate, avg_rate) {
            (Some(r), Some(a)) if !still => ((r - a).abs() / r) > 0.01,
            _ => false,
        };

        info.width = w;
        info.height = h;
        info.fps = avg_rate.or(r_rate).map(|f| (f * 1000.0).round() / 1000.0);
        info.variable_frame_rate = vfr;
        info.rotation = rotation;
        info.video_codec = Some(codec);
        info.is_still_image = still;
        let tag = |key: &str| {
            vs.get(key)
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty() && *t != "unknown" && *t != "reserved")
                .map(String::from)
        };
        info.pix_fmt = tag("pix_fmt");
        info.color_matrix = tag("color_space");
        info.color_range = tag("color_range");
        info.color_transfer = tag("color_transfer");
        info.color_primaries = tag("color_primaries");
        if let Some(space) = info.hdr() {
            warnings.push(format!(
                "HDR video ({}). DenkoCut tone-maps it to normal video, as `grade --color-space {space}` does.",
                if space == "hlg" { "HLG" } else { "PQ" }
            ));
        }

        if vfr {
            warnings.push(
                "Variable frame rate (common in phone recordings). It is converted to a constant frame rate on export, which keeps audio and video in sync."
                    .to_string(),
            );
        }
        if rotation != 0 {
            warnings.push(format!(
                "The file is stored rotated by {rotation}°. It is played upright."
            ));
        }
    }
    if info.has_video && !info.has_audio && !info.is_still_image {
        warnings.push("No audio track. Silence is used for this clip.".to_string());
    }
    if !info.has_video && !info.has_audio {
        warnings.push("No video or audio streams were found.".to_string());
    }
    info.warnings = warnings;
    info
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_colour_tags_and_how_to_convert_each_picture() {
        let video = |extra: serde_json::Value, w: u32, h: u32| {
            let mut s = json!({"codec_type": "video", "codec_name": "h264", "width": w, "height": h,
                "r_frame_rate": "30/1", "avg_frame_rate": "30/1"});
            for (k, v) in extra.as_object().unwrap() {
                s[k] = v.clone();
            }
            parse_probe(&json!({"format": {"duration": "2"}, "streams": [s]}))
        };
        let iphone = video(
            json!({"pix_fmt": "yuv420p10le", "color_space": "bt2020nc", "color_range": "tv",
                   "color_transfer": "arib-std-b67", "color_primaries": "bt2020"}),
            1920,
            1080,
        );
        assert_eq!(iphone.hdr(), Some("hlg"));
        assert_eq!(iphone.color_matrix.as_deref(), Some("bt2020nc"));
        assert!(iphone.warnings.iter().any(|w| w.contains("HDR")));
        assert!(iphone
            .to_rec709()
            .contains("in_color_matrix=bt2020:in_range=tv"));
        // Untagged: HD as Rec. 709, SD as the older matrix, JPEG full range.
        let hd = video(json!({"pix_fmt": "yuv420p"}), 1920, 1080);
        assert_eq!(hd.hdr(), None);
        assert!(hd
            .to_rec709()
            .starts_with("scale=in_color_matrix=bt709:in_range=tv:"));
        let sd = video(json!({"color_space": "unknown"}), 640, 360);
        assert_eq!(sd.color_matrix, None);
        assert!(sd.to_rec709().contains("in_color_matrix=bt601:in_range=tv"));
        let webcam = video(json!({"pix_fmt": "yuvj420p"}), 1280, 720);
        assert!(webcam
            .to_rec709()
            .contains("in_color_matrix=bt601:in_range=pc"));
        let screen = video(
            json!({"pix_fmt": "yuv420p", "color_space": "bt709", "color_range": "pc"}),
            2560,
            1440,
        );
        assert!(screen
            .to_rec709()
            .contains("in_color_matrix=bt709:in_range=pc"));
        assert!(screen
            .to_rec709()
            .contains("out_color_matrix=bt709:out_range=tv"));
    }

    #[test]
    fn detects_variable_frame_rate_and_rotation() {
        let v = json!({
            "format": {"duration": "12.5"},
            "streams": [
                {"codec_type": "video", "codec_name": "h264", "width": 1920, "height": 1080,
                 "r_frame_rate": "30/1", "avg_frame_rate": "2789/100",
                 "side_data_list": [{"rotation": -90}]},
                {"codec_type": "audio", "codec_name": "aac", "sample_rate": "48000", "channels": 2}
            ]
        });
        let info = parse_probe(&v);
        assert!(info.variable_frame_rate);
        assert_eq!(info.rotation, -90);
        assert_eq!((info.width, info.height), (Some(1080), Some(1920)));
        assert!(info.has_audio);
        assert_eq!(info.sample_rate, Some(48000));
        assert_eq!(info.warnings.len(), 2);
    }

    #[test]
    fn constant_frame_rate_without_audio() {
        let v = json!({
            "format": {"duration": "3.0"},
            "streams": [
                {"codec_type": "video", "codec_name": "h264", "width": 1280, "height": 720,
                 "r_frame_rate": "30000/1001", "avg_frame_rate": "30000/1001"}
            ]
        });
        let info = parse_probe(&v);
        assert!(!info.variable_frame_rate);
        assert!(!info.has_audio);
        assert_eq!(info.fps, Some(29.97));
    }

    #[test]
    fn still_image_is_recognised() {
        let v = json!({
            "format": {},
            "streams": [{"codec_type": "video", "codec_name": "png", "width": 800, "height": 600,
                         "r_frame_rate": "25/1", "avg_frame_rate": "0/0"}]
        });
        assert!(parse_probe(&v).is_still_image);
    }
}
