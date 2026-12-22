import { BuiltinActionType, Renderer, type ActionEvent, type OpenUIError } from "@openuidev/react-lang";
import { Check, Code2, Copy, Eye, LayoutGrid, TriangleAlert } from "lucide-react";
import { useCallback, useState } from "react";
import { toast } from "sonner";
import { isTauri, openExternalUrl } from "@/lib/api";
import { useT } from "@/lib/i18n";
import { formatOpenUiActionMessage, resolveOpenUiUrl } from "@/lib/openui/actions";
import { openuiLibrary } from "@/lib/openui/catalog";
import { useApp } from "@/lib/store";
import { cn, copyText } from "@/lib/utils";

function OpenUiCopyButton({ text }: { text: string }) {
  const { t } = useT();
  const [copied, setCopied] = useState(false);
  const onCopy = async () => {
    if (await copyText(text)) {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    }
  };
  return (
    <button
      type="button"
      onClick={onCopy}
      className="flex h-8 items-center gap-1 rounded px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
    >
      {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
      {copied ? t("markdown.copied") : t("markdown.copy")}
    </button>
  );
}

export function OpenUiBlock({
  code,
  streaming,
  sessionId,
}: {
  code: string;
  streaming: boolean;
  sessionId: string;
}) {
  const { t } = useT();
  const [view, setView] = useState<"preview" | "source">("preview");
  const [errors, setErrors] = useState<OpenUIError[]>([]);
  const [hasRoot, setHasRoot] = useState(true);

  const handleParseResult = useCallback((result: { root?: unknown } | null) => {
    setHasRoot(Boolean(result?.root));
  }, []);

  const handleAction = useCallback(
    (event: ActionEvent) => {
      if (event.type === BuiltinActionType.OpenUrl) {
        const safeUrl = resolveOpenUiUrl(event);
        if (!safeUrl) {
          toast.error(t("markdown.openuiBlockedUrl"));
          return;
        }
        if (isTauri && /^https?:\/\//i.test(safeUrl)) {
          void openExternalUrl(safeUrl).catch((cause) => {
            toast.error(cause instanceof Error ? cause.message : String(cause));
          });
        } else {
          window.open(safeUrl, "_blank", "noopener,noreferrer");
        }
        return;
      }

      if (event.type === BuiltinActionType.ContinueConversation) {
        const state = useApp.getState();
        if (sessionId && state.activeSessionId && state.activeSessionId !== sessionId) {
          toast.message(t("markdown.openuiInactiveSession"));
          return;
        }
        const targetSessionId = sessionId || state.activeSessionId;
        if (targetSessionId && state.isSessionBusy(targetSessionId)) {
          toast.message(t("markdown.openuiSessionBusy"));
          return;
        }
        const message = formatOpenUiActionMessage(event);
        if (!message) return;
        void state.send(message);
      }
    },
    [sessionId, t],
  );

  const fatalError = !streaming && !hasRoot && errors.length > 0 ? errors[0] : null;

  return (
    <div
      data-testid="openui-block"
      className="my-3 overflow-hidden rounded-lg border border-border bg-code"
    >
      <div className="flex items-center justify-between border-b border-border/70 px-3 py-1.5">
        <span className="flex items-center gap-1.5 font-mono text-xs uppercase tracking-[0.1em] text-muted-foreground">
          <LayoutGrid className="size-3.5" />
          {t("markdown.openuiLabel")}
          {streaming ? (
            <span className="normal-case tracking-normal text-muted-foreground/50">
              · {t("markdown.streaming")}
            </span>
          ) : null}
        </span>
        <div className="flex items-center gap-2">
          <div className="flex items-center gap-0.5 rounded border border-border/70 bg-muted/20 p-0.5">
            {(
              [
                { value: "preview", label: t("markdown.preview"), icon: <Eye className="size-3.5" /> },
                { value: "source", label: t("markdown.code"), icon: <Code2 className="size-3.5" /> },
              ] as const
            ).map((option) => (
              <button
                key={option.value}
                type="button"
                onClick={() => setView(option.value)}
                className={cn(
                  "flex h-8 items-center gap-1 rounded px-2 text-xs transition-colors",
                  view === option.value
                    ? "bg-background text-foreground shadow-sm"
                    : "text-muted-foreground hover:text-foreground",
                )}
              >
                {option.icon}
                {option.label}
              </button>
            ))}
          </div>
          <OpenUiCopyButton text={code} />
        </div>
      </div>

      {view === "source" ? (
        <pre className="max-h-[420px] overflow-auto px-3 py-2.5 font-mono text-[0.875rem] leading-relaxed text-foreground/85">
          <code>{code}</code>
        </pre>
      ) : fatalError ? (
        <div className="space-y-2 px-3 py-3">
          <div className="flex items-start gap-2 text-[0.8125rem] leading-relaxed text-destructive">
            <TriangleAlert className="mt-0.5 size-3.5 shrink-0" />
            <div>
              <div className="font-medium">{t("markdown.openuiError")}</div>
              <pre className="mt-1 whitespace-pre-wrap font-mono text-xs text-destructive/80">
                {fatalError.message}
              </pre>
            </div>
          </div>
          <pre className="max-h-[320px] overflow-auto rounded-md border border-border/70 bg-background/50 px-2.5 py-2 font-mono text-xs leading-relaxed text-foreground/80">
            <code>{code}</code>
          </pre>
        </div>
      ) : (
        <div className="bg-card/50 p-4">
          <Renderer
            library={openuiLibrary}
            response={code}
            isStreaming={streaming}
            publishObservability={false}
            onAction={handleAction}
            onError={setErrors}
            onParseResult={handleParseResult}
          />
        </div>
      )}
    </div>
  );
}
