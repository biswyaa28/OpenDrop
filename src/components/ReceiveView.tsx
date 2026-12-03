import { useMemo, useState } from "react";
import { QRCodeSVG } from "qrcode.react";
import {
  ArrowDownLeft,
  ArrowUpRight,
  Bell,
  BellOff,
  Check,
  Copy,
  FolderOpen,
  History,
  Loader2,
  Search,
  Trash2,
} from "lucide-react";
import type { Identity, PhoneNotification, TransferRecord } from "../types";
import { formatBytes, osLabel, relativeTime } from "../utils/format";
import { pairingUri } from "../utils/pairing";
import { useLocalAddrs } from "../utils/useLocalAddrs";
import { qrPalette } from "../themes";
import { openSavedPath, revealSavedPath } from "../utils/open";
import type { Feedback } from "../utils/feedback";
import NewtonsCradle from "./ui/NewtonsCradle";

type HistoryFilter = "all" | "received" | "sent" | "failed";

const FILTERS: Array<{ id: HistoryFilter; label: string }> = [
  { id: "all", label: "All" },
  { id: "received", label: "Received" },
  { id: "sent", label: "Sent" },
  { id: "failed", label: "Failed" },
];

interface ReceiveViewProps {
  identity: Identity | null;
  /** Active theme id, resolved to literal QR colors. */
  theme: string;
  history: TransferRecord[];
  historyLoading: boolean;
  clearingHistory: boolean;
  feedback: Feedback;
  phoneNotifications: PhoneNotification[];
  mutedNotificationApps: string[];
  onClearNotifications: () => void;
  onMuteApp: (packageName: string) => void;
  onUnmuteApp: (packageName: string) => void;
  onClearHistory: () => void;
  onError: (message: string) => void;
}

function statusLabel(record: TransferRecord): string {
  if (record.status === "completed") {
    return record.direction === "receive" ? "Received" : "Sent";
  }
  if (record.status === "declined") return "Declined";
  if (record.status === "cancelled") return "Cancelled";
  return "Failed";
}

/** Two-letter monogram for the notification's app badge. */
function appInitials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return "?";
  if (words.length === 1) return words[0].slice(0, 2).toUpperCase();
  return `${words[0][0]}${words[1][0]}`.toUpperCase();
}

