/**
 * Bridge to OpenDrop's Android shell (`MainActivity.NativeBridge`).
 *
 * Everything here degrades to a no-op on macOS, iOS and browser previews so
 * the rest of the app can call it unconditionally.
 */

import type { PhoneNotification } from "../types";

export interface OpenDropAndroidBridge {
  /**
   * Resolve `content://` selections to readable app-owned paths. Seekable
   * documents use retained file descriptors; the native side answers through
   * `window.__opendropTransfers.resolve(id, json)`.
   */
  resolveContentUrisAsync(jsonArrayOfUris: string, callbackId: string): void;
  /** Release retained direct document handles after a selection is no longer needed. */
  releaseContentUris?(jsonArrayOfPaths: string): void;
  /** Drain files delivered through the Android Share Sheet. */
  consumePendingShare?(): string;
  /** Drain files delivered through the Android Share Sheet (legacy API). */
  consumePendingSharedFiles(): string;
  /**
   * Copy a received image/video into Pictures/OpenDrop or Movies/OpenDrop via
   * MediaStore. Returns `"ok"` or a user-facing error message. Missing on older
   * shells, so callers treat it as optional.
   */
  saveMediaToGallery?(
    filePath: string,
    mimeType: string,
    displayName: string,
  ): string;
  /** Dark icons on light bars (Paper) or light icons on dark bars. */
  setLightSystemBars?(light: boolean): void;
  /** System-bar and cutout insets as "top,right,bottom,left" in CSS px. */
  getSystemInsets?(): string;
  /** Keep the screen awake while a transfer is active. */
  setKeepScreenOn(enabled: boolean): void;
  /**
   * Copy a received file or folder into the public Download/OpenDrop folder on
   * a worker thread, answering through
   * `window.__opendropExports.resolve(id, path)`. Exporting a folder copies
   * every file, so a synchronous bridge call would freeze the WebView for the
   * whole copy.
   */
  exportToPublicDownloadsAsync?(
    sourcePath: string,
    relativeSubdir: string,
    callbackId: string,
  ): void;
  /**
   * Older shells only had a blocking copy. Kept as a fallback so a mismatched
   * APK still exports, just with a stall instead of a frozen UI.
   */
  exportToPublicDownloads?(sourcePath: string, relativeSubdir: string): string;
  /**
   * Hand a received file to another app. Android cannot open OpenDrop's
   * private files directory across apps, so the shell uses the public
   * Download copy or a FileProvider URI. Returns false when nothing could be
   * launched.
   */
  openDownloadedFile(sourcePath: string): boolean;
  /**
   * Tell the shell whether a hardware Back press has something to do in the
   * app (close a sheet, leave a non-default tab) or should leave it.
   */
  setBackHandled?(handled: boolean): void;
  /**
   * Write a clipboard value received from a paired device. The shell records
   * the SHA-256 so the next focus change does not echo it back.
   */
  writeClipboardText?(text: string): void;
  /**
   * Opt into/out of the native `OnPrimaryClipChangedListener`. When disabled
   * the shell stops forwarding automatic captures; the Quick Settings tile
   * still pushes explicitly.
   */
  setLiveClipboardSync?(enabled: boolean): void;
  /** Read the primary clip now (foreground resume / visibility change). */
  syncClipboardNow?(): void;
  /**
   * Keep an active transfer alive while the screen locks or the user switches
   * apps. Android 8+ requires a foreground service for this.
   */
  startTransferService?(title: string, detail: string): void;
  updateTransferService?(title: string, detail: string, progress: number): void;
  stopTransferService?(): void;
  /** True once when Cancel relaunched a destroyed activity; see App.tsx. */
  consumePendingTransferCancel?(): boolean;
  /** Whether the user granted Notification Access to OpenDrop. */
  isNotificationAccessEnabled?(): boolean;
  /** Open the system Notification Access screen. */
  openNotificationAccessSettings?(): void;
  /** Start or stop the always-on foreground sync service. */
  startSyncService?(): void;
  stopSyncService?(): void;
  isSyncServiceRunning?(): boolean;
  isSyncPaused?(): boolean;
  setSyncPaused?(paused: boolean): void;
  /** Mirror the persisted notification/clipboard switches into native capture. */
  setSyncFeaturePreferences?(notificationsEnabled: boolean, clipboardEnabled: boolean): void;
  /** Retry queued events that arrived before the Rust engine attached. */
  flushPendingSyncQueue?(): void;
  /** Read and clear a "Turn off sync" issued from the ongoing notification. */
  consumePendingSyncDisable?(): boolean;
  /** Whether Android will show OpenDrop's notifications. */
  isPostNotificationsEnabled?(): boolean;
  /** Show the Android 13+ runtime notification permission dialog. */
  requestPostNotificationsPermission?(): void;
  /** Open the system app-notification settings screen. */
  openAppNotificationSettings?(): void;
  /** Whether OpenDrop is exempt from battery optimization. */
  isIgnoringBatteryOptimizations?(): boolean;
  openBatteryOptimizationSettings?(): void;
  /** Open this app's system details screen (OEM autostart guidance). */
  openAppDetailsSettings?(): void;
  /** Whether Android will let OpenDrop launch the package installer. */
  canInstallPackages?(): boolean;
  /** Open the per-app "Install unknown apps" screen. */
  openInstallPermissionSettings?(): void;
  /**
   * Hand a downloaded APK to the system package installer. The shell wraps the
   * cache path in a FileProvider URI; the installer process cannot read the
   * app's private cache directly.
   *
   * Returns an empty string when the installer was launched, otherwise a
   * user-facing message (missing APK, missing "install unknown apps" grant, or
   * the real exception from `startActivity`). Older shells return a boolean,
   * so callers must accept both shapes.
   */
  installApk?(apkPath: string): string | boolean;
}

