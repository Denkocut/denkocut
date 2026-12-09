// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { piece, pieces, timeline } from "../../timeline/testTimeline";
import { agoText, anchorAt, fixPrompt, groupComments, initial, pickedWords, placeAnchor, timeChip, waitingText, type ReviewComment } from "./comments";

function comment(id: string, extra: Partial<ReviewComment> = {}): ReviewComment {
  return {
    id,
    version: "main",
    author: { id: "sam", name: "Sam Lee", email: "sam@example.com", color: "oklch(0.74 0.11 200)" },
    anchor: { at: 10, words: null, quote: "" },
    text: "Can this number be on screen?",
    created: "2026-11-28T10:00:00Z",
    resolved: false,
    replies: [],
    proposal: null,
    ...extra,
  };
}

describe("placeAnchor", () => {
  // m1 0–10 s then m1 20–30 s: source 25 s plays at 15 s.
  const tl = timeline({ segments: pieces(["m1", 0, 10], ["m1", 20, 30]) });

  it("finds words where they play now, so the comment follows edits before it", () => {
    const anchor = { at: 25, words: { media_id: "m1", start: 25, end: 26 }, quote: "returns dropped" };
    expect(placeAnchor(anchor, tl)).toEqual({ at: 15, cut: false });
  });

  it("says the words were cut when none of them is in the edit any more", () => {
    const anchor = { at: 12, words: { media_id: "m1", start: 12, end: 14 }, quote: "um, so" };
    const placed = placeAnchor(anchor, tl);
    expect(placed.cut).toBe(true);
    // Where they were: the cut between the two pieces.
    expect(placed.at).toBe(10);
  });

  it("keeps words that are only partly cut, from the part that's left", () => {
    const anchor = { at: 9, words: { media_id: "m1", start: 9, end: 22 }, quote: "the warehouse in Leeds" };
    expect(placeAnchor(anchor, tl)).toEqual({ at: 9, cut: false });
  });

  it("follows a moment of the footage for a comment made at the playhead", () => {
    const anchor = { at: 25, words: { media_id: "m1", start: 22, end: 22 }, quote: "" };
    expect(placeAnchor(anchor, tl)).toEqual({ at: 12, cut: false });
    const gone = { at: 5, words: { media_id: "m1", start: 15, end: 15 }, quote: "" };
    expect(placeAnchor(gone, tl).cut).toBe(true);
  });

  it("accounts for a piece's speed", () => {
    const fast = timeline({ segments: [piece("m1", 0, 10, 0, 2)] });
    expect(placeAnchor({ at: 0, words: { media_id: "m1", start: 6, end: 7 }, quote: "" }, fast)).toEqual({ at: 3, cut: false });
  });

  it("uses the time it was made at when it has no words, or there's no timeline yet", () => {
    expect(placeAnchor({ at: 7.5, words: null, quote: "" }, tl)).toEqual({ at: 7.5, cut: false });
    expect(placeAnchor({ at: 7.5, words: { media_id: "m1", start: 1, end: 2 }, quote: "" }, null)).toEqual({ at: 7.5, cut: false });
  });
});

describe("anchorAt", () => {
  const tl = timeline({ segments: pieces(["m1", 0, 10], ["m2", 5, 15]) });

  it("anchors a playhead comment to the footage under the playhead", () => {
    expect(anchorAt(12, tl, null)).toEqual({ at: 12, words: { media_id: "m2", start: 7, end: 7 }, quote: "" });
  });

  it("anchors to the words selected in the transcript and quotes them", () => {
    const picked = { media: "m1", from: 2, to: 3.5, quote: "returns dropped by a third", at: 2 };
    expect(anchorAt(12, tl, picked)).toEqual({ at: 2, words: { media_id: "m1", start: 2, end: 3.5 }, quote: "returns dropped by a third" });
  });

  it("keeps just the time where nothing plays", () => {
    expect(anchorAt(40, tl, null)).toEqual({ at: 40, words: null, quote: "" });
    expect(anchorAt(3, null, null)).toEqual({ at: 3, words: null, quote: "" });
  });
});

describe("pickedWords", () => {
  const media = [
    {
      id: "m1",
      words: [
        { id: "m1.w0", start: 0.5, end: 0.9, text: "Returns", kept: true },
        { id: "m1.w1", start: 1, end: 1.4, text: "dropped", kept: true },
        { id: "m1.w2", start: 12, end: 12.5, text: "later", kept: true },
      ],
    },
  ];
  const tl = timeline({ segments: pieces(["m1", 0, 10]) });

  it("turns the transcript's word ids into their source range and where they play now", () => {
    expect(pickedWords({ words: "m1.w0..m1.w1", quote: "Returns dropped" }, media, tl)).toEqual({ media: "m1", from: 0.5, to: 1.4, quote: "Returns dropped", at: 0.5 });
    expect(pickedWords({ words: "m1.w2", quote: "later" }, media, tl)).toEqual({ media: "m1", from: 12, to: 12.5, quote: "later", at: null });
  });

  it("gives nothing for no pick, or ids the transcript doesn't have", () => {
    expect(pickedWords(null, media, tl)).toBeNull();
    expect(pickedWords({ words: "m9.w0", quote: "x" }, media, tl)).toBeNull();
  });
});

