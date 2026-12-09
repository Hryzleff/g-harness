import type { LearningProposal } from "./types";

export type LearningProposalParseResult =
  | { status: "none"; displayContent: string }
  | {
      status: "valid";
      displayContent: string;
      json: string;
      proposal: LearningProposal;
    }
  | {
      status: "invalid";
      displayContent: string;
      error: string;
      source: string;
    };

type SourceLine = {
  start: number;
  end: number;
  next: number;
  text: string;
};

const OPENING_RE = /^[ \t]*(`{3,})learning-proposal[ \t]*$/;
const CLOSING_RE = /^[ \t]*(`{3,})[ \t]*$/;

function sourceLines(content: string): SourceLine[] {
  const lines: SourceLine[] = [];
  let start = 0;
  while (start < content.length) {
    const newline = content.indexOf("\n", start);
    const end = newline === -1 ? content.length : newline;
    const next = newline === -1 ? content.length : newline + 1;
    lines.push({ start, end, next, text: content.slice(start, end) });
    if (newline === -1) break;
    start = next;
  }
  return lines;
}

function withoutCarriageReturn(line: string): string {
  return line.endsWith("\r") ? line.slice(0, -1) : line;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function validateProposal(value: unknown): LearningProposal | string {
  if (!isRecord(value)) return "proposal is not an object";
  if (value.version !== 1) return "unsupported proposal version";
  if (typeof value.summary !== "string" || value.summary.trim() === "") {
    return "proposal summary is missing";
  }
  if (!Array.isArray(value.items) || value.items.length === 0) {
    return "proposal contains no items";
  }
  for (const [index, item] of value.items.entries()) {
    if (!isRecord(item)) return `item ${index + 1} is not an object`;
    for (const field of ["kind", "operation", "content", "rationale", "validation"]) {
      if (typeof item[field] !== "string" || item[field].trim() === "") {
        return `item ${index + 1} is missing ${field}`;
      }
    }
  }
  return value as LearningProposal;
}

/**
 * Parses the first CommonMark fence whose info string is exactly
 * `learning-proposal`. Only a separate closing line with at least as many
 * backticks as the opening fence terminates the block, so Markdown code fences
 * embedded inside JSON string values stay intact.
 */
export function parseLearningProposal(content: string): LearningProposalParseResult {
  const lines = sourceLines(content);

  for (let index = 0; index < lines.length; index += 1) {
    const opening = OPENING_RE.exec(withoutCarriageReturn(lines[index].text));
    if (!opening) continue;

    const fenceLength = opening[1].length;
    for (let cursor = index + 1; cursor < lines.length; cursor += 1) {
      const closing = CLOSING_RE.exec(withoutCarriageReturn(lines[cursor].text));
      if (!closing || closing[1].length < fenceLength) continue;

      const bodyStart = lines[index].next;
      const bodyEnd = lines[cursor].start;
      const blockEnd = lines[cursor].next;
      const body = content.slice(bodyStart, bodyEnd).trim();
      const displayContent = (
        content.slice(0, lines[index].start) + content.slice(blockEnd)
      ).trim();
      const source = content.slice(lines[index].start, blockEnd).trim();

      if (body === "") {
        return {
          status: "invalid",
          displayContent,
          error: "proposal block is empty",
          source,
        };
      }

      let parsed: unknown;
      try {
        parsed = JSON.parse(body);
      } catch (error) {
        return {
          status: "invalid",
          displayContent,
          error: error instanceof Error ? error.message : String(error),
          source,
        };
      }

      const proposal = validateProposal(parsed);
      if (typeof proposal === "string") {
        return { status: "invalid", displayContent, error: proposal, source };
      }
      return { status: "valid", displayContent, json: body, proposal };
    }

    return {
      status: "invalid",
      displayContent: content.slice(0, lines[index].start).trim(),
      error: "closing fence not found",
      source: content.slice(lines[index].start).trim(),
    };
  }

  return { status: "none", displayContent: content };
}