/** Callbacks the Android shell invokes on `window.__opendropNative`. */
export interface OpenDropNativeCallbacks {
  onNotification?: (payload: unknown) => void;
  onClipboardChanged?: (text: unknown) => void;
  /** A deliberate push, e.g. the Quick Settings tile, when live sync is off. */
  onClipboardManual?: (text: unknown) => void;
  /**
   * Installer helpers. The shell registers the same bridge instance under both
   * `__opendropNative` and `OpenDropAndroid`, so these answer from either.
   */
  canInstallPackages?: () => boolean;
  openInstallPermissionSettings?: () => void;
  /** Empty string/true means launched; any other string is a user-facing error. */
  installApk?: (apkPath: string) => string | boolean;
}

declare global {
  interface Window {
    OpenDropAndroid?: OpenDropAndroidBridge;
    __opendropNative?: OpenDropNativeCallbacks;
    /**
     * Events the shell produced before the WebView installed its callbacks.
     * The shell appends `{ kind, payload }` here; the bridge drains it on the
     * first subscription.
     */
    __opendropPendingNotifications?: Array<{ kind: string; payload: unknown }>;
  }
}

function bridge(): OpenDropAndroidBridge | undefined {
  if (typeof window === "undefined") return undefined;
  return window.OpenDropAndroid;
}

export function hasAndroidBridge(): boolean {
  return Boolean(bridge()?.resolveContentUrisAsync);
}

function parsePathArray(raw: string): string[] {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (entry): entry is string => typeof entry === "string" && entry.trim().length > 0,
    );
  } catch {
    return [];
  }
}

const pendingResolves = new Map<string, (paths: string[]) => void>();
const pendingExports = new Map<string, (path: string) => void>();
let resolveSeq = 0;
let exportSeq = 0;
let resolversInstalled = false;

/** Install the callback objects the native bridge answers through. */
function installResolvers() {
  if (resolversInstalled || typeof window === "undefined") return;
  resolversInstalled = true;
  const host = window as unknown as {
    __opendropTransfers?: {
      resolve: (callbackId: string, payload: string) => void;
    };
    __opendropExports?: {
      resolve: (callbackId: string, path: string) => void;
    };
  };
  host.__opendropTransfers = {
    resolve: (callbackId, payload) => {
      const pending = pendingResolves.get(callbackId);
      if (!pending) return;
      pendingResolves.delete(callbackId);
      pending(parsePathArray(payload));
    },
  };
  host.__opendropExports = {
    resolve: (callbackId, path) => {
      const pending = pendingExports.get(callbackId);
      if (!pending) return;
      pendingExports.delete(callbackId);
      pending(typeof path === "string" ? path : "");
    },
  };
}

/**
 * Convert Android `content://` URIs into readable paths. Seekable documents
 * are referenced in place; plain POSIX paths pass through untouched.
 *
 * Resolution runs off the bridge thread, so large documents do not block UI.
 */
