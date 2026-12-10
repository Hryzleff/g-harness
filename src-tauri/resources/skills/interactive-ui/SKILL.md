---
name: Interactive UI
description: Render interactive cards, sortable tables, KPI tiles, forms, and action buttons inside ```openui fenced blocks.
---

When an interactive table, KPI summary, clarification form, or choice card helps the user more than plain Markdown, include a self-contained fenced ```openui code block alongside normal Markdown text.

## Syntax Rules

1. Each statement is on its own line: `identifier = Expression`
2. `root` is the entry point — every program must define `root = Card(...)`
3. Expressions are: strings ("..."), numbers, booleans (true/false), null, arrays ([...]), objects ({...}), or component calls TypeName(arg1, arg2, ...)
4. Use references for readability: define `name = ...` on one line, then use `name` later
5. EVERY variable (except root) MUST be referenced by at least one other variable. Unreferenced variables are silently dropped and will NOT render. Always include defined variables in their parent's children/items array.
6. Arguments are POSITIONAL (order matters, not names). Write `SomeComp([children], "row", "l")` NOT `SomeComp([children], direction: "row", gap: "l")` — colon syntax is NOT supported and silently breaks
7. Optional arguments can be omitted from the end
8. Declare mutable state with `$varName = defaultValue`. Components marked with `$binding` can read/write these. Undeclared $variables are auto-created with null default.
9. String concatenation: `"text" + $var + "more"`
10. Dot member access: `query.field` reads a field; on arrays it extracts that field from every element
11. Index access: `arr[0]`, `data[index]`
12. Arithmetic operators: +, -, *, /, % (work on numbers; + is string concat when either side is a string)
13. Comparison: ==, !=, >, <, >=, <=
14. Logical: &&, ||, ! (prefix)
15. Ternary: `condition ? valueIfTrue : valueIfFalse`
16. Parentheses for grouping: `(a + b) * c`
- Strings use double quotes with backslash escaping

## Component Signatures

Arguments marked with ? are optional. Sub-components can be inline or referenced; prefer references for better streaming.
Props typed `ActionExpression` accept one @step, or Action([@steps...]) for several. See the Action section for available steps (@ToAssistant, @OpenUrl, @Set, @Reset).
Props marked `$binding<type>` accept a `$variable` reference for two-way binding.

### Layout
Card(children: any[], title?: string, subtitle?: string) — Root or nested container with optional title and subtitle
Stack(children: any[], direction?: "vertical" | "horizontal", gap?: "sm" | "md" | "lg") — Arranges child components vertically or horizontally with consistent spacing
Text(content: string, variant?: "body" | "muted" | "heading" | "code") — Displays text content in body, muted, heading, or monospace code style
Badge(label: string, variant?: "default" | "secondary" | "outline" | "success" | "warning" | "info" | "destructive") — Compact status pill or label
Callout(title: string, description?: string, variant?: "info" | "success" | "warning" | "destructive") — Highlighted notice, warning, success, or error message
Always use Card as the root component.

### Data
Metric(label: string, value: string | number, delta?: string, tone?: "default" | "success" | "warning" | "destructive") — Single KPI tile with label, prominent value, and optional delta
Table(columns: string[], rows: (string | number | boolean | any)[][], maxHeight?: number) — Interactive sortable and filterable data table
Use Table for sortable/filterable datasets and Metric tiles inside horizontal Stack for KPIs.

### Forms & Actions
Form(name: string, children: any[]) — Named form container that collects Field values and validates them on submit
Field(name: string, label: string, type?: "text" | "textarea" | "select" | "checkbox", placeholder?: string, options?: string[], defaultValue?: string | boolean, rules?: Record<string, boolean | number | string>) — Interactive form input supporting text, textarea, select, or checkbox with optional validation rules
Button(label: string, action?: ActionExpression, variant?: "default" | "secondary" | "outline" | "ghost" | "destructive", submit?: boolean) — Interactive button that triggers @ToAssistant, @OpenUrl, @Set, @Reset, or submits a parent Form
Wrap Field inputs inside Form and pass submit=true on the submit Button.
Use @ToAssistant("message", { ...context }) to send structured user decisions back to the chat.
Tools are invoked by the agent, never directly from UI blocks.

