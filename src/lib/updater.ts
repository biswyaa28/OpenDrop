/**
 * In-app updates for the two shipping targets.
 *
 * macOS uses the Tauri updater: the signature in `latest.json` is verified by
 * Rust before the `.app` bundle is replaced. Android cannot replace its own
 * signed APK, so it only compares versions against the same manifest and hands
 * the signed APK to the system installer through the browser.
 */

import { useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { executableDir } from "@tauri-apps/api/path";
import { fetch as nativeFetch } from "@tauri-apps/plugin-http";
import { platform } from "@tauri-apps/plugin-os";
import type { DownloadEvent, Update } from "@tauri-apps/plugin-updater";

/**
 * The Cloudflare Pages mirror is fast and reliable from every region; the
 * GitHub release asset is kept as a fallback. Both paths point at the same
 * generated `latest.json`.
 */
export const UPDATE_ENDPOINTS = [
  "https://opendrop-downloads.pages.dev/latest.json",
  "https://github.com/biswyaa28/OpenDrop/releases/latest/download/latest.json",
] as const;
export const UPDATE_ENDPOINT = UPDATE_ENDPOINTS[0];

const RELEASE_DOWNLOAD_BASE =
  "https://github.com/biswyaa28/OpenDrop/releases/download";

/** Wait for the first paint and the local engine before touching the network. */
const AUTO_CHECK_DELAY_MS = 3000;
/**
 * Tray apps can stay open for days, so the launch check alone would miss
 * releases published while the window is hidden. Re-check in the background
 * and when the user returns to the window, within a short cooldown.
 */
const AUTO_RECHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;
const FOCUS_RECHECK_COOLDOWN_MS = 15 * 60 * 1000;

/**
 * The first check often races a network that is still coming up (Wi-Fi
 * reconnecting, a release CDN that has not propagated the new asset yet, a DNS
 * resolver that briefly returns nothing). Retrying turns those blips into a
 * normal result instead of a scary "error sending request for url (...)".
 */
const CHECK_ATTEMPTS = 3;
const CHECK_RETRY_DELAY_MS = 600;

/** Android applies the per-app install grant only after Settings is left. */
const ANDROID_INSTALL_RETURN_DELAY_MS = 350;
/** Keep probing briefly: One UI can apply the grant after the app regains focus. */
const ANDROID_INSTALL_RETRIES = 6;
const ANDROID_INSTALL_RETRY_MS = 400;

export type UpdatePlatform = "macos" | "android" | "other";

export type UpdatePhase =
  | "idle"
  | "checking"
  | "available"
  | "up-to-date"
  | "downloading"
  | "installing"
  /** Android is waiting for the user to grant "install unknown apps". */
  | "permission"
  /** An automatic update is installed and will run after the next restart. */
  | "ready"
  | "error";

export interface UpdateInfo {
  version: string;
  notes: string | null;
  releasedAt: string | null;
  /** Signed APK download for Android; null on desktop. */
  downloadUrl: string | null;
  /** Expected APK digest from the release manifest; Android only. */
  sha256: string | null;
  /** Exact artifact bytes, so progress is a real percentage from the start. */
  size: number | null;
}

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
  percent: number | null;
}

/** "Remind me later" postpones the update notification by one day. */
export const REMIND_LATER_MS = 24 * 60 * 60 * 1000;

/** Version-scoped snooze, so a newer release is announced during a snooze. */
const REMIND_STORAGE_KEY = "opendrop:update-remind";

export interface UpdateReminder {
  version: string;
  /** Epoch milliseconds when the notification may pop again. */
  until: number;
}

export function parseUpdateReminder(raw: string | null): UpdateReminder | null {
  if (!raw) return null;
  try {
    const value: unknown = JSON.parse(raw);
    if (!value || typeof value !== "object") return null;
    const { version, until } = value as { version?: unknown; until?: unknown };
    if (typeof version !== "string" || version.length === 0) return null;
    if (typeof until !== "number" || !Number.isFinite(until)) return null;
    return { version, until };
  } catch {
    return null;
  }
}