export async function resolveAndroidPaths(paths: string[]): Promise<string[]> {
  if (paths.length === 0) return paths;

  // Avoid a bridge round-trip when the selection is already local.
  if (!paths.some((path) => path.startsWith("content://"))) return paths;

  const api = bridge();
  if (!api?.resolveContentUrisAsync) {
    throw new Error("Android could not open the selected document.");
  }

  installResolvers();
  resolveSeq += 1;
  const callbackId = `stage-${resolveSeq}`;

  return new Promise<string[]>((resolve, reject) => {
    const finish = (resolved: string[]) => {
      pendingResolves.delete(callbackId);
      window.clearTimeout(timer);
      if (resolved.length !== paths.length) {
        releaseAndroidPaths(resolved);
        reject(
          new Error(
            "Android could not open every selected document. Make sure the files are available locally and try again.",
          ),
        );
        return;
      }
      resolve(resolved);
    };

    const timer = window.setTimeout(() => {
      pendingResolves.delete(callbackId);
      reject(new Error("Android took too long to open the selected document."));
    }, 120_000);
    pendingResolves.set(callbackId, finish);

    try {
      api.resolveContentUrisAsync(JSON.stringify(paths), callbackId);
    } catch (err) {
      console.warn("opendrop: Android URI resolution failed", err);
      pendingResolves.delete(callbackId);
      window.clearTimeout(timer);
      reject(err);
    }
  });
}

/** Close retained Android document descriptors for paths no longer in use. */
export function releaseAndroidPaths(paths: string[]): void {
  const directPaths = paths.filter((path) => path.includes("/staged_fd_"));
  if (directPaths.length === 0) return;
  bridge()?.releaseContentUris?.(JSON.stringify(directPaths));
}

/**
 * Mirror a received file or folder into the public Downloads folder on
 * Android. No-op (and empty string) on every other platform.
 */
export async function exportReceivedToDownloads(
  sourcePath: string,
  relativeSubdir = "",
): Promise<string> {
  const api = bridge();
  if (!api) return "";

  // Let the completion paint before the copy starts.
  await new Promise<void>((resolve) => window.setTimeout(resolve, 200));

  if (api.exportToPublicDownloadsAsync) {
    installResolvers();
    exportSeq += 1;
    const callbackId = `export-${exportSeq}`;

    return new Promise<string>((resolve) => {
      const finish = (path: string) => {
        pendingExports.delete(callbackId);
        window.clearTimeout(timer);
        resolve(path);
      };
      // A whole folder can take minutes; the ceiling only exists so a dropped
      // callback cannot leak the entry forever.
      const timer = window.setTimeout(() => finish(""), 5 * 60_000);
      pendingExports.set(callbackId, finish);
      try {
        api.exportToPublicDownloadsAsync!(
          sourcePath,
          relativeSubdir,
          callbackId,
        );
      } catch (err) {
        console.warn("opendrop: could not export to Downloads", err);
        finish("");
      }
    });
  }

  if (!api.exportToPublicDownloads) return "";
  try {
    return api.exportToPublicDownloads(sourcePath, relativeSubdir) || "";
  } catch (err) {
    console.warn("opendrop: could not export to Downloads", err);
    return "";
  }
}

/**
 * Open a received file with the Android viewer.
 *
 * Returns false on every other platform (or when the file is gone / no app can
 * handle it) so the caller can fall back to the desktop opener path.
 */
export function openLocalFile(path: string): boolean {
  const api = bridge();
  if (!api?.openDownloadedFile) return false;
  try {
    return api.openDownloadedFile(path) === true;
  } catch (err) {
    console.warn("opendrop: could not open the downloaded file", err);
    return false;
  }
}

/** One file the Android Share Sheet handed to OpenDrop. */
export interface AndroidSharedFile {
  path: string;
  name: string;
  size: number;
  mime: string;
}

/** A single Share Sheet delivery: files. */
export interface AndroidSharedPayload {
  files: AndroidSharedFile[];
}

export function emptySharedPayload(): AndroidSharedPayload {
  return { files: [] };
}

