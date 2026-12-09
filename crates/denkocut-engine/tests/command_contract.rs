// SPDX-License-Identifier: AGPL-3.0-only
//! Every command's name, description and input schema is a contract agents
//! rely on, so this test fails when any of them changes: a change to the
//! contract is always on purpose and visible in review.
//!
//! When a change is meant, write the new copy and review its diff:
//! `DENKOCUT_UPDATE_CONTRACT=1 cargo test -p denkocut-engine --test command_contract`
// Test helpers may unwrap and panic: a failing test is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use denkocut_engine::commands;
use serde_json::Value;

#[test]
fn command_schemas_match_the_recorded_contract() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/commands.json");
    let current = serde_json::to_value(commands::list()).unwrap();
    if std::env::var_os("DENKOCUT_UPDATE_CONTRACT").is_some() {
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&current).unwrap() + "\n",
        )
        .unwrap();
        return;
    }
    let recorded: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    if current == recorded {
        return;
    }
    let by_name = |list: &Value| -> Vec<(String, Value)> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|c| (c["name"].as_str().unwrap().to_string(), c.clone()))
            .collect()
    };
    let (now, before) = (by_name(&current), by_name(&recorded));
    let mut changed = Vec::new();
    for (name, c) in &now {
        match before.iter().find(|(n, _)| n == name) {
            None => changed.push(format!("added: {name}")),
            Some((_, old)) if old != c => changed.push(format!("changed: {name}")),
            Some(_) => {}
        }
    }
    for (name, _) in &before {
        if !now.iter().any(|(n, _)| n == name) {
            changed.push(format!("removed: {name}"));
        }
    }
    if changed.is_empty() {
        changed.push("the order of the commands".into());
    }
    panic!(
        "The command contract changed ({}).\nIf that is meant, update the agent guide's command table and record it with\n  DENKOCUT_UPDATE_CONTRACT=1 cargo test -p denkocut-engine --test command_contract\nthen review the diff of tests/fixtures/commands.json.",
        changed.join(", ")
    );
}
