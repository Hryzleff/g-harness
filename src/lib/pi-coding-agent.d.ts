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

  export type ExtensionAPI = {
    on(
      event: "tool_call",
      handler: (event: ToolCallEvent, ctx: ExtensionContext) => unknown,
    ): void;
  };
}