function parseSharedPayload(raw: string): AndroidSharedPayload {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return emptySharedPayload();
    const record = parsed as { files?: unknown };
    const files = Array.isArray(record.files)
      ? record.files.flatMap((entry): AndroidSharedFile[] => {
          if (!entry || typeof entry !== "object") return [];
          const item = entry as Record<string, unknown>;
          if (typeof item.path !== "string" || !item.path.trim()) return [];
          return [
            {
              path: item.path,
              name:
                typeof item.name === "string" && item.name.trim()
                  ? item.name
                  : item.path.split(/[\\/]/).pop() || item.path,
              size:
                typeof item.size === "number" && Number.isFinite(item.size)
                  ? item.size
                  : 0,
              mime: typeof item.mime === "string" ? item.mime : "",
            },
          ];
        })
      : [];
    return { files };
  } catch (err) {
    console.warn("opendrop: could not read the shared payload", err);
    return emptySharedPayload();
  }
}

/** Drain the native Share Sheet queue. Never throws, and is empty off Android. */
export function consumePendingShare(): AndroidSharedPayload {
  const api = bridge();
  if (!api) return emptySharedPayload();
  try {
    if (api.consumePendingShare) {
      return parseSharedPayload(api.consumePendingShare());
    }
    // Older shell: files only, as a bare path array.
    const legacy = api.consumePendingSharedFiles
      ? parsePathArray(api.consumePendingSharedFiles())
      : [];
    return {
      files: legacy.map((path) => ({
        path,
        name: path.split(/[\\/]/).pop() || path,
        size: 0,
        mime: "",
      })),
    };
  } catch (err) {
    console.warn("opendrop: could not read shared items", err);
    return emptySharedPayload();
  }
}

/** Files shared into OpenDrop while the app was cold or backgrounded. */
export function consumePendingSharedPaths(): string[] {
  const api = bridge();
  if (!api) return [];
  try {
    if (api.consumePendingShare) {
      return consumePendingShare().files.map((file) => file.path);
    }
    if (!api.consumePendingSharedFiles) return [];
    return parsePathArray(api.consumePendingSharedFiles());
  } catch (err) {
    console.warn("opendrop: could not read shared files", err);
    return [];
  }
}

/**
 * Subscribe to Share Sheet deliveries. The native side emits a DOM event after
 * the streams have been copied into the cache.
 */
export function subscribeToSharedItems(
  handler: (payload: AndroidSharedPayload) => void,
): () => void {
  if (typeof window === "undefined") return () => undefined;

  const listener = () => {
    const payload = consumePendingShare();
    if (payload.files.length > 0) handler(payload);
  };

  window.addEventListener("opendrop-android-share", listener);
  window.addEventListener("opendrop-share-received", listener);
  return () => {
    window.removeEventListener("opendrop-android-share", listener);
    window.removeEventListener("opendrop-share-received", listener);
  };
}

/**
 * Subscribe to Share Sheet files only. Kept for callers that predate the
 * payload-carrying bridge.
 */
export function subscribeToSharedFiles(
  handler: (paths: string[]) => void,
): () => void {
  return subscribeToSharedItems((payload) => {
    const paths = payload.files.map((file) => file.path);
    if (paths.length > 0) handler(paths);
  });
}

/**
 * Mirror a received image or video into Pictures/OpenDrop or Movies/OpenDrop
 * on Android. Returns false on every other platform, when the shell predates
 * the bridge, or when the native side rejected the copy.
 */
export function saveMediaToGallery(
  filePath: string,
  mimeType: string,
  displayName: string,
): boolean {
  const api = bridge();
  if (!api?.saveMediaToGallery) return false;
  try {
    return api.saveMediaToGallery(filePath, mimeType, displayName) === "ok";
  } catch (err) {
    console.warn("opendrop: could not save the file to the gallery", err);
    return false;
  }
}

/** Whether received images/videos are auto-saved into the gallery. */
export const AUTO_SAVE_GALLERY_KEY = "opendrop:auto-save-gallery";

export function isGalleryAutoSaveEnabled(): boolean {
  if (typeof window === "undefined") return true;
  try {
    // Default on: Android users expect a received photo to show up in Gallery.
    return window.localStorage.getItem(AUTO_SAVE_GALLERY_KEY) !== "false";
  } catch {
    return true;
  }
}

export function setGalleryAutoSaveEnabled(enabled: boolean): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(AUTO_SAVE_GALLERY_KEY, enabled ? "true" : "false");
  } catch {
    // Private mode: the default (on) still applies for this session.
  }
}

