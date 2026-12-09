// SPDX-License-Identifier: AGPL-3.0-only
//! The session token lives in the system keychain with the address it was
//! issued by, and is only ever sent back there. The web view never sees it.
//!
//! Without `DENKOCUT_CLOUD_URL` at build time there is no cloud, and nothing
//! here touches the network.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tauri_plugin_http::reqwest;
use tauri_plugin_http::reqwest::header::CONTENT_TYPE;
use tauri_plugin_http::reqwest::Url;

const SESSION_ACCOUNT: &str = "cloud-session";
const BROWSER_WAIT: Duration = Duration::from_secs(5 * 60);

static BROWSER_CANCELLED: AtomicBool = AtomicBool::new(false);

/// A release build ignores the environment, so a variable set on someone's
/// computer can't point the app at a look-alike cloud and its sign-in page.
fn address(name: &str, built: Option<&str>) -> Option<Url> {
    let from_env = cfg!(debug_assertions)
        .then(|| std::env::var(name).ok())
        .flatten();
    usable_address(from_env.as_deref().or(built)?)
}

/// https, or plain http only to this computer (the dev server).
fn usable_address(raw: &str) -> Option<Url> {
    let url = Url::parse(raw.trim().trim_end_matches('/')).ok()?;
    let loopback = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    (url.scheme() == "https" || (url.scheme() == "http" && loopback)).then_some(url)
}

fn cloud_url() -> Option<Url> {
    address("DENKOCUT_CLOUD_URL", option_env!("DENKOCUT_CLOUD_URL"))
}

pub fn ai_session() -> Option<(String, String)> {
    let cloud = cloud_url()?;
    Some((origin(&ai_url(&cloud)), saved_token(&cloud)?))
}

fn ai_url(cloud: &Url) -> Url {
    address(
        "DENKOCUT_CLOUD_AI_URL",
        option_env!("DENKOCUT_CLOUD_AI_URL"),
    )
    .unwrap_or_else(|| cloud.clone())
}

fn origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

fn require_cloud() -> Result<Url, String> {
    cloud_url().ok_or_else(|| {
        "DenkoCut cloud isn't part of this version. Everything on this computer works without it."
            .to_string()
    })
}

fn keychain() -> Result<keyring::Entry, String> {
    keyring::Entry::new(crate::KEYCHAIN_SERVICE, SESSION_ACCOUNT).map_err(|e| e.to_string())
}

fn saved_token(cloud: &Url) -> Option<String> {
    let text = keychain().ok()?.get_password().ok()?;
    token_for(&text, &origin(cloud))
}

/// Only for the origin it was saved for. The engine's cloud transcription
/// reads the same entry.
fn token_for(entry: &str, origin: &str) -> Option<String> {
    let saved: Value = serde_json::from_str(entry).ok()?;
    (saved["origin"].as_str() == Some(origin))
        .then(|| saved["token"].as_str().map(str::to_string))
        .flatten()
}

fn save_token(cloud: &Url, token: &str) -> Result<(), String> {
    let entry = json!({ "origin": origin(cloud), "token": token, "ai": origin(&ai_url(cloud)) })
        .to_string();
    keychain()?
        .set_password(&entry)
        .map_err(|e| format!("Couldn't save the sign-in to the system keychain: {e}"))
}

fn forget_token() {
    if let Ok(entry) = keychain() {
        let _ = entry.delete_credential();
    }
}

/// Never follows redirects, so a reply can't send the token on to another
/// address.
fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())
}

const OFFLINE: &str = "Couldn't reach DenkoCut cloud. Check the internet connection and try again.";

async fn reply(response: reqwest::Response) -> Value {
    let status = response.status().as_u16();
    let bytes = response.bytes().await.unwrap_or_default();
    let body = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
    json!({ "status": status, "body": body })
}

async fn post(cloud: &Url, path: &str, body: Value) -> Result<reqwest::Response, String> {
    client()?
        .post(format!("{}{path}", origin(cloud)))
        .header(CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|_| OFFLINE.to_string())
}

#[tauri::command]
pub fn cloud_available() -> bool {
    cloud_url().is_some()
}

