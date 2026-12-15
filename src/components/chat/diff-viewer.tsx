import { ChevronDown, FileDiff, Loader2, MessageSquarePlus, RotateCcw } from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/reui/badge";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/reui/collapsible";
import { InlineConfirmButton } from "@/components/ui/inline-confirm";
import { cn } from "@/lib/utils";

export type DiffFileChange = {
  path: string;
  existedBefore: boolean;
  beforeContent?: string | null;
  afterContent?: string | null;
  diff: string;
};

export type CheckpointView = {
  id: string;
  sessionId: string;
  messageId: string;
  createdAt: string;
  files: DiffFileChange[];
};

export type DiffLineComment = {
  filePath: string;
  lineNumber: number | null;
  lineText: string;
  comment: string;
};

export type ParsedDiffLine = {
  raw: string;
  kind: "add" | "del" | "ctx" | "hunk" | "meta";
  oldLine: number | null;
  newLine: number | null;
};

export type DiffViewerLabels = {
  summary: (count: number) => string;
  created: string;
  deleted: string;
  modified: string;
  rollback: string;
  rollbackConfirm: string;
  rollingBack: string;
  addComment: string;
  commentPlaceholder: string;
  commentSubmit: string;
  commentCancel: string;
};

const DEFAULT_LABELS: DiffViewerLabels = {
  summary: (count) => (count === 1 ? "1 file changed" : `${count} files changed`),
  created: "Created",
  deleted: "Deleted",
  modified: "Modified",
  rollback: "Rollback",
  rollbackConfirm: "Rollback these file changes?",
  rollingBack: "Rolling back...",
  addComment: "Comment on line",
  commentPlaceholder: "Add comment for the agent…",
  commentSubmit: "Quote",
  commentCancel: "Cancel",
};

type FileChangeKind = "created" | "deleted" | "modified";

function getFileChangeKind(file: DiffFileChange): FileChangeKind {
  if (!file.existedBefore) return "created";
  if (file.afterContent === null || /^\+\+\+\s+\/dev\/null/m.test(file.diff)) {
    return "deleted";
  }
  return "modified";
}

const BADGE_VARIANT: Record<FileChangeKind, "success" | "destructive" | "info"> = {
  created: "success",
  deleted: "destructive",
  modified: "info",
};

function splitFilePath(filePath: string): { dir: string; name: string } {
  const normalized = filePath.replace(/\\/g, "/");
  const slashIndex = normalized.lastIndexOf("/");
  if (slashIndex < 0) return { dir: "", name: filePath };
  return {
    dir: normalized.slice(0, slashIndex + 1),
    name: normalized.slice(slashIndex + 1),
  };
}

function splitDiffLines(diff: string): string[] {
  if (!diff) return [];
  const lines = diff.split(/\r?\n/);
  if (lines.length > 0 && lines[lines.length - 1] === "") {
    lines.pop();
  }
  return lines;
}

export function parseDiffLines(diff: string): ParsedDiffLine[] {
  const rawLines = splitDiffLines(diff);
  const parsed: ParsedDiffLine[] = [];
  let oldLine: number | null = null;
  let newLine: number | null = null;

  for (const raw of rawLines) {
    if (raw.startsWith("@@")) {
      const match = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(raw);
      oldLine = match ? Number.parseInt(match[1], 10) : null;
      newLine = match ? Number.parseInt(match[2], 10) : null;
      parsed.push({ raw, kind: "hunk", oldLine: null, newLine: null });
      continue;
    }
    if (
      raw.startsWith("diff ") ||
      raw.startsWith("index ") ||
      raw.startsWith("---") ||
      raw.startsWith("+++")
    ) {
      parsed.push({ raw, kind: "meta", oldLine: null, newLine: null });
      continue;
    }
    if (raw.startsWith("+")) {
      const lineNum = newLine;
      if (newLine !== null) newLine += 1;
      parsed.push({ raw, kind: "add", oldLine: null, newLine: lineNum });
      continue;
    }
    if (raw.startsWith("-")) {
      const lineNum = oldLine;
      if (oldLine !== null) oldLine += 1;
      parsed.push({ raw, kind: "del", oldLine: lineNum, newLine: null });
      continue;
    }
    const curOld = oldLine;
    const curNew = newLine;
    if (oldLine !== null) oldLine += 1;
    if (newLine !== null) newLine += 1;
    parsed.push({ raw, kind: "ctx", oldLine: curOld, newLine: curNew });
  }
  return parsed;
}

