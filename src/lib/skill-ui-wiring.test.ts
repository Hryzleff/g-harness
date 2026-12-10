import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

function source(relative: string): string {
  return readFileSync(fileURLToPath(new URL(relative, import.meta.url)), "utf8");
}

const projectView = source("../components/project/project-settings-view.tsx");
const editor = source("../components/panels/skill-editor.tsx");

describe("project skill creation wiring", () => {
  it("offers a create action and reloads the project after a skill is saved", () => {
    expect(projectView).toContain('t("project.skills.new")');
    expect(projectView).toContain("await refreshProjectContext(project.id)");
    expect(projectView).toContain("await refreshSlashCommands()");
  });

  it("enables a newly created project skill in that project", () => {
    expect(editor).toContain("toggleProjectSkill(projectId, created.id, true)");
    expect(editor).toContain('t("skills.editor.enableProject")');
  });
});
