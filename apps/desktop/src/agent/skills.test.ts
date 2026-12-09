// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { matching, slashQuery, slashSkill, withSkill, type Skill } from "./skills";

const skill = (name: string): Skill => ({ name, description: "", scope: "personal", path: "" });

describe("skills in the composer", () => {
  it("picks while only the name is typed", () => {
    expect(slashQuery("/")).toBe("");
    expect(slashQuery("/wee")).toBe("wee");
    expect(slashQuery("/weekly-show cut it")).toBeNull();
    expect(slashQuery("hello /x")).toBeNull();
  });

  it("reads the skill and the person's own words from the message", () => {
    expect(slashSkill("/weekly-show  make it 8 minutes ")).toEqual({ name: "weekly-show", rest: "make it 8 minutes" });
    expect(slashSkill("/teaser")).toEqual({ name: "teaser", rest: "" });
    expect(slashSkill("cut /teaser")).toBeNull();
  });

  it("lists names starting with the query first", () => {
    const all = [skill("show-notes"), skill("weekly-show"), skill("shorts")];
    expect(matching(all, "sho").map((s) => s.name)).toEqual(["show-notes", "shorts", "weekly-show"]);
  });

  it("hands the agent the steps, then the request", () => {
    expect(withSkill("teaser", "Open on the product.", "")).toBe('Follow my skill "teaser":\n\nOpen on the product.');
    expect(withSkill("teaser", "Steps.", "30 s")).toContain("Steps.\n\n30 s");
  });
});
