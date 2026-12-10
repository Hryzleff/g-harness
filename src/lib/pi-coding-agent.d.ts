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
      content: Array<{ type: "text"; text: string }>;
      details: unknown;
    }>;
  };

  export type ExtensionAPI = {
    on(
      event: "tool_call",
      handler: (event: ToolCallEvent, ctx: ExtensionContext) => unknown,
    ): void;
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
    Literal(value: string): unknown;
    Optional(schema: unknown): unknown;
  };
}
