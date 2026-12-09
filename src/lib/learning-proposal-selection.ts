import type { LearningProposal, LearningProposalItem } from "./types";

export type LearningScope = "global" | "project";

export type LearningSelection = {
  selected: boolean;
  scope: LearningScope;
};

export function learningScopeOf(kind: LearningProposalItem["kind"]): LearningScope {
  return kind.startsWith("global_") ? "global" : "project";
}

export function retargetLearningKind(
  kind: LearningProposalItem["kind"],
  scope: LearningScope,
): LearningProposalItem["kind"] {
  const suffix = kind.replace(/^(global|project)_/, "");
  return `${scope}_${suffix}` as LearningProposalItem["kind"];
}

export function defaultLearningSelections(
  items: LearningProposalItem[],
): LearningSelection[] {
  return items.map((item) => ({
    selected: true,
    scope: learningScopeOf(item.kind),
  }));
}

export function selectedCount(selections: LearningSelection[]): number {
  return selections.filter((selection) => selection.selected).length;
}

export function buildSelectedProposalJson(
  proposal: LearningProposal,
  selections: LearningSelection[],
): string | null {
  const items = proposal.items.flatMap((item, index) => {
    const selection = selections[index];
    if (!selection?.selected) return [];
    return [
      {
        ...item,
        kind: retargetLearningKind(item.kind, selection.scope),
      },
    ];
  });
  if (items.length === 0) return null;
  return JSON.stringify({
    ...proposal,
    items,
  });
}
