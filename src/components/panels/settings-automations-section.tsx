import { FolderOpen, Play, Plus, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { InlineConfirmButton } from "@/components/ui/inline-confirm";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import type { ScheduledJob } from "@/lib/types";

export function SettingsAutomationsSection() {
  const { t, locale } = useT();
  const projects = useApp((s) => s.projects);
  const [jobs, setJobs] = useState<ScheduledJob[]>([]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);

  const [name, setName] = useState("");
  const [command, setCommand] = useState("");
  const [cwd, setCwd] = useState("");
  const [intervalMinutes, setIntervalMinutes] = useState("60");
  const [projectId, setProjectId] = useState("");

  const loadJobs = useCallback(async () => {
    setLoading(true);
    try {
      const list = await api.listScheduledJobs();
      setJobs(list);
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("settings.automations.loadError"));
    } finally {
      setLoading(false);
    }
  }, [t]);

  useEffect(() => {
    void loadJobs();
  }, [loadJobs]);

  const handleCreate = async () => {
    const minutes = Number.parseInt(intervalMinutes, 10);
    if (!name.trim() || !command.trim() || !Number.isFinite(minutes) || minutes < 1) {
      return;
    }
    setBusy(true);
    try {
      const created = await api.upsertScheduledJob({
        name: name.trim(),
        command: command.trim(),
        cwd: cwd.trim() || null,
        projectId: projectId || null,
        intervalMinutes: minutes,
        enabled: true,
      });
      setJobs((prev) => [created, ...prev.filter((item) => item.id !== created.id)]);
      setName("");
      setCommand("");
      setCwd("");
      setIntervalMinutes("60");
      toast.success(t("settings.automations.createdToast"));
    } catch (error) {
      toast.error(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  const handleToggle = async (job: ScheduledJob, enabled: boolean) => {
    try {
      const updated = await api.upsertScheduledJob({
        id: job.id,
        name: job.name,
        projectId: job.projectId ?? null,
        command: job.command,
        cwd: job.cwd ?? null,
        intervalMinutes: job.intervalMinutes,
        enabled,
      });
      setJobs((prev) => prev.map((item) => (item.id === updated.id ? updated : item)));
    } catch (error) {
      toast.error(error instanceof Error ? error.message : String(error));
    }
  };

  const handleRunNow = async (job: ScheduledJob) => {
    try {
      const task = await api.runScheduledJobNow(job.id);
      toast.success(t("settings.automations.triggeredToast", { title: task.title || job.name }));
      await loadJobs();
    } catch (error) {
      toast.error(error instanceof Error ? error.message : String(error));
    }
  };

  const handleDelete = async (id: string) => {
    try {
      await api.deleteScheduledJob(id);
      setJobs((prev) => prev.filter((item) => item.id !== id));
      toast.success(t("settings.automations.deletedToast"));
    } catch (error) {
      toast.error(error instanceof Error ? error.message : String(error));
    }
  };

  const pickCwd = async () => {
    const folder = await api.pickFolder();
    if (folder) setCwd(folder);
  };

  return (
    <div className="space-y-4">
      <div className="rounded-xl border border-border/75 bg-card/45 p-4 space-y-3">
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <label className="space-y-1">
            <span className="text-xs text-muted-foreground">
              {t("settings.automations.nameLabel")}
            </span>
            <Input
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t("settings.automations.namePlaceholder")}
            />
          </label>
          <label className="space-y-1">
            <span className="text-xs text-muted-foreground">
              {t("settings.automations.intervalLabel")}
            </span>
            <Input
              type="number"
              min={1}
              max={10080}
              value={intervalMinutes}
              onChange={(e) => setIntervalMinutes(e.target.value)}
            />
          </label>
        </div>

        <label className="block space-y-1">
          <span className="text-xs text-muted-foreground">
            {t("settings.automations.commandLabel")}
          </span>
          <Input
            value={command}
            onChange={(e) => setCommand(e.target.value)}
            placeholder={t("settings.automations.commandPlaceholder")}
            className="font-mono text-xs"
          />
        </label>

        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <label className="space-y-1">
            <span className="text-xs text-muted-foreground">
              {t("settings.automations.projectLabel")}
            </span>
            <select
              value={projectId}
              onChange={(e) => setProjectId(e.target.value)}
              className="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-xs shadow-xs focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
            >
              <option value="">{t("settings.automations.globalProject")}</option>
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>

          <label className="space-y-1">
            <span className="text-xs text-muted-foreground">
              {t("settings.automations.cwdLabel")}
            </span>
            <div className="flex items-center gap-1.5">
              <Input
                value={cwd}
                onChange={(e) => setCwd(e.target.value)}
                placeholder={t("settings.automations.cwdPlaceholder")}
                className="font-mono text-xs"
              />
              <Button type="button" variant="outline" size="sm" onClick={() => void pickCwd()}>
                <FolderOpen className="size-3.5" />
                {t("settings.automations.pickCwd")}
              </Button>
            </div>
          </label>
        </div>

        <div className="flex justify-end pt-1">
          <Button
            type="button"
            size="sm"
            disabled={busy || !name.trim() || !command.trim()}
            onClick={() => void handleCreate()}
          >
            <Plus className="size-3.5" />
            {t("settings.automations.add")}
          </Button>
        </div>
      </div>

      <div className="rounded-xl border border-border/75 bg-card/40 overflow-hidden">
        {loading ? (
          <div className="px-4 py-6 text-center text-xs text-muted-foreground">…</div>
        ) : jobs.length === 0 ? (
          <div className="px-4 py-6 text-center text-xs text-muted-foreground">
            {t("settings.automations.empty")}
          </div>
        ) : (
          <div className="divide-y divide-border/50">
            {jobs.map((job) => (
              <div key={job.id} className="flex items-start justify-between gap-3 px-4 py-3">
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-sm font-medium text-foreground">{job.name}</span>
                    <span className="rounded bg-muted px-1.5 py-0.5 text-xs text-muted-foreground">
                      {t("settings.automations.everyMinutes", { minutes: job.intervalMinutes })}
                    </span>
                    {job.lastStatus ? (
                      <span className="rounded bg-accent px-1.5 py-0.5 text-xs text-foreground/80">
                        {job.lastStatus}
                      </span>
                    ) : null}
                  </div>
                  <div className="truncate font-mono text-xs text-muted-foreground">
                    {job.command}
                  </div>
                  <div className="text-xs text-muted-foreground/75">
                    {job.lastRunAt
                      ? t("settings.automations.lastRun", {
                          time: new Date(job.lastRunAt).toLocaleString(
                            locale === "ru" ? "ru-RU" : "en-US",
                          ),
                        })
                      : t("settings.automations.neverRun")}
                  </div>
                </div>

                <div className="flex shrink-0 items-center gap-2">
                  <Switch
                    checked={job.enabled}
                    onCheckedChange={(checked) => void handleToggle(job, checked)}
                  />
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    onClick={() => void handleRunNow(job)}
                  >
                    <Play className="size-3" />
                    {t("settings.automations.runNow")}
                  </Button>
                  <InlineConfirmButton
                    onConfirm={() => void handleDelete(job.id)}
                    className="flex size-7 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-destructive/10 hover:text-destructive"
                    ariaLabel={t("settings.automations.deleteAria")}
                  >
                    <Trash2 className="size-3.5" />
                  </InlineConfirmButton>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
