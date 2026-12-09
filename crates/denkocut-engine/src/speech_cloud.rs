// SPDX-License-Identifier: AGPL-3.0-only
//! Transcription by a cloud service with the person's own key: Deepgram,
//! AssemblyAI or ElevenLabs. Only the clip's sound is sent (16 kHz mono
//! FLAC), only when the person chose the service, and the service bills the
//! person's own account. Filler words are always kept, so the clean-up can
//! find them.
//!
//! The key comes from the service's environment variable, or else from the
//! keychain entry the desktop app saves (service "DenkoCut").
//!
//! Or through DenkoCut's own cloud, paid in DenkoCut AI credits: the
//! sound goes up in pieces of Opus (`denkocut`), with the sign-in the desktop
//! app saved, or `DENKOCUT_CLOUD_AI_URL` with `DENKOCUT_CLOUD_TOKEN`.

use std::path::Path;
use std::time::Duration;

use serde_json::{json, Map, Value};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::unversioned::multipart::Form;

use crate::error::{failed, Error, Result};
use crate::model::Word;
use crate::transcribe::SpeechEngine;
use crate::util::round3;

/// The keychain service the desktop app saves keys under.
const KEYCHAIN_SERVICE: &str = "DenkoCut";
/// The keychain entry the desktop app saves the DenkoCut sign-in in.
const SESSION_ACCOUNT: &str = "cloud-session";

/// How long a service may take with one clip, upload included.
const TIMEOUT: Duration = Duration::from_secs(30 * 60);

#[derive(Debug)]
pub(crate) struct Heard {
    pub words: Vec<Word>,
    pub language: Option<String>,
    pub model: String,
}

/// The keychain entry and environment variable for a service's key.
pub fn key_slot(engine: SpeechEngine) -> Option<(&'static str, &'static str)> {
    match engine {
        SpeechEngine::Deepgram => Some(("deepgram-api-key", "DEEPGRAM_API_KEY")),
        SpeechEngine::Assemblyai => Some(("assemblyai-api-key", "ASSEMBLYAI_API_KEY")),
        SpeechEngine::Elevenlabs => Some(("elevenlabs-api-key", "ELEVENLABS_API_KEY")),
        SpeechEngine::Whisper
        | SpeechEngine::ParakeetV2
        | SpeechEngine::ParakeetV3
        | SpeechEngine::Denkocut => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub(crate) url: String,
    pub(crate) token: String,
}

/// The DenkoCut sign-in: `DENKOCUT_CLOUD_AI_URL` with `DENKOCUT_CLOUD_TOKEN`
/// (for a computer without the app), or else the one the desktop app saved.
pub fn session() -> Option<Session> {
    let from_env = std::env::var("DENKOCUT_CLOUD_AI_URL")
        .ok()
        .zip(std::env::var("DENKOCUT_CLOUD_TOKEN").ok());
    let (url, token) = match from_env {
        Some(pair) => pair,
        None => {
            let entry = keyring::Entry::new(KEYCHAIN_SERVICE, SESSION_ACCOUNT).ok()?;
            saved_session(&entry.get_password().ok()?)?
        }
    };
    usable_session(&url, &token)
}

/// The sign-in for DenkoCut's API itself (sync): `DENKOCUT_CLOUD_URL` with
/// `DENKOCUT_CLOUD_TOKEN`, or else the cloud's address the app saved.
pub fn api_session() -> Option<Session> {
    let from_env = std::env::var("DENKOCUT_CLOUD_URL")
        .ok()
        .zip(std::env::var("DENKOCUT_CLOUD_TOKEN").ok());
    let (url, token) = match from_env {
        Some(pair) => pair,
        None => {
            let entry = keyring::Entry::new(KEYCHAIN_SERVICE, SESSION_ACCOUNT).ok()?;
            let saved: Value = serde_json::from_str(&entry.get_password().ok()?).ok()?;
            (
                saved["origin"].as_str()?.to_string(),
                saved["token"].as_str()?.to_string(),
            )
        }
    };
    usable_session(&url, &token)
}

/// The address and token in the app's keychain entry `{origin, token, ai}`:
/// DenkoCut AI's address when it differs from the cloud's.
fn saved_session(entry: &str) -> Option<(String, String)> {
    let saved: Value = serde_json::from_str(entry).ok()?;
    let url = saved["ai"].as_str().or(saved["origin"].as_str())?;
    Some((url.to_string(), saved["token"].as_str()?.to_string()))
}

/// A session the engine will send its token to: https, or plain http only to
/// this computer (the dev server).
fn usable_session(url: &str, token: &str) -> Option<Session> {
    let url = url.trim().trim_end_matches('/');
    let token = token.trim();
    let loopback = |rest: &str| {
        ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| {
            rest.strip_prefix(host)
                .is_some_and(|after| after.is_empty() || after.starts_with([':', '/']))
        })
    };
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://").filter(|rest| loopback(rest)))?;
    (!rest.is_empty() && !token.is_empty()).then(|| Session {
        url: url.to_string(),
        token: token.to_string(),
    })
}

