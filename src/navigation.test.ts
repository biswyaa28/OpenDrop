import { describe, expect, it } from "vitest";
import {
  adjacentTabId,
  resolveBackAction,
  resolveSwipeDirection,
  resolveTabId,
  resolveTransferMode,
} from "./navigation";

describe("resolveTabId", () => {
  it.each([
    ["transfer", "transfer"],
    ["activity", "activity"],
    ["clipboard", "clipboard"],
    ["devices", "devices"],
    ["check", "check"],
    ["settings", "settings"],
    ["send", "transfer"],
    ["receive", "transfer"],
    ["studio", "settings"],
    ["unknown", "transfer"],
    [undefined, "transfer"],
  ] as const)("maps %s to %s", (value, expected) => {
    expect(resolveTabId(value)).toBe(expected);
  });
});

describe("adjacentTabId", () => {
  it("steps through the pill order left to right", () => {
    expect(adjacentTabId("transfer", 1)).toBe("activity");
    expect(adjacentTabId("activity", 1)).toBe("clipboard");
    expect(adjacentTabId("clipboard", 1)).toBe("devices");
    expect(adjacentTabId("devices", 1)).toBe("check");
    expect(adjacentTabId("check", 1)).toBe("settings");
  });

  it("steps back in reverse order", () => {
    expect(adjacentTabId("settings", -1)).toBe("check");
    expect(adjacentTabId("check", -1)).toBe("devices");
    expect(adjacentTabId("activity", -1)).toBe("transfer");
  });

  it("clamps at both ends instead of wrapping", () => {
    expect(adjacentTabId("transfer", -1)).toBe("transfer");
    expect(adjacentTabId("settings", 1)).toBe("settings");
  });
});

describe("resolveSwipeDirection", () => {
  it("maps a left swipe to the next section and a right swipe to previous", () => {
    expect(resolveSwipeDirection(-96, 8)).toBe(1);
    expect(resolveSwipeDirection(96, -8)).toBe(-1);
  });

  it("ignores short drags and mostly vertical scrolls", () => {
    expect(resolveSwipeDirection(-20, 0)).toBe(0);
    expect(resolveSwipeDirection(-60, 80)).toBe(0);
    expect(resolveSwipeDirection(0, -120)).toBe(0);
  });
});

describe("resolveTransferMode", () => {
  it.each([
    ["send", undefined, "send"],
    ["receive", undefined, "receive"],
    ["receive", "send", "receive"],
    ["send", "receive", "send"],
    ["invalid", "receive", "receive"],
    [undefined, "receive", "receive"],
    [undefined, "send", "send"],
    [undefined, undefined, "send"],
  ] as const)(
    "resolves saved mode %s and previous tab %s to %s",
    (savedMode, previousTab, expected) => {
      expect(resolveTransferMode(savedMode, previousTab)).toBe(expected);
    },
  );
});


describe("resolveBackAction", () => {
  it.each([
    ["settings", "receive", true, "close-pair"],
    ["activity", "send", false, "transfer"],
    ["transfer", "receive", false, "send"],
    ["transfer", "send", false, "exit"],
  ] as const)(
    "resolves tab %s, mode %s, and pairing %s to %s",
    (tab, mode, pairOpen, expected) => {
      expect(resolveBackAction(tab, mode, pairOpen)).toBe(expected);
    },
  );
});

describe("resolveBackAction with an open settings category", () => {
  it("returns to the settings overview first", () => {
    expect(resolveBackAction("settings", "send", false, true)).toBe("settings-home");
  });

  it("closes pairing before anything else", () => {
    expect(resolveBackAction("settings", "send", true, true)).toBe("close-pair");
  });

  it("ignores the flag on other tabs", () => {
    expect(resolveBackAction("activity", "send", false, true)).toBe("transfer");
  });
});
