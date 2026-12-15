export type PlanProposalParseResult =
  | { status: "none"; displayContent: string }
  | {
      status: "ready";
      displayContent: string;
      planMarkdown: string;
    };

type SourceLine = {
  start: number;
  end: number;
  next: number;
  text: string;
};

const OPENING_RE = /^[ \t]*(`{3,})plan-proposal[ \t]*$/;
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

/**
 * Parses the first CommonMark fence whose info string is `plan-proposal`.
 * Only a closing line with at least as many backticks terminates the block,
 * keeping inner triple-backtick code fences inside a 4-backtick block intact.
 */
export function parsePlanProposal(content: string): PlanProposalParseResult {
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
      const planMarkdown = content.slice(bodyStart, bodyEnd).trim();
      const displayContent = (
        content.slice(0, lines[index].start) + content.slice(blockEnd)
      ).trim();

      if (!planMarkdown) {
        return { status: "none", displayContent: content };
      }
      return {
        status: "ready",
        displayContent,
        planMarkdown,
      };
    }
  }

  return { status: "none", displayContent: content };
}
