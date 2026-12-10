import {
  FormNameContext,
  FormValidationContext,
  action,
  createLibrary,
  defineComponent,
  generateSystemPrompt,
  parseStructuredRules,
  useCreateFormValidation,
  useFormName,
  useFormValidation,
  useGetFieldValue,
  useIsStreaming,
  useSetDefaultValue,
  useSetFieldValue,
  useTriggerAction,
  type PromptOptions,
} from "@openuidev/react-lang";
import { AlertTriangle, CheckCircle2, Info, XCircle } from "lucide-react";
import { createContext, useContext, useEffect, useId, useMemo, useRef } from "react";
import { z } from "zod/v4";
import { Badge as UiBadge } from "@/components/reui/badge";
import { DataGrid } from "@/components/reui/data-grid";
import { Button as UiButton } from "@/components/ui/button";
import { Input as UiInput, Textarea as UiTextarea } from "@/components/ui/input";
import { cn } from "@/lib/utils";

const childSchema = z.any();
const childrenSchema = z.array(childSchema);

/**
 * Tracks whether a `Card` sits inside another `Card`. The top-level root `Card`
 * lives inside `OpenUiBlock`'s framed surface and stays borderless to avoid a
 * box-in-a-box double border; nested cards render their own subtle border.
 */
const NestedCardContext = createContext(false);

const Card = defineComponent({
  name: "Card",
  description: "Root or nested container with optional title and subtitle",
  props: z.object({
    children: childrenSchema,
    title: z.string().optional(),
    subtitle: z.string().optional(),
  }),
  component: ({ props, renderNode }) => {
    const nested = useContext(NestedCardContext);
    return (
      <NestedCardContext.Provider value={true}>
        <section
          className={cn(
            "text-foreground",
            nested && "rounded-lg border border-border bg-card/70 p-4 shadow-xs",
          )}
        >
          {props.title || props.subtitle ? (
            <header className="mb-3 space-y-0.5">
              {props.title ? (
                <h3 className="text-[0.9375rem] font-semibold leading-snug text-foreground">
                  {props.title}
                </h3>
              ) : null}
              {props.subtitle ? (
                <p className="text-[0.8125rem] leading-relaxed text-muted-foreground">
                  {props.subtitle}
                </p>
              ) : null}
            </header>
          ) : null}
          <div className="space-y-3">{renderNode(props.children)}</div>
        </section>
      </NestedCardContext.Provider>
    );
  },
});

const Stack = defineComponent({
  name: "Stack",
  description: "Arranges child components vertically or horizontally with consistent spacing",
  props: z.object({
    children: childrenSchema,
    direction: z.enum(["vertical", "horizontal"]).optional(),
    gap: z.enum(["sm", "md", "lg"]).optional(),
  }),
  component: ({ props, renderNode }) => {
    const horizontal = props.direction === "horizontal";
    const gapClass =
      props.gap === "sm" ? "gap-2" : props.gap === "lg" ? "gap-4" : "gap-3";
    return (
      <div
        className={cn(
          "flex",
          horizontal ? "flex-row flex-wrap items-stretch" : "flex-col",
          gapClass,
        )}
      >
        {renderNode(props.children)}
      </div>
    );
  },
});

const Text = defineComponent({
  name: "Text",
  description: "Displays text content in body, muted, heading, or monospace code style",
  props: z.object({
    content: z.string(),
    variant: z.enum(["body", "muted", "heading", "code"]).optional(),
  }),
  component: ({ props }) => {
    if (props.variant === "heading") {
      return (
        <h4 className="text-sm font-semibold leading-snug text-foreground">
          {props.content}
        </h4>
      );
    }
    if (props.variant === "code") {
      return (
        <pre className="overflow-x-auto rounded-md border border-border/70 bg-code px-2.5 py-2 font-mono text-[0.8125rem] leading-relaxed text-foreground">
          <code>{props.content}</code>
        </pre>
      );
    }
    return (
      <p
        className={cn(
          "whitespace-pre-wrap break-words text-sm leading-relaxed",
          props.variant === "muted" ? "text-muted-foreground" : "text-foreground",
        )}
      >
        {props.content}
      </p>
    );
  },
});

const Badge = defineComponent({
  name: "Badge",
  description: "Compact status pill or label",
  props: z.object({
    label: z.string(),
    variant: z
      .enum(["default", "secondary", "outline", "success", "warning", "info", "destructive"])
      .optional(),
  }),
  component: ({ props }) => (
    <UiBadge variant={props.variant ?? "secondary"} size="sm">
      {props.label}
    </UiBadge>
  ),
});