export default function ReceiveView({
  identity,
  theme,
  history,
  historyLoading,
  clearingHistory,
  feedback,
  phoneNotifications,
  mutedNotificationApps,
  onClearNotifications,
  onMuteApp,
  onUnmuteApp,
  onClearHistory,
  onError,
}: ReceiveViewProps) {
  const [copied, setCopied] = useState(false);
  const [openingId, setOpeningId] = useState<string | null>(null);
  const [copiedPathId, setCopiedPathId] = useState<string | null>(null);
  const [copiedNotificationId, setCopiedNotificationId] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<HistoryFilter>("all");

  const localAddrs = useLocalAddrs();
  const uri = identity
    ? pairingUri(identity.endpoint_id, identity.device_name, identity.os, localAddrs)
    : "";
  // SVG fills need literal hex values; CSS variables do not resolve reliably
  // in Android's WebView, which would leave the QR blank or unstyled.
  const qr = qrPalette(theme);

  async function copyEndpointId() {
    if (!identity) return;
    try {
      await navigator.clipboard.writeText(identity.endpoint_id);
      setCopied(true);
      feedback.success();
      window.setTimeout(() => setCopied(false), 1800);
    } catch (err) {
      onError(`Could not copy the endpoint ID: ${String(err)}`);
    }
  }

  // Search covers everything a user might remember: who sent it, the file
  // name inside a collection, and the snippet text. Both that haystack and the
  // per-row name summary walk every item of every record, and an active
  // transfer repaints this view several times a second. Build them once per
  // history change instead of on every render, so a folder with thousands of
  // files costs nothing while a transfer is running.
  const rows = useMemo(
    () =>
      history.map((record) => ({
        record,
        haystack: [
          record.peer_name,
          record.preview ?? "",
          ...record.items.map((item) => item.relative_path),
        ]
          .join(" ")
          .toLowerCase(),
        itemTitle: record.items.map((item) => item.relative_path).join("\n"),
        itemNames: record.items
          .slice(0, 2)
          .map((item) => item.relative_path.split("/").pop())
          .filter(Boolean)
          .join(", "),
        extraItems: Math.max(record.items.length - 2, 0),
      })),
    [history],
  );

  const needle = query.trim().toLowerCase();
  const visible = rows.filter(({ record, haystack }) => {
    if (filter === "received" && record.direction !== "receive") return false;
    if (filter === "sent" && record.direction !== "send") return false;
    if (filter === "failed" && record.status === "completed") return false;
    if (!needle) return true;

    return haystack.includes(needle);
  });

  async function copyRecordPath(record: TransferRecord) {
    if (!record.saved_path) return;
    try {
      await navigator.clipboard.writeText(record.saved_path);
      setCopiedPathId(record.transfer_id);
      feedback.tap();
      window.setTimeout(() => {
        setCopiedPathId((current) =>
          current === record.transfer_id ? null : current,
        );
      }, 1600);
    } catch (err) {
      onError(`Could not copy the path: ${String(err)}`);
    }
  }

  // OTPs and links are the main reason to mirror a notification; one click
  // puts the message body (or the title when the body is empty) on the
  // clipboard that is shared with the paired devices.
  async function copyNotification(notification: PhoneNotification) {
    const text = notification.text.trim() || notification.title.trim();
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      setCopiedNotificationId(notification.id);
      feedback.success();
      window.setTimeout(() => {
        setCopiedNotificationId((current) =>
          current === notification.id ? null : current,
        );
      }, 1600);
    } catch (err) {
      onError(`Could not copy the notification: ${String(err)}`);
    }
  }

  const mutedApps = new Set(mutedNotificationApps);
  const visibleNotifications = phoneNotifications.filter(
    (notification) => !mutedApps.has(notification.package_name),
  );

  async function openRecord(record: TransferRecord, reveal: boolean) {
    if (!record.saved_path) return;
    setOpeningId(record.transfer_id);
    try {
      if (reveal) await revealSavedPath(record.saved_path);
      else await openSavedPath(record.saved_path);
      feedback.tap();
    } catch (err) {
      onError(String(err));
    } finally {
      setOpeningId(null);
    }
  }

  return (
    <div className="view-stack receive-view">
      <section className="m3-card identity-card">
        <div className="identity-card-head">
          <div className="heading-with-icon">
            <ArrowDownLeft size={18} aria-hidden />
            <h2>Receive</h2>
          </div>
          <span className="live-tag">
            <span aria-hidden />
            READY
          </span>
        </div>

        <div className="qr-frame" aria-label="OpenDrop pairing QR code">
          {identity ? (
            <QRCodeSVG
              value={uri}
              size={216}
              bgColor={qr.bg}
              fgColor={qr.fg}
              level="M"
              marginSize={2}
              title={`Pair with ${identity.device_name}`}
              className="qr-code"
            />
          ) : (
            <span className="qr-skeleton" aria-label="Generating QR code" />
          )}
        </div>

        <div className="identity-details">
          <span className="identity-name" title={identity?.device_name}>
            {identity?.device_name ?? "Connecting…"}
          </span>
          <span className="identity-os">
            {identity ? osLabel(identity.os) : "—"}
          </span>
          <code className="endpoint-code" title={identity?.endpoint_id}>
            {identity?.endpoint_id ?? "…"}
          </code>
        </div>

        <button
          type="button"
          className={`m3-button copy-endpoint ${copied ? "is-copied" : "m3-button-filled"}`}
          onClick={() => void copyEndpointId()}
          disabled={!identity}
        >
          {copied ? <Check size={16} /> : <Copy size={16} />}
          {copied ? "Copied" : "Copy ID"}
        </button>
      </section>

      <div className="receive-feed-column">
        <section className="m3-card phone-feed-card">
          <div className="section-heading">
            <div className="heading-with-icon">
              <Bell size={17} />
              <h2>Notifications</h2>
            </div>
            {visibleNotifications.length > 0 && (
              <button
                type="button"
                className="m3-text-button danger-text"
                onClick={onClearNotifications}
              >
                <Trash2 size={13} />
                Clear All
              </button>
            )}
          </div>

          {visibleNotifications.length === 0 ? (
            <div className="history-empty">
              <Bell size={20} />
              <strong>No mirrored notifications</strong>
              <p>Messages and OTPs from paired Android phones appear here.</p>
            </div>
          ) : (
            <ul className="phone-feed-list">
              {visibleNotifications.map((notification) => {
                const copiedNotification =
                  copiedNotificationId === notification.id;
                return (
                  <li className="phone-feed-row" key={notification.id}>
                    <span className="phone-app-badge" aria-hidden>
                      {appInitials(notification.app_name)}
                    </span>
                    <div className="phone-feed-main">
                      <div className="phone-feed-title">
                        <strong title={notification.app_name}>
                          {notification.app_name}
                        </strong>
                        <span className="phone-feed-time">
                          {relativeTime(notification.timestamp)}
                        </span>
                      </div>
                      {notification.title && (
                        <span
                          className="phone-feed-subject"
                          title={notification.title}
                        >
                          {notification.title}
                        </span>
                      )}
                      {notification.text && (
                        <span className="phone-feed-text">
                          {notification.text}
                        </span>
                      )}
                    </div>
                    <div className="phone-feed-actions">
                      <button
                        type="button"
                        className="m3-icon-button"
                        onClick={() => void copyNotification(notification)}
                        title="Copy message"
                        aria-label={`Copy notification from ${notification.app_name}`}
                      >
                        {copiedNotification ? (
                          <Check size={15} />
                        ) : (
                          <Copy size={15} />
                        )}
                      </button>
                      <button
                        type="button"
                        className="m3-icon-button"
                        onClick={() => onMuteApp(notification.package_name)}
                        title={`Mute ${notification.app_name}`}
                        aria-label={`Mute notifications from ${notification.app_name}`}
                      >
                        <BellOff size={15} />
                      </button>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}

          {mutedNotificationApps.length > 0 && (
            <div className="muted-apps">
              <span className="muted-apps-label">Muted</span>
              {mutedNotificationApps.map((packageName) => (
                <button
                  key={packageName}
                  type="button"
                  className="filter-chip"
                  onClick={() => onUnmuteApp(packageName)}
                  title={`Unmute ${packageName}`}
                >
                  <span>{packageName} · Unmute</span>
                </button>
              ))}
            </div>
          )}
        </section>

        <section className="m3-card history-card">
          <div className="section-heading">
            <div className="heading-with-icon">
              <History size={17} />
              <h2>History</h2>
            </div>
            {history.length > 0 && (
              <button
                type="button"
                className="m3-text-button danger-text"
                onClick={onClearHistory}
                disabled={clearingHistory}
              >
                {clearingHistory ? (
                  <Loader2 size={13} className="spin" />
                ) : (
                  <Trash2 size={13} />
                )}
                Clear
              </button>
            )}
          </div>

          <div className="history-controls">
            <div className="filter-chips" role="group" aria-label="Filter history">
              {FILTERS.map((entry) => (
                <button
                  key={entry.id}
                  type="button"
                  className={`filter-chip ${filter === entry.id ? "is-active" : ""}`}
                  aria-pressed={filter === entry.id}
                  onClick={() => {
                    feedback.tap();
                    setFilter(entry.id);
                  }}
                >
                  {entry.label}
                </button>
              ))}
            </div>
            <label className="history-search">
              <Search size={14} aria-hidden />
              <input
                type="search"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder="Search files, devices, or snippets…"
                aria-label="Search transfer history"
              />
            </label>
          </div>

          {historyLoading ? (
            <div className="history-empty">
              <NewtonsCradle size={34} label="Loading transfer history" />
              <span>Loading…</span>
            </div>
          ) : history.length === 0 ? (
            <div className="history-empty">
              <History size={20} />
              <strong>No transfers yet</strong>
              <p>Completed and incoming transfers are logged locally here.</p>
            </div>
          ) : visible.length === 0 ? (
            <div className="history-empty">
              <Search size={20} />
              <strong>No matching transfers</strong>
              <p>
                {needle
                  ? `Nothing matches “${query.trim()}”.`
                  : "No transfers match this filter."}
              </p>
            </div>
          ) : (
            <ul className="history-list">
              {visible.map(({ record, itemTitle, itemNames, extraItems }) => {
                const Icon =
                  record.direction === "receive" ? ArrowDownLeft : ArrowUpRight;
                const busy = openingId === record.transfer_id;
                return (
                  <li className="history-row" key={`${record.transfer_id}-${record.direction}`}>
                    <span className={`history-icon ${record.status}`}>
                      <Icon size={16} />
                    </span>
                    <div className="history-main">
                      <div className="history-title">
                        <strong>{statusLabel(record)}</strong>
                        <span className={`history-status ${record.status}`}>
                          {record.status}
                        </span>
                      </div>
                      <span className="history-meta">
                        {record.peer_name} · {record.items.length} item
                        {record.items.length === 1 ? "" : "s"} ·{" "}
                        {formatBytes(record.total_size)} ·{" "}
                        {relativeTime(record.timestamp)}
                      </span>
                      {record.items.length > 0 && (
                        <span className="history-item-names" title={itemTitle}>
                          {itemNames}
                          {extraItems > 0 ? ` +${extraItems}` : ""}
                        </span>
                      )}
                      {record.preview && (
                        <span className="history-preview" title={record.preview}>
                          “{record.preview}”
                        </span>
                      )}
                    </div>
                    {record.saved_path ? (
                      <div className="history-actions">
                        <button
                          type="button"
                          className="m3-icon-button"
                          onClick={() => void openRecord(record, false)}
                          disabled={busy}
                          title="Open"
                          aria-label={`Open ${record.peer_name} transfer`}
                        >
                          {busy ? <Loader2 size={14} className="spin" /> : <ArrowUpRight size={15} />}
                        </button>
                        <button
                          type="button"
                          className="m3-icon-button"
                          onClick={() => void copyRecordPath(record)}
                          title="Copy path"
                          aria-label={`Copy path for ${record.peer_name} transfer`}
                        >
                          {copiedPathId === record.transfer_id ? (
                            <Check size={15} />
                          ) : (
                            <Copy size={15} />
                          )}
                        </button>
                        <button
                          type="button"
                          className="m3-icon-button"
                          onClick={() => void openRecord(record, true)}
                          disabled={busy}
                          title="Show in Folder"
                          aria-label={`Show ${record.peer_name} transfer in folder`}
                        >
                          <FolderOpen size={15} />
                        </button>
                      </div>
                    ) : (
                      <span className="history-no-path">No local file</span>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </section>
      </div>
    </div>
  );
}
