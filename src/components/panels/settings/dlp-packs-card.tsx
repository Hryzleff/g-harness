import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Copy, FileUp, Loader2, Play, Plus, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { Card } from "@/components/panels/settings/shared";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { DlpPackInfo, DlpTestResult, MaskingPolicy } from "@/lib/types";

type DlpPacksCardProps = {
  policy: MaskingPolicy | null;
  saving: boolean;
  onUpdatePolicy: (patch: Partial<MaskingPolicy>) => Promise<void>;
};

export function DlpPacksCard({ policy, saving, onUpdatePolicy }: DlpPacksCardProps) {
  const { t } = useT();
  const [packs, setPacks] = useState<DlpPackInfo[]>([]);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [pasteOpen, setPasteOpen] = useState(false);
  const [pasteJson, setPasteJson] = useState("");
  const [importing, setImporting] = useState(false);

  const [testInput, setTestInput] = useState(() => t("settings.masking.packs.testSample"));
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<DlpTestResult | null>(null);

  const enabledPacksKey = policy?.enabledPacks?.join(",") ?? "";

  const refreshPacks = useCallback(async () => {
    try {
      const list = await api.listDlpPacks(null);
      setPacks(list);
    } catch {
      // Non-critical initial load; masking card already reports policy errors.
    }
  }, []);

  useEffect(() => {
    void enabledPacksKey;
    void refreshPacks();
  }, [enabledPacksKey, refreshPacks]);

  const togglePack = async (packId: string, checked: boolean) => {
    if (!policy || saving) return;
    const current = policy.enabledPacks ?? [];
    const next = checked
      ? Array.from(new Set([...current, packId]))
      : current.filter((id) => id !== packId);
    setTestResult(null);
    await onUpdatePolicy({ enabledPacks: next });
    await refreshPacks();
  };

  const handleImportFile = async () => {
    if (importing) return;
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (typeof selected !== "string" || !selected.trim()) return;
      setImporting(true);
      const imported = await api.importDlpPack({ filePath: selected, projectId: null });
      toast.success(t("settings.masking.packs.importSuccess", { name: imported.name }));
      if (policy && !policy.enabledPacks.includes(imported.id)) {
        await onUpdatePolicy({ enabledPacks: [...policy.enabledPacks, imported.id] });
      }
      setTestResult(null);
      await refreshPacks();
    } catch (error) {
      toast.error(t("settings.masking.packs.importError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setImporting(false);
    }
  };

  const handleImportPaste = async () => {
    if (importing || !pasteJson.trim()) return;
    setImporting(true);
    try {
      const imported = await api.importDlpPack({ rawJson: pasteJson, projectId: null });
      toast.success(t("settings.masking.packs.importSuccess", { name: imported.name }));
      setPasteJson("");
      setPasteOpen(false);
      if (policy && !policy.enabledPacks.includes(imported.id)) {
        await onUpdatePolicy({ enabledPacks: [...policy.enabledPacks, imported.id] });
      }
      setTestResult(null);
      await refreshPacks();
    } catch (error) {
      toast.error(t("settings.masking.packs.importError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setImporting(false);
    }
  };

  const handleCopyJson = async (packId: string) => {
    setBusyId(packId);
    try {
      const json = await api.exportDlpPack(packId, null);
      await navigator.clipboard.writeText(json);
      toast.success(t("settings.masking.packs.copiedJson"));
    } catch (error) {
      toast.error(t("settings.masking.packs.exportError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setBusyId(null);
    }
  };

  const handleDelete = async (packId: string) => {
    setBusyId(packId);
    try {
      const remaining = await api.deleteDlpPack(packId, null);
      setPacks(remaining);
      if (policy?.enabledPacks.includes(packId)) {
        await onUpdatePolicy({
          enabledPacks: policy.enabledPacks.filter((id) => id !== packId),
        });
      }
      setTestResult(null);
      toast.success(t("settings.masking.packs.deleted"));
    } catch (error) {
      toast.error(t("settings.masking.packs.deleteError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setBusyId(null);
    }
  };

  const runProfileTest = async () => {
    if (!testInput.trim() || testing) return;
    setTesting(true);
    try {
      const res = await api.testDlpProfile(testInput, null);
      setTestResult(res);
    } catch (error) {
      toast.error(t("settings.masking.packs.testError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setTesting(false);
    }
  };

  const activeCount = packs.filter((p) => p.enabled).length;

  const scopeLabel = (scope: string) => {
    if (scope === "global") return t("settings.masking.packs.scope.global");
    if (scope === "project") return t("settings.masking.packs.scope.project");
    return t("settings.masking.packs.scope.builtin");
  };

  return (
    <Card
      title={t("settings.masking.packs.title")}
      description={t("settings.masking.packs.description")}
      action={
        <Badge variant={activeCount > 0 ? "success" : "outline"} size="xs">
          {t("settings.masking.packs.activeCount", { count: activeCount })}
        </Badge>
      }
    >
      <div className="space-y-3">
        <div className="divide-y divide-border/60 rounded-md border border-border/70">
          {packs.map((pack) => {
            const busy = busyId === pack.id;
            return (
              <div key={pack.id} className="flex items-start justify-between gap-3 px-3 py-2.5">
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-sm font-medium text-foreground">{pack.name}</span>
                    <Badge variant="outline" size="xs" className="font-mono uppercase">
                      {pack.region}
                    </Badge>
                    <Badge variant="secondary" size="xs">
                      {scopeLabel(pack.scope)}
                    </Badge>
                  </div>
                  {pack.description ? (
                    <p className="text-xs leading-relaxed text-muted-foreground">
                      {pack.description}
                    </p>
                  ) : null}
                  <p className="font-mono text-xs text-muted-foreground/75">
                    {t("settings.masking.packs.meta", {
                      rules: pack.rulesCount,
                      terms: pack.termsCount,
                      stops: pack.stopWordsCount,
                    })}
                  </p>
                </div>

                <div className="flex shrink-0 items-center gap-1.5 pt-0.5">
                  <Button
                    type="button"
                    size="icon"
                    variant="ghost"
                    className="size-7 text-muted-foreground hover:text-foreground"
                    disabled={busy}
                    onClick={() => void handleCopyJson(pack.id)}
                    aria-label={t("settings.masking.packs.copyJson")}
                    title={t("settings.masking.packs.copyJson")}
                  >
                    <Copy className="size-3.5" />
                  </Button>
                  {pack.editable ? (
                    <Button
                      type="button"
                      size="icon"
                      variant="ghost"
                      className="size-7 text-muted-foreground hover:text-destructive"
                      disabled={busy}
                      onClick={() => void handleDelete(pack.id)}
                      aria-label={t("settings.masking.packs.delete")}
                      title={t("settings.masking.packs.delete")}
                    >
                      <Trash2 className="size-3.5" />
                    </Button>
                  ) : null}
                  <Switch
                    checked={pack.enabled}
                    disabled={policy === null || saving || busy}
                    onCheckedChange={(checked) => void togglePack(pack.id, checked)}
                    aria-label={pack.name}
                  />
                </div>
              </div>
            );
          })}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={importing}
            onClick={() => void handleImportFile()}
          >
            {importing ? (
              <Loader2 className="mr-1.5 size-3.5 animate-spin" />
            ) : (
              <FileUp className="mr-1.5 size-3.5" />
            )}
            {t("settings.masking.packs.importFile")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={() => setPasteOpen((v) => !v)}
          >
            <Plus className="mr-1.5 size-3.5" />
            {t("settings.masking.packs.pasteToggle")}
          </Button>
        </div>

        {pasteOpen ? (
          <div className="space-y-2 rounded-md border border-border/70 bg-muted/20 p-3">
            <Textarea
              rows={6}
              value={pasteJson}
              onChange={(e) => setPasteJson(e.target.value)}
              placeholder={t("settings.masking.packs.pastePlaceholder")}
              className="font-mono text-xs"
            />
            <Button
              type="button"
              size="sm"
              disabled={importing || !pasteJson.trim()}
              onClick={() => void handleImportPaste()}
            >
              {importing ? <Loader2 className="mr-1.5 size-3.5 animate-spin" /> : null}
              {t("settings.masking.packs.importSubmit")}
            </Button>
          </div>
        ) : null}

        <div className="space-y-2 rounded-md border border-border/70 bg-muted/15 p-3">
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-medium text-foreground">
              {t("settings.masking.packs.testTitle")}
            </span>
            {testResult ? (
              <span className="font-mono text-xs text-muted-foreground">
                {t("settings.masking.packs.testMeta", {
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
              placeholder={t("settings.masking.packs.testPlaceholder")}
              className="min-h-0 flex-1 text-xs"
            />
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={testing || !testInput.trim()}
              onClick={() => void runProfileTest()}
            >
              {testing ? (
                <Loader2 className="mr-1.5 size-3.5 animate-spin" />
              ) : (
                <Play className="mr-1.5 size-3.5" />
              )}
              {t("settings.masking.packs.testRun")}
            </Button>
          </div>
          {testResult ? (
            <div className="space-y-2">
              <div className="rounded-md bg-background/80 p-2 font-mono text-xs text-foreground">
                {testResult.maskedText}
              </div>
              {testResult.spans.length > 0 ? (
                <div className="flex flex-wrap gap-1.5">
                  {testResult.spans.map((span, idx) => (
                    <Badge
                      key={`${span.start}-${span.end}-${idx}`}
                      variant="outline"
                      size="xs"
                      className="font-mono"
                    >
                      {span.category}: {span.text}
                    </Badge>
                  ))}
                </div>
              ) : null}
            </div>
          ) : null}
        </div>
      </div>
    </Card>
  );
}
