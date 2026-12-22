import { ArrowUpRight, Plus } from "lucide-react";
import { LogoMark } from "@/components/brand/logo";
import { Button } from "@/components/ui/button";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";

export function EmptyState() {
  const { t } = useT();
  const templates = useApp((state) => state.templates);
  const servers = useApp((state) => state.servers);
  const modelConnections = useApp((state) => state.modelConnections);
  const insertTemplate = useApp((state) => state.insertTemplate);
  const setDraft = useApp((state) => state.setDraft);
  const openPanel = useApp((state) => state.openPanel);
  const openSettingsSection = useApp((state) => state.openSettingsSection);

  if (modelConnections.length === 0) {
    return (
      <div className="mx-auto flex w-full max-w-[38rem] flex-1 flex-col items-center justify-center px-8 py-10 text-center">
        <LogoMark className="size-10 rounded-xl" />
        <h1 className="mt-4 text-[1.375rem] font-semibold tracking-[-0.025em] text-foreground">
          {t("empty.connect.title")}
        </h1>
        <p className="mt-2 max-w-[26rem] text-sm leading-relaxed text-muted-foreground">
          {t("empty.connect.description")}
        </p>
        <Button className="mt-5" size="sm" onClick={() => openPanel("settings")}>
          <Plus className="size-3.5" />
          {t("empty.connect.action")}
        </Button>
      </div>
    );
  }

  const slashShortcuts = [
    ["plan", t("empty.slash.plan")],
    ["oracle", t("empty.slash.oracle")],
    ["goal", t("empty.slash.goal")],
    ["btw", t("empty.slash.btw")],
    ["handoff", t("empty.slash.handoff")],
    ["learn", t("empty.slash.learn")],
  ] as const;

  return (
    <div className="mx-auto flex w-full max-w-[44rem] flex-1 flex-col justify-center px-8 py-8">
      <div className="flex items-center gap-3">
        <LogoMark className="size-7 shrink-0 rounded-lg" />
        <h1 className="text-[1.375rem] font-semibold tracking-[-0.025em] text-foreground">
          {t("empty.title")}
        </h1>
      </div>
      <p className="mt-2 max-w-[36rem] text-sm leading-relaxed text-muted-foreground">
        {t("empty.description")}
      </p>

      {templates.length > 0 ? (
        <div className="mt-6 overflow-hidden rounded-lg border border-border/75 bg-card/30 divide-y divide-border/50">
          {templates.slice(0, 6).map((template) => {
            const mcpNames = template.mcpIds
              .map((id) => servers.find((server) => server.id === id)?.shortName)
              .filter((name): name is string => Boolean(name));

            return (
              <button
                key={template.id}
                type="button"
                onClick={() => insertTemplate(template)}
                className="group flex w-full items-center gap-3 px-3.5 py-2.5 text-left transition-colors hover:bg-accent/50"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <span className="truncate text-sm font-medium text-foreground">
                      {template.title}
                    </span>
                    {mcpNames.map((name) => (
                      <span
                        key={name}
                        className="shrink-0 rounded border border-border/70 bg-background/60 px-1.5 py-0.5 font-mono text-xs text-muted-foreground"
                      >
                        {name}
                      </span>
                    ))}
                  </div>
                  <p className="mt-0.5 truncate text-xs text-muted-foreground">
                    {template.description}
                  </p>
                </div>
                <ArrowUpRight className="size-3.5 shrink-0 text-muted-foreground/35 transition-colors group-hover:text-foreground" />
              </button>
            );
          })}
        </div>
      ) : null}

      <div className="mt-5 flex flex-wrap items-center justify-between gap-x-4 gap-y-2 text-xs text-muted-foreground/75">
        <div className="flex flex-wrap items-center gap-1">
          <span className="mr-1 text-muted-foreground/60">{t("empty.slash.label")}</span>
          {slashShortcuts.map(([name, hint]) => (
            <button
              key={name}
              type="button"
              title={hint}
              onClick={() => {
                setDraft(`/${name} `);
                window.setTimeout(() => document.getElementById("composer-input")?.focus(), 40);
              }}
              className="inline-flex h-6 items-center rounded-md border border-border/60 bg-card/40 px-1.5 font-mono text-xs text-muted-foreground transition-colors hover:border-border hover:bg-accent/60 hover:text-foreground"
            >
              /{name}
            </button>
          ))}
        </div>

        <div className="flex items-center gap-3">
          <button
            type="button"
            onClick={() => openPanel("mcp")}
            className="transition-colors hover:text-foreground"
          >
            {t("empty.footer.mcpServers")}
          </button>
          <span className="h-3 w-px bg-border" />
          <button
            type="button"
            onClick={() => openSettingsSection("audit")}
            className="transition-colors hover:text-foreground"
          >
            {t("empty.footer.audit")}
          </button>
        </div>
      </div>
    </div>
  );
}