const Metric = defineComponent({
  name: "Metric",
  description: "Single KPI tile with label, prominent value, and optional delta",
  props: z.object({
    label: z.string(),
    value: z.union([z.string(), z.number()]),
    delta: z.string().optional(),
    tone: z.enum(["default", "success", "warning", "destructive"]).optional(),
  }),
  component: ({ props }) => {
    const deltaClass =
      props.tone === "success"
        ? "text-success"
        : props.tone === "warning"
          ? "text-warning"
          : props.tone === "destructive"
            ? "text-destructive"
            : "text-muted-foreground";
    return (
      <div className="min-w-[9.5rem] flex-1 rounded-md border border-border/80 bg-background/60 px-3 py-2.5">
        <div className="text-xs text-muted-foreground">{props.label}</div>
        <div className="mt-1 text-lg font-semibold tabular-nums leading-tight text-foreground">
          {String(props.value)}
        </div>
        {props.delta ? (
          <div className={cn("mt-0.5 text-xs font-medium", deltaClass)}>{props.delta}</div>
        ) : null}
      </div>
    );
  },
});

const Callout = defineComponent({
  name: "Callout",
  description: "Highlighted notice, warning, success, or error message",
  props: z.object({
    title: z.string(),
    description: z.string().optional(),
    variant: z.enum(["info", "success", "warning", "destructive"]).optional(),
  }),
  component: ({ props }) => {
    const variant = props.variant ?? "info";
    const styles: Record<typeof variant, { box: string; icon: typeof Info }> = {
      info: {
        box: "border-info/30 bg-info/10 text-foreground",
        icon: Info,
      },
      success: {
        box: "border-success/30 bg-success/10 text-foreground",
        icon: CheckCircle2,
      },
      warning: {
        box: "border-warning/30 bg-warning/10 text-foreground",
        icon: AlertTriangle,
      },
      destructive: {
        box: "border-destructive/30 bg-destructive/10 text-destructive",
        icon: XCircle,
      },
    };
    const Icon = styles[variant].icon;
    return (
      <div className={cn("flex items-start gap-2.5 rounded-md border px-3 py-2.5", styles[variant].box)}>
        <Icon className="mt-0.5 size-4 shrink-0" />
        <div className="min-w-0 space-y-0.5">
          <div className="text-sm font-medium leading-snug">{props.title}</div>
          {props.description ? (
            <p className="text-[0.8125rem] leading-relaxed text-muted-foreground">
              {props.description}
            </p>
          ) : null}
        </div>
      </div>
    );
  },
});

const Table = defineComponent({
  name: "Table",
  description: "Interactive sortable and filterable data table",
  props: z.object({
    columns: z.array(z.string()),
    rows: z.array(z.array(z.union([z.string(), z.number(), z.boolean(), z.null()]))),
    maxHeight: z.number().optional(),
  }),
  component: ({ props }) => (
    <DataGrid
      columns={props.columns}
      rows={props.rows}
      maxHeight={props.maxHeight ?? 320}
      compact
    />
  ),
});

const Form = defineComponent({
  name: "Form",
  description: "Named form container that collects Field values and validates them on submit",
  props: z.object({
    name: z.string(),
    children: childrenSchema,
  }),
  component: ({ props, renderNode }) => {
    const validation = useCreateFormValidation();
    return (
      <FormNameContext.Provider value={props.name}>
        <FormValidationContext.Provider value={validation}>
          <form
            className="space-y-3"
            onSubmit={(event) => {
              event.preventDefault();
            }}
          >
            {renderNode(props.children)}
          </form>
        </FormValidationContext.Provider>
      </FormNameContext.Provider>
    );
  },
});