/** MIME type for the gallery injection, derived from a file name. */
export function mediaMimeForName(name: string): string | null {
  const extension = name.split(".").pop()?.toLowerCase() ?? "";
  switch (extension) {
    case "jpg":
    case "jpeg":
      return "image/jpeg";
    case "png":
      return "image/png";
    case "gif":
      return "image/gif";
    case "webp":
      return "image/webp";
    case "heic":
    case "heif":
      return "image/heic";
    case "bmp":
      return "image/bmp";
    case "mp4":
    case "m4v":
      return "video/mp4";
    case "webm":
      return "video/webm";
    case "mkv":
      return "video/x-matroska";
    case "mov":
      return "video/quicktime";
    case "3gp":
      return "video/3gpp";
    case "avi":
      return "video/x-msvideo";
    default:
      return null;
  }
}

// ---------------------------------------------------------------------------
// Android hardware Back
// ---------------------------------------------------------------------------

/**
 * Tell the shell whether Back has something to do inside the app. Without this
 * the hardware button exits from any tab, which loses the user's place.
 */
export function setBackHandled(handled: boolean): void {
  try {
    bridge()?.setBackHandled?.(handled);
  } catch (err) {
    console.warn("opendrop: could not report back-button state", err);
  }
}

/** Run `handler` when the shell reports a Back press it did not consume. */
export function subscribeToBack(handler: () => void): () => void {
  if (typeof window === "undefined") return () => undefined;
  window.addEventListener("opendrop-back", handler);
  return () => window.removeEventListener("opendrop-back", handler);
}

// ---------------------------------------------------------------------------
// Screen wake lock
// ---------------------------------------------------------------------------

type WakeLockLike = {
  release(): Promise<void>;
  addEventListener(type: "release", listener: () => void): void;
};

type WakeLockNavigator = Navigator & {
  wakeLock?: {
    request(type: "screen"): Promise<WakeLockLike>;
  };
};

let screenWakeLock: WakeLockLike | null = null;
let wakeLockPending = false;
let wantAwake = false;
let watchingVisibility = false;

async function requestScreenWakeLock() {
  if (screenWakeLock || wakeLockPending || !wantAwake) return;

  const api = (navigator as WakeLockNavigator).wakeLock;
  if (!api || document.visibilityState !== "visible") return;

  wakeLockPending = true;
  try {
    const sentinel = await api.request("screen");
    if (!wantAwake) {
      await sentinel.release().catch(() => undefined);
      return;
    }
    screenWakeLock = sentinel;
    sentinel.addEventListener("release", () => {
      if (screenWakeLock === sentinel) screenWakeLock = null;
    });
  } catch {
    // Browsers may reject wake locks in background tabs or low-power mode.
  } finally {
    wakeLockPending = false;
  }
}

async function releaseScreenWakeLock() {
  const current = screenWakeLock;
  screenWakeLock = null;
  await current?.release().catch(() => undefined);
}

/**
 * The OS drops a wake lock whenever the page is hidden, so a transfer that
 * survives a trip to the background would otherwise run the rest of its life
 * with the screen unprotected. Re-acquire on the way back in.
 */
function watchVisibility() {
  if (watchingVisibility || typeof document === "undefined") return;
  watchingVisibility = true;
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible" && wantAwake) {
      void requestScreenWakeLock();
    }
  });
}

/**
 * Toggle both the native Android window flag and the web Screen Wake Lock API.
 * Safe to call on every platform.
 */
export function setKeepScreenOn(enabled: boolean): void {
  wantAwake = enabled;
  watchVisibility();
  try {
    bridge()?.setKeepScreenOn?.(enabled);
  } catch (err) {
    console.warn("opendrop: could not toggle native keep-screen-on", err);
  }

  if (enabled) {
    void requestScreenWakeLock();
  } else {
    void releaseScreenWakeLock();
  }
}

// ---------------------------------------------------------------------------
// Clipboard & notification sync
// ---------------------------------------------------------------------------

const notificationHandlers = new Set<(notification: PhoneNotification) => void>();
const clipboardHandlers = new Set<(text: string) => void>();
/** Deliberate pushes (Quick Settings tile) that bypass the live-sync gate. */
const manualClipboardHandlers = new Set<(text: string) => void>();
let nativeCallbacksInstalled = false;

