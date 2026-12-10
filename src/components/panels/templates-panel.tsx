import {
  ArrowUpRight,
  BookOpen,
  Database,
  FileSpreadsheet,
  LayoutTemplate,
  Search,
  ShieldCheck,
  Sparkles,
  Table,
  type LucideIcon,
} from "lucide-react";
import { useMemo, useState } from "react";
import { Badge } from "@/components/reui/badge";
import { FilterChips, type FilterOption } from "@/components/reui/filters";
import { Sheet, SheetContent } from "@/components/ui/sheet";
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

export function TemplatesPanel() {
  const { t } = useT();
  const open = useApp((state) => state.panel === "templates");
  const closePanel = useApp((state) => state.closePanel);
  const templates = useApp((state) => state.templates);
  const servers = useApp((state) => state.servers);
  const insertTemplate = useApp((state) => state.insertTemplate);
  const [category, setCategory] = useState<string | null>(null);

  const options: FilterOption[] = useMemo(() => {
    const counts = new Map<string, number>();
    for (const template of templates) {
      counts.set(template.category, (counts.get(template.category) ?? 0) + 1);
    }
    return Array.from(counts.entries()).map(([value, count]) => ({ value, label: value, count }));
  }, [templates]);

  const filtered = templates.filter((template) => !category || template.category === category);

  return (
    <Sheet open={open} onOpenChange={(value) => !value && closePanel()}>
      <SheetContent
        title={t("templates.panel.title")}
        description={t("templates.panel.description")}
        icon={<LayoutTemplate className="size-4" />}
        footer={
          <div className="flex items-start gap-2 text-[0.8125rem] leading-relaxed text-muted-foreground">
            <Sparkles className="mt-0.5 size-3.5 shrink-0 text-primary/80" />
            {t("templates.panel.footer")}
          </div>
        }
      >
        <FilterChips
          options={options}
          value={category}
          onChange={setCategory}
          allLabel={t("templates.filter.all")}
          className="mb-3"
        />

        <div className="space-y-2">
          {filtered.map((template) => {
            const Icon = ICONS[template.icon] ?? Sparkles;
            return (
              <button
                key={template.id}
                type="button"
                onClick={() => insertTemplate(template)}
                className={cn(
                  "group w-full rounded-lg border border-border/75 bg-card/35 p-3 text-left transition-all",
                  "hover:border-primary/30 hover:bg-accent/30",
                )}
              >
                <div className="flex items-start gap-2.5">
                  <span className="flex size-7 shrink-0 items-center justify-center rounded-md border border-primary/15 bg-primary/10 text-primary">
                    <Icon className="size-3.5" />
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="truncate text-sm font-medium text-foreground">
                        {template.title}
                      </span>
                      <Badge variant="outline" size="xs" className="shrink-0">
                        {template.category}
                      </Badge>
                      <ArrowUpRight className="ml-auto size-3.5 shrink-0 text-muted-foreground/30 transition-colors group-hover:text-primary" />
                    </div>
                    <p className="mt-1 text-[0.8125rem] leading-relaxed text-muted-foreground">
                      {template.description}
                    </p>
                    <div className="mt-2 flex flex-wrap items-center gap-1">
                      {template.mcpIds.map((id) => {
                        const server = servers.find((item) => item.id === id);
                        return (
                          <span
                            key={id}
                            className="rounded border border-border/60 bg-background/30 px-1.5 py-0.5 font-mono text-xs uppercase tracking-[0.05em] text-muted-foreground/75"
                          >
                            {server?.shortName ?? id}
                          </span>
                        );
                      })}
                      {!template.builtin ? (
                        <Badge variant="muted" size="xs">
                          {t("templates.badge.custom")}
                        </Badge>
                      ) : null}
                    </div>
                  </div>
                </div>
              </button>
            );
          })}
          {filtered.length === 0 ? (
            <div className="rounded-lg border border-dashed border-border px-3 py-8 text-center text-[0.8125rem] text-muted-foreground">
              {t("templates.empty")}
            </div>
          ) : null}
        </div>
      </SheetContent>
    </Sheet>
  );
}
