import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import {
  BuiltinActionType,
  createParser,
  createStreamingParser,
  type ActionEvent,
} from "@openuidev/react-lang";
import { describe, expect, it } from "vitest";
import {
  extractFormValues,
  formatOpenUiActionMessage,
  resolveOpenUiUrl,
} from "./actions";
import { buildOpenUiSkillMarkdown, openuiLibrary } from "./catalog";

describe("OpenUI action contract", () => {
  it("formats @ToAssistant with unwrapped form state and structured context", () => {
    const event: ActionEvent = {
      type: BuiltinActionType.ContinueConversation,
      humanFriendlyMessage: "Generate quarterly report",
      formName: "report_params",
      formState: {
        $activeTab: "summary",
        report_params: {
          period: { value: "Last 30 days", componentType: "Field" },
          include_drafts: { value: false, componentType: "Field" },
          notes: { value: "   ", componentType: "Field" },
        },
      },
      params: {
        context: { region: "EMEA", priority: 1 },
      },
    };

    const message = formatOpenUiActionMessage(event);
    expect(message).toContain("Generate quarterly report");
    expect(message).toContain("period: Last 30 days");
    expect(message).toContain("include_drafts: false");
    expect(message).toContain("region: EMEA");
    expect(message).toContain("priority: 1");
    expect(message).not.toContain("notes");
    expect(message).not.toContain("$activeTab");
    expect(message).not.toContain("```");
    expect(message).not.toContain("**");
  });

  it("extracts nested form fields when formName is omitted and ignores $variables", () => {
    const values = extractFormValues({
      $open: true,
      filters: {
        owner: { value: "Alice", componentType: "Field" },
      },
    });
    expect(values).toEqual({ owner: "Alice" });
  });

  it("returns null for non-conversation actions", () => {
    const event: ActionEvent = {
      type: BuiltinActionType.OpenUrl,
      humanFriendlyMessage: "Open docs",
      params: { url: "https://example.com" },
    };
    expect(formatOpenUiActionMessage(event)).toBeNull();
  });

  it("enforces strict safe URL allowlist for @OpenUrl", () => {
    const makeEvent = (url: string): ActionEvent => ({
      type: BuiltinActionType.OpenUrl,
      humanFriendlyMessage: "Open",
      params: { url },
    });

    expect(resolveOpenUiUrl(makeEvent("https://example.com/report"))).toBe(
      "https://example.com/report",
    );
    expect(resolveOpenUiUrl(makeEvent("mailto:team@example.com"))).toBe(
      "mailto:team@example.com",
    );
    expect(resolveOpenUiUrl(makeEvent("javascript:alert(1)"))).toBeNull();
    expect(resolveOpenUiUrl(makeEvent("java\nscript:alert(1)"))).toBeNull();
    expect(resolveOpenUiUrl(makeEvent("file:///C:/Windows/win.ini"))).toBeNull();
    expect(resolveOpenUiUrl(makeEvent("data:text/html,<script>alert(1)</script>"))).toBeNull();
  });
});

describe("OpenUI library parser and streaming", () => {
  it("parses KPI summary + table + actions cleanly", () => {
    const parser = createParser(openuiLibrary.toJSONSchema(), "Card");
    const result = parser.parse(`
root = Card([kpis, tbl, actions], "Quarterly Summary", "Q4 breakdown")
kpis = Stack([rev, margin], "horizontal", "md")
rev = Metric("Revenue", "$1.42M", "+14% QoQ", "success")
margin = Metric("Gross Margin", "68.4%", "+1.2 pp", "success")
tbl = Table(["Region", "Orders"], [["EMEA", 412], ["APAC", 289]])
actions = Stack([btn], "horizontal", "sm")
btn = Button("Drill down", @ToAssistant("Show EMEA breakdown", { region: "EMEA" }), "default")
`);

    expect(result.root).toBeTruthy();
    expect(result.root?.typeName).toBe("Card");
    expect(result.meta.errors).toHaveLength(0);
  });

  it("streams partial programs progressively without crashing", () => {
    const sp = createStreamingParser(openuiLibrary.toJSONSchema(), "Card");
    const partial = sp.set('root = Card([tbl], "Live Report", "Streaming...")\ntbl = Table(["Col"], [["Val');
    expect(partial.root).toBeTruthy();
    expect(partial.root?.typeName).toBe("Card");

    const done = sp.set(
      'root = Card([tbl], "Live Report", "Streaming...")\ntbl = Table(["Col"], [["Value"]])\n',
      true,
    );
    expect(done.root).toBeTruthy();
    expect(done.meta.errors).toHaveLength(0);
  });
});

describe("Interactive UI built-in SKILL.md sync", () => {
  it("matches the committed SKILL.md resource and omits unsafe tool-call primitives", () => {
    const generated = buildOpenUiSkillMarkdown().replace(/\r\n/g, "\n");
    expect(generated).toMatch(/^---\nname: Interactive UI\ndescription: /);
    for (const component of [
      "Card",
      "Stack",
      "Text",
      "Badge",
      "Metric",
      "Callout",
      "Table",
      "Form",
      "Field",
      "Button",
    ]) {
      expect(generated).toContain(component);
    }
    expect(generated).toContain("```openui");
    expect(generated).not.toContain("Query(");
    expect(generated).not.toContain("Mutation(");

    const skillPath = resolve(
      process.cwd(),
      "src-tauri/resources/skills/interactive-ui/SKILL.md",
    );
    const committed = readFileSync(skillPath, "utf8").replace(/\r\n/g, "\n");
    expect(committed).toBe(generated);
  });
});
