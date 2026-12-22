import { open as openDialog } from "@tauri-apps/plugin-dialog";
import pkg from "../../../package.json";
import {
  ClipboardList,
  Clock,
  Cpu,
  Globe,
  MessageSquareText,
  Plug,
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
import { SettingsAuditSection } from "@/components/panels/settings-audit-section";
import { SettingsAutomationsSection } from "@/components/panels/settings-automations-section";
import { SettingsSecuritySection } from "@/components/panels/settings-security-section";
import { BehaviorSection } from "@/components/panels/settings/behavior-section";
import { MaskingSection } from "@/components/panels/settings/masking-section";
import { RuntimeSection } from "@/components/panels/settings/runtime-section";
import {
  Card,
  NavGroup,
  NavItem,
  SectionStatus,
  SettingRow,
} from "@/components/panels/settings/shared";
import { SkillEditor } from "@/components/panels/skill-editor";
import * as api from "@/lib/api";
import { type Locale, pluralKey, useT } from "@/lib/i18n";
import { duplicateSlug as nextDuplicateSlug, isValidSlug } from "@/lib/skill-slug";
import { useApp } from "@/lib/store";
import type { AuditEvent, PromptRecord, SettingsSectionId, Skill } from "@/lib/types";
import { stepUiScale, UI_SCALE_MAX, UI_SCALE_MIN, UI_SCALE_STEP } from "@/lib/types";

type SettingsSection = SettingsSectionId;

const SECTION_ICONS: Record<SettingsSection, ReactNode> = {
  connections: <Cpu className="size-4" />,
  behavior: <SlidersHorizontal className="size-4" />,
  appearance: <Type className="size-4" />,
  builtin: <Wrench className="size-4" />,
  mcp: <Plug className="size-4" />,
  skills: <Sparkles className="size-4" />,
  prompts: <MessageSquareText className="size-4" />,
  rules: <ScrollText className="size-4" />,
  masking: <ShieldCheck className="size-4" />,
  automations: <Clock className="size-4" />,
  audit: <ClipboardList className="size-4" />,
  network: <Globe className="size-4" />,
  runtime: <Terminal className="size-4" />,
};

function sectionMeta(
  t: ReturnType<typeof useT>["t"],
  section: SettingsSection,
): { title: string; description: string; icon: ReactNode } {
  switch (section) {
    case "connections":
      return {
        title: t("settings.section.connections.title"),
        description: t("settings.section.connections.description"),
        icon: SECTION_ICONS.connections,
      };
    case "behavior":
      return {
        title: t("settings.section.behavior.title"),
        description: t("settings.section.behavior.description"),
        icon: SECTION_ICONS.behavior,
      };
    case "appearance":
      return {
        title: t("settings.section.appearance.title"),
        description: t("settings.section.appearance.description"),
        icon: SECTION_ICONS.appearance,
      };
    case "builtin":
      return {
        title: t("settings.section.builtin.title"),
        description: t("settings.section.builtin.description"),
        icon: SECTION_ICONS.builtin,
      };
    case "mcp":
      return {
        title: t("settings.section.mcp.title"),
        description: t("settings.section.mcp.description"),
        icon: SECTION_ICONS.mcp,
      };
    case "skills":
      return {
        title: t("settings.section.skills.title"),
        description: t("settings.section.skills.description"),
        icon: SECTION_ICONS.skills,
      };
    case "prompts":
      return {
        title: t("settings.section.prompts.title"),
        description: t("settings.section.prompts.description"),
        icon: SECTION_ICONS.prompts,
      };
    case "rules":
      return {
        title: t("settings.section.rules.title"),
        description: t("settings.section.rules.description"),
        icon: SECTION_ICONS.rules,
      };
    case "masking":
      return {
        title: t("settings.section.masking.title"),
        description: t("settings.section.masking.description"),
        icon: SECTION_ICONS.masking,
      };
    case "automations":
      return {
        title: t("settings.section.automations.title"),
        description: t("settings.section.automations.description"),
        icon: SECTION_ICONS.automations,
      };
    case "audit":
      return {
        title: t("settings.section.audit.title"),
        description: t("settings.section.audit.description"),
        icon: SECTION_ICONS.audit,
      };
    case "network":
      return {
        title: t("settings.section.network.title"),
        description: t("settings.section.network.description"),
        icon: SECTION_ICONS.network,
      };
    case "runtime":
      return {
        title: t("settings.section.runtime.title"),
        description: t("settings.section.runtime.description"),
        icon: SECTION_ICONS.runtime,
      };
  }
}

function localizeBuiltinDescription(
  t: ReturnType<typeof useT>["t"],
  tool: { id: string; description: string },
): string {
  switch (tool.id) {
    case "analyze_file":
      return t("settings.builtin.tool.analyze_file");
    case "office_tools":
      return t("settings.builtin.tool.office_tools");
    case "list_files":
      return t("settings.builtin.tool.list_files");
    case "grep_project":
      return t("settings.builtin.tool.grep_project");
    case "search_sessions":
      return t("settings.builtin.tool.search_sessions");
    case "codemode":
      return t("settings.builtin.tool.codemode");
    default:
      return tool.description;
  }
}

function localizeBuiltinBadge(t: ReturnType<typeof useT>["t"], badge: string): string {
  return badge === "Experimental" ? t("settings.builtin.badge.experimental") : badge;
}

function formatTokenCount(
  t: ReturnType<typeof useT>["t"],
  locale: Locale,
  count: number,
): string {
  return t(
    pluralKey(
      count,
      {
        one: "skills.editor.tokens.one",
        few: "skills.editor.tokens.few",
        many: "skills.editor.tokens.many",
      },
      locale,
    ),
    { count },
  );
}

function formatCharCount(
  t: ReturnType<typeof useT>["t"],
  locale: Locale,
  count: number,
): string {
  return t(
    pluralKey(
      count,
      {
        one: "settings.rules.chars.one",
        few: "settings.rules.chars.few",
        many: "settings.rules.chars.many",
      },
      locale,
    ),
    { count },
  );
}

export function SettingsPanel() {
  const { t } = useT();
  const open = useApp((state) => state.panel === "settings");
  const closePanel = useApp((state) => state.closePanel);
  const section = useApp((state) => state.settingsSection);
  const setSection = useApp((state) => state.setSettingsSection);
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
  const fastModelSpec = useApp((state) => state.fastModelSpec);
  const oracleModelSpec = useApp((state) => state.oracleModelSpec);
  const truncateHeadLines = useApp((state) => state.truncateHeadLines);
  const truncateTailLines = useApp((state) => state.truncateTailLines);
  const warmSpare = useApp((state) => state.warmSpare);
  const uiScale = useApp((state) => state.uiScale);
  const uiLocale = useApp((state) => state.uiLocale);
  const refreshPi = useApp((state) => state.refreshPi);
  const refreshSkills = useApp((state) => state.refreshSkills);
  const refreshPrompts = useApp((state) => state.refreshPrompts);
  const refreshSlashCommands = useApp((state) => state.refreshSlashCommands);
  const toggleBuiltinTool = useApp((state) => state.toggleBuiltinTool);
  const setDefaultModel = useApp((state) => state.setDefaultModel);
  const setBtwModel = useApp((state) => state.setBtwModel);
  const setFastModel = useApp((state) => state.setFastModel);
  const setOracleModel = useApp((state) => state.setOracleModel);
  const setTruncation = useApp((state) => state.setTruncation);
  const setWarmSpare = useApp((state) => state.setWarmSpare);
  const setUiScale = useApp((state) => state.setUiScale);
  const setUiLocale = useApp((state) => state.setUiLocale);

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
      toast.success(t("settings.toast.runtimeRefreshed"));
    } finally {
      setCheckingPi(false);
    }
  };

  const saveLimits = async () => {
    await setTruncation(head, tail);
  };

  const meta = sectionMeta(t, section);

  return (
    <Sheet open={open} onOpenChange={(next) => !next && closePanel()}>
      <SheetContent
        title={t("settings.title")}
        description={t("settings.description")}
        icon={<ShieldCheck className="size-4" />}
        className="max-w-[70rem]"
        bodyClassName="p-0"
        footer={
          <div className="flex items-center justify-between text-xs text-muted-foreground/60">
            <span>G Harness {pkg.version} · Tauri 2 · SQLite</span>
            <span>{t("settings.footer.savedInSqlite")}</span>
          </div>
        }
      >
        <div className="flex h-full min-h-0">
          <aside className="w-[15.5rem] shrink-0 overflow-y-auto border-r border-border/60 bg-muted/10 px-3 py-4">
            <NavGroup label={t("settings.nav.group.models")}>
              <NavItem
                active={section === "connections"}
                onClick={() => setSection("connections")}
                icon={<Cpu className="size-3.5" />}
                label={t("settings.nav.connections")}
                badge={String(modelConnections.length)}
              />
              <NavItem
                active={section === "behavior"}
                onClick={() => setSection("behavior")}
                icon={<SlidersHorizontal className="size-3.5" />}
                label={t("settings.section.behavior.title")}
              />
            </NavGroup>
            <NavGroup label={t("settings.nav.group.tools")}>
              <NavItem
                active={section === "builtin"}
                onClick={() => setSection("builtin")}
                icon={<Wrench className="size-3.5" />}
                label={t("settings.section.builtin.title")}
                badge={`${enabledBuiltin}/${builtinTools.length}`}
              />
              <NavItem
                active={section === "mcp"}
                onClick={() => setSection("mcp")}
                icon={<Plug className="size-3.5" />}
                label={t("settings.section.mcp.title")}
                badge={String(servers.length)}
              />
              <NavItem
                active={section === "skills"}
                onClick={() => setSection("skills")}
                icon={<Sparkles className="size-3.5" />}
                label={t("settings.nav.skills")}
                badge={String(globalSkills.length + templates.length)}
              />
              <NavItem
                active={section === "prompts"}
                onClick={() => setSection("prompts")}
                icon={<MessageSquareText className="size-3.5" />}
                label={t("settings.section.prompts.title")}
                badge={String(prompts.length)}
              />
              <NavItem
                active={section === "rules"}
                onClick={() => setSection("rules")}
                icon={<ScrollText className="size-3.5" />}
                label={t("settings.section.rules.title")}
                badge={globalRules.trim() ? t("settings.badge.on") : t("settings.badge.off")}
              />
            </NavGroup>
            <NavGroup label={t("settings.nav.group.interface")}>
              <NavItem
                active={section === "appearance"}
                onClick={() => setSection("appearance")}
                icon={<Type className="size-3.5" />}
                label={t("settings.section.appearance.title")}
                badge={`${Math.round(uiScale * 100)}%`}
              />
            </NavGroup>
            <NavGroup label={t("settings.nav.group.security")}>
              <NavItem
                active={section === "masking"}
                onClick={() => setSection("masking")}
                icon={<ShieldCheck className="size-3.5" />}
                label={t("settings.section.masking.title")}
                badge={t("settings.badge.on")}
              />
              <NavItem
                active={section === "automations"}
                onClick={() => setSection("automations")}
                icon={<Clock className="size-3.5" />}
                label={t("settings.section.automations.title")}
              />
              <NavItem
                active={section === "audit"}
                onClick={() => setSection("audit")}
                icon={<ClipboardList className="size-3.5" />}
                label={t("settings.section.audit.title")}
              />
              <NavItem
                active={section === "network"}
                onClick={() => setSection("network")}
                icon={<Globe className="size-3.5" />}
                label={t("settings.section.network.title")}
              />
              <NavItem
                active={section === "runtime"}
                onClick={() => setSection("runtime")}
                icon={<Terminal className="size-3.5" />}
                label={t("settings.section.runtime.title")}
                badge={
                  pi?.mode === "rpc"
                    ? t("settings.badge.ready")
                    : t("settings.badge.blocked")
                }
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
                  fastModelSpec={fastModelSpec}
                  oracleModelSpec={oracleModelSpec}
                  onModel={(connectionId, modelId) => void setDefaultModel(connectionId, modelId)}
                  onBtwModel={(id) => void setBtwModel(id)}
                  onFastModel={(spec) => void setFastModel(spec)}
                  onOracleModel={(spec) => void setOracleModel(spec)}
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
                  title={t("settings.builtin.cardTitle")}
                  description={t("settings.builtin.cardDescription")}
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
                                {localizeBuiltinBadge(t, tool.badge)}
                              </Badge>
                            ) : null}
                          </span>
                        }
                        description={localizeBuiltinDescription(t, tool)}
                        control={
                          <Switch
                            checked={tool.enabled}
                            onCheckedChange={(enabled) => void toggleBuiltinTool(tool.id, enabled)}
                            aria-label={t("settings.builtin.toggleAria", { name: tool.name })}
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
              {section === "automations" ? <SettingsAutomationsSection /> : null}
              {section === "audit" ? <SettingsAuditSection /> : null}
              {section === "network" ? <SettingsSecuritySection /> : null}
              {section === "appearance" ? (
                <AppearanceSection
                  uiScale={uiScale}
                  onChange={(scale) => void setUiScale(scale)}
                  uiLocale={uiLocale}
                  onLocaleChange={(next) => void setUiLocale(next)}
                />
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

const UI_SCALE_PRESETS = [0.9, 1, 1.1, 1.2, 1.3] as const;

const UI_LOCALES: ReadonlyArray<{
  code: Locale;
  labelKey:
    | "settings.appearance.language.en"
    | "settings.appearance.language.ru"
    | "settings.appearance.language.zh-CN"
    | "settings.appearance.language.fr"
    | "settings.appearance.language.de"
    | "settings.appearance.language.es-ES"
    | "settings.appearance.language.es-419";
}> = [
  { code: "en", labelKey: "settings.appearance.language.en" },
  { code: "ru", labelKey: "settings.appearance.language.ru" },
  { code: "zh-CN", labelKey: "settings.appearance.language.zh-CN" },
  { code: "fr", labelKey: "settings.appearance.language.fr" },
  { code: "de", labelKey: "settings.appearance.language.de" },
  { code: "es-ES", labelKey: "settings.appearance.language.es-ES" },
  { code: "es-419", labelKey: "settings.appearance.language.es-419" },
];

function AppearanceSection({
  uiScale,
  onChange,
  uiLocale,
  onLocaleChange,
}: {
  uiScale: number;
  onChange: (scale: number) => void;
  uiLocale: Locale;
  onLocaleChange: (locale: Locale) => void;
}) {
  const { t } = useT();
  const percent = Math.round(uiScale * 100);
  const adjust = (delta: number) => {
    const next = stepUiScale(uiScale, delta);
    if (next !== uiScale) onChange(next);
  };
  const showActivityThinking = useApp((state) => state.showActivityThinking);
  const setShowActivityThinking = useApp((state) => state.setShowActivityThinking);

  return (
    <>
      <Card
        title={t("settings.appearance.language.title")}
        description={t("settings.appearance.language.description")}
        action={<Badge variant="outline" size="xs">{uiLocale.toUpperCase()}</Badge>}
      >
        <div className="space-y-3 py-1">
          <div>
            <div className="text-sm font-medium text-foreground/90">
              {t("settings.appearance.language.rowLabel")}
            </div>
            <div className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">
              {t("settings.appearance.language.rowDescription")}
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {UI_LOCALES.map(({ code, labelKey }) => (
              <Button
                key={code}
                variant={uiLocale === code ? "default" : "outline"}
                size="sm"
                aria-pressed={uiLocale === code}
                onClick={() => onLocaleChange(code)}
              >
                {t(labelKey)}
              </Button>
            ))}
          </div>
        </div>
      </Card>

      <Card
        title={t("settings.appearance.scale.title")}
        description={t("settings.appearance.scale.description")}
        action={<Badge variant="outline" size="xs">{percent}%</Badge>}
      >
        <div className="divide-y divide-border/60">
          <SettingRow
            label={t("settings.appearance.thinking.label")}
            description={t("settings.appearance.thinking.description")}
            control={
              <Switch
                checked={showActivityThinking}
                onCheckedChange={(checked) => setShowActivityThinking(checked)}
                aria-label={t("settings.appearance.thinking.label")}
              />
            }
          />
          <SettingRow
            label={t("settings.appearance.presets.label")}
            description={t("settings.appearance.presets.description")}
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
            label={t("settings.appearance.fineTune.label")}
            description={t("settings.appearance.fineTune.description")}
            control={
              <div className="flex items-center gap-1.5">
                <Button
                  variant="outline"
                  size="icon-sm"
                  onClick={() => adjust(-UI_SCALE_STEP)}
                  disabled={uiScale <= UI_SCALE_MIN}
                  aria-label={t("settings.appearance.zoomOutAria")}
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
                  aria-label={t("settings.appearance.zoomInAria")}
                >
                  +
                </Button>
                <Button variant="ghost" size="sm" onClick={() => onChange(1)}>
                  {t("settings.appearance.reset")}
                </Button>
              </div>
            }
          />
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
  const { t } = useT();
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
      setError(t("settings.skills.duplicateSlugError"));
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
        title={t("settings.skills.cardTitle")}
        description={t("settings.skills.cardDescription")}
        action={
          <div className="flex flex-wrap items-center justify-end gap-1.5">
            <Button variant="outline" size="sm" onClick={() => void importSkill()}>
              {t("settings.skills.import")}
            </Button>
            <Button size="sm" onClick={startCreate}>
              {t("settings.skills.new")}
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
                      {skill.enabled
                        ? t("settings.skills.badgeDefault")
                        : t("settings.skills.badgeDisabled")}
                    </Badge>
                  </div>
                  <p className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">
                    {skill.description || t("settings.skills.noDescription")}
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
                  aria-label={t("settings.skills.toggleAria", { name: skill.name })}
                />
              </div>
              <div className="mt-1.5 flex flex-wrap justify-end gap-1.5">
                <Button variant="ghost" size="sm" onClick={() => startEdit(skill)}>
                  {t("settings.action.edit")}
                </Button>
                <Button variant="ghost" size="sm" onClick={() => startDuplicate(skill)}>
                  {t("settings.skills.duplicate")}
                </Button>
                <InlineConfirmButton
                  onConfirm={() => void remove(skill)}
                  className="inline-flex h-8 items-center rounded px-2.5 text-sm text-destructive hover:bg-destructive/10 hover:text-destructive"
                >
                  {t("settings.action.delete")}
                </InlineConfirmButton>
              </div>
              {duplicateOf === skill.id ? (
                <div className="mt-2 flex flex-wrap items-center gap-1.5 rounded-md border border-border/60 bg-background/40 p-2">
                  <Input
                    value={duplicateSlug}
                    onChange={(event) => setDuplicateSlug(event.target.value)}
                    placeholder={t("settings.skills.duplicateSlugPlaceholder")}
                    aria-label={t("settings.skills.duplicateSlugPlaceholder")}
                    className="h-8 max-w-[15rem] font-mono text-[0.8125rem]"
                  />
                  <Button
                    size="sm"
                    onClick={() => void duplicate(skill)}
                    disabled={duplicateBusy}
                  >
                    {duplicateBusy
                      ? t("settings.skills.creatingCopy")
                      : t("settings.skills.createCopy")}
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => setDuplicateOf(null)}
                    disabled={duplicateBusy}
                  >
                    {t("settings.action.cancel")}
                  </Button>
                </div>
              ) : null}
            </div>
          ))}
          {globalSkills.length === 0 ? (
            <div className="py-6 text-center text-[0.8125rem] text-muted-foreground/60">
              {t("settings.skills.empty")}
            </div>
          ) : null}
        </div>
      </Card>

      <Card
        title={t("settings.templates.cardTitle")}
        description={t("settings.templates.cardDescription")}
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
              {t("settings.templates.open")}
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
              {t("settings.templates.empty")}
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
  const { t, locale } = useT();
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
          setError(t("settings.prompts.invalidSlugError"));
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
      title={t("settings.prompts.cardTitle")}
      description={t("settings.prompts.cardDescription")}
      action={
        <Button size="sm" onClick={startCreate}>
          {t("settings.prompts.new")}
        </Button>
      }
    >
      {form ? (
        <div className="mb-3 rounded-xl border border-primary/25 bg-primary/5 p-3">
          <div className="mb-2 flex items-center justify-between gap-2">
            <span className="text-sm font-medium text-foreground">
              {form.id ? t("settings.prompts.formTitleEdit") : t("settings.prompts.formTitleNew")}
            </span>
            <Button variant="ghost" size="sm" onClick={() => setForm(null)} disabled={busy}>
              {t("settings.action.cancel")}
            </Button>
          </div>
          <div className="space-y-2">
            <div className="grid gap-2 sm:grid-cols-2">
              <div>
                <div className="mb-1 text-sm text-muted-foreground">
                  {t("settings.prompts.nameLabel")}
                </div>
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
                <div className="mb-1 text-sm text-muted-foreground">
                  {t("settings.prompts.descriptionLabel")}
                </div>
                <Input
                  value={form.description}
                  onChange={(event) => setForm({ ...form, description: event.target.value })}
                  placeholder={t("settings.prompts.descriptionPlaceholder")}
                />
              </div>
            </div>
            <div>
              <div className="mb-1 text-sm text-muted-foreground">
                {t("settings.prompts.argHintLabel")}
              </div>
              <Input
                value={form.argumentHint}
                onChange={(event) => setForm({ ...form, argumentHint: event.target.value })}
                placeholder={t("settings.prompts.argHintPlaceholder")}
                className="font-mono"
              />
            </div>
            <div>
              <div className="mb-1 flex items-center justify-between gap-2 text-muted-foreground">
                <span className="text-sm">{t("settings.prompts.bodyLabel")}</span>
                <span className="font-mono text-xs">
                  {formatTokenCount(t, locale, Math.ceil(form.body.length / 4))}
                </span>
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
              {t("settings.action.cancel")}
            </Button>
            <Button size="sm" onClick={() => void submit()} disabled={busy}>
              {busy
                ? t("settings.action.saving")
                : form.id
                  ? t("settings.action.save")
                  : t("settings.action.create")}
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
                  {prompt.description || t("settings.skills.noDescription")}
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
                {t("settings.action.edit")}
              </Button>
              <InlineConfirmButton
                onConfirm={() => void remove(prompt)}
                className="inline-flex h-8 items-center rounded px-2.5 text-sm text-destructive hover:bg-destructive/10 hover:text-destructive"
              >
                {t("settings.action.delete")}
              </InlineConfirmButton>
            </div>
          </div>
        ))}
        {prompts.length === 0 ? (
          <div className="py-6 text-center text-[0.8125rem] text-muted-foreground/60">
            {t("settings.prompts.empty")}
          </div>
        ) : null}
      </div>
    </Card>
  );
}

