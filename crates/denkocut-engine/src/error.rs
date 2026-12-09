// SPDX-License-Identifier: AGPL-3.0-only

use serde::Serialize;

/// A stable, machine-readable kind of error, so agents and scripts can act
/// on a failure without reading its message. The set is fixed: new failures
/// pick one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// A bad argument or value: fix the input and try again.
    InvalidInput,
    /// Something named doesn't exist: a project, media, proposal, placed
    /// item, track, word, marker or transition.
    NotFound,
    /// A track is locked against changes. Unlock it first.
    Locked,
    /// The project's current state doesn't allow it: nothing to undo or
    /// redo, it already exists, it isn't transcribed yet, the project is in
    /// a newer format, and so on.
    Conflict,
    /// FFmpeg, ffprobe, whisper or a speech model wasn't found.
    ToolMissing,
    Io,
    /// Anything else, such as an external program failing.
    Failed,
}

impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Code::InvalidInput => "invalid_input",
            Code::NotFound => "not_found",
            Code::Locked => "locked",
            Code::Conflict => "conflict",
            Code::ToolMissing => "tool_missing",
            Code::Io => "io",
            Code::Failed => "failed",
        }
    }
}

impl std::fmt::Display for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{text}")]
    Message { code: Code, text: String },

    #[error("{tool} was not found. {hint}")]
    ToolMissing { tool: String, hint: String },

    #[error("{tool} failed (exit code {code:?}):\n{stderr}")]
    ToolFailed {
        tool: String,
        code: Option<i32>,
        stderr: String,
    },

    #[error(transparent)]
    Io(#[from] std::io::Error),

    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl Error {
    pub fn code(&self) -> Code {
        match self {
            Error::Message { code, .. } => *code,
            Error::ToolMissing { .. } => Code::ToolMissing,
            Error::ToolFailed { .. } => Code::Failed,
            Error::Io(_) => Code::Io,
            Error::Json(_) => Code::Failed,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

fn message(code: Code, text: impl Into<String>) -> Error {
    Error::Message {
        code,
        text: text.into(),
    }
}

pub fn invalid(text: impl Into<String>) -> Error {
    message(Code::InvalidInput, text)
}

pub fn not_found(text: impl Into<String>) -> Error {
    message(Code::NotFound, text)
}

pub fn locked(text: impl Into<String>) -> Error {
    message(Code::Locked, text)
}

pub fn conflict(text: impl Into<String>) -> Error {
    message(Code::Conflict, text)
}

pub fn tool_missing(text: impl Into<String>) -> Error {
    message(Code::ToolMissing, text)
}

pub fn failed(text: impl Into<String>) -> Error {
    message(Code::Failed, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_program_and_a_file_error_carry_their_codes() {
        let missing = crate::tools::Tools::default().ffmpeg().unwrap_err();
        assert_eq!(missing.code(), Code::ToolMissing);
        let io = Error::from(std::io::Error::other("disk full"));
        assert_eq!(io.code(), Code::Io);
        assert_eq!(
            serde_json::to_value(Code::InvalidInput).unwrap(),
            "invalid_input"
        );
        assert_eq!(
            not_found("no proposal with id 'p9'").to_string(),
            "no proposal with id 'p9'"
        );
    }
}
