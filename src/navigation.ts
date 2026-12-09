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


export type BackAction = "close-pair" | "transfer" | "send" | "exit";

export function resolveBackAction(
  tab: TabId,
  transferMode: TransferMode,
  pairOpen: boolean,
): BackAction {
  if (pairOpen) return "close-pair";
  if (tab !== "transfer") return "transfer";
  if (transferMode === "receive") return "send";
  return "exit";
}
