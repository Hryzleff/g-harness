import { Check, Code2, Copy, Eye, PanelRightOpen, TriangleAlert } from "lucide-react";
import {
  createContext,
  isValidElement,
  useContext,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type ReactElement,
  type ReactNode,
} from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import rehypeHighlight from "rehype-highlight";
import rehypeSanitize from "rehype-sanitize";
import type { Options as SanitizeSchema } from "rehype-sanitize";
import remarkGfm from "remark-gfm";
import { toast } from "sonner";
import { isTauri, openExternalUrl, openProjectPath } from "@/lib/api";
import { useT } from "@/lib/i18n";
import {
  HTML_PREVIEW_SANDBOX,
  htmlSrcDoc,
  isFenceClosed,
  sanitizeLink,
  sanitizeSchema,
} from "@/lib/markdown-safety";
import { fileLinkTarget, remarkFilePaths } from "@/lib/remark-file-paths";
import { useApp } from "@/lib/store";
import { cn, copyText } from "@/lib/utils";
import { OpenUiBlock } from "./openui-block";

const LANGUAGE_LABELS: Record<string, string> = {
  sql: "SQL",
  ts: "TypeScript",
  typescript: "TypeScript",
  js: "JavaScript",
  javascript: "JavaScript",
  json: "JSON",
  python: "Python",
  py: "Python",
  bash: "Shell",
  sh: "Shell",
  mermaid: "Mermaid",
  html: "HTML",
  openui: "Interactive UI",
  "openui-lang": "Interactive UI",
};

function flattenText(node: ReactNode): string {
  if (node === null || node === undefined || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(flattenText).join("");
  if (isValidElement<{ children?: ReactNode }>(node)) return flattenText(node.props.children);
  return "";
}

function useDarkTheme(): boolean {
  const [dark, setDark] = useState(
    () => typeof document !== "undefined" && document.documentElement.classList.contains("dark"),
  );
  useEffect(() => {
    if (typeof document === "undefined") return;
    const observer = new MutationObserver(() =>
      setDark(document.documentElement.classList.contains("dark")),
    );
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });
    return () => observer.disconnect();
  }, []);
  return dark;
}

