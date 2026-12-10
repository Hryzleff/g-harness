import {
  ArrowUpRight,
  BookOpen,
  Database,
  FileSpreadsheet,
  Folder,
  LockKeyhole,
  Plus,
  Search,
  ShieldCheck,
  Table,
  type LucideIcon,
} from "lucide-react";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import { cn } from "@/lib/utils";

const ICONS: Record<string, LucideIcon> = {
  "scan-search": Search,
  "database-zap": Database,
  "file-spreadsheet": FileSpreadsheet,
  "table-2": Table,
  "shield-check": ShieldCheck,
  "book-open": BookOpen,
};

export function EmptyState() {
  const { t } = useT();
  const templates = useApp((state) => state.templates);
  const servers = useApp((state) => state.servers);
  const projects = useApp((state) => state.projects);
  const modelConnections = useApp((state) => state.modelConnections);
  const activeProjectId = useApp((state) => state.activeProjectId);
  const insertTemplate = useApp((state) => state.insertTemplate);
  const setDraft = useApp((state) => state.setDraft);
  const openPanel = useApp((state) => state.openPanel);
  const project = projects.find((item) => item.id === activeProjectId);

  if (modelConnections.length === 0) {
    return (
      <div className="mx-auto flex w-full max-w-[58rem] flex-1 flex-col items-center justify-center px-8 py-10 text-center">
        <div className="flex size-11 items-center justify-center rounded-xl border border-border bg-card/50 text-muted-foreground">
          <Folder className="size-4" />
        </div>
        <h1 className="mt-4 text-[1.5rem] font-semibold tracking-[-0.03em] text-foreground">
          {t("empty.connect.title")}
        </h1>
        <p className="mt-2 max-w-[26rem] text-[0.9375rem] leading-[1.7] text-muted-foreground">
          {t("empty.connect.description")}
        </p>
        <Button className="mt-4" size="sm" onClick={() => openPanel("settings")}>
          <Plus className="size-3.5" />
          {t("empty.connect.action")}
        </Button>
      </div>
    );
  }

  return (
    <div className="mx-auto flex w-full max-w-[58rem] flex-1 flex-col justify-center px-8 py-10">
      <div className="animate-rise-in">
        <div className="flex flex-wrap items-center gap-2">
          <Badge variant={project ? "info" : "muted"} radius="full" size="sm" className="gap-1.5">
            <Folder className="size-3.5" />
            {project ? project.name : t("empty.noProject")}
          </Badge>
        </div>

        <h1 className="mt-5 text-[1.875rem] font-semibold leading-[1.15] tracking-[-0.035em] text-foreground">
          {t("empty.title")}
        </h1>
        <p className="mt-2.5 max-w-[37.5rem] text-[0.9375rem] leading-[1.7] text-muted-foreground">
          {t("empty.description")}
        </p>
      </div>

      <div className="mt-7 grid grid-cols-1 gap-2.5 sm:grid-cols-2">
        {templates.slice(0, 6).map((template, index) => {
          const Icon = ICONS[template.icon] ?? Search;
          const mcpNames = template.mcpIds
            .map((id) => servers.find((server) => server.id === id)?.shortName)
            .filter(Boolean);

          return (
            <button
              key={template.id}
              type="button"
              onClick={() => insertTemplate(template)}
              style={{ animationDelay: `${Math.min(index * 24, 140)}ms` }}
              className={cn(
                "group animate-rise-in relative flex flex-col rounded-lg border border-border/80 bg-card/40 p-3.5 text-left transition-all",
                "hover:border-primary/30 hover:bg-accent/40 hover:shadow-[0_8px_24px_-16px_color-mix(in_oklab,var(--foreground)_35%,transparent)]",
              )}
            >
              <div className="flex items-start gap-2.5">
                <span className="flex size-7 shrink-0 items-center justify-center rounded-md border border-primary/15 bg-primary/10 text-primary">
                  <Icon className="size-3.5" />
                </span>
                <div className="min-w-0 flex-1">
                  <div className="flex items-start justify-between gap-2">
                    <span className="text-sm font-medium leading-snug text-foreground">
                      {template.title}
                    </span>
                    <ArrowUpRight className="mt-0.5 size-3.5 shrink-0 text-muted-foreground/30 transition-colors group-hover:text-primary" />
                  </div>
                  <p className="mt-1 line-clamp-2 text-[0.8125rem] leading-relaxed text-muted-foreground">
                    {template.description}
                  </p>
                </div>
              </div>
              <div className="mt-3 flex items-center gap-1.5">
                {mcpNames.map((name) => (
                  <span
                    key={name}
                    className="rounded border border-border/70 bg-background/40 px-1.5 py-0.5 font-mono text-xs uppercase tracking-[0.06em] text-muted-foreground/75"
                  >
                    {name}
                  </span>
                ))}
              </div>
            </button>
          );
        })}
      </div>

      <div className="mt-6 flex flex-wrap items-center gap-x-4 gap-y-1.5 text-xs text-muted-foreground/65">
        <span className="flex items-center gap-1.5">
          <LockKeyhole className="size-3.5" />
          {t("empty.footer.localKeys")}
        </span>
        <span className="hidden h-3 w-px bg-border sm:block" />
        <button
          type="button"
          onClick={() => openPanel("mcp")}
          className="inline-flex min-h-6 items-center transition-colors hover:text-foreground"
        >
          {t("empty.footer.mcpServers")}
        </button>
        <span className="hidden h-3 w-px bg-border sm:block" />
        <button
          type="button"
          onClick={() => openPanel("settings")}
          className="inline-flex min-h-6 items-center transition-colors hover:text-foreground"
        >
          {t("empty.footer.audit")}
        </button>
      </div>

      <div className="mt-3 flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground/55">
        <span className="flex size-5 items-center justify-center rounded border border-border/70 bg-card/40 font-mono text-xs">
          /
        </span>
        <span>{t("empty.slash.label")}</span>
        {(
          [
            ["goal", t("empty.slash.goal")],
            ["btw", t("empty.slash.btw")],
            ["learn", t("empty.slash.learn")],
          ] as const
        ).map(([name, hint]) => (
          <button
            key={name}
            type="button"
            title={hint}
            onClick={() => {
              setDraft(`/${name} `);
              window.setTimeout(() => document.getElementById("composer-input")?.focus(), 40);
            }}
            className="inline-flex h-6 items-center rounded border border-border/60 bg-background/30 px-2 font-mono text-xs text-muted-foreground/75 transition-colors hover:border-primary/30 hover:text-foreground"
          >
            /{name}
          </button>
        ))}
      </div>
    </div>
  );
}
