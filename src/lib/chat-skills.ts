import type { Skill } from "./types";

export type ProjectSkillFilter = "all" | "active" | "global" | "project" | "repo";

/** A scoped list filter. Repo rows get their own chip instead of vanishing. */
export function skillMatchesFilter(
  skill: Skill,
  filter: ProjectSkillFilter,
  enabledIds: ReadonlySet<string>,
): boolean {
  if (filter === "all") return true;
  if (filter === "active") return enabledIds.has(skill.id);
  return skill.scope === filter;
}

/**
 * The skills a chat profile can use. A project chat takes the whole project
 * list: global rows plus project and repo rows belonging to that project. A
 * chat without a project takes global rows only.
 *
 * Enablement is resolved by the caller: project chats pass
 * `project.enabledSkillIds` (derived from `listSkills(projectId)`), global
 * chats use each row's own `enabled` flag.
 */
export function skillsForChat(skills: Skill[], projectId: string | null): Skill[] {
  return skills.filter(
    (skill) =>
      skill.scope === "global" || (projectId !== null && skill.projectId === projectId),
  );
}

/**
 * Counts active skills. Project chats pass the project's enabled ids because a
 * global row's own `enabled` flag describes global enablement, not the
 * project's. Without an id list, each row's `enabled` flag is authoritative.
 */
export function activeSkillCount(
  skills: Skill[],
  enabledIds?: Iterable<string> | null,
): number {
  if (enabledIds == null) return skills.filter((skill) => skill.enabled).length;
  const enabled = new Set(enabledIds);
  return skills.filter((skill) => enabled.has(skill.id)).length;
}