describe("initial", () => {
  it("takes the name's first character, never half an emoji", () => {
    expect(initial("Sam Lee")).toBe("S");
    expect(initial("  dana ")).toBe("D");
    expect(initial("王秀英")).toBe("王");
    expect(initial("👩🏽‍💻 Priya")).toBe("👩");
    expect(initial("   ")).toBe("?");
  });
});

describe("timeChip", () => {
  it("reads as m:ss, with (cut) once the words are gone", () => {
    expect(timeChip({ at: 48.9, cut: false })).toBe("0:48");
    expect(timeChip({ at: 3725, cut: true })).toBe("1:02:05 (cut)");
  });
});

describe("agoText", () => {
  const now = Date.parse("2026-11-28T12:00:00Z");

  it("says how long ago in words", () => {
    expect(agoText("2026-11-28T11:59:40Z", now)).toBe("just now");
    expect(agoText("2026-11-28T11:59:00Z", now)).toBe("1 minute ago");
    expect(agoText("2026-11-28T11:20:00Z", now)).toBe("40 minutes ago");
    expect(agoText("2026-11-28T10:00:00Z", now)).toBe("2 hours ago");
    expect(agoText("2026-11-27T09:00:00Z", now)).toBe("yesterday");
    expect(agoText("2026-11-24T12:00:00Z", now)).toBe("4 days ago");
  });

  it("gives the date after a week", () => {
    expect(agoText("2026-10-03T12:00:00Z", now)).toBe("Oct 3");
    expect(agoText("2025-10-03T12:00:00Z", now)).toBe("Oct 3, 2025");
  });

  it("treats a clock a little ahead as just now, and shows nothing for a broken date", () => {
    expect(agoText("2026-11-28T12:00:30Z", now)).toBe("just now");
    expect(agoText("not a date", now)).toBe("");
  });
});

describe("waitingText", () => {
  it("warns how many changes approving leaves out", () => {
    expect(waitingText(0)).toBeNull();
    expect(waitingText(1)).toBe("1 change is still waiting. Approving leaves it out.");
    expect(waitingText(3)).toBe("3 changes are still waiting. Approving leaves them out.");
  });
});

describe("groupComments", () => {
  const tl = timeline({ segments: pieces(["m1", 0, 10], ["m1", 20, 30]) });

  it("splits open and resolved, each in the order they play", () => {
    const list = [
      comment("late", { anchor: { at: 9, words: null, quote: "" } }),
      comment("done", { resolved: true, anchor: { at: 1, words: null, quote: "" } }),
      // Made at 25 s, now plays at 15 s, after "late".
      comment("moved", { anchor: { at: 25, words: { media_id: "m1", start: 25, end: 26 }, quote: "x" } }),
      comment("early", { anchor: { at: 2, words: null, quote: "" } }),
    ];
    const { open, resolved } = groupComments(list, tl);
    expect(open.map((r) => r.comment.id)).toEqual(["early", "late", "moved"]);
    expect(open[2]?.placed).toEqual({ at: 15, cut: false });
    expect(resolved.map((r) => r.comment.id)).toEqual(["done"]);
  });

  it("orders comments at the same moment by when they were made", () => {
    const list = [comment("b", { created: "2026-11-28T11:00:00Z" }), comment("a", { created: "2026-11-28T09:00:00Z" })];
    expect(groupComments(list, tl).open.map((r) => r.comment.id)).toEqual(["a", "b"]);
  });
});

describe("fixPrompt", () => {
  it("gives the agent the quote, the time and the note, and asks for proposals that credit the comment", () => {
    const c = comment("c1", { anchor: { at: 38, words: { media_id: "m1", start: 12.4, end: 14.1 }, quote: "returns dropped by a third" } });
    expect(fixPrompt(c, { at: 38.6, cut: false })).toBe(
      "Sam Lee left a review comment at 0:38 on the words “returns dropped by a third” (clip m1, 12.40–14.10 s): “Can this number be on screen?”\n" +
        "Propose one or more changes that address it. Don’t apply anything: the person reviews each change in Changes. " +
        "Start each proposal’s reason with “From Sam’s comment at 0:38:” followed by the note.",
    );
  });

  it("names the moment for a comment at the playhead, and says when the words are cut", () => {
    const at = comment("c2", { text: "Music is loud here", anchor: { at: 5, words: { media_id: "m2", start: 7, end: 7 }, quote: "" } });
    expect(fixPrompt(at, { at: 5, cut: false }).split("\n")[0]).toBe("Sam Lee left a review comment at 0:05 (clip m2 at 7.00 s): “Music is loud here”");
    const cut = comment("c3", { anchor: { at: 5, words: { media_id: "m1", start: 1, end: 2 }, quote: "um" } });
    expect(fixPrompt(cut, { at: 5, cut: true }).split("\n")[0]).toBe(
      "Sam Lee left a review comment at 0:05 on the words “um” (clip m1, 1.00–2.00 s), which are cut from the edit now: “Can this number be on screen?”",
    );
    const bare = comment("c4", { anchor: { at: 65, words: null, quote: "" } });
    expect(fixPrompt(bare, { at: 65, cut: false }).split("\n")[0]).toBe("Sam Lee left a review comment at 1:05: “Can this number be on screen?”");
  });
});
