import { FileJson, Plus, RefreshCw, Server } from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { InlineConfirmButton } from "@/components/ui/inline-confirm";
import { Input, Textarea } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { useApp } from "@/lib/store";
import type { McpServer, McpServerInput } from "@/lib/types";
import { cn } from "@/lib/utils";

type FormState = {
  id: string | null;
  name: string;
  transport: "stdio" | "http";
  command: string;
  args: string;
  url: string;
  env: string;
  headers: string;
  exposure: "direct" | "codemode";
};

const EMPTY_FORM: FormState = {
  id: null,
  name: "",
  transport: "stdio",
  command: "",
  args: "",
  url: "",
  env: "",
  headers: "",
  exposure: "direct",
};

function parsePairs(text: string): Record<string, string> {
  const result: Record<string, string> = {};
  for (const line of text.split("\n")) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const separator = trimmed.search(/[:=]/);
    if (separator <= 0) continue;
    const key = trimmed.slice(0, separator).trim();
    const value = trimmed.slice(separator + 1).trim();
    if (key) result[key] = value;
  }
  return result;
}

function pairsToText(value: Record<string, string> | null | undefined): string {
  return Object.entries(value ?? {})
    .map(([key, item]) => `${key}=${item}`)
    .join("\n");
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Mirrors the backend's accepted roots so Validate can count before Import. */
function parseMcpServerCount(text: string): number {
  const value: unknown = JSON.parse(text);
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new Error('Корень JSON должен быть объектом с "mcpServers" или "servers".');
  }
  const record = value as Record<string, unknown>;
  const servers = record.mcpServers ?? record.servers;
  if (typeof servers !== "object" || servers === null || Array.isArray(servers)) {
    throw new Error('MCP JSON должен содержать объект "mcpServers" или "servers".');
  }
  return Object.keys(servers).length;
}

