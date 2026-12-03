import { useCallback, useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import {
  ArrowUpRight,
  ChevronDown,
  ClipboardPaste,
  File,
  Folder,
  FolderPlus,
  Loader2,
  MonitorSmartphone,
  Plus,
  Radar,
  Send,
  X,
} from "lucide-react";
import { readText } from "@tauri-apps/plugin-clipboard-manager";
import type { PeerDevice, QuickSharePeer, StagedItem } from "../types";
import { normalizeSelection } from "../utils/files";
import { formatBytes, osLabel, shortEndpoint } from "../utils/format";
import type { Feedback } from "../utils/feedback";
import { isAndroid } from "../utils/open";

interface SendViewProps {
  peers: PeerDevice[];
  /** Android Quick Share receivers found over mDNS; empty on mobile. */
  quickSharePeers: QuickSharePeer[];
  staged: StagedItem[];
  totalSize: number;
  measuring: boolean;
  busyPeerId: string | null;
  feedback: Feedback;
  onAddPaths: (paths: string[], kind?: "file" | "folder") => void;
  onRemoveStaged: (path: string) => void;
  onClearStaged: () => void;
  onPeerTap: (peer: PeerDevice) => void;
  onQuickShareTap: (peer: QuickSharePeer) => void;
  onSendSnippet: (
    peer: PeerDevice,
    text: string,
    isSecret: boolean,
  ) => Promise<boolean>;
  /** Offer the current selection to every paired device at once. */
  onSendAll?: () => void;
  /** Text handed over by the Android Share Sheet; opens Quick Text prefilled. */
  incomingText?: { id: number; text: string } | null;
  onIncomingTextApplied?: () => void;
  onError: (message: string) => void;
}

function initials(name: string): string {
  const parts = name.trim().split(/\s+/);
  if (parts.length === 0) return "?";
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return `${parts[0][0]}${parts[1][0]}`.toUpperCase();
}

export default function SendView({
  peers,
  quickSharePeers,
  staged,
  totalSize,
  measuring,
  busyPeerId,
  feedback,
  onAddPaths,
  onRemoveStaged,
  onClearStaged,
  onPeerTap,
  onQuickShareTap,
  onSendSnippet,
  onSendAll,
  incomingText,
  onIncomingTextApplied,
  onError,
}: SendViewProps) {
  const [dragging, setDragging] = useState(false);
  const [quickOpen, setQuickOpen] = useState(false);
  const [snippetText, setSnippetText] = useState("");
  const [snippetPeerId, setSnippetPeerId] = useState<string | null>(null);
  const [sensitive, setSensitive] = useState(false);
  const [snippetBusy, setSnippetBusy] = useState(false);
  const [isNarrowScreen, setIsNarrowScreen] = useState(() =>
    typeof window !== "undefined" ? window.innerWidth < 768 : false,
  );

  useEffect(() => {
    if (typeof window === "undefined") return;
    const mql = window.matchMedia("(max-width: 767px)");
    const handler = (e: MediaQueryListEvent) => setIsNarrowScreen(e.matches);
    setIsNarrowScreen(mql.matches);
    mql.addEventListener("change", handler);
    return () => mql.removeEventListener("change", handler);
  }, []);

  const isMobileTarget = isAndroid() || isNarrowScreen;

  // A Share Sheet text delivery lands here: open Quick Text with the message
  // prefilled so the user only has to pick a device and tap Send.
  useEffect(() => {
    if (!incomingText) return;
    setSnippetText(incomingText.text);
    setQuickOpen(true);
    onIncomingTextApplied?.();
  }, [incomingText, onIncomingTextApplied]);

  // Snippets are only accepted from paired devices, so an unpaired LAN peer
  // must never become the implicit recipient.
  const pairedPeers = peers.filter((peer) => peer.is_paired);
  const snippetPeer =
    pairedPeers.find((peer) => peer.endpoint_id === snippetPeerId) ??
    pairedPeers[0] ??
    null;

  const sendSnippet = useCallback(
    async (text: string, fromClipboard = false) => {
      if (!snippetPeer) {
        onError("No device available yet. Pair one from the Devices tab.");
        return;
      }
      if (!text.trim()) {
        onError("There is no text to send.");
        return;
      }

      setSnippetBusy(true);
      try {
        const sent = await onSendSnippet(snippetPeer, text, sensitive);
        if (sent) {
          feedback.tap();
          if (!fromClipboard) setSnippetText("");
        }
      } finally {
        setSnippetBusy(false);
      }
    },
    [feedback, onError, onSendSnippet, sensitive, snippetPeer],
  );

  const sendClipboard = useCallback(async () => {
    try {
      const text = await readText();
      await sendSnippet(text ?? "", true);
    } catch (err) {
      onError(String(err));
    }
  }, [onError, sendSnippet]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;

    getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        if (payload.type === "enter" || payload.type === "over") {
          setDragging(true);
        } else if (payload.type === "leave") {
          setDragging(false);
        } else if (payload.type === "drop") {
          setDragging(false);
          if (payload.paths.length > 0) {
            feedback.tap();
            onAddPaths(payload.paths);
          }
        }
      })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // Browser preview has no Tauri webview bridge.
      });

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [feedback, onAddPaths]);

  const addFiles = useCallback(async () => {
    try {
      const selection = await open({
        multiple: true,
        title: "Add files to OpenDrop",
      });
      const paths = normalizeSelection(selection);
      if (paths.length > 0) {
        feedback.tap();
        onAddPaths(paths, "file");
      }
    } catch (err) {
      onError(String(err));
    }
  }, [feedback, onAddPaths, onError]);

  const addFolder = useCallback(async () => {
    try {
      const selection = await open({
        directory: true,
        multiple: true,
        // Extend the fs scope to subfolders, otherwise the size measurement
        // cannot read them and reports only the top level.
        recursive: true,
        title: "Add folders to OpenDrop",
      });
      const paths = normalizeSelection(selection);
      if (paths.length > 0) {
        feedback.tap();
        onAddPaths(paths, "folder");
      }
    } catch (err) {
      onError(String(err));
    }
  }, [feedback, onAddPaths, onError]);

  const nearby = peers.filter((peer) => peer.is_nearby_lan);
  const saved = peers.filter((peer) => peer.is_paired && !peer.is_nearby_lan);
  // Quick Share receivers share the Nearby grid, so the count must include
  // both transports even though only OpenDrop peers can be paired.
  const nearbyCount = nearby.length + quickSharePeers.length;

  function renderAction(endpointId: string) {
    const busy = busyPeerId === endpointId;
    return (
      <span className={`peer-action ${staged.length > 0 ? "is-send" : ""}`}>
        {busy ? (
          <Loader2 size={16} className="spin" />
        ) : staged.length > 0 ? (
          <Send size={16} />
        ) : (
          <Plus size={16} />
        )}
      </span>
    );
  }

  function renderPeerCard(peer: PeerDevice) {
    return (
      <button
        key={peer.endpoint_id}
        type="button"
        className="peer-card"
        disabled={busyPeerId === peer.endpoint_id}
        onClick={() => {
          feedback.tap();
          onPeerTap(peer);
        }}
      >
        <span className="peer-avatar" aria-hidden>
          {initials(peer.name)}
        </span>
        <span className="peer-copy">
          <span className="peer-name-row">
            <strong>{peer.name}</strong>
            {peer.is_paired && <span className="mini-badge">PAIRED</span>}
          </span>
          <span className="peer-meta">
            {osLabel(peer.os)} · {shortEndpoint(peer.endpoint_id)}
          </span>
        </span>
        {renderAction(peer.endpoint_id)}
      </button>
    );
  }

  function renderQuickShareCard(peer: QuickSharePeer) {
    return (
      <button
        key={`quickshare-${peer.endpoint_id}`}
        type="button"
        className="peer-card"
        disabled={busyPeerId === peer.endpoint_id}
        onClick={() => {
          feedback.tap();
          onQuickShareTap(peer);
        }}
      >
        <span className="peer-avatar" aria-hidden>
          {initials(peer.name)}
        </span>
        <span className="peer-copy">
          <span className="peer-name-row">
            <strong>{peer.name}</strong>
            <span className="mini-badge is-quickshare">QUICK SHARE</span>
          </span>
          <span className="peer-meta">
            {osLabel(peer.os)} · {peer.device_type}
          </span>
        </span>
        {renderAction(peer.endpoint_id)}
      </button>
    );
  }

  function renderPeerGrid(list: PeerDevice[], emptyCopy: string) {
    if (list.length === 0) {
      return (
        <div className="peer-empty">
          <Radar size={20} aria-hidden />
          <p>{emptyCopy}</p>
        </div>
      );
    }

    return <div className="peer-grid">{list.map(renderPeerCard)}</div>;
  }

  function renderNearbyGrid() {
    if (nearbyCount === 0) {
      return (
        <div className="peer-empty">
          <Radar size={20} aria-hidden />
          <p>Scanning…</p>
        </div>
      );
    }

    return (
      <div className="peer-grid">
        {nearby.map(renderPeerCard)}
        {quickSharePeers.map(renderQuickShareCard)}
      </div>
    );
  }

  return (
    <div className="view-stack send-view">
      <section className={`m3-card staging-card ${dragging ? "is-dragging" : ""}`}>
        <div className="section-heading">
          <div className="heading-with-icon">
            <ArrowUpRight size={18} aria-hidden />
            <h2>Send</h2>
          </div>
          {staged.length > 0 && (
            <div className="heading-actions">
              {pairedPeers.length >= 2 && onSendAll && (
                <button
                  type="button"
                  className="m3-button m3-button-tonal m3-button-small"
                  onClick={() => {
                    feedback.tap();
                    onSendAll();
                  }}
                >
                  <Send size={14} />
                  Send to All ({pairedPeers.length})
                </button>
              )}
              <button type="button" className="m3-text-button" onClick={onClearStaged}>
                Clear all
              </button>
            </div>
          )}
        </div>

        <div className="staging-dropzone">
          <div className="staging-drop-icon" aria-hidden>
            {staged.length === 0 ? <ArrowUpRight size={26} /> : <Send size={24} />}
          </div>
          <div className="staging-drop-copy">
            <strong>
              {staged.length === 0
                ? isMobileTarget
                  ? "Files & Folders"
                  : "Drop files"
                : `${staged.length} item${staged.length === 1 ? "" : "s"} staged`}
            </strong>
            <span>
              {staged.length === 0
                ? ""
                : `${formatBytes(totalSize)}${measuring ? " · measuring…" : ""}`}
            </span>
          </div>
          <div className="staging-actions">
            <button type="button" className="m3-button m3-button-filled" onClick={() => void addFiles()}>
              <Plus size={16} />
              Add Files
            </button>
            <button type="button" className="m3-button m3-button-tonal" onClick={() => void addFolder()}>
              <FolderPlus size={16} />
              Add Folder
            </button>
          </div>
        </div>

        {staged.length > 0 && (
          <>
            <div className="chip-grid" aria-label="Staged files">
              {staged.map((item) => (
                <span className="staged-chip" key={item.path} title={item.path}>
                  <span className="staged-chip-icon" aria-hidden>
                    {item.kind === "folder" ? <Folder size={15} /> : <File size={15} />}
                  </span>
                  <span className="staged-chip-copy">
                    <strong>{item.name}</strong>
                    <span>
                      {item.size === null
                        ? "Measuring…"
                        : `${item.complete ? "" : "~"}${formatBytes(item.size)}`}
                    </span>
                  </span>
                  <button
                    type="button"
                    className="staged-chip-remove"
                    onClick={() => onRemoveStaged(item.path)}
                    aria-label={`Remove ${item.name}`}
                  >
                    <X size={14} />
                  </button>
                </span>
              ))}
            </div>
            <p className="staging-summary">
              {staged.length} item{staged.length === 1 ? "" : "s"} ·{" "}
              {measuring ? "measuring total" : formatBytes(totalSize)}
              {!measuring && staged.some((item) => !item.complete) && " (partial)"}
            </p>
          </>
        )}

        {dragging && (
          <div className="drop-overlay" aria-hidden>
            <ArrowUpRight size={26} />
            Release to stage
          </div>
        )}
      </section>

      <section className={`m3-card quick-text-card ${quickOpen ? "is-open" : ""}`}>
        <button
          type="button"
          className="quick-text-toggle"
          aria-expanded={quickOpen}
          onClick={() => {
            feedback.tap();
            setQuickOpen((open) => !open);
          }}
        >
          <span className="quick-text-mark" aria-hidden>
            <ClipboardPaste size={16} />
          </span>
          <span className="quick-text-label">
            <strong>Quick Text</strong>
          </span>
          <ChevronDown
            size={16}
            className={`quick-text-chevron ${quickOpen ? "is-open" : ""}`}
          />
        </button>

        <div className="quick-text-collapse" inert={!quickOpen}>
          <div className="quick-text-body">
            <div className="quick-text-content">
              <textarea
                className="quick-text-input"
                rows={3}
                value={snippetText}
                onChange={(event) => setSnippetText(event.target.value)}
                placeholder="Message..."
              />

              {pairedPeers.length > 0 && (
                <div
                  className="quick-text-peers"
                  role="listbox"
                  aria-label="Snippet recipient"
                >
                  {pairedPeers.map((peer) => (
                    <button
                      key={peer.endpoint_id}
                      type="button"
                      role="option"
                      aria-selected={snippetPeer?.endpoint_id === peer.endpoint_id}
                      className="quick-text-peer"
                      onClick={() => {
                        feedback.tap();
                        setSnippetPeerId(peer.endpoint_id);
                      }}
                    >
                      {peer.name}
                    </button>
                  ))}
                </div>
              )}

              <label className="quick-text-option">
                <input
                  type="checkbox"
                  checked={sensitive}
                  onChange={(event) => setSensitive(event.target.checked)}
                />
                <span>Sensitive</span>
              </label>

              <div className="quick-text-actions">
                <button
                  type="button"
                  className="m3-button m3-button-filled m3-button-small"
                  disabled={snippetBusy || !snippetPeer || !snippetText.trim()}
                  onClick={() => void sendSnippet(snippetText)}
                >
                  <Send size={14} />
                  Send
                </button>
                <button
                  type="button"
                  className="m3-button m3-button-tonal m3-button-small"
                  disabled={snippetBusy || !snippetPeer}
                  onClick={() => void sendClipboard()}
                >
                  {snippetBusy ? (
                    <Loader2 size={14} className="spin" />
                  ) : (
                    <ClipboardPaste size={14} />
                  )}
                  Paste &amp; Send
                </button>
              </div>
            </div>
          </div>
        </div>
      </section>

      <section className="m3-card peer-section">
        <div className="section-heading">
          <div className="radar-title">
            <span className="radar-pulse" aria-hidden>
              <span />
              <span />
            </span>
            <h2>Nearby</h2>
          </div>
          <span className="count-pill">{nearbyCount}</span>
        </div>
        {renderNearbyGrid()}
      </section>

      <section className="m3-card peer-section">
        <div className="section-heading">
          <div className="heading-with-icon">
            <MonitorSmartphone size={18} aria-hidden />
            <h2>Saved Devices</h2>
          </div>
          <span className="count-pill">{saved.length}</span>
        </div>
        {renderPeerGrid(saved, "No saved devices")}
      </section>
    </div>
  );
}
