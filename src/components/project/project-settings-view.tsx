import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  ArrowLeft,
  ChevronDown,
  ChevronRight,
  FileText,
  Folder,
  Pencil,
  Plus,
  Save,
  Search,
  Settings2,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { toast } from "sonner";
import { SkillEditor } from "@/components/panels/skill-editor";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { InlineConfirmButton } from "@/components/ui/inline-confirm";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { skillMatchesFilter } from "@/lib/chat-skills";
import type { ProjectSkillFilter } from "@/lib/chat-skills";
import { useApp } from "@/lib/store";
import { defaultMaskingPolicy, THINKING_LEVELS } from "@/lib/types";
import type {
  BreakdownItem,
  BudgetBar,
  MaskingPolicy,
  Skill,
  UpdateProjectInput,
} from "@/lib/types";
import { cn, formatNumber } from "@/lib/utils";

type DetailTab = "rules" | "skills" | "mcp";
type SkillFilter = ProjectSkillFilter;
type BuiltinOverrideMode = "inherit" | "on" | "off";

type ProfileDraft = {
  connectionId: string;
  modelId: string;
  thinking: string;
  execution: string;
  overrides: Record<string, boolean>;
};

const EXECUTION_MODES = ["readonly", "manual", "smart", "auto"] as const;
const EXECUTION_LABELS: Record<string, string> = {
  readonly: "Только чтение",
  manual: "Ручной",
  smart: "Умный",
  auto: "Авто",
};
const THINKING_LABELS: Record<string, string> = {
  off: "Выключено",
  minimal: "Минимальное",
  low: "Низкое",
  medium: "Среднее",
  high: "Высокое",
  xhigh: "Очень высокое",
};
const SKILL_FILTERS: Array<{ id: SkillFilter; label: string }> = [
  { id: "all", label: "Все" },
  { id: "active", label: "Активные" },
  { id: "global", label: "Global" },
  { id: "project", label: "Project" },
  { id: "repo", label: "Repo" },
];

const MASKING_ROWS: Array<{
  key: keyof MaskingPolicy;
  label: string;
  description: string;
}> = [
  {
    key: "secrets",
    label: "Секреты",
    description: "Пароли, токены, API-ключи и строки подключения",
  },
  {
    key: "email",
    label: "Email",
    description: "Адреса электронной почты",
  },
  {
    key: "phone",
    label: "Телефоны",
    description: "Номера в российском формате, с +7 или 8",
  },
  {
    key: "personalId",
    label: "Личные идентификаторы",
    description: "Длинные последовательности цифр: ИНН, СНИЛС, номера документов",
  },
];

