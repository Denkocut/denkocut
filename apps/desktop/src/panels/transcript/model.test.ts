// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import type { MediaWords, Proposal, Status } from "../../engine";
import { piece, placed, timeline } from "../../timeline/testTimeline";
import { buildDoc, describeSelection, moveParagraph, moveSelection, wordAt, type DocChip, type DocWord, type TranscriptDoc } from "./model";

type W = [text: string, start: number, end: number, kept?: boolean];

function words(media: string, list: W[]): MediaWords {
  return { id: media, language: "en", words: list.map(([text, start, end, kept = true], i) => ({ id: `${media}.w${i}`, text, start, end, kept })) };
}

function status(clips: string[], applied: string[] = [], leftOut: string[] = []): Status {
  return {
    project: "/p",
    name: "p",
    clips: clips.map((id) => ({
      id,
      file: `${id}.mp4`,
      path: `/p/${id}.mp4`,
      outside_folder: false,
      kind: "video",
      duration: 60,
      in_edit: !leftOut.includes(id),
      transcribed: true,
      warnings: [],
    })),
    edit: { planned_duration: 0, segments: 0, applied_proposals: applied, captions: { enabled: false, style: "clean", max_words: 4 }, clip_order: clips, undo: null, redo: null },
    pending_proposals: 0,
    stills_allowed: false,
  };
}

function cut(id: string, media: string, start: number, end: number, label: string, state: Proposal["status"] = "applied"): Proposal {
  return {
    id,
    status: state,
    author: { kind: "agent", name: "claude" },
    reason: "",
    summary: "",
    seconds_removed: end - start,
    proposed_at: "2026-11-28T00:00:00Z",
    operation: { type: "remove_ranges", ranges: [{ media_id: media, start, end }], label },
  };
}

function restore(id: string, media: string, start: number, end: number): Proposal {
  return { ...cut(id, media, start, end, "", "proposed"), operation: { type: "restore_ranges", ranges: [{ media_id: media, start, end }] } };
}

/** What each paragraph reads like: words as they are, chips as [label], marks as ~cut~ and _keep_. */
function read(doc: TranscriptDoc): string[] {
  return doc.clips.flatMap((c) =>
    c.paragraphs.map((p) =>
      p.tokens
        .map((t) => (t.kind === "chip" ? `[${t.label}${t.waiting ? "?" : ""}]` : t.mark === "cut" ? `~${t.text}~` : t.mark === "keep" ? `_${t.text}_` : t.text))
        .join(" "),
    ),
  );
}

const sentence: W[] = [
  ["So", 0, 0.3],
  ["um,", 0.3, 0.6, false],
  ["here", 0.6, 0.9],
  ["is", 0.9, 1.1],
  ["the", 1.1, 1.3],
  ["plan.", 1.3, 1.8],
];

