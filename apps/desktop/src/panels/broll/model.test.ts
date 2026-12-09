// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import {
  brandKitText,
  clipPlaceArgs,
  graphicArgs,
  isMissingCommand,
  momentStateText,
  MomentsSchema,
  parseColors,
  styleReason,
  styleRowText,
  upcomingStyle,
  type Moment,
} from "./model";

function m(over: Partial<Moment> = {}): Moment {
  return { id: "mo1", words: "m1.w10..m1.w15", quote: "returns dropped by a third", at: 38, kind: "graphic", brief: "", state: "suggested", item: null, ...over };
}

describe("MomentsSchema", () => {
  it("reads the engine's answer", () => {
    const read = MomentsSchema.parse({
      moments: [
        { id: "mo1", words: "m1.w1..m1.w4", quote: "six weeks", at: null, kind: "graphic", brief: "Stat: six weeks", state: "suggested", item: null },
        { id: "mo2", words: "m1.w9", quote: "Leeds", at: 72, kind: "clip", brief: null, state: "placed", item: "p7" },
      ],
    });
    expect(read.moments[0]?.at).toBeNull();
    expect(read.moments[1]?.brief).toBe("");
  });

  it("reads an unknown kind or state calmly instead of failing the list", () => {
    const read = MomentsSchema.parse({ moments: [{ id: "x", words: "m1.w1", quote: "hi", at: 1, kind: "sticker", brief: "", state: "glowing", item: null }] });
    expect(read.moments[0]?.kind).toBe("graphic");
    expect(read.moments[0]?.state).toBe("suggested");
  });
});

describe("momentStateText", () => {
  it("names each state the engine reports", () => {
    expect(momentStateText(m())).toBe("Suggested");
    expect(momentStateText(m({ state: "waiting", item: "p3" }))).toBe("Waiting in Changes");
    expect(momentStateText(m({ state: "placed", kind: "clip", item: "p4" }))).toBe("Placed");
  });
});

describe("styleRowText", () => {
  it("names the style and says why the agent chose it", () => {
    expect(styleRowText({ id: "editorial", name: "Quiet editorial" }, "Picked to suit your warm footage and calm brief.")).toEqual({
      name: "Quiet editorial",
      sub: "Picked to suit your warm footage and calm brief. Every graphic in this video uses it",
    });
  });

  it("falls back to our name for the style when the engine gives none, and drops a missing reason", () => {
    expect(styleRowText({ id: "video", name: "" })).toEqual({ name: "Made for this video", sub: "Every graphic in this video uses it" });
  });

  it("shows the engine's warning when the style can't be drawn as chosen", () => {
    expect(styleRowText({ id: "brand", name: "Your brand", warning: "Your brand kit is gone, so graphics use Quiet editorial." }, "Picked by you").sub).toBe(
      "Your brand kit is gone, so graphics use Quiet editorial.",
    );
  });

  it("says when no style is picked yet", () => {
    expect(styleRowText(null)).toEqual({ name: "Not picked yet", sub: "Pick one for every graphic in this video" });
  });
});

describe("upcomingStyle", () => {
  const graphic = [{ items: [{ kind: "graphic" }] }];
  const clipOnly = [{ items: [{ kind: null }] }];
  const proposal = (type: string, status = "applied") => ({ status, operation: { type } });

  it("is the look made for the video when nothing was picked and no graphic is placed", () => {
    expect(upcomingStyle([], clipOnly, false)).toBe("video");
  });

  it("is the brand when there's a brand kit", () => {
    expect(upcomingStyle([], [], true)).toBe("brand");
  });

  it("is none once a style was proposed, even one later undone", () => {
    expect(upcomingStyle([proposal("set_graphics_style", "undone")], [], false)).toBeNull();
  });

  it("is none when graphics are already placed or waiting", () => {
    expect(upcomingStyle([], graphic, false)).toBeNull();
    expect(upcomingStyle([proposal("place_graphic", "proposed")], [], false)).toBeNull();
  });
});

describe("styleReason", () => {
  const change = (kind: string, reason: string, status = "applied", type = "set_graphics_style") => ({ status, author: { kind }, reason, operation: { type } });

  it("takes the agent's reason from the latest applied style change", () => {
    expect(styleReason([change("agent", "Suits your warm footage"), change("human", "x", "applied", "cut"), change("agent", "Made for 9:16 shorts")])).toBe("Made for 9:16 shorts");
  });

  it("says the person picked it, and skips undone changes", () => {
    expect(styleReason([change("agent", "Suits your footage"), change("human", "Picked in the B-roll panel.")])).toBe("Picked by you");
    expect(styleReason([change("agent", "Suits your footage"), change("human", "Picked", "undone")])).toBe("Suits your footage");
    expect(styleReason([])).toBeNull();
  });
});