pub(crate) fn require_session() -> Result<Session> {
    session().ok_or_else(|| Error::ToolMissing {
        tool: "a DenkoCut sign-in".into(),
        hint: "Sign in to DenkoCut in the app's account menu (Creator and up), or set DENKOCUT_CLOUD_AI_URL and DENKOCUT_CLOUD_TOKEN.".into(),
    })
}

/// The client for every service: the system's certificates, and statuses
/// read as answers rather than errors.
pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into()
}

/// Transcribe one piece of a clip (Opus in Ogg, `seconds` long) through
/// DenkoCut's cloud. Word times are from the start of the piece.
pub(crate) fn denkocut(
    session: &Session,
    sound: &Path,
    seconds: f64,
    language: Option<&str>,
    terms: &[String],
) -> Result<Heard> {
    let mut request = agent()
        .post(format!("{}/v1/speech", session.url))
        .query("seconds", format!("{seconds:.3}"));
    if let Some(lang) = language {
        request = request.query("language", lang);
    }
    for term in terms {
        request = request.query("term", term);
    }
    let sent = request
        .header("Authorization", format!("Bearer {}", session.token))
        .header("Content-Type", "audio/ogg")
        .send(&std::fs::read(sound)?[..]);
    let mut response = sent.map_err(|e| failed(format!("couldn't reach DenkoCut: {e}")))?;
    let status = response.status().as_u16();
    let body: Value = response
        .body_mut()
        .with_config()
        .limit(50 * 1024 * 1024)
        .read_json()
        .unwrap_or(Value::Null);
    let message = body
        .pointer("/error/message")
        .and_then(Value::as_str)
        .map(String::from)
        .unwrap_or_else(|| format!("DenkoCut answered {status}"));
    if status == 401 {
        return Err(Error::ToolMissing {
            tool: "a DenkoCut sign-in".into(),
            hint: format!("{message} The sign-in may have ended: sign in again in the app."),
        });
    }
    if !(200..300).contains(&status) {
        return Err(failed(message));
    }
    let words = body["words"]
        .as_array()
        .ok_or_else(|| failed("DenkoCut's answer has no words"))?
        .iter()
        .filter_map(|w| {
            word(
                w["text"].as_str()?,
                w["start"].as_f64()?,
                w["end"].as_f64()?,
            )
        })
        .collect();
    Ok(Heard {
        words,
        language: body["language"].as_str().map(String::from),
        model: "denkocut".into(),
    })
}

pub fn api_key(engine: SpeechEngine) -> Option<String> {
    let (account, env) = key_slot(engine)?;
    let from_env = std::env::var(env).ok();
    let key = from_env.or_else(|| {
        keyring::Entry::new(KEYCHAIN_SERVICE, account)
            .ok()?
            .get_password()
            .ok()
    })?;
    let key = key.trim().to_string();
    (!key.is_empty()).then_some(key)
}

pub(crate) fn require_key(engine: SpeechEngine) -> Result<String> {
    api_key(engine).ok_or_else(|| Error::ToolMissing {
        tool: format!("a {} key", engine.label()),
        hint: format!(
            "Save it in the Transcript panel's engine menu, or set {}.",
            key_slot(engine).map_or("", |s| s.1)
        ),
    })
}

pub(crate) fn transcribe(
    engine: SpeechEngine,
    audio: &Path,
    media_id: &str,
    language: Option<&str>,
    terms: &[String],
) -> Result<Heard> {
    let name = engine.label();
    let key = require_key(engine)?;
    let agent = agent();
    let bytes = std::fs::read(audio)?;
    let mut heard = match engine {
        SpeechEngine::Deepgram => deepgram(&agent, &key, &bytes, language, terms)?,
        SpeechEngine::Assemblyai => assemblyai(&agent, &key, bytes, language, terms)?,
        SpeechEngine::Elevenlabs => elevenlabs(&agent, &key, audio, language, terms)?,
        SpeechEngine::Whisper
        | SpeechEngine::ParakeetV2
        | SpeechEngine::ParakeetV3
        | SpeechEngine::Denkocut => {
            return Err(failed(format!("{name} isn't a service with its own key")))
        }
    };
    for (i, w) in heard.words.iter_mut().enumerate() {
        w.id = format!("{media_id}.w{i}");
    }
    Ok(heard)
}

