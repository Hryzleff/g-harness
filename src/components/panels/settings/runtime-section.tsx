import { ArrowDownCircle, ClipboardList, Loader2, RefreshCw, RotateCw } from "lucide-react";
import pkg from "../../../../package.json";
import { Card, PathRow, SettingRow } from "@/components/panels/settings/shared";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import type { AuditEvent } from "@/lib/types";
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
  const appUpdate = useApp((state) => state.appUpdate);
  const checkAppUpdate = useApp((state) => state.checkAppUpdate);
  const installAppUpdate = useApp((state) => state.installAppUpdate);
  const restartToApplyUpdate = useApp((state) => state.restartToApplyUpdate);
  const anyBusy = useApp((state) => state.hasAnyBusySession());

  const checkingUpdates = appUpdate.status === "checking";
  const installingUpdates =
    appUpdate.status === "downloading" || appUpdate.status === "installing";
  const cleanVersion = (appUpdate.version ?? "").replace(/^v/i, "");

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
            onClick={() => void checkAppUpdate({ silent: false })}
            disabled={checkingUpdates || installingUpdates}
          >
            <RefreshCw className={cn("size-3.5", checkingUpdates && "animate-spin")} />
            {checkingUpdates
              ? t("settings.runtime.updates.checking")
              : t("settings.runtime.updates.check")}
          </Button>
        }
      >
        <div className="space-y-2.5 text-xs">
          {appUpdate.status === "available" && cleanVersion ? (
            <div className="space-y-2 rounded-lg border border-border bg-muted/35 p-3">
              <div className="flex items-center justify-between gap-2">
                <span className="font-medium text-foreground">
                  {t("settings.runtime.updates.available", { latest: cleanVersion })}
                </span>
                <Button
                  size="sm"
                  disabled={anyBusy}
                  title={anyBusy ? t("update.busyGuard") : undefined}
                  onClick={() => void installAppUpdate()}
                >
                  <ArrowDownCircle className="size-3.5" />
                  {t("update.installNow", { version: cleanVersion })}
                </Button>
              </div>
              {appUpdate.notes ? (
                <p className="whitespace-pre-wrap text-xs leading-relaxed text-muted-foreground">
                  {appUpdate.notes}
                </p>
              ) : null}
            </div>
          ) : null}

          {installingUpdates ? (
            <div className="space-y-2 rounded-lg border border-border bg-muted/35 p-3">
              <div className="flex items-center gap-2 font-mono text-xs tabular-nums text-foreground">
                <Loader2 className="size-3.5 animate-spin text-muted-foreground" />
                <span>
                  {appUpdate.status === "installing"
                    ? t("update.installing", { version: cleanVersion })
                    : appUpdate.percent != null
                      ? t("update.downloading", {
                          version: cleanVersion,
                          percent: appUpdate.percent,
                        })
                      : t("update.downloadingUnknown", { version: cleanVersion })}
                </span>
              </div>
              <div className="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                <div
                  className="h-full rounded-full bg-foreground/75 transition-all duration-150"
                  style={{
                    width: `${appUpdate.status === "installing" ? 100 : (appUpdate.percent ?? 20)}%`,
                  }}
                />
              </div>
            </div>
          ) : null}

          {appUpdate.status === "ready" && cleanVersion ? (
            <div className="flex items-center justify-between gap-3 rounded-lg border border-success/35 bg-success/10 p-3">
              <span className="text-foreground">
                {t("update.readyNote", { version: cleanVersion })}
              </span>
              <Button
                size="sm"
                disabled={anyBusy}
                title={anyBusy ? t("update.busyGuard") : undefined}
                onClick={() => void restartToApplyUpdate()}
              >
                <RotateCw className="size-3.5" />
                {t("update.restart", { version: cleanVersion })}
              </Button>
            </div>
          ) : null}

          {appUpdate.status === "up-to-date" ? (
            <div className="rounded-lg border border-success/30 bg-success/10 px-3 py-2 text-foreground">
              {t("settings.runtime.updates.upToDate", {
                version: appUpdate.currentVersion ?? pkg.version,
              })}
            </div>
          ) : null}

          {appUpdate.error ? (
            <div className="rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2 text-destructive">
              {appUpdate.error}
            </div>
          ) : null}

          {appUpdate.status === "idle" || appUpdate.status === "checking" ? (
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
