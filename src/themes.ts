import type { TabId } from "./types";

export type ThemeId =
  | "eink-paper"
  | "oled-noir"
  | "graphite-studio"
  | "alabaster-daylight"
  | "silver-halide"
  | "brutalist-contrast";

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
    id: "eink-paper",
    name: "E-Ink Paper",
    tagline: "Warm matte, zero glare",
    preview: {
      canvas: "#F4F3EF",
      surface: "#EAE8E1",
      surfaceAlt: "#DFDDD4",
      ink: "#141413",
      accent: "#141413",
      accentInk: "#F4F3EF",
      border: "#B9B7AC",
    },
  },
  {
    id: "oled-noir",
    name: "Pitch OLED Noir",
    tagline: "True black, stark light",
    preview: {
      canvas: "#000000",
      surface: "#111111",
      surfaceAlt: "#1C1C1C",
      ink: "#F5F5F5",
      accent: "#F5F5F5",
      accentInk: "#000000",
      border: "#2E2E2E",
    },
  },
  {
    id: "graphite-studio",
    name: "Graphite Studio",
    tagline: "Brushed silver on slate",
    preview: {
      canvas: "#18181B",
      surface: "#222226",
      surfaceAlt: "#2E2E34",
      ink: "#E4E4E7",
      accent: "#E4E4E7",
      accentInk: "#18181B",
      border: "#3F3F46",
    },
  },
  {
    id: "alabaster-daylight",
    name: "Alabaster Daylight",
    tagline: "Clean stone and obsidian",
    preview: {
      canvas: "#FAFAFA",
      surface: "#F0F0F0",
      surfaceAlt: "#E4E4E7",
      ink: "#111111",
      accent: "#111111",
      accentInk: "#FAFAFA",
      border: "#D4D4D8",
    },
  },
  {
    id: "silver-halide",
    name: "Silver Halide",
    tagline: "Cool darkroom silver",
    preview: {
      canvas: "#DDE1E5",
      surface: "#CFD5DC",
      surfaceAlt: "#C1C8D1",
      ink: "#1A1D21",
      accent: "#1A1D21",
      accentInk: "#DDE1E5",
      border: "#AAB3BE",
    },
  },
  {
    id: "brutalist-contrast",
    name: "Brutalist Contrast",
    tagline: "Binary black and white",
    preview: {
      canvas: "#FFFFFF",
      surface: "#FFFFFF",
      surfaceAlt: "#FFFFFF",
      ink: "#000000",
      accent: "#000000",
      accentInk: "#FFFFFF",
      border: "#000000",
    },
  },
];

export const THEME_IDS = THEMES.map((theme) => theme.id);

export const SHAPE_OPTIONS = [
  { id: "pill", label: "Expressive Pill" },
  { id: "squircle", label: "Soft Squircle" },
  { id: "sharp", label: "Technical Sharp" },
] as const;

export const SURFACE_OPTIONS = [
  { id: "tonal", label: "Tonal Fill" },
  { id: "outlined", label: "Outlined" },
  { id: "hybrid", label: "Hybrid" },
] as const;

export const FONT_OPTIONS = [
  { id: "sans", label: "Geometric Sans" },
  { id: "mono", label: "Technical Mono" },
] as const;

export interface TabOption {
  id: TabId;
  label: string;
}

export const TABS: TabOption[] = [
  { id: "send", label: "Send" },
  { id: "receive", label: "Receive" },
  { id: "clipboard", label: "Clipboard" },
  { id: "devices", label: "Devices" },
  { id: "studio", label: "Studio" },
];

export function isThemeId(value: string): value is ThemeId {
  return (THEME_IDS as string[]).includes(value);
}

export function themeName(value: string): string {
  return THEMES.find((theme) => theme.id === value)?.name ?? "E-Ink Paper";
}

/**
 * Literal hex colors for QR rendering. SVG fill attributes cannot rely on CSS
 * custom properties in every WebView (Android's in particular), so QR codes use
 * the resolved palette of the active theme instead of `var(--…)` strings.
 */
export function qrPalette(value: string): { fg: string; bg: string } {
  const theme = THEMES.find((entry) => entry.id === value) ?? THEMES[0];
  return { fg: theme.preview.ink, bg: theme.preview.surface };
}
