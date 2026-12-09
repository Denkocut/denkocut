// SPDX-License-Identifier: AGPL-3.0-only
//! A change to an internet address in the code that ships, or to the web
//! view's content security policy, fails this test until
//! `tests/fixtures/outbound.txt` is changed too, so it is always visible in
//! review.
// Test helpers may unwrap and panic: a failing test is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn recorded() -> (String, Vec<String>) {
    let text =
        fs::read_to_string(repo().join("crates/denkocut-cli/tests/fixtures/outbound.txt")).unwrap();
    let mut csp = String::new();
    let mut hosts = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.strip_prefix("csp ") {
            Some(policy) => csp = policy.to_string(),
            None => hosts.push(line.split_whitespace().next().unwrap().to_string()),
        }
    }
    (csp, hosts)
}

fn files(dir: &Path, extensions: &[&str], out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, extensions, out);
        } else if path
            .extension()
            .is_some_and(|e| extensions.iter().any(|x| e == *x))
        {
            out.push(path);
        }
    }
}

fn shipped_sources() -> Vec<PathBuf> {
    let root = repo();
    let mut all = Vec::new();
    for entry in fs::read_dir(root.join("crates")).unwrap() {
        files(&entry.unwrap().path().join("src"), &["rs"], &mut all);
    }
    files(&root.join("apps/desktop/src-tauri/src"), &["rs"], &mut all);
    files(&root.join("apps/desktop/src"), &["ts", "tsx"], &mut all);
    all.retain(|p| {
        let p = p.to_string_lossy().replace('\\', "/");
        !p.contains(".test.") && !p.contains("/src/dev/")
    });
    all
}

fn stays_here(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    !host.contains('.')
        || matches!(host, "127.0.0.1" | "localhost")
        || host.ends_with(".localhost")
        || host.ends_with(".test")
        || host.ends_with(".invalid")
        || host.ends_with(".example")
        || ["example.com", "example.net", "example.org"]
            .iter()
            .any(|e| host == *e || host.ends_with(&format!(".{e}")))
}

fn hosts_in(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    for scheme in ["http://", "https://"] {
        for (at, _) in line.match_indices(scheme) {
            let rest = &line[at + scheme.len()..];
            if rest.starts_with('[') {
                continue; // an IPv6 address: only [::1] is used, which stays here
            }
            let host: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
                .collect();
            found.push(host.to_ascii_lowercase());
        }
    }
    found
}

#[test]
fn the_code_reaches_only_the_recorded_addresses() {
    let root = repo();
    let mut in_code: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in shipped_sources() {
        let mut text = fs::read_to_string(&path).unwrap();
        // A Rust file's unit tests come last, after `#[cfg(test)]`.
        if path.extension().is_some_and(|e| e == "rs") {
            if let Some(tests) = text.find("#[cfg(test)]") {
                text.truncate(tests);
            }
        }
        let name = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .display()
            .to_string();
        for (n, line) in text.lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") || code.starts_with("/*") || code.starts_with('*') {
                continue;
            }
            for host in hosts_in(line) {
                if !stays_here(&host) {
                    in_code
                        .entry(host)
                        .or_default()
                        .push(format!("{name}:{}", n + 1));
                }
            }
        }
    }
    let (_, listed) = recorded();
    let mut problems = Vec::new();
    for (host, places) in &in_code {
        if !listed.contains(host) {
            problems.push(format!("not in the list: {host} ({})", places.join(", ")));
        }
    }
    for host in &listed {
        if !in_code.contains_key(host) {
            problems.push(format!("no longer in the code: {host}"));
        }
    }
    assert!(
        problems.is_empty(),
        "Where DenkoCut reaches outside this computer changed:\n  {}\nIf that is meant, change crates/denkocut-cli/tests/fixtures/outbound.txt, saying what goes there; it's a security change, so review it as one.",
        problems.join("\n  ")
    );
}

#[test]
fn the_web_view_keeps_its_recorded_content_security_policy() {
    let conf: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo().join("apps/desktop/src-tauri/tauri.conf.json")).unwrap(),
    )
    .unwrap();
    let csp = conf["app"]["security"]["csp"].as_str().unwrap_or("");
    let (recorded, _) = recorded();
    assert_eq!(
        csp, recorded,
        "The web view's content security policy changed. It keeps the web view's own code from reaching outside the app (keys and footage leave only through Rust). If the change is meant, record it in crates/denkocut-cli/tests/fixtures/outbound.txt; it's a security change, so review it as one."
    );
}

#[test]
fn addresses_are_read_from_code_and_example_names_stay_here() {
    let mut found =
        hosts_in(r#"const A = "https://api.anthropic.com/v1"; // http://x.example.com"#);
    found.sort();
    assert_eq!(found, vec!["api.anthropic.com", "x.example.com"]);
    assert!(stays_here("ai.example.com.") && stays_here("api.denkocut.test"));
    assert!(stays_here("cloud") && stays_here("127.0.0.1") && stays_here("localhost"));
    assert!(!stays_here("evil.example.co") && !stays_here("openrouter.ai"));
}
