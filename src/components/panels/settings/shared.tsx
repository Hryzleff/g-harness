import type { ReactNode } from "react";
import { Badge } from "@/components/reui/badge";
import { useT } from "@/lib/i18n";
import type { SettingsSectionId } from "@/lib/types";
import { cn } from "@/lib/utils";

export function NavGroup({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="mb-4">
      <div className="mb-1.5 px-2 text-xs font-medium uppercase tracking-[0.12em] text-muted-foreground/50">
        {label}
      </div>
      <div className="space-y-0.5">{children}</div>
    </div>
  );
}

export function NavItem({
  active,
  onClick,
  icon,
  label,
  badge,
}: {
  active: boolean;
  onClick: () => void;
  icon: ReactNode;
  label: string;
  badge?: string;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={cn(
        "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm transition-colors",
        active
          ? "bg-background text-foreground shadow-sm ring-1 ring-border/70"
          : "text-muted-foreground hover:bg-accent/40 hover:text-foreground",
      )}
    >
      <span className={cn("shrink-0", active ? "text-primary/80" : "text-muted-foreground/60")}>
        {icon}
      </span>
      <span className="min-w-0 flex-1 truncate">{label}</span>
      {badge ? (
        <span className="shrink-0 rounded border border-border/60 bg-muted/40 px-1 font-mono text-xs text-muted-foreground/70">
          {badge}
        </span>
      ) : null}
    </button>
  );
}

export function SectionStatus({
  section,
  pi,
  enabled,
  total,
  mcpCount,
  skillCount,
  promptCount,
  rulesTokens,
  uiScale,
}: {
  section: SettingsSectionId;
  pi?: string;
  enabled: number;
  total: number;
  mcpCount: number;
  skillCount: number;
  promptCount: number;
  rulesTokens: number;
  uiScale: number;
}) {
  const { t } = useT();
  if (section === "connections") {
    return <Badge variant="outline" size="xs">SQLite</Badge>;
  }
  if (section === "runtime") {
    return (
      <Badge variant={pi === "rpc" ? "success" : "warning"} size="xs">
        {pi === "rpc" ? t("settings.badge.ready") : t("settings.badge.blocked")}
      </Badge>
    );
  }
  if (section === "builtin") {
    return (
      <Badge variant="outline" size="xs">
        {t("settings.badge.builtinEnabled", { enabled, total })}
      </Badge>
    );
  }
  if (section === "mcp") {
    return <Badge variant={mcpCount > 0 ? "info" : "muted"} size="xs">{mcpCount}</Badge>;
  }
  if (section === "skills") {
    return <Badge variant="outline" size="xs">{skillCount}</Badge>;
  }
  if (section === "prompts") {
    return <Badge variant="outline" size="xs">{promptCount}</Badge>;
  }
  if (section === "rules") {
    return (
      <Badge variant={rulesTokens > 0 ? "success" : "muted"} size="xs">
        {t("settings.badge.tokensShort", { count: rulesTokens })}
      </Badge>
    );
  }
  if (section === "masking") {
    return <Badge variant="success" size="xs">{t("settings.badge.enabled")}</Badge>;
  }
  if (section === "appearance") {
    return <Badge variant="outline" size="xs">{Math.round(uiScale * 100)}%</Badge>;
  }
  if (section === "behavior") {
    return <Badge variant="outline" size="xs">{t("settings.badge.runtime")}</Badge>;
  }
  return null;
}

export function Card({
  title,
  description,
  action,
  children,
}: {
  title: string;
  description?: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="mb-4 rounded-xl border border-border/70 bg-card/40">
      <div className="flex items-start gap-2 border-b border-border/60 px-4 py-3">
        <div className="min-w-0 flex-1">
          <h2 className="text-sm font-medium text-foreground">{title}</h2>
          {description ? (
            <p className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">
              {description}
            </p>
          ) : null}
        </div>
        {action}
      </div>
      <div className="p-4">{children}</div>
    </section>
  );
}

export function SettingRow({
  label,
  description,
  control,
}: {
  label: ReactNode;
  description?: string;
  control: ReactNode;
}) {
  return (
    <div className="flex items-center gap-4 py-2.5">
      <div className="min-w-0 flex-1">
        <div className="text-sm font-medium text-foreground/90">{label}</div>
        {description ? (
          <div className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">
            {description}
          </div>
        ) : null}
      </div>
      <div className="shrink-0">{control}</div>
    </div>
  );
}

export function PathRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-start gap-2">
      <span className="w-16 shrink-0 text-muted-foreground/45">{label}</span>
      <span className="min-w-0 flex-1 break-all">{value || "—"}</span>
    </div>
  );
}
