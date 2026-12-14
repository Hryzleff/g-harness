import { AlertTriangle, BarChart3, Bell } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import type { UsageAnalytics } from "@/lib/types";

export function SettingsUsageAndAlertsCard() {
  const { t } = useT();
  const desktopNotifications = useApp((state) => state.desktopNotifications);
  const setDesktopNotifications = useApp((state) => state.setDesktopNotifications);
  const [analytics, setAnalytics] = useState<UsageAnalytics | null>(null);
  const [budgetInput, setBudgetInput] = useState("");
  const [savingBudget, setSavingBudget] = useState(false);

  const loadAnalytics = async () => {
    try {
      const data = await api.getUsageAnalytics();
      setAnalytics(data);
      setBudgetInput(data.monthlyBudgetUsd != null ? String(data.monthlyBudgetUsd) : "");
    } catch {
      setAnalytics(null);
    }
  };

  useEffect(() => {
    void loadAnalytics();
  }, []);

  const handleSaveBudget = async () => {
    const trimmed = budgetInput.trim();
    let parsed: number | null = null;
    if (trimmed) {
      const num = Number(trimmed);
      if (!Number.isFinite(num) || num <= 0) {
        toast.error(t("settings.behavior.budget.errorToast"));
        return;
      }
      parsed = num;
    }
    setSavingBudget(true);
    try {
      await api.setMonthlyBudget(parsed);
      toast.success(t("settings.behavior.budget.savedToast"));
      await loadAnalytics();
    } catch (error) {
      toast.error(t("settings.behavior.budget.errorToast"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setSavingBudget(false);
    }
  };

  const overBudget =
    analytics?.monthlyBudgetUsd != null &&
    analytics.totalCost > analytics.monthlyBudgetUsd;

  return (
    <div className="mt-4 space-y-4">
      <div className="rounded-xl border border-border/70 bg-card/45 p-4">
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2 className="text-sm font-semibold text-foreground">
              {t("settings.behavior.notifications.title")}
            </h2>
            <p className="mt-0.5 text-xs text-muted-foreground">
              {t("settings.behavior.notifications.description")}
            </p>
          </div>
          <Bell className="size-4 shrink-0 text-muted-foreground" />
        </div>
        <div className="mt-3 flex items-center justify-between gap-4 border-t border-border/60 pt-3">
          <div className="min-w-0">
            <div className="text-sm font-medium text-foreground">
              {t("settings.behavior.notifications.label")}
            </div>
            <div className="text-xs text-muted-foreground">
              {t("settings.behavior.notifications.detail")}
            </div>
          </div>
          <Switch
            checked={desktopNotifications}
            onCheckedChange={(checked) => void setDesktopNotifications(checked)}
            aria-label={t("settings.behavior.notifications.label")}
          />
        </div>
      </div>

      <div className="rounded-xl border border-border/70 bg-card/45 p-4">
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2 className="text-sm font-semibold text-foreground">
              {t("settings.behavior.budget.title")}
            </h2>
            <p className="mt-0.5 text-xs text-muted-foreground">
              {t("settings.behavior.budget.description")}
            </p>
          </div>
          {overBudget ? (
            <Badge variant="warning" size="xs" className="gap-1">
              <AlertTriangle className="size-3" />
              {t("settings.usage.budgetExceeded")}
            </Badge>
          ) : null}
        </div>
        <div className="mt-3 flex items-center gap-2 border-t border-border/60 pt-3">
          <Input
            value={budgetInput}
            onChange={(e) => setBudgetInput(e.target.value)}
            placeholder={t("settings.behavior.budget.placeholder")}
            className="max-w-[16rem] font-mono text-sm"
          />
          <Button
            type="button"
            size="sm"
            disabled={savingBudget}
            onClick={() => void handleSaveBudget()}
          >
            {t("settings.behavior.budget.save")}
          </Button>
        </div>
      </div>

      <div className="rounded-xl border border-border/70 bg-card/45 p-4">
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2 className="text-sm font-semibold text-foreground">
              {t("settings.usage.title")}
            </h2>
            <p className="mt-0.5 text-xs text-muted-foreground">
              {t("settings.usage.description")}
            </p>
          </div>
          <BarChart3 className="size-4 shrink-0 text-muted-foreground" />
        </div>

        <div className="mt-3 grid grid-cols-2 gap-3 border-t border-border/60 pt-3">
          <div className="rounded-lg border border-border/60 bg-background/40 px-3 py-2">
            <div className="text-xs text-muted-foreground">
              {t("settings.usage.totalTokens")}
            </div>
            <div className="mt-0.5 font-mono text-base font-semibold text-foreground">
              {(analytics?.totalTokens ?? 0).toLocaleString()}
            </div>
          </div>
          <div className="rounded-lg border border-border/60 bg-background/40 px-3 py-2">
            <div className="text-xs text-muted-foreground">
              {t("settings.usage.totalCost")}
            </div>
            <div className="mt-0.5 font-mono text-base font-semibold text-foreground">
              ${(analytics?.totalCost ?? 0).toFixed(4)}
            </div>
          </div>
        </div>

        {analytics && (analytics.byModel.length > 0 || analytics.byProject.length > 0) ? (
          <div className="mt-3 grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <div className="text-xs font-medium text-muted-foreground">
                {t("settings.usage.byModel")}
              </div>
              {analytics.byModel.slice(0, 6).map((row) => (
                <div
                  key={row.modelId}
                  className="flex items-center justify-between gap-2 rounded border border-border/50 bg-background/30 px-2.5 py-1.5 text-xs"
                >
                  <span className="truncate font-mono text-foreground/85">{row.modelId}</span>
                  <span className="shrink-0 font-mono text-muted-foreground">
                    {row.totalTokens.toLocaleString()} · ${row.totalCost.toFixed(3)}
                  </span>
                </div>
              ))}
            </div>
            <div className="space-y-1.5">
              <div className="text-xs font-medium text-muted-foreground">
                {t("settings.usage.byProject")}
              </div>
              {analytics.byProject.slice(0, 6).map((row) => (
                <div
                  key={row.projectId ?? "outside"}
                  className="flex items-center justify-between gap-2 rounded border border-border/50 bg-background/30 px-2.5 py-1.5 text-xs"
                >
                  <span className="truncate text-foreground/85">
                    {row.projectName || t("settings.usage.noProject")}
                  </span>
                  <span className="shrink-0 font-mono text-muted-foreground">
                    {row.totalTokens.toLocaleString()} · ${row.totalCost.toFixed(3)}
                  </span>
                </div>
              ))}
            </div>
          </div>
        ) : (
          <div className="mt-3 py-4 text-center text-xs text-muted-foreground/70">
            {t("settings.usage.empty")}
          </div>
        )}
      </div>
    </div>
  );
}