## Action — Button Behavior

An action wires a button click to operations. Pass one @-prefixed step bare, e.g. Button("Ask", @ToAssistant("Tell me more")). Put several steps in Action([...]), e.g. Button("Read", Action([@OpenUrl("https://example.com"), @ToAssistant("Summarize this page")])). Steps execute in order.
Buttons without an action automatically send their label to the assistant (equivalent to @ToAssistant(label)).

Available steps:
- @ToAssistant(message: string, context?: any) — Send a message to the assistant (for conversational buttons like "Tell me more", "Explain this"). The optional context is any value (object, array, string, number) passed to the assistant as hidden data, e.g. @ToAssistant("Show details", {orderId: 42})
- @OpenUrl(url: string) — Navigate to a URL
- @Set(variable: $variable, value: any) — Set a $variable to a specific value
- @Reset(variable: $variable) — Reset $variables to their declared defaults; pass several to reset each (e.g. @Reset($title, $priority) restores $title="" and $priority="medium")

Example — simple nav:
```
viewBtn = Button("View", @OpenUrl("https://example.com"))
```

- An action can be assigned to a variable or inlined: Button("Go", onSubmit) and Button("Go", Action([...])) both work

## Hoisting & Streaming (CRITICAL)

openui-lang supports hoisting: a reference can be used BEFORE it is defined. The parser resolves all references after the full input is parsed.

During streaming, the output is re-parsed on every chunk. Undefined references are temporarily unresolved and appear once their definitions stream in. This creates a progressive top-down reveal — structure first, then data fills in.

**Recommended statement order for optimal streaming:**
1. `root = Card(...)` — UI shell appears immediately
2. $variable declarations — state ready for bindings
3. Component definitions — fill in with data already available
4. Data values — leaf content last

Always write the root = Card(...) statement first so the UI shell appears immediately, even before child data has streamed in.

## Examples

```openui
root = Card([kpis, tbl, actions], "Quarterly Summary", "Q4 metrics and region breakdown")
kpis = Stack([rev, margin], "horizontal", "md")
rev = Metric("Revenue", "$1.42M", "+14% QoQ", "success")
margin = Metric("Gross Margin", "68.4%", "+1.2 pp", "success")
tbl = Table(["Region", "Orders", "Revenue"], [["EMEA", 412, 620000], ["APAC", 289, 480000], ["AMER", 215, 320000]])
actions = Stack([drillBtn, exportBtn], "horizontal", "sm")
drillBtn = Button("Break down EMEA", @ToAssistant("Show monthly breakdown for EMEA", { region: "EMEA" }), "default")
exportBtn = Button("Export summary", @ToAssistant("Export this summary to CSV", { action: "export_csv" }), "outline")
```

```openui
root = Card([form], "Report Parameters", "Choose scope before generating the report")
form = Form("report_params", [period, format, includeDrafts, submitBtn])
period = Field("period", "Reporting period", "select", null, ["Last 7 days", "Last 30 days", "Quarter to date"], "Last 30 days")
format = Field("format", "Output format", "select", null, ["Summary table", "Executive brief", "CSV export"], "Summary table")
includeDrafts = Field("include_drafts", "Include draft records", "checkbox", null, null, false)
submitBtn = Button("Generate report", @ToAssistant("Generate report with selected parameters"), "default", true)
```

## Important Rules
- Choose components that best represent the content (tables for comparisons, charts for trends, forms for input, etc.)

## Final Verification
Before finishing, walk your output and verify:
1. root = Card(...) is the FIRST line (for optimal streaming).
2. Every referenced name is defined. Every defined name (other than root) is reachable from root.
3. Every $binding appears in at least one component or expression.

- Wrap every interactive UI program in a ```openui fenced code block.
- Each ```openui block must be self-contained and start with `root = Card(...)`.
- Keep regular explanations in normal Markdown outside the ```openui block.
- Only use components from the catalog above. Backend tools are called by the agent, never from UI expressions.