/** Whether the banner for `version` is still snoozed at `now`. */
export function isUpdateReminderActive(
  reminder: UpdateReminder | null,
  version: string,
  now: number,
): boolean {
  return Boolean(
    reminder && reminder.version === version && reminder.until > now,
  );
}

function readUpdateReminder(): UpdateReminder | null {
  if (typeof window === "undefined") return null;
  try {
    return parseUpdateReminder(window.localStorage.getItem(REMIND_STORAGE_KEY));
  } catch {
    return null;
  }
}

function writeUpdateReminder(reminder: UpdateReminder): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(REMIND_STORAGE_KEY, JSON.stringify(reminder));
  } catch {
    // Private mode or a full quota must not break the remind action.
  }
}

function clearUpdateReminder(): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.removeItem(REMIND_STORAGE_KEY);
  } catch {
    // Storage failures are non-fatal.
  }
}

export interface UpdaterOptions {
  /** Download and install found updates automatically (applies on restart). */
  autoUpdates?: boolean;
  /** Pop the update notification when a newer release is found. */
  remindUpdates?: boolean;
}

export interface Updater {
  phase: UpdatePhase;
  platform: UpdatePlatform;
  currentVersion: string | null;
  info: UpdateInfo | null;
  progress: UpdateProgress | null;
  error: string | null;
  /** False after dismissed or snoozed; the Settings panel still works. */
  bannerVisible: boolean;
  check: (manual?: boolean) => Promise<void>;
  installAndRelaunch: () => Promise<void>;
  /** Hide the banner and pop the same notification again after a day. */
  remindLater: () => void;
  dismiss: () => void;
}

interface LatestManifest {
  version?: unknown;
  notes?: unknown;
  pub_date?: unknown;
  platforms?: Record<
    string,
    {
      version?: unknown;
      url?: unknown;
      cdn_url?: unknown;
      sha256?: unknown;
      size?: unknown;
    } | undefined
  >;
}

function detectPlatform(): UpdatePlatform {
  try {
    if (typeof window === "undefined" || !isTauri()) return "other";
    const value = platform();
    if (value === "macos") return "macos";
    if (value === "android") return "android";
  } catch {
    // Browser preview and unsupported shells have no platform bridge.
  }
  return "other";
}

/** `0.10.0` is newer than `0.9.9`; leading `v` and prerelease tags are ignored. */
function compareVersions(left: string, right: string): number {
  const parts = (value: string) =>
    value
      .replace(/^v/i, "")
      .split(/[.+-]/)
      .slice(0, 3)
      .map((part) => Number.parseInt(part, 10) || 0);

  const a = parts(left);
  const b = parts(right);
  for (let index = 0; index < 3; index += 1) {
    if ((a[index] ?? 0) !== (b[index] ?? 0)) {
      return (a[index] ?? 0) - (b[index] ?? 0);
    }
  }
  return 0;
}

function errorMessage(error: unknown): string {
  if (error instanceof Error && error.message) return error.message;
  const message = String(error);
  return message || "The update check could not be completed.";
}

/**
 * Transport failures that another attempt can plausibly clear. Reqwest hides
 * the cause behind "error sending request for url (...)", so match the whole
 * message rather than a parsed error kind.
 */