#[tauri::command]
pub async fn cloud_fetch(
    method: String,
    path: String,
    body: Option<Value>,
) -> Result<Value, String> {
    let cloud = require_cloud()?;
    if !is_api_path(&path) {
        return Err(format!("DenkoCut only calls the cloud's API, not {path}."));
    }
    let method = match method.to_ascii_uppercase().as_str() {
        "GET" => reqwest::Method::GET,
        "POST" => reqwest::Method::POST,
        "PUT" => reqwest::Method::PUT,
        "PATCH" => reqwest::Method::PATCH,
        "DELETE" => reqwest::Method::DELETE,
        other => return Err(format!("Cloud calls can't use {other}.")),
    };
    let mut request = client()?.request(method, format!("{}{path}", origin(&cloud)));
    if let Some(token) = saved_token(&cloud) {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request
            .header(CONTENT_TYPE, "application/json")
            .body(body.to_string());
    }
    let response = request.send().await.map_err(|_| OFFLINE.to_string())?;
    Ok(reply(response).await)
}

/// No empty, `.` or `..` segment, written plainly or percent-encoded.
fn is_api_path(path: &str) -> bool {
    let route = path.split('?').next().unwrap_or_default();
    route.starts_with("/v1/")
        && route.split('/').skip(1).all(|s| {
            let s = s.to_ascii_lowercase().replace("%2e", ".");
            !s.is_empty() && s != "." && s != ".."
        })
}

/// Each segment percent-encoded: a project's key is a folder name.
fn api_path(segments: &[&str]) -> Result<String, String> {
    let mut url = Url::parse("http://cloud/").map_err(|e| e.to_string())?;
    url.path_segments_mut()
        .map_err(|_| "Couldn't build the cloud address.".to_string())?
        .clear()
        .extend(segments);
    Ok(url.path().to_string())
}

/// A review copy the engine rendered: an .mp4 in a project's `.denkocut/renders`.
/// The only files this side uploads, so the web view can't send anything else.
fn review_copy(file: &str) -> Result<std::path::PathBuf, String> {
    let refused = || "Only a review copy rendered by DenkoCut can be shared.".to_string();
    let path = std::fs::canonicalize(file).map_err(|_| refused())?;
    let parent = path.parent().ok_or_else(refused)?;
    let in_renders = parent.file_name().is_some_and(|n| n == "renders")
        && parent
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|n| n == ".denkocut");
    let mp4 = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
    if in_renders && mp4 && path.is_file() {
        Ok(path)
    } else {
        Err(refused())
    }
}

/// Where storage may take an upload: https, or the dev cloud's own loopback address.
fn is_upload_url(url: &str, cloud: &Url) -> bool {
    Url::parse(url).is_ok_and(|u| u.scheme() == "https" || origin(&u) == origin(cloud))
}

struct Counted<F: FnMut(u64)> {
    file: std::fs::File,
    sent: u64,
    total: u64,
    said: Option<u64>,
    say: F,
}

impl<F: FnMut(u64)> Read for Counted<F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(buf)?;
        self.sent += n as u64;
        let percent = (self.sent * 100)
            .checked_div(self.total)
            .unwrap_or(100)
            .min(100);
        if self.said != Some(percent) {
            self.said = Some(percent);
            (self.say)(percent);
        }
        Ok(n)
    }
}

fn put_file(
    url: &str,
    path: &std::path::Path,
    content_type: &str,
    tagging: Option<&str>,
    say: impl FnMut(u64) + Send + 'static,
) -> Result<(), String> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_connect(Some(Duration::from_secs(15)))
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into();
    let file =
        std::fs::File::open(path).map_err(|e| format!("Couldn't read the review copy: {e}"))?;
    let total = file.metadata().map_err(|e| e.to_string())?.len();
    let body = Counted {
        file,
        sent: 0,
        total,
        said: None,
        say,
    };
    // Storage needs the exact length; set here, ureq sends it rather than chunks.
    let mut request = agent
        .put(url)
        .header("content-type", content_type)
        .header("content-length", total);
    if let Some(tagging) = tagging {
        request = request.header("x-amz-tagging", tagging);
    }
    let response = request
        .send(ureq::SendBody::from_owned_reader(body))
        .map_err(|_| OFFLINE.to_string())?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(format!(
            "Storage refused the review copy ({}). Share the version again.",
            response.status().as_u16()
        ))
    }
}

