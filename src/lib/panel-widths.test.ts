import { describe, expect, it } from "vitest";
import {
  CHAT_MIN_WIDTH,
  SIDEBAR_DEFAULT_WIDTH,
  SIDEBAR_MAX_WIDTH,
  SIDEBAR_MIN_WIDTH,
  SIDEBAR_WIDTH_KEY,
  TASK_DRAWER_DEFAULT_WIDTH,
  TASK_DRAWER_MIN_WIDTH,
  TASK_DRAWER_WIDTH_KEY,
  clampSidebarWidth,
  clampTaskDrawerWidth,
  readStoredWidth,
  storeWidth,
  taskDrawerWideWidth,
} from "./panel-widths";

/** A stand-in for `localStorage`: the module never touches the DOM itself. */
function storageOf(values: Record<string, string> = {}): StorageLike & {
  writes: Array<[string, string]>;
} {
  const data = { ...values };
  const writes: Array<[string, string]> = [];
  return {
    writes,
    getItem: (key) => (key in data ? data[key] : null),
    setItem: (key, value) => {
      writes.push([key, value]);
      data[key] = value;
    },
  };
}

type StorageLike = {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
};

describe("sidebar width", () => {
  it("keeps the default inside the allowed range", () => {
    expect(SIDEBAR_DEFAULT_WIDTH).toBe(288);
    expect(clampSidebarWidth(SIDEBAR_DEFAULT_WIDTH, 1_280)).toBe(288);
    expect(SIDEBAR_DEFAULT_WIDTH).toBeGreaterThanOrEqual(SIDEBAR_MIN_WIDTH);
    expect(SIDEBAR_DEFAULT_WIDTH).toBeLessThanOrEqual(SIDEBAR_MAX_WIDTH);
  });

  it("clamps a drag to 220–420 px", () => {
    expect(clampSidebarWidth(100, 1_280)).toBe(220);
    expect(clampSidebarWidth(900, 1_280)).toBe(420);
    expect(clampSidebarWidth(333.4, 1_280)).toBe(333);
  });

  it("gives the chat its 360 px before the sidebar exceeds its share", () => {
    expect(clampSidebarWidth(420, 700)).toBe(340);
    expect(clampSidebarWidth(420, 640)).toBe(280);
    // A window narrower than 580 px cannot honour both floors: the sidebar one wins.
    expect(clampSidebarWidth(420, 500)).toBe(SIDEBAR_MIN_WIDTH);
    expect(CHAT_MIN_WIDTH).toBe(360);
  });
});

describe("task drawer width", () => {
  it("keeps the default and the 360 px floor", () => {
    expect(TASK_DRAWER_DEFAULT_WIDTH).toBe(460);
    expect(clampTaskDrawerWidth(TASK_DRAWER_DEFAULT_WIDTH, 1_280, 288)).toBe(460);
    expect(clampTaskDrawerWidth(120, 1_280, 288)).toBe(TASK_DRAWER_MIN_WIDTH);
  });

  it("stops at 75 vw", () => {
    // Above 2320 px the ratio, not the chat column, is the tighter cap:
    // 3000 - 220 - 360 = 2420 against 0.75 × 3000 = 2250.
    expect(clampTaskDrawerWidth(3_000, 3_000, 220)).toBe(2_250);
  });

  it("never squeezes the chat below 360 px", () => {
    // 1_280 - 288 - 360 = 632, so 900 is capped there.
    expect(clampTaskDrawerWidth(900, 1_280, 288)).toBe(632);
    // No room left at all: the drawer keeps its own floor instead of vanishing.
    expect(clampTaskDrawerWidth(900, 700, 300)).toBe(TASK_DRAWER_MIN_WIDTH);
  });

  it("keeps the expand button inside the same limits", () => {
    expect(taskDrawerWideWidth(1_920, 288)).toBe(672);
    // 1000 - 288 - 360 = 352, which is under the drawer's own 360 px floor.
    expect(taskDrawerWideWidth(1_000, 288)).toBe(TASK_DRAWER_MIN_WIDTH);
    expect(taskDrawerWideWidth(700, 300)).toBe(TASK_DRAWER_MIN_WIDTH);
  });
});

describe("persisted widths", () => {
  it("reads an integer and ignores anything else", () => {
    const storage = storageOf({ [SIDEBAR_WIDTH_KEY]: "352", [TASK_DRAWER_WIDTH_KEY]: "wide" });
    expect(readStoredWidth(storage, SIDEBAR_WIDTH_KEY, SIDEBAR_DEFAULT_WIDTH)).toBe(352);
    expect(readStoredWidth(storage, TASK_DRAWER_WIDTH_KEY, TASK_DRAWER_DEFAULT_WIDTH)).toBe(460);
    expect(readStoredWidth(storageOf(), SIDEBAR_WIDTH_KEY, SIDEBAR_DEFAULT_WIDTH)).toBe(288);
    expect(readStoredWidth(null, SIDEBAR_WIDTH_KEY, SIDEBAR_DEFAULT_WIDTH)).toBe(288);
  });

  it("writes the rounded width back", () => {
    const storage = storageOf();
    storeWidth(storage, SIDEBAR_WIDTH_KEY, 311.6);
    expect(storage.writes).toEqual([[SIDEBAR_WIDTH_KEY, "312"]]);
    expect(readStoredWidth(storage, SIDEBAR_WIDTH_KEY, SIDEBAR_DEFAULT_WIDTH)).toBe(312);
  });
});
