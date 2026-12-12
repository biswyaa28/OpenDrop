/**
 * Live clipboard capture preference.
 *
 * This store is a *mirror* of `AppSettings::clipboard_sync`, not a separate
 * option. Clipboard sync is one user-facing switch that does both jobs: it
 * accepts clips sent by a peer and it captures local copies automatically
 * while the app is in the foreground. `App.tsx` reconciles this store from
 * `settings.clipboard_sync`, so localStorage is only a cache that lets the
 * watcher and the Android shell start before `get_settings` resolves.
 *
 * Nothing is captured while the switch is off.
 */

import { useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { ClipboardSyncScope } from "../types";

const ENABLED_KEY = "opendrop:live-clipboard-sync";
const SCOPE_KEY = "opendrop:live-clipboard-scope";
const CHANGE_EVENT = "opendrop-live-clipboard-changed";

export interface LiveClipboardConfig {
  /** Mirrors `settings.clipboard_sync`; `false` until settings load. */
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