function diffLineClass(line: string): string {
  if (line.startsWith("+") && !line.startsWith("+++")) {
    return "bg-success/10 text-success";
  }
  if (line.startsWith("-") && !line.startsWith("---")) {
    return "bg-destructive/10 text-destructive";
  }
  if (line.startsWith("@@")) {
    return "bg-muted/50 text-muted-foreground";
  }
  if (
    line.startsWith("diff ") ||
    line.startsWith("index ") ||
    line.startsWith("---") ||
    line.startsWith("+++")
  ) {
    return "text-muted-foreground/70";
  }
  return "text-foreground/85";
}

function DiffFileSection({
  file,
  labels,
  onCommentLine,
}: {
  file: DiffFileChange;
  labels: DiffViewerLabels;
  onCommentLine?: (entry: DiffLineComment) => void;
}) {
  const kind = getFileChangeKind(file);
  const { dir, name } = splitFilePath(file.path);
  const lines = parseDiffLines(file.diff);
  const [activeLineIndex, setActiveLineIndex] = useState<number | null>(null);
  const [commentDraft, setCommentDraft] = useState("");

  const submitComment = (line: ParsedDiffLine) => {
    const trimmed = commentDraft.trim();
    if (!trimmed || !onCommentLine) return;
    onCommentLine({
      filePath: file.path,
      lineNumber: line.newLine ?? line.oldLine,
      lineText: line.raw,
      comment: trimmed,
    });
    setCommentDraft("");
    setActiveLineIndex(null);
  };

  return (
    <div className="border-t border-border/60 first:border-t-0">
      <div className="flex items-center justify-between gap-2 bg-muted/25 px-3 py-1.5">
        <div
          className="flex min-w-0 items-baseline gap-1 font-mono text-xs"
          title={file.path}
        >
          <span className="shrink-0 font-medium text-foreground">{name}</span>
          {dir ? (
            <span className="min-w-0 truncate text-muted-foreground/70">{dir}</span>
          ) : null}
        </div>
        <Badge variant={BADGE_VARIANT[kind]} size="xs">
          {labels[kind]}
        </Badge>
      </div>
      {lines.length > 0 ? (
        <div className="overflow-x-auto bg-code/60 py-1 font-mono text-xs leading-relaxed">
          {lines.map((line, index) => {
            const commentable =
              Boolean(onCommentLine) &&
              (line.kind === "add" || line.kind === "del" || line.kind === "ctx");
            const displayNumber = line.newLine ?? line.oldLine;
            const isActive = activeLineIndex === index;

            return (
              <div key={index}>
                <div className="group/line flex items-stretch">
                  <div className="flex w-14 shrink-0 select-none items-center justify-end gap-1 border-r border-border/40 px-1.5 text-xs text-muted-foreground/50">
                    {commentable ? (
                      <button
                        type="button"
                        aria-label={labels.addComment}
                        title={labels.addComment}
                        onClick={() => {
                          if (isActive) {
                            setActiveLineIndex(null);
                            setCommentDraft("");
                          } else {
                            setActiveLineIndex(index);
                            setCommentDraft("");
                          }
                        }}
                        className={cn(
                          "rounded p-0.5 text-muted-foreground transition-opacity hover:bg-accent hover:text-foreground",
                          isActive
                            ? "opacity-100 text-foreground"
                            : "opacity-0 group-hover/line:opacity-100 focus:opacity-100",
                        )}
                      >
                        <MessageSquarePlus className="size-3" />
                      </button>
                    ) : null}
                    <span className="tabular-nums">
                      {displayNumber !== null ? displayNumber : ""}
                    </span>
                  </div>
                  <div
                    className={cn(
                      "min-w-max flex-1 whitespace-pre px-3",
                      diffLineClass(line.raw),
                    )}
                  >
                    {line.raw.length > 0 ? line.raw : " "}
                  </div>
                </div>
                {isActive ? (
                  <div className="flex items-center gap-1.5 border-y border-border/60 bg-card/90 px-3 py-1.5 font-sans">
                    <input
                      type="text"
                      autoFocus
                      value={commentDraft}
                      onChange={(event) => setCommentDraft(event.target.value)}
                      onKeyDown={(event) => {
                        if (event.key === "Enter") {
                          event.preventDefault();
                          submitComment(line);
                        } else if (event.key === "Escape") {
                          event.preventDefault();
                          setActiveLineIndex(null);
                          setCommentDraft("");
                        }
                      }}
                      placeholder={labels.commentPlaceholder}
                      className="min-w-0 flex-1 rounded border border-border/70 bg-background/70 px-2 py-1 text-xs text-foreground outline-none focus:border-ring"
                    />
                    <button
                      type="button"
                      disabled={!commentDraft.trim()}
                      onClick={() => submitComment(line)}
                      className="rounded bg-primary px-2 py-1 text-xs font-medium text-primary-foreground hover:bg-primary/90 disabled:opacity-50"
                    >
                      {labels.commentSubmit}
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setActiveLineIndex(null);
                        setCommentDraft("");
                      }}
                      className="rounded px-2 py-1 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
                    >
                      {labels.commentCancel}
                    </button>
                  </div>
                ) : null}
              </div>
            );
          })}
        </div>
      ) : null}
    </div>
  );
}

