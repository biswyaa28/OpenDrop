import type { TabId } from "./types";

export type TransferMode = "send" | "receive";

const TAB_IDS: TabId[] = [
  "transfer",
  "activity",
  "clipboard",
  "devices",
  "settings",
];

export function resolveTabId(value?: string): TabId {
  if (value && (TAB_IDS as string[]).includes(value)) return value as TabId;
  if (value === "studio" || value === "check") return "settings";
  return "transfer";
}

export function resolveTransferMode(
  savedMode?: string,
  previousTab?: string,
): TransferMode {
  if (savedMode === "send" || savedMode === "receive") return savedMode;
  return previousTab === "receive" ? "receive" : "send";
}


/** The tab one step away in the bottom-pill / swipe order, clamped at the ends. */
export function adjacentTabId(current: TabId, direction: -1 | 1): TabId {
  const index = TAB_IDS.indexOf(current);
  const next = Math.min(
    TAB_IDS.length - 1,
    Math.max(0, index + direction),
  );
  return TAB_IDS[next];
}

/**
 * Classify a horizontal touch gesture.
 *
 * Returns `1` for a left swipe (next section), `-1` for a right swipe
 * (previous section), and `0` when the gesture is too short or mostly vertical
 * so a normal scroll never changes tabs.
 */
export function resolveSwipeDirection(
  dx: number,
  dy: number,
  threshold = 56,
): -1 | 0 | 1 {
  if (Math.abs(dx) < threshold) return 0;
  if (Math.abs(dx) <= Math.abs(dy) * 1.2) return 0;
  return dx < 0 ? 1 : -1;
}

export type BackAction =
  | "close-pair"
  | "settings-home"
  | "transfer"
  | "send"
  | "exit";

export function resolveBackAction(
  tab: TabId,
  transferMode: TransferMode,
  pairOpen: boolean,
  settingsCategoryOpen = false,
): BackAction {
  if (pairOpen) return "close-pair";
  // A settings category unwinds to the settings overview before leaving.
  if (tab === "settings" && settingsCategoryOpen) return "settings-home";
  if (tab !== "transfer") return "transfer";
  if (transferMode === "receive") return "send";
  return "exit";
}