function CopyButton({ text }: { text: string }) {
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

function ViewToggle({
  view,
  onChange,
  previewLabel,
  codeLabel,
}: {
  view: "preview" | "source";
  onChange: (view: "preview" | "source") => void;
  previewLabel?: string;
  codeLabel?: string;
}) {
  const { t } = useT();
  const options: Array<{ value: "preview" | "source"; label: string; icon: ReactNode }> = [
    {
      value: "preview",
      label: previewLabel ?? t("markdown.preview"),
      icon: <Eye className="size-3.5" />,
    },
    {
      value: "source",
      label: codeLabel ?? t("markdown.code"),
      icon: <Code2 className="size-3.5" />,
    },
  ];
  return (
    <div className="flex items-center gap-0.5 rounded border border-border/70 bg-muted/20 p-0.5">
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          onClick={() => onChange(option.value)}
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
  );
}

function CodeSource({ code }: { code: string }) {
  return (
    <pre className="max-h-[420px] overflow-auto px-3 py-2.5 font-mono text-[0.875rem] leading-relaxed text-foreground/85">
      <code>{code}</code>
    </pre>
  );
}

/**
 * True while the message still has an open fence. Preview-triggered blocks then
 * render their source instead: rebuilding an iframe `srcDoc` re-runs a possibly
 * half-written script on every chunk, and re-rendering Mermaid on every chunk is
 * pure waste. The preview appears once the fence closes.
 */
const StreamingMarkdownContext = createContext(false);
const MarkdownSessionContext = createContext("");

/** Source view of a preview block whose fence is still streaming in. */
function StreamingFence({ label, code }: { label: string; code: string }) {
  const { t } = useT();
  return (
    <div className="my-3 overflow-hidden rounded-lg border border-border bg-code">
      <div className="flex items-center justify-between border-b border-border/70 px-3 py-1.5">
        <span className="flex items-center gap-1.5 font-mono text-xs uppercase tracking-[0.1em] text-muted-foreground">
          {label}
          <span className="normal-case tracking-normal text-muted-foreground/50">
            · {t("markdown.streaming")}
          </span>
        </span>
        <CopyButton text={code} />
      </div>
      <CodeSource code={code} />
    </div>
  );
}

function MermaidBlock({ code }: { code: string }) {
  const { t } = useT();
  const dark = useDarkTheme();
  const streaming = useContext(StreamingMarkdownContext);
  const [view, setView] = useState<"preview" | "source">("preview");
  const [svg, setSvg] = useState("");
  const [error, setError] = useState<string | null>(null);
  const baseId = useId().replace(/[^a-zA-Z0-9]/g, "");
  const renderCounter = useRef(0);

  useEffect(() => {
    // A half-written diagram is never rendered: it would be replaced on the next
    // chunk anyway, and an incomplete source usually fails just to flash an error.
    if (streaming) return;
    let active = true;
    setError(null);
    void (async () => {
      try {
        const mermaid = (await import("mermaid")).default;
        mermaid.initialize({
          startOnLoad: false,
          securityLevel: "strict",
          theme: dark ? "dark" : "default",
          fontFamily: "Inter Variable, Inter, sans-serif",
        });
        renderCounter.current += 1;
        const { svg: rendered } = await mermaid.render(
          `mermaid-${baseId}-${renderCounter.current}`,
          code,
        );
        if (active) setSvg(rendered);
      } catch (cause) {
        if (active) {
          setSvg("");
          setError(cause instanceof Error ? cause.message : String(cause));
        }
      }
    })();
    return () => {
      active = false;
    };
  }, [code, dark, baseId, streaming]);

  if (streaming) return <StreamingFence label="Mermaid" code={code} />;

  return (
    <div className="my-3 overflow-hidden rounded-lg border border-border bg-code">
      <div className="flex items-center justify-between border-b border-border/70 px-3 py-1.5">
        <span className="font-mono text-xs uppercase tracking-[0.1em] text-muted-foreground">
          Mermaid
        </span>
        <div className="flex items-center gap-2">
          <ViewToggle view={view} onChange={setView} />
          <button
            type="button"
            data-testid="html-open-preview"
            onClick={() => useApp.getState().openInlineHtmlPreview(code)}
            className="flex h-8 items-center gap-1 rounded px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          >
            <PanelRightOpen className="size-3.5" />
            {t("preview.openInPanel")}
          </button>
          <CopyButton text={code} />
        </div>
      </div>
      {view === "source" ? (
        <CodeSource code={code} />
      ) : error ? (
        <div className="flex items-start gap-2 px-3 py-3 text-[0.8125rem] leading-relaxed text-destructive">
          <TriangleAlert className="mt-0.5 size-3.5 shrink-0" />
          <div>
            <div className="font-medium">{t("markdown.mermaidError")}</div>
            <pre className="mt-1 whitespace-pre-wrap font-mono text-[0.875rem] text-destructive/80">
              {error}
            </pre>
          </div>
        </div>
      ) : (
        <div
          className="mermaid-svg flex justify-center overflow-auto px-3 py-4 [&_svg]:h-auto [&_svg]:max-w-full"
          dangerouslySetInnerHTML={{ __html: svg }}
        />
      )}
    </div>
  );
}

function HtmlBlock({ code }: { code: string }) {
  const { t } = useT();
  const streaming = useContext(StreamingMarkdownContext);
  const [view, setView] = useState<"preview" | "source">("preview");
  // `srcDoc` is a fresh document on every render: while the fence streams, a
  // rewrite would restart the half-written script on each chunk.
  if (streaming) return <StreamingFence label="HTML" code={code} />;
  return (
    <div className="my-3 overflow-hidden rounded-lg border border-border bg-code">
      <div className="flex items-center justify-between border-b border-border/70 px-3 py-1.5">
        <span className="font-mono text-xs uppercase tracking-[0.1em] text-muted-foreground">
          HTML
        </span>
        <div className="flex items-center gap-2">
          <ViewToggle view={view} onChange={setView} />
          <button
            type="button"
            data-testid="html-open-preview"
            onClick={() => useApp.getState().openInlineHtmlPreview(code)}
            className="flex h-8 items-center gap-1 rounded px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          >
            <PanelRightOpen className="size-3.5" />
            {t("preview.openInPanel")}
          </button>
          <CopyButton text={code} />
        </div>
      </div>
      {view === "source" ? (
        <CodeSource code={code} />
      ) : (
        <iframe
          title={t("markdown.htmlPreviewTitle")}
          sandbox={HTML_PREVIEW_SANDBOX}
          referrerPolicy="no-referrer"
          srcDoc={htmlSrcDoc(code)}
          className="h-[380px] w-full border-0 bg-white"
        />
      )}
    </div>
  );
}

function PreBlock({ children }: { children?: ReactNode }) {
  const { t } = useT();
  const streaming = useContext(StreamingMarkdownContext);
  const sessionId = useContext(MarkdownSessionContext);
  const child = Array.isArray(children)
    ? children.find((item) => isValidElement(item))
    : isValidElement(children)
      ? children
      : undefined;
  const childProps = (child as ReactElement<{ className?: string; children?: ReactNode }> | undefined)
    ?.props;
  const language = /language-([\w-]+)/.exec(childProps?.className ?? "")?.[1] ?? "text";
  const code = flattenText(childProps?.children ?? children).replace(/\n$/, "");

  if (language === "mermaid") return <MermaidBlock code={code} />;
  if (language === "html") return <HtmlBlock code={code} />;
  if (language === "openui" || language === "openui-lang") {
    return <OpenUiBlock code={code} streaming={streaming} sessionId={sessionId} />;
  }

  const languageLabel =
    language === "text" ? t("markdown.lang.text") : (LANGUAGE_LABELS[language] ?? language);

  return (
    <div className="my-3 overflow-hidden rounded-lg border border-border bg-code">
      <div className="flex items-center justify-between border-b border-border/70 px-3 py-1.5">
        <span className="font-mono text-xs uppercase tracking-[0.1em] text-muted-foreground">
          {languageLabel}
        </span>
        <CopyButton text={code} />
      </div>
      <pre className="max-h-[520px] overflow-auto">{children}</pre>
    </div>
  );
}

function InlineCode({ className, children }: { className?: string; children?: ReactNode }) {
  if (className) {
    return <code className={className}>{children}</code>;
  }
  return <code>{children}</code>;
}

/**
 * The chat schema extends the shared one with the internal `gh-file:` scheme,
 * which `remarkFilePaths` uses to mark project paths. It is never navigated to:
 * the `a` renderer turns it into a command call.
 */
const CHAT_SANITIZE_SCHEMA: SanitizeSchema = {
  ...sanitizeSchema,
  protocols: {
    ...sanitizeSchema.protocols,
    href: [...(sanitizeSchema.protocols?.href ?? []), "gh-file"],
  },
};

const componentsFor = (sessionId: string, t: ReturnType<typeof useT>["t"]): Components => ({
  pre: PreBlock,
  code: InlineCode,
  table: ({ children }) => (
    <div className="my-3 overflow-x-auto rounded-lg border border-border">
      <table className="!my-0 !border-0">{children}</table>
    </div>
  ),
  a: ({ href, children }) => {
    const target = fileLinkTarget(href);
    if (target) {
      const previewable = /\.(?:html?|svg)$/i.test(target.path.trim());
      // The `gh-file:` grammar keeps a `:line` suffix, but `open_project_path`
      // takes a path only: advertising a jump the command cannot perform would be
      // a lie, so the tooltip (and the click) stay path-only. HTML/SVG paths
      // open inside the built-in Preview pane; other files open via OS handler.
      return (
        <a
          href={href}
          role="button"
          title={t("markdown.openPath", { path: target.path })}
          onClick={(event) => {
            event.preventDefault();
            if (previewable) {
              void useApp
                .getState()
                .openPreviewTarget(target.path, undefined, sessionId || undefined);
              return;
            }
            void openProjectPath(target.path, sessionId).catch((cause) => {
              toast.error(cause instanceof Error ? cause.message : String(cause));
            });
          }}
          className="cursor-pointer text-foreground underline decoration-dotted underline-offset-2 hover:text-primary"
        >
          {children}
        </a>
      );
    }
    const safe = sanitizeLink(href);
    if (!safe) return <>{children}</>;
    const isHttp = /^https?:\/\//i.test(safe);
    return (
      <a
        href={safe}
        target="_blank"
        rel="noreferrer noopener"
        onClick={
          isTauri && isHttp
            ? (event) => {
                event.preventDefault();
                void openExternalUrl(safe).catch((cause) => {
                  toast.error(cause instanceof Error ? cause.message : String(cause));
                });
              }
            : undefined
        }
      >
        {children}
      </a>
    );
  },
});

// Sanitizing runs before highlighting: the schema is what decides which raw
// HTML/attributes survive, and highlight.js only adds class names afterwards.
type RehypePlugins = NonNullable<ComponentProps<typeof ReactMarkdown>["rehypePlugins"]>;
const BASE_REHYPE_PLUGINS: RehypePlugins = [[rehypeSanitize, CHAT_SANITIZE_SCHEMA]];
const HIGHLIGHT_PLUGINS: RehypePlugins = [
  ...BASE_REHYPE_PLUGINS,
  [rehypeHighlight, { ignoreMissing: true, detect: true }],
];

export function Markdown({
  content,
  className,
  sessionId = "",
}: {
  content: string;
  className?: string;
  /** Chat whose project folders may be opened from a `path:line` link. */
  sessionId?: string;
}) {
  // A fence that has not closed yet is still streaming: skip highlighting the
  // whole message (the block would be re-highlighted on every chunk) and keep
  // the plain `<pre><code>`. The same signal makes `html`/`mermaid` blocks show
  // their source until the preview can be trusted.
  const { t } = useT();
  const fenceClosed = isFenceClosed(content);
  const rehypePlugins = fenceClosed ? HIGHLIGHT_PLUGINS : BASE_REHYPE_PLUGINS;
  const components = useMemo(() => componentsFor(sessionId, t), [sessionId, t]);
  return (
    <div className={cn("markdown", className)}>
      <MarkdownSessionContext.Provider value={sessionId}>
        <StreamingMarkdownContext.Provider value={!fenceClosed}>
          <ReactMarkdown
            remarkPlugins={[remarkGfm, remarkFilePaths]}
            rehypePlugins={rehypePlugins}
            components={components}
          >
            {content}
          </ReactMarkdown>
        </StreamingMarkdownContext.Provider>
      </MarkdownSessionContext.Provider>
    </div>
  );
}