export function McpServersManager() {
  const servers = useApp((state) => state.servers);
  const builtinTools = useApp((state) => state.builtinTools);
  const codemodeEnabled =
    builtinTools.find((tool) => tool.id === "codemode")?.enabled ?? false;
  const saveMcpServer = useApp((state) => state.saveMcpServer);
  const removeMcpServer = useApp((state) => state.removeMcpServer);
  const toggleServer = useApp((state) => state.toggleServer);
  const checkHealth = useApp((state) => state.checkHealth);
  const importMcpJson = useApp((state) => state.importMcpJson);
  const [form, setForm] = useState<FormState | null>(null);
  const [saving, setSaving] = useState(false);
  const [importOpen, setImportOpen] = useState(false);
  const [importText, setImportText] = useState("");
  const [importCount, setImportCount] = useState<number | null>(null);
  const [importError, setImportError] = useState<string | null>(null);
  const [importMessage, setImportMessage] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);

  const startAdd = () => {
    setImportOpen(false);
    setForm({ ...EMPTY_FORM });
  };

  const startImport = () => {
    setForm(null);
    setImportOpen(true);
    setImportText("");
    setImportCount(null);
    setImportError(null);
    setImportMessage(null);
  };

  const closeImport = () => {
    if (importing) return;
    setImportOpen(false);
    setImportError(null);
    setImportMessage(null);
  };

  const validateImport = () => {
    setImportError(null);
    setImportMessage(null);
    try {
      setImportCount(parseMcpServerCount(importText));
    } catch (error) {
      setImportCount(null);
      setImportError(messageOf(error));
    }
  };

  const submitImport = async () => {
    setImportError(null);
    setImportMessage(null);
    setImporting(true);
    try {
      const imported = await importMcpJson(importText);
      setImportCount(imported.length);
      setImportText("");
      setImportMessage(`Импортировано серверов: ${imported.length}`);
    } catch (error) {
      // The dialog stays open with the backend's exact message.
      setImportError(messageOf(error));
    } finally {
      setImporting(false);
    }
  };
  const startEdit = (server: McpServer) => {
    const parts = server.endpoint.split(/\s+/).filter(Boolean);
    setForm({
      id: server.id,
      name: server.name,
      transport: server.transport === "http" ? "http" : "stdio",
      command: server.command ?? parts[0] ?? "",
      args: (server.args?.length ? server.args : parts.slice(1)).join("\n"),
      url: server.transport === "http" ? server.endpoint : "",
      env: pairsToText(server.env),
      headers: pairsToText(server.headers),
      exposure: server.exposure === "codemode" ? "codemode" : "direct",
    });
  };

  const submit = async () => {
    if (!form) return;
    const input: McpServerInput = {
      id: form.id,
      name: form.name.trim(),
      transport: form.transport,
      command: form.transport === "stdio" ? form.command.trim() : null,
      args:
        form.transport === "stdio"
          ? form.args
              .split("\n")
              .map((arg) => arg.trim())
              .filter(Boolean)
          : [],
      url: form.transport === "http" ? form.url.trim() : null,
      env: parsePairs(form.env),
      headers: parsePairs(form.headers),
      enabled: form.id
        ? (servers.find((server) => server.id === form.id)?.enabled ?? true)
        : true,
      exposure: form.exposure,
    };
    if (!input.name) return;
    if (input.transport === "stdio" && !input.command) return;
    if (input.transport === "http" && !input.url) return;
    setSaving(true);
    try {
      await saveMcpServer(input);
      setForm(null);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-[0.8125rem] leading-relaxed text-muted-foreground">
          MCP-серверы G Harness с транспортом stdio или HTTP. Список ведётся вручную; встроенные
          инструменты сюда не входят.
        </p>
        <div className="flex items-center gap-1.5">
          <Button variant="outline" size="sm" onClick={startImport}>
            <FileJson className="size-3.5" />
            Импорт JSON
          </Button>
          <Button size="sm" onClick={startAdd}>
            <Plus className="size-3.5" />
            Добавить
          </Button>
        </div>
      </div>

      {importOpen ? (
        <div className="rounded-xl border border-info/25 bg-info/5 p-3">
          <div className="mb-2 flex items-center justify-between gap-2">
            <span className="text-sm font-medium text-foreground">Импорт MCP JSON</span>
            <Button variant="ghost" size="sm" onClick={closeImport} disabled={importing}>
              Отмена
            </Button>
          </div>
          <p className="mb-2 text-[0.8125rem] leading-relaxed text-muted-foreground">
            Вставьте JSON с объектом <code className="font-mono">mcpServers</code> или{" "}
            <code className="font-mono">servers</code>. Серверы добавляются только вручную, без
            автоматического обнаружения файлов.
          </p>
          <Textarea
            value={importText}
            onChange={(event) => {
              setImportText(event.target.value);
              setImportCount(null);
              setImportError(null);
              setImportMessage(null);
            }}
            rows={7}
            placeholder={'{"mcpServers":{"server":{"command":"npx","args":["-y","pkg"]}}}'}
            className="font-mono text-[0.8125rem]"
            aria-label="MCP JSON"
          />
          <div className="mt-2 flex flex-wrap items-center gap-1.5">
            <Button
              variant="outline"
              size="sm"
              onClick={validateImport}
              disabled={!importText.trim() || importing}
            >
              Проверить
            </Button>
            <Button
              size="sm"
              onClick={() => void submitImport()}
              disabled={!importText.trim() || importing}
            >
              {importing ? "Импортирую…" : "Импортировать"}
            </Button>
            <span className="ml-auto font-mono text-xs text-muted-foreground">
              {importCount === null ? "" : `Серверов: ${importCount}`}
            </span>
          </div>
          {importError ? (
            <p className="mt-2 rounded-md border border-destructive/30 bg-destructive/10 px-2 py-1.5 text-[0.8125rem] leading-relaxed text-destructive">
              {importError}
            </p>
          ) : null}
          {importMessage ? (
            <p className="mt-2 rounded-md border border-success/30 bg-success/10 px-2 py-1.5 text-[0.8125rem] text-success">
              {importMessage}
            </p>
          ) : null}
        </div>
      ) : null}

      {form ? (
        <div className="rounded-xl border border-primary/25 bg-primary/5 p-3">
          <div className="mb-2 flex items-center justify-between">
            <span className="text-sm font-medium text-foreground">
              {form.id ? "Настроить MCP-сервер" : "Новый MCP-сервер"}
            </span>
            <Button variant="ghost" size="sm" onClick={() => setForm(null)}>
              Отмена
            </Button>
          </div>
          <div className="space-y-1.5">
            <Input
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              placeholder="Имя сервера"
              className="h-8 text-sm"
            />
            <div className="flex gap-1.5">
              {(["stdio", "http"] as const).map((transport) => (
                <button
                  key={transport}
                  type="button"
                  onClick={() => setForm({ ...form, transport })}
                  className={cn(
                    "h-8 flex-1 rounded-md border px-2 font-mono text-sm",
                    form.transport === transport
                      ? "border-primary/35 bg-primary/10 text-foreground"
                      : "border-border/60 text-muted-foreground hover:bg-accent/40",
                  )}
                >
                  {transport}
                </button>
              ))}
            </div>
            <div className="space-y-1 pt-0.5">
              <div className="text-xs font-medium uppercase tracking-[0.1em] text-muted-foreground/70">
                Доступ к инструментам
              </div>
              <div className="flex gap-1.5">
                {(["direct", "codemode"] as const).map((exposure) => (
                  <button
                    key={exposure}
                    type="button"
                    onClick={() => setForm({ ...form, exposure })}
                    className={cn(
                      "h-8 flex-1 rounded-md border px-2 font-mono text-sm",
                      form.exposure === exposure
                        ? "border-primary/35 bg-primary/10 text-foreground"
                        : "border-border/60 text-muted-foreground hover:bg-accent/40",
                    )}
                  >
                    {exposure}
                  </button>
                ))}
              </div>
              <p className="text-[0.8125rem] leading-relaxed text-muted-foreground/60">
                {form.exposure === "codemode"
                  ? "Схемы инструментов не попадают в системный промпт: модель вызывает их через codemode. Пока codemode выключен, сервер отправляется в pi как direct."
                  : "Инструменты сервера объявляются модели напрямую."}
              </p>
            </div>
            {form.transport === "stdio" ? (
              <>
                <Input
                  value={form.command}
                  onChange={(event) => setForm({ ...form, command: event.target.value })}
                  placeholder="Команда, например npx"
                  className="h-8 font-mono text-[0.8125rem]"
                />
                <textarea
                  value={form.args}
                  onChange={(event) => setForm({ ...form, args: event.target.value })}
                  placeholder="Аргументы: один на строку"
                  rows={3}
                  className="w-full resize-y rounded-md border border-border bg-background/40 px-2 py-1.5 font-mono text-[0.8125rem] outline-none focus:border-ring/60"
                />
              </>
            ) : (
              <Input
                value={form.url}
                onChange={(event) => setForm({ ...form, url: event.target.value })}
                placeholder="https://example.com/mcp"
                className="h-8 font-mono text-[0.8125rem]"
              />
            )}
            <textarea
              value={form.env}
              onChange={(event) => setForm({ ...form, env: event.target.value })}
              placeholder={"Env: KEY=VALUE, один на строку\nTOKEN=${MCP_TOKEN}"}
              rows={2}
              className="w-full resize-y rounded-md border border-border bg-background/40 px-2 py-1.5 font-mono text-[0.8125rem] outline-none focus:border-ring/60"
            />
            <textarea
              value={form.headers}
              onChange={(event) => setForm({ ...form, headers: event.target.value })}
              placeholder={"Headers: Key: Value, один на строку\nAuthorization: Bearer ${MCP_TOKEN}"}
              rows={2}
              className="w-full resize-y rounded-md border border-border bg-background/40 px-2 py-1.5 font-mono text-[0.8125rem] outline-none focus:border-ring/60"
            />
          </div>
          <div className="mt-3 flex justify-end gap-1.5 border-t border-border/50 pt-2">
            <Button variant="ghost" size="sm" onClick={() => setForm(null)}>
              Отмена
            </Button>
            <Button size="sm" onClick={() => void submit()} disabled={saving}>
              {saving ? "Сохраняю…" : "Сохранить"}
            </Button>
          </div>
        </div>
      ) : null}

      <div className="space-y-2">
        {servers.map((server) => (
          <div key={server.id} className="rounded-xl border border-border/70 bg-card/30 p-3">
            <div className="flex items-start gap-2">
              <div className="flex size-7 shrink-0 items-center justify-center rounded-md border border-border bg-background/40 text-muted-foreground">
                <Server className="size-3.5" />
              </div>
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-1.5">
                  <span className="truncate text-sm font-medium text-foreground">{server.name}</span>
                  <Badge
                    variant={
                      server.status === "online"
                        ? "success"
                        : server.status === "offline"
                          ? "destructive"
                          : "muted"
                    }
                    size="xs"
                  >
                    {server.status === "online"
                      ? "доступен"
                      : server.status === "offline"
                        ? "ошибка"
                        : "не проверен"}
                  </Badge>
                  <span className="ml-auto flex items-center gap-1.5">
                    {server.exposure === "codemode" ? (
                      <Badge variant="warning" size="xs">
                        codemode
                      </Badge>
                    ) : null}
                    <span className="font-mono text-xs uppercase text-muted-foreground/50">
                      {server.transport}
                    </span>
                  </span>
                  <Switch
                    checked={server.enabled}
                    onCheckedChange={() => void toggleServer(server.id)}
                    aria-label={`Включить ${server.name}`}
                  />
                </div>
                <div className="mt-1 truncate font-mono text-[0.8125rem] text-muted-foreground/55">
                  {server.endpoint}
                </div>
                {server.exposure === "codemode" && !codemodeEnabled ? (
                  <div className="mt-1 text-xs text-warning/90">
                    codemode выключен: сервер отправляется в pi как direct.
                  </div>
                ) : null}
              </div>
            </div>
            <div className="mt-2 flex justify-end gap-1.5">
              <Button variant="ghost" size="sm" className="h-8 px-2 text-sm" onClick={() => startEdit(server)}>
                Настроить
              </Button>
              <Button
                variant="ghost"
                size="sm"
                className="h-8 px-2 text-sm"
                onClick={() => void checkHealth(server.id)}
              >
                <RefreshCw className="size-4" />
                Проверить
              </Button>
              <InlineConfirmButton
                onConfirm={() => void removeMcpServer(server.id)}
                className="inline-flex h-8 items-center rounded px-2 text-sm text-destructive hover:bg-destructive/10 hover:text-destructive"
              >
                Удалить
              </InlineConfirmButton>
            </div>
          </div>
        ))}
        {servers.length === 0 && !form && !importOpen ? (
          <div className="rounded-xl border border-dashed border-border px-4 py-8 text-center">
            <div className="font-mono text-2xl text-muted-foreground/50">0</div>
            <div className="mt-1 text-sm font-medium text-foreground">MCP-серверов нет</div>
            <p className="mx-auto mt-1 max-w-[22.5rem] text-[0.8125rem] leading-relaxed text-muted-foreground">
              Добавьте stdio-команду, HTTP-эндпоинт или импортируйте JSON. Автоматического
              обнаружения нет.
            </p>
          </div>
        ) : null}
      </div>
    </div>
  );
}