fn reply(
    name: &str,
    sent: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<Value> {
    let mut response = sent.map_err(|e| failed(format!("couldn't reach {name}: {e}")))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(200 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| failed(format!("{name}'s answer couldn't be read: {e}")))?;
    if status == 401 || status == 403 {
        return Err(failed(format!(
            "{name} refused the key ({status}). Save it again in the Transcript panel's engine menu."
        )));
    }
    if !(200..300).contains(&status) {
        let detail: String = body.chars().take(300).collect();
        return Err(failed(format!("{name} answered {status}: {detail}")));
    }
    serde_json::from_str(&body).map_err(|e| failed(format!("{name}'s answer isn't JSON: {e}")))
}

fn deepgram(
    agent: &ureq::Agent,
    key: &str,
    audio: &[u8],
    language: Option<&str>,
    terms: &[String],
) -> Result<Heard> {
    let mut request = agent
        .post("https://api.deepgram.com/v1/listen")
        .query("model", "nova-3")
        .query("smart_format", "true")
        .query("filler_words", "true")
        // Keep the audio out of Deepgram's model training.
        .query("mip_opt_out", "true");
    request = match language {
        Some(lang) => request.query("language", lang),
        None => request.query("detect_language", "true"),
    };
    for term in terms {
        request = request.query("keyterm", term);
    }
    let value = reply(
        "Deepgram",
        request
            .header("Authorization", format!("Token {key}"))
            .header("Content-Type", "audio/flac")
            .send(audio),
    )?;
    Ok(parse_deepgram(&value))
}

pub(crate) fn parse_deepgram(value: &Value) -> Heard {
    let channel = value.pointer("/results/channels/0");
    let words = channel
        .and_then(|c| c.pointer("/alternatives/0/words"))
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|w| {
                    let text = w
                        .get("punctuated_word")
                        .or_else(|| w.get("word"))
                        .and_then(Value::as_str)?;
                    word(text, w.get("start")?.as_f64()?, w.get("end")?.as_f64()?)
                })
                .collect()
        })
        .unwrap_or_default();
    Heard {
        words,
        language: channel
            .and_then(|c| c.get("detected_language"))
            .and_then(Value::as_str)
            .map(String::from),
        model: "deepgram nova-3".into(),
    }
}

fn assemblyai(
    agent: &ureq::Agent,
    key: &str,
    audio: Vec<u8>,
    language: Option<&str>,
    terms: &[String],
) -> Result<Heard> {
    const NAME: &str = "AssemblyAI";
    const API: &str = "https://api.assemblyai.com/v2";
    let uploaded = reply(
        NAME,
        agent
            .post(format!("{API}/upload"))
            .header("Authorization", key)
            .header("Content-Type", "application/octet-stream")
            .send(audio),
    )?;
    let url = uploaded
        .get("upload_url")
        .and_then(Value::as_str)
        .ok_or_else(|| failed("AssemblyAI didn't say where the upload went"))?;
    let mut job = Map::new();
    job.insert("audio_url".into(), json!(url));
    job.insert("disfluencies".into(), json!(true));
    match language {
        Some(lang) => job.insert("language_code".into(), json!(lang)),
        None => job.insert("language_detection".into(), json!(true)),
    };
    if !terms.is_empty() {
        job.insert("keyterms_prompt".into(), json!(terms));
    }
    let started = reply(
        NAME,
        agent
            .post(format!("{API}/transcript"))
            .header("Authorization", key)
            .send_json(Value::Object(job)),
    )?;
    let id = started
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| failed("AssemblyAI didn't give the transcript an id"))?;
    let started_at = std::time::Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(3));
        let value = reply(
            NAME,
            agent
                .get(format!("{API}/transcript/{id}"))
                .header("Authorization", key)
                .call(),
        )?;
        match value.get("status").and_then(Value::as_str) {
            Some("completed") => return Ok(parse_assemblyai(&value)),
            Some("error") => {
                let why = value.get("error").and_then(Value::as_str).unwrap_or("");
                return Err(failed(format!("AssemblyAI couldn't transcribe it: {why}")));
            }
            _ if started_at.elapsed() > TIMEOUT => {
                return Err(failed("AssemblyAI took more than 30 minutes"))
            }
            _ => {}
        }
    }
}