describe("buildDoc", () => {
  it("starts a new paragraph after a long silence", () => {
    const m = words("m1", [
      ["One.", 0, 0.5],
      ["Two.", 3, 3.5],
    ]);
    const doc = buildDoc(status(["m1"]), [m], [], null);
    expect(read(doc)).toEqual(["One.", "Two."]);
  });

  it("folds an applied filler cut into a chip that says the filler", () => {
    const doc = buildDoc(status(["m1"], ["p1"]), [words("m1", sentence)], [cut("p1", "m1", 0.3, 0.6, "filler")], null);
    expect(read(doc)).toEqual(["So [um] here is the plan."]);
  });

  it("names a cut of several words by how many words it took", () => {
    const list: W[] = sentence.map(([t, s, e]) => [t, s, e, !(t === "here" || t === "is")]);
    const doc = buildDoc(status(["m1"], ["p1"]), [words("m1", list)], [cut("p1", "m1", 0.6, 1.1, "manual")], null);
    expect(read(doc)).toEqual(["So um, [2 words] the plan."]);
  });

  it("calls words cut by no change trimmed, which Bring back can't restore", () => {
    const doc = buildDoc(status(["m1"]), [words("m1", sentence)], [], null);
    const chip = doc.clips[0]?.paragraphs[0]?.tokens[1] as DocChip;
    expect(chip).toMatchObject({ kind: "chip", label: "trimmed", restorable: false, change: null });
  });

  it("strikes the words a waiting change would cut, with that change's id", () => {
    const doc = buildDoc(status(["m1"], ["p1"]), [words("m1", sentence)], [cut("p1", "m1", 0.3, 0.6, "filler"), cut("p2", "m1", 1.1, 1.8, "manual", "proposed")], null);
    expect(read(doc)).toEqual(["So [um] here is ~the~ ~plan.~"]);
    expect((doc.clips[0]?.paragraphs[0]?.tokens[4] as DocWord).change).toBe("p2");
  });

  it("shows cut words a waiting change would bring back as kept words, not a chip", () => {
    const doc = buildDoc(status(["m1"], ["p1"]), [words("m1", sentence)], [cut("p1", "m1", 0.3, 0.6, "filler"), restore("p3", "m1", 0.3, 0.6)], null);
    expect(read(doc)).toEqual(["So _um,_ here is the plan."]);
  });

  it("underlines the words a waiting B-roll clip sits over", () => {
    const tl = timeline({ segments: [piece("m1", 0, 2, 0)], items: [placed("b1", "v2", 0.6, 1.1, { status: "proposed" })] });
    const doc = buildDoc(status(["m1"], ["p1"]), [words("m1", sentence)], [cut("p1", "m1", 0.3, 0.6, "filler")], tl);
    expect(read(doc)).toEqual(["So [um] _here_ _is_ the plan."]);
  });

  it("shows a cut pause as a chip after the word before it, and a waiting one in amber", () => {
    const m = words("m1", [
      ["Hello", 0, 0.5],
      ["there", 1.5, 2],
      ["friend.", 3, 3.5],
    ]);
    // 0.6–1.4 is cut (not in any piece); 2.1–2.9 still plays.
    const tl = timeline({ segments: [piece("m1", 0, 0.6, 0), piece("m1", 1.4, 3.5, 0.6)] });
    const proposals = [cut("p1", "m1", 0.6, 1.4, "pause"), cut("p2", "m1", 2.1, 2.9, "pause", "proposed")];
    const doc = buildDoc(status(["m1"], ["p1"]), [m], proposals, tl);
    expect(read(doc)).toEqual(["Hello [pause] there [pause?] friend."]);
  });

  it("places kept words in output time, after cuts and at the clip's speed", () => {
    const m = words("m1", [
      ["a", 0, 1],
      ["b", 1, 2, false],
      ["c", 2, 3],
    ]);
    const tl = timeline({ segments: [piece("m1", 0, 1, 0), piece("m1", 2, 3, 1, 2)] });
    const doc = buildDoc(status(["m1"], ["p1"]), [m], [cut("p1", "m1", 1, 2, "manual")], tl);
    const c = doc.clips[0]?.words[2];
    expect(c?.out).toBeCloseTo(1);
    expect(c?.outEnd).toBeCloseTo(1.5);
    expect(doc.clips[0]?.paragraphs[0]?.at).toBe(0);
  });

  it("keeps a left-out clip's words readable instead of folding them", () => {
    const doc = buildDoc(status(["m1"], [], ["m1"]), [words("m1", sentence.map(([t, s, e]) => [t, s, e, false]))], [], null);
    expect(read(doc)).toEqual(["So um, here is the plan."]);
    expect(doc.clips[0]?.inEdit).toBe(false);
  });

  it("lists clips in edit order and skips clips without speech", () => {
    const doc = buildDoc(status(["m2", "m1", "m3"]), [words("m1", [["one", 0, 1]]), words("m2", [["two", 0, 1]]), words("m3", [])], [], null);
    expect(doc.clips.map((c) => c.media)).toEqual(["m2", "m1"]);
  });

  it("links a word spelled another way to the change that did it", () => {
    const spelled: Proposal = { ...cut("p7", "m1", 0, 0, ""), operation: { type: "set_word_text", media_id: "m1", start: 1.01 } };
    const doc = buildDoc(status(["m1"], ["p7"]), [words("m1", [["the", 0, 0.5], ["Claude", 1, 1.4]])], [spelled], null);
    expect(doc.clips[0]?.words.map((w) => [w.text, w.mark, w.change])).toEqual([
      ["the", null, null],
      ["Claude", null, "p7"],
    ]);
  });

  it("re-renders a paragraph whose word was spelled another way", () => {
    const sig = (text: string) => buildDoc(status(["m1"]), [words("m1", [["the", 0, 0.5], [text, 1, 1.4]])], [], null).clips[0]?.paragraphs[0]?.sig;
    expect(sig("Claude")).not.toBe(sig("cloud"));
  });

  it("lists footage spliced into the main video where it plays", () => {
    // m2 comes first in the project, but was put in after m1.
    const tl = timeline({ segments: [piece("m1", 0, 10, 0), piece("m2", 0, 5, 10)] });
    const doc = buildDoc(status(["m2", "m1", "m3"]), [words("m1", [["one", 0, 1]]), words("m2", [["two", 0, 1]]), words("m3", [["three", 0, 1]])], [], tl);
    expect(doc.clips.map((c) => c.media)).toEqual(["m1", "m2", "m3"]);
  });

  it("stays quick for a two-hour transcript", () => {
    const list: W[] = Array.from({ length: 20000 }, (_, i) => [i % 12 === 11 ? "end." : "word", i * 0.36, i * 0.36 + 0.3, i % 9 !== 0]);
    const ranges = Array.from({ length: 2000 }, (_, i) => ({ media_id: "m1", start: i * 3.24 - 0.01, end: i * 3.24 + 0.31 }));
    const p: Proposal = { ...cut("p1", "m1", 0, 1, "filler"), operation: { type: "remove_ranges", ranges, label: "filler" } };
    const wait: Proposal = { ...cut("p2", "m1", 0, 1, "pause", "proposed"), operation: { type: "remove_ranges", ranges: ranges.map((r) => ({ ...r, start: r.start + 1, end: r.end + 1 })), label: "pause" } };
    const tl = timeline({ segments: Array.from({ length: 2000 }, (_, i) => piece("m1", i * 3.24 + 0.32, (i + 1) * 3.24 - 0.02, i * 2.9)) });
    // The fastest of three runs: a busy machine slows a single run, slow code slows all three.
    const runs = Array.from({ length: 3 }, () => {
      const t0 = performance.now();
      const doc = buildDoc(status(["m1"], ["p1"]), [words("m1", list)], [p, wait], tl);
      return { ms: performance.now() - t0, doc };
    });
    expect(Math.min(...runs.map((r) => r.ms))).toBeLessThan(1000);
    expect(runs[0]!.doc.wordCount).toBe(20000);
  });
});

