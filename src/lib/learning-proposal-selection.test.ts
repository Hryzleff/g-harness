import { describe, expect, it } from "vitest";
import type { LearningProposal } from "./types";
import {
  buildSelectedProposalJson,
  defaultLearningSelections,
  learningScopeOf,
  retargetLearningKind,
  selectedCount,
} from "./learning-proposal-selection";

const proposal: LearningProposal = {
  version: 1,
  summary: "Keep the durable lessons",
  items: [
    {
      kind: "global_rule",
      operation: "append",
      content: "Always name the source.",
      rationale: "the user corrected an unsourced claim",
      validation: "the next prompt contains the rule",
    },
    {
      kind: "project_skill",
      operation: "create",
      slug: "release-check",
      name: "Release Check",
      content: "# Release\n\nRun the gates.",
      rationale: "the check repeated",
      validation: "the next prompt lists the skill",
    },
    {
      kind: "project_prompt",
      operation: "create",
      slug: "audit",
      content: "Audit the repo.",
      rationale: "the review repeated",
      validation: "the prompt is listed",
    },
  ],
};

describe("learning proposal selection", () => {
  it("keeps only selected items and applies the chosen scope", () => {
    const selections = [
      { selected: true, scope: "project" as const },
      { selected: false, scope: "global" as const },
      { selected: true, scope: "global" as const },
    ];
    const json = buildSelectedProposalJson(proposal, selections);
    expect(json).not.toBeNull();
    const filtered = JSON.parse(json!) as LearningProposal;

    expect(filtered.summary).toBe(proposal.summary);
    expect(filtered.items).toHaveLength(2);
    expect(filtered.items[0]).toMatchObject({
      kind: "project_rule",
      content: "Always name the source.",
    });
    expect(filtered.items[1]).toMatchObject({
      kind: "global_prompt",
      slug: "audit",
      content: "Audit the repo.",
    });
  });

  it("maps every kind between global and project", () => {
    expect(retargetLearningKind("global_rule", "project")).toBe("project_rule");
    expect(retargetLearningKind("project_rule", "global")).toBe("global_rule");
    expect(retargetLearningKind("global_skill", "project")).toBe("project_skill");
    expect(retargetLearningKind("project_skill", "global")).toBe("global_skill");
    expect(retargetLearningKind("global_prompt", "project")).toBe("project_prompt");
    expect(retargetLearningKind("project_prompt", "global")).toBe("global_prompt");
  });

  it("defaults every item to selected with its original scope", () => {
    const selections = defaultLearningSelections(proposal.items);
    expect(selections).toEqual([
      { selected: true, scope: "global" },
      { selected: true, scope: "project" },
      { selected: true, scope: "project" },
    ]);
    expect(learningScopeOf("global_skill")).toBe("global");
    expect(learningScopeOf("project_rule")).toBe("project");
    expect(selectedCount(selections)).toBe(3);
  });

  it("returns null when nothing is selected", () => {
    const selections = defaultLearningSelections(proposal.items).map((selection) => ({
      ...selection,
      selected: false,
    }));
    expect(selectedCount(selections)).toBe(0);
    expect(buildSelectedProposalJson(proposal, selections)).toBeNull();
  });
});