#[tauri::command]
pub async fn cloud_upload_review(
    app: AppHandle,
    project: String,
    version: String,
    file: String,
    changes: Option<Value>,
) -> Result<Value, String> {
    let cloud = require_cloud()?;
    let path = review_copy(&file)?;
    let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    let started = cloud_fetch(
        "POST".into(),
        api_path(&["v1", "projects", &project, "versions", &version, "upload"])?,
        Some(json!({ "size": size })),
    )
    .await?;
    if started["status"] != 200 {
        return Ok(started);
    }
    let body = &started["body"];
    let (Some(url), Some(upload)) = (body["url"].as_str(), body["upload"].as_str()) else {
        return Err("DenkoCut cloud didn't say where to upload.".into());
    };
    if !is_upload_url(url, &cloud) {
        return Err("DenkoCut cloud gave an upload address this app won't use.".into());
    }
    let content_type = body["headers"]["content-type"]
        .as_str()
        .unwrap_or("video/mp4")
        .to_string();
    let tagging = body["headers"]["x-amz-tagging"]
        .as_str()
        .map(str::to_string);
    let (url, upload) = (url.to_string(), upload.to_string());
    let say = move |percent: u64| {
        let _ = app.emit("review-upload", percent);
    };
    tauri::async_runtime::spawn_blocking(move || {
        put_file(&url, &path, &content_type, tagging.as_deref(), say)
    })
    .await
    .map_err(|e| e.to_string())??;
    cloud_fetch(
        "POST".into(),
        api_path(&["v1", "projects", &project, "versions", &version, "uploaded"])?,
        Some(match changes {
            Some(changes) => json!({ "upload": upload, "changes": changes }),
            None => json!({ "upload": upload }),
        }),
    )
    .await
}

/// Dodo Payments' own pages: the only pages a billing reply may open.
fn is_billing_page(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    let dodo = url
        .host_str()
        .is_some_and(|h| h == "dodopayments.com" || h.ends_with(".dodopayments.com"));
    url.scheme() == "https" && url.port().is_none() && dodo
}

#[tauri::command]
pub async fn cloud_open_billing(path: String, body: Value) -> Result<Value, String> {
    if path != "/v1/billing/checkout" && path != "/v1/billing/portal" {
        return Err(format!("{path} isn't a billing page."));
    }
    let mut reply = cloud_fetch("POST".into(), path, Some(body)).await?;
    if let Some(url) = reply["body"]["url"].as_str().map(str::to_string) {
        if !is_billing_page(&url) {
            return Err("DenkoCut cloud sent a payment page that isn't Dodo Payments'.".into());
        }
        open_in_browser(&url)?;
        reply["body"] = json!({ "opened": true });
    }
    Ok(reply)
}

#[tauri::command]
pub async fn cloud_email_start(email: String) -> Result<Value, String> {
    let cloud = require_cloud()?;
    Ok(reply(post(&cloud, "/auth/email/start", json!({ "email": email })).await?).await)
}

/// The body carries the session, never the token.
#[tauri::command]
pub async fn cloud_email_verify(email: String, code: String) -> Result<Value, String> {
    let cloud = require_cloud()?;
    let response = post(
        &cloud,
        "/auth/email/verify",
        json!({ "email": email, "code": code }),
    )
    .await?;
    keep_session(&cloud, reply(response).await)
}

fn keep_session(cloud: &Url, mut reply: Value) -> Result<Value, String> {
    if reply["status"] == 200 {
        let token = reply["body"]["token"]
            .as_str()
            .ok_or("DenkoCut cloud didn't send a sign-in.")?
            .to_string();
        save_token(cloud, &token)?;
        reply["body"] = reply["body"]["session"].take();
    }
    Ok(reply)
}

fn random_text() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Without a shell.
pub(crate) fn open_in_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let started = std::process::Command::new("rundll32")
        .arg("url.dll,FileProtocolHandler")
        .arg(url)
        .spawn();
    #[cfg(target_os = "macos")]
    let started = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let started = std::process::Command::new("xdg-open").arg(url).spawn();
    started
        .map(|_| ())
        .map_err(|e| format!("Couldn't open the browser: {e}"))
}

#[derive(Debug, PartialEq)]
enum Callback {
    Code(String),
    Error(String),
}

