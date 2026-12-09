import { describe, expect, it } from "vitest";
import { parseLearningProposal } from "./learning-proposal";

const NESTED_SKILL = [
  "# Release skill",
  "",
  "```bash",
  "npm.cmd run build",
  "npm.cmd test",
  "```",
  "",
  "```html",
  '<button data-testid="ship">Ship</button>',
  "```",
  "",
  "```json",
  '{"gate":"release"}',
  "```",
].join("\n");

function proposalJson(
  items: Array<Record<string, unknown>> = [
    {
      kind: "global_skill",
      operation: "create",
      slug: "release-skill",
      name: "Release Skill",
      description: "Runs the real gates",
      content: NESTED_SKILL,
      rationale: "the release check repeated in the live session",
      validation: "the next prompt lists the skill",
    },
  ],
): string {
  return JSON.stringify(
    {
      version: 1,
      summary: "Store the verified release lesson",
      items,
    },
    null,
    2,
  );
}

function fenced(body: string, ticks = 3): string {
  const fence = "`".repeat(ticks);
  return ["Review complete.", "", `${fence}learning-proposal`, body, fence, ""].join("\n");
}

describe("parseLearningProposal", () => {
  it("keeps nested bash, html and json fences inside the proposal JSON", () => {
    const json = proposalJson();
    const result = parseLearningProposal(fenced(json));

    expect(result.status).toBe("valid");
    if (result.status !== "valid") return;
    expect(result.json).toBe(json);
    expect(result.proposal.items).toHaveLength(1);
    expect(result.proposal.items[0].content).toContain("```bash");
    expect(result.proposal.items[0].content).toContain("```html");
    expect(result.proposal.items[0].content).toContain("```json");
    expect(result.displayContent).toContain("Review complete.");
    expect(result.displayContent).not.toContain("learning-proposal");
    expect(result.displayContent).not.toContain('"version"');
    expect(result.displayContent).not.toContain("```bash");
  });

  it("accepts a four-backtick outer fence without closing on nested triple fences", () => {
    const json = proposalJson();
    const result = parseLearningProposal(fenced(json, 4));

    expect(result.status).toBe("valid");
    if (result.status !== "valid") return;
    expect(result.json).toBe(json);
    expect(result.proposal.items[0].content).toContain("```bash");
    expect(result.displayContent).not.toContain("learning-proposal");
  });

  it("accepts two global_rule append items in one proposal", () => {
    const json = proposalJson([
      {
        kind: "global_rule",
        operation: "append",
        content: "Always name the source.",
        rationale: "the user corrected an unsourced claim",
        validation: "the next prompt contains the rule",
      },
      {
        kind: "global_rule",
        operation: "append",
        content: "Run the release gate after a proposal.",
        rationale: "the release gate was skipped twice",
        validation: "the next prompt contains both rules",
      },
    ]);
    const result = parseLearningProposal(fenced(json));

    expect(result.status).toBe("valid");
    if (result.status !== "valid") return;
    expect(result.proposal.items).toHaveLength(2);
    expect(result.proposal.items.every((item) => item.kind === "global_rule")).toBe(true);
    expect(result.proposal.items.every((item) => item.operation === "append")).toBe(true);
  });

  it("removes a broken learning-proposal block instead of leaking torn JSON", () => {
    const broken = [
      '{"version":1,"summary":"broken","items":[{"kind":"global_skill","content":"```bash',
      "npm.cmd test",
      "```",
    ].join("\\n");
    const content = [
      "Review complete.",
      "",
      "```learning-proposal",
      broken,
      "```",
      "",
      "Afterword.",
    ].join("\n");
    const result = parseLearningProposal(content);

    expect(result.status).toBe("invalid");
    if (result.status !== "invalid") return;
    expect(result.error.length).toBeGreaterThan(0);
    expect(result.source).toContain("learning-proposal");
    expect(result.displayContent).toContain("Review complete.");
    expect(result.displayContent).toContain("Afterword.");
    expect(result.displayContent).not.toContain("learning-proposal");
    expect(result.displayContent).not.toContain('"version"');
    expect(result.displayContent).not.toContain("```bash");
    expect(result.displayContent).not.toContain("npm.cmd test");
  });

  it("returns none and the untouched content when no proposal exists", () => {
    const result = parseLearningProposal("Plain answer with ```bash\nls\n```.");

    expect(result.status).toBe("none");
    expect(result.displayContent).toBe("Plain answer with ```bash\nls\n```.");
  });
});
