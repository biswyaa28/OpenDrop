import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
  ArrowDownLeft,
  ArrowUpRight,
  Check,
  CircleSlash,
  ClipboardList,
  Copy,
  SlidersHorizontal,
  Trash2,
  TriangleAlert,
} from "lucide-react";
import type { AppSettings, ClipboardEntry } from "../types";
import type { Feedback } from "../utils/feedback";
import { hasAndroidBridge, writeAndroidClipboard } from "../utils/androidBridge";
import { useLiveClipboardSync } from "../utils/liveClipboard";
import { relativeTime, shortEndpoint } from "../utils/format";

interface ClipboardViewProps {
  settings: AppSettings;
  /** Changes when the global refresh (⌘R / header button) asks for a refetch. */
  refreshNonce?: number;
  feedback: Feedback;
  /** Opens Settings on the Clipboard category: sync, scope and history live there. */
  onOpenSettings: () => void;
  onError: (message: string) => void;
}

/** Keep the live list in step with the engine's bounded log. */
const MAX_ROWS = 50;

/**
 * Clipboard sync controls and the recent clips that crossed the network.
 *
 * The list is a view over the engine's in-memory log, so it starts empty after
 * every launch; nothing here is persisted.
 */
export default function ClipboardView({
  settings,
  refreshNonce = 0,
  feedback,
  onOpenSettings,
  onError,
}: ClipboardViewProps) {
  const [entries, setEntries] = useState<ClipboardEntry[]>([]);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  // Read-only here: the sync scope is edited in Settings.
  const liveClipboard = useLiveClipboardSync();

  useEffect(() => {
    let disposed = false;

    void invoke<ClipboardEntry[]>("get_clipboard_history")
      .then((list) => {
        if (disposed) return;
        setEntries(list);
        setLoadError(null);
      })
      .catch((err) => {
        if (!disposed) setLoadError(String(err));
      });

    const pending = Promise.all([
      listen<ClipboardEntry>("clipboard-entry", (event) => {
        if (disposed) return;
        setEntries((prev) =>
          [event.payload, ...prev.filter((item) => item.id !== event.payload.id)].slice(
            0,
            MAX_ROWS,
          ),
        );
      }),
      listen("clipboard-history-cleared", () => {
        if (disposed) return;
        setEntries([]);
        setCopiedId(null);
      }),
      listen<ClipboardEntry[]>("clipboard-history-pruned", (event) => {
        if (disposed) return;
        setEntries(event.payload);
        setCopiedId(null);
      }),
    ]);

    return () => {
      disposed = true;
      void pending.then((unlisteners) => {
        for (const unlisten of unlisteners) unlisten();
      });
    };
  }, [refreshNonce]);

  useEffect(() => {
    if (!copiedId) return;
    const timer = window.setTimeout(() => setCopiedId(null), 2200);
    return () => window.clearTimeout(timer);
  }, [copiedId]);

  async function clearHistory() {
    try {
      await invoke("clear_clipboard_history");
      setEntries([]);
      setCopiedId(null);
      feedback.tap();
    } catch (err) {
      onError(String(err));
    }
  }

  async function copy(entry: ClipboardEntry) {
    try {
      if (hasAndroidBridge()) {
        // Writes through ClipboardManager and records the digest, so the
        // watcher does not push the value straight back to its origin.
        writeAndroidClipboard(entry.text);
      } else {
        await writeText(entry.text);
      }
      setCopiedId(entry.id);
      feedback.tap();
    } catch (err) {
      onError(String(err));
    }
  }

  return (
    <div className="view-stack clipboard-view">
      <section className="m3-card clipboard-status">
        <div className="setting-copy">
          <span className="setting-title">
            {settings.clipboard_sync ? (
              <Check size={15} aria-hidden />
            ) : (
              <CircleSlash size={15} aria-hidden />
            )}
            {settings.clipboard_sync ? "Sync is on" : "Sync is off"}
          </span>
          <span className="setting-hint">
            {settings.clipboard_sync
              ? `Sharing with ${
                  liveClipboard.scope === "all" ? "all discovered devices" : "paired devices"
                }.`
              : "Turn it on to copy here and paste on another device."}
          </span>
        </div>
        <button
          type="button"
          className="m3-button m3-button-tonal"
          onClick={() => {
            feedback.tap();
            onOpenSettings();
          }}
        >
          <SlidersHorizontal size={15} aria-hidden />
          Clipboard settings
        </button>
      </section>

      <section className="m3-card clip-card">
        <div className="section-heading">
          <div>
            <h2>Recent clips</h2>
          </div>
          {entries.length > 0 && (
            <div className="heading-actions">
              <span className="count-pill">{entries.length}</span>
              <button
                type="button"
                className="m3-text-button danger-text"
                onClick={() => void clearHistory()}
              >
                <Trash2 size={13} />
                Clear
              </button>
            </div>
          )}
        </div>

        {loadError ? (
          <div className="history-empty">
            <TriangleAlert size={20} />
            <p>{loadError}</p>
          </div>
        ) : entries.length === 0 ? (
          <div className="history-empty">
            <ClipboardList size={20} />
            <p>No clips yet</p>
          </div>
        ) : (
          <ul className="clip-list">
            {entries.map((entry) => {
              const sent = entry.direction === "sent";
              const copied = copiedId === entry.id;
              return (
                <li key={entry.id} className="clip-row">
                  <span
                    className={`clip-direction ${sent ? "sent" : "received"}`}
                    aria-hidden
                  >
                    {sent ? <ArrowUpRight size={15} /> : <ArrowDownLeft size={15} />}
                  </span>
                  <div className="clip-main">
                    <p className="clip-text" title={entry.text}>
                      {entry.text}
                    </p>
                    <span className="clip-meta">
                      {sent ? "Sent" : "Received"}
                      {entry.peer_id && (
                        <>
                          {" · "}
                          <span className="mono">{shortEndpoint(entry.peer_id)}</span>
                        </>
                      )}
                      {` · ${relativeTime(entry.timestamp)}`}
                    </span>
                  </div>
                  <button
                    type="button"
                    className="m3-icon-button clip-copy"
                    onClick={() => void copy(entry)}
                    aria-label={copied ? "Copied" : "Copy clip"}
                    title={copied ? "Copied" : "Copy clip"}
                  >
                    {copied ? <Check size={15} /> : <Copy size={15} />}
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </section>
    </div>
  );
}
