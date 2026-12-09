// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { pieces, placed, timeline } from "../../timeline/testTimeline";
import { buildRows, ChangeProposalSchema, countText, doneText, footprint, jumpTarget, nextWaiting, pastTense, quoteOf, shownChanges, sourceToOutput, type ChangeProposal } from "./model";

function change(id: string, operation: Record<string, unknown>, extra: Partial<Record<string, unknown>> = {}): ChangeProposal {
  return ChangeProposalSchema.parse({
    id,
    status: "proposed",
    author: { kind: "agent", name: "editor" },
    reason: "Because.",
    summary: `Change ${id}`,
    seconds_removed: 0,
    proposed_at: "2026-11-28T00:00:00Z",
    operation,
    ...extra,
  });
}

// m1 plays 0–10 s, then m1 from 15 s plays at 10–20 s (5 s of m1 cut out between).
const tl = timeline({ segments: pieces(["m1", 0, 10], ["m1", 15, 25]), items: [placed("p9", "v2", 4, 6)], cuts: [{ at: 10, media_id: "m1", removed_by: ["p2"] }] });

describe("sourceToOutput", () => {
  it("maps a kept moment through its piece", () => {
    expect(sourceToOutput(tl, "m1", 3)).toBe(3);
    expect(sourceToOutput(tl, "m1", 17)).toBe(12);
  });

  it("maps a cut-out moment to the cut where it was", () => {
    expect(sourceToOutput(tl, "m1", 12)).toBe(10);
  });

  it("follows speed", () => {
    const slow = timeline({ segments: [{ ...pieces(["m1", 0, 10])[0]!, out_end: 20, speed: 0.5 }] });
    expect(sourceToOutput(slow, "m1", 4)).toBe(8);
  });

  it("knows nothing of a clip that isn't in the edit", () => {
    expect(sourceToOutput(tl, "m9", 1)).toBeNull();
  });
});

describe("footprint", () => {
  it("puts a waiting cut over the footage it removes, split across pieces", () => {
    const p = change("p1", { type: "remove_ranges", label: "manual", ranges: [{ media_id: "m1", start: 8, end: 17 }] });
    expect(footprint(p, tl)).toEqual({
      bands: [
        { lane: "v1", start: 8, end: 10 },
        { lane: "v1", start: 10, end: 12 },
      ],
      at: 8,
    });
  });

  it("puts an applied cut at the cut it made", () => {
    const p = change("p2", { type: "remove_ranges", label: "pause", ranges: [{ media_id: "m1", start: 10, end: 15 }] }, { status: "applied" });
    expect(footprint(p, tl)).toEqual({ bands: [{ lane: "v1", start: 10, end: 10 }], at: 10 });
  });

  it("puts a placed item's change on its own track", () => {
    expect(footprint(change("p9", { type: "place", media_id: "m5" }), tl).bands).toEqual([{ lane: "v2", start: 4, end: 6 }]);
    expect(footprint(change("p8", { type: "set_word_text", media_id: "m1", start: 3 }), tl)).toEqual({ bands: [{ lane: "v1", start: 3, end: 3 }], at: 3 });
    expect(footprint(change("p10", { type: "set_placed", id: "p9" }), tl).bands).toEqual([{ lane: "v2", start: 4, end: 6 }]);
  });

  it("gives a captions change no place on the timeline: it acts on the whole video", () => {
    expect(footprint(change("p3", { type: "set_captions", max_words: 3 }), tl)).toEqual({ bands: [], at: null });
  });

  it("covers every step of a change made of steps", () => {
    const p = change("p4", { type: "steps", label: "trim", steps: [{ type: "split", at: { media_id: "m1", time: 2 } }, { type: "set_speed", media_id: "m1", start: 16, end: 18, speed: 2 }] });
    expect(footprint(p, tl).bands).toEqual([
      { lane: "v1", start: 2, end: 2 },
      { lane: "v1", start: 11, end: 13 },
    ]);
  });

  it("falls back to the cuts the engine credits it with", () => {
    const p = change("p2", { type: "set_clip_enabled", media_id: "gone", enabled: false }, { status: "applied" });
    expect(footprint(p, tl).bands).toEqual([{ lane: "v1", start: 10, end: 10 }]);
  });

  it("reads an operation it doesn't know without failing", () => {
    const p = change("p5", { type: "add_track", id: "v3", at: 42 });
    expect(footprint(p, tl)).toEqual({ bands: [], at: null });
  });
});