pub(crate) fn parse_assemblyai(value: &Value) -> Heard {
    let words = value
        .get("words")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|w| {
                    let ms = |k: &str| w.get(k).and_then(Value::as_f64).map(|t| t / 1000.0);
                    word(w.get("text")?.as_str()?, ms("start")?, ms("end")?)
                })
                .collect()
        })
        .unwrap_or_default();
    Heard {
        words,
        language: value
            .get("language_code")
            .and_then(Value::as_str)
            .map(String::from),
        model: value
            .get("speech_model_used")
            .or_else(|| value.get("speech_model"))
            .and_then(Value::as_str)
            .map_or_else(|| "assemblyai".to_string(), |m| format!("assemblyai {m}")),
    }
}

fn elevenlabs(
    agent: &ureq::Agent,
    key: &str,
    audio: &Path,
    language: Option<&str>,
    terms: &[String],
) -> Result<Heard> {
    let mut form = Form::new()
        .text("model_id", "scribe_v3")
        .text("timestamps_granularity", "word")
        .text("tag_audio_events", "false")
        // Keep filler words, false starts and repeats.
        .text("no_verbatim", "false")
        .file("file", audio)?;
    if let Some(lang) = language {
        form = form.text("language_code", lang);
    }
    for term in terms {
        form = form.text("keyterms", term);
    }
    let value = reply(
        "ElevenLabs",
        agent
            .post("https://api.elevenlabs.io/v1/speech-to-text")
            .header("xi-api-key", key)
            .send(form),
    )?;
    Ok(parse_elevenlabs(&value))
}

