// SPDX-License-Identifier: AGPL-3.0-only

import { describe, expect, it } from "vitest";
import { defaultSettings } from "../ai/providers";
import { sessionAgent, type Runtime } from "./agents";
import { cliModelOptions, isCurrent, modelLabel, modelOptions, type ModelOption } from "./models";

const agent = (runtime: Runtime, model: string | null) => sessionAgent({ name: "Claude", runtime, area: "everything", model });

/** As Claude Code reports it: its default first, standing for "no model passed". */
const claudeList: ModelOption[] = [
  { id: null, model: "claude-opus-5-5", name: "Opus 5.5", hint: "Default" },
  { id: "claude-sonnet-5-5", name: "Sonnet 5.5" },
];

describe("cliModelOptions", () => {
  it("puts the CLI's default first, wherever the CLI lists it", () => {
    const listed = [
      { id: "claude-sonnet-5-5", name: "Sonnet 5.5", description: "", default: false },
      { id: "claude-opus-5-5", name: "Opus 5.5", description: "", default: true },
    ];
    expect(cliModelOptions(listed).map((o) => o.name)).toEqual(["Opus 5.5", "Sonnet 5.5"]);
  });
});

describe("modelOptions", () => {
  it("offers Claude Code Claude's models without prices when it can't be asked (outside the desktop app)", async () => {
    const options = await modelOptions(agent("claude-chat", null), defaultSettings());
    expect(options[0]).toMatchObject({ id: null, name: "Default" });
    expect(options.map((o) => o.id)).toContain("claude-opus-5-5");
    expect(options.every((o) => o.choice === undefined)).toBe(true);
  });

  it("offers the built-in Claude agent Claude's models with their prices", async () => {
    const options = await modelOptions(agent("anthropic", "claude-opus-5-5"), defaultSettings());
    expect(options.find((o) => o.id === "claude-sonnet-5-5")?.choice?.price).not.toBeNull();
    expect(options.some((o) => o.id === null)).toBe(false);
  });
});

describe("the CLI's default", () => {
  it("shows as the model it is, whether followed or chosen by name", () => {
    expect(modelLabel(agent("claude-chat", null), defaultSettings(), claudeList)).toBe("Opus 5.5");
    expect(modelLabel(agent("claude-chat", "claude-opus-5-5"), defaultSettings(), claudeList)).toBe("Opus 5.5");
    expect(isCurrent(claudeList[0]!, agent("claude-chat", "claude-opus-5-5"))).toBe(true);
    expect(isCurrent(claudeList[1]!, agent("claude-chat", null))).toBe(false);
  });

  it("reads Default only until the CLI has said which model that is", () => {
    expect(modelLabel(agent("codex-chat", null), defaultSettings())).toBe("Default");
  });

  it("shows a chosen model's id when its name isn't known", () => {
    expect(modelLabel(agent("codex-chat", "gpt-6-luna"), defaultSettings())).toBe("gpt-6-luna");
  });
});
