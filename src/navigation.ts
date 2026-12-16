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
  if (value === "studio") return "settings";
  return "transfer";
}

export function resolveTransferMode(
  savedMode?: string,
  previousTab?: string,
): TransferMode {
  if (savedMode === "send" || savedMode === "receive") return savedMode;
  return previousTab === "receive" ? "receive" : "send";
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