const Field = defineComponent({
  name: "Field",
  description:
    "Interactive form input supporting text, textarea, select, or checkbox with optional validation rules",
  props: z.object({
    name: z.string(),
    label: z.string(),
    type: z.enum(["text", "textarea", "select", "checkbox"]).optional(),
    placeholder: z.string().optional(),
    options: z.array(z.string()).optional(),
    defaultValue: z.union([z.string(), z.boolean()]).optional(),
    rules: z.record(z.string(), z.union([z.boolean(), z.number(), z.string()])).optional(),
  }),
  component: ({ props }) => {
    const id = useId();
    const formName = useFormName();
    const getFieldValue = useGetFieldValue();
    const setFieldValue = useSetFieldValue();
    const formValidation = useFormValidation();
    const streaming = useIsStreaming();

    const fieldType = props.type ?? "text";
    const storedValue = getFieldValue(formName, props.name);
    const defaultValue =
      props.defaultValue !== undefined
        ? props.defaultValue
        : fieldType === "checkbox"
          ? false
          : fieldType === "select"
            ? (props.options?.[0] ?? "")
            : "";

    useSetDefaultValue({
      formName,
      componentType: "Field",
      name: props.name,
      existingValue: storedValue,
      defaultValue,
    });

    const currentValue = storedValue !== undefined ? storedValue : defaultValue;
    const valueRef = useRef(currentValue);
    valueRef.current = currentValue;

    const parsedRules = useMemo(() => parseStructuredRules(props.rules), [props.rules]);
    const error = formValidation?.getFieldError(props.name);

    useEffect(() => {
      if (!formValidation || parsedRules.length === 0) return;
      formValidation.registerField(props.name, parsedRules, () => valueRef.current);
      return () => {
        formValidation.unregisterField(props.name);
      };
    }, [formValidation, props.name, parsedRules]);

    const onValueChange = (next: string | boolean) => {
      setFieldValue(formName, "Field", props.name, next, false);
      if (error) {
        formValidation?.clearFieldError(props.name);
      }
    };

    const onBlurValidate = () => {
      if (parsedRules.length > 0) {
        formValidation?.validateField(props.name, valueRef.current, parsedRules);
      }
    };

    if (fieldType === "checkbox") {
      return (
        <div className="space-y-1">
          <label
            htmlFor={id}
            className="flex cursor-pointer items-center gap-2 text-sm text-foreground"
          >
            <input
              id={id}
              type="checkbox"
              checked={Boolean(currentValue)}
              disabled={streaming}
              onChange={(event) => onValueChange(event.target.checked)}
              onBlur={onBlurValidate}
              className="size-4 rounded border-border accent-primary"
            />
            <span>{props.label}</span>
          </label>
          {error ? <p className="text-xs text-destructive">{error}</p> : null}
        </div>
      );
    }

    return (
      <div className="space-y-1.5">
        <label htmlFor={id} className="block text-[0.8125rem] font-medium text-foreground">
          {props.label}
        </label>
        {fieldType === "textarea" ? (
          <UiTextarea
            id={id}
            rows={3}
            value={String(currentValue ?? "")}
            placeholder={props.placeholder}
            disabled={streaming}
            onChange={(event) => onValueChange(event.target.value)}
            onBlur={onBlurValidate}
            className="bg-background/70"
          />
        ) : fieldType === "select" ? (
          <select
            id={id}
            value={String(currentValue ?? "")}
            disabled={streaming}
            onChange={(event) => onValueChange(event.target.value)}
            onBlur={onBlurValidate}
            className="h-9 w-full rounded-md border border-border bg-background/70 px-2.5 text-sm text-foreground outline-none transition-colors focus-visible:border-ring/70 focus-visible:ring-2 focus-visible:ring-ring/30 disabled:opacity-50"
          >
            {(props.options ?? []).map((option) => (
              <option
                key={option}
                value={option}
                className="bg-popover text-popover-foreground"
              >
                {option}
              </option>
            ))}
          </select>
        ) : (
          <UiInput
            id={id}
            type="text"
            value={String(currentValue ?? "")}
            placeholder={props.placeholder}
            disabled={streaming}
            onChange={(event) => onValueChange(event.target.value)}
            onBlur={onBlurValidate}
            className="bg-background/70"
          />
        )}
        {error ? <p className="text-xs text-destructive">{error}</p> : null}
      </div>
    );
  },
});

const Button = defineComponent({
  name: "Button",
  description:
    "Interactive button that triggers @ToAssistant, @OpenUrl, @Set, @Reset, or submits a parent Form",
  props: z.object({
    label: z.string(),
    action: action().optional(),
    variant: z.enum(["default", "secondary", "outline", "ghost", "destructive"]).optional(),
    submit: z.boolean().optional(),
  }),
  component: ({ props }) => {
    const triggerAction = useTriggerAction();
    const formName = useFormName();
    const formValidation = useFormValidation();
    const streaming = useIsStreaming();

    const handleClick = () => {
      if (streaming) return;
      if (props.submit && formValidation && !formValidation.validateForm()) {
        return;
      }
      void triggerAction(props.label, formName, props.action as Parameters<typeof triggerAction>[2]);
    };

    return (
      <UiButton
        type={props.submit ? "submit" : "button"}
        variant={props.variant ?? "default"}
        size="sm"
        disabled={streaming}
        onClick={handleClick}
      >
        {props.label}
      </UiButton>
    );
  },
});

