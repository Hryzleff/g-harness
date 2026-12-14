import { ChevronDown, FileDiff, Loader2, RotateCcw } from "lucide-react";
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

export type DiffViewerLabels = {
  summary: (count: number) => string;
  created: string;
  deleted: string;
  modified: string;
  rollback: string;
  rollbackConfirm: string;
  rollingBack: string;
};

const DEFAULT_LABELS: DiffViewerLabels = {
  summary: (count) => (count === 1 ? "1 file changed" : `${count} files changed`),
  created: "Created",
  deleted: "Deleted",
  modified: "Modified",
  rollback: "Rollback",
  rollbackConfirm: "Rollback these file changes?",
  rollingBack: "Rolling back...",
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
}: {
  file: DiffFileChange;
  labels: DiffViewerLabels;
}) {
  const kind = getFileChangeKind(file);
  const { dir, name } = splitFilePath(file.path);
  const lines = splitDiffLines(file.diff);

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
          {lines.map((line, index) => (
            <div
              key={index}
              className={cn("min-w-max whitespace-pre px-3", diffLineClass(line))}
            >
              {line.length > 0 ? line : " "}
            </div>
          ))}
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
  busy = false,
  labels,
}: {
  checkpoint: CheckpointView;
  onRollback?: (checkpointId: string) => Promise<void> | void;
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
          />
        ))}
      </CollapsibleContent>
    </Collapsible>
  );
}
