import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  ClipboardList,
  Cpu,
  MessageSquareText,
  Plug,
  RefreshCw,
  ScrollText,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Terminal,
  Type,
  Wrench,
} from "lucide-react";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { toast } from "sonner";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { Input, Textarea } from "@/components/ui/input";
import { InlineConfirmButton } from "@/components/ui/inline-confirm";
import { Sheet, SheetContent } from "@/components/ui/sheet";
import { Switch } from "@/components/ui/switch";
import { McpServersManager } from "@/components/panels/mcp-servers-manager";
import { ModelConnectionsEditor } from "@/components/panels/model-connections-editor";
import { SkillEditor } from "@/components/panels/skill-editor";
import * as api from "@/lib/api";
import { duplicateSlug as nextDuplicateSlug, isValidSlug } from "@/lib/skill-slug";
import { useApp } from "@/lib/store";
import type { AuditEvent, MaskingPolicy, PromptRecord, Skill } from "@/lib/types";
import { stepUiScale, UI_SCALE_MAX, UI_SCALE_MIN, UI_SCALE_STEP } from "@/lib/types";
import { cn } from "@/lib/utils";

type SettingsSection =
  | "connections"
  | "behavior"
  | "builtin"
  | "mcp"
  | "skills"
  | "prompts"
  | "rules"
  | "masking"
  | "appearance"
  | "runtime";

const SECTION_META: Record<
  SettingsSection,
  { title: string; description: string; icon: ReactNode }
> = {
  connections: {
    title: "Подключения LLM",
    description: "Провайдер, протокол, Base URL, ключ и модель в одном профиле.",
    icon: <Cpu className="size-4" />,
  },
  behavior: {
    title: "Поведение и лимиты",
    description: "Модели по умолчанию и ограничения вывода инструментов.",
    icon: <SlidersHorizontal className="size-4" />,
  },
  appearance: {
    title: "Внешний вид",
    description: "Масштаб интерфейса: текст, отступы и элементы управления.",
    icon: <Type className="size-4" />,
  },
  builtin: {
    title: "Инструменты рантайма",
    description: "Нативные инструменты ядра, не являющиеся MCP-серверами.",
    icon: <Wrench className="size-4" />,
  },
  mcp: {
    title: "MCP-серверы",
    description: "Только реальные внешние stdio/HTTP подключения.",
    icon: <Plug className="size-4" />,
  },
  skills: {
    title: "Скиллы",
    description: "Глобальные скиллы G Harness и сохранённые шаблоны задач.",
    icon: <Sparkles className="size-4" />,
  },
  prompts: {
    title: "Промпты",
    description: "Слэш-промпты из <config_dir>/prompts, доступные в любом чате.",
    icon: <MessageSquareText className="size-4" />,
  },
  rules: {
    title: "Глобальные правила",
    description: "Markdown-правила для чатов без проекта и проектов с наследованием.",
    icon: <ScrollText className="size-4" />,
  },
  masking: {
    title: "Маскирование PII",
    description: "Политика харнесса для данных, которые уходят в модель и аудит.",
    icon: <ShieldCheck className="size-4" />,
  },
  runtime: {
    title: "Рантайм и пути",
    description: "Бинарник pi, база SQLite и диагностика.",
    icon: <Terminal className="size-4" />,
  },
};

