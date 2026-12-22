declare module "@earendil-works/pi-coding-agent" {
  export type ToolCallEvent = {
    toolName: string;
    input?: Record<string, unknown>;
  };

  export type ExtensionContext = {
    ui: {
      confirm(title: string, message: string): Promise<boolean>;
    };
  };

  /** One step of the checklist `update_steps` reports to the host. */
  export type UpdateStepsInput = {
    steps: Array<{
      title: string;
      status: "pending" | "in_progress" | "done" | "failed" | "skipped";
    }>;
  };

  /**
   * A tool pi declares to the model. `parameters` is the JSON Schema shape
   * `typebox` builds; the model's arguments are validated against it before
   * `execute` runs.
   */
  export type ToolDefinition<Input = unknown> = {
    name: string;
    label: string;
    description: string;
    promptSnippet?: string;
    promptGuidelines?: string[];
    parameters: unknown;
    execute(
      toolCallId: string,
      params: Input,
    ): Promise<{
      content: Array<
        | { type: "text"; text: string }
        | { type: "image"; data: string; mimeType: string }
      >;
      details: unknown;
    }>;
  };

  /** One text or image block of a tool result. */
  export type ToolResultContent = { type: string; text?: string };

  export type ContextMessage = {
    role?: string;
    toolName?: string;
    content?: ToolResultContent[] | string;
    [key: string]: unknown;
  };

  export type ContextEvent = {
    type: "context";
    messages: ContextMessage[];
  };

  export type ContextPatch = {
    messages?: ContextMessage[];
  };

  /**
   * A finished tool call. A `tool_result` handler that returns an object patches
   * the result: pi merges the returned fields, so `content` can be extended
   * without dropping `details`/`structuredContent`.
   */
  export type ToolResultEvent = {
    type: "tool_result";
    toolName: string;
    toolCallId: string;
    input: Record<string, unknown>;
    content: ToolResultContent[];
    details?: unknown;
    structuredContent?: unknown;
    isError?: boolean;
  };

  /** What a `tool_result` handler may return: a patch of the finished result. */
  export type ToolResultPatch = {
    content?: ToolResultContent[];
    details?: unknown;
    isError?: boolean;
  };

  /** The user prompt's agent run starts here: once per prompt, not per step. */
  export type AgentStartEvent = { type: "agent_start" };

  /** Execution context passed through `createBashToolDefinition`'s `spawnHook`. */
  export type BashSpawnContext = {
    command: string;
    cwd: string;
    env: Record<string, string | undefined>;
  };

  export type BashToolOptions = {
    commandPrefix?: string;
    shellPath?: string;
    exposeSessionEnvironment?: boolean;
    spawnHook?: (context: BashSpawnContext) => BashSpawnContext;
  };

  export function createBashToolDefinition(
    cwd: string,
    options?: BashToolOptions,
  ): ToolDefinition<{ command: string; timeout?: number }>;

  export type ExtensionAPI = {
    on(
      event: "tool_call",
      handler: (event: ToolCallEvent, ctx: ExtensionContext) => unknown,
    ): void;
    on(
      event: "tool_result",
      handler: (event: ToolResultEvent) => ToolResultPatch | undefined | void,
    ): void;
    on(
      event: "context",
      handler: (event: ContextEvent) => ContextPatch | undefined | void,
    ): void;
    on(event: "agent_start", handler: (event: AgentStartEvent) => void): void;
    registerTool<Input>(tool: ToolDefinition<Input>): void;
  };
}

declare module "typebox" {
  export const Type: {
    Object(
      properties: Record<string, unknown>,
      options?: Record<string, unknown>,
    ): unknown;
    Array(items: unknown, options?: Record<string, unknown>): unknown;
    Union(items: unknown[], options?: Record<string, unknown>): unknown;
    String(options?: Record<string, unknown>): unknown;
    Number(options?: Record<string, unknown>): unknown;
    Literal(value: string): unknown;
    Optional(schema: unknown): unknown;
  };
}
