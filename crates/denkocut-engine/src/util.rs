// SPDX-License-Identifier: AGPL-3.0-only

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::{tool_missing, Error, Result};

/// Build a command for an external program without opening a console
/// window on Windows (important when called from the desktop app).
pub(crate) fn command(program: &Path) -> Command {
    command_with(program, false)
}

/// Like `command`; with `low_priority`, the program runs below normal
/// priority, for work nobody is waiting on, so it never slows what the
/// person is doing: Windows' below-normal class, elsewhere `nice -n 10`
/// (at normal priority if there's no `nice`).
pub(crate) fn command_with(program: &Path, low_priority: bool) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        let mut cmd = Command::new(program);
        let class = if low_priority {
            BELOW_NORMAL_PRIORITY_CLASS
        } else {
            0
        };
        cmd.creation_flags(CREATE_NO_WINDOW | class);
        cmd
    }
    #[cfg(not(windows))]
    {
        let nice = Path::new("/usr/bin/nice");
        if low_priority && nice.is_file() {
            let mut cmd = Command::new(nice);
            cmd.args(["-n", "10"]).arg(program);
            cmd
        } else {
            Command::new(program)
        }
    }
}

/// Run a command to completion, returning its output, or a `ToolFailed`
/// error with the tail of stderr when it exits unsuccessfully.
pub(crate) fn run(cmd: &mut Command, tool: &str) -> Result<Output> {
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tool_missing(format!("could not start {tool}: {e}")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(Error::ToolFailed {
            tool: tool.to_string(),
            code: out.status.code(),
            stderr: last_lines(&stderr, 15),
        });
    }
    Ok(out)
}

/// FFmpeg options that send its progress to stdout as `key=value` lines
/// (for `run_ffmpeg_progress`) instead of the stats line. Global options:
/// put them before the first input.
pub(crate) const FFMPEG_PROGRESS: [&str; 3] = ["-progress", "pipe:1", "-nostats"];

/// Run FFmpeg like `run`, saying how far it has got through `seconds` of
/// output as "{label}: 42%" lines, at most one every half second. The
/// command needs `FFMPEG_PROGRESS` and must not write its output to stdout.
pub(crate) fn run_ffmpeg_progress(
    cmd: &mut Command,
    tool: &str,
    seconds: f64,
    label: &str,
    say: &dyn Fn(&str),
) -> Result<Output> {
    use std::io::{BufRead, BufReader, Read};
    use std::time::{Duration, Instant};

    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tool_missing(format!("could not start {tool}: {e}")))?;
    // Read stderr beside stdout, so neither pipe fills up and stalls FFmpeg.
    let stderr = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    });
    if let Some(stdout) = child.stdout.take() {
        let mut said: Option<(u32, Instant)> = None;
        for line in BufReader::new(stdout)
            .lines()
            .map_while(std::io::Result::ok)
        {
            let Some(us) = line
                .strip_prefix("out_time_us=")
                .and_then(|v| v.trim().parse::<f64>().ok())
            else {
                continue;
            };
            let Some(percent) = percent_done(us / 1e6, seconds) else {
                continue;
            };
            let due = match said {
                None => true,
                Some((last, at)) => percent > last && at.elapsed() >= Duration::from_millis(500),
            };
            if due {
                say(&format!("{label}: {percent}%"));
                said = Some((percent, Instant::now()));
            }
        }
    }
    let status = child.wait()?;
    let stderr = stderr.and_then(|t| t.join().ok()).unwrap_or_default();
    if !status.success() {
        return Err(Error::ToolFailed {
            tool: tool.to_string(),
            code: status.code(),
            stderr: last_lines(&String::from_utf8_lossy(&stderr), 15),
        });
    }
    Ok(Output {
        status,
        stdout: Vec::new(),
        stderr,
    })
}

fn percent_done(done: f64, total: f64) -> Option<u32> {
    if total.is_nan() || total <= 0.0 || !done.is_finite() {
        return None;
    }
    Some((done / total * 100.0).floor().clamp(0.0, 100.0) as u32)
}

pub(crate) fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// Round to milliseconds, so stored times stay readable and stable.
pub(crate) fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// Current time as an RFC 3339 string (used only in history entries).
pub(crate) fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Format seconds as m:ss.cc for human-readable output.
pub(crate) fn clock(t: f64) -> String {
    let t = t.max(0.0);
    let total_cs = (t * 100.0).round() as u64;
    let minutes = total_cs / 6000;
    let seconds = (total_cs / 100) % 60;
    let cs = total_cs % 100;
    format!("{minutes}:{seconds:02}.{cs:02}")
}

/// A temporary name beside `path` that no other process or thread uses:
/// `.<name>.<pid>-<n>.<ext>`.
pub(crate) fn temp_beside(path: &Path, ext: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    path.with_file_name(format!(
        ".{name}.{}-{}.{ext}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

/// `len` lowercase letters and digits, random enough to keep computers and
/// copies of a project apart (not a secret): the standard library's
/// per-process hash keys, mixed with the time, the process and a count.
pub(crate) fn random_id(len: usize) -> String {
    use std::hash::{BuildHasher, Hasher};
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut out = String::new();
    let mut round = 0u32;
    while out.len() < len {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(time);
        hasher.write_u32(std::process::id());
        hasher.write_u32(round);
        let mut n = hasher.finish();
        // Twelve characters use 62 of the hash's 64 bits.
        for _ in 0..12.min(len - out.len()) {
            out.push(char::from(
                b"abcdefghijklmnopqrstuvwxyz0123456789"[(n % 36) as usize],
            ));
            n /= 36;
        }
        round += 1;
    }
    out
}

pub(crate) fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<()> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    write_atomic(path, text.as_bytes())
}

/// Write a file so readers see either the old or the new contents, never a
/// half-written one: write a temporary file beside it, then rename it over.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = temp_beside(path, "tmp");
    std::fs::write(&temp, bytes)?;
    if let Err(e) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_formats_minutes_and_centiseconds() {
        assert_eq!(clock(0.0), "0:00.00");
        assert_eq!(clock(65.437), "1:05.44");
    }

    #[test]
    fn last_lines_keeps_tail() {
        assert_eq!(last_lines("a\nb\nc", 2), "b\nc");
        assert_eq!(last_lines("a", 5), "a");
    }

    #[test]
    fn percent_done_is_whole_and_stays_in_range() {
        assert_eq!(percent_done(4.99, 10.0), Some(49));
        assert_eq!(percent_done(12.0, 10.0), Some(100));
        assert_eq!(percent_done(-0.5, 10.0), Some(0));
        assert_eq!(percent_done(1.0, 0.0), None);
        assert_eq!(percent_done(f64::NAN, 10.0), None);
    }
}
