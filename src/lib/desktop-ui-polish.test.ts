import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

function source(relative: string): string {
  return readFileSync(fileURLToPath(new URL(relative, import.meta.url)), "utf8").replace(
    /\r\n/g,
    "\n",
  );
}

const composer = source("../components/chat/composer.tsx");
const sidebar = source("../components/sidebar/sidebar.tsx");
const app = source("../App.tsx");
const titlebar = source("../components/layout/titlebar.tsx");
const contextHost = source("../components/layout/context-menu-host.tsx");
const messageItem = source("../components/chat/message-item.tsx");
const connections = source("../components/panels/model-connections-editor.tsx");
const tauriConfig = JSON.parse(source("../../src-tauri/tauri.conf.json")) as {
  app: { windows: Array<Record<string, unknown>> };
};
const capabilities = JSON.parse(source("../../src-tauri/capabilities/default.json")) as {
  permissions: string[];
};
const buildRs = source("../../src-tauri/build.rs");

describe("composer is one row, not a pile of pills", () => {
  it("renders the thinking level once, without the old `Thinking:` label or badge duplicate", () => {
    expect(composer).not.toContain("Thinking:");
    // The old model trigger carried an uppercase badge with the level next to a
    // second `Thinking: xhigh` control.
    expect(composer).not.toMatch(/Badge[\s\S]{0,160}\{thinkingLevel\}/);
    // The level is *shown* once (icon + number pill); the other mentions are
    // the control's own aria-label and title.
    expect(composer.match(/>\{thinkingLevel\}</g)?.length).toBe(1);
  });

  it("folds MCP and skills into one tools popover", () => {
    expect(composer).toContain("activeToolCount(activeMcp.length, enabledSkillCount)");
    expect(composer).toContain("{activeTools}");
    expect(composer).toContain('data-testid="composer-skills-count"');
    expect(composer).not.toContain("visiblePills");
    expect(composer).not.toContain("hiddenPills");
  });

  it("keeps the context pill to a single number and drops the hint under a live chat", () => {
    expect(composer).toContain("<ContextUsage");
    expect(composer).toMatch(/\{!activeSessionId && !draft\.trim\(\) \?/);
  });

  it("opens its own context menu instead of the webview one", () => {
    expect(composer).toContain("data-custom-context-menu");
    expect(composer).toContain('openContextMenu({ kind: "composer" }, event)');
  });

  it("picks models through the shared row model, not an inline copy", () => {
    expect(composer).toContain("modelGroups(modelConnections, modelSearch, activeTarget)");
    expect(composer).toContain("<ModelRow");
    expect(composer).toContain("option.isActive ? <Check");
  });
});

describe("sidebar is brand, search, new chat, chats, tools, profile", () => {
  it("no longer shows the connection card or the templates entry", () => {
    expect(sidebar).not.toContain("ModelSwitcher");
    expect(sidebar).not.toContain("Подключение");
    expect(sidebar).not.toContain("Шаблоны задач");
  });

  it("offers a new chat and the settings on every project row", () => {
    expect(sidebar).toContain('aria-label={t("sidebar.newChatInProjectAria", { name: project.name })}');
    expect(sidebar).toContain('aria-label={t("sidebar.projectSettingsAria", { name: project.name })}');
    expect(sidebar).toContain('openContextMenu(\n          { kind: "project"');
    expect(sidebar).toContain('kind: "chat",');
  });
});

describe("frameless window", () => {
  it("turns the system strip off in the window config", () => {
    const main = tauriConfig.app.windows[0];
    expect(main.decorations).toBe(false);
    expect(main.titleBarStyle).toBeUndefined();
  });

  it("grants exactly the window commands the custom controls call", () => {
    for (const permission of [
      "core:window:allow-minimize",
      "core:window:allow-toggle-maximize",
      "core:window:allow-close",
      "core:window:allow-start-dragging",
    ]) {
      expect(capabilities.permissions).toContain(permission);
    }
  });

  it("declares the brand icon as a build input so the exe stops embedding the old one", () => {
    expect(buildRs).toContain("cargo:rerun-if-changed=icons/icon.ico");
  });

  it("has a drag region and the three window controls", () => {
    expect(titlebar).toContain('data-tauri-drag-region="deep"');
    expect(titlebar).toContain('aria-label={t("titlebar.minimizeWindow")}');
    expect(titlebar).toContain('aria-label={t("titlebar.closeWindow")}');
    expect(titlebar).toContain("window.toggleMaximize()");
  });
});

describe("desktop context menus", () => {
  it("suppresses the WebView2 menu everywhere except plain fields", () => {
    expect(app).toContain('document.addEventListener("contextmenu", handler)');
    expect(app).toContain('closest<HTMLElement>("input, textarea, [contenteditable=\'true\']")');
    expect(app).toContain("<ContextMenuHost />");
    expect(app).toContain("<TitleBar />");
  });

  it("renders every menu kind from the same host", () => {
    expect(contextHost).toContain("contextMenuItems(target, options)");
    expect(contextHost).toContain('translate("contextMenu.renameProjectTitle")');
    expect(contextHost).toContain("moveDestination(item.id)");
    // A second right-click elsewhere must move the menu, not reuse its anchor.
    expect(contextHost).toContain("key={menuKey}");
  });

  it("keeps the text selection alive for the message menu", () => {
    expect(contextHost).toContain("const selectionText = useMemo");
    expect(contextHost).toContain('item.id === "copy-selection" ? selectionText : target.text');
  });

  it("lets a message be copied by right-click", () => {
    expect(messageItem).toContain('openContextMenu({ kind: "message", text: renderedContent }, event)');
    expect(messageItem).toContain('openContextMenu({ kind: "message", text: content }, event)');
  });
});

describe("provider marks on the integrations screen", () => {
  it("uses the shared provider icon set on the cards and the connection list", () => {
    expect(connections).toContain("ProviderIcon");
    expect(connections).toContain("resolveProviderIcon(connection.provider, connection.name)");
    expect(connections).toContain("resolveProviderIcon(preset.id, preset.label)");
  });
});
