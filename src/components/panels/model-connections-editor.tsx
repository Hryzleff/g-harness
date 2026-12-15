import { Eye, EyeOff, Pencil, Plus, RefreshCw, Star, Trash2, X } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import * as api from "@/lib/api";
import {
  applyOAuthEvent,
  emptyOAuthState,
  type OAuthCardState,
} from "@/lib/oauth-events";
import { ProviderIcon, resolveProviderIcon } from "@/components/brand/provider-icons";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { InlineConfirmButton } from "@/components/ui/inline-confirm";
import { Input } from "@/components/ui/input";
import { pluralEn, pluralRu, useT } from "@/lib/i18n";
import { formatModelWindow, modelWindow } from "@/lib/model-metadata";
import { PROTOCOLS, protocolMeta } from "@/lib/protocols";
import {
  API_PRESETS,
  OAUTH_PRESETS,
  type ProviderPreset,
} from "@/lib/provider-presets";
import { useApp } from "@/lib/store";
import type {
  ApiProtocol,
  ModelConnection,
  ModelProvider,
  OAuthStatus,
  RemoteModel,
} from "@/lib/types";
import { cn } from "@/lib/utils";

const PROVIDERS: Array<{ id: ModelProvider; label: string }> = [
  { id: "custom", label: "Custom" },
  { id: "openai", label: "OpenAI" },
  { id: "anthropic", label: "Anthropic" },
  { id: "google", label: "Google Gemini" },
  { id: "ollama", label: "Ollama" },
];

