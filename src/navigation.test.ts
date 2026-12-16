import { describe, expect, it } from "vitest";
import { resolveBackAction, resolveTabId, resolveTransferMode } from "./navigation";

describe("resolveTabId", () => {
  it.each([
    ["transfer", "transfer"],
    ["activity", "activity"],
    ["clipboard", "clipboard"],
    ["devices", "devices"],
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