describe("graphicArgs", () => {
  it("places a template on V2 as the person's own change", () => {
    expect(graphicArgs("/p", m(), { layout: "title", main: "Six weeks", small: "From empty floor", seconds: 4, blend: { grade: true, drift: false, grain: true } }, null)).toEqual({
      project: "/p",
      moment: "mo1",
      layout: "title",
      main: "Six weeks",
      small: "From empty floor",
      seconds: 4,
      blend: "grade,grain",
      track: "v2",
      apply: true,
    });
  });

  it("changes the placed graphic in place", () => {
    expect(graphicArgs("/p", m({ item: "p9" }), { layout: "quote", main: "x", small: "y", seconds: 6, blend: { grade: false, drift: false, grain: false } }, "p9")).toEqual({
      project: "/p",
      moment: "mo1",
      layout: "quote",
      main: "x",
      small: "y",
      seconds: 6,
      blend: "none",
      item: "p9",
      apply: true,
    });
  });

  it("clears the small text on a change, since left-out values keep theirs", () => {
    expect(graphicArgs("/p", m(), { layout: "title", main: "Hi", small: "", seconds: 4, blend: { grade: true, drift: false, grain: false } }, "p9")).toMatchObject({ small: "", item: "p9" });
  });

  it("leaves out empty text", () => {
    const a = graphicArgs("/p", m(), { layout: "stat", main: "  ", small: "", seconds: 3, blend: { grade: true, drift: true, grain: true } }, null);
    expect(a).not.toHaveProperty("main");
    expect(a).not.toHaveProperty("small");
    expect(a.blend).toBe("grade,drift,grain");
  });
});

describe("clipPlaceArgs", () => {
  it("places a media file on V2 at the moment for the chosen length", () => {
    expect(clipPlaceArgs(m({ at: 72.4, quote: "This is the warehouse in Leeds" }), { id: "m4", name: "warehouse-02.mp4", duration: 12 }, 4)).toEqual({
      media: "m4",
      track: "v2",
      at: 72.4,
      from: 0,
      length: 4,
      reason: "Covers “This is the warehouse in Leeds” with 4 s of warehouse-02.mp4",
    });
  });

  it("never asks for more than the file holds", () => {
    expect(clipPlaceArgs(m(), { id: "m4", name: "short.mp4", duration: 2.5 }, 6)?.length).toBe(2.5);
  });

  it("has nothing to place for a moment that was cut from the edit", () => {
    expect(clipPlaceArgs(m({ at: null }), { id: "m4", name: "a.mp4", duration: 10 }, 4)).toBeNull();
  });
});

describe("parseColors", () => {
  it("takes up to three hex codes, with or without #, and quotes a wrong one as typed", () => {
    expect(parseColors("#D9A441, f4f1ea  #141416")).toEqual({ colors: ["#D9A441", "#f4f1ea", "#141416"] });
    expect(parseColors("#D9A441, orange")).toEqual({ error: "Write each colour as a hex code, like #1A1A1A. “orange” isn't one." });
    expect(parseColors("#111, #222, #333, #444")).toEqual({ error: "Use up to three colours: accent, text and background." });
    expect(parseColors("")).toEqual({ colors: [] });
  });
});

describe("isMissingCommand", () => {
  it("knows an engine that predates the command", () => {
    expect(isMissingCommand(new Error("unknown command 'moments'"))).toBe(true);
    expect(isMissingCommand(new Error("moments isn't available in the browser view."))).toBe(true);
    expect(isMissingCommand(new Error("No transcript yet."))).toBe(false);
  });
});

describe("brandKitText", () => {
  const kit = { logo: null, font: null, colors: [], caption_style: null, path: null };
  it("lists what the kit holds, or nothing when it's empty", () => {
    expect(brandKitText(null)).toBeNull();
    expect(brandKitText(kit)).toBeNull();
    expect(brandKitText({ ...kit, logo: "logo.png", font: "Inter", colors: ["#111", "#eee"] })).toBe("Logo, font and 2 colours");
    expect(brandKitText({ ...kit, caption_style: "bold" })).toBe("Caption style");
  });
});