describe("buildRows", () => {
  const proposals = [
    change("late", { type: "remove_ranges", ranges: [{ media_id: "m1", start: 20, end: 21 }] }, { summary: "Remove 1 section (1.0 s)", seconds_removed: 1 }),
    change("caps", { type: "set_captions", max_words: 3 }, { summary: "Captions: 3 words per caption" }),
    change("early", { type: "split", at: { media_id: "m1", time: 2 } }, { summary: "Split", status: "applied", author: { kind: "human", name: "you" } }),
  ];

  it("orders rows by where they start, whole-video changes last", () => {
    expect(buildRows(proposals, tl).map((r) => r.id)).toEqual(["early", "late", "caps"]);
  });

  it("shows the time saved, or else where the change is", () => {
    const rows = buildRows(proposals, tl);
    expect(rows[0]).toMatchObject({ title: "Split", meta: "0:02", status: "done" });
    expect(rows[1]).toMatchObject({ title: "Remove 1 section", meta: "−1.0 s", status: "waiting" });
    expect(rows[2]).toMatchObject({ meta: "", at: null });
  });

  it("leaves out a reason that only repeats what the change was", () => {
    const same = change("same", { type: "set_captions", style: "boxed" }, { summary: "Captions: style boxed", reason: "Captions: style boxed" });
    expect(buildRows([same], tl)[0]!.reason).toBe("");
  });

  it("names the words a transcript cut took out", () => {
    const you = { status: "applied", author: { kind: "human", name: "you" } };
    const cut = change("words", { type: "remove_ranges", label: "manual", ranges: [{ media_id: "m1", start: 2, end: 3 }] }, { ...you, summary: "Remove 1 section (1.0 s)", seconds_removed: 1, reason: "Cut “today we” in the transcript" });
    expect(buildRows([cut], tl)[0]).toMatchObject({ title: "Cut “today we”", meta: "−1.0 s" });
  });
});

describe("shownChanges", () => {
  it("lists only changes that were made, in timeline order, as a review page shows them", () => {
    const rows = buildRows(
      [
        change("waiting", { type: "split", at: { media_id: "m1", time: 1 } }),
        change("undone", { type: "split", at: { media_id: "m1", time: 3 } }, { status: "undone" }),
        change("late", { type: "split", at: { media_id: "m1", time: 18 } }, { status: "applied", summary: "Split" }),
        change("caps", { type: "set_captions", max_words: 3 }, { status: "applied", summary: "Captions: 3 words per caption" }),
      ],
      tl,
    );
    expect(shownChanges(rows)).toEqual([
      { id: "late", at: 13, text: "Split" },
      { id: "caps", at: null, text: "Captions: 3 words per caption" },
    ]);
  });
});

describe("doneText", () => {
  it("says who did it and what", () => {
    const you = { status: "applied", author: { kind: "human", name: "you" } };
    expect(doneText(change("a", { type: "remove_ranges" }, { status: "applied" }))).toBe("By editor");
    expect(doneText(change("a", { type: "remove_ranges" }, you))).toBe("Cut by you");
    expect(doneText(change("a", { type: "place" }, you))).toBe("Placed by you");
    expect(doneText(change("a", { type: "set_clip_enabled", enabled: false }, you))).toBe("Left out by you");
    expect(doneText(change("a", { type: "trim" }, you))).toBe("Changed by you");
    expect(doneText(change("a", { type: "place" }, { status: "rejected" }))).toBe("Reverted");
    expect(doneText(change("a", { type: "place" }, { status: "undone" }))).toBe("Undone");
  });

  it("says when an agent made a change itself, and who undid one", () => {
    const editor = { kind: "agent", name: "editor" };
    const you = { kind: "human", name: "you" };
    const name = () => "Editor";
    expect(doneText(change("a", { type: "remove_ranges" }, { status: "applied", author: editor, decided_by: editor }), name)).toBe("By Editor");
    expect(doneText(change("a", { type: "remove_ranges" }, { status: "applied", author: editor, decided_by: you }), name)).toBe("By Editor, accepted by you");
    expect(doneText(change("a", { type: "remove_ranges" }, { status: "undone", author: editor, decided_by: editor }), name)).toBe("Undone by Editor");
    expect(doneText(change("a", { type: "remove_ranges" }, { status: "undone", author: editor, decided_by: you }), name)).toBe("Undone by you");
  });
});