function RulesSection() {
  const { t, locale } = useT();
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
      title={t("settings.rules.cardTitle")}
      description={t("settings.rules.cardDescription")}
      action={
        <Badge variant={tokens > 0 ? "success" : "muted"} size="xs">
          {t("settings.badge.tokensShort", { count: tokens })}
        </Badge>
      }
    >
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
        <span className="text-[0.8125rem] text-muted-foreground">
          {t("settings.rules.subtitle")}
        </span>
        <span className="shrink-0 font-mono text-xs text-muted-foreground/70">
          {formatTokenCount(t, locale, tokens)} · {formatCharCount(t, locale, draft.length)}
        </span>
      </div>
      <Textarea
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
        placeholder={t("settings.rules.placeholder")}
        rows={14}
        className="font-mono text-[0.8125rem]"
        aria-label={t("settings.rules.aria")}
      />
      <div className="mt-3 flex justify-end gap-1.5 border-t border-border/60 pt-3">
        <Button
          variant="ghost"
          size="sm"
          onClick={() => setDraft(globalRules)}
          disabled={!dirty || saving}
        >
          {t("settings.rules.revert")}
        </Button>
        <Button size="sm" onClick={() => void save()} disabled={!dirty || saving}>
          {saving ? t("settings.action.saving") : t("settings.rules.save")}
        </Button>
      </div>
    </Card>
  );
}