function parsePhoneNotification(raw: unknown): PhoneNotification | null {
  if (!raw || typeof raw !== "object") return null;
  const record = raw as Record<string, unknown>;
  const text = (value: unknown) => (typeof value === "string" ? value : "");
  const number = (value: unknown) =>
    typeof value === "number" && Number.isFinite(value) ? value : 0;

  const id = text(record.id);
  const packageName = text(record.package_name);
  if (!id || !packageName) return null;

  return {
    id,
    package_name: packageName,
    app_name: text(record.app_name) || packageName,
    title: text(record.title),
    text: text(record.text),
    timestamp: number(record.timestamp),
    dismissed: record.dismissed === true,
  };
}

function dispatchNativeEvent(kind: string, payload: unknown) {
  if (kind === "notification") {
    const notification = parsePhoneNotification(payload);
    if (!notification) return;
    for (const handler of notificationHandlers) handler(notification);
    return;
  }
  if (kind === "clipboard" && typeof payload === "string" && payload.trim()) {
    for (const handler of clipboardHandlers) handler(payload);
    return;
  }
  if (
    kind === "clipboard-manual" &&
    typeof payload === "string" &&
    payload.trim()
  ) {
    for (const handler of manualClipboardHandlers) handler(payload);
  }
}

/**
 * Install `window.__opendropNative` once. The shell calls it from the
 * NotificationListenerService and from focus/tile clipboard reads.
 */
function ensureNativeCallbacks() {
  if (nativeCallbacksInstalled || typeof window === "undefined") return;
  nativeCallbacksInstalled = true;

  const callbacks: OpenDropNativeCallbacks = {
    onNotification: (payload) => dispatchNativeEvent("notification", payload),
    onClipboardChanged: (text) => dispatchNativeEvent("clipboard", text),
    onClipboardManual: (text) => dispatchNativeEvent("clipboard-manual", text),
  };

  // On Android the shell injects `__opendropNative` as a Java-backed object,
  // and those can refuse new properties. Merge onto it when the assignment
  // takes, and otherwise replace it with a plain object: the shell registers
  // the same bridge under `OpenDropAndroid`, so its installer methods stay
  // reachable either way.
  const host = window as unknown as {
    __opendropNative?: OpenDropNativeCallbacks;
  };
  const existing = host.__opendropNative;
  if (existing) {
    try {
      existing.onNotification = callbacks.onNotification;
      existing.onClipboardChanged = callbacks.onClipboardChanged;
      existing.onClipboardManual = callbacks.onClipboardManual;
      if (existing.onNotification === callbacks.onNotification) return;
    } catch {
      // Fall through to the plain-object replacement below.
    }
  }

  host.__opendropNative = { ...existing, ...callbacks };
}

/** Replay anything the shell queued before the callbacks existed. */
function drainPendingNativeEvents() {
  if (typeof window === "undefined") return;
  const pending = window.__opendropPendingNotifications;
  if (!pending || pending.length === 0) return;
  window.__opendropPendingNotifications = [];
  for (const entry of pending) {
    if (entry && typeof entry === "object") {
      dispatchNativeEvent(entry.kind, entry.payload);
    }
  }
}

/** Subscribe to notifications mirrored by the Android listener service. */
export function subscribeToPhoneNotifications(
  handler: (notification: PhoneNotification) => void,
): () => void {
  ensureNativeCallbacks();
  notificationHandlers.add(handler);
  drainPendingNativeEvents();
  return () => {
    notificationHandlers.delete(handler);
  };
}

/** Subscribe to clipboard text captured by the Android shell. */
export function subscribeToClipboardChanges(
  handler: (text: string) => void,
): () => void {
  ensureNativeCallbacks();
  clipboardHandlers.add(handler);
  drainPendingNativeEvents();
  return () => {
    clipboardHandlers.delete(handler);
  };
}

/**
 * Subscribe to deliberate clipboard pushes (the Quick Settings tile). These
 * bypass the live-sync switch: tapping the tile is an explicit user action.
 */
export function subscribeToManualClipboardPushes(
  handler: (text: string) => void,
): () => void {
  ensureNativeCallbacks();
  manualClipboardHandlers.add(handler);
  drainPendingNativeEvents();
  return () => {
    manualClipboardHandlers.delete(handler);
  };
}

