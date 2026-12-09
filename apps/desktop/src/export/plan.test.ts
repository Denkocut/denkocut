// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { doneText, evenSize, exportArgs, exportPath, fileNames, sizeProblem, sizeText, summary, summaryLines, tilesOf, type Preset } from "./plan";

const youtube: Preset = {
  id: "youtube",
  label: "YouTube",
  spec: "16:9, 1080p, H.264",
  width: 1920,
  height: 1080,
  aspect: "16x9",
  format: "mp4",
  codec: "h264",
  fps: null,
  quality: "high",
  captions: "srt",
  sample_rate: 48000,
  channels: 2,
  default: true,
};
const shorts: Preset = { ...youtube, id: "shorts", label: "Shorts", spec: "9:16, 1080p, H.264", width: 1080, height: 1920, aspect: "9x16", captions: "burn" };
const wav: Preset = { ...youtube, id: "audio-wav", label: "Audio only (WAV)", spec: "WAV", width: 0, height: 0, aspect: "audio", format: "wav", codec: null, captions: "none", default: false };
const presets = [youtube, shorts, wav];

describe("exportArgs", () => {
  it("asks for the ticked presets in the list's order, with nothing changed", () => {
    expect(exportArgs({ project: "/p", presets, ticked: new Set(["shorts", "youtube"]), overrides: {}, name: "founder-update", hardware: false })).toEqual({
      project: "/p",
      preset: ["youtube", "shorts"],
      set: [],
      name: "founder-update",
      hardware: false,
      dry_run: false,
    });
  });

  it("sends only the settings that differ from each preset, and only for ticked presets", () => {
    const args = exportArgs({
      project: "/p",
      presets,
      ticked: new Set(["youtube", "shorts"]),
      overrides: {
        youtube: { quality: "high", width: 3840, height: 2160, fps: 30 },
        shorts: { captions: "both" },
        "audio-wav": { format: "mp3" },
      },
      name: "x",
      hardware: true,
      dryRun: true,
    });
    expect(args.set).toEqual(["youtube.width=3840", "youtube.height=2160", "youtube.fps=30", "shorts.captions=both"]);
    expect(args.hardware).toBe(true);
    expect(args.dry_run).toBe(true);
  });

  it("sends a custom size and the sound's sample rate and channels", () => {
    const custom: Preset = { ...youtube, id: "custom", label: "Custom", aspect: "custom", default: false };
    const args = exportArgs({
      project: "/p",
      presets: [custom],
      ticked: new Set(["custom"]),
      // The height is the preset's own (1080), so it isn't sent.
      overrides: { custom: { width: 1080, height: 1080, sample_rate: 44100, channels: 1 } },
      name: "x",
      hardware: false,
    });
    expect(args.set).toEqual(["custom.width=1080", "custom.sample_rate=44100", "custom.channels=1"]);
  });

  it("puts a frame rate back to the footage's own as fps=source", () => {
    const fixed = { ...youtube, fps: 25 };
    expect(exportArgs({ project: "/p", presets: [fixed], ticked: new Set(["youtube"]), overrides: { youtube: { fps: null } }, name: "x", hardware: false }).set).toEqual([
      "youtube.fps=source",
    ]);
  });

  it("leaves the name to the engine when the field is blank", () => {
    expect(exportArgs({ project: "/p", presets, ticked: new Set(["youtube"]), overrides: {}, name: "   ", hardware: false }).name).toBeUndefined();
  });
});

describe("fileNames", () => {
  it("names each file <name>-<preset>.<format>, the way the engine does", () => {
    expect(fileNames("founder-update", presets, new Set(["youtube", "audio-wav"]), {})).toEqual(["founder-update-youtube.mp4", "founder-update-audio-wav.wav"]);
  });

  it("follows a changed format", () => {
    expect(fileNames("a", presets, new Set(["youtube"]), { youtube: { format: "mov" } })).toEqual(["a-youtube.mov"]);
  });

  it("cleans the name as the engine does: spaces and punctuation become dashes, blank becomes video", () => {
    expect(fileNames("My Clips (v2)", presets, new Set(["youtube"]), {})).toEqual(["My-Clips--v2-youtube.mp4"]);
    expect(fileNames("  ", presets, new Set(["youtube"]), {})).toEqual(["video-youtube.mp4"]);
    expect(fileNames("Café über", presets, new Set(["youtube"]), {})).toEqual(["Café-über-youtube.mp4"]);
  });
});

describe("exportPath", () => {
  it("puts the file in the project's exports folder, with the project path's own separator", () => {
    expect(exportPath("D:\\Videos\\founder-update", "a-youtube.mp4")).toBe("D:\\Videos\\founder-update\\exports\\a-youtube.mp4");
    expect(exportPath("/Users/me/Videos/founder-update", "a-youtube.mp4")).toBe("/Users/me/Videos/founder-update/exports/a-youtube.mp4");
  });

  it("doesn't double a trailing separator", () => {
    expect(exportPath("D:\\Videos\\p\\", "a.mp4")).toBe("D:\\Videos\\p\\exports\\a.mp4");
    expect(exportPath("/p/", "a.mp4")).toBe("/p/exports/a.mp4");
  });
});

