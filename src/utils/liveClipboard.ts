/**
 * Opt-in live clipboard sync preference.
 *
 * The switch is intentionally *not* part of `settings.json`: Phase 4 stores it
 * in `localStorage` so both views and `App.tsx` share one persisted source of
 * truth without a settings round-trip. The backend is told about changes (and
 * told again on every launch) so the desktop watcher and the Android shell can
 * act on the same values.
 */

import { useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { ClipboardSyncScope } from "../types";

const ENABLED_KEY = "opendrop:live-clipboard-sync";
const SCOPE_KEY = "opendrop:live-clipboard-scope";
const CHANGE_EVENT = "opendrop-live-clipboard-changed";

export interface LiveClipboardConfig {
  /** Default `false`: nothing is captured until the user opts in. */
  enabled: boolean;
  /** Default `"paired"`; `"all"` adds discovered OpenDrop peers. */
  scope: ClipboardSyncScope;
}

const DEFAULT_CONFIG: LiveClipboardConfig = {
  enabled: false,
  scope: "paired",
};

let cached: LiveClipboardConfig | null = null;
const listeners = new Set<() => void>();

function isScope(value: string | null): value is ClipboardSyncScope {
  return value === "paired" || value === "all";
}

function readConfig(): LiveClipboardConfig {
  if (typeof window === "undefined") return DEFAULT_CONFIG;
  try {
    const enabled = window.localStorage.getItem(ENABLED_KEY) === "true";
    const rawScope = window.localStorage.getItem(SCOPE_KEY);
    return {
      enabled,
      scope: isScope(rawScope) ? rawScope : DEFAULT_CONFIG.scope,
    };
  } catch {
    // Private mode / storage denied: keep the opt-in default for this session.
    return DEFAULT_CONFIG;
  }
}

/** Current preference. The object is cached so React snapshots are stable. */
export function getLiveClipboardConfig(): LiveClipboardConfig {
  if (!cached) cached = readConfig();
  return cached;
}

function persist(next: LiveClipboardConfig) {
  cached = next;
  if (typeof window !== "undefined") {
    try {
      window.localStorage.setItem(ENABLED_KEY, next.enabled ? "true" : "false");
      window.localStorage.setItem(SCOPE_KEY, next.scope);
    } catch {
      // Private mode: the in-memory value still applies until the app closes.
    }
    window.dispatchEvent(
      new CustomEvent<LiveClipboardConfig>(CHANGE_EVENT, { detail: next }),
    );
  }
  for (const listener of listeners) listener();
  pushLiveClipboardConfigToBackend(next);
}

/**
 * Mirror the preference into the Rust engine. Before the engine boots (or in a
 * browser preview) the call fails harmlessly; `App.tsx` retries it on mount
 * and whenever the app becomes visible.
 */
export function pushLiveClipboardConfigToBackend(
  config: LiveClipboardConfig = getLiveClipboardConfig(),
): void {
  void invoke<boolean>("set_live_clipboard_sync", {
    enabled: config.enabled,
    scope: config.scope,
  }).catch(() => undefined);
}

export function setLiveClipboardEnabled(enabled: boolean): void {
  const current = getLiveClipboardConfig();
  if (current.enabled === enabled) return;
  persist({ ...current, enabled });
}

export function setLiveClipboardScope(scope: ClipboardSyncScope): void {
  const current = getLiveClipboardConfig();
  if (current.scope === scope) return;
  persist({ ...current, scope });
}

export function subscribeToLiveClipboard(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** React binding shared by StudioView, ClipboardView and App. */
export function useLiveClipboardSync(): LiveClipboardConfig & {
  setEnabled: (enabled: boolean) => void;
  setScope: (scope: ClipboardSyncScope) => void;
} {
  const config = useSyncExternalStore(
    subscribeToLiveClipboard,
    getLiveClipboardConfig,
    getLiveClipboardConfig,
  );
  return {
    ...config,
    setEnabled: setLiveClipboardEnabled,
    setScope: setLiveClipboardScope,
  };
}
