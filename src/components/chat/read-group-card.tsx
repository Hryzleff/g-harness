import {
  AlertTriangle,
  Check,
  ChevronDown,
  FileText,
  FolderOpen,
  FolderSearch,
  Loader2,
  Search,
} from "lucide-react";
import { useState } from "react";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/reui/collapsible";
import type { ToolItem } from "@/lib/group-tool-calls";
import { cn, plural, truncate } from "@/lib/utils";
import { ToolCallCard, ToolStatusBadge } from "./tool-call-card";

function formatDuration(ms?: number | null): string {
  if (ms == null) return "";
  return ms < 1000 ? `${ms} мс` : `${(ms / 1000).toFixed(1)} с`;
}

function argText(args: Record<string, unknown>, keys: string[]): string | null {
  for (const key of keys) {
    const value = args[key];
    if (typeof value === "string" && value.length > 0) return value;
    if (typeof value === "number") return String(value);
    if (Array.isArray(value) && value.length > 0) return value.map(String).join(" ");
  }
  return null;
}

/** Short "what was this call about" label: path for reads, pattern for searches. */
function targetOf(item: ToolItem): string {
  const args = (item.toolCall.args ?? {}) as Record<string, unknown>;
  const name = item.toolCall.toolName.trim().toLowerCase();
  const value =
    name === "grep" || name === "find"
      ? (argText(args, ["pattern", "query", "glob"]) ?? argText(args, ["path", "dir"]))
      : (argText(args, ["path", "file_path", "file", "dir"]) ?? argText(args, ["pattern"]));
  return value ? truncate(value, 64) : "—";
}

function toolIcon(name: string) {
  switch (name.trim().toLowerCase()) {
    case "grep":
      return <Search className="size-3 shrink-0 text-muted-foreground/70" />;
    case "find":
      return <FolderSearch className="size-3 shrink-0 text-muted-foreground/70" />;
    case "ls":
      return <FolderOpen className="size-3 shrink-0 text-muted-foreground/70" />;
    default:
      return <FileText className="size-3 shrink-0 text-muted-foreground/70" />;
  }
}

function rowStatus(status: string) {
  switch (status) {
    case "running":
      return (
        <Loader2
          className="size-2.5 shrink-0 animate-spin text-info"
          aria-label="Выполняется"
        />
      );
    case "error":
      return <AlertTriangle className="size-2.5 shrink-0 text-destructive" aria-label="Ошибка" />;
    default:
      return <Check className="size-2.5 shrink-0 text-success" aria-label="Успешно" />;
  }
}

/** One badge for the whole run: an error or a live call outranks a finished one. */
function groupStatus(items: ToolItem[]): string {
  if (items.some((item) => item.status === "running")) return "running";
  if (items.some((item) => item.status === "error")) return "error";
  return "success";
}

export function ReadGroupCard({ items }: { items: ToolItem[] }) {
  // A lone call shows its details right away; a real run starts collapsed so the
  // transcript stays readable.
  const [open, setOpen] = useState(items.length === 1);
  const total = items.reduce((sum, item) => sum + (item.durationMs ?? 0), 0);

  return (
    <Collapsible open={open} onOpenChange={setOpen} className="my-2.5">
      <div className="overflow-hidden rounded-lg border border-border/80 bg-card/35">
        <CollapsibleTrigger asChild>
          <button
            type="button"
            className="flex w-full items-center gap-2.5 px-2.5 py-2 text-left transition-colors hover:bg-accent/30"
          >
            <span className="flex size-6 shrink-0 items-center justify-center rounded border border-border bg-background/40 text-muted-foreground">
              <FileText className="size-3" />
            </span>
            <span className="min-w-0 flex-1">
              <span className="flex items-center gap-1.5">
                <span className="truncate text-[11.5px] font-medium text-foreground/90">
                  Чтение
                </span>
                <span className="text-muted-foreground/40">/</span>
                <span className="truncate font-mono text-[10.5px] text-muted-foreground">
                  {items.length} {plural(items.length, ["вызов", "вызова", "вызовов"])}
                </span>
              </span>
              <span className="mt-0.5 block truncate text-[9.5px] text-muted-foreground/60">
                read · grep · find · ls
              </span>
            </span>
            <span className="flex shrink-0 items-center gap-1.5">
              <ToolStatusBadge status={groupStatus(items)} />
              {total > 0 ? (
                <span className="hidden font-mono text-[9.5px] text-muted-foreground/60 sm:inline">
                  {formatDuration(total)}
                </span>
              ) : null}
              <ChevronDown
                className={cn(
                  "size-3.5 text-muted-foreground/60 transition-transform",
                  open && "rotate-180",
                )}
              />
            </span>
          </button>
        </CollapsibleTrigger>

        <div className="border-t border-border/60 px-2.5 py-1">
          {items.map((item) => (
            <div
              key={item.toolCall.id}
              className="flex items-center gap-2 py-[3px] text-[10.5px]"
            >
              {toolIcon(item.toolCall.toolName)}
              <span className="shrink-0 font-mono text-[10px] text-muted-foreground/80">
                {item.toolCall.toolName}
              </span>
              <span
                className="min-w-0 flex-1 truncate font-mono text-[10px] text-muted-foreground/60"
                title={targetOf(item)}
              >
                {targetOf(item)}
              </span>
              {item.durationMs ? (
                <span className="hidden shrink-0 font-mono text-[9px] text-muted-foreground/40 sm:inline">
                  {formatDuration(item.durationMs)}
                </span>
              ) : null}
              {rowStatus(item.status)}
            </div>
          ))}
        </div>

        <CollapsibleContent>
          <div className="space-y-0.5 border-t border-border/60 px-1.5 pb-1.5">
            {items.map((item) => (
              <ToolCallCard key={item.toolCall.id} call={item.toolCall} />
            ))}
          </div>
        </CollapsibleContent>
      </div>
    </Collapsible>
  );
}
