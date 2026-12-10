import { create } from "zustand";

/**
 * One desktop context menu for the whole app.
 *
 * Every surface stores *what* was right-clicked and *where*; the single host in
 * `components/layout/context-menu-host.tsx` owns the portal, so two menus can
 * never be open at once and Escape/outside-click close the same one. The item
 * lists live here as plain data so they are testable without a DOM.
 */
export type ContextMenuKind = "project" | "chat" | "message" | "composer";

export type ContextMenuTarget =
  | { kind: "project"; projectId: string; projectName: string }
  | {
      kind: "chat";
      sessionId: string;
      sessionTitle: string;
      pinned: boolean;
      projectId: string | null;
    }
  | { kind: "message"; text: string }
  | { kind: "composer" };

export type ContextMenuPoint = { x: number; y: number };

export type ContextMenuState = {
  target: ContextMenuTarget;
  point: ContextMenuPoint;
} | null;

export type ProjectChoice = { id: string; name: string };

export type MenuItem = {
  id: string;
  label: string;
  danger?: boolean;
  disabled?: boolean;
  separatorBefore?: boolean;
  submenu?: MenuItem[];
};

export type ContextMenuOptions = {
  /** Projects a chat can be moved to; never includes the chat's own project. */
  projects?: ProjectChoice[];
  /** True when the user has a non-empty text selection. */
  hasSelection?: boolean;
};

const MOVE_SUBMENU_PREFIX = "move-to:";

export function projectMenuItems(): MenuItem[] {
  return [
    { id: "new-chat", label: "Новый чат в проекте" },
    { id: "project-settings", label: "Настройки проекта" },
    { id: "rename-project", label: "Переименовать", separatorBefore: true },
    { id: "delete-project", label: "Удалить проект", danger: true },
  ];
}

export function chatMenuItems(
  target: Extract<ContextMenuTarget, { kind: "chat" }>,
  options: ContextMenuOptions = {},
): MenuItem[] {
  const projects = options.projects ?? [];
  const others = projects.filter((project) => project.id !== target.projectId);
  const items: MenuItem[] = [
    { id: "rename-chat", label: "Переименовать" },
    {
      id: target.pinned ? "unpin" : "pin",
      label: target.pinned ? "Открепить" : "Закрепить",
    },
  ];
  if (others.length > 0) {
    items.push({
      id: "move-to",
      label: "Перенести в проект",
      submenu: [
        { id: `${MOVE_SUBMENU_PREFIX}none`, label: "Вне проектов", disabled: !target.projectId },
        ...others.map((project) => ({
          id: `${MOVE_SUBMENU_PREFIX}${project.id}`,
          label: project.name,
        })),
      ],
    });
  }
  items.push({ id: "delete-chat", label: "Удалить чат", danger: true, separatorBefore: true });
  return items;
}

export function messageMenuItems(options: ContextMenuOptions = {}): MenuItem[] {
  const items: MenuItem[] = [{ id: "copy-text", label: "Копировать текст" }];
  if (options.hasSelection) {
    items.push({ id: "copy-selection", label: "Копировать выделенное" });
  }
  return items;
}

export function composerMenuItems(options: ContextMenuOptions = {}): MenuItem[] {
  const hasSelection = options.hasSelection === true;
  return [
    { id: "cut", label: "Вырезать", disabled: !hasSelection },
    { id: "copy", label: "Копировать", disabled: !hasSelection },
    { id: "paste", label: "Вставить" },
    { id: "select-all", label: "Выделить всё", separatorBefore: true },
  ];
}

export function contextMenuItems(
  target: ContextMenuTarget,
  options: ContextMenuOptions = {},
): MenuItem[] {
  switch (target.kind) {
    case "project":
      return projectMenuItems();
    case "chat":
      return chatMenuItems(target, options);
    case "message":
      return messageMenuItems(options);
    case "composer":
      return composerMenuItems(options);
  }
}

/** `move-to:<id>` carries the destination; `move-to:none` means "outside projects". */
export function moveDestination(itemId: string): string | null | undefined {
  if (!itemId.startsWith(MOVE_SUBMENU_PREFIX)) return undefined;
  const value = itemId.slice(MOVE_SUBMENU_PREFIX.length);
  return value === "none" ? null : value;
}

/**
 * The virtual anchor must stay inside the window: a right-click on the last
 * pixel of a row would otherwise position the popup outside the viewport and
 * Radix would have to flip it away from the list it belongs to.
 */
export function clampMenuPoint(
  point: ContextMenuPoint,
  viewport: { width: number; height: number },
  margin = 4,
): ContextMenuPoint {
  const maxX = Math.max(margin, viewport.width - margin);
  const maxY = Math.max(margin, viewport.height - margin);
  return {
    x: Math.min(maxX, Math.max(margin, point.x)),
    y: Math.min(maxY, Math.max(margin, point.y)),
  };
}

type ContextMenuStore = {
  menu: ContextMenuState;
  open: (target: ContextMenuTarget, point: ContextMenuPoint) => void;
  close: () => void;
};

export const useContextMenuStore = create<ContextMenuStore>((set) => ({
  menu: null,
  open: (target, point) => set({ menu: { target, point } }),
  close: () => set({ menu: null }),
}));

/** Opens the menu at the pointer, replacing whatever was open. */
export function openContextMenu(
  target: ContextMenuTarget,
  event: { clientX: number; clientY: number },
): void {
  useContextMenuStore.getState().open(target, { x: event.clientX, y: event.clientY });
}

export function closeContextMenu(): void {
  useContextMenuStore.getState().close();
}
