import { describe, expect, it } from "vitest";
import { isThemeSelected, resolveThemeId } from "./themes";

describe("resolveThemeId", () => {
  it.each([
    ["paper", "paper"],
    ["graphite", "graphite"],
    ["oled", "oled"],
    ["eink-paper", "paper"],
    ["alabaster-daylight", "paper"],
    ["silver-halide", "paper"],
    ["brutalist-contrast", "paper"],
    ["graphite-studio", "graphite"],
    ["oled-noir", "oled"],
    ["unknown-theme", "paper"],
    [undefined, "paper"],
  ] as const)("maps %s to %s", (input, expected) => {
    expect(resolveThemeId(input)).toBe(expected);
  });
});

describe("isThemeSelected", () => {
  it.each([
    ["eink-paper", "paper", true],
    ["oled-noir", "oled", true],
    ["eink-paper", "oled", false],
  ] as const)("maps %s against %s as %s", (value, themeId, expected) => {
    expect(isThemeSelected(value, themeId)).toBe(expected);
  });
});