/**
 * Write a remote clipboard value on Android. The shell records its digest so
 * the next focus change does not push it straight back to the sender.
 */
export function writeAndroidClipboard(text: string): void {
  const api = bridge();
  if (!api?.writeClipboardText) return;
  try {
    api.writeClipboardText(text);
  } catch (err) {
    console.warn("opendrop: could not write the Android clipboard", err);
  }
}

/**
 * Toggle the native clipboard listener. On Android 10+ the OS only delivers a
 * change to the focused app, so the shell also re-reads on focus; disabling
 * this stops automatic forwards while leaving the Quick Settings tile working.
 */
export function setAndroidLiveClipboard(enabled: boolean): void {
  const api = bridge();
  if (!api?.setLiveClipboardSync) return;
  try {
    api.setLiveClipboardSync(enabled);
  } catch (err) {
    console.warn("opendrop: could not toggle the native clipboard watcher", err);
  }
}

/** Read the primary clip now, e.g. when the app returns to the foreground. */
export function syncAndroidClipboardNow(): void {
  const api = bridge();
  if (!api?.syncClipboardNow) return;
  try {
    api.syncClipboardNow();
  } catch (err) {
    console.warn("opendrop: could not refresh the Android clipboard", err);
  }
}

// ---------------------------------------------------------------------------
// Foreground transfer service
// ---------------------------------------------------------------------------

/** Start (or refresh) the ongoing transfer notification on Android. */
export function startTransferService(title: string, detail: string): void {
  const api = bridge();
  if (!api?.startTransferService) return;
  try {
    api.startTransferService(title, detail);
  } catch (err) {
    console.warn("opendrop: could not start the transfer service", err);
  }
}

/** Update peer/progress text on the ongoing notification. */
export function updateTransferService(
  title: string,
  detail: string,
  progress: number,
): void {
  const api = bridge();
  if (!api?.updateTransferService) return;
  try {
    api.updateTransferService(title, detail, progress);
  } catch (err) {
    console.warn("opendrop: could not update the transfer service", err);
  }
}

/** Remove the ongoing notification once no transfer is in flight. */
export function stopTransferService(): void {
  const api = bridge();
  if (!api?.stopTransferService) return;
  try {
    api.stopTransferService();
  } catch (err) {
    console.warn("opendrop: could not stop the transfer service", err);
  }
}

/**
 * Run `handler` when the user taps Cancel on the ongoing notification. The
 * shell forwards the action as a DOM event so the normal cancel path runs.
 */
export function subscribeToTransferCancel(handler: () => void): () => void {
  if (typeof window === "undefined") return () => undefined;
  window.addEventListener("opendrop-transfer-cancel", handler);
  return () => window.removeEventListener("opendrop-transfer-cancel", handler);
}

/**
 * Claim a Cancel that arrived while the activity was destroyed. Returns `true`
 * once; the caller must then abort whatever transfer it finds still running.
 * The warm path uses `subscribeToTransferCancel` instead.
 */
export function consumePendingTransferCancel(): boolean {
  const api = bridge();
  if (!api?.consumePendingTransferCancel) return false;
  try {
    return api.consumePendingTransferCancel() === true;
  } catch (err) {
    console.warn("opendrop: could not read the pending transfer cancel", err);
    return false;
  }
}

// ---------------------------------------------------------------------------
// Background sync service & permissions
// ---------------------------------------------------------------------------

export function startSyncService(): void {
  try {
    bridge()?.startSyncService?.();
  } catch (err) {
    console.warn("opendrop: could not start the sync service", err);
  }
}

export function stopSyncService(): void {
  try {
    bridge()?.stopSyncService?.();
  } catch (err) {
    console.warn("opendrop: could not stop the sync service", err);
  }
}

export function setSyncFeaturePreferences(
  notificationsEnabled: boolean,
  clipboardEnabled: boolean,
): void {
  try {
    bridge()?.setSyncFeaturePreferences?.(notificationsEnabled, clipboardEnabled);
  } catch (err) {
    console.warn("opendrop: could not sync feature preferences", err);
  }
}

export function flushPendingSyncQueue(): void {
  try {
    bridge()?.flushPendingSyncQueue?.();
  } catch (err) {
    console.warn("opendrop: could not flush pending sync events", err);
  }
}

export function isSyncServiceRunning(): boolean {
  try {
    return bridge()?.isSyncServiceRunning?.() === true;
  } catch (err) {
    console.warn("opendrop: could not read sync service state", err);
    return false;
  }
}

