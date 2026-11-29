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
import { isTauri } from "@tauri-apps/api/core";
import { fetch as nativeFetch } from "@tauri-apps/plugin-http";
import { openUrl } from "@tauri-apps/plugin-opener";
import { platform } from "@tauri-apps/plugin-os";
import type { DownloadEvent, Update } from "@tauri-apps/plugin-updater";

export const UPDATE_ENDPOINT =
  "https://github.com/biswyaa28/OpenDrop/releases/latest/download/latest.json";

const RELEASE_DOWNLOAD_BASE =
  "https://github.com/biswyaa28/OpenDrop/releases/download";

/** Wait for the first paint and the local engine before touching the network. */
const AUTO_CHECK_DELAY_MS = 3000;

export type UpdatePlatform = "macos" | "android" | "other";

export type UpdatePhase =
  | "idle"
  | "checking"
  | "available"
  | "up-to-date"
  | "downloading"
  | "installing"
  | "error";

export interface UpdateInfo {
  version: string;
  notes: string | null;
  releasedAt: string | null;
  /** Signed APK download for Android; null on desktop. */
  downloadUrl: string | null;
}

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
  percent: number | null;
}

export interface Updater {
  phase: UpdatePhase;
  platform: UpdatePlatform;
  currentVersion: string | null;
  info: UpdateInfo | null;
  progress: UpdateProgress | null;
  error: string | null;
  /** False after the banner is dismissed; the Settings panel still works. */
  bannerVisible: boolean;
  check: (manual?: boolean) => Promise<void>;
  installAndRelaunch: () => Promise<void>;
  dismiss: () => void;
}

interface LatestManifest {
  version?: unknown;
  notes?: unknown;
  pub_date?: unknown;
  platforms?: Record<
    string,
    { version?: unknown; url?: unknown; sha256?: unknown } | undefined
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

function readString(value: unknown): string | null {
  return typeof value === "string" && value.trim().length > 0
    ? value.trim()
    : null;
}

export function useUpdater(): Updater {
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
    },
    [],
  );

  const check = useCallback(
    async (manual = false) => {
      if (checkingRef.current || installingRef.current) return;
      checkingRef.current = true;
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
          // GitHub release assets do not send CORS headers, so the request runs
          // through the Rust HTTP plugin (the URL is allow-listed in the
          // capability). It never reads the WebView cache, and `no-store` keeps
          // the intent explicit if the transport ever changes.
          const response = await nativeFetch(UPDATE_ENDPOINT, {
            cache: "no-store",
            headers: { Accept: "application/json" },
          });
          if (!response.ok) {
            throw new Error(`Update server returned HTTP ${response.status}.`);
          }
          const manifest = (await response.json()) as LatestManifest;
          const androidEntry = manifest.platforms?.["android-aarch64"];
          const latest = (
            readString(androidEntry?.version) ??
            readString(manifest.version) ??
            ""
          ).replace(/^v/i, "");
          if (!latest) {
            throw new Error("The update manifest did not name a version.");
          }

          const installed =
            versionRef.current ?? (await getVersion().catch(() => "0.0.0"));
          versionRef.current = installed;

          if (compareVersions(latest, installed) <= 0) {
            setInfo(null);
            infoRef.current = null;
            setBannerVisible(false);
            setPhase(manual ? "up-to-date" : "idle");
            return;
          }

          const downloadUrl =
            readString(androidEntry?.url) ??
            `${RELEASE_DOWNLOAD_BASE}/v${latest}/OpenDrop-v${latest}-android-arm64.apk`;
          const next: UpdateInfo = {
            version: latest,
            notes: readString(manifest.notes),
            releasedAt: readString(manifest.pub_date),
            downloadUrl,
          };
          infoRef.current = next;
          setInfo(next);
          setBannerVisible(true);
          setPhase("available");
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

        const update = await checkDesktop({ timeout: 20_000 });
        if (!update) {
          infoRef.current = null;
          setInfo(null);
          setBannerVisible(false);
          setPhase(manual ? "up-to-date" : "idle");
          return;
        }

        updateRef.current = update;
        versionRef.current = update.currentVersion;
        setCurrentVersion(update.currentVersion);
        const next: UpdateInfo = {
          version: update.version,
          notes: update.body ?? null,
          releasedAt: update.date ?? null,
          downloadUrl: null,
        };
        infoRef.current = next;
        setInfo(next);
        setBannerVisible(true);
        setPhase("available");
      } catch (error) {
        // A silent launch check must never turn startup into an error screen.
        if (!manual) {
          setPhase("idle");
          return;
        }
        setError(errorMessage(error));
        setPhase("error");
        setBannerVisible(true);
      } finally {
        checkingRef.current = false;
      }
    },
    [updatePlatform],
  );

  const installAndRelaunch = useCallback(async () => {
    if (installingRef.current) return;
    setError(null);

    if (updatePlatform === "android") {
      const url = infoRef.current?.downloadUrl;
      if (!url) return;
      installingRef.current = true;
      try {
        // The opener plugin hands the URL to Android's browser, which downloads
        // the signed APK and launches the system installer.
        await openUrl(url);
        setPhase("available");
      } catch {
        try {
          window.open(url, "_blank", "noopener,noreferrer");
        } catch (error) {
          setError(errorMessage(error));
          setPhase("error");
        }
      } finally {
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
          total = event.data.contentLength ?? null;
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
      const { relaunch } = await import("@tauri-apps/plugin-process");
      await relaunch();
    } catch (error) {
      setError(errorMessage(error));
      setPhase("available");
      setBannerVisible(true);
    } finally {
      installingRef.current = false;
    }
  }, [check, updatePlatform]);

  const dismiss = useCallback(() => setBannerVisible(false), []);

  // Silent check three seconds after launch. The timeout is cleared on unmount,
  // so a window that closes immediately never starts a network request.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      void check(false);
    }, AUTO_CHECK_DELAY_MS);
    return () => window.clearTimeout(timer);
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
    dismiss,
  };
}