describe("summary", () => {
  it("counts the files and gives the estimate", () => {
    expect(summary(2, 426_400_000)).toBe("2 files, about 426 MB. Checks run first.");
    expect(summary(1, 2_400_000)).toBe("1 file, about 2.4 MB. Checks run first.");
    expect(summary(1, 400_000)).toBe("1 file, under 1 MB. Checks run first.");
  });

  it("leaves the size out until it's known", () => {
    expect(summary(2, null)).toBe("2 files. Checks run first.");
  });

  it("asks for a preset when none is ticked", () => {
    expect(summary(0, null)).toBe("Tick at least one preset.");
  });
});

describe("sizeText", () => {
  it("rounds the way people read file sizes", () => {
    expect(sizeText(400_000)).toBe("under 1 MB");
    expect(sizeText(9_960_000)).toBe("10 MB");
    expect(sizeText(1_340_000_000)).toBe("1.3 GB");
  });
});

describe("sizeProblem", () => {
  it("takes whole pixels from 16 to 7680", () => {
    expect(sizeProblem(16)).toBeNull();
    expect(sizeProblem(7680)).toBeNull();
    for (const bad of [15, 7681, 1080.5, Number.NaN]) expect(sizeProblem(bad)).toBe("Enter a whole number from 16 to 7680.");
  });

  it("shows sizes as the engine makes them, rounded down to even", () => {
    expect(evenSize(1081)).toBe(1080);
    expect(evenSize(1080)).toBe(1080);
  });
});

describe("tilesOf", () => {
  it("makes one tile per video preset and one Audio tile for every sound-only preset", () => {
    const mp3: Preset = { ...wav, id: "audio-mp3", format: "mp3", spec: "MP3" };
    const custom: Preset = { ...youtube, id: "custom", label: "Custom", spec: "1920×1080 · H.264", aspect: "custom", default: false };
    const tiles = tilesOf([youtube, mp3, wav, custom]);
    expect(tiles.map((t) => [t.key, t.label, t.sub, t.ids])).toEqual([
      ["youtube", "YouTube", "16:9 · 1080p", ["youtube"]],
      ["audio", "Audio", "MP3 or WAV", ["audio-mp3", "audio-wav"]],
      ["custom", "Custom", "Any size", ["custom"]],
    ]);
  });

  it("shows a preset it doesn't know by its spec", () => {
    expect(tilesOf([{ ...youtube, id: "new-one", spec: "16:9 · 8K" }])[0]!.sub).toBe("16:9 · 8K");
  });
});

describe("summaryLines", () => {
  it("says what the video file will be: the picture, then the captions, with the frame rate and sound only when set", () => {
    expect(summaryLines(youtube, youtube)).toEqual(["1920 × 1080 · H.264", "Captions as an SRT file"]);
    expect(summaryLines(shorts, { ...shorts, fps: 30, sample_rate: 44100, channels: 1 })).toEqual(["1080 × 1920 · H.264 · 30 fps", "Captions burned in · 44.1 kHz · mono"]);
  });

  it("leaves out a custom size that can't be made", () => {
    const custom: Preset = { ...youtube, id: "custom", aspect: "custom" };
    expect(summaryLines(custom, { ...custom, width: 5 })).toEqual(["H.264", "Captions as an SRT file"]);
  });

  it("names a sound file's format and bitrate on one line", () => {
    expect(summaryLines(wav, wav)).toEqual(["WAV · uncompressed"]);
    expect(summaryLines(wav, { ...wav, format: "mp3", audio_bitrate: 192, channels: 1 })).toEqual(["MP3 · 192 kbps · mono"]);
  });
});

describe("doneText", () => {
  const done = (checks: { name: string; passed: boolean; severity: string; detail: string }[]) => ({
    files: [{ preset: "16x9", path: "D:/v/exports/talk-16x9.mp4", passed: true }],
    checks: { passed: checks.every((c) => c.passed || c.severity !== "error"), files: [{ preset: "16x9", passed: true, checks }] },
    warnings: [],
  });

  it("says where the files went when every check passed", () => {
    expect(doneText(done([{ name: "loudness", passed: true, severity: "error", detail: "" }]))).toEqual({ text: "Exported 1 file to exports/", sticky: false });
  });

  it("names a warning worth a listen, and stays until it's read", () => {
    expect(doneText(done([{ name: "true_peak", passed: false, severity: "warning", detail: "Peaks reach -0.4 dBTP." }]))).toEqual({
      text: "Exported 1 file to exports/. Worth a look on 16x9: true peak, peaks reach -0.4 dBTP.",
      sticky: true,
    });
  });

  it("says which checks failed", () => {
    expect(doneText(done([{ name: "frame_rate", passed: false, severity: "error", detail: "29.97 fps, not 30." }])).text).toBe(
      "Exported 1 file to exports/, but a check failed on 16x9: frame rate, 29.97 fps, not 30. The files are kept.",
    );
  });
});
