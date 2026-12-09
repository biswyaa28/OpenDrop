import type { TabId } from "./types";

export type ThemeId = "paper" | "graphite" | "oled";

export interface ThemeOption {
  id: ThemeId;
  name: string;
  tagline: string;
  /** Inline swatch values so the picker renders independently of the live theme. */
  preview: {
    canvas: string;
    surface: string;
    surfaceAlt: string;
    ink: string;
    accent: string;
    accentInk: string;
    border: string;
  };
}

export const THEMES: ThemeOption[] = [
  {
    id: "paper",
    name: "Paper",
    tagline: "Warm matte, zero glare",
    preview: {
      canvas: "#F4F4F4",
      surface: "#EAEAEA",
      surfaceAlt: "#DDDDDD",
      ink: "#141414",
      accent: "#141414",
      accentInk: "#F4F4F4",
      border: "#858585",
    },
  },
  {
    id: "graphite",
    name: "Graphite",
    tagline: "Brushed silver on slate",
    preview: {
      canvas: "#181818",
      surface: "#222222",
      surfaceAlt: "#2E2E2E",
      ink: "#E4E4E4",
      accent: "#E4E4E4",
      accentInk: "#181818",
      border: "#6D6D6D",
    },
  },
  {
    id: "oled",
    name: "OLED",
    tagline: "True black, stark light",
    preview: {
      canvas: "#000000",
      surface: "#111111",
      surfaceAlt: "#1C1C1C",
      ink: "#F5F5F5",
      accent: "#F5F5F5",
      accentInk: "#000000",
      border: "#696969",
    },
  },
];

export const THEME_IDS = THEMES.map((theme) => theme.id);


export interface TabOption {
  id: TabId;
  label: string;
}

export const TABS: TabOption[] = [
  { id: "transfer", label: "Transfer" },
  { id: "activity", label: "Activity" },
  { id: "clipboard", label: "Clipboard" },
  { id: "devices", label: "Devices" },
  { id: "settings", label: "Settings" },
];

const LEGACY_THEME_IDS: Record<string, ThemeId> = {
  "eink-paper": "paper",
  "alabaster-daylight": "paper",
  "silver-halide": "paper",
  "brutalist-contrast": "paper",
  "graphite-studio": "graphite",
  "oled-noir": "oled",
};

export function resolveThemeId(value: string | undefined): ThemeId {
  if (value === "paper" || value === "graphite" || value === "oled") return value;
  return LEGACY_THEME_IDS[value ?? ""] ?? "paper";
}

export function isThemeId(value: string): value is ThemeId {
  return (THEME_IDS as string[]).includes(value);
}

export function isThemeSelected(value: string | undefined, themeId: ThemeId): boolean {
  return resolveThemeId(value) === themeId;
}

export function themeName(value: string): string {
  return THEMES.find((theme) => theme.id === resolveThemeId(value))?.name ?? "Paper";
}

/**
 * Literal hex colors for QR rendering. SVG fill attributes cannot rely on CSS
 * custom properties in every WebView (Android's in particular), so QR codes use
 * the resolved palette of the active theme instead of `var(--…)` strings.
 */
export function qrPalette(value: string): { fg: string; bg: string } {
  const theme = THEMES.find((entry) => entry.id === resolveThemeId(value)) ?? THEMES[0];
  return { fg: theme.preview.ink, bg: theme.preview.surface };
}
