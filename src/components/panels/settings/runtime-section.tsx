import { ClipboardList, RefreshCw } from "lucide-react";
import { useState } from "react";
import pkg from "../../../../package.json";
import { Card, PathRow, SettingRow } from "@/components/panels/settings/shared";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { useApp } from "@/lib/store";
import type { AuditEvent, UpdateCheckResult } from "@/lib/types";
import { cn } from "@/lib/utils";

export function RuntimeSection({
  pi,
  dbPath,
  audit,
  checking,
  onCheck,
  warmSpare,
  onWarmSpare,
}: {
  pi: ReturnType<typeof useApp.getState>["pi"];
  dbPath: string;
  audit: AuditEvent[];
  checking: boolean;
  onCheck: () => void;
  warmSpare: boolean;
  onWarmSpare: (enabled: boolean) => void;
}) {
  const { t, locale } = useT();
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [updateError, setUpdateError] = useState<string | null>(null);

  const onCheckUpdates = async () => {
    setCheckingUpdates(true);
    setUpdateError(null);
    try {
      const res = await api.checkForUpdates();
      setUpdateInfo(res);
    } catch (error) {
      setUpdateError(error instanceof Error ? error.message : String(error));
    } finally {
      setCheckingUpdates(false);
    }
  };

  return (
    <>
      <Card
        title={t("settings.runtime.piCard.title")}
        description={t("settings.runtime.piCard.description")}
        action={
          <Button variant="ghost" size="sm" onClick={onCheck} disabled={checking}>
            <RefreshCw className={cn("size-3.5", checking && "animate-spin")} />
            {t("settings.runtime.piCard.check")}
          </Button>
        }
      >
        <div className="divide-y divide-border/60">
          <SettingRow
            label={t("settings.runtime.piCard.statusLabel")}
            description={pi?.detail}
            control={
              <Badge variant={pi?.mode === "rpc" ? "success" : "warning"} size="xs">
                {pi?.mode === "rpc" ? t("settings.badge.ready") : t("settings.badge.blocked")}
              </Badge>
            }
          />
          <SettingRow
            label={t("settings.runtime.piCard.binaryLabel")}
            description={t("settings.runtime.piCard.binaryDescription")}
            control={
              <span className="max-w-[20rem] truncate font-mono text-[0.8125rem] text-muted-foreground">
                {pi?.binaryPath ?? t("settings.runtime.piCard.notFound")}
              </span>
            }
          />
          <SettingRow
            label={t("settings.runtime.piCard.versionLabel")}
            description={t("settings.runtime.piCard.versionDescription")}
            control={
              <span className="font-mono text-[0.8125rem] text-muted-foreground">
                {pi?.version ?? "—"}
              </span>
            }
          />
        </div>
      </Card>

      <Card
        title={t("settings.runtime.paths.title")}
        description={t("settings.runtime.paths.description")}
      >
        <div className="space-y-2 font-mono text-[0.8125rem] text-muted-foreground">
          <PathRow label="SQLite" value={dbPath} />
        </div>
      </Card>

      <Card
        title={t("settings.runtime.warmSpare.title")}
        description={t("settings.runtime.warmSpare.description")}
        action={
          <Badge variant={warmSpare ? "success" : "outline"} size="xs">
            {warmSpare ? t("settings.badge.on") : t("settings.badge.off")}
          </Badge>
        }
      >
        <div className="divide-y divide-border/60">
          <SettingRow
            label={t("settings.runtime.warmSpare.label")}
            description={t("settings.runtime.warmSpare.detail")}
            control={
              <Switch
                checked={warmSpare}
                onCheckedChange={(enabled) => onWarmSpare(enabled)}
                aria-label={t("settings.runtime.warmSpare.label")}
              />
            }
          />
        </div>
      </Card>

      <Card
        title={t("settings.runtime.updates.title")}
        description={t("settings.runtime.updates.description")}
        action={
          <Button
            variant="ghost"
            size="sm"
            onClick={() => void onCheckUpdates()}
            disabled={checkingUpdates}
          >
            <RefreshCw className={cn("size-3.5", checkingUpdates && "animate-spin")} />
            {checkingUpdates
              ? t("settings.runtime.updates.checking")
              : t("settings.runtime.updates.check")}
          </Button>
        }
      >
        <div className="space-y-2 text-xs">
          {updateInfo ? (
            updateInfo.updateAvailable ? (
              <div className="space-y-1.5 rounded-lg border border-amber-500/35 bg-amber-500/10 p-3">
                <div className="font-medium text-foreground">
                  {t("settings.runtime.updates.available", {
                    latest: updateInfo.latestVersion ?? "",
                  })}
                </div>
                {updateInfo.notes ? (
                  <p className="whitespace-pre-wrap text-[0.75rem] text-muted-foreground">
                    {updateInfo.notes}
                  </p>
                ) : null}
                {updateInfo.releaseUrl ? (
                  <a
                    href={updateInfo.releaseUrl}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex text-xs font-medium text-primary underline underline-offset-4"
                  >
                    {t("settings.runtime.updates.openRelease")}
                  </a>
                ) : null}
              </div>
            ) : (
              <div className="rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-foreground">
                {t("settings.runtime.updates.upToDate", { version: updateInfo.currentVersion })}
              </div>
            )
          ) : null}
          {updateError ? (
            <div className="rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2 text-destructive">
              {updateError}
            </div>
          ) : null}
          {!updateInfo && !updateError ? (
            <div className="text-muted-foreground">
              {t("settings.runtime.updates.currentVersion")}:{" "}
              <span className="font-mono text-foreground">v{pkg.version}</span>
            </div>
          ) : null}
        </div>
      </Card>

      <Card
        title={t("settings.runtime.audit.title")}
        description={t("settings.runtime.audit.description")}
        action={<Badge variant="outline" size="xs">SQLite</Badge>}
      >
        <div className="space-y-1">
          {audit.map((event) => (
            <div
              key={event.id}
              className="flex items-start gap-2 rounded-md border border-border/55 bg-background/25 px-2.5 py-1.5"
            >
              <ClipboardList className="mt-0.5 size-3.5 shrink-0 text-muted-foreground/50" />
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2">
                  <span className="font-mono text-xs text-foreground/75">{event.kind}</span>
                  <span className="text-xs text-muted-foreground/45">
                    {new Date(event.createdAt).toLocaleString(locale === "ru" ? "ru-RU" : "en-US")}
                  </span>
                </div>
                <div className="truncate font-mono text-[0.8125rem] text-muted-foreground/50">
                  {event.payload || "—"}
                </div>
              </div>
            </div>
          ))}
          {audit.length === 0 ? (
            <div className="py-4 text-center text-[0.8125rem] text-muted-foreground/55">
              {t("settings.runtime.audit.empty")}
            </div>
          ) : null}
        </div>
      </Card>
    </>
  );
}
