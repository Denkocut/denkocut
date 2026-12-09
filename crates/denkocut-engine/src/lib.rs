// SPDX-License-Identifier: AGPL-3.0-only
//! The command-line tool, the MCP server and the desktop app all go through
//! [`commands`], so people and agents always use exactly the same operations.

pub mod activity;
pub mod agents;
pub mod analyze;
pub mod arrange;
pub mod brand;
pub mod captions;
pub mod check;
pub mod colorspace;
pub mod commands;
pub mod conversations;
pub mod critique;
pub mod cut_notes;
pub mod cutout;
pub mod duck;
pub mod edit;
pub mod error;
pub mod faces;
pub mod find;
pub mod grade;
mod grade_ops;
pub mod graphic_notes;
pub mod graphics;
pub mod guide;
pub mod join;
pub mod layout;
pub mod link_tools;
pub mod lut;
mod main_edits;
mod matching;
pub mod mix_report;
pub mod model;
pub mod moments;
pub mod music;
pub mod notes;
mod palette;
pub mod piece;
mod piece_filters;
mod piece_ops;
pub mod posters;
pub mod preferences;
pub mod presets;
pub mod probe;
pub mod project;
pub mod proxy;
pub mod references;
pub mod render;
pub mod room_tone;
pub mod scopes;
pub mod shots;
pub mod skills;
pub mod sound_report;
pub mod speech_cloud;
pub mod speech_models;
pub mod speech_settings;
pub mod sync;
mod timeline_ops;
pub mod tools;
pub mod transcribe;
mod util;
pub mod versions;
mod views;
pub mod voice;
pub mod voice_shape;
pub mod waveform;
pub mod zoom;

pub use error::{Error, Result};

/// Recorded in projects and renders.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
