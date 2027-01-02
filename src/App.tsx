import {
  Suspense,
  lazy,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { RefreshCw, TriangleAlert } from "lucide-react";
import Header from "./components/Header";
import { DockNavigation } from "./components/DockNavigation";
import SendView from "./components/SendView";
import ReceiveView from "./components/ReceiveView";
import TransferView from "./components/TransferView";
import ActivityView from "./components/ActivityView";
import ClipboardView from "./components/ClipboardView";
import type { SettingsCategory } from "./components/StudioView";
import DevicesView from "./components/DevicesView";
import PairRequestModal from "./components/PairRequestModal";
import OfferModal from "./components/OfferModal";
import TransferBanner from "./components/TransferBanner";
import UpdateBanner from "./components/UpdateBanner";
import ToastStack from "./components/ToastStack";
import BackgroundSyncModal from "./components/BackgroundSyncModal";
import LoadingRing from "./components/ui/LoadingRing";
import type {
  AppSettings,
  ClipboardSyncedEvent,
  ConflictPolicy,
  Identity,
  MeasuredStagedPath,
  OutboundPinEvent,
  PairPendingEvent,
  PairRequestEvent,
  PartialCleanup,
  PeerDevice,
  PhoneNotification,
  QuickSharePeer,
  StagedItem,
  StagedKind,
  StorageInfo,
  TabId,
  ToastMessage,
  TransferOffer,
  TransferProgressEvent,
  TransferRecord,
} from "./types";
import { resolveThemeId, TABS } from "./themes";
import {
  adjacentTabId,
  resolveBackAction,
  resolveTabId,
  resolveTransferMode,
  type TransferMode,
} from "./navigation";
import { useSwipeNavigation } from "./utils/useSwipeNavigation";
import { useUpdater } from "./lib/updater";
import {
  isDirectoryPath,
  normalizeSelection,
  stagedDraft,
} from "./utils/files";
import { basename, deviceLabel, formatBytes, formatMbps, humanizeError } from "./utils/format";
import { currentPlatform, isAndroid } from "./utils/open";
import { useFeedback } from "./utils/feedback";
import {
  consumePendingSyncDisable,
  consumePendingTransferCancel,
  consumePendingShare,
  exportReceivedToDownloads,
  isGalleryAutoSaveEnabled,
  mediaMimeForName,
  resolveAndroidPaths,
  releaseAndroidPaths,
  saveMediaToGallery,
  setAndroidLiveClipboard,
  setSyncFeaturePreferences,
  flushPendingSyncQueue,
  applySystemInsets,
  setLightSystemBars,
  setBackHandled,
  setKeepScreenOn,
  startSyncService as startBackgroundSyncService,
  stopSyncService as stopBackgroundSyncService,
  startTransferService,
  stopTransferService,
  subscribeToBack,
  subscribeToClipboardChanges,
  subscribeToManualClipboardPushes,
  subscribeToNotificationRemoved,
  subscribeToPhoneNotifications,
  subscribeToSharedItems,
  subscribeToTransferCancel,
  syncAndroidClipboardNow,
  updateTransferService,
  writeAndroidClipboard,
  type AndroidSharedPayload,
} from "./utils/androidBridge";
import {
  clearAppliedRemoteClipboard,
  noteAppliedRemoteClipboard,
  shouldSyncLocalClipboard,
} from "./utils/clipboardSync";
import {
  getLiveClipboardConfig,
  pushLiveClipboardConfigToBackend,
  useLiveClipboardSync,
} from "./utils/liveClipboard";

const TERMINAL: TransferProgressEvent["status"][] = [
  "completed",
  "declined",
  "failed",
  "cancelled",
];

/**
 * The pairing sheet and Settings are not needed for a cold start, and the
 * pairing sheet drags in `jsqr` (the QR decoder). Loading them on demand keeps
 * the first paint on Android from parsing code most sessions never use.
 */
const PairModal = lazy(() => import("./components/PairModal"));
const StudioView = lazy(() => import("./components/StudioView"));

/** How many unanswerable offers may queue before the rest are declined. */
const MAX_PENDING_OFFERS = 4;


const TAB_STORAGE_KEY = "opendrop:tab";
const TRANSFER_MODE_STORAGE_KEY = "opendrop:transferMode";
const BACKGROUND_SETUP_SEEN_KEY = "opendrop:background-setup-seen";

/** Resolve the current/legacy last tab and seed transfer mode on first migration. */
function readStoredTab(): TabId {
  try {
    return resolveTabId(window.localStorage.getItem(TAB_STORAGE_KEY) ?? undefined);
  } catch {
    return "transfer";
  }
}

function readStoredTransferMode(): TransferMode {
  try {
    return resolveTransferMode(
      window.localStorage.getItem(TRANSFER_MODE_STORAGE_KEY) ?? undefined,
      window.localStorage.getItem(TAB_STORAGE_KEY) ?? undefined,
    );
  } catch {
    return "send";
  }
}


/** One-line, length-capped preview for toasts. */
function previewText(value: string, max = 120): string {
  const collapsed = value.split(/\s+/).filter(Boolean).join(" ").trim();
  if (collapsed.length <= max) return collapsed;
  return `${collapsed.slice(0, max - 1)}…`;
}

interface ReceivedMedia {
  path: string;
  name: string;
  mime: string;
}

/**
 * Recover the received image/video paths from a history record.
 *
 * `saved_paths` holds the top-level entries the transfer wrote, and each
 * item's `relative_path` starts with that same top-level name, so the file can
 * be reconstructed without a directory walk (Android's download tree is
 * outside the WebView's fs scope).
 */
function receivedMediaFiles(
  record: TransferRecord,
  sources: string[],
): ReceivedMedia[] {
  const roots = sources.map((path) => ({ path, name: basename(path) }));
  const media: ReceivedMedia[] = [];

  for (const item of record.items ?? []) {
    const parts = item.relative_path
      .replace(/\\/g, "/")
      .split("/")
      .filter(Boolean);
    if (parts.length === 0) continue;

    const first = parts[0];
    const matched = roots.find((root) => root.name === first);
    const root = matched ?? (roots.length === 1 ? roots[0] : undefined);
    if (!root) continue;

    const rest = matched ? parts.slice(1).join("/") : parts.join("/");
    const path = matched
      ? rest
        ? `${root.path}/${rest}`
        : root.path
      : root.path;
    const name = basename(path);
    const mime = mediaMimeForName(name);
    if (!mime) continue;
    if (!media.some((entry) => entry.path === path)) {
      media.push({ path, name, mime });
    }
  }

  return media;
}

export default function App() {
  const [tab, setTab] = useState<TabId>(readStoredTab);
  // Open settings category (null = overview). Lives here so Android Back and
  // the Clipboard tab's "Clipboard settings" link can drive it.
  const [settingsCategory, setSettingsCategory] =
    useState<SettingsCategory | null>(null);
  const [transferMode, setTransferMode] = useState<TransferMode>(
    readStoredTransferMode,
  );
  const [identity, setIdentity] = useState<Identity | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [rawPeers, setPeers] = useState<PeerDevice[]>([]);
  const peers = useMemo(() => rawPeers.map(peer => ({
    ...peer, name: deviceLabel(peer.name),
  })), [rawPeers]);
  const [quickSharePeers, setQuickSharePeers] = useState<QuickSharePeer[]>([]);
  /** The PIN Android is showing for the newest outbound Quick Share send. */
  const [outboundPin, setOutboundPin] = useState<OutboundPinEvent | null>(null);
  const [history, setHistory] = useState<TransferRecord[]>([]);
  const [historyLoading, setHistoryLoading] = useState(true);
  const [clearingHistory, setClearingHistory] = useState(false);
  const [staged, setStaged] = useState<StagedItem[]>([]);
  const [measuringCount, setMeasuringCount] = useState(0);
  const [busyPeerId, setBusyPeerId] = useState<string | null>(null);
  const [storageInfo, setStorageInfo] = useState<StorageInfo | null>(null);
  const [cleanupBusy, setCleanupBusy] = useState(false);
  const [transfers, setTransfers] = useState<TransferProgressEvent[]>([]);
  /**
   * Progress events arrive per chunk. Buffering them until the next animation
   * frame keeps a gigabit transfer from re-rendering the whole shell hundreds
   * of times a second while still showing smooth motion.
   */
  const pendingProgress = useRef(new Map<string, TransferProgressEvent>());
  /** How to resend each outgoing transfer, keyed by transfer id (Retry). */
  const retryActions = useRef(new Map<string, () => void>());
  const transferContentPathsRef = useRef(new Map<string, string[]>());
  const terminalSendStatusesRef = useRef(new Map<string, TransferProgressEvent["status"]>());
  const progressFrame = useRef<number | null>(null);
  const [phoneNotifications, setPhoneNotifications] = useState<PhoneNotification[]>([]);
  const [offers, setOffers] = useState<TransferOffer[]>([]);
  const [responding, setResponding] = useState(false);
  const [pairOpen, setPairOpen] = useState(false);
  const [pairPrefill, setPairPrefill] = useState<{
    endpointId: string;
    name?: string;
  } | null>(null);
  const [pendingPairSas, setPendingPairSas] = useState<string | null>(null);
  const [pairRequests, setPairRequests] = useState<PairRequestEvent[]>([]);
  const [respondingPair, setRespondingPair] = useState(false);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);
  const [booted, setBooted] = useState(false);
  const [bootError, setBootError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  /** Bumped by Cmd+R / the header button so view-owned lists refetch too. */
  const [refreshNonce, setRefreshNonce] = useState(0);

  // Opt-in live clipboard sync, persisted in localStorage and mirrored into
  // the Rust engine + Android shell. Both views bind to the same store.
  const liveClipboard = useLiveClipboardSync();

  // Pair requests queue up instead of overwriting each other; the oldest
  // unanswered one owns the sheet.
  const pairRequest = pairRequests[0] ?? null;

  const settingsRef = useRef<AppSettings | null>(null);
  const stagedRef = useRef<StagedItem[]>([]);
  const offersRef = useRef<TransferOffer[]>([]);
  const feedbackRef = useRef<ReturnType<typeof useFeedback> | null>(null);
  const pendingSaves = useRef(0);
  // Each settings write carries the whole settings object, so two overlapping
  // `update_settings` calls could be answered out of order and let an older
  // snapshot overwrite a newer toggle. One write runs at a time.
  const saveChain = useRef<Promise<void>>(Promise.resolve());
  // Android must mirror each received transfer into Download/OpenDrop exactly
  // once, even if the completion event is observed more than once.
  const exportedTransfers = useRef(new Set<string>());
  const toastSeq = useRef(0);
  const timers = useRef<number[]>([]);
  // Read by the notification Cancel listener without re-subscribing on every
  // progress tick.
  const transfersRef = useRef<TransferProgressEvent[]>([]);
  const transferServiceActive = useRef(false);
  const transferServiceUpdatedAt = useRef(0);
  // True when a notification Cancel arrived while the activity was destroyed.
  const [coldCancelPending, setColdCancelPending] = useState(false);
  const [backgroundSetupOpen, setBackgroundSetupOpen] = useState(false);

  const feedback = useFeedback(settings);
  // One shared controller: the launch check, the banner and Settings all see
  // the same update handle, so a dismissed banner cannot desync a download.
  // The update switches arrive as defaults while settings are still loading.
  const updater = useUpdater({
    // Hold auto-install until saved settings arrive so a stored "off" is not
    // overridden by the default before the file is read.
    autoUpdates: settings?.auto_updates ?? false,
    remindUpdates: settings?.remind_updates ?? true,
  });

  useEffect(() => {
    settingsRef.current = settings;
  }, [settings]);

  useEffect(() => {
    stagedRef.current = staged;
  }, [staged]);

  useEffect(() => {
    transfersRef.current = transfers;
  }, [transfers]);

  // Clipboard sync is a single user-facing switch: `settings.clipboard_sync`
  // is the source of truth and this store is its mirror. Reconciling here (and
  // not in the view) means a toggle from Settings, the Clipboard tab or a
  // settings file edited by hand all end up in the same runtime state.
  useEffect(() => {
    if (!settings) return;
    if (liveClipboard.enabled !== settings.clipboard_sync) {
      liveClipboard.setEnabled(settings.clipboard_sync);
    }
  }, [settings?.clipboard_sync]);

  // Keep the always-on Android foreground service in step with the two sync
  // switches: it owns the process while either feature is enabled.
  useEffect(() => {
    if (!isAndroid() || !settings) return;
    setSyncFeaturePreferences(
      settings.notification_sync,
      settings.clipboard_sync,
    );
    if (settings.notification_sync || settings.clipboard_sync) {
      startBackgroundSyncService();
    } else {
      stopBackgroundSyncService();
    }
    flushPendingSyncQueue();
  }, [settings?.notification_sync, settings?.clipboard_sync]);

  // Restore/refresh the live-sync preference in both native runtimes. Running
  // it on every change keeps the Rust watcher, the Android listener and the UI
  // in lockstep; running it on mount restores what localStorage saved.
  useEffect(() => {
    pushLiveClipboardConfigToBackend(liveClipboard);
    if (isAndroid()) setAndroidLiveClipboard(liveClipboard.enabled);
    if (!liveClipboard.enabled) clearAppliedRemoteClipboard();
  }, [liveClipboard.enabled, liveClipboard.scope]);

  // Android redelivers clipboard changes on focus, and inbound clips queued
  // while the WebView was gone are applied on resume. The desktop watcher now
  // keeps polling while hidden, so no visibility gate is needed there.
  useEffect(() => {
    if (!isAndroid()) return;
    const applyPendingClipboard = () => {
      if (document.visibilityState !== "visible") return;
      void invoke<string[]>("take_pending_android_clipboard")
        .then((texts) => {
          if (texts.length > 0 && getLiveClipboardConfig().enabled) {
            writeAndroidClipboard(texts[0]);
          }
        })
        .catch(() => undefined);
    };
    const report = () => {
      const visible = document.visibilityState === "visible";
      if (visible && getLiveClipboardConfig().enabled) {
        syncAndroidClipboardNow();
      }
      if (visible) {
        flushPendingSyncQueue();
        void invoke<PhoneNotification[]>("get_phone_notifications")
          .then((feed) => {
            if (Array.isArray(feed)) setPhoneNotifications(feed);
          })
          .catch(() => undefined);
      }
      applyPendingClipboard();
    };

    report();
    document.addEventListener("visibilitychange", report);
    return () => document.removeEventListener("visibilitychange", report);
  }, []);

  useEffect(() => {
    offersRef.current = offers;
  }, [offers]);

  useEffect(() => {
    feedbackRef.current = feedback;
  }, [feedback]);

  useEffect(() => {
    return () => {
      for (const timer of timers.current) window.clearTimeout(timer);
      timers.current = [];
    };
  }, []);

  const schedule = useCallback((task: () => void, delay: number) => {
    const timer = window.setTimeout(() => {
      timers.current = timers.current.filter((entry) => entry !== timer);
      task();
    }, delay);
    timers.current.push(timer);
  }, []);

  const dismissToast = useCallback((id: number) => {
    setToasts((current) => current.filter((toast) => toast.id !== id));
  }, []);

  const pushToast = useCallback(
    (title: string, detail?: string, tone: ToastMessage["tone"] = "neutral") => {
      toastSeq.current += 1;
      const id = toastSeq.current;
      setToasts((current) => [
        ...current.slice(-2),
        { id, title, detail, tone },
      ]);
      schedule(() => {
        setToasts((current) => current.filter((toast) => toast.id !== id));
      }, 5200);
    },
    [schedule],
  );

  // Newest first, one row per Android notification key. An updated post
  // replaces the earlier one instead of stacking duplicates.
  const addPhoneNotification = useCallback((notification: PhoneNotification) => {
    setPhoneNotifications((current) =>
      [
        notification,
        ...current.filter((item) => item.id !== notification.id),
      ].slice(0, 100),
    );
  }, []);

  const loadHistory = useCallback(
    async (showSpinner = false) => {
      if (showSpinner) setHistoryLoading(true);
      try {
        const records = await invoke<TransferRecord[]>("get_transfer_history");
        setHistory(records);
      } catch (err) {
        pushToast("History could not be loaded", humanizeError(String(err)), "danger");
      } finally {
        if (showSpinner) setHistoryLoading(false);
      }
    },
    [pushToast],
  );

  const refreshPeers = useCallback(async () => {
    try {
      setPeers(await invoke<PeerDevice[]>("get_peers"));
    } catch (err) {
      console.error("opendrop: peers", err);
    }
  }, []);

  const loadStorage = useCallback(async () => {
    try {
      setStorageInfo(await invoke<StorageInfo>("get_storage_info"));
    } catch (err) {
      console.error("opendrop: storage", err);
    }
  }, []);

  const loadCore = useCallback(async () => {
    setBootError(null);
    try {
      const [nextIdentity, nextSettings, nextPeers, nextQuickSharePeers] =
        await Promise.all([
          invoke<Identity>("get_identity"),
          invoke<AppSettings>("get_settings"),
          invoke<PeerDevice[]>("get_peers"),
          invoke<QuickSharePeer[]>("get_quickshare_peers"),
        ]);
      settingsRef.current = nextSettings;
      setIdentity(nextIdentity);
      setSettings(nextSettings);
      setPeers(nextPeers);
      setQuickSharePeers(nextQuickSharePeers);
    } catch (err) {
      setBootError(String(err));
    } finally {
      setBooted(true);
    }
  }, []);

  useEffect(() => {
    void loadCore();
    void loadHistory(true);
  }, [loadCore, loadHistory]);

  useEffect(() => {
    void loadStorage();
  }, [loadStorage, settings?.download_dir]);

  // The feed lives in the engine, so a window reload keeps the mirrored
  // notifications that arrived while the WebView was being rebuilt.
  useEffect(() => {
    let cancelled = false;
    void invoke<PhoneNotification[]>("get_phone_notifications")
      .then((feed) => {
        if (!cancelled) setPhoneNotifications(feed);
      })
      .catch((err) => console.error("opendrop: notifications", err));
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    try {
      window.localStorage.setItem(TAB_STORAGE_KEY, tab);
    } catch {
      // Non-fatal: the next launch starts on Transfer.
    }
  }, [tab]);

  useEffect(() => {
    try {
      window.localStorage.setItem(TRANSFER_MODE_STORAGE_KEY, transferMode);
    } catch {
      // Non-fatal: the next launch defaults to Send.
    }
  }, [transferMode]);

  // Theme tokens are selected by data attributes on <html>. Every control in
  // Studio persists first, then this effect repaints the entire app live.
  useEffect(() => {
    const root = document.documentElement;
    const themeId = resolveThemeId(settings?.theme);
    root.dataset.theme = themeId;
    // Paper is the only light theme; give Android dark bar icons on it.
    if (isAndroid()) setLightSystemBars(themeId === "paper");
  }, [settings?.theme]);

  // The platform is a styling input: macOS floats the traffic lights over the
  // header, and Android drops the backdrop blurs its GPU cannot composite
  // cheaply. Both are pure CSS hooks on <html>.
  useEffect(() => {
    document.documentElement.dataset.os = identity?.os ?? "";
  }, [identity?.os]);

  // Android draws edge to edge: pull the native bar insets once the page is up.
  useEffect(() => {
    if (!isAndroid()) return;
    applySystemInsets();
    window.addEventListener("resize", applySystemInsets);
    return () => window.removeEventListener("resize", applySystemInsets);
  }, []);

  // The backend derives the advertised identity from the persisted device name,
  // so re-read it whenever that name changes.
  useEffect(() => {
    if (!settings?.device_name) return;
    let cancelled = false;
    void invoke<Identity>("get_identity")
      .then((next) => {
        if (!cancelled) setIdentity(next);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [settings?.device_name]);

  const saveSettings = useCallback(
    (patch: Partial<AppSettings>) => {
      const current = settingsRef.current;
      if (!current) return;
      const next = { ...current, ...patch };
      settingsRef.current = next;
      setSettings(next);

      pendingSaves.current += 1;
      saveChain.current = saveChain.current
        .then(() => invoke<AppSettings>("update_settings", { settings: next }))
        .then((saved) => {
          // Adopt the server copy only when this is the newest pending write.
          if (pendingSaves.current === 1) {
            settingsRef.current = saved;
            setSettings(saved);
          }
        })
        .catch((err) => {
          pushToast("Settings were not saved", humanizeError(String(err)), "danger");
          if (pendingSaves.current === 1) {
            void invoke<AppSettings>("get_settings")
              .then((latest) => {
                if (pendingSaves.current === 1) {
                  settingsRef.current = latest;
                  setSettings(latest);
                }
              })
              .catch(() => undefined);
          }
        })
        .finally(() => {
          pendingSaves.current = Math.max(0, pendingSaves.current - 1);
        });
    },
    [pushToast],
  );

  // "Turn off sync" from the Android ongoing notification may arrive while
  // the WebView was not attached; reconcile the persisted settings on mount.
  useEffect(() => {
    if (!isAndroid() || !settings) return;
    if (
      consumePendingSyncDisable() &&
      (settings.notification_sync || settings.clipboard_sync)
    ) {
      saveSettings({ notification_sync: false, clipboard_sync: false });
    }
  }, [settings?.notification_sync, settings?.clipboard_sync, saveSettings]);

  const muteNotificationApp = useCallback(
    (packageName: string) => {
      const current = settingsRef.current;
      if (!current || current.muted_notification_apps.includes(packageName)) {
        return;
      }
      saveSettings({
        muted_notification_apps: [...current.muted_notification_apps, packageName],
      });
      feedbackRef.current?.tap();
      pushToast("App muted", `${packageName} will no longer be mirrored.`);
    },
    [pushToast, saveSettings],
  );

  const unmuteNotificationApp = useCallback(
    (packageName: string) => {
      const current = settingsRef.current;
      if (!current) return;
      saveSettings({
        muted_notification_apps: current.muted_notification_apps.filter(
          (entry) => entry !== packageName,
        ),
      });
      feedbackRef.current?.tap();
    },
    [saveSettings],
  );

  const clearPhoneNotifications = useCallback(async () => {
    try {
      await invoke("clear_phone_notifications");
      setPhoneNotifications([]);
      feedbackRef.current?.success();
      pushToast(
        "Notifications cleared",
        "Mirrored phone notifications were removed from this device.",
      );
    } catch (err) {
      feedbackRef.current?.error();
      pushToast(
        "Could not clear notifications",
        humanizeError(String(err)),
        "danger",
      );
    }
  }, [pushToast]);

  const addPaths = useCallback(async (selection: string[], kind?: StagedKind) => {
    const clean = selection.map((path) => path.trim()).filter(Boolean);
    if (clean.length === 0) return;
    let paths: string[];
    try {
      paths = await resolveAndroidPaths(clean);
    } catch (err) {
      pushToast("Could not open selected files", humanizeError(String(err)), "danger");
      return;
    }
    if (paths.length === 0) return;

    // OpenDrop's P2P protocol transfers folders natively with zero-copy
    // reference imports, so do not eagerly ZIP them on staging. Quick Share
    // archives folders lazily inside `send_to_quickshare` when needed.
    const drafts = paths.map((path) => stagedDraft(path, kind));

    setStaged((current) => {
      const known = new Set(current.map((item) => item.path));
      const additions = drafts.filter((draft) => !known.has(draft.path));
      return [...current, ...additions];
    });

    // One native call walks each folder on a blocking thread. Measuring from
    // the WebView issued hundreds of IPC stat calls and left large folders on
    // "Measuring…" for a long time before the user could send them.
    // Begin hashing/importing in the background while the user picks a peer.
    // Best effort: send_paths still works when this is rejected or ignored.
    const prewarmPaths = drafts.map((draft) => draft.path);
    void invoke("prewarm_paths", { paths: prewarmPaths }).catch(() => undefined);

    setMeasuringCount((count) => count + drafts.length);
    void invoke<MeasuredStagedPath[]>("measure_paths", {
      paths: drafts.map((draft) => draft.path),
    })
      .then((measured) => {
        const byPath = new Map(measured.map((entry) => [entry.path, entry]));
        setStaged((current) =>
          current.map((item) => {
            const entry = byPath.get(item.path);
            if (!entry) return item;
            return {
              ...item,
              kind: kind ?? entry.kind,
              size: entry.size,
              complete: entry.complete,
            };
          }),
        );
      })
      .catch(() => {
        setStaged((current) =>
          current.map((item) =>
            item.size === null && drafts.some((draft) => draft.path === item.path)
              ? { ...item, size: 0, complete: false }
              : item,
          ),
        );
      })
      .finally(() => {
        setMeasuringCount((count) => Math.max(0, count - drafts.length));
      });
  }, [pushToast]);

  const removeStaged = useCallback((path: string) => {
    setStaged((current) => current.filter((item) => item.path !== path));
    // Android staging copies only exist for the transfer; drop the cache copy
    // too, otherwise it stays behind on the device forever.
    void invoke("cleanup_staged_paths", { paths: [path] }).catch(() => undefined);
    const inUse = [...transferContentPathsRef.current.values()].some((paths) =>
      paths.includes(path),
    );
    if (!inUse) releaseAndroidPaths([path]);
  }, []);

  const clearStaged = useCallback(() => {
    const paths = stagedRef.current.map((item) => item.path);
    if (paths.length > 0) {
      void invoke("cleanup_staged_paths", { paths }).catch(() => undefined);
      const inUse = new Set([...transferContentPathsRef.current.values()].flat());
      releaseAndroidPaths(paths.filter((path) => !inUse.has(path)));
    }
    setStaged([]);
  }, []);

  // Android Share Sheet. The native side queues files while the webview is
  // cold, then dispatches an event or leaves them for this drain.
  useEffect(() => {
    let disposed = false;

    const acceptShare = (payload: AndroidSharedPayload) => {
      if (disposed) return;
      const { files } = payload;
      if (files.length === 0) return;

      setTab("transfer");
      setTransferMode("send");
      feedbackRef.current?.tap();

      void addPaths(files.map((file) => file.path));
      pushToast(
        "Shared to OpenDrop",
        files.length === 1
          ? "1 file is staged and ready to send."
          : `${files.length} files are staged and ready to send.`,
        "success",
      );
    };

    const poll = () => acceptShare(consumePendingShare());

    // Cold-start copies can still be running when React first mounts, so poll
    // once more shortly after in addition to the native completion event.
    poll();
    const earlyPoll = window.setTimeout(poll, 800);
    const unsubscribe = subscribeToSharedItems(acceptShare);
    const onVisible = () => {
      if (document.visibilityState === "visible") poll();
    };
    document.addEventListener("visibilitychange", onVisible);

    return () => {
      disposed = true;
      unsubscribe();
      window.clearTimeout(earlyPoll);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [addPaths, pushToast]);

  // Android pushes notifications and clipboard text through
  // `window.__opendropNative`; forward them into the encrypted iroh control
  // channel. Every call is a no-op on desktop.
  useEffect(() => {
    const unsubscribeNotifications = subscribeToPhoneNotifications(
      (notification) => {
        addPhoneNotification(notification);
        void invoke<number>("push_phone_notification", { notification }).catch(
          (err) => console.warn("opendrop: phone notification sync failed", err),
        );
        pushToast(
          notification.app_name || "Phone notification",
          previewText(notification.text || notification.title) || "New message",
        );
        feedbackRef.current?.tap();
      },
    );

    // Apply the same blank/size policy and remote-echo guard as Rust. The
    // native shell already gates automatic captures on the live switch; the
    // check here also covers older shells and the manual Quick Settings tile.
    const pushClipboard = (text: string) => {
      void shouldSyncLocalClipboard(text)
        .then((allowed) => {
          if (!allowed) return null;
          return invoke<number>("push_clipboard_text", { text });
        })
        .then((count) => {
          if (count && count > 0) {
            pushToast(
              "Clipboard sent",
              `Pushed to ${count} device${count === 1 ? "" : "s"}.`,
              "success",
            );
          }
        })
        .catch((err) => {
          console.warn("opendrop: clipboard sync failed", err);
        });
    };

    const unsubscribeClipboard = subscribeToClipboardChanges((text) => {
      if (!getLiveClipboardConfig().enabled) return;
      pushClipboard(text);
    });
    // The Quick Settings tile is an explicit action: it pushes even when live
    // capture is switched off.
    const unsubscribeManualClipboard =
      subscribeToManualClipboardPushes(pushClipboard);

    return () => {
      unsubscribeNotifications();
      unsubscribeClipboard();
      unsubscribeManualClipboard();
    };
  }, [addPhoneNotification, pushToast]);

  const sendToPeer = useCallback(
    async (peer: PeerDevice, paths: string[]): Promise<boolean> => {
      if (paths.length === 0) return false;
      setBusyPeerId(peer.endpoint_id);
      try {
        const transferId = await invoke<string>("send_paths", {
          paths,
          peer_id: peer.endpoint_id,
        });
        const directPaths = paths.filter((path) => path.includes("/staged_fd_"));
        if (directPaths.length > 0) {
          transferContentPathsRef.current.set(transferId, directPaths);
          const terminalStatus = terminalSendStatusesRef.current.get(transferId);
          if (terminalStatus && terminalStatus !== "failed") {
            transferContentPathsRef.current.delete(transferId);
            terminalSendStatusesRef.current.delete(transferId);
            releaseAndroidPaths(directPaths);
          }
        }
        // Remember how to resend this exact transfer for the Retry button.
        retryActions.current.set(transferId, () => void sendToPeerRef.current?.(peer, paths));
        pushToast("Offer sent", `Waiting for ${peer.name} to accept.`);
        return true;
      } catch (err) {
        feedbackRef.current?.error();
        pushToast("Could not start the transfer", humanizeError(String(err)), "danger");
        return false;
      } finally {
        setBusyPeerId(null);
      }
    },
    [pushToast],
  );

  const sendToPeerRef = useRef<typeof sendToPeer>(undefined);
  sendToPeerRef.current = sendToPeer;

  const sendToQuickShare = useCallback(
    async (
      peer: QuickSharePeer,
      paths: string[],
      text?: string,
    ): Promise<boolean> => {
      if (paths.length === 0 && !text) return false;
      setBusyPeerId(peer.endpoint_id);
      try {
        const transferId = await invoke<string>("send_to_quickshare", {
          peer_id: peer.endpoint_id,
          paths,
          text: text ?? null,
        });
        const directPaths = paths.filter((path) => path.includes("/staged_fd_"));
        if (directPaths.length > 0) {
          transferContentPathsRef.current.set(transferId, directPaths);
          const terminalStatus = terminalSendStatusesRef.current.get(transferId);
          if (terminalStatus && terminalStatus !== "failed") {
            transferContentPathsRef.current.delete(transferId);
            terminalSendStatusesRef.current.delete(transferId);
            releaseAndroidPaths(directPaths);
          }
        }
        retryActions.current.set(transferId, () =>
          void sendToQuickShareRef.current?.(peer, paths, text),
        );
        pushToast(
          "Quick Share request sent",
          `Waiting for ${peer.name} to accept. Compare the PIN on both screens.`,
        );
        return true;
      } catch (err) {
        feedbackRef.current?.error();
        pushToast(
          "Could not start the Quick Share transfer",
          humanizeError(String(err)),
          "danger",
        );
        return false;
      } finally {
        setBusyPeerId(null);
      }
    },
    [pushToast],
  );

  const tapQuickSharePeer = useCallback(
    async (peer: QuickSharePeer) => {
      const current = stagedRef.current;
      if (current.length > 0) {
        const paths = current.map((item) => item.path);
        const sent = await sendToQuickShare(peer, paths);
        if (sent) {
          // Tell Rust the tray no longer owns the temp archives; the transfer
          // task still holds its own reference until the last byte lands.
          void invoke("cleanup_staged_paths", { paths }).catch(() => undefined);
          setStaged([]);
        }
        return;
      }

      setBusyPeerId(peer.endpoint_id);
      try {
        const selection = await open({
          multiple: true,
          title: `Send to ${peer.name}`,
        });
        const paths = await resolveAndroidPaths(normalizeSelection(selection));
        if (paths.length > 0) {
          const sent = await sendToQuickShare(peer, paths);
          if (!sent) releaseAndroidPaths(paths);
        }
      } catch (err) {
        pushToast(
          "Could not open the file picker",
          humanizeError(String(err)),
          "danger",
        );
      } finally {
        setBusyPeerId(null);
      }
    },
    [pushToast, sendToQuickShare],
  );

  // Pick files or folders from anywhere (shortcuts included) and stage them on
  // the Transfer view, where the staging tray lives.
  const pickPaths = useCallback(
    async (kind: StagedKind) => {
      try {
        const selection = await open({
          multiple: true,
          directory: kind === "folder",
          // Extend the fs scope to subfolders, otherwise measuring a folder
          // only reports its top level.
          recursive: kind === "folder",
          title:
            kind === "folder"
              ? "Add folders to OpenDrop"
              : "Add files to OpenDrop",
        });
        const paths = normalizeSelection(selection);
        if (paths.length === 0) return;
        setTab("transfer");
        setTransferMode("send");
        feedbackRef.current?.tap();
        await addPaths(paths, kind);
      } catch (err) {
        pushToast(
          "Could not open the file picker",
          humanizeError(String(err)),
          "danger",
        );
      }
    },
    [addPaths, pushToast],
  );

  // One selection, every paired device. The engine ref-counts the staged
  // copies, so parallel sends cannot delete each other's input mid-transfer.
  const sendToAll = useCallback(async () => {
    const paths = stagedRef.current.map((item) => item.path);
    const targets = peers.filter((peer) => peer.is_paired);
    if (paths.length === 0 || targets.length === 0) return;

    const results = await Promise.all(
      targets.map((peer) => sendToPeer(peer, paths)),
    );
    if (results.every(Boolean)) {
      // The transfer tasks keep their own reference, so dropping the tray's
      // claim here only deletes an archive once every session has finished.
      void invoke("cleanup_staged_paths", { paths }).catch(() => undefined);
      setStaged([]);
      pushToast(
        "Offered to every device",
        `${targets.length} paired device${targets.length === 1 ? "" : "s"} can accept the transfer.`,
        "success",
      );
    }
  }, [peers, pushToast, sendToPeer]);

  const sheetOpen = pairOpen || pairRequests.length > 0 || offers.length > 0 || backgroundSetupOpen;
  const updateOpen = !sheetOpen && transfers.length === 0 && updater.bannerVisible &&
    !!updater.info && !updater.error &&
    ["available", "downloading", "installing", "ready"].includes(updater.phase);

  // One step along the bottom-pill order. Swiping left advances, swiping right
  // goes back; both ends clamp instead of wrapping so Settings stays last.
  const stepTab = useCallback(
    (direction: -1 | 1) => {
      const next = adjacentTabId(tab, direction);
      if (next === tab) return;
      feedback.tap();
      if (next === "settings") setSettingsCategory(null);
      setTab(next);
    },
    [feedback, tab],
  );

  // Horizontal swipe on the content area, disabled while a sheet is up.
  const mainRef = useSwipeNavigation<HTMLElement>({
    enabled: booted && !!identity && !sheetOpen && !updateOpen,
    onSwipeLeft: () => stepTab(1),
    onSwipeRight: () => stepTab(-1),
  });

  // Desktop shortcuts. Skipped while typing and while a sheet owns the screen,
  // so they can never fire behind a modal or inside a text field.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (updateOpen || !(event.metaKey || event.ctrlKey) || event.altKey) return;

      const target = event.target as HTMLElement | null;
      const tag = target?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || target?.isContentEditable) {
        return;
      }

      const shortcut = Number(event.key) - 1;
      if (
        event.key.length === 1 &&
        Number.isInteger(shortcut) &&
        shortcut >= 0 &&
        shortcut < TABS.length
      ) {
        event.preventDefault();
        if (TABS[shortcut].id === "settings") setSettingsCategory(null);
        setTab(TABS[shortcut].id);
        return;
      }
      if (event.key === ",") {
        event.preventDefault();
        setSettingsCategory(null);
        setTab("settings");
        return;
      }
      if (event.key.toLowerCase() === "o" && !sheetOpen) {
        event.preventDefault();
        void pickPaths(event.shiftKey ? "folder" : "file");
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [pickPaths, sheetOpen, updateOpen]);

  // Android hardware Back. The shell asks whether anything is left to do; when
  // it is, it dispatches `opendrop-back` instead of leaving the app, allowing
  // pairing, navigation, and Receive mode to unwind before the app exits.
  useEffect(() => {
    setBackHandled(
      updateOpen || resolveBackAction(tab, transferMode, pairOpen, settingsCategory !== null) !==
        "exit",
    );
  }, [tab, transferMode, pairOpen, settingsCategory, updateOpen]);

  useEffect(
    () =>
      subscribeToBack(() => {
        if (updateOpen) {
          updater.dismiss();
          return;
        }
        const action = resolveBackAction(
          tab,
          transferMode,
          pairOpen,
          settingsCategory !== null,
        );
        if (action === "settings-home") {
          setSettingsCategory(null);
          return;
        }
        if (action === "close-pair") {
          setPairOpen(false);
          setPendingPairSas(null);
          setPairPrefill(null);
          return;
        }
        if (action === "transfer") {
          setTab("transfer");
          return;
        }
        if (action === "send") setTransferMode("send");
      }),
    [pairOpen, tab, transferMode, settingsCategory, updateOpen, updater.dismiss],
  );

  const cancelTransfer = useCallback(
    async (transferId: string) => {
      try {
        await invoke("cancel_transfer", { transfer_id: transferId });
        feedbackRef.current?.tap();
      } catch (err) {
        pushToast("Could not cancel the transfer", humanizeError(String(err)), "danger");
      }
    },
    [pushToast],
  );

  const sendToQuickShareRef = useRef<typeof sendToQuickShare>(undefined);
  sendToQuickShareRef.current = sendToQuickShare;

  const retryTransfer = useCallback(
    (transferId: string) => {
      const retry = retryActions.current.get(transferId);
      retryActions.current.delete(transferId);
      transferContentPathsRef.current.delete(transferId);
      terminalSendStatusesRef.current.delete(transferId);
      setTransfers((current) =>
        current.filter((item) => item.transfer_id !== transferId),
      );
      if (retry) {
        feedbackRef.current?.tap();
        retry();
      }
    },
    [],
  );

  const tapPeer = useCallback(
    async (peer: PeerDevice) => {
      const current = stagedRef.current;
      if (current.length > 0) {
        const paths = current.map((item) => item.path);
        const sent = await sendToPeer(peer, paths);
        if (sent) {
          void invoke("cleanup_staged_paths", { paths }).catch(() => undefined);
          setStaged([]);
        }
        return;
      }

      // No staged items: pick first, then offer immediately.
      setBusyPeerId(peer.endpoint_id);
      try {
        const selection = await open({
          multiple: true,
          title: `Send to ${peer.name}`,
        });
        // Android exposes seekable picker documents through retained file
        // descriptors, so they need no source-sized cache copy.
        const paths = await resolveAndroidPaths(normalizeSelection(selection));
        if (paths.length > 0) {
          const sent = await sendToPeer(peer, paths);
          if (!sent) releaseAndroidPaths(paths);
        }
      } catch (err) {
        pushToast("Could not open the file picker", humanizeError(String(err)), "danger");
      } finally {
        setBusyPeerId(null);
      }
    },
    [pushToast, sendToPeer],
  );

  // Manual IP/Tailscale connect bypasses mDNS. The backend probes the peer,
  // registers its direct address with iroh and remembers the endpoint, so the
  // list only has to be refreshed afterwards.
  const connectManualPeer = useCallback(
    async (address: string): Promise<PeerDevice> => {
      const peer = await invoke<PeerDevice>("connect_manual_peer", { address });
      await refreshPeers();
      feedbackRef.current?.success();
      pushToast(
        "Direct connection ready",
        `${peer.name} · ${address}`,
        "success",
      );
      return peer;
    },
    [pushToast, refreshPeers],
  );

  const removePeer = useCallback(
    async (peer: PeerDevice) => {
      try {
        const removed = await invoke<boolean>("remove_paired_peer", {
          endpoint_id: peer.endpoint_id,
        });
        if (removed) {
          pushToast("Device removed", `${peer.name} is no longer paired.`);
        }
        await refreshPeers();
      } catch (err) {
        feedbackRef.current?.error();
        pushToast("Could not remove the device", humanizeError(String(err)), "danger");
      }
    },
    [pushToast, refreshPeers],
  );

  // Show the background-sync explainer once after the first successful pair;
  // Settings can reopen it later.
  const openBackgroundSetupOnce = useCallback(() => {
    const platform = currentPlatform();
    if (platform !== "macos" && platform !== "android") return;
    try {
      if (window.localStorage.getItem(BACKGROUND_SETUP_SEEN_KEY) === "true") {
        return;
      }
      window.localStorage.setItem(BACKGROUND_SETUP_SEEN_KEY, "true");
    } catch {
      // Storage denied: still show the explainer for this session.
    }
    setBackgroundSetupOpen(true);
  }, []);

  const handlePaired = useCallback(
    (peer: PeerDevice, nickname?: string) => {
      setPairOpen(false);
      setPendingPairSas(null);
      setPeers((current) => {
        const found = current.some(
          (item) => item.endpoint_id === peer.endpoint_id,
        );
        return found
          ? current.map((item) =>
              item.endpoint_id === peer.endpoint_id ? peer : item,
            )
          : [...current, peer];
      });
      pushToast(
        "Device paired",
        `${nickname?.trim() || peer.name} can now receive files on any network.`,
        "success",
      );
      openBackgroundSetupOnce();
    },
    [openBackgroundSetupOnce, pushToast],
  );

  const respondToPairRequest = useCallback(
    async (approve: boolean) => {
      const request = pairRequest;
      if (!request || respondingPair) return;

      setRespondingPair(true);
      try {
        await invoke("respond_to_pair_request", {
          request_id: request.request_id,
          approve,
        });
        setPairRequests((queue) =>
          queue.filter((item) => item.request_id !== request.request_id),
        );
        if (!approve) {
          feedbackRef.current?.tap();
          pushToast("Pairing declined", `${request.name} was not paired.`);
        }
      } catch (err) {
        const message = String(err);
        // A request that already timed out (60 s) can never be answered, and
        // leaving it at the head of the queue would block every later one.
        if (/no longer pending|expired/i.test(message)) {
          setPairRequests((queue) =>
            queue.filter((item) => item.request_id !== request.request_id),
          );
        }
        pushToast("Could not answer the pairing request", humanizeError(message), "danger");
      } finally {
        setRespondingPair(false);
      }
    },
    [pairRequest, pushToast, respondingPair],
  );

  const clearHistory = useCallback(async () => {
    setClearingHistory(true);
    try {
      await invoke("clear_transfer_history");
      setHistory([]);
      exportedTransfers.current.clear();
      feedbackRef.current?.success();
      pushToast("History cleared", "Local transfer records were removed.");
    } catch (err) {
      feedbackRef.current?.error();
      pushToast("Could not clear history", humanizeError(String(err)), "danger");
    } finally {
      setClearingHistory(false);
    }
  }, [pushToast]);

  const cleanupPartials = useCallback(async () => {
    if (cleanupBusy) return;
    setCleanupBusy(true);
    try {
      const cleaned = await invoke<PartialCleanup>("cleanup_partial_files");
      await loadStorage();
      feedbackRef.current?.success();
      pushToast(
        "Partial files cleaned up",
        cleaned.files > 0
          ? `Removed ${cleaned.files} leftover ${cleaned.files === 1 ? "file" : "files"} (${formatBytes(cleaned.bytes)}).`
          : "No leftover partial files were found.",
        "success",
      );
    } catch (err) {
      feedbackRef.current?.error();
      pushToast(
        "Could not clean up partial files",
        humanizeError(String(err)),
        "danger",
      );
    } finally {
      setCleanupBusy(false);
    }
  }, [cleanupBusy, loadStorage, pushToast]);

  const respondToOffer = useCallback(
    async (accept: boolean, conflictPolicy: ConflictPolicy = "keep") => {
      const offer = offersRef.current[0];
      // A second click can land before the disabled button re-renders; answer
      // the offer once, or the backend reports it as already answered.
      if (!offer || responding) return;
      setResponding(true);
      let finished = false;
      try {
        if (accept) {
          await invoke("respond_to_offer", {
            transfer_id: offer.transfer_id,
            accept: true,
            conflict_policy: conflictPolicy,
          });
          feedbackRef.current?.success();
          pushToast(
            "Transfer accepted",
            `${offer.sender_name}'s files are on the way.`,
            "success",
          );
        } else {
          await invoke("decline_offer", {
            transfer_id: offer.transfer_id,
          });
          feedbackRef.current?.tap();
          pushToast(
            "Transfer declined",
            `Nothing was saved from ${offer.sender_name}.`,
          );
        }
        // The offer is answered for good, so take it off the sheet. Without
        // this the sheet stayed on screen showing Accept/Decline until the
        // user pressed one again and got an "already answered" error.
        finished = true;
      } catch (err) {
        const message = String(err);
        // An offer that expired or was already answered is gone for good; any
        // other failure must keep it on screen so it can be answered again.
        finished = /not awaiting a decision|expired/i.test(message);
        feedbackRef.current?.error();
        pushToast("Could not answer the offer", humanizeError(message), "danger");
      } finally {
        if (finished) {
          setOffers((queue) =>
            queue.filter((item) => item.transfer_id !== offer.transfer_id),
          );
        }
        setResponding(false);
      }
    },
    [pushToast, responding],
  );

  // Android keeps received files in app-private storage; mirror the finished
  // transfer into the public Download/OpenDrop folder so it is actually
  // reachable from the Files app and Gallery.
  const exportReceived = useCallback(async (transferId: string) => {
    // Claim the transfer before the first await so a duplicate completion
    // event cannot start a second copy of the same file.
    if (exportedTransfers.current.has(transferId)) return;
    exportedTransfers.current.add(transferId);

    // The completion event is emitted just before the history record is
    // written, so poll briefly for the saved path instead of racing it.
    for (let attempt = 0; attempt < 6; attempt += 1) {
      try {
        const records = await invoke<TransferRecord[]>("get_transfer_history");
        const record = records.find(
          (entry) =>
            entry.transfer_id === transferId && entry.direction === "receive",
        );
        if (record) {
          // Mirror only what this transfer wrote. Passing the whole download
          // directory made a completed multi-file transfer re-copy every
          // earlier download stored there.
          const sources =
            record.saved_paths && record.saved_paths.length > 0
              ? record.saved_paths
              : record.saved_path
                ? [record.saved_path]
                : [];
          if (sources.length === 0) return;

          let copied = false;
          for (const source of sources) {
            // A folder keeps its name in Download/OpenDrop; the native copy
            // flattens a directory into the sub-path it is given.
            const subdir = (await isDirectoryPath(source))
              ? basename(source)
              : "";
            if (await exportReceivedToDownloads(source, subdir)) copied = true;
          }
          // Android keeps the original in app storage; tell the user where the
          // copy that Files/Gallery can actually see ended up.
          if (copied) {
            pushToast(
              "Saved to Download/OpenDrop",
              basename(record.saved_path ?? sources[0]),
            );
          }

          // Android: also publish images and videos into the gallery, where the
          // user actually expects a received photo or clip to appear.
          if (isAndroid() && isGalleryAutoSaveEnabled()) {
            const media = receivedMediaFiles(record, sources);
            let saved = 0;
            for (const file of media) {
              if (saveMediaToGallery(file.path, file.mime, file.name)) {
                saved += 1;
              }
            }
            if (saved > 0) {
              pushToast(
                "Saved to Gallery",
                saved === 1
                  ? media[0].name
                  : `${saved} media files are in Pictures/OpenDrop and Movies/OpenDrop.`,
                "success",
              );
            }
          }
          return;
        }
      } catch {
        // Best effort: the file is already saved in app storage.
      }
      await new Promise<void>((resolve) => window.setTimeout(resolve, 400));
    }
  }, [pushToast]);

  const applyProgress = useCallback((events: TransferProgressEvent[]) => {
    if (events.length === 0) return;
    setTransfers((current) => {
      let next = current;
      for (const event of events) {
        const others = next.filter(
          (item) => item.transfer_id !== event.transfer_id,
        );
        // Never let a running transfer push a terminal event out of the list:
        // the banner would otherwise stay stuck on a status the user already
        // watched resolve.
        const active = others.filter(
          (item) => !TERMINAL.includes(item.status),
        );
        const finished = others.filter((item) =>
          TERMINAL.includes(item.status),
        );
        next = [event, ...active, ...finished].slice(0, 4);
      }
      return next;
    });
  }, []);

  const flushProgress = useCallback(() => {
    progressFrame.current = null;
    if (pendingProgress.current.size === 0) return;
    const events = [...pendingProgress.current.values()];
    pendingProgress.current.clear();
    applyProgress(events);
  }, [applyProgress]);

  const handleProgress = useCallback(
    (event: TransferProgressEvent) => {
      if (!event) return;

      if (!TERMINAL.includes(event.status)) {
        pendingProgress.current.set(event.transfer_id, event);
        if (progressFrame.current === null) {
          progressFrame.current = window.requestAnimationFrame(flushProgress);
        }
        return;
      }

      // Terminal events must not sit behind a queued frame: apply everything
      // buffered first, then this event, so the final state always wins.
      if (progressFrame.current !== null) {
        window.cancelAnimationFrame(progressFrame.current);
        progressFrame.current = null;
      }
      const queued = [...pendingProgress.current.values()];
      pendingProgress.current.clear();
      applyProgress([...queued, event]);

      const sourcePaths = transferContentPathsRef.current.get(event.transfer_id);
      if (event.direction === "send") {
        terminalSendStatusesRef.current.set(event.transfer_id, event.status);
      }
      if (sourcePaths && event.status !== "failed") {
        transferContentPathsRef.current.delete(event.transfer_id);
        terminalSendStatusesRef.current.delete(event.transfer_id);
        const stillInUse = new Set(
          [...transferContentPathsRef.current.values()].flat(),
        );
        releaseAndroidPaths(sourcePaths.filter((path) => !stillInUse.has(path)));
      }

      // The PIN was only needed while Android waited for the user; once the
      // transfer resolves there is nothing left to compare.
      if (event.direction === "send") {
        setOutboundPin((current) =>
          current?.transfer_id === event.transfer_id ? null : current,
        );
      }

      if (event.status === "completed") {
        if (event.direction === "receive") void exportReceived(event.transfer_id);
        feedbackRef.current?.success();
        pushToast(
          event.direction === "receive" ? "Transfer received" : "Transfer sent",
          event.file_name,
          "success",
        );
      } else if (event.status === "failed") {
        feedbackRef.current?.error();
        pushToast(
          "Transfer failed",
          event.error ?? event.file_name,
          "danger",
        );
      } else if (event.status === "cancelled") {
        pushToast("Transfer cancelled", event.file_name);
      } else {
        pushToast("Offer declined", event.file_name);
      }

      void loadStorage();
      schedule(() => void loadHistory(), 700);
      schedule(() => {
        setTransfers((current) =>
          current.filter(
            (item) =>
              !(
                item.transfer_id === event.transfer_id &&
                TERMINAL.includes(item.status)
              ),
          ),
        );
      }, 6500);
    },
    [
      applyProgress,
      exportReceived,
      flushProgress,
      loadHistory,
      loadStorage,
      pushToast,
      schedule,
    ],
  );

  useEffect(() => {
    return () => {
      if (progressFrame.current !== null) {
        window.cancelAnimationFrame(progressFrame.current);
        progressFrame.current = null;
      }
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisteners: UnlistenFn[] = [];

    async function subscribe() {
      const active = await Promise.all([
        listen<PeerDevice[]>("peers-updated", (event) => {
          if (!Array.isArray(event.payload)) return;
          setPeers(event.payload);
        }),
        listen<QuickSharePeer[]>("quickshare-peers-updated", (event) => {
          if (!Array.isArray(event.payload)) return;
          setQuickSharePeers(event.payload);
        }),
        listen<OutboundPinEvent>("outbound-pin", (event) => {
          if (!event.payload) {
            setOutboundPin(null);
            return;
          }
          setOutboundPin(event.payload);
          pushToast(
            `Quick Share PIN ${event.payload.pin}`,
            `Confirm this code on ${event.payload.peer_name}.`,
            "neutral",
          );
        }),
        listen<AppSettings>("settings-updated", (event) => {
          if (!event.payload || pendingSaves.current > 0) return;
          settingsRef.current = event.payload;
          setSettings(event.payload);
        }),
        listen<TransferProgressEvent>("transfer-progress", (event) => {
          handleProgress(event.payload);
        }),
        listen<TransferOffer>("incoming-offer", (event) => {
          if (!event.payload?.transfer_id) return;
          void loadStorage();
          const pending = offersRef.current;
          if (
            pending.some(
              (item) => item.transfer_id === event.payload.transfer_id,
            )
          ) {
            return;
          }
          if (pending.length >= MAX_PENDING_OFFERS) {
            // Answer the overflow now instead of leaving the sender to sit out
            // its five-minute decision timeout behind a sheet nobody will ever
            // see. Declining twice is harmless; the second call just errors.
            void invoke("decline_offer", {
              transfer_id: event.payload.transfer_id,
            }).catch(() => undefined);
            return;
          }
          setOffers((queue) =>
            queue.some(
              (item) => item.transfer_id === event.payload.transfer_id,
            )
              ? queue
              : [...queue, event.payload],
          );
          feedbackRef.current?.tap();
        }),
        listen<PhoneNotification>("phone-notification", (event) => {
          if (!event.payload) return;
          addPhoneNotification(event.payload);
          pushToast(
            event.payload.app_name || "Phone notification",
            previewText(event.payload.text || event.payload.title) || "New message",
          );
          feedbackRef.current?.tap();
        }),
        listen<string>("phone-notification-removed", (event) => {
          if (!event.payload) return;
          setPhoneNotifications((current) =>
            current.filter((item) => item.id !== event.payload),
          );
        }),
        listen<ClipboardSyncedEvent>("clipboard-synced", (event) => {
          if (!event.payload) return;
          // Remember the digest before writing so the local watcher cannot
          // echo this remote value back to the peer that sent it.
          void noteAppliedRemoteClipboard(event.payload.text);
          if (!isAndroid() || document.visibilityState === "visible") {
            writeAndroidClipboard(event.payload.text);
            if (isAndroid()) {
              void invoke("ack_pending_android_clipboard", {
                text: event.payload.text,
              }).catch(() => undefined);
            }
          }
          pushToast(
            "Clipboard synced",
            previewText(event.payload.text) || "Copied to this device.",
          );
          feedbackRef.current?.tap();
        }),
        // Android only: Rust cannot touch `ClipboardManager`, so the receiver
        // asks this WebView bridge to perform the local write. While hidden,
        // the bounded pending queue + notification action handle it instead.
        listen<string>("remote-clipboard-sync", (event) => {
          if (!event.payload) return;
          void noteAppliedRemoteClipboard(event.payload);
          if (!isAndroid() || document.visibilityState === "visible") {
            writeAndroidClipboard(event.payload);
            if (isAndroid()) {
              void invoke("ack_pending_android_clipboard", {
                text: event.payload,
              }).catch(() => undefined);
            }
          }
        }),
        listen<PairRequestEvent>("incoming-pair-request", (event) => {
          if (!event.payload?.request_id) return;
          setPairRequests((queue) =>
            queue.some(
              (item) => item.request_id === event.payload.request_id,
            )
              ? queue
              : [...queue, event.payload],
          );
          feedbackRef.current?.tap();
        }),
        listen<PairPendingEvent>("outgoing-pair-pending", (event) => {
          if (!event.payload) return;
          setPendingPairSas(event.payload.sas_code);
        }),
        // "Send Files…" in the tray menu asks the WebView to land on the Send
        // tab after the window is revealed.
        listen<string>("tray-navigate", (event) => {
          switch (event.payload) {
            case "send":
              setTab("transfer");
              setTransferMode("send");
              break;
            case "settings":
              setSettingsCategory(null);
              setTab("settings");
              break;
            case "devices":
              setTab("devices");
              break;
            default:
              break;
          }
        }),
        listen<string>("peer-paired", (event) => {
          if (!event.payload) return;
          setPendingPairSas(null);
          feedbackRef.current?.success();
          pushToast(
            "Device paired",
            `${event.payload} is now trusted on any network.`,
            "success",
          );
          void refreshPeers();
          openBackgroundSetupOnce();
        }),
      ]);

      if (disposed) {
        for (const unlisten of active) unlisten();
      } else {
        unlisteners = active;
      }
    }

    void subscribe().catch((err) => {
      console.error("opendrop: event subscription failed", err);
    });

    return () => {
      disposed = true;
      for (const unlisten of unlisteners) unlisten();
    };
  }, [
    addPhoneNotification,
    handleProgress,
    loadStorage,
    openBackgroundSetupOnce,
    pushToast,
    refreshPeers,
  ]);

  const refreshEverything = useCallback(async () => {
    setRefreshing(true);
    const minimumSpin = new Promise((resolve) => window.setTimeout(resolve, 540));
    try {
      const [
        nextIdentity,
        nextSettings,
        nextPeers,
        nextQuickSharePeers,
        nextNotifications,
      ] = await Promise.all([
        invoke<Identity>("get_identity"),
        invoke<AppSettings>("get_settings"),
        invoke<PeerDevice[]>("get_peers"),
        invoke<QuickSharePeer[]>("get_quickshare_peers"),
        invoke<PhoneNotification[]>("get_phone_notifications").catch(
          () => null,
        ),
      ]);
      settingsRef.current = nextSettings;
      setIdentity(nextIdentity);
      setSettings(nextSettings);
      setPeers(nextPeers);
      setQuickSharePeers(nextQuickSharePeers);
      if (nextNotifications) setPhoneNotifications(nextNotifications);
      await loadHistory();
      await loadStorage();
      // Views that own their data (Clipboard's recent clips) refetch on this.
      setRefreshNonce((nonce) => nonce + 1);
      // Pull the latest system clipboard into the live log as well, so the
      // Clipboard tab reflects what is on the device right now.
      if (isAndroid() && getLiveClipboardConfig().enabled) {
        syncAndroidClipboardNow();
      }
    } catch (err) {
      pushToast("Refresh failed", humanizeError(String(err)), "danger");
    } finally {
      await minimumSpin;
      setRefreshing(false);
    }
  }, [loadHistory, loadStorage, pushToast]);

  // ⌘R / Ctrl+R runs the same refresh as the header's reload button instead of
  // reloading the WebView. A full reload tears down the event listeners that
  // keep clipboard sync, devices and transfers live, so it looked like the app
  // had stopped updating until the user navigated away and back.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.altKey || event.shiftKey) {
        return;
      }
      if (event.key.toLowerCase() !== "r") return;

      const target = event.target as HTMLElement | null;
      const tag = target?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || target?.isContentEditable) {
        return;
      }

      event.preventDefault();
      if (!refreshing) void refreshEverything();
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [refreshEverything, refreshing]);

  const retryBoot = useCallback(() => {
    void loadCore();
    void loadHistory(true);
  }, [loadCore, loadHistory]);

  // Derived transfer state must be computed, and the wake-lock effects
  // declared, before any early return below. Hooks after a conditional return
  // change the hook count between the boot render and the app render, which
  // React rejects with "Rendered more hooks than during the previous render".
  // `transfers` is ordered newest event first, so the last entry that is still
  // running is the transfer that started earliest. Following that one keeps the
  // banner from flickering between simultaneous transfers (Send to all) and
  // keeps the wake lock alive until the last of them finishes.
  const activeTransfer =
    [...transfers]
      .reverse()
      .find((item) => !TERMINAL.includes(item.status)) ?? null;
  const currentTransfer = activeTransfer ?? transfers[0] ?? null;
  const transferActive = Boolean(activeTransfer);

  // Hold a wake lock while an offer or live transfer is in flight so the
  // screen never sleeps mid-send (native window flag on Android, Web API
  // elsewhere). Also drop it if the app unmounts mid-transfer.
  useEffect(() => {
    setKeepScreenOn(transferActive);
  }, [transferActive]);
  useEffect(() => () => setKeepScreenOn(false), []);

  // Android: promote the transfer to a foreground service so One UI cannot
  // suspend the QUIC socket when the screen locks or the user switches apps.
  // Progress updates are throttled to ~250 ms; the service stops as soon as no
  // transfer is preparing/offering/transferring.
  useEffect(() => {
    if (!isAndroid()) return;

    if (!activeTransfer) {
      if (transferServiceActive.current) {
        transferServiceActive.current = false;
        stopTransferService();
      }
      return;
    }

    const percent =
      activeTransfer.total_bytes > 0
        ? Math.min(
            100,
            Math.round(
              (activeTransfer.bytes_transferred / activeTransfer.total_bytes) * 100,
            ),
          )
        : 0;
    const peer = activeTransfer.peer_name?.trim() || "OpenDrop peer";
    const title =
      activeTransfer.direction === "send"
        ? `Sending to ${peer}`
        : `Receiving from ${peer}`;
    const count = activeTransfer.item_count ?? 0;
    const speed =
      activeTransfer.status === "transferring" && activeTransfer.speed_bps > 0
        ? ` · ${formatMbps(activeTransfer.speed_bps)}`
        : "";
    const detail = `${activeTransfer.file_name}${
      count > 1 ? ` · ${count} items` : ""
    } · ${percent}%${speed}`;

    const now = Date.now();
    if (!transferServiceActive.current) {
      transferServiceActive.current = true;
      transferServiceUpdatedAt.current = now;
      startTransferService(title, detail);
      return;
    }
    if (now - transferServiceUpdatedAt.current < 250) return;
    transferServiceUpdatedAt.current = now;
    updateTransferService(title, detail, percent);
  }, [activeTransfer]);

  useEffect(
    () => () => {
      if (transferServiceActive.current) {
        transferServiceActive.current = false;
        stopTransferService();
      }
    },
    [],
  );

  // The notification's Cancel action reaches the WebView two ways: a warm
  // activity gets the DOM event, a destroyed one leaves a claim that is read
  // once on boot. Both abort every running leg through the normal cancel
  // command so the peer is notified too.
  const cancelActiveTransfers = useCallback(() => {
    for (const item of transfersRef.current) {
      if (!TERMINAL.includes(item.status)) {
        void cancelTransfer(item.transfer_id);
      }
    }
  }, [cancelTransfer]);

  useEffect(() => {
    if (!isAndroid()) return;
    return subscribeToTransferCancel(cancelActiveTransfers);
  }, [cancelActiveTransfers]);

  // Swiping a notification away on the phone drops it from the visible feed.
  useEffect(() => {
    if (!isAndroid()) return;
    return subscribeToNotificationRemoved((key) => {
      setPhoneNotifications((current) =>
        current.filter((item) => item.id !== key),
      );
    });
  }, []);

  useEffect(() => {
    if (!isAndroid()) return;
    if (consumePendingTransferCancel()) setColdCancelPending(true);
  }, []);

  // Progress events for a transfer kept alive by the foreground service may
  // arrive a tick after mount, so wait for the first one before cancelling.
  // The timeout drops a stale claim instead of cancelling a later transfer.
  useEffect(() => {
    if (!coldCancelPending) return;
    if (transfers.some((item) => !TERMINAL.includes(item.status))) {
      setColdCancelPending(false);
      cancelActiveTransfers();
      return;
    }
    const timer = window.setTimeout(() => setColdCancelPending(false), 10_000);
    return () => window.clearTimeout(timer);
  }, [coldCancelPending, transfers, cancelActiveTransfers]);

  if (!booted) {
    return <BootScreen />;
  }

  if (bootError || !identity || !settings) {
    return (
      <BootScreen
        error={
          bootError ??
          "OpenDrop could not read the local engine identity. Try again."
        }
        onRetry={retryBoot}
      />
    );
  }

  const measuring =
    measuringCount > 0 || staged.some((item) => item.size === null);
  const stagedSize = staged.reduce((sum, item) => sum + (item.size ?? 0), 0);
  const pairedCount = peers.filter((peer) => peer.is_paired).length;
  const nearbyCount = peers.filter((peer) => peer.is_nearby_lan).length;
  const telemetry = activeTransfer
    ? `${connectionLabel(activeTransfer.connection_type)} · ${nearbyCount} nearby`
    : `Ready · ${nearbyCount} nearby`;

  function openCheck() {
    setSettingsCategory("check");
    setTab("settings");
  }

  const fitPage =
    tab === "activity" ||
    tab === "devices" ||
    tab === "settings";

  return (
    <div className="app-shell">
      <Header
        identity={identity}
        settings={settings}
        telemetry={telemetry}
        speedBps={activeTransfer?.speed_bps ?? 0}
        refreshing={refreshing}
        onRefresh={() => void refreshEverything()}
        nearbyCount={nearbyCount}
      />

      <div className="app-body">
        <DockNavigation
          activeTab={tab}
          stagedCount={staged.length}
          pairedCount={pairedCount}
          onTabChange={(next) => {
            if (next !== tab) feedback.tap();
            // Tapping Settings always lands on the category overview.
            if (next === "settings") setSettingsCategory(null);
            setTab(next);
          }}
        />

        <main
          className={`app-main${fitPage ? " is-fixed" : ""}`}
          id="main"
          ref={mainRef}
        >
          <div className="view-host" key={tab}>
            {tab !== "settings" && tab !== "transfer" && (
              <h1 className="page-title">
                {TABS.find((entry) => entry.id === tab)?.label}
              </h1>
            )}
            {tab === "transfer" && (
              <TransferView
                mode={transferMode}
                onModeChange={setTransferMode}
                sendContent={
                  <SendView
                    peers={peers}
                    quickSharePeers={quickSharePeers}
                    staged={staged}
                    totalSize={stagedSize}
                    measuring={measuring}
                    busyPeerId={busyPeerId}
                    feedback={feedback}
                    onAddPaths={addPaths}
                    onRemoveStaged={removeStaged}
                    onClearStaged={clearStaged}
                    onPeerTap={(peer) => void tapPeer(peer)}
                    onQuickShareTap={(peer) => void tapQuickSharePeer(peer)}
                    onSendAll={() => void sendToAll()}
                    onOpenCheck={
                      peers.some((peer) => peer.is_nearby_lan) ||
                      quickSharePeers.length > 0
                        ? undefined
                        : openCheck
                    }
                    onError={(message) =>
                      pushToast("Something went wrong", humanizeError(message), "danger")
                    }
                  />
                }
                receiveContent={
                  <ReceiveView
                    identity={identity}
                    theme={settings.theme}
                    feedback={feedback}
                    storage={storageInfo}
                    cleanupBusy={cleanupBusy}
                    onCleanupPartials={() => void cleanupPartials()}
                    onError={(message) =>
                      pushToast("Something went wrong", humanizeError(message), "danger")
                    }
                  />
                }
              />
            )}

            {tab === "activity" && (
              <ActivityView
                history={history}
                historyLoading={historyLoading}
                clearingHistory={clearingHistory}
                feedback={feedback}
                phoneNotifications={phoneNotifications}
                mutedNotificationApps={settings.muted_notification_apps}
                onClearNotifications={() => void clearPhoneNotifications()}
                onMuteApp={muteNotificationApp}
                onUnmuteApp={unmuteNotificationApp}
                onClearHistory={() => void clearHistory()}
                onError={(message) =>
                  pushToast("Something went wrong", humanizeError(message), "danger")
                }
              />
            )}

            {tab === "clipboard" && (
              <ClipboardView
                settings={settings}
                refreshNonce={refreshNonce}
                feedback={feedback}
                onOpenSettings={() => {
                  setSettingsCategory("clipboard");
                  setTab("settings");
                }}
                onError={(message) =>
                  pushToast("Something went wrong", humanizeError(message), "danger")
                }
              />
            )}

            {tab === "devices" && (
              <DevicesView
                peers={peers}
                quickSharePeers={quickSharePeers}
                feedback={feedback}
                onQuickShareSend={(peer) => void tapQuickSharePeer(peer)}
                onPairNew={() => {
                  setPendingPairSas(null);
                  setPairPrefill(null);
                  setPairOpen(true);
                }}
                onPairDiscovered={(peer) => {
                  setPendingPairSas(null);
                  setPairPrefill({
                    endpointId: peer.endpoint_id,
                    name: peer.name,
                  });
                  setPairOpen(true);
                }}
                onConnectManual={connectManualPeer}
                onRemove={(peer) => void removePeer(peer)}
                onOpenCheck={openCheck}
              />
            )}

            {tab === "settings" && (
              <Suspense
                fallback={
                  <div className="m3-card loading-card">
                    <LoadingRing size={40} label="Loading settings" />
                    Loading settings…
                  </div>
                }
              >
                <StudioView
                  settings={settings}
                  feedback={feedback}
                  updater={updater}
                  refreshNonce={refreshNonce}
                  onOpenDevices={() => setTab("devices")}
                  category={settingsCategory}
                  onCategoryChange={setSettingsCategory}
                  onSave={saveSettings}
                  onOpenBackgroundSetup={() => setBackgroundSetupOpen(true)}
                  onError={(message) =>
                    pushToast(
                      "Something went wrong",
                      humanizeError(message),
                      "danger",
                    )
                  }
                />
              </Suspense>
            )}
          </div>
        </main>
      </div>

      <TransferBanner
        transfer={currentTransfer}
        pin={
          outboundPin &&
          currentTransfer &&
          outboundPin.transfer_id === currentTransfer.transfer_id
            ? outboundPin.pin
            : null
        }
        onCancel={(transferId) => void cancelTransfer(transferId)}
        onRetry={
          currentTransfer?.direction === "send" &&
          retryActions.current.has(currentTransfer.transfer_id)
            ? retryTransfer
            : undefined
        }
      />

      {!sheetOpen && <UpdateBanner updater={updater} raised={Boolean(currentTransfer)} popup={updateOpen} />}

      <ToastStack toasts={toasts} onDismiss={dismissToast} />

      {pairOpen && (
        <Suspense fallback={null}>
          <PairModal
            feedback={feedback}
            identity={identity}
            theme={settings.theme}
            sasCode={pendingPairSas}
            incomingSas={pairRequest?.sas_code ?? null}
            prefill={pairPrefill}
            onClose={() => {
              setPairOpen(false);
              setPendingPairSas(null);
              setPairPrefill(null);
            }}
            onPaired={handlePaired}
            onManualConnect={connectManualPeer}
          />
        </Suspense>
      )}

      {backgroundSetupOpen && (
        <BackgroundSyncModal
          settings={settings}
          onClose={() => setBackgroundSetupOpen(false)}
        />
      )}

      {pairRequest && (
        <PairRequestModal
          request={pairRequest}
          responding={respondingPair}
          onApprove={() => void respondToPairRequest(true)}
          onDecline={() => void respondToPairRequest(false)}
        />
      )}

      {offers[0] && (
        <OfferModal
          key={offers[0].transfer_id}
          offer={offers[0]}
          responding={responding}
          storage={storageInfo}
          onAccept={(policy) => void respondToOffer(true, policy)}
          onDecline={() => void respondToOffer(false)}
        />
      )}
    </div>
  );
}

function connectionLabel(kind: TransferProgressEvent["connection_type"]): string {
  switch (kind) {
    case "direct":
      return "Direct";
    case "relay":
      return "Relay";
    case "connecting":
      return "Connecting";
    default:
      return "Linking";
  }
}

function BootScreen({
  error,
  onRetry,
}: {
  error?: string;
  onRetry?: () => void;
}) {
  return (
    <div className="boot-screen">
      <div className="boot-content">
        <span className="boot-mark" aria-hidden>
          <span />
          <span />
        </span>
        <h1>OpenDrop</h1>
        {error ? (
          <div className="boot-error" role="alert">
            <TriangleAlert size={18} />
            <span>{error}</span>
            {onRetry && (
              <button
                type="button"
                className="m3-button m3-button-filled"
                onClick={onRetry}
              >
                <RefreshCw size={15} />
                Try again
              </button>
            )}
          </div>
        ) : (
          <div className="boot-loading">
            <LoadingRing size={46} label="Starting OpenDrop" />
          </div>
        )}
      </div>
    </div>
  );
}
