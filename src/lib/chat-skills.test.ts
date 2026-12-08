import { describe, expect, it } from "vitest";
import { activeSkillCount, skillsForChat } from "./chat-skills";
import type { Skill } from "./types";

function skill(overrides: Partial<Skill> & Pick<Skill, "id">): Skill {
  return {
    slug: overrides.id,
    name: overrides.id,
    description: "",
    instructions: "",
    scope: "global",
    projectId: null,
    tokenEstimate: 0,
    enabled: false,
    path: null,
    modifiedAt: null,
    ...overrides,
  };
}

const skills: Skill[] = [
  skill({ id: "global:alpha", slug: "alpha", enabled: true }),
  skill({ id: "global:beta", slug: "beta", enabled: false }),
  skill({
    id: "project:p1:gamma",
    slug: "gamma",
    scope: "project",
    projectId: "p1",
    enabled: true,
  }),
  skill({
    id: "project:p2:delta",
    slug: "delta",
    scope: "project",
    projectId: "p2",
    enabled: true,
  }),
  skill({ id: "repo:p1-tools", slug: "p1-tools", scope: "repo", projectId: "p1" }),
  skill({ id: "repo:p2-tools", slug: "p2-tools", scope: "repo", projectId: "p2" }),
];

describe("skillsForChat", () => {
  it("keeps only global skills for a chat without a project", () => {
    expect(skillsForChat(skills, null).map((item) => item.id)).toEqual([
      "global:alpha",
      "global:beta",
    ]);
  });

  it("includes global, project, and repo rows of the active project", () => {
    expect(skillsForChat(skills, "p1").map((item) => item.id)).toEqual([
      "global:alpha",
      "global:beta",
      "project:p1:gamma",
      "repo:p1-tools",
    ]);
  });
});

describe("activeSkillCount", () => {
  it("counts enabled global rows by their own flag", () => {
    expect(activeSkillCount(skillsForChat(skills, null))).toBe(1);
  });

  it("counts project rows by the project's authoritative enabled ids", () => {
    const visible = skillsForChat(skills, "p1");

    // `global:beta` is disabled globally but enabled for p1; `global:alpha` is
    // enabled globally but not for p1. The project's ids decide both.
    expect(activeSkillCount(visible, ["global:beta", "repo:p1-tools"])).toBe(2);
    expect(activeSkillCount(visible, [])).toBe(0);
  });
});