export function SettingsPanel() {
  const open = useApp((state) => state.panel === "settings");
  const closePanel = useApp((state) => state.closePanel);
  const pi = useApp((state) => state.pi);
  const dbPath = useApp((state) => state.dbPath);
  const servers = useApp((state) => state.servers);
  const builtinTools = useApp((state) => state.builtinTools);
  const modelConnections = useApp((state) => state.modelConnections);
  const skills = useApp((state) => state.skills);
  const templates = useApp((state) => state.templates);
  const prompts = useApp((state) => state.prompts);
  const globalRules = useApp((state) => state.globalRules);
  const defaultConnectionId = useApp((state) => state.defaultConnectionId);
  const defaultModelId = useApp((state) => state.defaultModelId);
  const btwModelId = useApp((state) => state.btwModelId);
  const truncateHeadLines = useApp((state) => state.truncateHeadLines);
  const truncateTailLines = useApp((state) => state.truncateTailLines);
  const warmSpare = useApp((state) => state.warmSpare);
  const uiScale = useApp((state) => state.uiScale);
  const refreshPi = useApp((state) => state.refreshPi);
  const refreshSkills = useApp((state) => state.refreshSkills);
  const refreshPrompts = useApp((state) => state.refreshPrompts);
  const refreshSlashCommands = useApp((state) => state.refreshSlashCommands);
  const toggleBuiltinTool = useApp((state) => state.toggleBuiltinTool);
  const setDefaultModel = useApp((state) => state.setDefaultModel);
  const setBtwModel = useApp((state) => state.setBtwModel);
  const setTruncation = useApp((state) => state.setTruncation);
  const setWarmSpare = useApp((state) => state.setWarmSpare);
  const setUiScale = useApp((state) => state.setUiScale);

  const [section, setSection] = useState<SettingsSection>("connections");
  const [checkingPi, setCheckingPi] = useState(false);
  const [audit, setAudit] = useState<AuditEvent[]>([]);
  const [head, setHead] = useState(truncateHeadLines);
  const [tail, setTail] = useState(truncateTailLines);

  useEffect(() => {
    if (!open) return;
    void refreshPi();
    void refreshSkills();
    void refreshPrompts();
    void refreshSlashCommands();
    void api.listAuditEvents(8).then(setAudit).catch(() => setAudit([]));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  useEffect(() => {
    setHead(truncateHeadLines);
    setTail(truncateTailLines);
  }, [truncateHeadLines, truncateTailLines]);

  const enabledBuiltin = builtinTools.filter((tool) => tool.enabled).length;
  const globalSkills = useMemo(
    () => skills.filter((skill) => skill.scope === "global"),
    [skills],
  );
  const rulesTokens = Math.ceil(globalRules.length / 4);

  const onCheckPi = async () => {
    setCheckingPi(true);
    try {
      await refreshPi();
      toast.success("Статус pi обновлён");
    } finally {
      setCheckingPi(false);
    }
  };

  const saveLimits = async () => {
    await setTruncation(head, tail);
  };

  const meta = SECTION_META[section];

  return (
    <Sheet open={open} onOpenChange={(next) => !next && closePanel()}>
      <SheetContent
        title="Настройки"
        description="Подключения моделей, инструменты, MCP и диагностика рантайма."
        icon={<ShieldCheck className="size-4" />}
        className="max-w-[70rem]"
        bodyClassName="p-0"
        footer={
          <div className="flex items-center justify-between text-xs text-muted-foreground/60">
            <span>G Harness 0.1.0 · Tauri 2 · SQLite</span>
            <span>Изменения сохраняются в локальную SQLite</span>
          </div>
        }
      >
        <div className="flex h-full min-h-0">
          <aside className="w-[15.5rem] shrink-0 overflow-y-auto border-r border-border/60 bg-muted/10 px-3 py-4">
            <NavGroup label="Модели и доступ">
              <NavItem
                active={section === "connections"}
                onClick={() => setSection("connections")}
                icon={<Cpu className="size-3.5" />}
                label="Интеграции и модели"
                badge={String(modelConnections.length)}
              />
              <NavItem
                active={section === "behavior"}
                onClick={() => setSection("behavior")}
                icon={<SlidersHorizontal className="size-3.5" />}
                label="Поведение и лимиты"
              />
            </NavGroup>
            <NavGroup label="Инструменты">
              <NavItem
                active={section === "builtin"}
                onClick={() => setSection("builtin")}
                icon={<Wrench className="size-3.5" />}
                label="Инструменты рантайма"
                badge={`${enabledBuiltin}/${builtinTools.length}`}
              />
              <NavItem
                active={section === "mcp"}
                onClick={() => setSection("mcp")}
                icon={<Plug className="size-3.5" />}
                label="MCP-серверы"
                badge={String(servers.length)}
              />
              <NavItem
                active={section === "skills"}
                onClick={() => setSection("skills")}
                icon={<Sparkles className="size-3.5" />}
                label="Скиллы и шаблоны"
                badge={String(globalSkills.length + templates.length)}
              />
              <NavItem
                active={section === "prompts"}
                onClick={() => setSection("prompts")}
                icon={<MessageSquareText className="size-3.5" />}
                label="Промпты"
                badge={String(prompts.length)}
              />
              <NavItem
                active={section === "rules"}
                onClick={() => setSection("rules")}
                icon={<ScrollText className="size-3.5" />}
                label="Глобальные правила"
                badge={globalRules.trim() ? "on" : "off"}
              />
            </NavGroup>
            <NavGroup label="Интерфейс">
              <NavItem
                active={section === "appearance"}
                onClick={() => setSection("appearance")}
                icon={<Type className="size-3.5" />}
                label="Внешний вид"
                badge={`${Math.round(uiScale * 100)}%`}
              />
            </NavGroup>
            <NavGroup label="Безопасность и среда">
              <NavItem
                active={section === "masking"}
                onClick={() => setSection("masking")}
                icon={<ShieldCheck className="size-3.5" />}
                label="Маскирование PII"
                badge="on"
              />
              <NavItem
                active={section === "runtime"}
                onClick={() => setSection("runtime")}
                icon={<Terminal className="size-3.5" />}
                label="Рантайм и пути"
                badge={pi?.mode === "rpc" ? "ready" : "blocked"}
              />
            </NavGroup>
          </aside>

          <div className="min-w-0 flex-1 overflow-y-auto">
            <div className="border-b border-border/60 px-7 py-5">
              <div className="flex items-center gap-2">
                <span className="flex size-8 items-center justify-center rounded-lg border border-border bg-muted/40 text-muted-foreground">
                  {meta.icon}
                </span>
                <h1 className="text-lg font-semibold tracking-[-0.02em] text-foreground">
                  {meta.title}
                </h1>
                <SectionStatus
                  section={section}
                  pi={pi?.mode}
                  enabled={enabledBuiltin}
                  total={builtinTools.length}
                  mcpCount={servers.length}
                  skillCount={globalSkills.length + templates.length}
                  promptCount={prompts.length}
                  rulesTokens={rulesTokens}
                  uiScale={uiScale}
                />
              </div>
              <p className="mt-1.5 max-w-[40rem] text-[0.8125rem] leading-relaxed text-muted-foreground">
                {meta.description}
              </p>
            </div>

            <div className="mx-auto w-full max-w-[48.75rem] px-7 py-6">
              {section === "connections" ? <ModelConnectionsEditor /> : null}
              {section === "behavior" ? (
                <BehaviorSection
                  connections={modelConnections}
                  defaultConnectionId={defaultConnectionId}
                  defaultModelId={defaultModelId}
                  btwModelId={btwModelId}
                  onModel={(connectionId, modelId) => void setDefaultModel(connectionId, modelId)}
                  onBtwModel={(id) => void setBtwModel(id)}
                  head={head}
                  tail={tail}
                  onHead={setHead}
                  onTail={setTail}
                  onCancel={() => {
                    setHead(truncateHeadLines);
                    setTail(truncateTailLines);
                  }}
                  onSave={() => void saveLimits()}
                />
              ) : null}
              {section === "builtin" ? (
                <Card
                  title="Built-in инструменты"
                  description="Отключённый инструмент не передаётся в pi и не выполняет локальную работу."
                  action={
                    <Badge variant="outline" size="xs">
                      {enabledBuiltin}/{builtinTools.length}
                    </Badge>
                  }
                >
                  <div className="divide-y divide-border/60">
                    {builtinTools.map((tool) => (
                      <SettingRow
                        key={tool.id}
                        label={
                          <span className="inline-flex items-center gap-1.5">
                            {tool.name}
                            {tool.badge ? (
                              <Badge variant="warning" size="xs">
                                {tool.badge}
                              </Badge>
                            ) : null}
                          </span>
                        }
                        description={tool.description}
                        control={
                          <Switch
                            checked={tool.enabled}
                            onCheckedChange={(enabled) => void toggleBuiltinTool(tool.id, enabled)}
                            aria-label={`Инструмент ${tool.name}`}
                          />
                        }
                      />
                    ))}
                  </div>
                </Card>
              ) : null}
              {section === "mcp" ? <McpServersManager /> : null}
              {section === "skills" ? (
                <SkillsSection globalSkills={globalSkills} templates={templates} />
              ) : null}
              {section === "prompts" ? <PromptsSection /> : null}
              {section === "rules" ? <RulesSection /> : null}
              {section === "masking" ? <MaskingSection /> : null}
              {section === "appearance" ? (
                <AppearanceSection uiScale={uiScale} onChange={(scale) => void setUiScale(scale)} />
              ) : null}
              {section === "runtime" ? (
                <RuntimeSection
                  pi={pi}
                  dbPath={dbPath}
                  audit={audit}
                  checking={checkingPi}
                  onCheck={() => void onCheckPi()}
                  warmSpare={warmSpare}
                  onWarmSpare={(enabled) => void setWarmSpare(enabled)}
                />
              ) : null}
            </div>
          </div>
        </div>
      </SheetContent>
    </Sheet>
  );
}

function NavGroup({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="mb-4">
      <div className="mb-1.5 px-2 text-xs font-medium uppercase tracking-[0.12em] text-muted-foreground/50">
        {label}
      </div>
      <div className="space-y-0.5">{children}</div>
    </div>
  );
}

function NavItem({
  active,
  onClick,
  icon,
  label,
  badge,
}: {
  active: boolean;
  onClick: () => void;
  icon: ReactNode;
  label: string;
  badge?: string;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={cn(
        "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm transition-colors",
        active
          ? "bg-background text-foreground shadow-sm ring-1 ring-border/70"
          : "text-muted-foreground hover:bg-accent/40 hover:text-foreground",
      )}
    >
      <span className={cn("shrink-0", active ? "text-primary/80" : "text-muted-foreground/60")}>
        {icon}
      </span>
      <span className="min-w-0 flex-1 truncate">{label}</span>
      {badge ? (
        <span className="shrink-0 rounded border border-border/60 bg-muted/40 px-1 font-mono text-xs text-muted-foreground/70">
          {badge}
        </span>
      ) : null}
    </button>
  );
}

function SectionStatus({
  section,
  pi,
  enabled,
  total,
  mcpCount,
  skillCount,
  promptCount,
  rulesTokens,
  uiScale,
}: {
  section: SettingsSection;
  pi?: string;
  enabled: number;
  total: number;
  mcpCount: number;
  skillCount: number;
  promptCount: number;
  rulesTokens: number;
  uiScale: number;
}) {
  if (section === "connections") {
    return <Badge variant="outline" size="xs">SQLite</Badge>;
  }
  if (section === "runtime") {
    return (
      <Badge variant={pi === "rpc" ? "success" : "warning"} size="xs">
        {pi === "rpc" ? "готов" : "заблокирован"}
      </Badge>
    );
  }
  if (section === "builtin") {
    return <Badge variant="outline" size="xs">{enabled}/{total} включено</Badge>;
  }
  if (section === "mcp") {
    return <Badge variant={mcpCount > 0 ? "info" : "muted"} size="xs">{mcpCount}</Badge>;
  }
  if (section === "skills") {
    return <Badge variant="outline" size="xs">{skillCount}</Badge>;
  }
  if (section === "prompts") {
    return <Badge variant="outline" size="xs">{promptCount}</Badge>;
  }
  if (section === "rules") {
    return (
      <Badge variant={rulesTokens > 0 ? "success" : "muted"} size="xs">
        {rulesTokens} tok
      </Badge>
    );
  }
  if (section === "masking") {
    return <Badge variant="success" size="xs">включено</Badge>;
  }
  if (section === "appearance") {
    return <Badge variant="outline" size="xs">{Math.round(uiScale * 100)}%</Badge>;
  }
  if (section === "behavior") {
    return <Badge variant="outline" size="xs">runtime</Badge>;
  }
  return null;
}

function Card({
  title,
  description,
  action,
  children,
}: {
  title: string;
  description?: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="mb-4 rounded-xl border border-border/70 bg-card/40">
      <div className="flex items-start gap-2 border-b border-border/60 px-4 py-3">
        <div className="min-w-0 flex-1">
          <h2 className="text-sm font-medium text-foreground">{title}</h2>
          {description ? (
            <p className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">{description}</p>
          ) : null}
        </div>
        {action}
      </div>
      <div className="p-4">{children}</div>
    </section>
  );
}

function SettingRow({
  label,
  description,
  control,
}: {
  label: ReactNode;
  description?: string;
  control: ReactNode;
}) {
  return (
    <div className="flex items-center gap-4 py-2.5">
      <div className="min-w-0 flex-1">
        <div className="text-sm font-medium text-foreground/90">{label}</div>
        {description ? (
          <div className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">{description}</div>
        ) : null}
      </div>
      <div className="shrink-0">{control}</div>
    </div>
  );
}

const UI_SCALE_PRESETS = [0.9, 1, 1.1, 1.2, 1.3] as const;

function AppearanceSection({
  uiScale,
  onChange,
}: {
  uiScale: number;
  onChange: (scale: number) => void;
}) {
  const percent = Math.round(uiScale * 100);
  const adjust = (delta: number) => {
    const next = stepUiScale(uiScale, delta);
    if (next !== uiScale) onChange(next);
  };
  const showActivityThinking = useApp((state) => state.showActivityThinking);
  const setShowActivityThinking = useApp((state) => state.setShowActivityThinking);

  return (
    <Card
      title="Масштаб интерфейса"
      description="Размер текста, отступов и элементов управления. Применяется сразу и сохраняется в SQLite."
      action={<Badge variant="outline" size="xs">{percent}%</Badge>}
    >
      <div className="divide-y divide-border/60">
        <SettingRow
          label="Показывать размышления в ходе работы"
          description="Только отображение: блок размышлений внутри «Хода работы». Уровень --thinking модели не меняется."
          control={
            <Switch
              checked={showActivityThinking}
              onCheckedChange={(checked) => setShowActivityThinking(checked)}
              aria-label="Показывать размышления в ходе работы"
            />
          }
        />
        <SettingRow
          label="Пресеты"
          description="Быстрый выбор типового масштаба."
          control={
            <div className="flex items-center gap-1.5">
              {UI_SCALE_PRESETS.map((preset) => (
                <Button
                  key={preset}
                  variant={preset === uiScale ? "default" : "outline"}
                  size="sm"
                  aria-pressed={preset === uiScale}
                  onClick={() => onChange(preset)}
                >
                  {Math.round(preset * 100)}%
                </Button>
              ))}
            </div>
          }
        />
        <SettingRow
          label="Точная настройка"
          description="Шаг 5%, диапазон 85–135%. Ctrl + = / Ctrl + −, сброс — Ctrl + 0."
          control={
            <div className="flex items-center gap-1.5">
              <Button
                variant="outline"
                size="icon-sm"
                onClick={() => adjust(-UI_SCALE_STEP)}
                disabled={uiScale <= UI_SCALE_MIN}
                aria-label="Уменьшить масштаб"
              >
                −
              </Button>
              <span className="w-12 text-center font-mono text-xs tabular-nums text-foreground">
                {percent}%
              </span>
              <Button
                variant="outline"
                size="icon-sm"
                onClick={() => adjust(UI_SCALE_STEP)}
                disabled={uiScale >= UI_SCALE_MAX}
                aria-label="Увеличить масштаб"
              >
                +
              </Button>
              <Button variant="ghost" size="sm" onClick={() => onChange(1)}>
                Сбросить 100%
              </Button>
            </div>
          }
        />
      </div>
    </Card>
  );
}

function BehaviorSection({
  connections,
  defaultConnectionId,
  defaultModelId,
  btwModelId,
  onModel,
  onBtwModel,
  head,
  tail,
  onHead,
  onTail,
  onCancel,
  onSave,
}: {
  connections: ReturnType<typeof useApp.getState>["modelConnections"];
  defaultConnectionId: string;
  defaultModelId: string;
  btwModelId: string;
  onModel: (connectionId: string, modelId: string) => void;
  onBtwModel: (id: string) => void;
  head: number;
  tail: number;
  onHead: (value: number) => void;
  onTail: (value: number) => void;
  onCancel: () => void;
  onSave: () => void;
}) {
  return (
    <>
      <Card
        title="Модели по умолчанию"
        description="Используются для новых чатов и побочных вопросов."
      >
        <div className="divide-y divide-border/60">
          <SettingRow
            label="Модель по умолчанию"
            description="Новые сессии и выбор без сохранённой модели."
            control={
              <select
                value={`${defaultConnectionId}::${defaultModelId}`}
                onChange={(event) => {
                  const [connectionId, modelId] = event.target.value.split("::");
                  onModel(connectionId, modelId ?? "");
                }}
                className="h-9 min-w-[16.25rem] rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
              >
                {connections.flatMap((connection) =>
                  connection.models.map((model) => (
                    <option
                      key={`${connection.id}::${model}`}
                      value={`${connection.id}::${model}`}
                      className="bg-popover"
                    >
                      {connection.name} · {model}
                    </option>
                  )),
                )}
              </select>
            }
          />
          <SettingRow
            label="Модель для /btw"
            description="Побочные вопросы не меняют основную историю."
            control={
              <select
                value={btwModelId}
                onChange={(event) => onBtwModel(event.target.value)}
                className="h-9 min-w-[13.125rem] rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
              >
                <option value="" className="bg-popover">Как в сессии</option>
                {connections.map((connection) => (
                  <option key={connection.id} value={connection.id} className="bg-popover">
                    {connection.name}
                  </option>
                ))}
              </select>
            }
          />
        </div>
      </Card>

      <Card
        title="Обрезка вывода инструментов"
        description="Рантайм сохраняет начало и конец длинного stdout/stderr."
      >
        <div className="divide-y divide-border/60">
          <SettingRow
            label="Строк head"
            description="Сколько первых строк оставлять."
            control={
              <Input
                type="number"
                min={1}
                max={500}
                value={head}
                onChange={(event) => onHead(Number(event.target.value) || 1)}
                className="h-9 w-[5.75rem] text-right font-mono text-[0.8125rem]"
              />
            }
          />
          <SettingRow
            label="Строк tail"
            description="Сколько последних строк оставлять."
            control={
              <Input
                type="number"
                min={1}
                max={500}
                value={tail}
                onChange={(event) => onTail(Number(event.target.value) || 1)}
                className="h-9 w-[5.75rem] text-right font-mono text-[0.8125rem]"
              />
            }
          />
        </div>
        <div className="mt-3 flex items-center justify-end gap-1.5 border-t border-border/60 pt-3">
          <Button variant="ghost" size="sm" onClick={onCancel}>
            Отмена
          </Button>
          <Button size="sm" onClick={onSave}>
            Сохранить изменения
          </Button>
        </div>
      </Card>
    </>
  );
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function SkillsSection({
  globalSkills,
  templates,
}: {
  globalSkills: ReturnType<typeof useApp.getState>["skills"];
  templates: ReturnType<typeof useApp.getState>["templates"];
}) {
  const refreshSkills = useApp((state) => state.refreshSkills);
  const toggleGlobalSkill = useApp((state) => state.toggleGlobalSkill);
  // The sidebar no longer carries a templates entry; the picker stays one click
  // away from the settings that describe the templates.
  const openPanel = useApp((state) => state.openPanel);
  const [editorOpen, setEditorOpen] = useState(false);
  const [editing, setEditing] = useState<Skill | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [duplicateOf, setDuplicateOf] = useState<string | null>(null);
  const [duplicateSlug, setDuplicateSlug] = useState("");
  const [duplicateBusy, setDuplicateBusy] = useState(false);

  const startCreate = () => {
    setEditing(null);
    setEditorOpen(true);
    setError(null);
  };

  const startEdit = (skill: Skill) => {
    setEditing(skill);
    setEditorOpen(true);
    setError(null);
  };

  const startDuplicate = (skill: Skill) => {
    setError(null);
    setDuplicateOf(skill.id);
    setDuplicateSlug(
      nextDuplicateSlug(
        skill.slug,
        globalSkills.map((item) => item.slug),
      ),
    );
  };

  const duplicate = async (skill: Skill) => {
    const nextSlug = duplicateSlug.trim();
    if (!isValidSlug(nextSlug)) {
      setError(
        "Слаг копии: 1–64 символа, строчные латинские буквы, цифры и дефис; первый символ — буква или цифра.",
      );
      return;
    }
    setDuplicateBusy(true);
    setError(null);
    try {
      await api.duplicateSkill(skill.id, nextSlug);
      setDuplicateOf(null);
      await refreshSkills();
    } catch (duplicateError) {
      setError(messageOf(duplicateError));
    } finally {
      setDuplicateBusy(false);
    }
  };

  const remove = async (skill: Skill) => {
    setError(null);
    try {
      await api.deleteSkill(skill.id);
      if (editing?.id === skill.id) setEditing(null);
      if (duplicateOf === skill.id) setDuplicateOf(null);
      await refreshSkills();
    } catch (deleteError) {
      setError(messageOf(deleteError));
    }
  };

  const importSkill = async () => {
    setError(null);
    try {
      const selection = await openDialog({
        multiple: false,
        filters: [{ name: "SKILL.md", extensions: ["md"] }],
      });
      if (typeof selection !== "string") return;
      await api.importSkillFile({ scope: "global" }, selection);
      await refreshSkills();
    } catch (importError) {
      setError(messageOf(importError));
    }
  };

  return (
    <>
      <Card
        title="Глобальные скиллы"
        description="Файлы из <config_dir>/skills. Включённые скиллы доступны в чатах без проекта."
        action={
          <div className="flex flex-wrap items-center justify-end gap-1.5">
            <Button variant="outline" size="sm" onClick={() => void importSkill()}>
              Импортировать SKILL.md
            </Button>
            <Button size="sm" onClick={startCreate}>
              Новый скилл
            </Button>
          </div>
        }
      >
        <SkillEditor
          open={editorOpen}
          initial={editing}
          scope="global"
          onClose={() => {
            setEditorOpen(false);
            setEditing(null);
          }}
          onSaved={async () => {
            setEditing(null);
            await refreshSkills();
          }}
        />
        {error ? (
          <p className="mb-2 rounded-md border border-destructive/30 bg-destructive/10 px-2 py-1.5 text-xs leading-relaxed text-destructive">
            {error}
          </p>
        ) : null}
        <div className="divide-y divide-border/60">
          {globalSkills.map((skill) => (
            <div key={skill.id} className="py-2.5">
              <div className="flex items-start gap-2">
                <Sparkles className="mt-0.5 size-3.5 shrink-0 text-muted-foreground/50" />
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="truncate text-sm font-medium text-foreground/90">
                      {skill.name}
                    </span>
                    <Badge variant="outline" size="xs">{skill.slug}</Badge>
                    <Badge variant={skill.enabled ? "success" : "muted"} size="xs">
                      {skill.enabled ? "по умолчанию" : "выключен"}
                    </Badge>
                  </div>
                  <p className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">
                    {skill.description || "Без описания"}
                  </p>
                  {skill.path ? (
                    <p className="mt-0.5 truncate font-mono text-xs text-muted-foreground/50">
                      {skill.path}
                    </p>
                  ) : null}
                </div>
                <Switch
                  checked={skill.enabled}
                  onCheckedChange={(enabled) => void toggleGlobalSkill(skill.id, enabled)}
                  aria-label={`Включить ${skill.name} по умолчанию`}
                />
              </div>
              <div className="mt-1.5 flex flex-wrap justify-end gap-1.5">
                <Button variant="ghost" size="sm" onClick={() => startEdit(skill)}>
                  Редактировать
                </Button>
                <Button variant="ghost" size="sm" onClick={() => startDuplicate(skill)}>
                  Дублировать
                </Button>
                <InlineConfirmButton
                  onConfirm={() => void remove(skill)}
                  className="inline-flex h-8 items-center rounded px-2.5 text-sm text-destructive hover:bg-destructive/10 hover:text-destructive"
                >
                  Удалить
                </InlineConfirmButton>
              </div>
              {duplicateOf === skill.id ? (
                <div className="mt-2 flex flex-wrap items-center gap-1.5 rounded-md border border-border/60 bg-background/40 p-2">
                  <Input
                    value={duplicateSlug}
                    onChange={(event) => setDuplicateSlug(event.target.value)}
                    placeholder="Слаг копии"
                    aria-label="Слаг копии"
                    className="h-8 max-w-[15rem] font-mono text-[0.8125rem]"
                  />
                  <Button
                    size="sm"
                    onClick={() => void duplicate(skill)}
                    disabled={duplicateBusy}
                  >
                    {duplicateBusy ? "Создаю…" : "Создать копию"}
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => setDuplicateOf(null)}
                    disabled={duplicateBusy}
                  >
                    Отмена
                  </Button>
                </div>
              ) : null}
            </div>
          ))}
          {globalSkills.length === 0 ? (
            <div className="py-6 text-center text-[0.8125rem] text-muted-foreground/60">
              Глобальных скиллов нет. Создайте SKILL.md или импортируйте файл.
            </div>
          ) : null}
        </div>
      </Card>

      <Card
        title="Шаблоны задач"
        description="Сохранённые prompt templates."
        action={
          <div className="flex items-center gap-1.5">
            <Badge variant="outline" size="xs">
              {templates.length}
            </Badge>
            <Button
              variant="outline"
              size="sm"
              className="h-7 px-2 text-xs"
              onClick={() => openPanel("templates")}
            >
              Открыть
            </Button>
          </div>
        }
      >
        <div className="divide-y divide-border/60">
          {templates.map((template) => (
            <div key={template.id} className="py-2.5">
              <div className="flex items-center gap-1.5">
                <span className="truncate text-sm font-medium text-foreground/90">
                  {template.title}
                </span>
                <Badge variant="outline" size="xs">{template.category}</Badge>
              </div>
              <p className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">
                {template.description}
              </p>
            </div>
          ))}
          {templates.length === 0 ? (
            <div className="py-6 text-center text-[0.8125rem] text-muted-foreground/60">
              Шаблонов нет.
            </div>
          ) : null}
        </div>
      </Card>
    </>
  );
}

type PromptFormState = {
  id: string | null;
  name: string;
  description: string;
  argumentHint: string;
  body: string;
};

const EMPTY_PROMPT_FORM: PromptFormState = {
  id: null,
  name: "",
  description: "",
  argumentHint: "",
  body: "",
};

function PromptsSection() {
  const prompts = useApp((state) => state.prompts);
  const createPrompt = useApp((state) => state.createPrompt);
  const updatePrompt = useApp((state) => state.updatePrompt);
  const deletePrompt = useApp((state) => state.deletePrompt);
  const [form, setForm] = useState<PromptFormState | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const startCreate = () => {
    setForm({ ...EMPTY_PROMPT_FORM });
    setError(null);
  };

  const startEdit = (prompt: PromptRecord) => {
    setForm({
      id: prompt.id,
      name: prompt.name,
      description: prompt.description,
      argumentHint: prompt.argumentHint ?? "",
      body: prompt.body,
    });
    setError(null);
  };

  const submit = async () => {
    if (!form) return;
    setBusy(true);
    setError(null);
    try {
      const argumentHint = form.argumentHint.trim();
      if (form.id) {
        await updatePrompt({
          promptId: form.id,
          description: form.description.trim(),
          argumentHint: argumentHint || null,
          body: form.body,
        });
      } else {
        const slug = form.name.trim();
        if (!isValidSlug(slug)) {
          setError(
            "Имя промпта: 1–64 символа, строчные латинские буквы, цифры и дефис; первый символ — буква или цифра.",
          );
          return;
        }
        await createPrompt({
          scope: "global",
          slug,
          description: form.description.trim(),
          argumentHint: argumentHint || null,
          body: form.body,
        });
      }
      setForm(null);
    } catch (submitError) {
      setError(messageOf(submitError));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (prompt: PromptRecord) => {
    setError(null);
    try {
      await deletePrompt(prompt.id);
      if (form?.id === prompt.id) setForm(null);
    } catch (deleteError) {
      setError(messageOf(deleteError));
    }
  };

  return (
    <Card
      title="Глобальные промпты"
      description="Слэш-промпты из <config_dir>/prompts; доступны как /имя в любом чате."
      action={
        <Button size="sm" onClick={startCreate}>
          Новый промпт
        </Button>
      }
    >
      {form ? (
        <div className="mb-3 rounded-xl border border-primary/25 bg-primary/5 p-3">
          <div className="mb-2 flex items-center justify-between gap-2">
            <span className="text-sm font-medium text-foreground">
              {form.id ? "Редактировать промпт" : "Новый глобальный промпт"}
            </span>
            <Button variant="ghost" size="sm" onClick={() => setForm(null)} disabled={busy}>
              Отмена
            </Button>
          </div>
          <div className="space-y-2">
            <div className="grid gap-2 sm:grid-cols-2">
              <div>
                <div className="mb-1 text-sm text-muted-foreground">Имя (slug)</div>
                <Input
                  value={form.name}
                  readOnly={form.id !== null}
                  disabled={form.id !== null}
                  onChange={(event) => setForm({ ...form, name: event.target.value })}
                  placeholder="deploy"
                  className="font-mono"
                />
              </div>
              <div>
                <div className="mb-1 text-sm text-muted-foreground">Описание</div>
                <Input
                  value={form.description}
                  onChange={(event) => setForm({ ...form, description: event.target.value })}
                  placeholder="Когда использовать"
                />
              </div>
            </div>
            <div>
              <div className="mb-1 text-sm text-muted-foreground">Подсказка аргумента</div>
              <Input
                value={form.argumentHint}
                onChange={(event) => setForm({ ...form, argumentHint: event.target.value })}
                placeholder="<окружение>"
                className="font-mono"
              />
            </div>
            <div>
              <div className="mb-1 flex items-center justify-between gap-2 text-muted-foreground">
                <span className="text-sm">Текст промпта (Markdown)</span>
                <span className="font-mono text-xs">{Math.ceil(form.body.length / 4)} токенов</span>
              </div>
              <Textarea
                value={form.body}
                onChange={(event) => setForm({ ...form, body: event.target.value })}
                rows={6}
                className="font-mono text-[0.8125rem]"
              />
            </div>
            {error ? (
              <p className="rounded-md border border-destructive/30 bg-destructive/10 px-2 py-1.5 text-xs leading-relaxed text-destructive">
                {error}
              </p>
            ) : null}
          </div>
          <div className="mt-3 flex justify-end gap-1.5 border-t border-border/50 pt-2">
            <Button variant="ghost" size="sm" onClick={() => setForm(null)} disabled={busy}>
              Отмена
            </Button>
            <Button size="sm" onClick={() => void submit()} disabled={busy}>
              {busy ? "Сохраняю…" : form.id ? "Сохранить" : "Создать"}
            </Button>
          </div>
        </div>
      ) : null}

      {error && !form ? (
        <p className="mb-2 rounded-md border border-destructive/30 bg-destructive/10 px-2 py-1.5 text-xs leading-relaxed text-destructive">
          {error}
        </p>
      ) : null}

      <div className="divide-y divide-border/60">
        {prompts.map((prompt) => (
          <div key={prompt.id} className="py-2.5">
            <div className="flex items-start gap-2">
              <MessageSquareText className="mt-0.5 size-3.5 shrink-0 text-muted-foreground/50" />
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="truncate text-sm font-medium text-foreground/90">
                    /{prompt.name}
                  </span>
                  {prompt.argumentHint ? (
                    <Badge variant="outline" size="xs">{prompt.argumentHint}</Badge>
                  ) : null}
                </div>
                <p className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">
                  {prompt.description || "Без описания"}
                </p>
                {prompt.body ? (
                  <p className="mt-1 line-clamp-2 whitespace-pre-wrap text-[0.8125rem] text-muted-foreground/60">
                    {prompt.body}
                  </p>
                ) : null}
              </div>
            </div>
            <div className="mt-1.5 flex flex-wrap justify-end gap-1.5">
              <Button variant="ghost" size="sm" onClick={() => startEdit(prompt)}>
                Редактировать
              </Button>
              <InlineConfirmButton
                onConfirm={() => void remove(prompt)}
                className="inline-flex h-8 items-center rounded px-2.5 text-sm text-destructive hover:bg-destructive/10 hover:text-destructive"
              >
                Удалить
              </InlineConfirmButton>
            </div>
          </div>
        ))}
        {prompts.length === 0 ? (
          <div className="py-6 text-center text-[0.8125rem] text-muted-foreground/60">
            Глобальных промптов нет.
          </div>
        ) : null}
      </div>
    </Card>
  );
}

function RulesSection() {
  const globalRules = useApp((state) => state.globalRules);
  const setGlobalRules = useApp((state) => state.setGlobalRules);
  const [draft, setDraft] = useState(globalRules);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setDraft(globalRules);
  }, [globalRules]);

  const tokens = Math.ceil(draft.length / 4);
  const dirty = draft !== globalRules;

  const save = async () => {
    setSaving(true);
    try {
      await setGlobalRules(draft);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Card
      title="Глобальные правила"
      description="Markdown из SQLite. Применяются к чатам без проекта и к проектам с включённым наследованием."
      action={
        <Badge variant={tokens > 0 ? "success" : "muted"} size="xs">
          {tokens} tok
        </Badge>
      }
    >
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
        <span className="text-[0.8125rem] text-muted-foreground">
          Правила харнесса для всех подходящих чатов.
        </span>
        <span className="shrink-0 font-mono text-xs text-muted-foreground/70">
          {tokens} токенов · {draft.length} символов
        </span>
      </div>
      <Textarea
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
        placeholder={"# Правила\n\n- Отвечай по-русски.\n- Сначала читай существующий код."}
        rows={14}
        className="font-mono text-[0.8125rem]"
        aria-label="Глобальные правила"
      />
      <div className="mt-3 flex justify-end gap-1.5 border-t border-border/60 pt-3">
        <Button
          variant="ghost"
          size="sm"
          onClick={() => setDraft(globalRules)}
          disabled={!dirty || saving}
        >
          Отменить
        </Button>
        <Button size="sm" onClick={() => void save()} disabled={!dirty || saving}>
          {saving ? "Сохраняю…" : "Сохранить правила"}
        </Button>
      </div>
    </Card>
  );
}

function MaskingSection() {
  const [policy, setPolicy] = useState<MaskingPolicy | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let alive = true;
    void api
      .getMaskingPolicy(null)
      .then((loaded) => {
        if (alive) setPolicy(loaded);
      })
      .catch((error: unknown) => {
        toast.error("Не удалось загрузить маскирование", {
          description: error instanceof Error ? error.message : String(error),
        });
      });
    return () => {
      alive = false;
    };
  }, []);

  const update = async (patch: Partial<MaskingPolicy>) => {
    if (!policy || saving) return;
    const next = { ...policy, ...patch };
    const previous = policy;
    setPolicy(next);
    setSaving(true);
    try {
      const saved = await api.setMaskingPolicy(null, next);
      setPolicy(saved);
    } catch (error) {
      setPolicy(previous);
      toast.error("Не удалось сохранить маскирование", {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setSaving(false);
    }
  };

  const rows: Array<[keyof MaskingPolicy, string, string]> = [
    ["secrets", "Токены, пароли, строки подключения", "password, token, api_key, Bearer, postgres://…"],
    ["email", "Email-адреса", "адреса в свободном тексте и результатах инструментов"],
    ["phone", "Телефоны", "номера в формате +7/8 с разделителями"],
    ["personalId", "Длинные идентификаторы", "номера из 11+ цифр; по умолчанию выключено, чтобы не портить тимстампы и ID"],
  ];

  return (
    <Card
      title="Политика маскирования"
      description="Категории по умолчанию для чатов вне проектов. Проект может переопределить их в своих настройках; применённая политика действует на ввод, стрим, результаты инструментов и записи в базе."
      action={
        <Badge variant={policy?.secrets ? "success" : "outline"} size="xs">
          {policy === null ? "…" : policy.secrets ? "секреты скрыты" : "секреты открыты"}
        </Badge>
      }
    >
      <div className="divide-y divide-border/60">
        {rows.map(([key, label, detail]) => (
          <SettingRow
            key={key}
            label={label}
            description={detail}
            control={
              <Switch
                checked={policy?.[key] ?? false}
                disabled={policy === null || saving}
                onCheckedChange={(checked) => void update({ [key]: checked } as Partial<MaskingPolicy>)}
                aria-label={label}
              />
            }
          />
        ))}
      </div>
    </Card>
  );
}

function RuntimeSection({
  pi,
  dbPath,
  audit,
  checking,
  onCheck,
  warmSpare,
  onWarmSpare,
}: {
  pi: ReturnType<typeof useApp.getState>["pi"];
  dbPath: string;
  audit: AuditEvent[];
  checking: boolean;
  onCheck: () => void;
  warmSpare: boolean;
  onWarmSpare: (enabled: boolean) => void;
}) {
  return (
    <>
      <Card
        title="pi runtime"
        description="Диагностика бинарника и режима запуска."
        action={
          <Button variant="ghost" size="sm" onClick={onCheck} disabled={checking}>
            <RefreshCw className={cn("size-3.5", checking && "animate-spin")} />
            Проверить
          </Button>
        }
      >
        <div className="divide-y divide-border/60">
          <SettingRow
            label="Статус"
            description={pi?.detail}
            control={
              <Badge variant={pi?.mode === "rpc" ? "success" : "warning"} size="xs">
                {pi?.mode === "rpc" ? "rpc" : "blocked"}
              </Badge>
            }
          />
          <SettingRow
            label="Бинарник"
            description="Путь из PI_BIN или PATH."
            control={
              <span className="max-w-[20rem] truncate font-mono text-[0.8125rem] text-muted-foreground">
                {pi?.binaryPath ?? "не найден"}
              </span>
            }
          />
          <SettingRow
            label="Версия"
            description="Версия pi-coding-agent."
            control={<span className="font-mono text-[0.8125rem] text-muted-foreground">{pi?.version ?? "—"}</span>}
          />
        </div>
      </Card>

      <Card title="Пути" description="Локальные файлы приложения.">
        <div className="space-y-2 font-mono text-[0.8125rem] text-muted-foreground">
          <PathRow label="SQLite" value={dbPath} />
        </div>
      </Card>

      <Card
        title="Прогрев процесса"
        description="Дополнительный процесс под активный проект."
        action={<Badge variant={warmSpare ? "success" : "outline"} size="xs">{warmSpare ? "on" : "off"}</Badge>}
      >
        <div className="divide-y divide-border/60">
          <SettingRow
            label="Держать прогретый процесс pi (warm spare)"
            description="Один дополнительный процесс под активный проект. Выключено по умолчанию; сбрасывается при смене модели, thinking, режима, MCP или правил."
            control={
              <Switch
                checked={warmSpare}
                onCheckedChange={(enabled) => onWarmSpare(enabled)}
                aria-label="Держать прогретый процесс pi (warm spare)"
              />
            }
          />
        </div>
      </Card>

      <Card
        title="Последние события аудита"
        description="Журнал действий харнесса."
        action={<Badge variant="outline" size="xs">SQLite</Badge>}
      >
        <div className="space-y-1">
          {audit.map((event) => (
            <div key={event.id} className="flex items-start gap-2 rounded-md border border-border/55 bg-background/25 px-2.5 py-1.5">
              <ClipboardList className="mt-0.5 size-3.5 shrink-0 text-muted-foreground/50" />
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2">
                  <span className="font-mono text-xs text-foreground/75">{event.kind}</span>
                  <span className="text-xs text-muted-foreground/45">
                    {new Date(event.createdAt).toLocaleString("ru-RU")}
                  </span>
                </div>
                <div className="truncate font-mono text-[0.8125rem] text-muted-foreground/50">
                  {event.payload || "—"}
                </div>
              </div>
            </div>
          ))}
          {audit.length === 0 ? (
            <div className="py-4 text-center text-[0.8125rem] text-muted-foreground/55">
              Записей пока нет.
            </div>
          ) : null}
        </div>
      </Card>
    </>
  );
}

function PathRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-start gap-2">
      <span className="w-16 shrink-0 text-muted-foreground/45">{label}</span>
      <span className="min-w-0 flex-1 break-all">{value || "—"}</span>
    </div>
  );
}