export function isSyncPaused(): boolean {
  try {
    return bridge()?.isSyncPaused?.() === true;
  } catch (err) {
    console.warn("opendrop: could not read sync pause state", err);
    return false;
  }
}

export function setSyncPaused(paused: boolean): void {
  try {
    bridge()?.setSyncPaused?.(paused);
  } catch (err) {
    console.warn("opendrop: could not pause/resume sync", err);
  }
}

export function consumePendingSyncDisable(): boolean {
  try {
    return bridge()?.consumePendingSyncDisable?.() === true;
  } catch (err) {
    console.warn("opendrop: could not read pending sync disable", err);
    return false;
  }
}

export function isPostNotificationsEnabled(): boolean {
  try {
    return bridge()?.isPostNotificationsEnabled?.() === true;
  } catch (err) {
    console.warn("opendrop: could not read notification permission", err);
    return false;
  }
}

export function requestPostNotificationsPermission(): void {
  try {
    bridge()?.requestPostNotificationsPermission?.();
  } catch (err) {
    console.warn("opendrop: could not request notification permission", err);
  }
}

export function openAppNotificationSettings(): void {
  try {
    bridge()?.openAppNotificationSettings?.();
  } catch (err) {
    console.warn("opendrop: could not open notification settings", err);
  }
}

export function isIgnoringBatteryOptimizations(): boolean {
  try {
    return bridge()?.isIgnoringBatteryOptimizations?.() === true;
  } catch (err) {
    console.warn("opendrop: could not read battery optimization state", err);
    return false;
  }
}

export function openBatteryOptimizationSettings(): void {
  try {
    bridge()?.openBatteryOptimizationSettings?.();
  } catch (err) {
    console.warn("opendrop: could not open battery optimization settings", err);
  }
}

export function openAppDetailsSettings(): void {
  try {
    bridge()?.openAppDetailsSettings?.();
  } catch (err) {
    console.warn("opendrop: could not open app settings", err);
  }
}

/** Run when the phone dismisses a mirrored notification (warm WebView path). */
export function subscribeToNotificationRemoved(
  handler: (key: string) => void,
): () => void {
  if (typeof window === "undefined") return () => undefined;
  const listener = (event: Event) => {
    const key = (event as CustomEvent<unknown>).detail;
    if (typeof key === "string" && key) handler(key);
  };
  window.addEventListener("opendrop-notification-removed", listener);
  return () => window.removeEventListener("opendrop-notification-removed", listener);
}

/** Whether OpenDrop currently holds Android Notification Access. */
export function isNotificationAccessEnabled(): boolean {
  const api = bridge();
  if (!api?.isNotificationAccessEnabled) return false;
  try {
    return api.isNotificationAccessEnabled() === true;
  } catch (err) {
    console.warn("opendrop: could not read notification access state", err);
    return false;
  }
}

/** Open the system screen where Notification Access is granted. */
export function openNotificationAccessSettings(): void {
  const api = bridge();
  if (!api?.openNotificationAccessSettings) return;
  try {
    api.openNotificationAccessSettings();
  } catch (err) {
    console.warn("opendrop: could not open notification access settings", err);
  }
}

/**
 * Copy the shell's system-bar insets into `--inset-*` custom properties. The
 * stylesheet combines them with `env(safe-area-inset-*)`, so the frosted top
 * bar and the floating nav clear the status and gesture areas on every WebView.
 */
export function applySystemInsets(): void {
  try {
    const raw = bridge()?.getSystemInsets?.();
    if (!raw) return;
    const [top, right, bottom, left] = raw.split(",").map(Number);
    const style = document.documentElement.style;
    style.setProperty("--inset-top", `${top || 0}px`);
    style.setProperty("--inset-right", `${right || 0}px`);
    style.setProperty("--inset-bottom", `${bottom || 0}px`);
    style.setProperty("--inset-left", `${left || 0}px`);
  } catch (err) {
    console.warn("opendrop: could not read system insets", err);
  }
}

/** Keep the status and navigation bar icons legible against the app theme. */
export function setLightSystemBars(light: boolean): void {
  try {
    bridge()?.setLightSystemBars?.(light);
  } catch (err) {
    console.warn("opendrop: could not set system bar style", err);
  }
}
