// SPDX-License-Identifier: AGPL-3.0-only
//! The page is remote, so Tauri gives it no IPC: no capability lists the
//! `support` window or a remote URL. It can't reach the engine, the keychain or
//! the person's files, and nothing goes to Crisp until they open the chat.

use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder};

const LABEL: &str = "support";

const CHAT_PAGE: &str =
    "https://go.crisp.chat/chat/embed/?website_id=bc3e4bde-ca65-42a0-8691-056c62be7d2f";

const EMAIL: &str = "mailto:contact@denkocut.com";

/// Loads and closes in other windows (the support chat) must leave the
/// editor's agent runs alone.
pub fn is_editor(label: &str) -> bool {
    label == "main"
}

/// Async because building a window from a sync command deadlocks on Windows.
#[tauri::command]
pub async fn open_support_chat(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.unminimize();
        return window.set_focus().map_err(|e| e.to_string());
    }
    let page = Url::parse(CHAT_PAGE).map_err(|e| e.to_string())?;
    WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::External(page))
        .title("DenkoCut support")
        .inner_size(420.0, 640.0)
        .min_inner_size(360.0, 480.0)
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_support_email() -> Result<(), String> {
    crate::cloud::open_in_browser(EMAIL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chat_page_is_crisps_over_https() {
        let page = Url::parse(CHAT_PAGE).unwrap();
        assert_eq!(page.scheme(), "https");
        assert_eq!(page.host_str(), Some("go.crisp.chat"));
    }

    #[test]
    fn only_the_main_window_is_the_editor() {
        assert!(is_editor("main"));
        assert!(!is_editor(LABEL));
    }
}
