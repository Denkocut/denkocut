import { describe, expect, it } from "vitest";
import { agentInputs, agentInstructions, picturesIn } from "./agent";
import engineTools from "./dev/fixtures/engine-tools.json";

describe("agentInputs", () => {
  const cut = engineTools.tools.find((t) => t.name === "cut");

  it("leaves out the project (filled in) and apply (the apply tool decides)", () => {
    if (!cut) throw new Error("the recorded tools have no cut");
    const { schema, takesProject } = agentInputs(cut.input_schema);
    expect(takesProject).toBe(true);
    expect(schema.type).toBe("object");
    expect(Object.keys(schema.properties as object)).not.toContain("project");
    expect(Object.keys(schema.properties as object)).not.toContain("apply");
    expect(Object.keys(schema.properties as object)).toContain("words");
    expect(schema.required ?? []).not.toContain("project");
  });

  it("keeps a command without a project as it is", () => {
    const doctor = engineTools.tools.find((t) => t.name === "doctor");
    if (!doctor) throw new Error("the recorded tools have no doctor");
    expect(agentInputs(doctor.input_schema).takesProject).toBe(false);
  });

  it("doesn't change the engine's schema it was given", () => {
    if (!cut) throw new Error("the recorded tools have no cut");
    agentInputs(cut.input_schema);
    expect(Object.keys(cut.input_schema.properties)).toContain("project");
  });
});

describe("agentInstructions", () => {
  it("gives the editing, B-roll, colour, caption and sound taste after the guide and before the person's preferences, which win over them", () => {
    const text = agentInstructions({
      intro: "INTRO",
      guide: "GUIDE",
      taste: "TASTE",
      broll: "BROLL",
      color: "COLOR",
      captions: "CAPTIONS",
      sound: "SOUND",
      preferences: "PREFERENCES",
    });
    const at = (part: string) => text.indexOf(part);
    expect(at("INTRO")).toBe(0);
    expect(at("GUIDE")).toBeLessThan(at("TASTE"));
    expect(at("TASTE")).toBeLessThan(at("BROLL"));
    expect(at("BROLL")).toBeLessThan(at("COLOR"));
    expect(at("COLOR")).toBeLessThan(at("CAPTIONS"));
    expect(at("CAPTIONS")).toBeLessThan(at("SOUND"));
    expect(at("SOUND")).toBeLessThan(at("PREFERENCES"));
    expect(text).toContain("`broll-taste` skill, already loaded");
    expect(text).toContain("`color-taste` skill, already loaded");
    expect(text).toContain("`caption-taste` skill, already loaded");
    expect(text).toContain("`sound-taste` skill, already loaded");
  });

  it("names the tastes left out for an agent with one area, before the person's preferences", () => {
    const text = agentInstructions({
      intro: "INTRO",
      guide: "GUIDE",
      taste: "TASTE",
      broll: null,
      color: null,
      captions: "CAPTIONS",
      sound: null,
      others: ["broll-taste", "color-taste"],
      preferences: "PREFERENCES",
    });
    expect(text).toContain("DenkoCut's other tastes (`broll-taste`, `color-taste`) are for other areas");
    expect(text.indexOf("CAPTIONS")).toBeLessThan(text.indexOf("other tastes"));
    expect(text.indexOf("other tastes")).toBeLessThan(text.indexOf("PREFERENCES"));
    expect(text).not.toContain("`broll-taste` skill, already loaded");
  });

  it("leaves the taste out when there is none, as for a model on this computer", () => {
    expect(agentInstructions({ intro: "INTRO", guide: "GUIDE", taste: null, broll: null, color: null, captions: null, sound: null, preferences: null })).toBe(
      "INTRO\n\nGUIDE",
    );
  });
});

describe("picturesIn", () => {
  const result = (r: Record<string, unknown>) => JSON.stringify(r);

  it("finds a graphic's stills and its strip", () => {
    const text = result({ stills_allowed: true, stills: [{ path: "a-over.jpg", target: "16x9" }], strip: { path: "a-strip-400x225.png", footage: false } });
    expect(picturesIn(text)).toEqual([
      { path: "a-over.jpg", media_type: "image/jpeg" },
      { path: "a-strip-400x225.png", media_type: "image/png" },
    ]);
  });

  it("finds the sheet of every graphic, which comes with no stills", () => {
    const text = result({ target: "16x9", stills_allowed: true, sheet: { path: "sheet-1a2b.png", items: ["p2"], footage: false } });
    expect(picturesIn(text)).toEqual([{ path: "sheet-1a2b.png", media_type: "image/png" }]);
  });

  it("finds none when the person turned stills off, or in a result with no pictures", () => {
    expect(picturesIn(result({ stills_allowed: false, stills: [{ path: "a.jpg" }], strip: { path: "a-strip.png" } }))).toEqual([]);
    expect(picturesIn(result({ proposal: { id: "p1" } }))).toEqual([]);
    expect(picturesIn("not JSON")).toEqual([]);
  });
});
