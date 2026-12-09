// SPDX-License-Identifier: AGPL-3.0-only

use std::io::Read;
use std::process::Stdio;

use serde::{Deserialize, Serialize};

use crate::error::{tool_missing, Error, Result};
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, last_lines};

pub const LEVELS_PER_SECOND: u32 = 25;

/// FFmpeg decodes to this many mono samples per second before measuring.
const SAMPLE_RATE: u32 = 8000;

/// Peak levels of one clip's audio: `rate` values per second, each 0-100.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Peaks {
    pub rate: u32,
    pub levels: Vec<u8>,
}

impl Peaks {
    /// The levels covering `start..end` seconds of the source.
    pub fn slice(&self, start: f64, end: f64) -> Vec<u8> {
        let rate = self.rate as f64;
        let from = ((start.max(0.0) * rate).floor() as usize).min(self.levels.len());
        let to = ((end.max(0.0) * rate).ceil() as usize).clamp(from, self.levels.len());
        self.levels[from..to].to_vec()
    }
}

/// Turns a stream of 16-bit little-endian mono samples into peak levels.
struct PeakAccumulator {
    per_level: usize,
    count: usize,
    max: u16,
    carry: Option<u8>,
    levels: Vec<u8>,
}

impl PeakAccumulator {
    fn new(per_level: usize) -> Self {
        Self {
            per_level: per_level.max(1),
            count: 0,
            max: 0,
            carry: None,
            levels: Vec::new(),
        }
    }

    fn feed(&mut self, bytes: &[u8]) {
        let mut rest = bytes;
        if let Some(low) = self.carry.take() {
            match rest.split_first() {
                Some((&high, tail)) => {
                    self.sample(i16::from_le_bytes([low, high]));
                    rest = tail;
                }
                None => {
                    self.carry = Some(low);
                    return;
                }
            }
        }
        let (pairs, remainder) = rest.as_chunks::<2>();
        for pair in pairs {
            self.sample(i16::from_le_bytes(*pair));
        }
        if let [last] = remainder {
            self.carry = Some(*last);
        }
    }

    fn sample(&mut self, value: i16) {
        self.max = self.max.max(value.unsigned_abs());
        self.count += 1;
        if self.count == self.per_level {
            self.flush();
        }
    }

    fn flush(&mut self) {
        let level = (self.max as f64 / 32768.0 * 100.0).round().min(100.0) as u8;
        self.levels.push(level);
        self.count = 0;
        self.max = 0;
    }

    fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.flush();
        }
        self.levels
    }
}

pub fn read_peaks(tools: &Tools, project: &Project, media_id: &str) -> Result<Peaks> {
    let ffmpeg = tools.ffmpeg()?;
    let item = project.media(media_id)?;
    let mut child = command(ffmpeg)
        .args(["-hide_banner", "-v", "error", "-nostdin", "-i"])
        .arg(project.media_path(item))
        .args(["-map", "0:a:0", "-ac", "1", "-ar"])
        .arg(SAMPLE_RATE.to_string())
        .args(["-f", "s16le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tool_missing(format!("could not start ffmpeg: {e}")))?;
    let mut acc = PeakAccumulator::new((SAMPLE_RATE / LEVELS_PER_SECOND) as usize);
    if let Some(mut stdout) = child.stdout.take() {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = stdout.read(&mut buf)?;
            if n == 0 {
                break;
            }
            acc.feed(&buf[..n]);
        }
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(Error::ToolFailed {
            tool: "ffmpeg (audio levels)".into(),
            code: out.status.code(),
            stderr: last_lines(&String::from_utf8_lossy(&out.stderr), 15),
        });
    }
    Ok(Peaks {
        rate: LEVELS_PER_SECOND,
        levels: acc.finish(),
    })
}

pub fn ensure_peaks(
    tools: &Tools,
    project: &Project,
    media_id: &str,
    progress: &dyn Fn(&str),
) -> Result<Peaks> {
    if let Some(peaks) = project.peaks(media_id)? {
        return Ok(peaks);
    }
    let item = project.media(media_id)?;
    progress(&format!("Reading audio levels of {} ...", item.path));
    let peaks = read_peaks(tools, project, media_id)?;
    project.save_peaks(media_id, &peaks)?;
    Ok(peaks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    #[test]
    fn levels_are_peaks_per_block() {
        let mut acc = PeakAccumulator::new(2);
        acc.feed(&bytes(&[0, 16384, -32768, 100, 50]));
        assert_eq!(acc.finish(), vec![50, 100, 0]);
    }

    #[test]
    fn samples_split_across_reads_are_joined() {
        let data = bytes(&[1000, -16384, 300]);
        let mut acc = PeakAccumulator::new(3);
        acc.feed(&data[..3]);
        acc.feed(&data[3..]);
        assert_eq!(acc.finish(), vec![50]);
    }

    #[test]
    fn slices_cover_the_requested_seconds() {
        let peaks = Peaks {
            rate: 10,
            levels: (0..30).collect(),
        };
        assert_eq!(peaks.slice(1.0, 1.25), vec![10, 11, 12]);
        assert_eq!(peaks.slice(2.9, 9.0), vec![29]);
        assert!(peaks.slice(5.0, 6.0).is_empty());
    }
}
