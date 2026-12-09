// SPDX-License-Identifier: AGPL-3.0-only
//! With no engine chosen, the best one installed on this computer is used;
//! a cloud service is only ever used when chosen.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{conflict, Result};
use crate::tools::Tools;
use crate::transcribe::SpeechEngine;
use crate::util::write_json;

pub const FILE: &str = "transcription.json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SpeechSettings {
    /// The engine the person chose; `None` uses the best one installed.
    #[serde(default)]
    pub engine: Option<SpeechEngine>,
    #[serde(default)]
    pub terms: Vec<String>,
}

impl SpeechSettings {
    pub fn engine(&self, tools: &Tools) -> SpeechEngine {
        self.engine.unwrap_or_else(|| default_engine(tools))
    }
}

/// The engine used when none is chosen: Whisper (large-v3 turbo, which did
/// best on our tests), else a Parakeet that's downloaded (Whisper when
/// none is, so the error says what to download).
pub fn default_engine(tools: &Tools) -> SpeechEngine {
    [
        SpeechEngine::Whisper,
        SpeechEngine::ParakeetV2,
        SpeechEngine::ParakeetV3,
    ]
    .into_iter()
    .find(|e| e.ready(tools).is_ok())
    .unwrap_or(SpeechEngine::Whisper)
}

pub fn load_from(dir: &Path) -> Result<SpeechSettings> {
    let path = dir.join(FILE);
    if !path.is_file() {
        return Ok(SpeechSettings::default());
    }
    serde_json::from_slice(&fs::read(&path)?).map_err(|e| {
        conflict(format!(
            "{} isn't transcription settings DenkoCut can read ({e}). Delete it to start again.",
            path.display()
        ))
    })
}

pub fn save_to(dir: &Path, settings: &SpeechSettings) -> Result<()> {
    fs::create_dir_all(dir)?;
    write_json(&dir.join(FILE), settings)
}

/// Split a comma-separated list of terms, dropping empty ones and repeats.
pub fn parse_terms(text: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for t in text.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        if !terms.iter().any(|have| have.eq_ignore_ascii_case(t)) {
            terms.push(t.to_string());
        }
    }
    terms
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("denkocut-speech-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn nothing_saved_reads_as_defaults() {
        assert_eq!(load_from(&dir("none")).unwrap(), SpeechSettings::default());
    }

    #[test]
    fn settings_round_trip() {
        let d = dir("trip");
        let settings = SpeechSettings {
            engine: Some(SpeechEngine::Deepgram),
            terms: vec!["DenkoCut".into()],
        };
        save_to(&d, &settings).unwrap();
        assert_eq!(load_from(&d).unwrap(), settings);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn terms_are_split_and_repeats_dropped() {
        assert_eq!(
            parse_terms(" DenkoCut, Tauri,,denkocut , FFmpeg "),
            vec!["DenkoCut", "Tauri", "FFmpeg"]
        );
        assert!(parse_terms("").is_empty());
    }
}