function isTransientNetworkError(error: unknown): boolean {
  const message = errorMessage(error).toLowerCase();
  return [
    "error sending request",
    "connection reset",
    "connection refused",
    "connection closed",
    "broken pipe",
    "unexpected eof",
    "dns error",
    "failed to lookup address",
    "network is unreachable",
    "no route to host",
  ].some((fragment) => message.includes(fragment));
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

/** Retries only errors that look like a dropped connection, not manifest bugs. */
async function retryTransient<T>(run: () => Promise<T>): Promise<T> {
  let lastError: unknown;
  for (let attempt = 1; attempt <= CHECK_ATTEMPTS; attempt += 1) {
    try {
      return await run();
    } catch (error) {
      lastError = error;
      if (attempt === CHECK_ATTEMPTS || !isTransientNetworkError(error)) break;
      await sleep(CHECK_RETRY_DELAY_MS * attempt);
    }
  }
  throw lastError;
}

const UPDATE_UNREACHABLE =
  "Could not reach the update server. Check your internet connection and try again.";

/**
 * Users can act on "check your connection"; they cannot act on a reqwest
 * internal. The raw error still goes to the console for bug reports.
 */
function userFacingUpdateError(error: unknown): string {
  const message = errorMessage(error);
  if (isTransientNetworkError(error) || /timed out|timeout/i.test(message)) {
    console.warn("opendrop: update request failed", error);
    return UPDATE_UNREACHABLE;
  }
  return message;
}

/**
 * GitHub release assets send no `Access-Control-Allow-Origin` header, so the
 * manifest is fetched through the Rust HTTP plugin (allow-listed in the
 * capability) instead of the WebView. It never reads the WebView cache, and
 * `no-store` keeps that explicit if the transport ever changes.
 */
async function fetchUpdateManifest(): Promise<LatestManifest> {
  let lastError: unknown;
  for (const endpoint of UPDATE_ENDPOINTS) {
    try {
      const response = await retryTransient(() =>
        nativeFetch(endpoint, {
          cache: "no-store",
          headers: { Accept: "application/json" },
        }),
      );
      if (!response.ok) {
        throw new Error(`Update server returned HTTP ${response.status}.`);
      }
      return (await response.json()) as LatestManifest;
    } catch (error) {
      lastError = error;
    }
  }
  throw lastError ?? new Error("The update manifest could not be fetched.");
}

/** Desktop entries may omit `version`, leaving the top-level value in charge. */
function manifestVersion(
  manifest: LatestManifest,
  target: string,
): string | null {
  const version =
    readString(manifest.platforms?.[target]?.version) ??
    readString(manifest.version);
  return version ? version.replace(/^v/i, "") : null;
}

function readString(value: unknown): string | null {
  return typeof value === "string" && value.trim().length > 0
    ? value.trim()
    : null;
}

function readSize(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) && value > 0
    ? value
    : null;
}

/**
 * Android APK URL for a manifest entry. Releases publish `cdn_url` on the
 * Cloudflare Pages mirror next to the GitHub `url`; shipped 0.3.0 builds only
 * accept the GitHub prefix (and fail on the mirror), so new builds prefer the
 * fast mirror while older manifests without `cdn_url` keep working.
 */
export function androidDownloadUrl(
  entry: { url?: unknown; cdn_url?: unknown } | undefined,
  version: string,
): string {
  return (
    readString(entry?.cdn_url) ??
    readString(entry?.url) ??
    `${RELEASE_DOWNLOAD_BASE}/v${version}/OpenDrop-v${version}-android-arm64.apk`
  );
}

/** Payload the Rust download command emits while streaming the APK. */
interface AndroidUpdateProgress {
  downloaded?: unknown;
  total?: unknown;
}

type AndroidInstallerBridge = {
  canInstallPackages?: () => boolean;
  openInstallPermissionSettings?: () => void;
  /** Empty string/true means launched; any other string is a user-facing error. */
  installApk?: (apkPath: string) => string | boolean;
};

type InstallLaunchResult =
  | { launched: true }
  | { launched: false; message: string };

/**
 * The Android shell registers the same bridge under `__opendropNative` and
 * `OpenDropAndroid`, so either carrier can answer for the installer.
 */
function androidInstaller(): AndroidInstallerBridge | undefined {
  if (typeof window === "undefined") return undefined;
  // `__opendropNative` can be replaced with a plain callback object when the
  // Java-backed one rejects new properties, so prefer whichever carrier
  // actually exposes the installer instead of returning a method-less object.
  const callbacks = window.__opendropNative;
  const native = window.OpenDropAndroid;
  if (callbacks?.installApk) return callbacks;
  if (native) return native;
  return callbacks;
}

