import { Eye, EyeOff, Pencil, Plus, RefreshCw, Star, Trash2, X } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { InlineConfirmButton } from "@/components/ui/inline-confirm";
import { Input } from "@/components/ui/input";
import { PROTOCOLS, protocolMeta } from "@/lib/protocols";
import { useApp } from "@/lib/store";
import type { ApiProtocol, ModelConnection, ModelProvider } from "@/lib/types";
import { cn } from "@/lib/utils";

const PROVIDERS: Array<{ id: ModelProvider; label: string }> = [
  { id: "custom", label: "Custom" },
  { id: "openai", label: "OpenAI" },
  { id: "anthropic", label: "Anthropic" },
  { id: "google", label: "Google Gemini" },
  { id: "ollama", label: "Ollama" },
];

const PRESETS: Record<ModelProvider, { baseUrl: string; protocol: ApiProtocol }> = {
  custom: { baseUrl: "", protocol: "openai-completions" },
  openai: { baseUrl: "https://api.openai.com/v1", protocol: "openai-responses" },
  anthropic: { baseUrl: "https://api.anthropic.com", protocol: "anthropic-messages" },
  google: {
    baseUrl: "https://generativelanguage.googleapis.com/v1beta",
    protocol: "google-generative-ai",
  },
  ollama: { baseUrl: "http://127.0.0.1:11434/v1", protocol: "openai-completions" },
};

type FormState = {
  id: string | null;
  name: string;
  provider: ModelProvider;
  protocol: ApiProtocol;
  baseUrl: string;
  apiKey: string;
  models: string[];
  defaultModelId: string;
  contextWindow: string;
  modelInput: string;
  apiKeySet: boolean;
  maskedKey: string;
};

const EMPTY_FORM: FormState = {
  id: null,
  name: "",
  provider: "custom",
  protocol: "openai-completions",
  baseUrl: "",
  apiKey: "",
  models: [],
  defaultModelId: "",
  contextWindow: "",
  modelInput: "",
  apiKeySet: false,
  maskedKey: "",
};

