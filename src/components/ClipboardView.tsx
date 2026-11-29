import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
  ArrowDownLeft,
  ArrowUpRight,
  Check,
  ClipboardList,
  Copy,
  Save,
  Timer,
  Trash2,
  TriangleAlert,
} from "lucide-react";
import type { AppSettings, ClipboardEntry } from "../types";
import type { Feedback } from "../utils/feedback";
import { hasAndroidBridge, writeAndroidClipboard } from "../utils/androidBridge";
import { relativeTime, shortEndpoint } from "../utils/format";
import M3Switch from "./ui/M3Switch";
import SegmentedControl from "./ui/SegmentedControl";

interface ClipboardViewProps {
  settings: AppSettings;
  feedback: Feedback;
  onSave: (patch: Partial<AppSettings>) => void;
  onError: (message: string) => void;
}

/** Keep the live list in step with the engine's bounded log. */
const MAX_ROWS = 50;

/** Hours; `0` disables expiry entirely. */
const RETENTION_OPTIONS: { id: string; label: string }[] = [
  { id: "1", label: "1h" },
  { id: "24", label: "24h" },
  { id: "168", label: "7d" },
  { id: "0", label: "Never" },
];

/**
 * Clipboard sync controls and the recent clips that crossed the network.
 *
 * The list is a view over the engine's in-memory log, so it starts empty after
 * every launch; nothing here is persisted.
 */
export default function ClipboardView({
  settings,
  feedback,
  onSave,
  onError,
}: ClipboardViewProps) {
  const [entries, setEntries] = useState<ClipboardEntry[]>([]);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);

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
  }, []);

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
      <section className="m3-card">
        <div className="section-heading">
          <div>
            <span className="eyebrow">Synced text</span>
            <h1 className="view-title">Clipboard</h1>
            <p className="muted">
              Text mirrored between paired devices over the encrypted control
              channel. Recent clips live in memory unless you keep a history
              below.
            </p>
          </div>
          <span className={`soft-badge ${settings.clipboard_sync ? "is-on" : ""}`}>
            {settings.clipboard_sync ? "Sync on" : "Sync off"}
          </span>
        </div>

        <div className="setting-list">
          <div className="setting-row">
            <span className="setting-icon" aria-hidden>
              <ClipboardList size={16} />
            </span>
            <div className="setting-copy">
              <span className="setting-title">Cross-Device Clipboard Sync</span>
              <span className="setting-description">
                Copy text on one paired device and it lands on the others. Off
                means nothing is read, sent or written.
              </span>
            </div>
            <M3Switch
              checked={settings.clipboard_sync}
              onChange={(value) => onSave({ clipboard_sync: value })}
              label="Cross-Device Clipboard Sync"
            />
          </div>
          <div className="setting-row">
            <span className="setting-icon" aria-hidden>
              <Save size={16} />
            </span>
            <div className="setting-copy">
              <span className="setting-title">Keep Clipboard History</span>
              <span className="setting-description">
                Save recent clips on this device so the list survives a restart.
                Turning this off deletes the saved copy.
              </span>
            </div>
            <M3Switch
              checked={settings.clipboard_history_persist}
              onChange={(value) => onSave({ clipboard_history_persist: value })}
              label="Keep Clipboard History"
            />
          </div>
        </div>

        <div className="control-block">
          <div className="control-label">
            <span className="setting-icon" aria-hidden>
              <Timer size={16} />
            </span>
            <div>
              <strong>Keep Clips For</strong>
              <span>
                {settings.clipboard_history_persist
                  ? "Older clips are dropped from the list and the saved history automatically."
                  : "Older clips are dropped from the list automatically."}
              </span>
            </div>
          </div>
          <SegmentedControl
            options={RETENTION_OPTIONS}
            value={String(settings.clipboard_history_ttl_hours)}
            onChange={(value) =>
              onSave({ clipboard_history_ttl_hours: Number(value) })
            }
            ariaLabel="Clipboard history retention"
          />
        </div>
      </section>

      <section className="m3-card clip-card">
        <div className="section-heading">
          <div>
            <h2>Recent Clips</h2>
            <p className="section-caption">
              Newest first. Copy puts a value back on this device&apos;s
              clipboard.
            </p>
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
            <p>
              {settings.clipboard_sync
                ? "Nothing synced yet. Copy text on a paired device and it shows up here."
                : "Clipboard sync is off. Turn it on to start mirroring text between paired devices."}
            </p>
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
                      {entry.peer_id ? ` · ${shortEndpoint(entry.peer_id)}` : ""}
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
