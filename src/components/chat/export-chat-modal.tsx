import { Download, ShieldCheck, ShieldOff } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Modal } from "@/components/ui/modal";
import * as api from "@/lib/api";
import { sanitizeExportFilename } from "@/lib/command-palette";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import { cn } from "@/lib/utils";

export function ExportChatModal() {
  const { t } = useT();
  const sessionId = useApp((state) => state.exportChatSessionId);
  const sessions = useApp((state) => state.sessions);
  const closeExportChat = useApp((state) => state.closeExportChat);

  const [vaultCount, setVaultCount] = useState<number | null>(null);
  const [unmask, setUnmask] = useState(false);
  const [exporting, setExporting] = useState(false);

  const session = sessions.find((item) => item.id === sessionId);
  const defaultFilename = sanitizeExportFilename(session?.title ?? "chat");

  const runSave = async (
    targetSessionId: string,
    filename: string,
    shouldUnmask: boolean,
    closeOnError = false,
  ) => {
    setExporting(true);
    try {
      const path = await api.pickSaveFile(filename, "Markdown", ["md"]);
      if (!path) {
        closeExportChat();
        return;
      }
      const count = await api.exportSessionMarkdown(targetSessionId, path, shouldUnmask);
      toast.success(t("chat.export.successToast", { count }));
      closeExportChat();
    } catch (error) {
      toast.error(t("chat.export.errorToast"), {
        description: error instanceof Error ? error.message : String(error),
      });
      if (closeOnError) closeExportChat();
    } finally {
      setExporting(false);
    }
  };

  useEffect(() => {
    if (!sessionId) {
      setVaultCount(null);
      setUnmask(false);
      setExporting(false);
      return;
    }

    let cancelled = false;
    setVaultCount(null);
    setUnmask(false);

    void api
      .getSessionVault(sessionId)
      .then((entries) => {
        if (cancelled) return;
        if (entries.length === 0) {
          void runSave(sessionId, defaultFilename, false, true);
        } else {
          setVaultCount(entries.length);
        }
      })
      .catch(() => {
        if (cancelled) return;
        // If vault inspection fails, default safely to masked save flow.
        void runSave(sessionId, defaultFilename, false, true);
      });

    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionId]);

  if (!sessionId || vaultCount === null || vaultCount === 0) {
    return null;
  }

  return (
    <Modal
      open
      onOpenChange={(open) => {
        if (!open && !exporting) closeExportChat();
      }}
      title={t("chat.export.title")}
      description={t("chat.export.description")}
      footer={
        <>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={exporting}
            onClick={closeExportChat}
          >
            {t("common.cancel")}
          </Button>
          <Button
            type="button"
            size="sm"
            disabled={exporting}
            onClick={() => void runSave(sessionId, defaultFilename, unmask)}
          >
            <Download className="size-3.5" />
            {t("chat.export.submit")}
          </Button>
        </>
      }
    >
      <div className="space-y-2.5">
        <div className="rounded-lg border border-border/60 bg-muted/35 px-3 py-2 text-xs text-muted-foreground">
          {t("chat.export.vaultNotice", { count: vaultCount })}
        </div>

        <button
          type="button"
          onClick={() => setUnmask(false)}
          className={cn(
            "flex w-full items-start gap-2.5 rounded-lg border px-3 py-2.5 text-left transition-colors",
            !unmask
              ? "border-primary/60 bg-primary/8 text-foreground"
              : "border-border/70 bg-background/40 text-muted-foreground hover:bg-accent/40",
          )}
        >
          <ShieldCheck className="mt-0.5 size-4 shrink-0 text-primary" />
          <div className="min-w-0 flex-1">
            <div className="text-sm font-medium text-foreground">
              {t("chat.export.maskedTitle")}
            </div>
            <div className="mt-0.5 text-xs text-muted-foreground">
              {t("chat.export.maskedDescription")}
            </div>
          </div>
        </button>

        <button
          type="button"
          onClick={() => setUnmask(true)}
          className={cn(
            "flex w-full items-start gap-2.5 rounded-lg border px-3 py-2.5 text-left transition-colors",
            unmask
              ? "border-primary/60 bg-primary/8 text-foreground"
              : "border-border/70 bg-background/40 text-muted-foreground hover:bg-accent/40",
          )}
        >
          <ShieldOff className="mt-0.5 size-4 shrink-0 text-warning" />
          <div className="min-w-0 flex-1">
            <div className="text-sm font-medium text-foreground">
              {t("chat.export.unmaskedTitle")}
            </div>
            <div className="mt-0.5 text-xs text-muted-foreground">
              {t("chat.export.unmaskedDescription")}
            </div>
          </div>
        </button>
      </div>
    </Modal>
  );
}