export const openuiLibrary = createLibrary({
  id: "g-harness-ui",
  root: "Card",
  components: [Card, Stack, Text, Badge, Metric, Callout, Table, Form, Field, Button],
  componentGroups: [
    {
      name: "Layout",
      components: ["Card", "Stack", "Text", "Badge", "Callout"],
      notes: ["Always use Card as the root component."],
    },
    {
      name: "Data",
      components: ["Metric", "Table"],
      notes: ["Use Table for sortable/filterable datasets and Metric tiles inside horizontal Stack for KPIs."],
    },
    {
      name: "Forms & Actions",
      components: ["Form", "Field", "Button"],
      notes: [
        "Wrap Field inputs inside Form and pass submit=true on the submit Button.",
        "Use @ToAssistant(\"message\", { ...context }) to send structured user decisions back to the chat.",
        "Tools are invoked by the agent, never directly from UI blocks.",
      ],
    },
  ],
});

export const OPENUI_PROMPT_OPTIONS: PromptOptions = {
  inlineMode: false,
  toolCalls: false,
  bindings: true,
  builtinFunctions: false,
  preamble:
    "When an interactive table, KPI summary, clarification form, or choice card helps the user more than plain Markdown, include a self-contained fenced ```openui code block alongside normal Markdown text.",
  additionalRules: [
    "Wrap every interactive UI program in a ```openui fenced code block.",
    "Each ```openui block must be self-contained and start with `root = Card(...)`.",
    "Keep regular explanations in normal Markdown outside the ```openui block.",
    "Only use components from the catalog above. Backend tools are called by the agent, never from UI expressions.",
  ],
  examples: [
    `\`\`\`openui
root = Card([kpis, tbl, actions], "Quarterly Summary", "Q4 metrics and region breakdown")
kpis = Stack([rev, margin], "horizontal", "md")
rev = Metric("Revenue", "$1.42M", "+14% QoQ", "success")
margin = Metric("Gross Margin", "68.4%", "+1.2 pp", "success")
tbl = Table(["Region", "Orders", "Revenue"], [["EMEA", 412, 620000], ["APAC", 289, 480000], ["AMER", 215, 320000]])
actions = Stack([drillBtn, exportBtn], "horizontal", "sm")
drillBtn = Button("Break down EMEA", @ToAssistant("Show monthly breakdown for EMEA", { region: "EMEA" }), "default")
exportBtn = Button("Export summary", @ToAssistant("Export this summary to CSV", { action: "export_csv" }), "outline")
\`\`\``,
    `\`\`\`openui
root = Card([form], "Report Parameters", "Choose scope before generating the report")
form = Form("report_params", [period, format, includeDrafts, submitBtn])
period = Field("period", "Reporting period", "select", null, ["Last 7 days", "Last 30 days", "Quarter to date"], "Last 30 days")
format = Field("format", "Output format", "select", null, ["Summary table", "Executive brief", "CSV export"], "Summary table")
includeDrafts = Field("include_drafts", "Include draft records", "checkbox", null, null, false)
submitBtn = Button("Generate report", @ToAssistant("Generate report with selected parameters"), "default", true)
\`\`\``,
  ],
};

export const INTERACTIVE_UI_SKILL_SLUG = "interactive-ui";
export const INTERACTIVE_UI_SKILL_NAME = "Interactive UI";
export const INTERACTIVE_UI_SKILL_DESCRIPTION =
  "Render interactive cards, sortable tables, KPI tiles, forms, and action buttons inside ```openui fenced blocks.";

/**
 * Generates the canonical `SKILL.md` content directly from `openuiLibrary`.
 * Disables OpenUI telemetry in Node before invoking `generateSystemPrompt`.
 */
export function buildOpenUiSkillMarkdown(): string {
  if (typeof process !== "undefined" && process.env) {
    process.env.OPENUI_TELEMETRY_DISABLED = "1";
  }
  const body = generateSystemPrompt({
    library: openuiLibrary.toSpec(),
    promptOptions: OPENUI_PROMPT_OPTIONS,
  }).trim();

  return [
    "---",
    `name: ${INTERACTIVE_UI_SKILL_NAME}`,
    `description: ${INTERACTIVE_UI_SKILL_DESCRIPTION}`,
    "---",
    "",
    body,
    "",
  ].join("\n");
}
