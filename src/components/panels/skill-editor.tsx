import { X } from "lucide-react";
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input, Textarea } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { isValidSlug, slugify } from "@/lib/skill-slug";
import { useApp } from "@/lib/store";
import type { Skill } from "@/lib/types";

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function SkillEditor({
  open,
  initial,
  scope,
  projectId,
  onClose,
  onSaved,
}: {
  open: boolean;
  initial: Skill | null;
  scope: "global" | "project";
  projectId?: string | null;
  onClose: () => void;
  onSaved: (skill: Skill) => void | Promise<void>;
}) {
  const toggleGlobalSkill = useApp((state) => state.toggleGlobalSkill);
  const toggleProjectSkill = useApp((state) => state.toggleProjectSkill);
  const updateProjectSkill = useApp((state) => state.updateProjectSkill);
  const [name, setName] = useState("");
  const [slug, setSlug] = useState("");
  const [slugTouched, setSlugTouched] = useState(false);
  const [description, setDescription] = useState("");
  const [instructions, setInstructions] = useState("");
  const [defaultEnabled, setDefaultEnabled] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setName(initial?.name ?? "");
    setSlug(initial?.slug ?? "");
    setSlugTouched(false);
    setDescription(initial?.description ?? "");
    setInstructions(initial?.instructions ?? "");
    setDefaultEnabled(true);
    setBusy(false);
    setError(null);
  }, [open, initial]);

  if (!open) return null;

  const editing = initial !== null;
  const tokenEstimate = Math.ceil(instructions.length / 4);

  const submit = async () => {
    const trimmedName = name.trim();
    const trimmedSlug = slug.trim();
    if (!trimmedName) {
      setError("Укажите название скилла.");
      return;
    }
    if (!editing && !isValidSlug(trimmedSlug)) {
      setError(
        "Слаг: 1–64 символа, строчные латинские буквы, цифры и дефис; первый символ — буква или цифра.",
      );
      return;
    }
    if (!editing && scope === "project" && !projectId) {
      setError("Не выбран проект для скилла.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      if (editing) {
        const input = {
          skillId: initial.id,
          name: trimmedName,
          description: description.trim(),
          instructions,
        };
        const saved =
          scope === "project" && projectId
            ? await updateProjectSkill(projectId, input)
            : await api.updateSkill(input);
        await onSaved(saved);
      } else {
        const created = await api.createSkill(
          scope === "global"
            ? {
                scope: "global",
                slug: trimmedSlug,
                name: trimmedName,
                description: description.trim(),
                instructions,
              }
            : {
                scope: "project",
                projectId: projectId ?? "",
                slug: trimmedSlug,
                name: trimmedName,
                description: description.trim(),
                instructions,
              },
        );
        if (defaultEnabled) {
          // Created skills start disabled; the checkbox is the only path that
          // opts the new skill into no-project chats or into its project. A
          // failed toggle must keep the editor open and surface the created row
          // instead of closing silently.
          const toggled =
            scope === "global"
              ? await toggleGlobalSkill(created.id, true)
              : projectId
                ? await toggleProjectSkill(projectId, created.id, true)
                : true;
          if (!toggled) {
            await onSaved(created);
            setError(
              scope === "global"
                ? "Скилл создан, но включить его по умолчанию не удалось. Включите его в списке."
                : "Скилл создан, но включить его в проекте не удалось. Включите его в списке.",
            );
            return;
          }
        }
        await onSaved(created);
      }
      onClose();
    } catch (submitError) {
      setError(messageOf(submitError));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mb-3 rounded-xl border border-primary/25 bg-primary/5 p-3">
      <div className="mb-2 flex items-center justify-between gap-2">
        <span className="text-sm font-medium text-foreground">
          {editing
            ? "Редактировать скилл"
            : scope === "global"
              ? "Новый глобальный скилл"
              : "Новый скилл проекта"}
        </span>
        <Button variant="ghost" size="icon-sm" onClick={onClose} aria-label="Закрыть редактор скилла">
          <X />
        </Button>
      </div>

      <div className="space-y-2">
        <div className="grid gap-2 sm:grid-cols-2">
          <div>
            <div className="mb-1 text-xs text-muted-foreground">Название</div>
            <Input
              value={name}
              onChange={(event) => {
                const next = event.target.value;
                setName(next);
                if (!editing && !slugTouched) setSlug(slugify(next));
              }}
              placeholder="Например, Code review"
              autoFocus
            />
          </div>
          <div>
            <div className="mb-1 text-xs text-muted-foreground">Слаг</div>
            <Input
              value={editing ? (initial?.slug ?? "") : slug}
              readOnly={editing}
              disabled={editing}
              onChange={(event) => {
                setSlugTouched(true);
                setSlug(event.target.value);
              }}
              placeholder="code-review"
              className="font-mono"
            />
            {!editing ? (
              <p className="mt-1 truncate font-mono text-xs text-muted-foreground/60">
                skills/{slug || "…"}/SKILL.md
              </p>
            ) : null}
          </div>
        </div>

        <div>
          <div className="mb-1 text-xs text-muted-foreground">Описание</div>
          <Input
            value={description}
            onChange={(event) => setDescription(event.target.value)}
            placeholder="Одна строка о том, когда применять скилл"
          />
        </div>

        <div>
          <div className="mb-1 flex items-center justify-between gap-2 text-xs text-muted-foreground">
            <span>Инструкции (Markdown)</span>
            <span className="font-mono">{tokenEstimate} токенов</span>
          </div>
          <Textarea
            value={instructions}
            onChange={(event) => setInstructions(event.target.value)}
            placeholder={"# Порядок работы\n\n1. …"}
            rows={8}
            className="font-mono text-sm"
          />
        </div>

        {!editing ? (
          <div className="flex items-center gap-2">
            <Switch
              checked={defaultEnabled}
              onCheckedChange={setDefaultEnabled}
              aria-label={scope === "global" ? "Включён по умолчанию" : "Включить в проекте"}
            />
            <span className="text-xs text-muted-foreground">
              {scope === "global" ? "Включён по умолчанию" : "Включить в проекте"}
            </span>
          </div>
        ) : null}

        {error ? (
          <p className="rounded-md border border-destructive/30 bg-destructive/10 px-2 py-1.5 text-xs leading-relaxed text-destructive">
            {error}
          </p>
        ) : null}
      </div>

      <div className="mt-3 flex justify-end gap-1.5 border-t border-border/50 pt-2">
        <Button variant="ghost" size="sm" onClick={onClose} disabled={busy}>
          Отмена
        </Button>
        <Button size="sm" onClick={() => void submit()} disabled={busy}>
          {busy ? "Сохраняю…" : editing ? "Сохранить" : "Создать"}
        </Button>
      </div>
    </div>
  );
}
