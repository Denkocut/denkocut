// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { activeWord, captionsEndingWithin, charCount, charsPerLine, clampPlace, countNote, cueAt, emphasizedWords, placeKey, settingsFrom, wordTimes } from "./logic";

const cues = [
  { start: 0.12, end: 1.94, text: "Welcome to the DenkoCut demo." },
  { start: 1.94, end: 2.54, text: "Today today" },
  { start: 3.05, end: 4.69, text: "we are going to learn how to edit" },
];

describe("the caption on screen at a time", () => {
  it("is the one whose span holds the time", () => {
    expect(cueAt(cues, 0.5)).toBe(0);
    expect(cueAt(cues, 2.0)).toBe(1);
    expect(cueAt(cues, 4.0)).toBe(2);
  });

  it("starts exactly on its start and ends before its end", () => {
    expect(cueAt(cues, 1.94)).toBe(1);
    expect(cueAt(cues, 0.12)).toBe(0);
    expect(cueAt(cues, 4.69)).toBe(-1);
  });

  it("is none in a gap, before the first or after the last", () => {
    expect(cueAt(cues, 0)).toBe(-1);
    expect(cueAt(cues, 2.8)).toBe(-1);
    expect(cueAt(cues, 99)).toBe(-1);
    expect(cueAt([], 1)).toBe(-1);
  });

  it("stays fast and right across thousands of captions", () => {
    const many = Array.from({ length: 5000 }, (_, i) => ({ start: i * 1.5, end: i * 1.5 + 1.2, text: `line ${i}` }));
    expect(cueAt(many, 3000 * 1.5 + 0.6)).toBe(3000);
    expect(cueAt(many, 3000 * 1.5 + 1.3)).toBe(-1);
    expect(cueAt(many, 4999 * 1.5)).toBe(4999);
  });
});

describe("the spoken word", () => {
  const times = [
    { start: 1, end: 1.4 },
    { start: 1.4, end: 1.9 },
    { start: 2.3, end: 2.8 },
  ];

  it("is the last word that has started", () => {
    expect(activeWord(times, 1.2)).toBe(0);
    expect(activeWord(times, 1.4)).toBe(1);
    expect(activeWord(times, 2.5)).toBe(2);
  });

  it("stays lit through the pause after it", () => {
    expect(activeWord(times, 2.1)).toBe(1);
  });

  it("is the first word from the caption's start, as the export lights it", () => {
    expect(activeWord(times, 0.9)).toBe(0);
  });
});

describe("word times for a caption", () => {
  const words = new Map([
    ["m2.w0", { media: "m2", start: 10.0, end: 10.4 }],
    ["m2.w1", { media: "m2", start: 10.4, end: 10.8 }],
    ["m2.w2", { media: "m2", start: 12.0, end: 12.6 }],
  ]);
  const segments = [
    { media_id: "m1", src_start: 0, src_end: 5, out_start: 0, out_end: 5, speed: 1 },
    { media_id: "m2", src_start: 10, src_end: 11, out_start: 5, out_end: 6, speed: 1 },
    { media_id: "m2", src_start: 12, src_end: 14, out_start: 6, out_end: 7, speed: 2 },
  ];

  it("places each word on the output timeline, across cuts and speed changes", () => {
    const cue = { start: 5, end: 6.3, text: "one two three", words: ["m2.w0", "m2.w1", "m2.w2"] };
    const round = (v: number) => Math.round(v * 1000) / 1000;
    expect(wordTimes(cue, words, segments)?.map((w) => ({ start: round(w.start), end: round(w.end) }))).toEqual([
      { start: 5, end: 5.4 },
      { start: 5.4, end: 5.8 },
      { start: 6, end: 6.3 },
    ]);
  });

  it("spreads the caption's time over its words by length when word timings are missing", () => {
    const cue = { start: 0, end: 1.2, text: "ab abcd" };
    const times = wordTimes(cue, new Map(), segments);
    expect(times).toHaveLength(2);
    expect(times?.[0]?.start).toBe(0);
    expect(times?.[0]?.end).toBeCloseTo(0.4);
    expect(times?.[1]?.start).toBeCloseTo(0.4);
    expect(times?.[1]?.end).toBe(1.2);
  });

  it("gives an edited caption no word times, since its words aren't the spoken ones", () => {
    const cue = { start: 5, end: 6, text: "something else", words: ["m2.w0", "m2.w1"], edited: true };
    expect(wordTimes(cue, words, segments)).toBeNull();
  });
});