describe("pastTense", () => {
  it("reads a change that was made in the past tense", () => {
    expect(pastTense("Remove 1 section")).toBe("Removed 1 section");
    expect(pastTense("Bring back 2 sections")).toBe("Brought back 2 sections");
    expect(pastTense("Leave out clip m1")).toBe("Left out clip m1");
    expect(pastTense("Captions: 3 words per caption")).toBe("Captions: 3 words per caption");
    expect(pastTense("Removals")).toBe("Removals");
  });

  it("is used for done and undone rows, not waiting ones", () => {
    const op = { type: "remove_ranges", label: "manual", ranges: [{ media_id: "m1", start: 1, end: 2 }] };
    const rows = buildRows(
      [change("w", op, { summary: "Remove 1 section (1.0 s)", seconds_removed: 1 }), change("d", op, { summary: "Remove 1 section (1.0 s)", seconds_removed: 1, status: "applied" })],
      null,
    );
    expect(rows.map((r) => r.title)).toEqual(["Remove 1 section", "Removed 1 section"]);
  });
});

describe("nextWaiting", () => {
  const rows = buildRows(
    [
      change("a", { type: "split", at: { media_id: "m1", time: 1 } }),
      change("b", { type: "split", at: { media_id: "m1", time: 2 } }, { status: "applied" }),
      change("c", { type: "split", at: { media_id: "m1", time: 3 } }),
    ],
    tl,
  );

  it("moves on to the next waiting change, skipping done ones", () => {
    expect(nextWaiting(rows, "a")).toBe("c");
  });

  it("goes round to the start", () => {
    expect(nextWaiting(rows, "c")).toBe("a");
  });

  it("stops when nothing else waits", () => {
    expect(nextWaiting(rows.slice(0, 2), "a")).toBeNull();
  });
});

describe("jumpTarget", () => {
  const rows = buildRows(
    [change("a", { type: "split", at: { media_id: "m1", time: 1 } }), change("b", { type: "split", at: { media_id: "m1", time: 5 } }), change("caps", { type: "set_captions" })],
    tl,
  );

  it("finds the next and previous change from the playhead", () => {
    expect(jumpTarget(rows, 0, 1)?.id).toBe("a");
    expect(jumpTarget(rows, 1, 1)?.id).toBe("b");
    expect(jumpTarget(rows, 5, -1)?.id).toBe("a");
  });

  it("visits changes at the same moment one by one, from the selected one", () => {
    const same = buildRows(
      [change("a", { type: "split", at: { media_id: "m1", time: 1 } }), change("b", { type: "split", at: { media_id: "m1", time: 1 } }), change("c", { type: "split", at: { media_id: "m1", time: 5 } })],
      tl,
    );
    expect(jumpTarget(same, 1, 1, "a")?.id).toBe("b");
    expect(jumpTarget(same, 1, -1, "b")?.id).toBe("a");
    expect(jumpTarget(same, 1, 1, "b")?.id).toBe("c");
    expect(jumpTarget(same, 3, -1, "c")?.id).toBe("b");
  });

  it("finds nothing past the last one", () => {
    expect(jumpTarget(rows, 5, 1)).toBeNull();
    expect(jumpTarget(rows, 1, -1)).toBeNull();
  });
});

describe("countText", () => {
  it("counts what waits and what's in progress", () => {
    expect(countText(3, true)).toBe("3 waiting, 1 in progress");
    expect(countText(1, false)).toBe("1 waiting");
    expect(countText(0, true)).toBe("1 in progress");
    expect(countText(0, false)).toBe("All reviewed");
  });
});

describe("quoteOf", () => {
  const media = [
    {
      id: "m1",
      words: [
        { id: "w0", start: 0, end: 0.5, text: "the,", kept: true },
        { id: "w1", start: 0.5, end: 0.8, text: "uh,", kept: true },
        { id: "w2", start: 1, end: 1.5, text: "the", kept: true },
        { id: "w3", start: 1.5, end: 2, text: "logistics", kept: true },
        { id: "w4", start: 2, end: 2.5, text: "side", kept: true },
      ],
    },
  ];

  it("marks the words a cut removes and the words that carry on", () => {
    const p = change("p", { type: "remove_ranges", ranges: [{ media_id: "m1", start: 0, end: 0.9 }] });
    expect(quoteOf(p, media)).toEqual({ cut: "the, uh,", keep: "the logistics side" });
  });

  it("marks the words a change brings back", () => {
    const p = change("p", { type: "restore_ranges", ranges: [{ media_id: "m1", start: 1.4, end: 2.6 }] });
    expect(quoteOf(p, media)).toEqual({ cut: "", keep: "logistics side" });
  });

  it("has no quote for a cut with no words in it", () => {
    expect(quoteOf(change("p", { type: "remove_ranges", ranges: [{ media_id: "m1", start: 3, end: 4 }] }), media)).toBeNull();
    expect(quoteOf(change("p", { type: "place" }), media)).toBeNull();
  });
});
