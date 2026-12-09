import {
  Check,
  KeyRound,
  Pencil,
  Plug,
  Plus,
  RefreshCw,
  Server,
  ShieldCheck,
  Trash2,
  X,
} from "lucide-react";
import { useMemo, useState } from "react";
import { Badge } from "@/components/reui/badge";
import { FilterChips, type FilterOption } from "@/components/reui/filters";
import { Button } from "@/components/ui/button";
import { InlineConfirmButton } from "@/components/ui/inline-confirm";
import { Input } from "@/components/ui/input";
import { Sheet, SheetContent } from "@/components/ui/sheet";
import { Switch } from "@/components/ui/switch";
import { Tooltip } from "@/components/ui/tooltip";
import { useApp } from "@/lib/store";
import type { McpServer, McpServerInput } from "@/lib/types";
import { cn, relativeTime } from "@/lib/utils";

type ServerForm = {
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

const EMPTY_FORM: ServerForm = {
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

export function McpPanel() {
  const open = useApp((state) => state.panel === "mcp");
  const closePanel = useApp((state) => state.closePanel);
  const servers = useApp((state) => state.servers);
  const saveMcpServer = useApp((state) => state.saveMcpServer);
  const removeMcpServer = useApp((state) => state.removeMcpServer);
  const [filter, setFilter] = useState<string | null>(null);
  const [form, setForm] = useState<ServerForm | null>(null);
  const [saving, setSaving] = useState(false);

  const enabledCount = servers.filter((server) => server.enabled).length;
  const missingKeys = servers.filter((server) => server.requiresKey).length;

  const options: FilterOption[] = useMemo(
    () => [
      { value: "enabled", label: "Включённые", count: enabledCount },
      { value: "key", label: "С env/headers", count: missingKeys },
      {
        value: "online",
        label: "Доступные",
        count: servers.filter((server) => server.status === "online").length,
      },
    ],
    [servers, enabledCount, missingKeys],
  );

  const filtered = servers.filter((server) => {
    if (filter === "enabled") return server.enabled;
    if (filter === "key") return server.requiresKey;
    if (filter === "online") return server.status === "online";
    return true;
  });

  const startAdd = () => setForm({ ...EMPTY_FORM });
  const startEdit = (server: McpServer) => {
    const endpointParts = server.endpoint.split(/\s+/).filter(Boolean);
    setForm({
      id: server.id,
      name: server.name,
      transport: server.transport === "http" ? "http" : "stdio",
      command: server.command ?? endpointParts[0] ?? "",
      args:
        (server.args && server.args.length > 0 ? server.args : endpointParts.slice(1)).join("\n"),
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
    <Sheet open={open} onOpenChange={(value) => !value && closePanel()}>
      <SheetContent
        title="MCP-коннекторы"
        description="Внешние MCP-серверы из конфигурации и добавленные вручную."
        icon={<Plug className="size-4" />}
        footer={
          <div className="flex items-start gap-2 text-[0.8125rem] leading-relaxed text-muted-foreground">
            <ShieldCheck className="mt-0.5 size-3.5 shrink-0 text-success/80" />
            <span>
              Здесь только внешние MCP-транспорты. Встроенные инструменты рантайма
              настраиваются отдельно. Env-значения с {"${VARS}"} передаются процессу pi из
              окружения.
            </span>
          </div>
        }
      >
        <div className="mb-4 grid grid-cols-3 gap-2">
          <Stat label="Всего" value={String(servers.length)} tone="primary" />
          <Stat label="Активно" value={`${enabledCount}/${servers.length}`} tone="success" />
          <Stat
            label="Доступно"
            value={String(servers.filter((server) => server.status === "online").length)}
            tone="muted"
          />
        </div>

        <div className="mb-3 flex items-center justify-between gap-2">
          <FilterChips options={options} value={filter} onChange={setFilter} total={servers.length} />
          <Button size="sm" className="h-8 shrink-0 px-2.5 text-sm" onClick={startAdd}>
            <Plus className="size-3.5" />
            Добавить
          </Button>
        </div>

        {form ? (
          <div className="mb-4 rounded-lg border border-primary/25 bg-primary/5 p-3">
            <div className="mb-2 flex items-center justify-between">
              <span className="text-sm font-medium text-foreground">
                {form.id ? "Настроить MCP-сервер" : "Новый MCP-сервер"}
              </span>
              <button
                type="button"
                onClick={() => setForm(null)}
                className="flex size-6 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
                aria-label="Закрыть форму"
              >
                <X className="size-4" />
              </button>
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
                      "h-8 flex-1 rounded border px-2 text-sm transition-colors",
                      form.transport === transport
                        ? "border-primary/35 bg-primary/10 text-foreground"
                        : "border-border/60 text-muted-foreground hover:bg-accent/40",
                    )}
                  >
                    {transport}
                  </button>
                ))}
              </div>
              <div className="flex gap-1.5">
                {(["direct", "codemode"] as const).map((exposure) => (
                  <button
                    key={exposure}
                    type="button"
                    onClick={() => setForm({ ...form, exposure })}
                    className={cn(
                      "h-8 flex-1 rounded border px-2 font-mono text-sm transition-colors",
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
                  ? "Инструменты доступны только скриптам codemode; при выключенном codemode сервер отправляется как direct."
                  : "Инструменты объявляются модели напрямую."}
              </p>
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
            <div className="mt-2 flex justify-end gap-1.5">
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
          {filtered.map((server) => (
            <ServerCard
              key={server.id}
              server={server}
              onEdit={() => startEdit(server)}
              onDelete={() => void removeMcpServer(server.id)}
            />
          ))}
          {servers.length === 0 && !form ? (
            <div className="rounded-lg border border-dashed border-border px-4 py-10 text-center">
              <div className="font-mono text-[1.375rem] text-muted-foreground/50">0</div>
              <div className="mt-1 text-sm font-medium text-foreground">Внешних MCP-серверов нет</div>
              <p className="mx-auto mt-1 max-w-[17.5rem] text-[0.8125rem] leading-relaxed text-muted-foreground">
                Добавьте stdio-команду или HTTP-эндпоинт. Встроенные инструменты рантайма
                настраиваются в разделе «Настройки».
              </p>
              <Button size="sm" className="mt-3" onClick={startAdd}>
                <Plus className="size-3.5" />
                Добавить MCP-сервер
              </Button>
            </div>
          ) : null}
          {servers.length > 0 && filtered.length === 0 ? (
            <div className="rounded-lg border border-dashed border-border px-3 py-8 text-center text-[0.8125rem] text-muted-foreground">
              Нет серверов под этот фильтр
            </div>
          ) : null}
        </div>
      </SheetContent>
    </Sheet>
  );
}

function Stat({
  label,
  value,
  tone,
}: {
  label: string;
  value: string;
  tone: "primary" | "success" | "warning" | "muted";
}) {
  return (
    <div className="rounded-lg border border-border/70 bg-card/40 px-2.5 py-2">
      <div className="text-xs font-medium uppercase tracking-[0.1em] text-muted-foreground/70">
        {label}
      </div>
      <div
        className={cn(
          "mt-1 font-mono text-base font-medium tabular-nums",
          tone === "primary" && "text-primary",
          tone === "success" && "text-success",
          tone === "warning" && "text-warning",
          tone === "muted" && "text-muted-foreground",
        )}
      >
        {value}
      </div>
    </div>
  );
}

function ServerCard({
  server,
  onEdit,
  onDelete,
}: {
  server: McpServer;
  onEdit: () => void;
  onDelete: () => void;
}) {
  const toggleServer = useApp((state) => state.toggleServer);
  const checkHealth = useApp((state) => state.checkHealth);
  const checking = server.status === "checking";

  return (
    <div
      className={cn(
        "rounded-lg border bg-card/35 p-3 transition-colors",
        server.enabled ? "border-border/80" : "border-border/50 opacity-80",
      )}
    >
      <div className="flex items-start gap-2.5">
        <div className="flex size-7 shrink-0 items-center justify-center rounded-md border border-border bg-background/40 text-muted-foreground">
          <Server className="size-3.5" />
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5">
            <span className="truncate text-sm font-medium text-foreground">{server.name}</span>
            <StatusBadge server={server} />
            <div className="ml-auto flex shrink-0 items-center gap-1.5">
              {server.exposure === "codemode" ? (
                <Badge variant="warning" size="xs">
                  codemode
                </Badge>
              ) : null}
              <span className="font-mono text-xs uppercase text-muted-foreground/50">
                {server.transport}
              </span>
              <Switch
                checked={server.enabled}
                onCheckedChange={() => void toggleServer(server.id)}
                aria-label={`Включить ${server.name}`}
              />
            </div>
          </div>
          <p className="mt-1 text-[0.8125rem] leading-relaxed text-muted-foreground/85">
            {server.description}
          </p>
        </div>
      </div>

      {server.tools.length > 0 ? (
        <div className="mt-2 flex flex-wrap gap-1">
          {server.tools.map((tool) => (
            <span
              key={tool}
              className="rounded border border-border/60 bg-background/30 px-1.5 py-0.5 font-mono text-xs text-muted-foreground/80"
            >
              {tool}
            </span>
          ))}
        </div>
      ) : null}

      <div className="mt-2.5 flex items-center gap-2 border-t border-border/50 pt-2 text-xs">
        <span className="min-w-0 truncate font-mono text-[0.8125rem] text-muted-foreground/55" title={server.endpoint}>
          {server.endpoint}
        </span>
        <button
          type="button"
          onClick={onEdit}
          className="ml-auto inline-flex h-8 shrink-0 items-center gap-1 rounded px-1.5 text-sm text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
        >
          <Pencil className="size-4" />
          Настроить
        </button>
        <InlineConfirmButton
          onConfirm={onDelete}
          className="inline-flex h-8 shrink-0 items-center gap-1 rounded px-1.5 text-sm text-muted-foreground transition-colors hover:bg-destructive/10 hover:text-destructive"
        >
          <Trash2 className="size-4" />
          Удалить
        </InlineConfirmButton>
        <button
          type="button"
          onClick={() => void checkHealth(server.id)}
          disabled={checking}
          className="inline-flex h-8 shrink-0 items-center gap-1 rounded px-1.5 text-sm text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:opacity-60"
        >
          <RefreshCw className={cn("size-4", checking && "animate-spin")} />
          {checking ? "Проверка" : "Проверить"}
        </button>
      </div>

      <div className="mt-1.5 flex items-center justify-between gap-2 text-xs">
        <span className="flex min-w-0 items-center gap-1.5">
          {server.requiresKey ? (
            <>
              <KeyRound className="size-3.5 shrink-0 text-warning/80" />
              <span className="text-warning/90">Использует env/headers плейсхолдеры</span>
            </>
          ) : (
            <>
              <Check className="size-3.5 shrink-0 text-muted-foreground/50" />
              <span className="text-muted-foreground/60">Без авторизации</span>
            </>
          )}
          {server.statusDetail ? (
            <Tooltip content={server.statusDetail}>
              <span className="max-w-[12rem] truncate text-muted-foreground/45">
                · {server.statusDetail}
              </span>
            </Tooltip>
          ) : null}
        </span>
        {server.lastCheckedAt ? (
          <span className="shrink-0 text-muted-foreground/40">
            {relativeTime(server.lastCheckedAt)}
            {server.latencyMs ? ` · ${server.latencyMs} мс` : ""}
          </span>
        ) : null}
      </div>
    </div>
  );
}

function StatusBadge({ server }: { server: McpServer }) {
  if (server.status === "checking") {
    return (
      <Badge variant="info" size="xs" className="gap-1">
        <RefreshCw className="size-2 animate-spin" />
        проверка
      </Badge>
    );
  }
  if (server.status === "online") {
    return (
      <Badge variant="success" size="xs" className="gap-1">
        <span className="size-1 rounded-full bg-success" />
        доступен
      </Badge>
    );
  }
  if (server.status === "offline") {
    return (
      <Badge variant="outline" size="xs" className="gap-1 text-muted-foreground">
        <X className="size-2" />
        нет связи
      </Badge>
    );
  }
  return (
    <Badge variant="muted" size="xs">
      не проверен
    </Badge>
  );
}
