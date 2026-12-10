import { BuiltinActionType, type ActionEvent } from "@openuidev/react-lang";
import { sanitizeLink } from "@/lib/markdown-safety";

function unwrapFieldEntry(entry: unknown): unknown {
  if (entry && typeof entry === "object" && !Array.isArray(entry) && "value" in entry) {
    return (entry as { value: unknown }).value;
  }
  return entry;
}

function isPresentValue(value: unknown): boolean {
  if (value === undefined || value === null) return false;
  if (typeof value === "string") return value.trim().length > 0;
  return true;
}

/**
 * Extracts user-entered form values from OpenUI's raw `formState`.
 *
 * `@openuidev/react-lang` stores form fields as either
 * `{ [formName]: { [fieldName]: { value, componentType } } }` or top-level
 * `{ [fieldName]: { value, componentType } }`, alongside `$var` reactive keys.
 */
export function extractFormValues(
  formState?: Record<string, unknown>,
  formName?: string,
): Record<string, unknown> {
  if (!formState || typeof formState !== "object") return {};

  const scoped =
    formName && formState[formName] && typeof formState[formName] === "object"
      ? (formState[formName] as Record<string, unknown>)
      : null;

  const source: Record<string, unknown> = scoped ?? formState;
  const values: Record<string, unknown> = {};

  for (const [key, raw] of Object.entries(source)) {
    if (key.startsWith("$")) continue;
    if (
      !scoped &&
      raw &&
      typeof raw === "object" &&
      !Array.isArray(raw) &&
      !("value" in raw)
    ) {
      // Nested form map when no specific `formName` was provided: flatten its entries.
      for (const [nestedKey, nestedRaw] of Object.entries(raw as Record<string, unknown>)) {
        if (nestedKey.startsWith("$")) continue;
        const unwrapped = unwrapFieldEntry(nestedRaw);
        if (isPresentValue(unwrapped)) {
          values[nestedKey] = unwrapped;
        }
      }
      continue;
    }

    const unwrapped = unwrapFieldEntry(raw);
    if (isPresentValue(unwrapped)) {
      values[key] = unwrapped;
    }
  }

  return values;
}

function formatFieldValue(value: unknown): string {
  if (typeof value === "string") return value.trim();
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  return JSON.stringify(value);
}

/**
 * Turns a `@ToAssistant` OpenUI action event (including optional form fields
 * and structured context) into a clean user message for the chat session.
 */
export function formatOpenUiActionMessage(event: ActionEvent): string | null {
  if (event.type !== BuiltinActionType.ContinueConversation) return null;

  const sections: string[] = [];
  const headline = event.humanFriendlyMessage?.trim();
  if (headline) {
    sections.push(headline);
  }

  const formValues = extractFormValues(event.formState, event.formName);
  const formEntries = Object.entries(formValues);
  if (formEntries.length > 0) {
    const lines = formEntries.map(([key, value]) => `- **${key}**: ${formatFieldValue(value)}`);
    sections.push(lines.join("\n"));
  }

  const context = event.params?.context;
  if (isPresentValue(context)) {
    if (typeof context === "string") {
      sections.push(context.trim());
    } else {
      sections.push(`\`\`\`json\n${JSON.stringify(context, null, 2)}\n\`\`\``);
    }
  }

  const message = sections.join("\n\n").trim();
  return message.length > 0 ? message : null;
}

/**
 * Validates `@OpenUrl` action targets through the same strict scheme allowlist
 * (`http`, `https`, `mailto`) used for Markdown links.
 */
export function resolveOpenUiUrl(event: ActionEvent): string | null {
  if (event.type !== BuiltinActionType.OpenUrl) return null;
  const raw = typeof event.params?.url === "string" ? event.params.url : undefined;
  return sanitizeLink(raw) ?? null;
}
