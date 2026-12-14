import {
  ClipboardPaste,
  Copy,
  Download,
  FolderInput,
  Pencil,
  Pin,
  PinOff,
  Plus,
  Scissors,
  Settings2,
  TextSelect,
  Trash2,
} from "lucide-react";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Modal } from "@/components/ui/modal";
import {
  clampMenuPoint,
  contextMenuItems,
  moveDestination,
  useContextMenuStore,
  type MenuItem,
} from "@/lib/context-menu";
import { t, useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import { copyText } from "@/lib/utils";

const ITEM_ICONS: Record<string, ReactNode> = {
  "new-chat": <Plus />,
  "project-settings": <Settings2 />,
  "rename-project": <Pencil />,
  "rename-chat": <Pencil />,
  "delete-project": <Trash2 />,
  "delete-chat": <Trash2 />,
  pin: <Pin />,
  unpin: <PinOff />,
  "export-chat": <Download />,
  "move-to": <FolderInput />,
  "copy-text": <Copy />,
  "copy-selection": <Copy />,
  cut: <Scissors />,
  copy: <Copy />,
  paste: <ClipboardPaste />,
  "select-all": <TextSelect />,
};

type RenameState = { kind: "project" | "chat"; id: string; value: string };
type ConfirmState = { kind: "project" | "chat"; id: string; name: string };

function composerInput(): HTMLTextAreaElement | null {
  return document.getElementById("composer-input") as HTMLTextAreaElement | null;
}

function selectionInComposer(): boolean {
  const element = composerInput();
  if (!element) return false;
  return element.selectionStart !== element.selectionEnd;
}

/** Replaces a range of the draft and puts the caret after the inserted text. */
function replaceComposerRange(start: number, end: number, insert: string): void {
  const element = composerInput();
  if (!element) return;
  const value = element.value.slice(0, start) + insert + element.value.slice(end);
  const caret = start + insert.length;
  useApp.getState().setDraft(value);
  // The textarea is controlled: the caret can only be placed after React has
  // written the new value back.
  requestAnimationFrame(() => {
    element.focus();
    element.setSelectionRange(caret, caret);
  });
}

/**
 * One host for every right-click menu. The trigger is a zero-size anchor at the
 * pointer, so Radix positions (and collision-corrects) the popup exactly like a
 * real desktop menu, while Escape, outside click and Arrow keys come for free.
 */
export function ContextMenuHost() {
  const { t: translate } = useT();
  const menu = useContextMenuStore((state) => state.menu);
  const close = useContextMenuStore((state) => state.close);
  const projects = useApp((state) => state.projects);
  const [rename, setRename] = useState<RenameState | null>(null);
  const [confirm, setConfirm] = useState<ConfirmState | null>(null);

  const target = menu?.target ?? null;
  const point = useMemo(() => {
    if (!menu) return { x: 0, y: 0 };
    return clampMenuPoint(menu.point, {
      width: window.innerWidth,
      height: window.innerHeight,
    });
  }, [menu]);

  // Captured at open time: pressing a menu item would clear the selection.
  const selectionText = useMemo(
    () => (target ? (window.getSelection()?.toString() ?? "") : ""),
    [target],
  );

  const options = useMemo(
    () => ({
      projects: projects.map((project) => ({ id: project.id, name: project.name })),
      hasSelection:
        target?.kind === "composer" ? selectionInComposer() : selectionText.length > 0,
    }),
    [target, projects, selectionText],
  );

  const items = target ? contextMenuItems(target, options) : [];
  // Remounting per open is deliberate: Radix measures the anchor once, and a
  // second right-click elsewhere must move the menu instead of reusing the
  // first position.
  const menuKey = menu ? `${menu.target.kind}:${menu.point.x}:${menu.point.y}` : "closed";

  const submitRename = () => {
    const state = rename;
    if (!state) return;
    const value = state.value.trim();
    if (!value) return;
    const store = useApp.getState();
    void (state.kind === "project"
      ? store.renameProject(state.id, value)
      : store.renameSession(state.id, value)
    ).then((saved) => {
      if (saved) setRename(null);
    });
  };

  const runItem = async (item: MenuItem) => {
    if (!target || item.disabled) return;
    const destination = moveDestination(item.id);
    const store = useApp.getState();
    switch (target.kind) {
      case "project":
        if (item.id === "new-chat") await store.newChatInProject(target.projectId);
        if (item.id === "project-settings") await store.openProjectSettings(target.projectId);
        if (item.id === "rename-project") {
          setRename({ kind: "project", id: target.projectId, value: target.projectName });
        }
        if (item.id === "delete-project") {
          setConfirm({ kind: "project", id: target.projectId, name: target.projectName });
        }
        return;
      case "chat":
        if (item.id === "rename-chat") {
          setRename({ kind: "chat", id: target.sessionId, value: target.sessionTitle });
        }
        if (item.id === "pin" || item.id === "unpin") await store.togglePin(target.sessionId);
        if (item.id === "export-chat") store.openExportChat(target.sessionId);
        if (item.id === "delete-chat") {
          setConfirm({ kind: "chat", id: target.sessionId, name: target.sessionTitle });
        }
        if (destination !== undefined) await store.moveSession(target.sessionId, destination);
        return;
      case "message": {
        const value = item.id === "copy-selection" ? selectionText : target.text;
        if (!value) {
          toast.error(translate("contextMenu.nothingToCopy"), {
            description: translate("contextMenu.selectMessageText"),
          });
          return;
        }
        const ok = await copyText(value);
        if (!ok) toast.error(translate("contextMenu.copyFailed"));
        return;
      }
      case "composer":
        await runComposerItem(item.id);
        return;
    }
  };

  return (
    <>
      <DropdownMenu
        key={menuKey}
        open={menu !== null}
        onOpenChange={(open) => (open ? undefined : close())}
      >
        <DropdownMenuTrigger asChild>
          <span
            aria-hidden="true"
            data-testid="context-menu-anchor"
            style={{
              position: "fixed",
              left: `${point.x}px`,
              top: `${point.y}px`,
              width: 0,
              height: 0,
              pointerEvents: "none",
            }}
          />
        </DropdownMenuTrigger>
        <DropdownMenuContent
          align="start"
          side="bottom"
          sideOffset={2}
          className="w-[15.5rem]"
          onCloseAutoFocus={(event) => event.preventDefault()}
        >
          {items.map((item) => (
            <div key={item.id}>
              {item.separatorBefore ? <DropdownMenuSeparator /> : null}
              <ContextMenuItem item={item} onRun={runItem} />
            </div>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>

      <Modal
        open={rename !== null}
        onOpenChange={(open) => {
          if (!open) setRename(null);
        }}
        title={
          rename?.kind === "project"
            ? translate("contextMenu.renameProjectTitle")
            : translate("contextMenu.renameChatTitle")
        }
        description={
          rename?.kind === "project"
            ? translate("contextMenu.renameProjectDescription")
            : translate("contextMenu.renameChatDescription")
        }
        footer={
          <>
            <Button variant="ghost" size="sm" onClick={() => setRename(null)}>
              {translate("common.cancel")}
            </Button>
            <Button size="sm" onClick={submitRename}>
              {translate("common.save")}
            </Button>
          </>
        }
      >
        <RenameInput state={rename} onChange={setRename} onSubmit={submitRename} />
      </Modal>

      <Modal
        open={confirm !== null}
        onOpenChange={(open) => {
          if (!open) setConfirm(null);
        }}
        title={
          confirm?.kind === "project"
            ? translate("contextMenu.deleteProjectTitle")
            : translate("contextMenu.deleteChatTitle")
        }
        description={
          confirm?.kind === "project"
            ? translate("contextMenu.deleteProjectDescription", { name: confirm.name })
            : translate("contextMenu.deleteChatDescription", { name: confirm?.name ?? "" })
        }
        footer={
          <>
            <Button variant="ghost" size="sm" onClick={() => setConfirm(null)}>
              {translate("common.cancel")}
            </Button>
            <Button
              variant="destructive"
              size="sm"
              onClick={() => {
                const state = confirm;
                if (!state) return;
                const store = useApp.getState();
                void (state.kind === "project"
                  ? store.deleteProject(state.id)
                  : store.removeSession(state.id)
                ).then(() => setConfirm(null));
              }}
            >
              {translate("common.delete")}
            </Button>
          </>
        }
      />
    </>
  );
}

function ContextMenuItem({
  item,
  onRun,
}: {
  item: MenuItem;
  onRun: (item: MenuItem) => Promise<void>;
}) {
  const icon = ITEM_ICONS[item.id] ?? null;
  if (item.submenu) {
    return (
      <DropdownMenuSub>
        <DropdownMenuSubTrigger
          disabled={item.disabled}
          className="flex cursor-default select-none items-center gap-2 rounded-md px-2 py-1.5 text-[0.8125rem] outline-none data-[state=open]:bg-accent focus:bg-accent [&_svg]:size-3.5 [&_svg]:text-muted-foreground"
        >
          {icon}
          {item.label}
        </DropdownMenuSubTrigger>
        <DropdownMenuSubContent className="min-w-[12.5rem] rounded-lg border border-border bg-popover p-1 shadow-xl">
          {item.submenu.map((child) => (
            <DropdownMenuItem
              key={child.id}
              disabled={child.disabled}
              onSelect={() => void onRun(child)}
            >
              <span className="truncate">{child.label}</span>
            </DropdownMenuItem>
          ))}
        </DropdownMenuSubContent>
      </DropdownMenuSub>
    );
  }
  return (
    <DropdownMenuItem
      disabled={item.disabled}
      onSelect={() => void onRun(item)}
      className={
        item.danger ? "text-destructive focus:text-destructive [&_svg]:text-destructive" : undefined
      }
    >
      {icon}
      <span className="truncate">{item.label}</span>
    </DropdownMenuItem>
  );
}

function RenameInput({
  state,
  onChange,
  onSubmit,
}: {
  state: RenameState | null;
  onChange: (state: RenameState | null) => void;
  onSubmit: () => void;
}) {
  const { t: translate } = useT();
  useEffect(() => {
    // The dialog mounts with an empty field; focusing it once is enough.
    const timer = window.setTimeout(() => {
      const input = document.querySelector<HTMLInputElement>("[data-rename-input]");
      input?.focus();
      input?.select();
    }, 0);
    return () => window.clearTimeout(timer);
  }, [state?.id]);

  if (!state) return null;
  return (
    <Input
      data-rename-input
      value={state.value}
      onChange={(event) => onChange({ ...state, value: event.target.value })}
      onKeyDown={(event) => {
        if (event.key === "Enter") {
          event.preventDefault();
          onSubmit();
        }
      }}
      aria-label={translate("contextMenu.newNameAria")}
      className="h-9"
    />
  );
}

async function runComposerItem(id: string): Promise<void> {
  const element = composerInput();
  if (!element) return;
  const start = element.selectionStart;
  const end = element.selectionEnd;
  switch (id) {
    case "select-all":
      element.focus();
      element.select();
      return;
    case "copy": {
      const ok = await copyText(element.value.slice(start, end));
      if (!ok) toast.error(t("contextMenu.copyFailed"));
      return;
    }
    case "cut": {
      const ok = await copyText(element.value.slice(start, end));
      if (!ok) {
        toast.error(t("contextMenu.cutFailed"));
        return;
      }
      replaceComposerRange(start, end, "");
      return;
    }
    case "paste": {
      let text: string;
      try {
        text = await navigator.clipboard.readText();
      } catch (error) {
        // Never insert a guessed value: the webview refused the clipboard.
        toast.error(t("contextMenu.pasteUnavailable"), {
          description: error instanceof Error ? error.message : String(error),
        });
        return;
      }
      if (!text) return;
      replaceComposerRange(start, end, text);
      return;
    }
    default:
      return;
  }
}
