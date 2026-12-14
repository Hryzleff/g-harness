import { beforeEach, describe, expect, it } from "vitest";
import { setLocale } from "./i18n";
import {
  clampMenuPoint,
  chatMenuItems,
  composerMenuItems,
  contextMenuItems,
  messageMenuItems,
  moveDestination,
  projectMenuItems,
  useContextMenuStore,
} from "./context-menu";

const projects = [
  { id: "p1", name: "Alpha" },
  { id: "p2", name: "Beta" },
];

beforeEach(() => {
  setLocale("en");
  useContextMenuStore.setState({ menu: null });
});

describe("context menu state", () => {
  it("opens with the target and the pointer, and replaces the previous menu", () => {
    useContextMenuStore
      .getState()
      .open({ kind: "project", projectId: "p1", projectName: "Alpha" }, { x: 10, y: 20 });
    expect(useContextMenuStore.getState().menu).toEqual({
      target: { kind: "project", projectId: "p1", projectName: "Alpha" },
      point: { x: 10, y: 20 },
    });

    useContextMenuStore.getState().open({ kind: "composer" }, { x: 300, y: 400 });
    const menu = useContextMenuStore.getState().menu;
    expect(menu?.target.kind).toBe("composer");
    expect(menu?.point).toEqual({ x: 300, y: 400 });
  });

  it("closes back to nothing", () => {
    useContextMenuStore.getState().open({ kind: "composer" }, { x: 1, y: 2 });
    useContextMenuStore.getState().close();
    expect(useContextMenuStore.getState().menu).toBeNull();
  });
});

describe("clampMenuPoint", () => {
  it("keeps the anchor inside the window", () => {
    expect(clampMenuPoint({ x: -20, y: -5 }, { width: 1200, height: 800 })).toEqual({
      x: 4,
      y: 4,
    });
    expect(clampMenuPoint({ x: 5000, y: 5000 }, { width: 1200, height: 800 })).toEqual({
      x: 1196,
      y: 796,
    });
    expect(clampMenuPoint({ x: 640, y: 400 }, { width: 1200, height: 800 })).toEqual({
      x: 640,
      y: 400,
    });
  });
});

describe("menu items", () => {
  it("lists the four project actions in order", () => {
    expect(projectMenuItems().map((item) => item.id)).toEqual([
      "new-chat",
      "project-settings",
      "rename-project",
      "delete-project",
    ]);
    expect(projectMenuItems().at(-1)).toMatchObject({ danger: true });
  });

  it("toggles the pin label and only offers destinations other than the chat's own project", () => {
    const pinned = chatMenuItems(
      { kind: "chat", sessionId: "s1", sessionTitle: "Chat", pinned: true, projectId: "p1" },
      { projects },
    );
    expect(pinned.map((item) => item.id)).toEqual([
      "rename-chat",
      "unpin",
      "export-chat",
      "move-to",
      "delete-chat",
    ]);
    expect(pinned.find((item) => item.id === "unpin")?.label).toBe("Unpin");
    const move = pinned.find((item) => item.id === "move-to");
    expect(move?.submenu?.map((item) => item.id)).toEqual(["move-to:none", "move-to:p2"]);
    // The chat lives in p1, so leaving for "outside projects" is a real move.
    expect(move?.submenu?.[0].disabled).toBe(false);

    const unpinned = chatMenuItems(
      { kind: "chat", sessionId: "s1", sessionTitle: "Chat", pinned: false, projectId: null },
      { projects },
    );
    expect(unpinned.find((item) => item.id === "pin")?.label).toBe("Pin");
    expect(unpinned.find((item) => item.id === "move-to")?.submenu).toHaveLength(3);
    // Already outside every project: "outside" is not a destination.
    expect(unpinned.find((item) => item.id === "move-to")?.submenu?.[0].disabled).toBe(
      true,
    );

    setLocale("ru");
    const pinnedRu = chatMenuItems(
      { kind: "chat", sessionId: "s1", sessionTitle: "Chat", pinned: true, projectId: "p1" },
      { projects },
    );
    expect(pinnedRu.find((item) => item.id === "unpin")?.label).toBe("Открепить");
    const unpinnedRu = chatMenuItems(
      { kind: "chat", sessionId: "s1", sessionTitle: "Chat", pinned: false, projectId: null },
      { projects },
    );
    expect(unpinnedRu.find((item) => item.id === "pin")?.label).toBe("Закрепить");
  });

  it("hides the move submenu when there is nowhere to move to", () => {
    const items = chatMenuItems(
      { kind: "chat", sessionId: "s1", sessionTitle: "Chat", pinned: false, projectId: "p1" },
      { projects: [{ id: "p1", name: "Alpha" }] },
    );
    expect(items.some((item) => item.id === "move-to")).toBe(false);
  });

  it("offers copying the selection only when a selection exists", () => {
    expect(messageMenuItems().map((item) => item.id)).toEqual(["copy-text"]);
    expect(messageMenuItems({ hasSelection: true }).map((item) => item.id)).toEqual([
      "copy-text",
      "copy-selection",
    ]);
  });

  it("disables cut and copy in the composer without a selection", () => {
    const empty = composerMenuItems();
    expect(empty.map((item) => item.id)).toEqual(["cut", "copy", "paste", "select-all"]);
    expect(empty.find((item) => item.id === "cut")?.disabled).toBe(true);
    expect(empty.find((item) => item.id === "copy")?.disabled).toBe(true);
    expect(empty.find((item) => item.id === "paste")?.disabled).toBeUndefined();
    expect(composerMenuItems({ hasSelection: true }).every((item) => !item.disabled)).toBe(true);
  });

  it("routes every kind through the same item list", () => {
    expect(contextMenuItems({ kind: "message", text: "hi" }).length).toBe(1);
    expect(contextMenuItems({ kind: "composer" }).length).toBe(4);
  });
});

describe("moveDestination", () => {
  it("decodes the destination id", () => {
    expect(moveDestination("move-to:p2")).toBe("p2");
    expect(moveDestination("move-to:none")).toBeNull();
    expect(moveDestination("rename-chat")).toBeUndefined();
  });
});