export function ProjectSettingsView() {
  const projectId = useApp((state) => state.projectSettingsId);
  const projects = useApp((state) => state.projects);
  const projectContexts = useApp((state) => state.projectContexts);
  const maskingPolicies = useApp((state) => state.maskingPolicies);
  const refreshMaskingPolicy = useApp((state) => state.refreshMaskingPolicy);
  const setProjectMasking = useApp((state) => state.setProjectMasking);
  const skills = useApp((state) => state.skills);
  const servers = useApp((state) => state.servers);
  const modelConnections = useApp((state) => state.modelConnections);
  const builtinTools = useApp((state) => state.builtinTools);
  const closeProjectSettings = useApp((state) => state.closeProjectSettings);
  const updateProject = useApp((state) => state.updateProject);
  const saveProjectProfile = useApp((state) => state.saveProjectProfile);
  const deleteProject = useApp((state) => state.deleteProject);
  const addProjectFolder = useApp((state) => state.addProjectFolder);
  const removeProjectFolder = useApp((state) => state.removeProjectFolder);
  const toggleProjectSkill = useApp((state) => state.toggleProjectSkill);
  const forkProjectSkill = useApp((state) => state.forkProjectSkill);
  const importProjectSkill = useApp((state) => state.importProjectSkill);
  const deleteProjectSkill = useApp((state) => state.deleteProjectSkill);
  const refreshProjectContext = useApp((state) => state.refreshProjectContext);
  const refreshSlashCommands = useApp((state) => state.refreshSlashCommands);
  const setProjectRuleFileEnabled = useApp((state) => state.setProjectRuleFileEnabled);
  const setProjectInheritGlobalRules = useApp(
    (state) => state.setProjectInheritGlobalRules,
  );
  const newChat = useApp((state) => state.newChat);

  const project = projects.find((item) => item.id === projectId);
  const context = projectId ? projectContexts[projectId] : undefined;
  const masking = (projectId ? maskingPolicies[projectId] : undefined) ?? defaultMaskingPolicy;

  const [editingName, setEditingName] = useState(false);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [rules, setRules] = useState("");
  const [rulesBudget, setRulesBudget] = useState(20000);
  const [otherBudget, setOtherBudget] = useState(20000);
  const [rulesError, setRulesError] = useState<string | null>(null);
  const [details, setDetails] = useState<Record<DetailTab, boolean>>({
    rules: false,
    skills: false,
    mcp: false,
  });
  const [profile, setProfile] = useState<ProfileDraft>({
    connectionId: "",
    modelId: "",
    thinking: "",
    execution: "",
    overrides: {},
  });
  const [profileBusy, setProfileBusy] = useState(false);
  const [profileError, setProfileError] = useState<string | null>(null);
  const [skillSearch, setSkillSearch] = useState("");
  const [skillFilter, setSkillFilter] = useState<SkillFilter>("all");
  const [skillEditorOpen, setSkillEditorOpen] = useState(false);
  const [editingSkill, setEditingSkill] = useState<Skill | null>(null);
  const [skillsError, setSkillsError] = useState<string | null>(null);

  useEffect(() => {
    if (!project) return;
    setName(project.name);
    setDescription(project.description);
    setRules(project.rulesMarkdown);
    setRulesBudget(project.rulesTokenBudget);
    setOtherBudget(project.customizationsTokenBudget);
    setProfile({
      connectionId: project.defaultConnectionId ?? "",
      modelId: project.defaultModelId ?? "",
      thinking: project.defaultThinkingLevel ?? "",
      execution: project.defaultExecutionMode ?? "",
      overrides: { ...project.builtinOverrides },
    });
    setProfileBusy(false);
    setProfileError(null);
    setRulesError(null);
    setEditingName(false);
    setSkillEditorOpen(false);
    setEditingSkill(null);
    setSkillsError(null);
  }, [project?.id, project?.updatedAt]);

  useEffect(() => {
    if (projectId) void refreshMaskingPolicy(projectId);
  }, [projectId, refreshMaskingPolicy]);

  const projectSkills = useMemo(
    () =>
      skills.filter(
        (skill) => skill.scope === "global" || skill.projectId === projectId,
      ),
    [skills, projectId],
  );
  const enabledSkills = new Set(project?.enabledSkillIds ?? []);
  const activeSkillCount = projectSkills.filter((skill) => enabledSkills.has(skill.id)).length;
  const filteredSkills = useMemo(() => {
    const query = skillSearch.trim().toLowerCase();
    return projectSkills.filter((skill) => {
      if (!skillMatchesFilter(skill, skillFilter, enabledSkills)) return false;
      return (
        !query ||
        skill.name.toLowerCase().includes(query) ||
        skill.description.toLowerCase().includes(query)
      );
    });
  }, [projectSkills, skillSearch, skillFilter, project?.enabledSkillIds]);

  const ruleFiles = useMemo(() => {
    const disabled = project?.disabledRuleFiles ?? [];
    const files: Array<{
      path: string;
      label: string;
      tokens: number | null;
      demoted: boolean;
      disabled: boolean;
    }> = [];
    const seen = new Set<string>();
    for (const item of context?.rules.items ?? []) {
      if (item.source !== "rules-file" || !item.path) continue;
      files.push({
        path: item.path,
        label: item.label,
        tokens: item.tokens,
        demoted: item.demoted,
        disabled: isDisabledRuleFile(item.path, disabled),
      });
      seen.add(rulePathKey(item.path));
    }
    // Disabled rule files are filtered out of the breakdown by the backend;
    // keep their stored paths visible so the switch can bring them back.
    for (const path of disabled) {
      if (seen.has(rulePathKey(path))) continue;
      files.push({
        path,
        label: path.split(/[\\/]/).pop() ?? path,
        tokens: null,
        demoted: false,
        disabled: true,
      });
    }
    return files;
  }, [context, project?.disabledRuleFiles]);

  if (!project) {
    return (
      <div className="flex flex-1 flex-col items-center justify-center gap-3 text-center">
        <div className="text-sm text-muted-foreground">Проект не найден</div>
        <Button variant="outline" size="sm" onClick={closeProjectSettings}>
          Назад к чатам
        </Button>
      </div>
    );
  }

  const saveName = async () => {
    const trimmed = name.trim();
    if (!trimmed || trimmed === project.name) {
      setName(project.name);
      setEditingName(false);
      return;
    }
    await updateProject(project.id, { name: trimmed });
    setEditingName(false);
  };

  const saveRules = async () => {
    await updateProject(project.id, {
      rulesMarkdown: rules,
      rulesTokenBudget: rulesBudget,
      customizationsTokenBudget: otherBudget,
    });
    toast.success("Правила проекта сохранены");
  };

  const addFolder = async () => {
    const folder = await api.pickFolder();
    if (folder) await addProjectFolder(project.id, folder);
  };

  const saveProfile = async () => {
    if (profile.modelId && !profile.connectionId) {
      setProfileError("Сначала выберите подключение по умолчанию для модели проекта.");
      return;
    }
    setProfileBusy(true);
    setProfileError(null);
    const input: UpdateProjectInput = {
      defaultConnectionId: profile.connectionId || null,
      defaultModelId: profile.modelId || null,
      defaultThinkingLevel: profile.thinking || null,
      defaultExecutionMode: profile.execution || null,
      builtinOverrides: profile.overrides,
    };
    try {
      await saveProjectProfile(project.id, input);
    } catch (error) {
      setProfileError(messageOf(error));
    } finally {
      setProfileBusy(false);
    }
  };

  const setBuiltinOverride = (toolId: string, mode: BuiltinOverrideMode) => {
    setProfile((current) => {
      const overrides = { ...current.overrides };
      if (mode === "inherit") delete overrides[toolId];
      else overrides[toolId] = mode === "on";
      return { ...current, overrides };
    });
  };

  const toggleInheritGlobalRules = async (inherit: boolean) => {
    setRulesError(null);
    try {
      await setProjectInheritGlobalRules(project.id, inherit);
    } catch (error) {
      setRulesError(messageOf(error));
    }
  };

  const toggleRuleFile = async (path: string, enabled: boolean) => {
    setRulesError(null);
    try {
      await setProjectRuleFileEnabled(project.id, path, enabled);
    } catch (error) {
      setRulesError(messageOf(error));
    }
  };

  const setAllSkills = async (enabled: boolean) => {
    setSkillsError(null);
    const targets = filteredSkills.filter(
      (skill) => enabledSkills.has(skill.id) !== enabled,
    );
    for (const skill of targets) {
      const toggled = await toggleProjectSkill(project.id, skill.id, enabled);
      if (!toggled) {
        setSkillsError(
          enabled ? "Не удалось включить все скиллы" : "Не удалось выключить все скиллы",
        );
        return;
      }
    }
  };

  const startCreateSkill = () => {
    setEditingSkill(null);
    setSkillEditorOpen(true);
    setSkillsError(null);
  };

  const editSkill = (skill: Skill) => {
    if (skill.scope !== "project") return;
    setEditingSkill(skill);
    setSkillEditorOpen(true);
    setSkillsError(null);
  };

  const forkSkill = async (skill: Skill) => {
    setSkillsError(null);
    try {
      await forkProjectSkill(project.id, skill.id);
    } catch (error) {
      setSkillsError(messageOf(error));
    }
  };

  const importSkill = async () => {
    setSkillsError(null);
    try {
      const selection = await openDialog({
        multiple: false,
        filters: [{ name: "SKILL.md", extensions: ["md"] }],
      });
      if (typeof selection !== "string") return;
      await importProjectSkill(project.id, selection);
    } catch (error) {
      setSkillsError(messageOf(error));
    }
  };

  const removeSkill = async (skill: Skill) => {
    if (skill.scope !== "project") return;
    setSkillsError(null);
    try {
      await deleteProjectSkill(project.id, skill.id);
      if (editingSkill?.id === skill.id) {
        setEditingSkill(null);
        setSkillEditorOpen(false);
      }
    } catch (error) {
      setSkillsError(messageOf(error));
    }
  };

  const setProjectMcp = async (serverId: string, enabled: boolean) => {
    const mcpIds = enabled
      ? Array.from(new Set([...project.mcpIds, serverId]))
      : project.mcpIds.filter((id) => id !== serverId);
    await updateProject(project.id, { mcpIds });
  };

  const profileConnection = modelConnections.find(
    (connection) => connection.id === profile.connectionId,
  );
  const profileModels = profileConnection?.models ?? [];

  return (
    <div className="flex flex-1 flex-col overflow-hidden">
      <div className="flex items-center gap-2 border-b border-border/60 px-5 py-2">
        <Button variant="ghost" size="sm" onClick={closeProjectSettings}>
          <ArrowLeft className="size-3.5" />
          К чатам
        </Button>
        <span className="text-[0.8125rem] text-muted-foreground/50">Настройки проекта</span>
      </div>

      <div className="flex flex-1 overflow-hidden">
        <nav className="hidden w-[14rem] shrink-0 overflow-y-auto border-r border-border/60 px-3 py-5 xl:block">
          <div className="mb-4 flex items-center gap-2 px-2 text-xs uppercase tracking-[0.12em] text-muted-foreground/50">
            <Settings2 className="size-3.5" />
            Проект
          </div>
          <SettingsNavItem label="Общие" section="project-general" />
          <SettingsNavItem label="Профиль" section="project-profile" />
          <SettingsNavItem label="Папки" section="project-folders" />
          <SettingsNavItem label="Кастомизации" section="project-customizations" />
          <SettingsNavItem label="Маскирование" section="project-masking" />
          <SettingsNavItem label="Правила" section="project-rules" />
          <SettingsNavItem label="Скиллы" section="project-skills" />
          <SettingsNavItem label="MCP-коннекторы" section="project-mcp" />
        </nav>

        <div className="min-w-0 flex-1 overflow-y-auto">
          <div className="mx-auto w-full max-w-[53.75rem] px-7 py-6">
            <section id="project-general" className="scroll-mt-6">
              <div className="flex items-start justify-between gap-4">
                <div className="min-w-0 flex-1">
                  <div className="group flex items-center gap-2">
                    {editingName ? (
                      <Input
                        autoFocus
                        value={name}
                        onChange={(event) => setName(event.target.value)}
                        onBlur={() => void saveName()}
                        onKeyDown={(event) => {
                          if (event.key === "Enter") void saveName();
                          if (event.key === "Escape") {
                            setName(project.name);
                            setEditingName(false);
                          }
                        }}
                        className="h-9 max-w-[26.25rem] text-[1.375rem] font-semibold tracking-[-0.03em]"
                      />
                    ) : (
                      <h1 className="truncate text-2xl font-semibold tracking-[-0.03em]">
                        {project.name}
                      </h1>
                    )}
                    <button
                      type="button"
                      onClick={() => setEditingName(true)}
                      className="flex size-7 shrink-0 items-center justify-center rounded text-muted-foreground/50 transition-colors hover:bg-accent hover:text-foreground"
                      aria-label="Переименовать проект"
                    >
                      <Pencil className="size-3.5" />
                    </button>
                  </div>
                  <input
                    value={description}
                    onChange={(event) => setDescription(event.target.value)}
                    onBlur={() => {
                      if (description !== project.description) {
                        void updateProject(project.id, { description });
                      }
                    }}
                    placeholder="Описание проекта"
                    className="mt-1 w-full max-w-[35rem] bg-transparent text-sm text-muted-foreground outline-none placeholder:text-muted-foreground/40"
                  />
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <Button
                    size="sm"
                    onClick={() => {
                      newChat();
                      closeProjectSettings();
                    }}
                  >
                    <Plus className="size-3.5" />
                    Новый чат в проекте
                  </Button>
                  <InlineConfirmButton
                    onConfirm={() => void deleteProject(project.id)}
                    className="flex size-7 items-center justify-center rounded text-muted-foreground/50 transition-colors hover:bg-destructive/10 hover:text-destructive"
                    ariaLabel="Удалить проект"
                  >
                    <Trash2 className="size-3.5" />
                  </InlineConfirmButton>
                </div>
              </div>
            </section>

            <section id="project-profile" className="mt-7 scroll-mt-6">
              <SectionTitle
                title="Профиль"
                description="Модель, мышление, режим выполнения и встроенные инструменты для новых чатов проекта"
              />
              <div className="mt-2 overflow-hidden rounded-lg border border-border/75 bg-card/40">
                <div className="divide-y divide-border/50">
                  <div className="flex flex-col gap-2 px-3 py-2.5 sm:flex-row sm:items-center">
                    <div className="min-w-0 flex-1">
                      <div className="text-sm text-foreground/85">Подключение по умолчанию</div>
                      <div className="text-[0.8125rem] leading-relaxed text-muted-foreground/60">
                        «Как глобально» оставляет глобальное подключение.
                      </div>
                    </div>
                    <select
                      value={profile.connectionId}
                      aria-label="Подключение по умолчанию"
                      onChange={(event) => {
                        const connectionId = event.target.value;
                        setProfile((current) => {
                          const connection = modelConnections.find(
                            (item) => item.id === connectionId,
                          );
                          const modelId =
                            connectionId && connection?.models.includes(current.modelId)
                              ? current.modelId
                              : "";
                          return { ...current, connectionId, modelId };
                        });
                      }}
                      className="h-9 min-w-[15rem] rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
                    >
                      <option value="" className="bg-popover">Как глобально</option>
                      {profile.connectionId &&
                      !modelConnections.some((item) => item.id === profile.connectionId) ? (
                        <option value={profile.connectionId} className="bg-popover">
                          Недоступное подключение ({profile.connectionId})
                        </option>
                      ) : null}
                      {modelConnections.map((connection) => (
                        <option key={connection.id} value={connection.id} className="bg-popover">
                          {connection.name}
                        </option>
                      ))}
                    </select>
                  </div>

                  <div className="flex flex-col gap-2 px-3 py-2.5 sm:flex-row sm:items-center">
                    <div className="min-w-0 flex-1">
                      <div className="text-sm text-foreground/85">Модель по умолчанию</div>
                      <div className="text-[0.8125rem] leading-relaxed text-muted-foreground/60">
                        Список моделей зависит от выбранного подключения.
                      </div>
                    </div>
                    <select
                      value={profile.modelId}
                      aria-label="Модель по умолчанию"
                      disabled={!profile.connectionId && !profile.modelId}
                      onChange={(event) =>
                        setProfile((current) => ({ ...current, modelId: event.target.value }))
                      }
                      className="h-9 min-w-[15rem] rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60 disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      <option value="" className="bg-popover">Как глобально</option>
                      {profile.modelId && !profileModels.includes(profile.modelId) ? (
                        <option value={profile.modelId} className="bg-popover">
                          Недоступная модель ({profile.modelId})
                        </option>
                      ) : null}
                      {profileModels.map((model) => (
                        <option key={model} value={model} className="bg-popover">
                          {model}
                        </option>
                      ))}
                    </select>
                  </div>

                  <div className="flex flex-col gap-2 px-3 py-2.5 sm:flex-row sm:items-center">
                    <div className="min-w-0 flex-1">
                      <div className="text-sm text-foreground/85">Уровень мышления</div>
                      <div className="text-[0.8125rem] leading-relaxed text-muted-foreground/60">
                        «Как глобально» использует глобальный уровень.
                      </div>
                    </div>
                    <select
                      value={profile.thinking}
                      aria-label="Уровень мышления"
                      onChange={(event) =>
                        setProfile((current) => ({ ...current, thinking: event.target.value }))
                      }
                      className="h-9 min-w-[15rem] rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
                    >
                      <option value="" className="bg-popover">Как глобально</option>
                      {profile.thinking &&
                      !THINKING_LEVELS.some((level) => level === profile.thinking) ? (
                        <option value={profile.thinking} className="bg-popover">
                          Недоступный уровень ({profile.thinking})
                        </option>
                      ) : null}
                      {THINKING_LEVELS.map((level) => (
                        <option key={level} value={level} className="bg-popover">
                          {THINKING_LABELS[level]} ({level})
                        </option>
                      ))}
                    </select>
                  </div>

                  <div className="flex flex-col gap-2 px-3 py-2.5 sm:flex-row sm:items-center">
                    <div className="min-w-0 flex-1">
                      <div className="text-sm text-foreground/85">Режим выполнения</div>
                      <div className="text-[0.8125rem] leading-relaxed text-muted-foreground/60">
                        «Как глобально» использует глобальный режим.
                      </div>
                    </div>
                    <select
                      value={profile.execution}
                      aria-label="Режим выполнения"
                      onChange={(event) =>
                        setProfile((current) => ({ ...current, execution: event.target.value }))
                      }
                      className="h-9 min-w-[15rem] rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
                    >
                      <option value="" className="bg-popover">Как глобально</option>
                      {profile.execution &&
                      !EXECUTION_MODES.some((mode) => mode === profile.execution) ? (
                        <option value={profile.execution} className="bg-popover">
                          Недоступный режим ({profile.execution})
                        </option>
                      ) : null}
                      {EXECUTION_MODES.map((mode) => (
                        <option key={mode} value={mode} className="bg-popover">
                          {EXECUTION_LABELS[mode]} ({mode})
                        </option>
                      ))}
                    </select>
                  </div>
                </div>

                <div className="border-t border-border/50 px-3 py-2.5">
                  <div className="text-sm text-foreground/85">Встроенные инструменты</div>
                  <p className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground/60">
                    «Наследовать» оставляет глобальную политику; «Вкл» и «Выкл» переопределяют
                    её для проекта.
                  </p>
                  <div className="mt-2 space-y-1.5">
                    {builtinTools.map((tool) => {
                      const mode: BuiltinOverrideMode =
                        profile.overrides[tool.id] === undefined
                          ? "inherit"
                          : profile.overrides[tool.id]
                            ? "on"
                            : "off";
                      return (
                        <div
                          key={tool.id}
                          className="flex flex-col gap-2 rounded-md border border-border/50 bg-card/25 px-2.5 py-2 sm:flex-row sm:items-center"
                        >
                          <div className="min-w-0 flex-1">
                            <div className="flex items-center gap-1.5 font-mono text-[0.8125rem] text-foreground/85">
                              {tool.name}
                              {tool.badge ? (
                                <Badge variant="warning" size="xs">
                                  {tool.badge}
                                </Badge>
                              ) : null}
                            </div>
                            <div className="text-[0.8125rem] leading-relaxed text-muted-foreground/60">
                              {tool.description}
                            </div>
                          </div>
                          <select
                            value={mode}
                            aria-label={`Встроенный инструмент ${tool.name}`}
                            onChange={(event) =>
                              setBuiltinOverride(
                                tool.id,
                                event.target.value as BuiltinOverrideMode,
                              )
                            }
                            className="h-9 min-w-[9.375rem] rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
                          >
                            <option value="inherit" className="bg-popover">Наследовать</option>
                            <option value="on" className="bg-popover">Вкл</option>
                            <option value="off" className="bg-popover">Выкл</option>
                          </select>
                        </div>
                      );
                    })}
                    {builtinTools.length === 0 ? (
                      <div className="px-1 text-[0.8125rem] text-muted-foreground/50">
                        Встроенные инструменты не найдены.
                      </div>
                    ) : null}
                  </div>
                </div>

                {profileError ? (
                  <div className="border-t border-destructive/25 bg-destructive/10 px-3 py-2 text-[0.8125rem] leading-relaxed text-destructive">
                    {profileError}
                  </div>
                ) : null}

                <div className="flex justify-end border-t border-border/50 px-3 py-2">
                  <Button size="sm" onClick={() => void saveProfile()} disabled={profileBusy}>
                    <Save className="size-3.5" />
                    {profileBusy ? "Сохраняю…" : "Сохранить профиль"}
                  </Button>
                </div>
              </div>
            </section>

            <section id="project-folders" className="mt-7 scroll-mt-6">
              <SectionTitle title="Папки" description="Директории, доступные агенту в режиме чтения" />
              <div className="mt-2 overflow-hidden rounded-lg border border-border/75 bg-card/40">
                {project.folders.length > 0 ? (
                  project.folders.map((folder) => (
                    <div
                      key={folder}
                      className="flex items-center gap-2 border-b border-border/50 px-3 py-2 last:border-b-0"
                    >
                      <Folder className="size-3.5 shrink-0 text-muted-foreground/60" />
                      <span className="min-w-0 flex-1 truncate font-mono text-[0.8125rem] text-foreground/80">
                        {folder}
                      </span>
                      <button
                        type="button"
                        onClick={() => void removeProjectFolder(project.id, folder)}
                        className="flex size-6 items-center justify-center rounded text-muted-foreground/40 transition-colors hover:bg-destructive/10 hover:text-destructive"
                        aria-label="Убрать папку"
                      >
                        <X className="size-3.5" />
                      </button>
                    </div>
                  ))
                ) : (
                  <div className="px-3 py-4 text-center text-[0.8125rem] text-muted-foreground/60">
                    Папки не привязаны. Агент работает в изолированной песочнице без чтения файлов.
                  </div>
                )}
                <button
                  type="button"
                  onClick={() => void addFolder()}
                  className="flex h-9 w-full items-center justify-center gap-1.5 border-t border-border/50 text-sm text-muted-foreground transition-colors hover:bg-accent/40 hover:text-foreground"
                >
                  <Plus className="size-3.5" />
                  Добавить папку
                </button>
              </div>
            </section>

            <section id="project-customizations" className="mt-7 scroll-mt-6">
              <SectionTitle
                title="Кастомизации"
                description="Бюджет контекста: правила, скиллы и описания MCP-инструментов"
              />
              <div className="mt-2 rounded-lg border border-border/75 bg-card/40 p-3.5">
                <p className="mb-3 text-[0.8125rem] leading-relaxed text-muted-foreground/70">
                  Если правила превышают лимит, крупные локальные файлы автоматически заменяются
                  указателями на путь. Скиллы загружаются прогрессивно — только метаданные
                  названия и описания.
                </p>

                <BudgetRow
                  label="Правила"
                  bar={context?.rules}
                  color="bg-info"
                  onToggle={() => setDetails((value) => ({ ...value, rules: !value.rules }))}
                  expanded={details.rules}
                  detailTab="rules"
                />
                {details.rules ? <BreakdownList items={context?.rules.items ?? []} /> : null}

                <div className="mt-4">
                  <div className="flex items-center justify-between text-sm">
                    <span className="font-medium text-foreground/85">Прочие кастомизации</span>
                    <span className="font-mono text-xs text-muted-foreground">
                      {formatNumber(context?.other.used ?? 0)} / {formatNumber(context?.other.budget ?? 20000)} tokens
                      {" "}({(context?.other.percent ?? 0).toFixed(1)}%)
                    </span>
                  </div>
                  <SegmentedBar bar={context?.other} skills={context?.skills} mcp={context?.mcpTools} />
                  <div className="mt-1 flex justify-end">
                    <label className="flex items-center gap-1 text-xs text-muted-foreground/50">
                      Лимит прочих
                      <input
                        type="number"
                        value={otherBudget}
                        onChange={(event) => setOtherBudget(Number(event.target.value) || 20000)}
                        className="h-8 w-[4rem] rounded border border-border bg-transparent px-1 text-right font-mono text-[0.8125rem] outline-none"
                      />
                    </label>
                  </div>
                  <div className="mt-2 grid grid-cols-2 gap-2">
                    <LegendRow
                      color="bg-success"
                      label="Скиллы"
                      used={context?.skills.used ?? 0}
                      budget={context?.other.budget ?? otherBudget}
                      expanded={details.skills}
                      onToggle={() => setDetails((value) => ({ ...value, skills: !value.skills }))}
                    />
                    <LegendRow
                      color="bg-[#9b8afb]"
                      label="MCP-инструменты"
                      used={context?.mcpTools.used ?? 0}
                      budget={context?.other.budget ?? otherBudget}
                      expanded={details.mcp}
                      onToggle={() => setDetails((value) => ({ ...value, mcp: !value.mcp }))}
                    />
                  </div>
                  {details.skills ? <BreakdownList items={context?.skills.items ?? []} /> : null}
                  {details.mcp ? <BreakdownList items={context?.mcpTools.items ?? []} /> : null}
                </div>

                {context?.warning ? (
                  <div className="mt-3 rounded-md border border-warning/25 bg-warning/10 px-2.5 py-2 text-[0.8125rem] leading-relaxed text-warning">
                    {context.warning}
                  </div>
                ) : null}
              </div>
            </section>

            <section id="project-masking" className="mt-7 scroll-mt-6">
              <SectionTitle
                title="Маскирование"
                description="Категории чувствительного текста, которые заменяются до отправки в модель и в потоке ответа"
              />
              <div className="mt-2 divide-y divide-border/50 overflow-hidden rounded-lg border border-border/75 bg-card/40">
                {MASKING_ROWS.map((row) => (
                  <div key={row.key} className="flex items-center gap-3 px-3 py-2.5">
                    <div className="min-w-0 flex-1">
                      <div className="text-sm text-foreground/85">{row.label}</div>
                      <div className="text-[0.8125rem] leading-relaxed text-muted-foreground/60">
                        {row.description}
                      </div>
                    </div>
                    <Switch
                      checked={masking[row.key]}
                      onCheckedChange={(value) =>
                        void setProjectMasking(project.id, { ...masking, [row.key]: value })
                      }
                      aria-label={row.label}
                    />
                  </div>
                ))}
              </div>
              <p className="mt-2 px-1 text-[0.8125rem] leading-relaxed text-muted-foreground/50">
                Личные идентификаторы выключены по умолчанию: длинные числовые последовательности
                часто оказываются обычными бизнес-показателями.
              </p>
            </section>

            <section id="project-rules" className="mt-7 scroll-mt-6">
              <SectionTitle
                title="Правила"
                description="Правила проекта, глобальные правила и файлы .g-harness/rules"
              />
              <div className="mt-2 rounded-lg border border-border/75 bg-card/40">
                <textarea
                  value={rules}
                  onChange={(event) => setRules(event.target.value)}
                  rows={8}
                  className="min-h-[9.375rem] w-full resize-y bg-transparent px-3 py-2.5 font-mono text-[0.8125rem] leading-relaxed text-foreground/85 outline-none placeholder:text-muted-foreground/40"
                  placeholder="# Правила проекта&#10;&#10;- ..."
                />
                <div className="flex items-center justify-between border-t border-border/50 px-3 py-2">
                  <div className="flex items-center gap-3 text-xs text-muted-foreground/60">
                    <span className="font-mono">{formatNumber(Math.ceil(rules.length / 4))} tokens</span>
                    <label className="flex items-center gap-1">
                      Лимит
                      <input
                        type="number"
                        value={rulesBudget}
                        onChange={(event) => setRulesBudget(Number(event.target.value) || 20000)}
                        className="h-8 w-[4rem] rounded border border-border bg-transparent px-1 text-right font-mono text-[0.8125rem] outline-none"
                      />
                    </label>
                  </div>
                  <Button size="sm" onClick={() => void saveRules()}>
                    <Save className="size-3.5" />
                    Сохранить
                  </Button>
                </div>
              </div>

              <div className="mt-2 overflow-hidden rounded-lg border border-border/75 bg-card/40">
                <div className="flex items-center gap-3 border-b border-border/50 px-3 py-2.5">
                  <div className="min-w-0 flex-1">
                    <div className="text-sm text-foreground/85">
                      Наследовать глобальные правила
                    </div>
                    <div className="text-[0.8125rem] leading-relaxed text-muted-foreground/60">
                      Глобальные правила добавляются после правил проекта.
                    </div>
                  </div>
                  <Switch
                    checked={project.inheritGlobalRules}
                    onCheckedChange={(value) => void toggleInheritGlobalRules(value)}
                    aria-label="Наследовать глобальные правила"
                  />
                </div>
                <div className="px-3 py-2.5">
                  <div className="mb-1.5 text-xs uppercase tracking-[0.08em] text-muted-foreground/50">
                    Файлы .g-harness/rules
                  </div>
                  <div className="space-y-1">
                    {ruleFiles.map((file) => (
                      <div
                        key={file.path}
                        className={cn(
                          "flex items-center gap-2 rounded-md border border-border/50 bg-card/25 px-2.5 py-1.5",
                          file.disabled && "opacity-60",
                        )}
                      >
                        <FileText className="size-3.5 shrink-0 text-muted-foreground/50" />
                        <div className="min-w-0 flex-1">
                          <div className="truncate font-mono text-[0.8125rem] text-muted-foreground/70">
                            {file.path}
                          </div>
                          <div className="flex items-center gap-2">
                            <span className="text-xs text-muted-foreground/50">
                              {file.disabled ? "выключен" : "включён"}
                            </span>
                            {file.tokens !== null ? (
                              <span className="font-mono text-xs text-muted-foreground/45">
                                {formatNumber(file.tokens)} tok
                              </span>
                            ) : null}
                            {file.demoted ? (
                              <Badge variant="warning" size="xs">
                                path pointer
                              </Badge>
                            ) : null}
                          </div>
                        </div>
                        <Switch
                          checked={!file.disabled}
                          onCheckedChange={(value) => void toggleRuleFile(file.path, value)}
                          aria-label={`Файл правил ${file.label}`}
                        />
                      </div>
                    ))}
                    {ruleFiles.length === 0 ? (
                      <div className="px-1 text-[0.8125rem] text-muted-foreground/50">
                        В папках проекта нет файлов .g-harness/rules/*.md.
                      </div>
                    ) : null}
                  </div>
                </div>
                {rulesError ? (
                  <div className="border-t border-destructive/25 bg-destructive/10 px-3 py-2 text-[0.8125rem] leading-relaxed text-destructive">
                    {rulesError}
                  </div>
                ) : null}
              </div>
            </section>

            <section id="project-skills" className="mt-7 scroll-mt-6">
              <SectionTitle
                title="Скиллы"
                description="Глобальные, проектные и репозиторные скиллы, доступные проекту"
                action={
                  <div className="flex items-center gap-2">
                    <Badge variant="outline" size="xs" className="font-mono">
                      {activeSkillCount}/{projectSkills.length}
                    </Badge>
                    <Button size="sm" onClick={startCreateSkill}>
                      <Plus className="size-3.5" />
                      Новый скилл
                    </Button>
                    <Button variant="outline" size="sm" onClick={() => void importSkill()}>
                      <Plus className="size-3.5" />
                      Импортировать SKILL.md
                    </Button>
                  </div>
                }
              />
              <div className="relative mt-2">
                <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground/50" />
                <Input
                  value={skillSearch}
                  onChange={(event) => setSkillSearch(event.target.value)}
                  placeholder="Поиск по скиллам"
                  className="h-9 pl-8 text-sm"
                />
              </div>

              <div className="mt-2 flex flex-wrap items-center gap-1.5">
                {SKILL_FILTERS.map((filter) => (
                  <Button
                    key={filter.id}
                    variant={skillFilter === filter.id ? "secondary" : "ghost"}
                    size="sm"
                    className="h-8 px-2.5 text-sm"
                    onClick={() => setSkillFilter(filter.id)}
                  >
                    {filter.label}
                  </Button>
                ))}
                <div className="ml-auto flex items-center gap-1.5">
                  <Button
                    variant="outline"
                    size="sm"
                    className="h-8 px-2.5 text-sm"
                    onClick={() => void setAllSkills(true)}
                  >
                    Включить все
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    className="h-8 px-2.5 text-sm"
                    onClick={() => void setAllSkills(false)}
                  >
                    Выключить все
                  </Button>
                </div>
              </div>

              <SkillEditor
                open={skillEditorOpen}
                initial={editingSkill}
                scope="project"
                projectId={project.id}
                onClose={() => {
                  setSkillEditorOpen(false);
                  setEditingSkill(null);
                }}
                onSaved={async () => {
                  setSkillEditorOpen(false);
                  setEditingSkill(null);
                  await refreshProjectContext(project.id);
                  await refreshSlashCommands();
                }}
              />

              {skillsError ? (
                <p className="mt-2 rounded-md border border-destructive/30 bg-destructive/10 px-2 py-1.5 text-[0.8125rem] leading-relaxed text-destructive">
                  {skillsError}
                </p>
              ) : null}

              <div className="mt-2 space-y-1.5">
                {filteredSkills.map((skill) => {
                  const enabled = enabledSkills.has(skill.id);
                  const scopeBadge =
                    skill.scope === "global"
                      ? { variant: "outline" as const, label: "Global" }
                      : skill.scope === "repo"
                        ? { variant: "muted" as const, label: "Repo" }
                        : { variant: "info" as const, label: "Project" };
                  return (
                    <div
                      key={skill.id}
                      className="rounded-lg border border-border/75 bg-card/35 px-3 py-2.5"
                    >
                      <div className="flex items-start gap-2.5">
                        <div className="mt-0.5 flex size-6 shrink-0 items-center justify-center rounded border border-border bg-background/40 text-muted-foreground">
                          <Sparkles className="size-3.5" />
                        </div>
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="truncate text-sm font-medium text-foreground">
                              {skill.name}
                            </span>
                            <Badge variant={scopeBadge.variant} size="xs">
                              {scopeBadge.label}
                            </Badge>
                            <Badge variant="outline" size="xs" className="font-mono">
                              {skill.slug}
                            </Badge>
                            <span className="font-mono text-xs text-muted-foreground/40">
                              полный: {formatNumber(skill.tokenEstimate)} tok
                            </span>
                          </div>
                          <p className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">
                            {skill.description || "Без описания"}
                          </p>
                        </div>
                        <Switch
                          checked={enabled}
                          onCheckedChange={(value) => {
                            void toggleProjectSkill(project.id, skill.id, value).then(
                              (toggled) => {
                                if (!toggled) setSkillsError("Не удалось переключить скилл");
                              },
                            );
                          }}
                          aria-label={`Скилл ${skill.name}`}
                        />
                      </div>
                      {skill.scope === "global" || skill.scope === "project" ? (
                        <div className="mt-1.5 flex flex-wrap justify-end gap-1">
                          {skill.scope === "project" ? (
                            <Button
                              variant="ghost"
                              size="sm"
                              className="h-8 px-2 text-sm"
                              onClick={() => editSkill(skill)}
                            >
                              Редактировать
                            </Button>
                          ) : (
                            <Button
                              variant="ghost"
                              size="sm"
                              className="h-8 px-2 text-sm"
                              onClick={() => void forkSkill(skill)}
                            >
                              Ответвить в проект
                            </Button>
                          )}
                          {skill.scope === "project" ? (
                            <InlineConfirmButton
                              onConfirm={() => void removeSkill(skill)}
                              className="inline-flex h-8 items-center rounded px-2 text-sm text-destructive hover:bg-destructive/10 hover:text-destructive"
                              ariaLabel={`Удалить скилл ${skill.name}`}
                            >
                              Удалить
                            </InlineConfirmButton>
                          ) : null}
                        </div>
                      ) : null}
                    </div>
                  );
                })}
                {filteredSkills.length === 0 ? (
                  <div className="rounded-lg border border-dashed border-border px-3 py-6 text-center text-[0.8125rem] text-muted-foreground">
                    Скиллы не найдены. G Harness читает .g-harness/skills в папках проекта
                    и собственное хранилище скиллов.
                  </div>
                ) : null}
              </div>
            </section>

            <section id="project-mcp" className="mt-7 scroll-mt-6 pb-8">
              <SectionTitle
                title="MCP-коннекторы проекта"
                description="Активны по умолчанию при создании чатов в этом проекте"
              />
              <div className="mt-2 space-y-1.5">
                {servers.map((server) => {
                  const enabled = project.mcpIds.includes(server.id);
                  return (
                    <div
                      key={server.id}
                      className="flex items-center gap-2.5 rounded-lg border border-border/75 bg-card/35 px-3 py-2"
                    >
                      <span
                        className={cn(
                          "size-1.5 rounded-full",
                          server.enabled ? "bg-success" : "bg-muted-foreground/35",
                        )}
                      />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-1.5">
                          <span className="truncate text-sm text-foreground/85">
                            {server.name}
                          </span>
                          {server.badge ? (
                            <Badge variant="outline" size="xs">
                              {server.badge}
                            </Badge>
                          ) : null}
                        </div>
                        <div className="font-mono text-[0.8125rem] text-muted-foreground/50">
                          {server.tools.join(" · ")}
                        </div>
                      </div>
                      <Switch
                        checked={enabled}
                        onCheckedChange={(value) => void setProjectMcp(server.id, value)}
                        aria-label={`MCP ${server.name}`}
                      />
                    </div>
                  );
                })}
                {servers.length === 0 ? (
                  <div className="rounded-lg border border-dashed border-border px-3 py-6 text-center text-[0.8125rem] text-muted-foreground">
                    MCP-серверы не найдены. Подключения добавляются вручную; автоматического импорта нет.
                  </div>
                ) : null}
              </div>
            </section>
          </div>
        </div>
      </div>
    </div>
  );
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Windows-safe comparison for stored absolute rule-file paths. */
function rulePathKey(path: string): string {
  const normalized = path.replace(/\\/g, "/").replace(/\/+$/, "");
  return /^[a-zA-Z]:\//.test(normalized) ? normalized.toLowerCase() : normalized;
}

function isDisabledRuleFile(path: string, disabled: string[]): boolean {
  const key = rulePathKey(path);
  return disabled.some((item) => rulePathKey(item) === key);
}

function SectionTitle({
  title,
  description,
  action,
}: {
  title: string;
  description?: string;
  action?: ReactNode;
}) {
  return (
    <div className="flex items-end justify-between gap-3">
      <div>
        <h2 className="text-sm font-semibold tracking-[-0.01em] text-foreground">{title}</h2>
        {description ? (
          <p className="mt-0.5 text-[0.8125rem] text-muted-foreground/65">{description}</p>
        ) : null}
      </div>
      {action}
    </div>
  );
}

function SettingsNavItem({ label, section }: { label: string; section: string }) {
  return (
    <button
      type="button"
      onClick={() => document.getElementById(section)?.scrollIntoView({ behavior: "smooth", block: "start" })}
      className="mb-0.5 flex w-full items-center rounded-md px-2 py-1.5 text-left text-sm text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
    >
      {label}
    </button>
  );
}

function BudgetRow({
  label,
  bar,
  color,
  onToggle,
  expanded,
  detailTab,
}: {
  label: string;
  bar?: BudgetBar;
  color: string;
  onToggle: () => void;
  expanded: boolean;
  detailTab: DetailTab;
}) {
  const percent = bar?.percent ?? 0;
  return (
    <div>
      <div className="mb-1 flex items-center justify-between text-sm">
        <span className="font-medium text-foreground/85">{label}</span>
        <span className="font-mono text-xs text-muted-foreground">
          {formatNumber(bar?.used ?? 0)} / {formatNumber(bar?.budget ?? 20000)} tokens ({percent.toFixed(1)}%)
        </span>
      </div>
      <button type="button" onClick={onToggle} className="group block w-full">
        <div className="h-1.5 w-full overflow-hidden rounded-full bg-muted">
          <div className={cn("h-full rounded-full transition-all", color)} style={{ width: `${percent > 0 ? Math.max(2, Math.min(100, percent)) : 0}%` }} />
        </div>
      </button>
      <div className="mt-1 flex justify-end">
        <button
          type="button"
          onClick={onToggle}
          className="inline-flex h-5 items-center gap-1 text-xs text-muted-foreground/50 transition-colors hover:text-foreground"
          data-detail={detailTab}
        >
          {expanded ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />}
          {expanded ? "Скрыть детализацию" : "Показать детализацию"}
        </button>
      </div>
    </div>
  );
}

function SegmentedBar({
  bar,
  skills,
  mcp,
}: {
  bar?: BudgetBar;
  skills?: BudgetBar;
  mcp?: BudgetBar;
}) {
  const budget = bar?.budget || 20000;
  const skillsPercent = Math.min(100, ((skills?.used ?? 0) / budget) * 100);
  const mcpPercent = Math.min(100 - skillsPercent, ((mcp?.used ?? 0) / budget) * 100);
  return (
    <div className="mt-1.5 flex h-1.5 w-full overflow-hidden rounded-full bg-muted">
      <div className="h-full bg-success transition-all" style={{ width: `${skillsPercent > 0 ? Math.max(2, skillsPercent) : 0}%` }} />
      <div className="h-full bg-[#9b8afb] transition-all" style={{ width: `${mcpPercent > 0 ? Math.max(2, mcpPercent) : 0}%` }} />
    </div>
  );
}

function LegendRow({
  color,
  label,
  used,
  budget,
  expanded,
  onToggle,
}: {
  color: string;
  label: string;
  used: number;
  budget: number;
  expanded: boolean;
  onToggle: () => void;
}) {
  const percent = budget > 0 ? (used / budget) * 100 : 0;
  return (
    <button
      type="button"
      onClick={onToggle}
      className="flex h-6 items-center gap-1.5 rounded px-1 text-left transition-colors hover:bg-accent/40"
    >
      <span className={cn("size-1.5 rounded-full", color)} />
      <span className="text-xs text-foreground/70">{label}</span>
      <span className="font-mono text-xs text-muted-foreground/50">
        {formatNumber(used)} tok · {percent.toFixed(1)}%
      </span>
      {expanded ? <ChevronDown className="size-3.5 text-muted-foreground/40" /> : <ChevronRight className="size-3.5 text-muted-foreground/40" />}
    </button>
  );
}

function BreakdownList({ items }: { items: BreakdownItem[] }) {
  if (items.length === 0) {
    return <div className="mt-1 px-1 text-[0.8125rem] text-muted-foreground/50">Нет данных</div>;
  }
  return (
    <div className="mt-1.5 space-y-0.5 rounded-md border border-border/50 bg-background/30 p-1.5">
      {items.map((item, index) => (
        <div key={`${item.source}-${item.label}-${index}`} className="flex items-center gap-2 px-1 py-0.5">
          <span className="size-1 rounded-full bg-muted-foreground/35" />
          <span className="min-w-0 flex-1 truncate text-xs text-foreground/70">
            {item.label}
            {item.path ? (
              <span className="ml-1 font-mono text-xs text-muted-foreground/40">
                {item.path}
              </span>
            ) : null}
          </span>
          {item.demoted ? <Badge variant="warning" size="xs">path pointer</Badge> : null}
          <span className="font-mono text-xs text-muted-foreground/45">{formatNumber(item.tokens)} tok</span>
        </div>
      ))}
    </div>
  );
}