pub(crate) fn parse_elevenlabs(value: &Value) -> Heard {
    let words = value
        .get("words")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter(|w| w.get("type").and_then(Value::as_str) == Some("word"))
                .filter_map(|w| {
                    word(
                        w.get("text")?.as_str()?,
                        w.get("start")?.as_f64()?,
                        w.get("end")?.as_f64()?,
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    Heard {
        words,
        language: value
            .get("language_code")
            .and_then(Value::as_str)
            .map(String::from),
        model: "elevenlabs scribe_v3".into(),
    }
}

/// A word without its id (given once all are in), or `None` when there's
/// no text.
fn word(text: &str, start: f64, end: f64) -> Option<Word> {
    let text = text.trim();
    (!text.is_empty()).then(|| Word {
        id: String::new(),
        start: round3(start),
        end: round3(end.max(start)),
        text: text.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};

    #[test]
    fn the_sign_in_goes_only_to_https_or_this_computer() {
        let entry =
            r#"{"origin":"https://api.denkocut.com","token":"t1","ai":"https://ai.denkocut.com/"}"#;
        let (url, token) = saved_session(entry).unwrap();
        assert_eq!(
            usable_session(&url, &token).unwrap().url,
            "https://ai.denkocut.com"
        );
        // An app that saved no `ai` address: the cloud's own.
        let (url, _) =
            saved_session(r#"{"origin":"https://api.denkocut.com","token":"t1"}"#).unwrap();
        assert_eq!(url, "https://api.denkocut.com");
        assert!(usable_session("http://127.0.0.1:8787", "t").is_some());
        assert!(usable_session("http://[::1]:8787/", "t").is_some());
        assert!(usable_session("http://localhost", "t").is_some());
        assert!(usable_session("http://127.0.0.1.evil.com", "t").is_none());
        assert!(usable_session("http://ai.denkocut.com", "t").is_none());
        assert!(usable_session("https://ai.denkocut.com", " ").is_none());
        assert!(saved_session("not json").is_none());
    }

    const CRLF: &str = "\r\n";

    fn fake_cloud(status: u16, body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                head.push_str(&line);
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut sound = vec![0; length];
            reader.read_exact(&mut sound).unwrap();
            let head_out = [
                format!("HTTP/1.1 {status} X"),
                "Content-Type: application/json".into(),
                format!("Content-Length: {}", body.len()),
                "Connection: close".into(),
            ];
            let answer = format!("{}{CRLF}{CRLF}{body}", head_out.join(CRLF));
            (&stream).write_all(answer.as_bytes()).unwrap();
            format!("{head}{}", String::from_utf8_lossy(&sound))
        });
        (url, served)
    }

    fn sound_file(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("denkocut-{name}-{}.ogg", std::process::id()));
        std::fs::write(&path, b"OggS sound").unwrap();
        path
    }

    #[test]
    fn denkocut_sends_the_sound_with_the_sign_in_and_reads_the_words_back() {
        let (url, served) = fake_cloud(
            200,
            r#"{"language":"en","words":[{"text":"So,","start":0.5,"end":0.7},{"text":" ","start":1,"end":1.1},{"text":"DenkoCut.","start":1.2,"end":1.9}],"seconds":150.4,"credits":3}"#,
        );
        let session = usable_session(&url, "tok-1").unwrap();
        let sound = sound_file("speech-ok");
        let heard = denkocut(&session, &sound, 150.0, Some("en"), &["Tauri".into()]).unwrap();
        let _ = std::fs::remove_file(&sound);
        assert_eq!(
            texts(&heard),
            vec![("So,", 0.5, 0.7), ("DenkoCut.", 1.2, 1.9)]
        );
        assert_eq!(heard.language.as_deref(), Some("en"));
        let request = served.join().unwrap();
        assert!(
            request.starts_with("POST /v1/speech?seconds=150.000&language=en&term=Tauri "),
            "{request}"
        );
        assert!(
            request.contains("authorization: Bearer tok-1")
                || request.contains("Authorization: Bearer tok-1"),
            "{request}"
        );
        assert!(request.ends_with("OggS sound"), "{request}");
    }

    #[test]
    fn denkocut_says_what_the_cloud_refused_and_asks_to_sign_in_again() {
        let (url, served) = fake_cloud(
            402,
            r#"{"error":{"code":"balance","message":"You're out of DenkoCut AI credits. Add credits to keep going."}}"#,
        );
        let sound = sound_file("speech-balance");
        let error =
            denkocut(&usable_session(&url, "t").unwrap(), &sound, 10.0, None, &[]).unwrap_err();
        served.join().unwrap();
        assert_eq!(error.code(), crate::error::Code::Failed);
        assert!(
            error.to_string().contains("out of DenkoCut AI credits"),
            "{error}"
        );

        let (url, served) = fake_cloud(
            401,
            r#"{"error":{"code":"signed_out","message":"Sign in to DenkoCut in the app to transcribe in the cloud."}}"#,
        );
        let error =
            denkocut(&usable_session(&url, "t").unwrap(), &sound, 10.0, None, &[]).unwrap_err();
        served.join().unwrap();
        let _ = std::fs::remove_file(&sound);
        assert_eq!(error.code(), crate::error::Code::ToolMissing);
    }

    fn texts(heard: &Heard) -> Vec<(&str, f64, f64)> {
        heard
            .words
            .iter()
            .map(|w| (w.text.as_str(), w.start, w.end))
            .collect()
    }

    #[test]
    fn deepgram_words_use_their_punctuated_form() {
        let value = json!({"results": {"channels": [{
            "detected_language": "en",
            "alternatives": [{"words": [
                {"word": "uh", "start": 0.08, "end": 0.32, "confidence": 0.9, "punctuated_word": "Uh,"},
                {"word": "hello", "start": 0.4, "end": 0.8, "confidence": 0.99, "punctuated_word": "hello."}
            ]}]
        }]}});
        let heard = parse_deepgram(&value);
        assert_eq!(
            texts(&heard),
            vec![("Uh,", 0.08, 0.32), ("hello.", 0.4, 0.8)]
        );
        assert_eq!(heard.language.as_deref(), Some("en"));
    }

    #[test]
    fn assemblyai_times_are_milliseconds() {
        let value = json!({
            "status": "completed",
            "language_code": "en_us",
            "words": [
                {"text": "Um,", "start": 250, "end": 600, "confidence": 0.8},
                {"text": "so", "start": 700, "end": 900, "confidence": 0.9}
            ]
        });
        let heard = parse_assemblyai(&value);
        assert_eq!(texts(&heard), vec![("Um,", 0.25, 0.6), ("so", 0.7, 0.9)]);
        assert_eq!(heard.language.as_deref(), Some("en_us"));
        assert_eq!(heard.model, "assemblyai");
    }

    #[test]
    fn elevenlabs_keeps_words_and_drops_spacing_and_sounds() {
        let value = json!({
            "language_code": "eng",
            "words": [
                {"text": "Hi.", "start": 0.1, "end": 0.4, "type": "word"},
                {"text": " ", "start": 0.4, "end": 0.5, "type": "spacing"},
                {"text": "(laughs)", "start": 0.5, "end": 1.0, "type": "audio_event"},
                {"text": "um", "start": 1.0, "end": 1.2, "type": "word"}
            ]
        });
        let heard = parse_elevenlabs(&value);
        assert_eq!(texts(&heard), vec![("Hi.", 0.1, 0.4), ("um", 1.0, 1.2)]);
    }

    #[test]
    fn a_reply_without_words_has_none() {
        assert!(parse_deepgram(&json!({})).words.is_empty());
        assert!(parse_assemblyai(&json!({"words": null})).words.is_empty());
        assert!(parse_elevenlabs(&json!({"words": []})).words.is_empty());
    }
}