const PRESETS: Record<string, { baseUrl: string; protocol: ApiProtocol }> = {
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

type PresetDraft = {
  preset: ProviderPreset;
  name: string;
  apiKey: string;
  connectionId: string | null;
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
  const { t, locale } = useT();
  const connections = useApp((state) => state.modelConnections);
  const saveModelConnection = useApp((state) => state.saveModelConnection);
  const deleteModelConnection = useApp((state) => state.deleteModelConnection);
  const discoverProviderModels = useApp((state) => state.discoverProviderModels);
  const [form, setForm] = useState<FormState | null>(null);
  const [presetDraft, setPresetDraft] = useState<PresetDraft | null>(null);
  const [presetBusy, setPresetBusy] = useState(false);
  const [oauth, setOauth] = useState<OAuthCardState | null>(null);
  const [oauthValue, setOauthValue] = useState("");
  const [oauthStatuses, setOauthStatuses] = useState<Record<string, OAuthStatus>>({});

  useEffect(() => {
    let dispose: (() => void) | undefined;
    void api.onProviderOAuth((event) => {
      setOauth((current) =>
        current && current.provider === event.provider
          ? applyOAuthEvent(current, event)
          : current,
      );
      if (event.done) {
        setOauthStatuses((current) => ({
          ...current,
          [event.provider]: {
            status: event.success ? "ready" : "not_ready",
            provider: event.provider,
            reason: event.message ?? null,
          },
        }));
        if (event.success) {
          void api.getBootstrap().then((data) => {
            useApp.setState({
              modelConnections: data.modelConnections,
              pi: data.pi,
              activeConnectionId: data.activeConnectionId,
              activeModelId: data.activeModelId,
              defaultConnectionId: data.activeConnectionId,
              defaultModelId: data.activeModelId,
            });
          });
        }
      }
    }).then((unsubscribe) => {
      dispose = unsubscribe;
    });
    for (const preset of OAUTH_PRESETS) {
      void api
        .checkProviderAuth(preset.id)
        .then((status) =>
          setOauthStatuses((current) => ({ ...current, [preset.id]: status })),
        )
        .catch(() => undefined);
    }
    return () => dispose?.();
  }, []);
  const [showKey, setShowKey] = useState(false);
  const [saving, setSaving] = useState(false);
  const [loadingModels, setLoadingModels] = useState(false);
  const [remoteModels, setRemoteModels] = useState<RemoteModel[]>([]);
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

  const startOauth = async (preset: ProviderPreset) => {
    setPresetDraft(null);
    setOauth(emptyOAuthState(preset.id));
    setOauthValue("");
    try {
      const initial = await api.startProviderOAuth(preset.id);
      setOauth((current) =>
        current ? applyOAuthEvent(current, initial) : current,
      );
    } catch (error) {
      setOauth((current) =>
        current
          ? {
              ...current,
              status: "error",
              message: error instanceof Error ? error.message : String(error),
            }
          : current,
      );
    }
  };

  const submitOauth = async () => {
    if (!oauth || !oauthValue.trim()) return;
    try {
      await api.submitProviderOAuth(oauth.provider, oauthValue.trim());
      setOauthValue("");
    } catch (error) {
      toast.error(t("models.toast.oauthSubmitFailed"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const cancelOauth = async () => {
    if (!oauth) return;
    try {
      await api.cancelProviderOAuth(oauth.provider);
    } catch {
      // The child may already have exited.
    }
    setOauth(null);
  };

  const logout = async (provider: string) => {
    try {
      await api.logoutProvider(provider);
      setOauthStatuses((current) => ({
        ...current,
        [provider]: { status: "not_ready", provider, reason: "logged_out" },
      }));
      setOauth(null);
      void useApp.getState().refreshPi();
    } catch (error) {
      toast.error(t("models.toast.logoutFailed"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const openPreset = (preset: ProviderPreset) => {
    const existing = connections.find(
      (connection) =>
        connection.provider === preset.id && connection.protocol === preset.protocol,
    );
    setForm(null);
    setPresetDraft({
      preset,
      name: existing?.name ?? preset.label,
      apiKey: "",
      connectionId: existing?.id ?? null,
    });
  };

  const submitPreset = async () => {
    if (!presetDraft) return;
    const existing = presetDraft.connectionId
      ? connections.find((connection) => connection.id === presetDraft.connectionId)
      : null;
    const trimmedKey = presetDraft.apiKey.trim();
    if (presetDraft.preset.needsKey && !trimmedKey && !existing?.apiKeySet) {
      toast.error(t("models.toast.apiKeyRequired"));
      return;
    }
    setPresetBusy(true);
    try {
      const saved = await saveModelConnection({
        id: presetDraft.connectionId,
        name: presetDraft.name.trim() || presetDraft.preset.label,
        provider: presetDraft.preset.id,
        protocol: presetDraft.preset.protocol,
        baseUrl: presetDraft.preset.baseUrl,
        apiKey: trimmedKey ? trimmedKey : null,
        models: existing?.models ?? [],
        defaultModelId: existing?.defaultModelId ?? null,
        contextWindow: existing?.contextWindow ?? null,
      });
      if (!saved) return;
      await discoverProviderModels(saved.id);
      setPresetDraft(null);
    } finally {
      setPresetBusy(false);
    }
  };

  const updateProvider = (provider: ModelProvider) => {
    if (!form) return;
    const preset = PRESETS[provider];
    setForm({
      ...form,
      provider,
      baseUrl: provider === "custom" || !preset ? form.baseUrl : preset.baseUrl,
      protocol: provider === "custom" || !preset ? form.protocol : preset.protocol,
    });
  };

  const submit = async () => {
    if (!form) return;
    const url = form.baseUrl.trim();
    try {
      const parsed = new URL(url);
      if (parsed.protocol !== "http:" && parsed.protocol !== "https:") throw new Error();
    } catch {
      toast.error(t("models.toast.invalidBaseUrl"));
      return;
    }
    if (!form.name.trim() || form.models.length === 0) {
      toast.error(t("models.toast.nameAndModelRequired"));
      return;
    }
    const contextWindow = form.contextWindow.trim()
      ? Number(form.contextWindow.replace(/\s/g, ""))
      : null;
    if (
      contextWindow != null &&
      (!Number.isFinite(contextWindow) || contextWindow <= 0)
    ) {
      toast.error(t("models.toast.invalidContextWindow"));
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
      const catalog = await api.fetchRemoteModelCatalog(
        form.baseUrl.trim(),
        form.apiKey.trim(),
        form.protocol,
        form.provider,
        form.id,
      );
      setRemoteModels(catalog);
    } catch (error) {
      toast.error(t("models.toast.loadModelsFailed"), {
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
    model.id.toLowerCase().includes(modelSearch.trim().toLowerCase()),
  );
  const editingConnection = form?.id
    ? connections.find((connection) => connection.id === form.id) ?? null
    : null;
  const formWindow = (model: string) => {
    if (editingConnection) return modelWindow(editingConnection, model);
    const manual = Number(form?.contextWindow.replace(/\s/g, "") ?? "");
    if (Number.isFinite(manual) && manual > 0) {
      return { tokens: manual, source: "override" as const };
    }
    return { tokens: null, source: "default" as const };
  };

  const connectedPreset = (preset: ProviderPreset) =>
    connections.find(
      (connection) =>
        connection.provider === preset.id && connection.protocol === preset.protocol,
    );

  const oauthBadgeLabel = (status: OAuthCardState["status"]): string => {
    switch (status) {
      case "running":
        return t("models.oauth.status.running");
      case "ready":
        return t("models.oauth.status.connected");
      case "error":
        return t("models.oauth.status.error");
      default:
        return t("models.oauth.status.idle");
    }
  };

  const formatModelCount = (count: number): string =>
    t(
      locale === "ru"
        ? (pluralRu(
            count,
            "models.list.count.one",
            "models.list.count.few",
            "models.list.count.many",
          ) as
            | "models.list.count.one"
            | "models.list.count.few"
            | "models.list.count.many")
        : (pluralEn(count, "models.list.count.one", "models.list.count.many") as
            | "models.list.count.one"
            | "models.list.count.many"),
      { count },
    );

  return (
    <div className="space-y-4">
      <section className="space-y-1.5">
        <div>
          <h3 className="text-sm font-medium text-foreground">{t("models.oauth.title")}</h3>
          <p className="text-[0.8125rem] leading-relaxed text-muted-foreground/70">
            {t("models.oauth.description")}
          </p>
        </div>
        <div className="grid gap-1.5 sm:grid-cols-2">
          {OAUTH_PRESETS.map((preset) => {
            const checked = oauthStatuses[preset.id]?.status;
            const connected =
              checked === "ready" ||
              (checked === undefined && Boolean(connectedPreset(preset)));
            const running =
              oauth?.provider === preset.id && oauth.status === "running";
            return (
              <button
                key={preset.id}
                type="button"
                onClick={() => void startOauth(preset)}
                className="flex items-center gap-2 rounded-md border border-border/60 bg-card/30 px-2.5 py-2 text-left hover:border-border"
              >
                <ProviderIcon
                  id={resolveProviderIcon(preset.id, preset.label)}
                  className="mt-0.5 size-5 self-start text-foreground/85"
                />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-sm text-foreground/90">
                    {preset.label}
                  </span>
                  <span className="block truncate font-mono text-[0.8125rem] text-muted-foreground/50">
                    {preset.id}
                  </span>
                </span>
                <Badge
                  variant={connected ? "success" : running ? "info" : "outline"}
                  size="xs"
                >
                  {connected
                    ? t("models.oauth.status.connected")
                    : running
                      ? t("models.oauth.status.running")
                      : oauthStatuses[preset.id]?.status === "not_ready"
                        ? t("models.oauth.status.signIn")
                        : t("models.oauth.status.idle")}
                </Badge>
              </button>
            );
          })}
        </div>
      </section>

      {oauth ? (
        <div className="rounded-lg border border-primary/25 bg-primary/5 p-3">
          <div className="mb-2 flex items-center justify-between">
            <div className="flex items-center gap-1.5">
              <span className="text-sm font-medium text-foreground">
                {OAUTH_PRESETS.find((preset) => preset.id === oauth.provider)?.label ??
                  oauth.provider}
              </span>
              <Badge
                variant={
                  oauth.status === "ready"
                    ? "success"
                    : oauth.status === "error"
                      ? "destructive"
                      : "info"
                }
                size="xs"
              >
                {oauthBadgeLabel(oauth.status)}
              </Badge>
            </div>
            <button
              type="button"
              onClick={() => void cancelOauth()}
              className="flex size-6 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
              aria-label={t("models.oauth.closeAria")}
            >
              <X className="size-3.5" />
            </button>
          </div>
          {oauth.url ? (
            <a
              href={oauth.url}
              target="_blank"
              rel="noreferrer"
              className="block break-all rounded border border-border/60 bg-background/30 px-2 py-1.5 font-mono text-[0.8125rem] text-info hover:underline"
            >
              {oauth.url}
            </a>
          ) : null}
          {oauth.userCode ? (
            <div className="mt-1.5 flex items-center gap-2">
              <span className="text-[0.8125rem] text-muted-foreground/70">
                {t("models.oauth.deviceCode")}
              </span>
              <code className="rounded bg-muted px-1.5 py-0.5 font-mono text-sm text-foreground">
                {oauth.userCode}
              </code>
            </div>
          ) : null}
          {oauth.status === "running" ? (
            <div className="mt-1.5 flex gap-1.5">
              <Input
                value={oauthValue}
                onChange={(event) => setOauthValue(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") {
                    event.preventDefault();
                    void submitOauth();
                  }
                }}
                placeholder={t("models.oauth.inputPlaceholder")}
                className="h-8 flex-1 font-mono text-[0.8125rem]"
              />
              <Button
                size="sm"
                className="h-8"
                onClick={() => void submitOauth()}
                disabled={!oauthValue.trim()}
              >
                {t("models.oauth.submit")}
              </Button>
              <Button
                variant="outline"
                size="sm"
                className="h-8"
                onClick={() => void cancelOauth()}
              >
                {t("models.oauth.cancel")}
              </Button>
            </div>
          ) : null}
          {oauth.message ? (
            <p className="mt-1.5 text-[0.8125rem] leading-relaxed text-muted-foreground/70">
              {oauth.message}
            </p>
          ) : null}
          {oauth.log.length > 0 ? (
            <div className="mt-1.5 max-h-24 overflow-y-auto rounded border border-border/50 bg-background/30 px-2 py-1 font-mono text-[0.75rem] leading-relaxed text-muted-foreground/60">
              {oauth.log.slice(-8).map((line, index) => (
                <div key={`${index}-${line}`} className="truncate">
                  {line}
                </div>
              ))}
            </div>
          ) : null}
          {oauth.status === "ready" ? (
            <div className="mt-2 flex justify-end">
              <Button
                variant="outline"
                size="sm"
                onClick={() => void logout(oauth.provider)}
              >
                {t("models.oauth.logout")}
              </Button>
            </div>
          ) : null}
        </div>
      ) : null}

      <section className="space-y-1.5">
        <div>
          <h3 className="text-sm font-medium text-foreground">{t("models.providers.title")}</h3>
          <p className="text-[0.8125rem] leading-relaxed text-muted-foreground/70">
            {t("models.providers.description")}
          </p>
        </div>
        <div className="grid gap-1.5 sm:grid-cols-2">
          {API_PRESETS.filter((preset) => preset.kind !== "custom").map((preset) => {
            const existing = connectedPreset(preset);
            const connected = Boolean(
              existing && existing.models.length > 0 && (!preset.needsKey || existing.apiKeySet),
            );
            return (
              <button
                key={preset.id}
                type="button"
                onClick={() => openPreset(preset)}
                className="flex items-center gap-2 rounded-md border border-border/60 bg-card/30 px-2.5 py-2 text-left hover:border-border"
              >
                <ProviderIcon
                  id={resolveProviderIcon(preset.id, preset.label)}
                  className="mt-0.5 size-5 self-start text-foreground/85"
                />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-sm text-foreground/90">
                    {preset.label}
                  </span>
                  <span className="block truncate font-mono text-[0.8125rem] text-muted-foreground/50">
                    {preset.kind === "ollama"
                      ? t("models.providers.ollamaSubtitle")
                      : preset.kind === "ollama-cloud"
                        ? "ollama.com/v1"
                        : preset.envVar}
                  </span>
                </span>
                <Badge variant={connected ? "success" : "outline"} size="xs">
                  {connected
                    ? t("models.oauth.status.connected")
                    : preset.needsKey
                      ? t("models.providers.badgeKey")
                      : t("models.providers.badgeLocal")}
                </Badge>
              </button>
            );
          })}
        </div>
      </section>

      {presetDraft ? (
        <div className="rounded-lg border border-primary/25 bg-primary/5 p-3">
          <div className="mb-2 flex items-center justify-between">
            <span className="text-sm font-medium text-foreground">
              {presetDraft.preset.label}
            </span>
            <button
              type="button"
              onClick={() => setPresetDraft(null)}
              className="flex size-6 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
              aria-label={t("models.preset.closeAria")}
            >
              <X className="size-3.5" />
            </button>
          </div>
          <div className="space-y-1.5">
            <Input
              value={presetDraft.name}
              onChange={(event) =>
                setPresetDraft({ ...presetDraft, name: event.target.value })
              }
              placeholder={t("models.preset.namePlaceholder")}
              className="h-8 text-sm"
            />
            {presetDraft.preset.needsKey ? (
              <Input
                type="password"
                value={presetDraft.apiKey}
                onChange={(event) =>
                  setPresetDraft({ ...presetDraft, apiKey: event.target.value })
                }
                placeholder={
                  presetDraft.preset.kind === "ollama-cloud"
                    ? "Ollama API key"
                    : `${presetDraft.preset.envVar ?? "API key"}`
                }
                className="h-8 font-mono text-[0.8125rem]"
                autoComplete="new-password"
              />
            ) : (
              <p className="text-[0.8125rem] text-muted-foreground/60">
                {t("models.preset.ollamaNoKeyHint")}
              </p>
            )}
            <p className="text-[0.8125rem] leading-relaxed text-muted-foreground/50">
              {presetDraft.preset.kind === "native"
                ? t("models.preset.nativeHint")
                : presetDraft.preset.kind === "oauth"
                  ? t("models.preset.oauthHint")
                  : t("models.preset.endpointHint")}
            </p>
          </div>
          <div className="mt-2 flex justify-end gap-1.5">
            <Button variant="ghost" size="sm" onClick={() => setPresetDraft(null)}>
              {t("models.form.cancel")}
            </Button>
            <Button
              size="sm"
              onClick={() => void submitPreset()}
              disabled={
                presetBusy ||
                (presetDraft.preset.needsKey &&
                  !presetDraft.apiKey.trim() &&
                  !presetDraft.connectionId)
              }
            >
              {presetBusy ? t("models.preset.connecting") : t("models.preset.connect")}
            </Button>
          </div>
        </div>
      ) : null}

      <section className="space-y-1.5">
        <div className="flex items-center justify-between">
          <div>
            <h3 className="text-sm font-medium text-foreground">
              {t("models.custom.title")}
            </h3>
            <p className="text-[0.8125rem] leading-relaxed text-muted-foreground/70">
              {t("models.custom.description")}
            </p>
          </div>
          <Button size="sm" className="h-8 px-2.5 text-sm" onClick={startAdd}>
            <Plus className="size-3.5" />
            {t("models.custom.addButton")}
          </Button>
        </div>
      </section>

      {form ? (
        <div className="rounded-lg border border-primary/25 bg-primary/5 p-3">
          <div className="mb-2 flex items-center justify-between">
            <span className="text-sm font-medium text-foreground">
              {form.id ? t("models.form.titleEdit") : t("models.form.titleNew")}
            </span>
            <button
              type="button"
              onClick={() => setForm(null)}
              className="flex size-6 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
              aria-label={t("models.form.closeAria")}
            >
              <X className="size-3.5" />
            </button>
          </div>

          <div className="space-y-1.5">
            <label className="block text-xs uppercase tracking-[0.08em] text-muted-foreground/60">
              {t("models.form.nameLabel")}
            </label>
            <Input
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              placeholder="Ollama Cloud"
              className="h-8 text-sm"
            />

            <div className="grid grid-cols-2 gap-1.5">
              <div>
                <label className="block text-xs uppercase tracking-[0.08em] text-muted-foreground/60">
                  {t("models.form.providerLabel")}
                </label>
                <select
                  value={form.provider}
                  onChange={(event) => updateProvider(event.target.value as ModelProvider)}
                  className="mt-1 h-8 w-full rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
                >
                  {PROVIDERS.map((provider) => (
                    <option key={provider.id} value={provider.id} className="bg-popover">
                      {provider.label}
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label className="block text-xs uppercase tracking-[0.08em] text-muted-foreground/60">
                  {t("models.form.protocolLabel")}
                </label>
                <select
                  value={form.protocol}
                  onChange={(event) =>
                    setForm({ ...form, protocol: event.target.value as ApiProtocol })
                  }
                  className="mt-1 h-8 w-full rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
                >
                  {PROTOCOLS.map((protocol) => (
                    <option key={protocol.id} value={protocol.id} className="bg-popover">
                      {protocol.label}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            <label className="block text-xs uppercase tracking-[0.08em] text-muted-foreground/60">
              {t("models.form.baseUrlLabel")}
            </label>
            <Input
              value={form.baseUrl}
              onChange={(event) => setForm({ ...form, baseUrl: event.target.value })}
              placeholder="https://ollama.com/v1"
              className="h-8 font-mono text-[0.8125rem]"
            />

            <label className="block text-xs uppercase tracking-[0.08em] text-muted-foreground/60">
              {t("models.form.contextWindowLabel")}
            </label>
            <Input
              value={form.contextWindow}
              onChange={(event) => setForm({ ...form, contextWindow: event.target.value })}
              placeholder={t("models.form.contextWindowPlaceholder")}
              inputMode="numeric"
              className="h-8 font-mono text-[0.8125rem]"
            />

            <label className="block text-xs uppercase tracking-[0.08em] text-muted-foreground/60">
              {t("models.form.apiKeyLabel")}
            </label>
            <div className="flex gap-1.5">
              <div className="relative flex-1">
                <Input
                  type={showKey ? "text" : "password"}
                  value={form.apiKey}
                  onChange={(event) => setForm({ ...form, apiKey: event.target.value })}
                  placeholder={
                    form.apiKeySet
                      ? t("models.form.apiKeySavedPlaceholder", { masked: form.maskedKey })
                      : "sk-..."
                  }
                  className="h-8 pr-8 font-mono text-[0.8125rem]"
                  autoComplete="new-password"
                />
                <button
                  type="button"
                  onClick={() => setShowKey((value) => !value)}
                  className="absolute right-1 top-1/2 flex size-5 -translate-y-1/2 items-center justify-center rounded text-muted-foreground hover:text-foreground"
                  aria-label={showKey ? t("models.form.hideKeyAria") : t("models.form.showKeyAria")}
                >
                  {showKey ? <EyeOff className="size-3.5" /> : <Eye className="size-3.5" />}
                </button>
              </div>
              {form.apiKeySet ? (
                <Badge variant="success" size="xs" className="self-center">
                  {t("models.form.apiKeySavedBadge")}
                </Badge>
              ) : null}
            </div>
            <p className="text-[0.8125rem] leading-relaxed text-muted-foreground/50">
              {t("models.form.apiKeyKeepHint")}
            </p>

            <label className="block text-xs uppercase tracking-[0.08em] text-muted-foreground/60">
              {t("models.form.modelsLabel")}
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
                placeholder={t("models.form.addModelPlaceholder")}
                className="h-8 flex-1 font-mono text-[0.8125rem]"
              />
              <Button
                variant="outline"
                size="sm"
                className="h-8 shrink-0 px-2 text-sm"
                onClick={() => addModel(form.modelInput)}
                disabled={!form.modelInput.trim()}
              >
                <Plus className="size-4" />
              </Button>
              <Button
                variant="outline"
                size="sm"
                className="h-8 shrink-0 px-2.5 text-sm"
                onClick={() => void loadModels()}
                disabled={loadingModels || !form.baseUrl.trim()}
              >
                <RefreshCw className={cn("size-4", loadingModels && "animate-spin")} />
                {t("models.form.loadModels")}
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
                    aria-label={t("models.form.setDefaultAria", { model })}
                  >
                    <Star className="size-3.5" fill={form.defaultModelId === model ? "currentColor" : "none"} />
                  </button>
                  <span className="min-w-0 flex-1 truncate font-mono text-[0.8125rem] text-foreground/85">
                    {model}
                  </span>
                  {(() => {
                    const window = formWindow(model);
                    return (
                      <Badge
                        variant={window.source === "default" ? "outline" : "secondary"}
                        size="xs"
                        className={cn(
                          "shrink-0 font-mono",
                          window.source === "default" && "text-muted-foreground/55",
                        )}
                        title={
                          window.source === "default"
                            ? t("models.form.windowDefaultTitleForm")
                            : window.source === "override"
                              ? t("models.form.windowOverrideTitle")
                              : t("models.form.windowProviderTitle")
                        }
                      >
                        {window.source === "default"
                          ? t("models.form.windowDefaultBadge")
                          : formatModelWindow(window.tokens)}
                      </Badge>
                    );
                  })()}
                  {form.defaultModelId === model ? (
                    <Badge variant="outline" size="xs">{t("models.form.defaultBadge")}</Badge>
                  ) : null}
                  <button
                    type="button"
                    onClick={() => removeModel(model)}
                    className="flex size-5 shrink-0 items-center justify-center rounded text-muted-foreground/40 hover:bg-destructive/10 hover:text-destructive"
                    aria-label={t("models.form.removeModelAria", { model })}
                  >
                    <X className="size-3.5" />
                  </button>
                </div>
              ))}
              {form.models.length === 0 ? (
                <div className="rounded-md border border-dashed border-border px-2 py-2 text-center text-[0.8125rem] text-muted-foreground/55">
                  {t("models.form.noModels")}
                </div>
              ) : null}
            </div>

            {remoteModels.length > 0 ? (
              <div className="rounded-md border border-border/60 bg-background/30 p-1.5">
                <Input
                  value={modelSearch}
                  onChange={(event) => setModelSearch(event.target.value)}
                  placeholder={t("models.form.searchModelsPlaceholder")}
                  className="mb-1.5 h-8 text-sm"
                />
                <div className="max-h-[8.25rem] space-y-0.5 overflow-y-auto">
                  {filteredRemoteModels.map((model) => {
                    const checked = form.models.includes(model.id);
                    return (
                      <button
                        key={model.id}
                        type="button"
                        onClick={() => toggleModel(model.id)}
                        className={cn(
                          "flex w-full items-center gap-1.5 rounded px-1.5 py-1 text-left font-mono text-sm",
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
                        <span className="min-w-0 flex-1 truncate">{model.id}</span>
                        <Badge variant="outline" size="xs" className="shrink-0 font-mono">
                          {formatModelWindow(model.metadata.contextWindow)}
                        </Badge>
                      </button>
                    );
                  })}
                  {filteredRemoteModels.length === 0 ? (
                    <div className="px-1 py-2 text-center text-[0.8125rem] text-muted-foreground/55">
                      {t("models.form.nothingFound")}
                    </div>
                  ) : null}
                </div>
              </div>
            ) : null}
          </div>

          <div className="mt-2 flex justify-end gap-1.5">
            <Button variant="ghost" size="sm" onClick={() => setForm(null)}>
              {t("models.form.cancel")}
            </Button>
            <Button size="sm" onClick={() => void submit()} disabled={saving}>
              {saving ? t("models.form.saving") : t("models.form.saveChanges")}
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
              <ProviderIcon
                id={resolveProviderIcon(connection.provider, connection.name)}
                className="size-4 text-foreground/85"
              />
              <span className="truncate text-sm font-medium text-foreground/90">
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
                  {t("models.list.keyBadge")}
                </Badge>
              ) : null}
              <div className="ml-auto flex shrink-0 items-center gap-0.5">
                <button
                  type="button"
                  onClick={() => void discoverProviderModels(connection.id)}
                  className="flex size-6 items-center justify-center rounded text-muted-foreground/50 hover:bg-accent hover:text-foreground"
                  aria-label={t("models.list.refreshAria", { name: connection.name })}
                  title={t("models.list.refreshTitle")}
                >
                  <RefreshCw className="size-4" />
                </button>
                {connection.protocol === "pi-native" ||
                connection.protocol === "pi-oauth" ? null : (
                  <button
                    type="button"
                    onClick={() => startEdit(connection)}
                    className="flex size-6 items-center justify-center rounded text-muted-foreground/50 hover:bg-accent hover:text-foreground"
                    aria-label={t("models.list.editAria", { name: connection.name })}
                  >
                    <Pencil className="size-4" />
                  </button>
                )}
                <InlineConfirmButton
                  onConfirm={() => void deleteModelConnection(connection.id)}
                  className="flex size-6 items-center justify-center rounded text-muted-foreground/50 hover:bg-destructive/10 hover:text-destructive"
                  ariaLabel={t("models.list.deleteAria", { name: connection.name })}
                >
                  <Trash2 className="size-4" />
                </InlineConfirmButton>
              </div>
            </div>
            <div className="mt-0.5 flex items-center gap-1.5 font-mono text-[0.8125rem] text-muted-foreground/50">
              <span className="truncate">
                {connection.defaultModelId ?? connection.models[0] ?? t("models.list.noModel")}
              </span>
              <span className="text-border">·</span>
              <span className="shrink-0">{formatModelCount(connection.models.length)}</span>
              <span className="text-border">·</span>
              {(() => {
                const defaultModel =
                  connection.defaultModelId ?? connection.models[0] ?? "";
                const window = modelWindow(connection, defaultModel);
                return (
                  <Badge
                    variant={window.source === "default" ? "outline" : "secondary"}
                    size="xs"
                    className={cn(
                      "shrink-0 font-mono",
                      window.source === "default" && "text-muted-foreground/55",
                    )}
                    title={
                      window.source === "default"
                        ? t("models.form.windowDefaultTitleList")
                        : window.source === "override"
                          ? t("models.form.windowOverrideTitle")
                          : t("models.form.windowProviderTitle")
                    }
                  >
                    {window.source === "default"
                      ? t("models.form.windowDefaultBadge")
                      : formatModelWindow(window.tokens)}
                  </Badge>
                );
              })()}
              <span className="text-border">·</span>
              <span className="truncate">
                {connection.baseUrl || connection.provider}
              </span>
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
          <div className="rounded-md border border-dashed border-border px-3 py-5 text-center text-[0.8125rem] text-muted-foreground/60">
            {t("models.list.empty")}
          </div>
        ) : null}
      </div>
    </div>
  );
}
