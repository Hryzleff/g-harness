import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Check, Download, FolderOpen, Globe, Loader2, Play, Plus, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { DlpPacksCard } from "@/components/panels/settings/dlp-packs-card";
import { Card, SettingRow } from "@/components/panels/settings/shared";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { Input, Textarea } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import type {
  DlpDownloadProgress,
  DlpModelKind,
  DlpTestResult,
  MaskingPolicy,
  SmartDlpStatus,
} from "@/lib/types";
import { formatBytes } from "@/lib/utils";

function dlpStageLabel(stage: string, t: ReturnType<typeof useT>["t"]): string {
  switch (stage) {
    case "runtime":
      return t("settings.masking.smartCard.stage.runtime");
    case "tokenizer":
      return t("settings.masking.smartCard.stage.tokenizer");
    case "model":
      return t("settings.masking.smartCard.stage.model");
    case "weights":
      return t("settings.masking.smartCard.stage.weights");
    case "done":
      return t("settings.masking.smartCard.stage.done");
    default:
      return stage;
  }
}

type BooleanMaskingKey = Exclude<keyof MaskingPolicy, "enabledPacks">;

export function MaskingSection() {
  const { t } = useT();
  const [policy, setPolicy] = useState<MaskingPolicy | null>(null);
  const [saving, setSaving] = useState(false);
  const [vaultTtlDays, setVaultTtlDays] = useState<number>(7);
  const [ttlSaving, setTtlSaving] = useState(false);
  const [purging, setPurging] = useState(false);
  const [dlpStatus, setDlpStatus] = useState<SmartDlpStatus | null>(null);
  const [busyModelId, setBusyModelId] = useState<string | null>(null);
  const [progress, setProgress] = useState<DlpDownloadProgress | null>(null);

  const [byomOpen, setByomOpen] = useState(false);
  const [byomTab, setByomTab] = useState<"local" | "http">("local");
  const [localDir, setLocalDir] = useState("");
  const [localName, setLocalName] = useState("");
  const [localKind, setLocalKind] = useState<"auto" | DlpModelKind>("auto");
  const [localThreshold, setLocalThreshold] = useState("0.45");
  const [httpName, setHttpName] = useState("");
  const [httpUrl, setHttpUrl] = useState("");
  const [httpLang, setHttpLang] = useState("ru");
  const [httpAuth, setHttpAuth] = useState("");
  const [httpThreshold, setHttpThreshold] = useState("0.5");
  const [byomSaving, setByomSaving] = useState(false);

  const [testInput, setTestInput] = useState(() => t("settings.masking.smartCard.testSample"));
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<DlpTestResult | null>(null);

  const setGlobalMaskingPolicy = useApp((state) => state.setGlobalMaskingPolicy);
  const refreshSmartDlpStatus = useApp((state) => state.refreshSmartDlpStatus);

  useEffect(() => {
    let alive = true;
    void api
      .getMaskingPolicy(null)
      .then((loaded) => {
        if (alive) {
          setPolicy(loaded);
          setGlobalMaskingPolicy(loaded);
        }
      })
      .catch((error: unknown) => {
        toast.error(t("settings.masking.loadError"), {
          description: error instanceof Error ? error.message : String(error),
        });
      });
    void api
      .getSmartDlpStatus()
      .then((loaded) => {
        if (alive) setDlpStatus(loaded);
      })
      .catch(() => {});
    void api
      .getVaultTtlDays()
      .then((days) => {
        if (alive) setVaultTtlDays(days);
      })
      .catch(() => {});

    let unlisten: (() => void) | null = null;
    void api
      .onDlpDownloadProgress((payload) => {
        if (alive) setProgress(payload);
      })
      .then((fn) => {
        if (alive) unlisten = fn;
        else fn();
      })
      .catch(() => {});

    return () => {
      alive = false;
      unlisten?.();
    };
  }, [t, setGlobalMaskingPolicy]);

  const update = async (patch: Partial<MaskingPolicy>) => {
    if (!policy || saving) return;
    const next: MaskingPolicy = { ...policy, ...patch };
    if (patch.reversible === false) next.smartEntities = false;
    if (patch.smartEntities === true) next.reversible = true;
    const previous = policy;
    setPolicy(next);
    setSaving(true);
    try {
      const saved = await api.setMaskingPolicy(null, next);
      setPolicy(saved);
      setGlobalMaskingPolicy(saved);
    } catch (error) {
      setPolicy(previous);
      toast.error(t("settings.masking.saveError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setSaving(false);
    }
  };

  const installModel = async (modelId: string) => {
    if (busyModelId || byomSaving) return;
    setBusyModelId(modelId);
    setProgress({ stage: "runtime", percent: 2 });
    try {
      const installed = await api.installSmartDlpModel(modelId);
      setDlpStatus(installed);
      setTestResult(null);
      await refreshSmartDlpStatus();
      toast.success(t("settings.masking.smartCard.installSuccess"));
    } catch (error) {
      toast.error(t("settings.masking.smartCard.installError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setBusyModelId(null);
      setProgress(null);
    }
  };

  const selectModel = async (modelId: string) => {
    if (busyModelId || byomSaving) return;
    setBusyModelId(modelId);
    try {
      const next = await api.selectSmartDlpModel(modelId);
      setDlpStatus(next);
      setTestResult(null);
      await refreshSmartDlpStatus();
      toast.success(t("settings.masking.smartCard.selectSuccess"));
    } catch (error) {
      toast.error(t("settings.masking.smartCard.selectError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setBusyModelId(null);
    }
  };

  const removeModel = async (modelId: string) => {
    if (busyModelId || byomSaving) return;
    setBusyModelId(modelId);
    try {
      const nextStatus = await api.removeSmartDlpModel(modelId);
      setDlpStatus(nextStatus);
      setTestResult(null);
      await refreshSmartDlpStatus();
      if (!nextStatus.installed && policy?.smartEntities) {
        await update({ smartEntities: false });
      }
      toast.success(t("settings.masking.smartCard.removeSuccess"));
    } catch (error) {
      toast.error(t("settings.masking.smartCard.removeError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setBusyModelId(null);
    }
  };

  const pickLocalFolder = async () => {
    try {
      const selected = await openDialog({ directory: true, multiple: false });
      if (typeof selected === "string" && selected.trim()) {
        setLocalDir(selected);
      }
    } catch {
      // Ignore canceled dialog.
    }
  };

  const submitLocalByom = async () => {
    if (!localDir.trim() || byomSaving) return;
    setByomSaving(true);
    setProgress({ stage: "runtime", percent: 5 });
    try {
      const parsedThreshold = Number.parseFloat(localThreshold);
      const next = await api.importLocalSmartDlpModel({
        sourceDir: localDir.trim(),
        name: localName.trim() || null,
        kind: localKind === "auto" ? null : localKind,
        threshold: Number.isFinite(parsedThreshold) ? parsedThreshold : null,
      });
      setDlpStatus(next);
      setTestResult(null);
      setByomOpen(false);
      setLocalDir("");
      setLocalName("");
      await refreshSmartDlpStatus();
      toast.success(t("settings.masking.smartCard.importSuccess"));
    } catch (error) {
      toast.error(t("settings.masking.smartCard.importError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setByomSaving(false);
      setProgress(null);
    }
  };

  const submitHttpByom = async () => {
    if (!httpName.trim() || !httpUrl.trim() || byomSaving) return;
    setByomSaving(true);
    try {
      const parsedThreshold = Number.parseFloat(httpThreshold);
      const next = await api.savePresidioSmartDlpEndpoint({
        name: httpName.trim(),
        endpointUrl: httpUrl.trim(),
        language: httpLang.trim() || "ru",
        authHeader: httpAuth.trim() || null,
        threshold: Number.isFinite(parsedThreshold) ? parsedThreshold : null,
      });
      setDlpStatus(next);
      setTestResult(null);
      setByomOpen(false);
      setHttpName("");
      setHttpUrl("");
      setHttpAuth("");
      await refreshSmartDlpStatus();
      toast.success(t("settings.masking.smartCard.saveHttpSuccess"));
    } catch (error) {
      toast.error(t("settings.masking.smartCard.saveHttpError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setByomSaving(false);
    }
  };

  const runModelTest = async () => {
    if (!testInput.trim() || testing) return;
    setTesting(true);
    try {
      const res = await api.testSmartDlpModel(testInput);
      setTestResult(res);
    } catch (error) {
      toast.error(t("settings.masking.smartCard.testError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setTesting(false);
    }
  };

  const updateVaultTtl = async (days: number) => {
    const previous = vaultTtlDays;
    setVaultTtlDays(days);
    setTtlSaving(true);
    try {
      const saved = await api.setVaultTtlDays(days);
      setVaultTtlDays(saved);
    } catch (error) {
      setVaultTtlDays(previous);
      toast.error(t("settings.masking.retention.saveError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setTtlSaving(false);
    }
  };

  const handlePurgeExpired = async () => {
    if (purging) return;
    setPurging(true);
    try {
      const count = await api.purgeExpiredVaults();
      if (count > 0) {
        toast.success(t("settings.masking.retention.purgeDone", { count }));
      } else {
        toast.info(t("settings.masking.retention.purgeEmpty"));
      }
    } catch (error) {
      toast.error(t("settings.masking.retention.saveError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setPurging(false);
    }
  };

  const rows: Array<[BooleanMaskingKey, string, string]> = [
    ["secrets", t("settings.masking.secrets.label"), t("settings.masking.secrets.description")],
    ["email", t("settings.masking.email.label"), t("settings.masking.email.description")],
    ["phone", t("settings.masking.phone.label"), t("settings.masking.phone.description")],
    [
      "personalId",
      t("settings.masking.personalId.label"),
      t("settings.masking.personalId.description"),
    ],
    [
      "reversible",
      t("settings.masking.reversible.label"),
      t("settings.masking.reversible.description"),
    ],
    [
      "smartEntities",
      t("settings.masking.smartEntities.label"),
      t("settings.masking.smartEntities.description"),
    ],
  ];

  const modelInstalled = dlpStatus?.installed ?? false;
  const models = dlpStatus?.models ?? [];

  return (
    <div className="space-y-4">
      <Card
        title={t("settings.masking.cardTitle")}
        description={t("settings.masking.cardDescription")}
        action={
          <Badge variant={policy?.secrets ? "success" : "outline"} size="xs">
            {policy === null
              ? "…"
              : policy.secrets
                ? t("settings.masking.secretsHidden")
                : t("settings.masking.secretsVisible")}
          </Badge>
        }
      >
        <div className="divide-y divide-border/60">
          {rows.map(([key, label, detail]) => {
            const disabled =
              policy === null ||
              saving ||
              (key === "smartEntities" && !modelInstalled && !policy.smartEntities);
            return (
              <SettingRow
                key={key}
                label={label}
                description={detail}
                control={
                  <Switch
                    checked={policy?.[key] ?? false}
                    disabled={disabled}
                    onCheckedChange={(checked) =>
                      void update({ [key]: checked } as Partial<MaskingPolicy>)
                    }
                    aria-label={label}
                  />
                }
              />
            );
          })}
          <SettingRow
            label={t("settings.masking.retention.label")}
            description={t("settings.masking.retention.description")}
            control={
              <div className="flex items-center gap-2">
                <select
                  value={vaultTtlDays}
                  disabled={ttlSaving}
                  onChange={(e) => void updateVaultTtl(Number(e.target.value))}
                  aria-label={t("settings.masking.retention.label")}
                  className="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground outline-none"
                >
                  <option value={0}>{t("settings.masking.retention.never")}</option>
                  <option value={1}>{t("settings.masking.retention.dayOne")}</option>
                  <option value={7}>{t("settings.masking.retention.days", { days: 7 })}</option>
                  <option value={30}>{t("settings.masking.retention.days", { days: 30 })}</option>
                  <option value={90}>{t("settings.masking.retention.days", { days: 90 })}</option>
                </select>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={purging || vaultTtlDays === 0}
                  onClick={() => void handlePurgeExpired()}
                >
                  {purging ? <Loader2 className="mr-1.5 size-3.5 animate-spin" /> : null}
                  {t("settings.masking.retention.purgeNow")}
                </Button>
              </div>
            }
          />
        </div>
      </Card>

      <DlpPacksCard policy={policy} saving={saving} onUpdatePolicy={update} />

      <Card
        title={t("settings.masking.smartCard.title")}
        description={t("settings.masking.smartCard.description")}
        action={
          <Badge variant={modelInstalled ? "success" : "outline"} size="xs">
            {dlpStatus === null
              ? "…"
              : !dlpStatus.supportedPlatform && !modelInstalled
                ? t("settings.masking.smartCard.unsupported")
                : modelInstalled
                  ? t("settings.masking.smartCard.installed", {
                      size: formatBytes(dlpStatus.diskBytes),
                    })
                  : t("settings.masking.smartCard.notInstalled")}
          </Badge>
        }
      >
        <div className="space-y-3">
          <div className="divide-y divide-border/60 rounded-md border border-border/70">
            {models.map((m) => {
              const isBusy = busyModelId === m.id;
              return (
                <div
                  key={m.id}
                  className="flex flex-wrap items-center justify-between gap-3 px-3 py-2.5"
                >
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="text-sm font-medium text-foreground">{m.name}</span>
                      {m.active && m.installed ? (
                        <Badge variant="success" size="xs">
                          <Check className="mr-0.5 size-3" />
                          {t("settings.masking.smartCard.active")}
                        </Badge>
                      ) : null}
                      <Badge variant="outline" size="xs">
                        {m.isNetwork ? (
                          <>
                            <Globe className="mr-0.5 size-3" />
                            {t("settings.masking.smartCard.network")}
                          </>
                        ) : (
                          t("settings.masking.smartCard.offline")
                        )}
                      </Badge>
                      {m.languages.length > 0 ? (
                        <span className="font-mono text-xs text-muted-foreground">
                          {m.languages.join("/")}
                        </span>
                      ) : null}
                      <span className="font-mono text-xs text-muted-foreground">
                        {m.installed && m.diskBytes > 0
                          ? formatBytes(m.diskBytes)
                          : m.approxSizeMb
                            ? `~${m.approxSizeMb} MB`
                            : null}
                      </span>
                    </div>
                    <div className="text-xs text-muted-foreground">{m.description}</div>
                    {isBusy && progress ? (
                      <div className="space-y-1 pt-1">
                        <div className="flex items-center justify-between text-xs text-muted-foreground">
                          <span>{dlpStageLabel(progress.stage, t)}</span>
                          <span className="font-mono tabular-nums">{progress.percent}%</span>
                        </div>
                        <div className="h-1.5 w-full overflow-hidden rounded-full bg-secondary">
                          <div
                            className="h-full rounded-full bg-primary transition-all duration-300"
                            style={{ width: `${Math.max(4, Math.min(100, progress.percent))}%` }}
                          />
                        </div>
                      </div>
                    ) : null}
                  </div>

                  <div className="flex shrink-0 items-center gap-1.5">
                    {!m.installed ? (
                      <Button
                        size="sm"
                        variant={m.id === "gliner-multi-pii-q8w" ? "default" : "outline"}
                        disabled={
                          Boolean(busyModelId) ||
                          byomSaving ||
                          !(dlpStatus?.supportedPlatform ?? true)
                        }
                        onClick={() => void installModel(m.id)}
                      >
                        {isBusy ? (
                          <>
                            <Loader2 className="mr-1.5 size-3.5 animate-spin" />
                            {t("settings.masking.smartCard.downloading", {
                              percent: progress?.percent ?? 0,
                            })}
                          </>
                        ) : (
                          <>
                            <Download className="mr-1.5 size-3.5" />
                            {t("settings.masking.smartCard.download")}
                          </>
                        )}
                      </Button>
                    ) : (
                      <>
                        {!m.active ? (
                          <Button
                            size="sm"
                            variant="outline"
                            disabled={Boolean(busyModelId) || byomSaving}
                            onClick={() => void selectModel(m.id)}
                          >
                            {isBusy ? <Loader2 className="mr-1.5 size-3.5 animate-spin" /> : null}
                            {t("settings.masking.smartCard.use")}
                          </Button>
                        ) : null}
                        <Button
                          size="sm"
                          variant="ghost"
                          disabled={Boolean(busyModelId) || byomSaving}
                          onClick={() => void removeModel(m.id)}
                          aria-label={t("settings.masking.smartCard.remove")}
                          title={t("settings.masking.smartCard.remove")}
                        >
                          {isBusy ? (
                            <Loader2 className="size-3.5 animate-spin" />
                          ) : (
                            <Trash2 className="size-3.5 text-muted-foreground" />
                          )}
                        </Button>
                      </>
                    )}
                  </div>
                </div>
              );
            })}
          </div>

          <div className="space-y-2">
            <Button
              size="sm"
              variant="outline"
              onClick={() => setByomOpen((v) => !v)}
              disabled={Boolean(busyModelId)}
            >
              <Plus className="mr-1.5 size-3.5" />
              {t("settings.masking.smartCard.byomToggle")}
            </Button>

            {byomOpen ? (
              <div className="space-y-3 rounded-md border border-border/70 bg-muted/20 p-3">
                <div className="flex items-center gap-1.5">
                  <Button
                    size="sm"
                    variant={byomTab === "local" ? "default" : "ghost"}
                    onClick={() => setByomTab("local")}
                  >
                    <FolderOpen className="mr-1.5 size-3.5" />
                    {t("settings.masking.smartCard.byomLocalTab")}
                  </Button>
                  <Button
                    size="sm"
                    variant={byomTab === "http" ? "default" : "ghost"}
                    onClick={() => setByomTab("http")}
                  >
                    <Globe className="mr-1.5 size-3.5" />
                    {t("settings.masking.smartCard.byomHttpTab")}
                  </Button>
                </div>

                {byomTab === "local" ? (
                  <div className="space-y-2.5">
                    <div className="space-y-1">
                      <label className="text-xs font-medium text-foreground">
                        {t("settings.masking.smartCard.localDirLabel")}
                      </label>
                      <div className="flex gap-2">
                        <Input
                          value={localDir}
                          onChange={(e) => setLocalDir(e.target.value)}
                          placeholder={t("settings.masking.smartCard.localDirPlaceholder")}
                          className="font-mono text-xs"
                        />
                        <Button
                          size="sm"
                          variant="outline"
                          type="button"
                          onClick={() => void pickLocalFolder()}
                        >
                          {t("settings.masking.smartCard.browse")}
                        </Button>
                      </div>
                    </div>

                    <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-foreground">
                          {t("settings.masking.smartCard.customNameLabel")}
                        </label>
                        <Input
                          value={localName}
                          onChange={(e) => setLocalName(e.target.value)}
                          placeholder={t("settings.masking.smartCard.customNamePlaceholder")}
                          className="text-xs"
                        />
                      </div>
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-foreground">
                          {t("settings.masking.smartCard.archLabel")}
                        </label>
                        <select
                          value={localKind}
                          onChange={(e) => setLocalKind(e.target.value as "auto" | DlpModelKind)}
                          className="h-9 w-full rounded-md border border-input bg-background px-2.5 text-xs text-foreground"
                        >
                          <option value="auto">{t("settings.masking.smartCard.archAuto")}</option>
                          <option value="gliner-span">
                            {t("settings.masking.smartCard.archGliner")}
                          </option>
                          <option value="token-classification">
                            {t("settings.masking.smartCard.archTokenClass")}
                          </option>
                        </select>
                      </div>
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-foreground">
                          {t("settings.masking.smartCard.thresholdLabel")}
                        </label>
                        <Input
                          type="number"
                          step="0.05"
                          min="0.05"
                          max="0.99"
                          value={localThreshold}
                          onChange={(e) => setLocalThreshold(e.target.value)}
                          className="font-mono text-xs"
                        />
                      </div>
                    </div>

                    {byomSaving && progress ? (
                      <div className="text-xs text-muted-foreground">
                        {dlpStageLabel(progress.stage, t)} ({progress.percent}%)
                      </div>
                    ) : null}

                    <Button
                      size="sm"
                      disabled={!localDir.trim() || byomSaving}
                      onClick={() => void submitLocalByom()}
                    >
                      {byomSaving ? <Loader2 className="mr-1.5 size-3.5 animate-spin" /> : null}
                      {t("settings.masking.smartCard.importLocal")}
                    </Button>
                  </div>
                ) : (
                  <div className="space-y-2.5">
                    <div className="rounded-md border border-border/70 bg-background/60 px-2.5 py-2 text-xs text-muted-foreground">
                      {t("settings.masking.smartCard.httpNotice")}
                    </div>
                    <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-foreground">
                          {t("settings.masking.smartCard.httpNameLabel")}
                        </label>
                        <Input
                          value={httpName}
                          onChange={(e) => setHttpName(e.target.value)}
                          placeholder={t("settings.masking.smartCard.httpNamePlaceholder")}
                          className="text-xs"
                        />
                      </div>
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-foreground">
                          {t("settings.masking.smartCard.httpUrlLabel")}
                        </label>
                        <Input
                          value={httpUrl}
                          onChange={(e) => setHttpUrl(e.target.value)}
                          placeholder={t("settings.masking.smartCard.httpUrlPlaceholder")}
                          className="font-mono text-xs"
                        />
                      </div>
                    </div>
                    <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-foreground">
                          {t("settings.masking.smartCard.httpLangLabel")}
                        </label>
                        <Input
                          value={httpLang}
                          onChange={(e) => setHttpLang(e.target.value)}
                          placeholder="ru"
                          className="font-mono text-xs"
                        />
                      </div>
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-foreground">
                          {t("settings.masking.smartCard.thresholdLabel")}
                        </label>
                        <Input
                          type="number"
                          step="0.05"
                          min="0.05"
                          max="0.99"
                          value={httpThreshold}
                          onChange={(e) => setHttpThreshold(e.target.value)}
                          className="font-mono text-xs"
                        />
                      </div>
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-foreground">
                          {t("settings.masking.smartCard.httpAuthLabel")}
                        </label>
                        <Input
                          type="password"
                          value={httpAuth}
                          onChange={(e) => setHttpAuth(e.target.value)}
                          placeholder={t("settings.masking.smartCard.httpAuthPlaceholder")}
                          className="font-mono text-xs"
                        />
                      </div>
                    </div>
                    <Button
                      size="sm"
                      disabled={!httpName.trim() || !httpUrl.trim() || byomSaving}
                      onClick={() => void submitHttpByom()}
                    >
                      {byomSaving ? <Loader2 className="mr-1.5 size-3.5 animate-spin" /> : null}
                      {t("settings.masking.smartCard.saveHttp")}
                    </Button>
                  </div>
                )}
              </div>
            ) : null}
          </div>

          {modelInstalled ? (
            <div className="space-y-2 rounded-md border border-border/70 bg-muted/15 p-3">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-medium text-foreground">
                  {t("settings.masking.smartCard.testTitle")}
                </span>
                {testResult ? (
                  <span className="font-mono text-xs text-muted-foreground">
                    {t("settings.masking.smartCard.testMeta", {
                      count: testResult.spans.length,
                      ms: testResult.elapsedMs,
                    })}
                  </span>
                ) : null}
              </div>
              <div className="flex items-start gap-2">
                <Textarea
                  rows={2}
                  value={testInput}
                  onChange={(e) => setTestInput(e.target.value)}
                  placeholder={t("settings.masking.smartCard.testPlaceholder")}
                  className="min-h-0 flex-1 text-xs"
                />
                <Button
                  size="sm"
                  variant="outline"
                  disabled={testing || !testInput.trim()}
                  onClick={() => void runModelTest()}
                >
                  {testing ? (
                    <Loader2 className="mr-1.5 size-3.5 animate-spin" />
                  ) : (
                    <Play className="mr-1.5 size-3.5" />
                  )}
                  {t("settings.masking.smartCard.testRun")}
                </Button>
              </div>
              {testResult ? (
                <div className="rounded-md bg-background/80 p-2 font-mono text-xs text-foreground">
                  {testResult.maskedText}
                </div>
              ) : null}
            </div>
          ) : null}
        </div>
      </Card>
    </div>
  );
}