export function ModelConnectionsEditor() {
  const connections = useApp((state) => state.modelConnections);
  const saveModelConnection = useApp((state) => state.saveModelConnection);
  const deleteModelConnection = useApp((state) => state.deleteModelConnection);
  const fetchRemoteModels = useApp((state) => state.fetchRemoteModels);
  const [form, setForm] = useState<FormState | null>(null);
  const [showKey, setShowKey] = useState(false);
  const [saving, setSaving] = useState(false);
  const [loadingModels, setLoadingModels] = useState(false);
  const [remoteModels, setRemoteModels] = useState<string[]>([]);
  const [modelSearch, setModelSearch] = useState("");

  const startAdd = () => {
    setForm({ ...EMPTY_FORM });
    setRemoteModels([]);
    setModelSearch("");
    setShowKey(false);
  };

  const startEdit = (connection: ModelConnection) => {
    setForm({
      id: connection.id,
      name: connection.name,
      provider: connection.provider as ModelProvider,
      protocol: connection.protocol as ApiProtocol,
      baseUrl: connection.baseUrl,
      apiKey: "",
      models: connection.models,
      defaultModelId: connection.defaultModelId ?? connection.models[0] ?? "",
      contextWindow: connection.contextWindow ? String(connection.contextWindow) : "",
      modelInput: "",
      apiKeySet: connection.apiKeySet,
      maskedKey: connection.apiKey,
    });
    setRemoteModels([]);
    setModelSearch("");
    setShowKey(false);
  };

  const updateProvider = (provider: ModelProvider) => {
    if (!form) return;
    const preset = PRESETS[provider];
    setForm({
      ...form,
      provider,
      baseUrl: provider === "custom" ? form.baseUrl : preset.baseUrl,
      protocol: provider === "custom" ? form.protocol : preset.protocol,
    });
  };

  const submit = async () => {
    if (!form) return;
    const url = form.baseUrl.trim();
    try {
      const parsed = new URL(url);
      if (parsed.protocol !== "http:" && parsed.protocol !== "https:") throw new Error();
    } catch {
      toast.error("Base URL должен начинаться с http:// или https://");
      return;
    }
    if (!form.name.trim() || form.models.length === 0) {
      toast.error("Заполните Name и добавьте хотя бы одну модель");
      return;
    }
    const contextWindow = form.contextWindow.trim()
      ? Number(form.contextWindow.replace(/\s/g, ""))
      : null;
    if (
      contextWindow != null &&
      (!Number.isFinite(contextWindow) || contextWindow <= 0)
    ) {
      toast.error("Context window должен быть положительным числом");
      return;
    }
    setSaving(true);
    try {
      await saveModelConnection({
        id: form.id,
        name: form.name.trim(),
        provider: form.provider,
        protocol: form.protocol,
        baseUrl: url,
        apiKey: form.apiKey.trim() ? form.apiKey.trim() : null,
        models: form.models,
        defaultModelId: form.defaultModelId || form.models[0],
        contextWindow,
      });
      setForm(null);
      setRemoteModels([]);
    } finally {
      setSaving(false);
    }
  };

  const loadModels = async () => {
    if (!form) return;
    setLoadingModels(true);
    try {
      const ids = await fetchRemoteModels(
        form.baseUrl.trim(),
        form.apiKey.trim(),
        form.protocol,
        form.id,
      );
      setRemoteModels(ids);
    } catch (error) {
      toast.error("Не удалось загрузить модели", {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setLoadingModels(false);
    }
  };

  const addModel = (value: string) => {
    if (!form) return;
    const model = value.trim();
    if (!model || form.models.includes(model)) return;
    setForm({
      ...form,
      models: [...form.models, model],
      defaultModelId: form.defaultModelId || model,
      modelInput: "",
    });
  };

  const removeModel = (model: string) => {
    if (!form) return;
    const models = form.models.filter((item) => item !== model);
    setForm({
      ...form,
      models,
      defaultModelId:
        form.defaultModelId === model ? (models[0] ?? "") : form.defaultModelId,
    });
  };

  const toggleModel = (model: string) => {
    if (!form) return;
    if (form.models.includes(model)) removeModel(model);
    else addModel(model);
  };

  const filteredRemoteModels = remoteModels.filter((model) =>
    model.toLowerCase().includes(modelSearch.trim().toLowerCase()),
  );

  return (
    <div className="space-y-2.5">
      <div className="flex items-center justify-between">
        <p className="text-[10.5px] leading-relaxed text-muted-foreground/75">
          Подключение объединяет провайдера, протокол, Base URL, ключ и ID модели.
        </p>
        <Button size="sm" className="h-7 px-2 text-[10.5px]" onClick={startAdd}>
          <Plus className="size-3" />
          Добавить
        </Button>
      </div>

      {form ? (
        <div className="rounded-lg border border-primary/25 bg-primary/5 p-3">
          <div className="mb-2 flex items-center justify-between">
            <span className="text-[11.5px] font-medium text-foreground">
              {form.id ? "Редактировать подключение" : "Новое подключение"}
            </span>
            <button
              type="button"
              onClick={() => setForm(null)}
              className="flex size-6 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
              aria-label="Закрыть форму"
            >
              <X className="size-3" />
            </button>
          </div>

          <div className="space-y-1.5">
            <label className="block text-[9.5px] uppercase tracking-[0.08em] text-muted-foreground/60">
              Name
            </label>
            <Input
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              placeholder="Ollama Cloud"
              className="h-7 text-[11px]"
            />

            <div className="grid grid-cols-2 gap-1.5">
              <div>
                <label className="block text-[9.5px] uppercase tracking-[0.08em] text-muted-foreground/60">
                  Provider
                </label>
                <select
                  value={form.provider}
                  onChange={(event) => updateProvider(event.target.value as ModelProvider)}
                  className="mt-1 h-7 w-full rounded-md border border-border bg-transparent px-2 text-[11px] text-foreground outline-none focus:border-ring/60"
                >
                  {PROVIDERS.map((provider) => (
                    <option key={provider.id} value={provider.id} className="bg-popover">
                      {provider.label}
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label className="block text-[9.5px] uppercase tracking-[0.08em] text-muted-foreground/60">
                  Protocol
                </label>
                <select
                  value={form.protocol}
                  onChange={(event) =>
                    setForm({ ...form, protocol: event.target.value as ApiProtocol })
                  }
                  className="mt-1 h-7 w-full rounded-md border border-border bg-transparent px-2 text-[11px] text-foreground outline-none focus:border-ring/60"
                >
                  {PROTOCOLS.map((protocol) => (
                    <option key={protocol.id} value={protocol.id} className="bg-popover">
                      {protocol.label}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            <label className="block text-[9.5px] uppercase tracking-[0.08em] text-muted-foreground/60">
              Base URL
            </label>
            <Input
              value={form.baseUrl}
              onChange={(event) => setForm({ ...form, baseUrl: event.target.value })}
              placeholder="https://ollama.com/v1"
              className="h-7 font-mono text-[11px]"
            />

            <label className="block text-[9.5px] uppercase tracking-[0.08em] text-muted-foreground/60">
              Context window · optional
            </label>
            <Input
              value={form.contextWindow}
              onChange={(event) => setForm({ ...form, contextWindow: event.target.value })}
              placeholder="Из pi get_state; можно задать вручную, например 1000000"
              inputMode="numeric"
              className="h-7 font-mono text-[11px]"
            />

            <label className="block text-[9.5px] uppercase tracking-[0.08em] text-muted-foreground/60">
              API Key
            </label>
            <div className="flex gap-1.5">
              <div className="relative flex-1">
                <Input
                  type={showKey ? "text" : "password"}
                  value={form.apiKey}
                  onChange={(event) => setForm({ ...form, apiKey: event.target.value })}
                  placeholder={
                    form.apiKeySet ? `Сохранён: ${form.maskedKey}` : "sk-..."
                  }
                  className="h-7 pr-8 font-mono text-[11px]"
                  autoComplete="new-password"
                />
                <button
                  type="button"
                  onClick={() => setShowKey((value) => !value)}
                  className="absolute right-1 top-1/2 flex size-5 -translate-y-1/2 items-center justify-center rounded text-muted-foreground hover:text-foreground"
                  aria-label={showKey ? "Скрыть ключ" : "Показать ключ"}
                >
                  {showKey ? <EyeOff className="size-3" /> : <Eye className="size-3" />}
                </button>
              </div>
              {form.apiKeySet ? (
                <Badge variant="success" size="xs" className="self-center">
                  сохранён
                </Badge>
              ) : null}
            </div>
            <p className="text-[9px] leading-relaxed text-muted-foreground/50">
              Пустое поле при редактировании сохраняет текущий ключ.
            </p>

            <label className="block text-[9.5px] uppercase tracking-[0.08em] text-muted-foreground/60">
              Модели подключения
            </label>
            <div className="flex gap-1.5">
              <Input
                value={form.modelInput}
                onChange={(event) => setForm({ ...form, modelInput: event.target.value })}
                onKeyDown={(event) => {
                  if (event.key === "Enter") {
                    event.preventDefault();
                    addModel(form.modelInput);
                  }
                }}
                placeholder="Добавить ID модели вручную"
                className="h-7 flex-1 font-mono text-[11px]"
              />
              <Button
                variant="outline"
                size="sm"
                className="h-7 shrink-0 px-2 text-[10.5px]"
                onClick={() => addModel(form.modelInput)}
                disabled={!form.modelInput.trim()}
              >
                <Plus className="size-3" />
              </Button>
              <Button
                variant="outline"
                size="sm"
                className="h-7 shrink-0 px-2 text-[10.5px]"
                onClick={() => void loadModels()}
                disabled={loadingModels || !form.baseUrl.trim()}
              >
                <RefreshCw className={cn("size-3", loadingModels && "animate-spin")} />
                Загрузить
              </Button>
            </div>

            <div className="space-y-1">
              {form.models.map((model) => (
                <div
                  key={model}
                  className="flex items-center gap-1.5 rounded-md border border-border/60 bg-background/30 px-2 py-1"
                >
                  <button
                    type="button"
                    onClick={() => setForm({ ...form, defaultModelId: model })}
                    className={cn(
                      "flex size-5 shrink-0 items-center justify-center rounded",
                      form.defaultModelId === model
                        ? "text-warning"
                        : "text-muted-foreground/35 hover:text-warning",
                    )}
                    aria-label={`Сделать ${model} моделью по умолчанию`}
                  >
                    <Star className="size-3" fill={form.defaultModelId === model ? "currentColor" : "none"} />
                  </button>
                  <span className="min-w-0 flex-1 truncate font-mono text-[10px] text-foreground/85">
                    {model}
                  </span>
                  {form.defaultModelId === model ? (
                    <Badge variant="outline" size="xs">default</Badge>
                  ) : null}
                  <button
                    type="button"
                    onClick={() => removeModel(model)}
                    className="flex size-5 shrink-0 items-center justify-center rounded text-muted-foreground/40 hover:bg-destructive/10 hover:text-destructive"
                    aria-label={`Убрать ${model}`}
                  >
                    <X className="size-3" />
                  </button>
                </div>
              ))}
              {form.models.length === 0 ? (
                <div className="rounded-md border border-dashed border-border px-2 py-2 text-center text-[9.5px] text-muted-foreground/55">
                  Добавьте модели вручную или загрузите с эндпоинта.
                </div>
              ) : null}
            </div>

            {remoteModels.length > 0 ? (
              <div className="rounded-md border border-border/60 bg-background/30 p-1.5">
                <Input
                  value={modelSearch}
                  onChange={(event) => setModelSearch(event.target.value)}
                  placeholder="Поиск по загруженным моделям"
                  className="mb-1.5 h-6 text-[10px]"
                />
                <div className="max-h-[132px] space-y-0.5 overflow-y-auto">
                  {filteredRemoteModels.map((model) => {
                    const checked = form.models.includes(model);
                    return (
                      <button
                        key={model}
                        type="button"
                        onClick={() => toggleModel(model)}
                        className={cn(
                          "flex w-full items-center gap-1.5 rounded px-1.5 py-1 text-left font-mono text-[9.5px]",
                          checked ? "bg-primary/10 text-foreground" : "text-muted-foreground hover:bg-accent/40",
                        )}
                      >
                        <span
                          className={cn(
                            "flex size-3.5 shrink-0 items-center justify-center rounded border",
                            checked ? "border-primary/50 bg-primary/20" : "border-border/70",
                          )}
                        >
                          {checked ? <span className="size-1.5 rounded-sm bg-primary" /> : null}
                        </span>
                        <span className="min-w-0 flex-1 truncate">{model}</span>
                      </button>
                    );
                  })}
                  {filteredRemoteModels.length === 0 ? (
                    <div className="px-1 py-2 text-center text-[9.5px] text-muted-foreground/55">
                      Ничего не найдено.
                    </div>
                  ) : null}
                </div>
              </div>
            ) : null}
          </div>

          <div className="mt-2 flex justify-end gap-1.5">
            <Button variant="ghost" size="sm" onClick={() => setForm(null)}>
              Отмена
            </Button>
            <Button size="sm" onClick={() => void submit()} disabled={saving}>
              {saving ? "Сохраняю…" : "Сохранить изменения"}
            </Button>
          </div>
        </div>
      ) : null}

      <div className="space-y-1">
        {connections.map((connection) => (
          <div
            key={connection.id}
            className="rounded-md border border-border/60 bg-card/30 px-2.5 py-1.5"
          >
            <div className="flex items-center gap-1.5">
              <span className="truncate text-[11.5px] font-medium text-foreground/90">
                {connection.name}
              </span>
              <Badge
                variant="outline"
                size="xs"
                className={cn("font-mono", protocolMeta(connection.protocol).tone)}
              >
                {protocolMeta(connection.protocol).short}
              </Badge>
              {connection.apiKeySet ? (
                <Badge variant="success" size="xs">
                  key
                </Badge>
              ) : null}
              <div className="ml-auto flex shrink-0 items-center gap-0.5">
                <button
                  type="button"
                  onClick={() => startEdit(connection)}
                  className="flex size-6 items-center justify-center rounded text-muted-foreground/50 hover:bg-accent hover:text-foreground"
                  aria-label={`Редактировать ${connection.name}`}
                >
                  <Pencil className="size-3" />
                </button>
                <InlineConfirmButton
                  onConfirm={() => void deleteModelConnection(connection.id)}
                  className="flex size-6 items-center justify-center rounded text-muted-foreground/50 hover:bg-destructive/10 hover:text-destructive"
                  ariaLabel={`Удалить ${connection.name}`}
                >
                  <Trash2 className="size-3" />
                </InlineConfirmButton>
              </div>
            </div>
            <div className="mt-0.5 flex items-center gap-1.5 font-mono text-[9px] text-muted-foreground/50">
              <span className="truncate">
                {connection.defaultModelId ?? connection.models[0] ?? "no model"}
              </span>
              <span className="text-border">·</span>
              <span className="shrink-0">{connection.models.length} моделей</span>
              <span className="text-border">·</span>
              <span className="truncate">{connection.baseUrl}</span>
              {connection.apiKeySet ? (
                <>
                  <span className="text-border">·</span>
                  <span className="shrink-0">{connection.apiKey}</span>
                </>
              ) : null}
            </div>
          </div>
        ))}
        {connections.length === 0 ? (
          <div className="rounded-md border border-dashed border-border px-3 py-5 text-center text-[10.5px] text-muted-foreground/60">
            Подключений нет. Добавьте провайдера и модель.
          </div>
        ) : null}
      </div>
    </div>
  );
}
