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
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { InlineConfirmButton } from "@/components/ui/inline-confirm";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { useApp } from "@/lib/store";
import { defaultMaskingPolicy } from "@/lib/types";
import type { BreakdownItem, BudgetBar, MaskingPolicy } from "@/lib/types";
import { cn, formatNumber } from "@/lib/utils";

type DetailTab = "rules" | "skills" | "mcp";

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
  const closeProjectSettings = useApp((state) => state.closeProjectSettings);
  const updateProject = useApp((state) => state.updateProject);
  const deleteProject = useApp((state) => state.deleteProject);
  const addProjectFolder = useApp((state) => state.addProjectFolder);
  const removeProjectFolder = useApp((state) => state.removeProjectFolder);
  const toggleProjectSkill = useApp((state) => state.toggleProjectSkill);
  const createProjectSkill = useApp((state) => state.createProjectSkill);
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
  const [details, setDetails] = useState<Record<DetailTab, boolean>>({
    rules: false,
    skills: false,
    mcp: false,
  });
  const [skillSearch, setSkillSearch] = useState("");
  const [skillFormOpen, setSkillFormOpen] = useState(false);
  const [skillName, setSkillName] = useState("");
  const [skillDescription, setSkillDescription] = useState("");
  const [skillInstructions, setSkillInstructions] = useState("");

  useEffect(() => {
    if (!project) return;
    setName(project.name);
    setDescription(project.description);
    setRules(project.rulesMarkdown);
    setRulesBudget(project.rulesTokenBudget);
    setOtherBudget(project.customizationsTokenBudget);
    setEditingName(false);
    setSkillFormOpen(false);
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
  const filteredSkills = projectSkills.filter((skill) => {
    const query = skillSearch.trim().toLowerCase();
    return (
      !query ||
      skill.name.toLowerCase().includes(query) ||
      skill.description.toLowerCase().includes(query)
    );
  });

  if (!project) {
    return (
      <div className="flex flex-1 flex-col items-center justify-center gap-3 text-center">
        <div className="text-[13px] text-muted-foreground">Проект не найден</div>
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

  const createSkill = async () => {
    if (!skillName.trim() || !skillInstructions.trim()) return;
    await createProjectSkill(
      project.id,
      skillName.trim(),
      skillDescription.trim(),
      skillInstructions.trim(),
    );
    setSkillName("");
    setSkillDescription("");
    setSkillInstructions("");
    setSkillFormOpen(false);
  };

  const setProjectMcp = async (serverId: string, enabled: boolean) => {
    const mcpIds = enabled
      ? Array.from(new Set([...project.mcpIds, serverId]))
      : project.mcpIds.filter((id) => id !== serverId);
    await updateProject(project.id, { mcpIds });
  };

  return (
    <div className="flex flex-1 flex-col overflow-hidden">
      <div className="flex items-center gap-2 border-b border-border/60 px-5 py-2">
        <Button variant="ghost" size="sm" onClick={closeProjectSettings}>
          <ArrowLeft className="size-3.5" />
          К чатам
        </Button>
        <span className="text-[10.5px] text-muted-foreground/50">Настройки проекта</span>
      </div>

      <div className="flex flex-1 overflow-hidden">
        <nav className="hidden w-[198px] shrink-0 overflow-y-auto border-r border-border/60 px-3 py-5 xl:block">
          <div className="mb-4 flex items-center gap-2 px-2 text-[10px] uppercase tracking-[0.12em] text-muted-foreground/50">
            <Settings2 className="size-3" />
            Проект
          </div>
          <SettingsNavItem label="Общие" section="project-general" />
          <SettingsNavItem label="Folders" section="project-folders" />
          <SettingsNavItem label="Customizations" section="project-customizations" />
          <SettingsNavItem label="Маскирование" section="project-masking" />
          <SettingsNavItem label="Rules" section="project-rules" />
          <SettingsNavItem label="Skills" section="project-skills" />
          <SettingsNavItem label="MCP-коннекторы" section="project-mcp" />
        </nav>

        <div className="min-w-0 flex-1 overflow-y-auto">
          <div className="mx-auto w-full max-w-[860px] px-7 py-6">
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
                        className="h-9 max-w-[420px] text-[22px] font-semibold tracking-[-0.03em]"
                      />
                    ) : (
                      <h1 className="truncate text-[24px] font-semibold tracking-[-0.03em]">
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
                    className="mt-1 w-full max-w-[560px] bg-transparent text-[12px] text-muted-foreground outline-none placeholder:text-muted-foreground/40"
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

            <section id="project-folders" className="mt-7 scroll-mt-6">
              <SectionTitle title="Folders" description="Директории, доступные агенту в режиме чтения" />
              <div className="mt-2 overflow-hidden rounded-lg border border-border/75 bg-card/40">
                {project.folders.length > 0 ? (
                  project.folders.map((folder) => (
                    <div
                      key={folder}
                      className="flex items-center gap-2 border-b border-border/50 px-3 py-2 last:border-b-0"
                    >
                      <Folder className="size-3.5 shrink-0 text-muted-foreground/60" />
                      <span className="min-w-0 flex-1 truncate font-mono text-[11px] text-foreground/80">
                        {folder}
                      </span>
                      <button
                        type="button"
                        onClick={() => void removeProjectFolder(project.id, folder)}
                        className="flex size-6 items-center justify-center rounded text-muted-foreground/40 transition-colors hover:bg-destructive/10 hover:text-destructive"
                        aria-label="Убрать папку"
                      >
                        <X className="size-3" />
                      </button>
                    </div>
                  ))
                ) : (
                  <div className="px-3 py-4 text-center text-[11px] text-muted-foreground/60">
                    Папки не привязаны. Агент работает в изолированной песочнице без чтения файлов.
                  </div>
                )}
                <button
                  type="button"
                  onClick={() => void addFolder()}
                  className="flex w-full items-center justify-center gap-1.5 border-t border-border/50 py-2 text-[11px] text-muted-foreground transition-colors hover:bg-accent/40 hover:text-foreground"
                >
                  <Plus className="size-3" />
                  Добавить папку
                </button>
              </div>
            </section>

            <section id="project-customizations" className="mt-7 scroll-mt-6">
              <SectionTitle
                title="Customizations"
                description="Бюджет контекста: правила, скиллы и описания MCP-инструментов"
              />
              <div className="mt-2 rounded-lg border border-border/75 bg-card/40 p-3.5">
                <p className="mb-3 text-[10.5px] leading-relaxed text-muted-foreground/70">
                  Если Rules превышает лимит, крупные локальные файлы автоматически заменяются
                  указателями на путь. Skills загружаются прогрессивно — только метаданные
                  названия и описания.
                </p>

                <BudgetRow
                  label="Rules"
                  bar={context?.rules}
                  color="bg-info"
                  onToggle={() => setDetails((value) => ({ ...value, rules: !value.rules }))}
                  expanded={details.rules}
                  detailTab="rules"
                />
                {details.rules ? <BreakdownList items={context?.rules.items ?? []} /> : null}

                <div className="mt-4">
                  <div className="flex items-center justify-between text-[11px]">
                    <span className="font-medium text-foreground/85">Other Customizations</span>
                    <span className="font-mono text-[10px] text-muted-foreground">
                      {formatNumber(context?.other.used ?? 0)} / {formatNumber(context?.other.budget ?? 20000)} tokens
                      {" "}({(context?.other.percent ?? 0).toFixed(1)}%)
                    </span>
                  </div>
                  <SegmentedBar bar={context?.other} skills={context?.skills} mcp={context?.mcpTools} />
                  <div className="mt-1 flex justify-end">
                    <label className="flex items-center gap-1 text-[9.5px] text-muted-foreground/50">
                      Лимит Other
                      <input
                        type="number"
                        value={otherBudget}
                        onChange={(event) => setOtherBudget(Number(event.target.value) || 20000)}
                        className="w-[64px] rounded border border-border bg-transparent px-1 py-0.5 text-right font-mono text-[9.5px] outline-none"
                      />
                    </label>
                  </div>
                  <div className="mt-2 grid grid-cols-2 gap-2">
                    <LegendRow
                      color="bg-success"
                      label="Skills"
                      used={context?.skills.used ?? 0}
                      budget={context?.other.budget ?? otherBudget}
                      expanded={details.skills}
                      onToggle={() => setDetails((value) => ({ ...value, skills: !value.skills }))}
                    />
                    <LegendRow
                      color="bg-[#9b8afb]"
                      label="MCP Tools"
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
                  <div className="mt-3 rounded-md border border-warning/25 bg-warning/10 px-2.5 py-2 text-[10.5px] leading-relaxed text-warning">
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
                      <div className="text-[11.5px] text-foreground/85">{row.label}</div>
                      <div className="text-[10px] leading-relaxed text-muted-foreground/60">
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
              <p className="mt-2 px-1 text-[10px] leading-relaxed text-muted-foreground/50">
                Личные идентификаторы выключены по умолчанию: длинные числовые последовательности
                часто оказываются обычными бизнес-показателями.
              </p>
            </section>

            <section id="project-rules" className="mt-7 scroll-mt-6">
              <SectionTitle
                title="Rules"
                description="Проектные правила и автоматически найденные файлы"
              />
              <div className="mt-2 rounded-lg border border-border/75 bg-card/40">
                <textarea
                  value={rules}
                  onChange={(event) => setRules(event.target.value)}
                  rows={8}
                  className="min-h-[150px] w-full resize-y bg-transparent px-3 py-2.5 font-mono text-[11px] leading-relaxed text-foreground/85 outline-none placeholder:text-muted-foreground/40"
                  placeholder="# Правила проекта&#10;&#10;- ..."
                />
                <div className="flex items-center justify-between border-t border-border/50 px-3 py-2">
                  <div className="flex items-center gap-3 text-[10px] text-muted-foreground/60">
                    <span className="font-mono">{formatNumber(Math.ceil(rules.length / 4))} tokens</span>
                    <label className="flex items-center gap-1">
                      Лимит
                      <input
                        type="number"
                        value={rulesBudget}
                        onChange={(event) => setRulesBudget(Number(event.target.value) || 20000)}
                        className="w-[64px] rounded border border-border bg-transparent px-1 py-0.5 text-right font-mono text-[10px] outline-none"
                      />
                    </label>
                  </div>
                  <Button size="sm" onClick={() => void saveRules()}>
                    <Save className="size-3" />
                    Сохранить
                  </Button>
                </div>
              </div>

              <div className="mt-2 space-y-1">
                {(context?.rules.items ?? [])
                  .filter((item) => item.source !== "global-rules" && item.source !== "project-rules")
                  .map((item) => (
                    <div
                      key={item.path ?? item.label}
                      className="flex items-center gap-2 rounded-md border border-border/50 bg-card/25 px-2.5 py-1.5"
                    >
                      <FileText className="size-3 shrink-0 text-muted-foreground/50" />
                      <span className="min-w-0 flex-1 truncate font-mono text-[10px] text-muted-foreground/70">
                        {item.path ?? item.label}
                      </span>
                      {item.demoted ? (
                        <Badge variant="warning" size="xs">
                          path pointer
                        </Badge>
                      ) : null}
                      <span className="font-mono text-[9.5px] text-muted-foreground/45">
                        {formatNumber(item.tokens)} tok
                      </span>
                    </div>
                  ))}
                {(context?.rules.items ?? []).filter(
                  (item) => item.source !== "global-rules" && item.source !== "project-rules",
                ).length === 0 ? (
                  <div className="px-1 text-[10px] text-muted-foreground/50">
                    AGENTS.md, CLAUDE.md и .pi/rules/*.md не найдены в папках проекта.
                  </div>
                ) : null}
              </div>
            </section>

            <section id="project-skills" className="mt-7 scroll-mt-6">
              <SectionTitle
                title="Skills"
                description="Прогрессивная загрузка: Global и Project"
                action={
                  <div className="flex items-center gap-2">
                    <Badge variant="outline" size="xs" className="font-mono">
                      {enabledSkills.size}/{projectSkills.length}
                    </Badge>
                    <Button variant="outline" size="sm" onClick={() => setSkillFormOpen((value) => !value)}>
                      <Plus className="size-3" />
                      Создать проектный скилл
                    </Button>
                  </div>
                }
              />
              <div className="relative mt-2">
                <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3 -translate-y-1/2 text-muted-foreground/50" />
                <Input
                  value={skillSearch}
                  onChange={(event) => setSkillSearch(event.target.value)}
                  placeholder="Поиск по скиллам"
                  className="h-8 pl-8 text-[11.5px]"
                />
              </div>

              {skillFormOpen ? (
                <div className="mt-2 rounded-lg border border-primary/25 bg-primary/5 p-3">
                  <div className="text-[11px] font-medium text-foreground">Новый проектный скилл</div>
                  <Input
                    value={skillName}
                    onChange={(event) => setSkillName(event.target.value)}
                    placeholder="kebab-case имя, например csv-sales-audit"
                    className="mt-2 h-7 text-[11px]"
                  />
                  <Input
                    value={skillDescription}
                    onChange={(event) => setSkillDescription(event.target.value)}
                    placeholder="Когда применять"
                    className="mt-1.5 h-7 text-[11px]"
                  />
                  <textarea
                    value={skillInstructions}
                    onChange={(event) => setSkillInstructions(event.target.value)}
                    placeholder="Полные инструкции Markdown"
                    rows={4}
                    className="mt-1.5 w-full resize-y rounded-md border border-border bg-background/40 px-2 py-1.5 font-mono text-[10.5px] outline-none focus:border-ring/60"
                  />
                  <div className="mt-2 flex justify-end gap-1.5">
                    <Button variant="ghost" size="sm" onClick={() => setSkillFormOpen(false)}>
                      Отмена
                    </Button>
                    <Button size="sm" onClick={() => void createSkill()} disabled={!skillName.trim() || !skillInstructions.trim()}>
                      Создать
                    </Button>
                  </div>
                </div>
              ) : null}

              <div className="mt-2 space-y-1.5">
                {filteredSkills.map((skill) => {
                  const enabled = enabledSkills.has(skill.id);
                  return (
                    <div
                      key={skill.id}
                      className="flex items-start gap-2.5 rounded-lg border border-border/75 bg-card/35 px-3 py-2.5"
                    >
                      <div className="mt-0.5 flex size-6 shrink-0 items-center justify-center rounded border border-border bg-background/40 text-muted-foreground">
                        <Sparkles className="size-3" />
                      </div>
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-1.5">
                          <span className="truncate text-[12px] font-medium text-foreground">
                            {skill.name}
                          </span>
                          <Badge
                            variant={skill.scope === "global" ? "outline" : "info"}
                            size="xs"
                          >
                            {skill.scope === "global" ? "Global" : "Project"}
                          </Badge>
                          <span className="font-mono text-[9px] text-muted-foreground/40">
                            полный: {formatNumber(skill.tokenEstimate)} tok
                          </span>
                        </div>
                        <p className="mt-0.5 text-[10.5px] leading-relaxed text-muted-foreground">
                          {skill.description}
                        </p>
                      </div>
                      <Switch
                        checked={enabled}
                        onCheckedChange={(value) =>
                          void toggleProjectSkill(project.id, skill.id, value)
                        }
                        aria-label={`Скилл ${skill.name}`}
                      />
                    </div>
                  );
                })}
                {filteredSkills.length === 0 ? (
                  <div className="rounded-lg border border-dashed border-border px-3 py-6 text-center text-[11px] text-muted-foreground">
                    Скиллы не найдены. Они читаются из ~/.pi/agent/skills и .pi/skills папок проекта.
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
                          <span className="truncate text-[11.5px] text-foreground/85">
                            {server.name}
                          </span>
                          {server.badge ? (
                            <Badge variant="outline" size="xs">
                              {server.badge}
                            </Badge>
                          ) : null}
                        </div>
                        <div className="font-mono text-[9px] text-muted-foreground/50">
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
                  <div className="rounded-lg border border-dashed border-border px-3 py-6 text-center text-[11px] text-muted-foreground">
                    MCP-серверы не найдены. Внешние коннекторы читаются из ~/.pi/agent/mcp.json и .pi/mcp.json.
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
        <h2 className="text-[13px] font-semibold tracking-[-0.01em] text-foreground">{title}</h2>
        {description ? (
          <p className="mt-0.5 text-[10.5px] text-muted-foreground/65">{description}</p>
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
      className="mb-0.5 flex w-full items-center rounded-md px-2 py-1.5 text-left text-[11.5px] text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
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
      <div className="mb-1 flex items-center justify-between text-[11px]">
        <span className="font-medium text-foreground/85">{label}</span>
        <span className="font-mono text-[10px] text-muted-foreground">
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
          className="flex items-center gap-1 text-[9.5px] text-muted-foreground/50 transition-colors hover:text-foreground"
          data-detail={detailTab}
        >
          {expanded ? <ChevronDown className="size-2.5" /> : <ChevronRight className="size-2.5" />}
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
      className="flex items-center gap-1.5 rounded px-1 py-0.5 text-left transition-colors hover:bg-accent/40"
    >
      <span className={cn("size-1.5 rounded-full", color)} />
      <span className="text-[10px] text-foreground/70">{label}</span>
      <span className="font-mono text-[9px] text-muted-foreground/50">
        {formatNumber(used)} tok · {percent.toFixed(1)}%
      </span>
      {expanded ? <ChevronDown className="size-2.5 text-muted-foreground/40" /> : <ChevronRight className="size-2.5 text-muted-foreground/40" />}
    </button>
  );
}

function BreakdownList({ items }: { items: BreakdownItem[] }) {
  if (items.length === 0) {
    return <div className="mt-1 px-1 text-[10px] text-muted-foreground/50">Нет данных</div>;
  }
  return (
    <div className="mt-1.5 space-y-0.5 rounded-md border border-border/50 bg-background/30 p-1.5">
      {items.map((item, index) => (
        <div key={`${item.source}-${item.label}-${index}`} className="flex items-center gap-2 px-1 py-0.5">
          <span className="size-1 rounded-full bg-muted-foreground/35" />
          <span className="min-w-0 flex-1 truncate text-[10px] text-foreground/70">
            {item.label}
            {item.path ? (
              <span className="ml-1 font-mono text-[9px] text-muted-foreground/40">
                {item.path}
              </span>
            ) : null}
          </span>
          {item.demoted ? <Badge variant="warning" size="xs">path pointer</Badge> : null}
          <span className="font-mono text-[9px] text-muted-foreground/45">{formatNumber(item.tokens)} tok</span>
        </div>
      ))}
    </div>
  );
}
