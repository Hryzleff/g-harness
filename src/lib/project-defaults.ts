import type { ModelConnection, Project, ThinkingLevel } from "./types";

export type ComposerDefaults = {
  connectionId: string;
  modelId: string;
  thinkingLevel: ThinkingLevel;
  executionMode: "readonly" | "manual" | "smart" | "auto";
};

export type ComposerDefaultsInput = {
  project: Project | null | undefined;
  globalConnectionId: string;
  globalModelId: string;
  connections: ModelConnection[];
};

/**
 * The composer state a new chat starts from: the project profile's nullable
 * defaults over the global selection. Pure, so `newChat` and `selectProject`
 * seed exactly the same values and a project's defaults stay visible until the
 * first send.
 */
export function composerDefaultsForProject({
  project,
  globalConnectionId,
  globalModelId,
  connections,
}: ComposerDefaultsInput): ComposerDefaults {
  const connectionId = project?.defaultConnectionId ?? globalConnectionId;
  const connection = connections.find((item) => item.id === connectionId);
  const modelId =
    project?.defaultModelId ??
    (project?.defaultConnectionId
      ? (connection?.defaultModelId ?? connection?.models[0] ?? "")
      : globalModelId);
  return {
    connectionId,
    modelId,
    thinkingLevel: (project?.defaultThinkingLevel ?? "medium") as ThinkingLevel,
    executionMode: (project?.defaultExecutionMode ?? "smart") as ComposerDefaults["executionMode"],
  };
}