/// Checks the state. None for anything else, such as a favicon request.
fn read_callback(request_line: &str, state: &str) -> Option<Callback> {
    let target = request_line.strip_prefix("GET ")?.split(' ').next()?;
    let url = Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    if url.path() != "/callback" {
        return None;
    }
    let param = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    if param("state").as_deref() != Some(state) {
        return None;
    }
    match (param("code"), param("error")) {
        (Some(code), _) => Some(Callback::Code(code)),
        (None, Some(error)) => Some(Callback::Error(error)),
        _ => None,
    }
}

fn answer_browser(mut stream: &TcpStream, finished: bool) {
    let (status, text) = if finished {
        (
            "200 OK",
            "You're signed in to DenkoCut. You can close this tab.",
        )
    } else {
        ("404 Not Found", "")
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>DenkoCut</title><body style=\"font:16px system-ui;margin:20vh auto;max-width:28em;text-align:center\">{text}</body>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
}

fn wait_for_callback(listener: &TcpListener, state: &str) -> Result<Callback, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let started = Instant::now();
    loop {
        if BROWSER_CANCELLED.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        if started.elapsed() > BROWSER_WAIT {
            return Err("The sign-in took too long. Try again.".into());
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut line = String::new();
                let _ = BufReader::new(&stream).read_line(&mut line);
                let callback = read_callback(line.trim_end(), state);
                answer_browser(&stream, callback.is_some());
                if let Some(callback) = callback {
                    return Ok(callback);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(200))
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Sign in with Google or GitHub in the system browser (RFC 8252): listen on
/// a loopback port, open the cloud's start page with a PKCE challenge, then
/// trade the code the browser brings back, with the verifier, for a session.
/// `{status: 0}` when the person cancelled.
#[tauri::command]
pub async fn cloud_sign_in_browser(provider: String) -> Result<Value, String> {
    let cloud = require_cloud()?;
    if provider != "google" && provider != "github" {
        return Err(format!("DenkoCut can't sign in with \"{provider}\"."));
    }
    let verifier = random_text()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_text()?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let mut start = Url::parse(&format!("{}/auth/{provider}/start", origin(&cloud)))
        .map_err(|e| e.to_string())?;
    start
        .query_pairs_mut()
        .append_pair("port", &port.to_string())
        .append_pair("state", &state)
        .append_pair("challenge", &challenge);
    BROWSER_CANCELLED.store(false, Ordering::Relaxed);
    open_in_browser(start.as_str())?;
    let waited = tauri::async_runtime::spawn_blocking(move || wait_for_callback(&listener, &state))
        .await
        .map_err(|e| e.to_string())?;
    let code = match waited {
        Ok(Callback::Code(code)) => code,
        Ok(Callback::Error(error)) if error == "cancelled" => return Ok(json!({ "status": 0 })),
        Ok(Callback::Error(_)) => {
            return Ok(
                json!({ "status": 400, "body": { "error": { "code": "failed", "message": "The sign-in didn't finish. Try again, or use your email address." } } }),
            )
        }
        Err(reason) if reason == "cancelled" => return Ok(json!({ "status": 0 })),
        Err(reason) => return Err(reason),
    };
    let response = post(
        &cloud,
        "/auth/exchange",
        json!({ "code": code, "verifier": verifier }),
    )
    .await?;
    keep_session(&cloud, reply(response).await)
}

#[tauri::command]
pub fn cloud_sign_in_cancel() {
    BROWSER_CANCELLED.store(true, Ordering::Relaxed);
}

#[tauri::command]
pub async fn cloud_sign_out() -> Result<(), String> {
    if let Some(cloud) = cloud_url() {
        if let Some(token) = saved_token(&cloud) {
            let _ = client()?
                .post(format!("{}/v1/sign-out", origin(&cloud)))
                .bearer_auth(token)
                .send()
                .await;
        }
    }
    forget_token();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_addresses_are_https_or_this_computer() {
        assert!(usable_address("https://api.denkocut.com/").is_some());
        assert!(usable_address("http://127.0.0.1:8787").is_some());
        assert!(usable_address("http://localhost:8787").is_some());
        assert!(usable_address("http://api.denkocut.com").is_none());
        assert!(usable_address("http://127.0.0.1.example.com").is_none());
        assert!(usable_address("file:///etc/passwd").is_none());
        assert!(usable_address("not an address").is_none());
    }

    #[test]
    fn api_paths_stay_under_v1() {
        assert!(is_api_path("/v1/projects/My%20video/link"));
        assert!(is_api_path("/v1/projects/v1..final/comments?version=main"));
        assert!(!is_api_path("/v1/../auth/email/start"));
        assert!(!is_api_path("/v1/%2E%2E/auth"));
        assert!(!is_api_path("/v1//x"));
        assert!(!is_api_path("/auth/email/start"));
        assert_eq!(
            api_path(&["v1", "projects", "Launch / v2?", "link"])
                .ok()
                .as_deref(),
            Some("/v1/projects/Launch%20%2F%20v2%3F/link")
        );
    }

    #[test]
    fn counted_says_each_percent_once() {
        let path = std::env::temp_dir().join(format!("denkocut-count-{}", std::process::id()));
        std::fs::write(&path, vec![0u8; 1000]).expect("write the test file");
        let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = said.clone();
        let mut body = Counted {
            file: std::fs::File::open(&path).expect("open the test file"),
            sent: 0,
            total: 1000,
            said: None,
            say: move |p| log.lock().expect("the log").push(p),
        };
        let mut buf = [0u8; 250];
        while body.read(&mut buf).expect("read") > 0 {}
        assert_eq!(*said.lock().expect("the log"), vec![25, 50, 75, 100]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn only_rendered_review_copies_upload() {
        let dir = std::env::temp_dir().join(format!("denkocut-review-{}", std::process::id()));
        let renders = dir.join(".denkocut").join("renders");
        std::fs::create_dir_all(&renders).expect("make the test folder");
        let copy = renders.join("preview-16x9.mp4");
        std::fs::write(&copy, b"x").expect("write the test copy");
        std::fs::write(dir.join("secret.mp4"), b"x").expect("write the other file");
        std::fs::write(renders.join("notes.txt"), b"x").expect("write the text file");
        let text = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
        assert!(review_copy(&text(copy)).is_ok());
        assert!(review_copy(&text(dir.join("secret.mp4"))).is_err());
        assert!(review_copy(&text(renders.join("notes.txt"))).is_err());
        assert!(review_copy(&text(renders.join("..").join("..").join("secret.mp4"))).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_dodo_payment_pages_open() {
        assert!(is_billing_page(
            "https://checkout.dodopayments.com/session/cks_1"
        ));
        assert!(is_billing_page("https://test.checkout.dodopayments.com/x"));
        assert!(is_billing_page("https://dodopayments.com/portal"));
        assert!(!is_billing_page("http://checkout.dodopayments.com/x"));
        assert!(!is_billing_page("https://dodopayments.com.evil.test/x"));
        assert!(!is_billing_page("https://evildodopayments.com/x"));
        assert!(!is_billing_page("https://checkout.dodopayments.com:8443/x"));
        assert!(!is_billing_page("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_billing_page("not a url"));
    }

    #[test]
    fn a_token_only_goes_to_the_cloud_it_came_from() {
        let entry = r#"{"origin":"https://api.denkocut.test","token":"t1"}"#;
        assert_eq!(
            token_for(entry, "https://api.denkocut.test").as_deref(),
            Some("t1")
        );
        assert_eq!(token_for(entry, "https://evil.test"), None);
        assert_eq!(token_for("not json", "https://api.denkocut.test"), None);
    }

    #[test]
    fn the_browser_callback_needs_the_right_state() {
        assert_eq!(
            read_callback("GET /callback?state=s1&code=c1 HTTP/1.1", "s1"),
            Some(Callback::Code("c1".into()))
        );
        assert_eq!(
            read_callback("GET /callback?state=s1&error=cancelled HTTP/1.1", "s1"),
            Some(Callback::Error("cancelled".into()))
        );
        assert_eq!(
            read_callback("GET /callback?state=other&code=c1 HTTP/1.1", "s1"),
            None
        );
        assert_eq!(read_callback("GET /favicon.ico HTTP/1.1", "s1"), None);
        assert_eq!(
            read_callback("POST /callback?state=s1&code=c1 HTTP/1.1", "s1"),
            None
        );
    }
}
