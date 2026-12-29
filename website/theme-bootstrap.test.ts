import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { describe, expect, it } from "vitest";

const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
const bootstrap = html.match(/<script>\s*([\s\S]*?)\s*<\/script>/)?.[1];

if (!bootstrap) throw new Error("Website theme bootstrap script was not found");

describe("website theme bootstrap", () => {
  it.each([
    ["paper", "paper"],
    ["graphite", "graphite"],
    ["oled", "oled"],
    ["dark", "oled"],
    ["light", "paper"],
    ["unknown", "graphite"],
    [null, "graphite"],
  ])("resolves stored theme %s to %s and persists the canonical ID", (stored, expected) => {
    const writes: Array<[string, string]> = [];
    const classes: string[][] = [];
    const document = {
      documentElement: {
        dataset: {} as Record<string, string>,
        classList: { add: (...names: string[]) => classes.push(names) },
      },
      querySelector: () => null,
    };
    const localStorage = {
      getItem: (key: string) => (key === "md-theme" ? stored : null),
      setItem: (key: string, value: string) => writes.push([key, value]),
    };

    runInNewContext(bootstrap, { document, window: {}, localStorage });

    expect(document.documentElement.dataset.theme).toBe(expected);
    expect(writes).toEqual([["md-theme", expected]]);
    expect(classes).toEqual([["js", "is-loading"]]);
  });
});

const styles = readFileSync(new URL("./landing.css", import.meta.url), "utf8");

describe("landing page headline visibility", () => {
  it("uses solid theme ink rather than transparent background-clipped text", () => {
    for (const selector of [".hero-title", ".chapter-head h2"]) {
      const declarations = styles.split(`${selector}{`)[1].split("}")[0];
      expect(declarations).toContain("color:var(--text)");
    }
    expect(html + styles).not.toMatch(/background-clip:\s*text\b/i);
  });
});