describe("wordAt", () => {
  const tl = timeline({ segments: [piece("m1", 0, 10, 0)] });
  const m = words("m1", [
    ["a", 0, 0.5],
    ["b", 0.5, 1],
    ["c", 5, 5.5],
  ]);
  const doc = buildDoc(status(["m1"]), [m], [], tl);

  it("finds the word playing at a time", () => {
    expect(wordAt(doc, 0.7)).toBe("m1.w1");
  });

  it("finds nothing in a long silence", () => {
    expect(wordAt(doc, 3)).toBeNull();
  });
});

describe("selection", () => {
  // So [um] here is the plan.  +  a second clip.
  const doc = buildDoc(status(["m1", "m2"], ["p1"]), [words("m1", sentence), words("m2", [["Next.", 0, 0.5]])], [cut("p1", "m1", 0.3, 0.6, "filler")], null);

  it("steps onto the chip between words, so Bring back is reachable by keyboard", () => {
    const first = moveSelection(doc, null, 1);
    expect(first).toEqual({ kind: "words", media: "m1", anchor: 0, focus: 0 });
    expect(moveSelection(doc, first, 1)).toEqual({ kind: "chip", media: "m1", key: "m1:1" });
  });

  it("extends with Shift over words, past chips, within one clip", () => {
    let sel = moveSelection(doc, null, 1);
    sel = moveSelection(doc, sel, 1, true);
    expect(sel).toEqual({ kind: "words", media: "m1", anchor: 0, focus: 2 });
    for (let i = 0; i < 6; i++) sel = moveSelection(doc, sel, 1, true);
    expect(sel).toEqual({ kind: "words", media: "m1", anchor: 0, focus: 5 });
  });

  it("carries on from where a cut was, with nothing selected", () => {
    expect(moveSelection(doc, { kind: "caret", media: "m1", lo: 2, hi: 3 }, 1)).toEqual({ kind: "words", media: "m1", anchor: 4, focus: 4 });
    expect(moveSelection(doc, { kind: "caret", media: "m1", lo: 2, hi: 3 }, -1)).toEqual({ kind: "chip", media: "m1", key: "m1:1" });
  });

  it("lands on the chip a cut just became, from where the cut was", () => {
    expect(moveSelection(doc, { kind: "caret", media: "m1", lo: 1, hi: 1 }, 1)).toEqual({ kind: "chip", media: "m1", key: "m1:1" });
  });

  it("moves to the next paragraph's first word", () => {
    expect(moveParagraph(doc, { kind: "words", media: "m1", anchor: 3, focus: 3 }, 1)).toEqual({ kind: "words", media: "m2", anchor: 0, focus: 0 });
  });

  it("describes words for Cut and a chip for Bring back", () => {
    const words = describeSelection(doc, { kind: "words", media: "m1", anchor: 4, focus: 2 });
    expect(words).toMatchObject({ quote: "here is the", words: 3, cuttable: true, restorable: false, spec: "m1.w2..m1.w4" });
    const chip = describeSelection(doc, { kind: "chip", media: "m1", key: "m1:1" });
    expect(chip).toMatchObject({ quote: "um,", restorable: true, cuttable: false, range: { media: "m1", from: 0.3, to: 0.6 } });
  });
});
