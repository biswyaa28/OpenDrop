import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import SegmentedControl, { getNextSegmentIndex } from "./SegmentedControl";

const options = [
  { id: "first", label: "First" },
  { id: "middle", label: "Middle" },
  { id: "last", label: "Last" },
] as const;

describe("getNextSegmentIndex", () => {
  it.each([
    ["ArrowLeft", 0, 2],
    ["ArrowRight", 2, 0],
    ["ArrowUp", 1, 0],
    ["ArrowDown", 1, 2],
    ["Home", 2, 0],
    ["End", 0, 2],
  ] as const)("maps %s from %s to %s", (key, currentIndex, expected) => {
    expect(getNextSegmentIndex(key, currentIndex, options.length)).toBe(expected);
  });

  it("ignores unrelated keys and empty option lists", () => {
    expect(getNextSegmentIndex("Enter", 0, options.length)).toBeNull();
    expect(getNextSegmentIndex("ArrowRight", 0, 0)).toBeNull();
  });
});

describe("SegmentedControl", () => {
  it("keeps radio semantics and only the selected radio in the tab order", () => {
    const markup = renderToStaticMarkup(
      createElement(SegmentedControl, {
        options,
        value: "middle",
        onChange: () => undefined,
        ariaLabel: "Test segments",
      }),
    );

    expect(markup).toContain('role="radiogroup" aria-label="Test segments"');
    const radios = markup.match(/<button[^>]*role="radio"[^>]*>/g) ?? [];
    const selectedRadios = radios.filter((radio) =>
      radio.includes('aria-checked="true"'),
    );

    expect(radios).toHaveLength(options.length);
    expect(radios.filter((radio) => radio.includes('tabindex="0"'))).toHaveLength(1);
    expect(selectedRadios).toHaveLength(1);
    expect(selectedRadios[0]).toContain('tabindex="0"');
  });
});
