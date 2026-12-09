import { describe, expect, it } from "vitest";
import type { ModelConnection, Project } from "./types";
import { composerDefaultsForProject } from "./project-defaults";

function projectRow(overrides: Partial<Project> = {}): Project {
  return {
    id: "p1",
    name: "Project",
    description: "",
    folders: [],
    mcpIds: [],
    enabledSkillIds: [],
    rulesMarkdown: "",
    rulesTokenBudget: 0,
    customizationsTokenBudget: 0,
    inheritGlobalRules: true,
    disabledRuleFiles: [],
    defaultConnectionId: null,
    defaultModelId: null,
    defaultThinkingLevel: null,
    defaultExecutionMode: null,
    builtinOverrides: {},
    sortOrder: 0,
    chatCount: 0,
    createdAt: "2026-12-09T00:00:00.000Z",
    updatedAt: "2026-12-09T00:00:00.000Z",
    ...overrides,
  };
}

function connectionRow(overrides: Partial<ModelConnection> = {}): ModelConnection {
  return {
    id: "c1",
    name: "Global",
    provider: "custom",
    protocol: "openai-completions",
    baseUrl: "http://localhost",
    apiKey: "",
    apiKeySet: false,
    models: ["global-model"],
    defaultModelId: "global-model",
    modelMetadata: {},
    createdAt: "2026-12-09T00:00:00.000Z",
    updatedAt: "2026-12-09T00:00:00.000Z",
    ...overrides,
  };
}

const global = {
  globalConnectionId: "c1",
  globalModelId: "global-model",
};

const connections = [
  connectionRow(),
  connectionRow({
    id: "c2",
    name: "Project",
    models: ["project-default", "project-first"],
    defaultModelId: "project-default",
  }),
];

describe("composer defaults for a project", () => {
  it("uses every project profile default when the project sets them", () => {
    const defaults = composerDefaultsForProject({
      project: projectRow({
        defaultConnectionId: "c2",
        defaultModelId: "project-first",
        defaultThinkingLevel: "high",
        defaultExecutionMode: "auto",
      }),
      ...global,
      connections,
    });

    expect(defaults).toEqual({
      connectionId: "c2",
      modelId: "project-first",
      thinkingLevel: "high",
      executionMode: "auto",
    });
  });

  it("falls back to the global connection, model, and built-in levels for null defaults", () => {
    const defaults = composerDefaultsForProject({
      project: projectRow(),
      ...global,
      connections,
    });

    expect(defaults).toEqual({
      connectionId: "c1",
      modelId: "global-model",
      thinkingLevel: "medium",
      executionMode: "smart",
    });
  });

  it("uses the project connection's default model when the project sets only a connection", () => {
    const defaults = composerDefaultsForProject({
      project: projectRow({ defaultConnectionId: "c2" }),
      ...global,
      connections,
    });

    expect(defaults).toEqual({
      connectionId: "c2",
      modelId: "project-default",
      thinkingLevel: "medium",
      executionMode: "smart",
    });
  });

  it("uses the project connection's first model when it has no default model", () => {
    const defaults = composerDefaultsForProject({
      project: projectRow({ defaultConnectionId: "c3" }),
      ...global,
      connections: [
        ...connections,
        connectionRow({
          id: "c3",
          name: "No default",
          models: ["first-model", "second-model"],
          defaultModelId: null,
        }),
      ],
    });

    expect(defaults).toEqual({
      connectionId: "c3",
      modelId: "first-model",
      thinkingLevel: "medium",
      executionMode: "smart",
    });
  });

  it("honors a project model on the global connection when the project sets no connection", () => {
    const defaults = composerDefaultsForProject({
      project: projectRow({ defaultModelId: "project-first" }),
      ...global,
      connections,
    });

    expect(defaults).toEqual({
      connectionId: "c1",
      modelId: "project-first",
      thinkingLevel: "medium",
      executionMode: "smart",
    });
  });

  it("does not silently fall back to the global model for an empty project connection", () => {
    const defaults = composerDefaultsForProject({
      project: projectRow({ defaultConnectionId: "missing" }),
      ...global,
      connections,
    });

    expect(defaults).toEqual({
      connectionId: "missing",
      modelId: "",
      thinkingLevel: "medium",
      executionMode: "smart",
    });
  });

  it("uses the global defaults when there is no project", () => {
    const defaults = composerDefaultsForProject({
      project: null,
      ...global,
      connections,
    });

    expect(defaults).toEqual({
      connectionId: "c1",
      modelId: "global-model",
      thinkingLevel: "medium",
      executionMode: "smart",
    });
  });
});
