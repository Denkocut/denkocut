// SPDX-License-Identifier: AGPL-3.0-only

import { describe, expect, it } from "vitest";
import { readySources, sourcesProblem, type Source } from "./StudyParts";
import { linkProblem, splitLinks, studyPrompt } from "./study";

const link = (value: string): Source => ({ kind: "link", value });

describe("splitLinks", () => {
  it("finds each link in pasted text once, on lines or between spaces", () => {
    const pasted = "https://youtu.be/a\nhttps://youtu.be/b  https://youtu.be/a\nnot a link\r\nhttp://example.com/v.mp4";
    expect(splitLinks(pasted)).toEqual(["https://youtu.be/a", "https://youtu.be/b", "http://example.com/v.mp4"]);
  });
});

describe("linkProblem", () => {
  it("says nothing about an empty row or a web link", () => {
    expect(linkProblem("")).toBeNull();
    expect(linkProblem("https://www.youtube.com/watch?v=abc")).toBeNull();
  });
  it("says how to fix anything else", () => {
    expect(linkProblem("youtube.com/watch?v=abc")).toMatch(/copy the video's address/i);
    expect(linkProblem("ftp://example.com/v.mp4")).toMatch(/https:\/\//);
  });
  it("takes YouTube links only, for now, and points anything else to its file", () => {
    expect(linkProblem("https://youtu.be/abc")).toBeNull();
    expect(linkProblem("https://m.youtube.com/watch?v=abc")).toBeNull();
    expect(linkProblem("https://vimeo.com/123")).toMatch(/only youtube links.*choose its file/i);
    expect(linkProblem("https://youtube.com.example.org/x")).toMatch(/only youtube/i);
  });
});

describe("readySources and sourcesProblem", () => {
  it("study good links and every file, each once, leaving empty rows out", () => {
    const items: Source[] = [link(" https://youtu.be/a "), link(""), { kind: "file", value: "D:\\videos\\talk.mp4" }, link("https://youtu.be/a")];
    expect(readySources(items)).toEqual(["https://youtu.be/a", "D:\\videos\\talk.mp4"]);
    expect(sourcesProblem(items)).toBe(false);
  });
  it("say why the list can't be studied yet", () => {
    expect(sourcesProblem([link("")])).toBe("Add a link or a file first");
    expect(sourcesProblem([link("https://youtu.be/a"), link("youtu.be/b")])).toBe("Fix the link marked above first");
  });
});

describe("studyPrompt", () => {
  const results = [{ media: "m1", picture: { cuts_per_minute: 12 } }];
  it("gives the agent the measurements, where the videos are, and how to save", () => {
    const prompt = studyPrompt("C:\\refs", results, null);
    expect(prompt).toContain('"cuts_per_minute":12');
    expect(prompt).toContain('project="C:\\refs"');
    expect(prompt).toContain("`editing-preferences`");
    expect(prompt).toContain("no preferences yet");
  });
  it("asks it to keep what the person already has", () => {
    const prompt = studyPrompt("C:\\refs", results, "- Keep pauses short.");
    expect(prompt).toContain("<editing-preferences>\n- Keep pauses short.\n</editing-preferences>");
    expect(prompt).toContain("Keep what's there");
  });
});