/**
 * Ask the shell to launch the system package installer.
 *
 * The shell returns a message when the APK is gone, the install permission was
 * revoked, or `startActivity` threw; that message is what the banner shows, so
 * the user never sees a generic failure with no cause.
 */
function launchAndroidInstaller(apkPath: string): InstallLaunchResult {
  const installer = androidInstaller();
  if (!installer?.installApk) {
    return {
      launched: false,
      message:
        "This build cannot install updates; install the APK from the release page.",
    };
  }
  try {
    // Keep the receiver attached: Chromium WebView throws "Java bridge method
    // can't be invoked on a non-injected object" for a detached bridge method.
    const result = installer.installApk(apkPath);
    // Empty string is the current shell's success value; older shells answer
    // with `true`. Any other string is a user-facing failure.
    if (result === true || result === "") return { launched: true };
    if (typeof result === "string") return { launched: false, message: result };
    return {
      launched: false,
      message: "The Android package installer could not be opened.",
    };
  } catch (error) {
    console.warn("opendrop: could not start the Android installer", error);
    return { launched: false, message: errorMessage(error) };
  }
}

export function useUpdater(options: UpdaterOptions = {}): Updater {
  const autoUpdates = options.autoUpdates ?? true;
  const remindUpdates = options.remindUpdates ?? true;

  const [phase, setPhase] = useState<UpdatePhase>("idle");
  const [currentVersion, setCurrentVersion] = useState<string | null>(null);
  const [info, setInfo] = useState<UpdateInfo | null>(null);
  const [progress, setProgress] = useState<UpdateProgress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [bannerVisible, setBannerVisible] = useState(false);

  const [updatePlatform] = useState<UpdatePlatform>(detectPlatform);
  const versionRef = useRef<string | null>(null);
  const updateRef = useRef<Update | null>(null);
  const checkingRef = useRef(false);
  const installingRef = useRef(false);
  const infoRef = useRef<UpdateInfo | null>(null);
  const phaseRef = useRef<UpdatePhase>("idle");
  const snoozeRef = useRef<UpdateReminder | null>(null);
  const remindUpdatesRef = useRef(remindUpdates);
  /** Version whose automatic install already ran, so a failure does not loop. */
  const autoInstallVersionRef = useRef<string | null>(null);
  /** Drops the return-from-Settings listeners once the install is launched. */
  const pendingInstallCleanupRef = useRef<(() => void) | null>(null);
  /** Pending "Remind me later" pop while the app stays open. */
  const remindTimerRef = useRef<number | null>(null);
  /** Epoch milliseconds of the last started check, for focus cooldown. */
  const lastCheckAtRef = useRef(0);

  useEffect(() => {
    phaseRef.current = phase;
  }, [phase]);

  const cancelRemind = useCallback(() => {
    if (typeof window === "undefined") return;
    if (remindTimerRef.current !== null) {
      window.clearTimeout(remindTimerRef.current);
      remindTimerRef.current = null;
    }
  }, []);

  /**
   * Re-pop the notification when the snooze expires. System sleep can delay
   * timers, so re-arm until the deadline has truly passed.
   */
  const scheduleRemind = useCallback(
    (version: string, until: number) => {
      if (typeof window === "undefined") return;
      if (remindTimerRef.current !== null) {
        window.clearTimeout(remindTimerRef.current);
        remindTimerRef.current = null;
      }
      const arm = () => {
        const remaining = until - Date.now();
        if (remaining > 0) {
          remindTimerRef.current = window.setTimeout(arm, remaining);
          return;
        }
        remindTimerRef.current = null;
        const active = snoozeRef.current;
        if (!active || active.version !== version || active.until !== until) {
          return;
        }
        snoozeRef.current = null;
        clearUpdateReminder();
        if (
          remindUpdatesRef.current &&
          infoRef.current?.version === version &&
          phaseRef.current === "available"
        ) {
          setBannerVisible(true);
        }
      };
      arm();
    },
    [],
  );

  /** Show or suppress the available-update banner per the reminder setting. */
  const applyReminderPolicy = useCallback(
    (version: string) => {
      if (!remindUpdatesRef.current) {
        cancelRemind();
        setBannerVisible(false);
        return;
      }
      const reminder = readUpdateReminder();
      if (reminder && isUpdateReminderActive(reminder, version, Date.now())) {
        snoozeRef.current = reminder;
        setBannerVisible(false);
        scheduleRemind(version, reminder.until);
      } else {
        snoozeRef.current = null;
        if (reminder) clearUpdateReminder();
        setBannerVisible(true);
      }
    },
    [cancelRemind, scheduleRemind],
  );

  // Re-evaluate the popup when "Remind me about updates" is toggled while an
  // update is already known. Turning it off hides the banner immediately.
  const previousRemindUpdates = useRef(remindUpdates);
  useEffect(() => {
    remindUpdatesRef.current = remindUpdates;
    if (previousRemindUpdates.current === remindUpdates) return;
    previousRemindUpdates.current = remindUpdates;
    const current = infoRef.current;
    if (phaseRef.current === "available" && current) {
      applyReminderPolicy(current.version);
    } else if (!remindUpdates) {
      cancelRemind();
      setBannerVisible(false);
    }
  }, [applyReminderPolicy, cancelRemind, remindUpdates]);

  /** Present a newer version, respecting an update prompt setting. */
  const presentUpdate = useCallback(
    (next: UpdateInfo) => {
      infoRef.current = next;
      setInfo(next);
      applyReminderPolicy(next.version);
      setPhase("available");
    },
    [applyReminderPolicy],
  );

  /** No newer release: drop any stale handle, banner and snooze. */
  const forgetUpdate = useCallback(() => {
    infoRef.current = null;
    setInfo(null);
    setBannerVisible(false);
    snoozeRef.current = null;
    clearUpdateReminder();
    cancelRemind();
  }, [cancelRemind]);

  useEffect(() => {
    let cancelled = false;
    void getVersion()
      .then((version) => {
        if (cancelled) return;
        versionRef.current = version;
        setCurrentVersion(version);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, []);

  // The update handle owns a Rust-side resource; release it on unmount.
  useEffect(
    () => () => {
      const update = updateRef.current;
      updateRef.current = null;
      void update?.close().catch(() => undefined);
      pendingInstallCleanupRef.current?.();
      if (remindTimerRef.current !== null) {
        window.clearTimeout(remindTimerRef.current);
        remindTimerRef.current = null;
      }
    },
    [],
  );

  const check = useCallback(
    async (manual = false) => {
      if (checkingRef.current || installingRef.current) return;
      // The installed bundle is already newer than the running process.
      if (phaseRef.current === "ready") return;
      if (manual) autoInstallVersionRef.current = null;
      checkingRef.current = true;
      lastCheckAtRef.current = Date.now();
      setError(null);
      setPhase("checking");

      try {
        if (updatePlatform === "other") {
          setPhase(manual ? "error" : "idle");
          if (manual) {
            setError(
              "In-app updates are available in the macOS and Android builds.",
            );
          }
          return;
        }

        if (updatePlatform === "android") {
          const manifest = await fetchUpdateManifest();
          const androidEntry = manifest.platforms?.["android-aarch64"];
          const latest = manifestVersion(manifest, "android-aarch64");
          if (!latest) {
            throw new Error("The update manifest did not name a version.");
          }

          const installed =
            versionRef.current ?? (await getVersion().catch(() => "0.0.0"));
          versionRef.current = installed;

          if (compareVersions(latest, installed) <= 0) {
            forgetUpdate();
            setPhase(manual ? "up-to-date" : "idle");
            return;
          }

          const downloadUrl = androidDownloadUrl(androidEntry, latest);
          const next: UpdateInfo = {
            version: latest,
            notes: readString(manifest.notes),
            releasedAt: readString(manifest.pub_date),
            downloadUrl,
            sha256: readString(androidEntry?.sha256),
            size: readSize(androidEntry?.size),
          };
          presentUpdate(next);
          return;
        }

        // macOS: the Rust plugin reads the configured endpoint, verifies the
        // manifest signature and tells us whether this build is older.
        const { check: checkDesktop } = await import(
          "@tauri-apps/plugin-updater"
        );

        const previous = updateRef.current;
        updateRef.current = null;
        if (previous) void previous.close().catch(() => undefined);

        let update: Update | null;
        try {
          update = await retryTransient(() =>
            checkDesktop({ timeout: 20_000 }),
          );
        } catch (error) {
          // The plugin's request goes through its own HTTP stack. When only
          // that stack is unhappy (proxy, TLS, a release CDN that briefly
          // refuses connections) the manifest is still reachable over the HTTP
          // plugin, which is enough to answer the user's actual question.
          if (isTransientNetworkError(error)) {
            const installed =
              versionRef.current ?? (await getVersion().catch(() => null));
            const latest = await fetchUpdateManifest()
              .then((manifest) => manifestVersion(manifest, "darwin-aarch64"))
              .catch(() => null);
            if (installed && latest && compareVersions(latest, installed) <= 0) {
              versionRef.current = installed;
              forgetUpdate();
              setPhase(manual ? "up-to-date" : "idle");
              return;
            }
          }
          throw error;
        }

        if (!update) {
          forgetUpdate();
          setPhase(manual ? "up-to-date" : "idle");
          return;
        }

        updateRef.current = update;
        versionRef.current = update.currentVersion;
        setCurrentVersion(update.currentVersion);
        // The plugin only exposes the verified version and body; the byte size
        // lives in the raw manifest entry for this target.
        const rawPlatforms =
          update.rawJson && typeof update.rawJson === "object"
            ? (update.rawJson.platforms as
                | Record<string, { size?: unknown } | undefined>
                | undefined)
            : undefined;
        const darwinEntry =
          rawPlatforms?.["darwin-aarch64"] ??
          Object.entries(rawPlatforms ?? {}).find(([target]) =>
            target.startsWith("darwin-"),
          )?.[1];

        const next: UpdateInfo = {
          version: update.version,
          notes: update.body ?? null,
          releasedAt: update.date ?? null,
          downloadUrl: null,
          sha256: null,
          size: readSize(darwinEntry?.size),
        };
        presentUpdate(next);
      } catch (error) {
        // A silent launch check must never turn startup into an error screen.
        if (!manual) {
          setPhase("idle");
          return;
        }
        setError(userFacingUpdateError(error));
        setPhase("error");
        setBannerVisible(remindUpdatesRef.current);
      } finally {
        checkingRef.current = false;
      }
    },
    [forgetUpdate, presentUpdate, updatePlatform],
  );

  /**
   * Install as soon as the user comes back from the "install unknown apps"
   * screen. Android only applies that grant when the screen is left, so the
   * installer cannot be launched in the same turn as the settings intent.
   */
  const armAndroidInstall = useCallback((apkPath: string) => {
    if (typeof window === "undefined") return;
    pendingInstallCleanupRef.current?.();

    // Focus and visibilitychange can both fire on the way back, and each one
    // schedules its own attempt. Without this latch the package installer
    // would be launched twice.
    let launched = false;
    let retries = 0;
    let timer: number | null = null;

    function clearTimer() {
      if (timer !== null) {
        window.clearTimeout(timer);
        timer = null;
      }
    }

    function cleanup() {
      clearTimer();
      document.removeEventListener("visibilitychange", onReturn);
      window.removeEventListener("focus", onReturn);
      pendingInstallCleanupRef.current = null;
    }

    function schedule(delay: number) {
      clearTimer();
      timer = window.setTimeout(attempt, delay);
    }

    function attempt() {
      timer = null;
      // The user may still be in Settings; keep the retry budget for the turn
      // that actually brings OpenDrop back to the foreground.
      if (launched || document.visibilityState === "hidden") return;
      if (androidInstaller()?.canInstallPackages?.() !== true) {
        // One UI sometimes applies the grant a moment after the activity is
        // focused. Retry briefly before giving the user a tappable retry.
        if (retries < ANDROID_INSTALL_RETRIES) {
          retries += 1;
          schedule(ANDROID_INSTALL_RETRY_MS);
          return;
        }
        cleanup();
        setError(
          'Allow OpenDrop to install unknown apps, then tap Install again.',
        );
        setPhase("available");
        setBannerVisible(remindUpdatesRef.current);
        return;
      }
      launched = true;
      cleanup();
      const result = launchAndroidInstaller(apkPath);
      if (result.launched) {
        setPhase("installing");
        return;
      }
      setError(result.message);
      setPhase("error");
      setBannerVisible(remindUpdatesRef.current);
    }

    function onReturn() {
      // Do not spend the retry budget while Settings is still in front; the
      // visible/focus events fire again when the user comes back.
      if (document.visibilityState === "hidden") return;
      retries = 0;
      // The grant lands a beat after the app regains focus.
      schedule(ANDROID_INSTALL_RETURN_DELAY_MS);
    }

    document.addEventListener("visibilitychange", onReturn);
    window.addEventListener("focus", onReturn);
    pendingInstallCleanupRef.current = cleanup;
  }, []);

  const installUpdate = useCallback(async (auto = false) => {
    if (installingRef.current) return;
    setError(null);

    if (updatePlatform === "android") {
      const current = infoRef.current;
      const url = current?.downloadUrl;
      if (!url) return;

      installingRef.current = true;
      setPhase("downloading");
      setProgress({ downloaded: 0, total: null, percent: null });

      let unlisten: UnlistenFn | undefined;
      try {
        // The APK is streamed and hashed in Rust: the WebView cannot write to
        // the cache directory, and a browser download would bypass the digest
        // check entirely.
        unlisten = await listen<AndroidUpdateProgress>(
          "android-update-progress",
          (event) => {
            const downloaded =
              typeof event.payload?.downloaded === "number"
                ? event.payload.downloaded
                : 0;
            const total = readSize(event.payload?.total);
            setProgress({
              downloaded,
              total,
              percent:
                total && downloaded > 0
                  ? Math.min(100, Math.round((downloaded / total) * 100))
                  : null,
            });
          },
        );

        const apkPath = await invoke<string>("download_android_update", {
          url,
          expectedSha256: current?.sha256 ?? null,
        });

        setPhase("installing");
        setProgress({
          downloaded: current?.size ?? 0,
          total: current?.size ?? null,
          percent: 100,
        });

        const installer = androidInstaller();
        if (!installer?.installApk) {
          throw new Error(
            "This build cannot install updates; install the APK from the release page.",
          );
        }
        if (installer.canInstallPackages?.() === true) {
          const result = launchAndroidInstaller(apkPath);
          if (!result.launched) throw new Error(result.message);
        } else if (installer.openInstallPermissionSettings) {
          // Android only applies the grant when Settings is left, so launch on
          // the way back instead of in this turn.
          armAndroidInstall(apkPath);
          setPhase("permission");
          installer.openInstallPermissionSettings();
        } else {
          throw new Error(
            'Allow OpenDrop to install unknown apps, then tap Install again.',
          );
        }
      } catch (error) {
        setError(userFacingUpdateError(error));
        setPhase("error");
        setBannerVisible(remindUpdatesRef.current);
      } finally {
        unlisten?.();
        installingRef.current = false;
      }
      return;
    }

    if (updatePlatform !== "macos") return;
    const update = updateRef.current;
    if (!update) {
      // The handle was dropped between a check and the click; re-check so the
      // button never becomes a no-op.
      await check(true);
      return;
    }

    installingRef.current = true;
    setPhase("downloading");
    setProgress({ downloaded: 0, total: null, percent: null });

    let downloaded = 0;
    let total: number | null = null;

    try {
      await update.downloadAndInstall((event: DownloadEvent) => {
        if (event.event === "Started") {
          // CDNs that omit Content-Length leave the plugin without a size; the
          // manifest's exact byte count still gives a real percentage.
          const reported = event.data.contentLength;
          total =
            typeof reported === "number" && reported > 0
              ? reported
              : (infoRef.current?.size ?? null);
          setProgress({ downloaded, total, percent: 0 });
          return;
        }
        if (event.event === "Progress") {
          downloaded += event.data.chunkLength;
          setProgress({
            downloaded,
            total,
            percent:
              total && total > 0
                ? Math.min(100, Math.round((downloaded / total) * 100))
                : null,
          });
          return;
        }
        setProgress({ downloaded: total ?? downloaded, total, percent: 100 });
      });

      setPhase("installing");
      updateRef.current = null;
      if (auto) {
        // The bundle is replaced in place; the next launch runs the new
        // version instead of forcing a restart in the middle of a transfer.
        setPhase("ready");
        setBannerVisible(false);
        return;
      }
      const { relaunch } = await import("@tauri-apps/plugin-process");
      await relaunch();
    } catch (error) {
      let message = userFacingUpdateError(error);
      try {
        // The updater replaces the bundle in place, which cannot work while
        // OpenDrop is still running from a mounted DMG.
        const dir = await executableDir();
        if (dir.startsWith("/Volumes/")) {
          message =
            "Move OpenDrop.app into /Applications first to enable in-app updates.";
        }
      } catch {
        // Best effort: keep the original error when the path is unavailable.
      }
      setError(message);
      setPhase("available");
      setBannerVisible(remindUpdatesRef.current);
    } finally {
      installingRef.current = false;
    }
  }, [armAndroidInstall, check, updatePlatform]);

  const installAndRelaunch = useCallback(
    () => installUpdate(false),
    [installUpdate],
  );

  // Auto updates: once an update is found, download and install it without
  // asking. Each version is attempted once so a failed download does not loop.
  useEffect(() => {
    if (!autoUpdates) return;
    if (phase !== "available" || !info) return;
    if (autoInstallVersionRef.current === info.version) return;
    autoInstallVersionRef.current = info.version;
    void installUpdate(true);
  }, [autoUpdates, info, installUpdate, phase]);

  const remindLater = useCallback(() => {
    const current = infoRef.current;
    if (!current || !remindUpdatesRef.current) return;
    const reminder: UpdateReminder = {
      version: current.version,
      until: Date.now() + REMIND_LATER_MS,
    };
    snoozeRef.current = reminder;
    writeUpdateReminder(reminder);
    setBannerVisible(false);
    scheduleRemind(reminder.version, reminder.until);
  }, [scheduleRemind]);

  const dismiss = useCallback(() => setBannerVisible(false), []);

  // Silent check three seconds after launch, then periodically while the app
  // stays open and when the window returns to the foreground.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      if (lastCheckAtRef.current === 0) void check(false);
    }, AUTO_CHECK_DELAY_MS);
    const interval = window.setInterval(() => {
      void check(false);
    }, AUTO_RECHECK_INTERVAL_MS);
    const onReturn = () => {
      if (
        document.visibilityState === "visible" &&
        Date.now() - lastCheckAtRef.current >= FOCUS_RECHECK_COOLDOWN_MS
      ) {
        void check(false);
      }
    };
    document.addEventListener("visibilitychange", onReturn);
    window.addEventListener("focus", onReturn);
    return () => {
      window.clearTimeout(timer);
      window.clearInterval(interval);
      document.removeEventListener("visibilitychange", onReturn);
      window.removeEventListener("focus", onReturn);
    };
  }, [check]);

  return {
    phase,
    platform: updatePlatform,
    currentVersion,
    info,
    progress,
    error,
    bannerVisible,
    check,
    installAndRelaunch,
    remindLater,
    dismiss,
  };
}
