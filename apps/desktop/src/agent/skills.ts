// SPDX-License-Identifier: AGPL-3.0-only
// The message an agent gets carries the skill's steps, so every agent
// follows it the same way, whatever runs it.

import { z } from "zod";
import { run } from "../engine";

const SkillSchema = z.object({
  name: z.string(),
  description: z.string(),
  scope: z.enum(["personal", "project", "builtin"]),
  path: z.string(),
  body: z.string().nullish(),
});
export type Skill = z.infer<typeof SkillSchema>;

/** DenkoCut's built-in skills are the agent's reading, not the person's to pick. */
export async function listSkills(project: string): Promise<Skill[]> {
  const { skills } = z.object({ skills: z.array(SkillSchema) }).parse(await run("skill", { project, action: "list" }));
  return skills.filter((s) => s.scope !== "builtin");
}

export async function skillSteps(project: string, name: string): Promise<string> {
  return SkillSchema.parse(await run("skill", { project, action: "show", name })).body ?? "";
}

export function slashQuery(text: string): string | null {
  const m = /^\/([a-z0-9-]*)$/.exec(text);
  return m ? m[1]! : null;
}

export function slashSkill(text: string): { name: string; rest: string } | null {
  const m = /^\/([a-z0-9][a-z0-9-]*)(?:\s+([\s\S]*))?$/.exec(text.trim());
  return m ? { name: m[1]!, rest: (m[2] ?? "").trim() } : null;
}

/** Prefix matches first, then those that contain the query. */
export function matching(skills: Skill[], query: string): Skill[] {
  const starts = skills.filter((s) => s.name.startsWith(query));
  return [...starts, ...skills.filter((s) => !s.name.startsWith(query) && s.name.includes(query))];
}

export function withSkill(name: string, steps: string, rest: string): string {
  return `Follow my skill "${name}":\n\n${steps}${rest ? `\n\n${rest}` : ""}`;
}