describe("character counts", () => {
  const look = { size: 100, case: "spoken" as const };

  it("counts what a person sees, so an emoji is one character", () => {
    expect(charCount("Hi 👋🏽")).toBe(4);
    expect(charCount("café")).toBe(4);
  });

  it("fit a line as the export measures it: 46 at the default size, fewer when bigger or in capitals", () => {
    expect(charsPerLine(look)).toBe(46);
    expect(charsPerLine({ ...look, size: 200 })).toBe(23);
    expect(charsPerLine({ ...look, case: "upper" })).toBe(37);
  });

  it("read as a count of the limit", () => {
    expect(countNote("Short one", { ...look, lines: 1 })).toEqual({ text: "9 of 46", over: false });
    expect(countNote("x".repeat(90), { ...look, lines: 2 })).toEqual({ text: "90 of 92", over: false });
  });

  it("have no limit when lines wrap automatically", () => {
    expect(countNote("x".repeat(120), { ...look, lines: 0 })).toEqual({ text: "120 characters", over: false });
  });

  it("say how far over and what to do", () => {
    expect(countNote("x".repeat(50), { ...look, lines: 1 })).toEqual({ text: "4 characters too many. Shorten it or switch to 2 lines.", over: true });
    expect(countNote("x".repeat(93), { ...look, lines: 2 })).toEqual({ text: "1 character too many. Shorten it.", over: true });
  });

  it("count a line break as a space", () => {
    expect(countNote("one\ntwo", { ...look, lines: 2 }).text).toBe("7 of 92");
  });
});

describe("caption settings", () => {
  const full = {
    enabled: true,
    style: "boxed" as const,
    position: "top" as const,
    lines: 1 as const,
    case: "upper" as const,
    size: 140,
    highlight_word: true,
    highlight_color: "cyan" as const,
    follow_transcript: false,
    horizontal: false,
    place_horizontal: 0,
    place_vertical: 72.5,
    box_color: "#ffd400",
    box_text_color: "#101010",
    emphasis_color: "",
    font: "brand" as const,
    max_words: 5,
  };

  it("come from the timeline when the engine reports them", () => {
    expect(settingsFrom(full, { enabled: false, style: "bold", max_words: 4 })).toEqual(full);
  });

  it("fall back to the project status and the defaults from an older engine", () => {
    expect(settingsFrom(undefined, { enabled: true, style: "clean", max_words: 3 })).toEqual({
      enabled: true,
      style: "shadow",
      position: "under-face",
      lines: 0,
      case: "spoken",
      size: 100,
      highlight_word: false,
      highlight_color: "yellow",
      follow_transcript: true,
      horizontal: true,
      place_horizontal: 0,
      place_vertical: 0,
      box_color: "#000000a6",
      box_text_color: "#ffffff",
      emphasis_color: "",
      font: "default",
      max_words: 3,
    });
  });

  it("read an older engine's style names as the styles they became, and one the app doesn't know as Outline", () => {
    expect(settingsFrom(undefined, { enabled: true, style: "bold", max_words: 4 }).style).toBe("outline");
    expect(settingsFrom(undefined, { enabled: true, style: "minimal", max_words: 4 }).style).toBe("shadow");
    expect(settingsFrom(undefined, { enabled: true, style: "highlight", max_words: 4 }).style).toBe("highlight");
    expect(settingsFrom(undefined, { enabled: true, style: "keywords", max_words: 4 }).style).toBe("keywords");
    expect(settingsFrom(undefined, { enabled: true, style: "neon", max_words: 4 }).style).toBe("outline");
  });
});

describe("a caption's place", () => {
  it("belongs to the shape it was set on", () => {
    expect(placeKey("9x16")).toBe("place_vertical");
    expect(placeKey("16x9")).toBe("place_horizontal");
  });

  it("is kept to a tenth, inside the frame and between 5 and 95", () => {
    expect(clampPlace(72.46, 3)).toBe(72.5);
    expect(clampPlace(1, 2)).toBe(5);
    expect(clampPlace(99, 8)).toBe(92);
    // Taller than the frame allows: the middle.
    expect(clampPlace(20, 60)).toBe(50);
  });
});

describe("emphasis and breaks from the transcript", () => {
  const cues = [
    { id: "c-m1.w0", words: ["m1.w0", "m1.w1", "m1.w2"], emphasis: [1] },
    { id: "c-m1.w3", words: ["m1.w3", "m1.w4"] },
    { id: "c-m1.w5", words: ["m1.w5"], emphasis: [0] },
  ];

  it("know which words are marked", () => {
    expect([...emphasizedWords(cues)]).toEqual(["m1.w1", "m1.w5"]);
  });

  it("find the captions that end inside a selection", () => {
    expect(captionsEndingWithin(cues, new Set(["m1.w2", "m1.w3"]))).toEqual(["c-m1.w0"]);
    expect(captionsEndingWithin(cues, new Set(["m1.w2", "m1.w3", "m1.w4", "m1.w5"]))).toEqual(["c-m1.w0", "c-m1.w3"]);
    expect(captionsEndingWithin(cues, new Set(["m1.w0", "m1.w1"]))).toEqual([]);
  });
});
