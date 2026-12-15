import { describe, expect, it } from "vitest";
import { parsePlanProposal } from "./plan-proposal";

describe("parsePlanProposal", () => {
  it("returns none when no plan-proposal fence exists", () => {
    expect(parsePlanProposal("Regular answer with ```ts\nconst x = 1;\n```")).toEqual({
      status: "none",
      displayContent: "Regular answer with ```ts\nconst x = 1;\n```",
    });
  });

  it("extracts plan-proposal fence and removes it from displayContent", () => {
    const raw = [
      "Here is the proposed plan:",
      "",
      "```plan-proposal",
      "### Goal",
      "Add observation masking",
      "```",
      "",
      "Let me know if you want changes.",
    ].join("\n");

    const parsed = parsePlanProposal(raw);
    expect(parsed.status).toBe("ready");
    if (parsed.status !== "ready") return;
    expect(parsed.planMarkdown).toBe("### Goal\nAdd observation masking");
    expect(parsed.displayContent).toContain("Here is the proposed plan:");
    expect(parsed.displayContent).toContain("Let me know if you want changes.");
    expect(parsed.displayContent).not.toContain("Add observation masking");
  });

  it("keeps nested triple-backtick code blocks inside a 4-backtick fence intact", () => {
    const raw = [
      "````plan-proposal",
      "### Steps",
      "1. Run check:",
      "```bash",
      "npm test",
      "```",
      "````",
    ].join("\n");

    const parsed = parsePlanProposal(raw);
    expect(parsed.status).toBe("ready");
    if (parsed.status !== "ready") return;
    expect(parsed.planMarkdown).toContain("```bash\nnpm test\n```");
    expect(parsed.displayContent).toBe("");
  });

  it("returns none for an empty plan-proposal block", () => {
    expect(parsePlanProposal("```plan-proposal\n   \n```").status).toBe("none");
  });
});