/**
 * Collapsible per-turn file diff viewer with an optional inline-confirmed
 * rollback trigger for the associated checkpoint.
 */
export function DiffViewer({
  checkpoint,
  onRollback,
  onCommentLine,
  busy = false,
  labels,
}: {
  checkpoint: CheckpointView;
  onRollback?: (checkpointId: string) => Promise<void> | void;
  onCommentLine?: (entry: DiffLineComment) => void;
  busy?: boolean;
  labels?: Partial<DiffViewerLabels>;
}) {
  const [open, setOpen] = useState(false);

  if (checkpoint.files.length === 0) return null;

  const text: DiffViewerLabels = { ...DEFAULT_LABELS, ...labels };

  return (
    <Collapsible
      open={open}
      onOpenChange={setOpen}
      className="mt-2 overflow-hidden rounded-lg border border-border/80 bg-card/35"
    >
      <div className="flex items-center justify-between gap-2 px-3 py-1.5">
        <CollapsibleTrigger asChild>
          <button
            type="button"
            className="flex min-w-0 flex-1 items-center gap-2 text-left transition-colors hover:text-foreground"
            aria-expanded={open}
          >
            <FileDiff className="size-3.5 shrink-0 text-muted-foreground" />
            <span className="truncate text-[0.8125rem] font-medium text-foreground/90">
              {text.summary(checkpoint.files.length)}
            </span>
            <ChevronDown
              className={cn(
                "size-3.5 shrink-0 text-muted-foreground/60 transition-transform",
                open && "rotate-180",
              )}
            />
          </button>
        </CollapsibleTrigger>

        {onRollback ? (
          busy ? (
            <span className="inline-flex shrink-0 items-center gap-1 text-xs text-muted-foreground">
              <Loader2 className="size-3 animate-spin" />
              <span>{text.rollingBack}</span>
            </span>
          ) : (
            <InlineConfirmButton
              onConfirm={() => {
                void onRollback(checkpoint.id);
              }}
              ariaLabel={text.rollback}
              title={text.rollbackConfirm}
              className="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
            >
              <RotateCcw className="size-3" />
              <span>{text.rollback}</span>
            </InlineConfirmButton>
          )
        ) : null}
      </div>

      <CollapsibleContent className="border-t border-border/60">
        {checkpoint.files.map((file, index) => (
          <DiffFileSection
            key={`${file.path}-${index}`}
            file={file}
            labels={text}
            onCommentLine={onCommentLine}
          />
        ))}
      </CollapsibleContent>
    </Collapsible>
  );
}
