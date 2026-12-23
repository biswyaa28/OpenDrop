/**
 * Live background-sync status and checklist for macOS and Android.
 *
 * The same hook powers the post-pairing explainer and the Settings overview so
 * both always show the same live permission/service state.
 */

import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AppSettings } from "../types";
import { currentPlatform } from "./open";
import {
  isIgnoringBatteryOptimizations,
  isNotificationAccessEnabled,
  isPostNotificationsEnabled,
  isSyncPaused,
  isSyncServiceRunning,
  openBatteryOptimizationSettings,
  openNotificationAccessSettings,
  requestPostNotificationsPermission,
  setSyncPaused,
  startSyncService,
} from "./androidBridge";

export type BackgroundLevel = "active" | "needs_permission" | "limited" | "off";
export type BackgroundCheckStatus = "ok" | "action" | "limited" | "off" | "unavailable";

export interface BackgroundCheck {
  id: string;
  label: string;
  detail: string;
  status: BackgroundCheckStatus;
  actionLabel?: string;
  onAction?: () => void | Promise<void>;
}

export interface BackgroundSyncStatus {
  platform: "macos" | "android" | "other";
  level: BackgroundLevel;
  label: string;
  summary: string;
  checks: BackgroundCheck[];
  refresh: () => void;
}

function platformKind(): "macos" | "android" | "other" {
  const platform = currentPlatform();
  if (platform === "macos") return "macos";
  if (platform === "android") return "android";
  return "other";
}

function levelLabel(level: BackgroundLevel): string {
  switch (level) {
    case "active":
      return "Active";
    case "needs_permission":
      return "Needs permission";
    case "limited":
      return "Limited";
    default:
      return "Off";
  }
}

/**
 * `settings` drives whether each platform check matters (for example,
 * Notification Access is only required while notification mirroring is on).
 */
export function useBackgroundSyncStatus(
  settings: AppSettings | null,
): BackgroundSyncStatus {
  const platform = platformKind();
  const syncWanted = Boolean(
    settings && (settings.notification_sync || settings.clipboard_sync),
  );
  const [tick, setTick] = useState(0);
  const [loginStatus, setLoginStatus] = useState<string>("unavailable");

  const refresh = useCallback(() => setTick((value) => value + 1), []);

  // Refresh when the user comes back from a system settings screen.
  useEffect(() => {
    if (platform === "other") return;
    const onFocus = () => refresh();
    const onVisible = () => {
      if (document.visibilityState === "visible") refresh();
    };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisible);
    const timer = window.setInterval(refresh, platform === "android" ? 3000 : 5000);
    return () => {
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisible);
      window.clearInterval(timer);
    };
  }, [platform, refresh]);

  useEffect(() => {
    if (platform !== "macos") return;
    let cancelled = false;
    const load = () => {
      invoke<string>("get_launch_at_login_status")
        .then((status) => {
          if (!cancelled) setLoginStatus(status);
        })
        .catch(() => {
          if (!cancelled) setLoginStatus("unavailable");
        });
    };
    load();
    return () => {
      cancelled = true;
    };
  }, [platform, tick]);

  if (platform === "android") {
    const notificationAccess = isNotificationAccessEnabled();
    const postNotifications = isPostNotificationsEnabled();
    const batteryUnrestricted = isIgnoringBatteryOptimizations();
    const running = isSyncServiceRunning();
    const paused = isSyncPaused();

    const checks: BackgroundCheck[] = [
      {
        id: "notification_access",
        label: "Notification access",
        detail: notificationAccess
          ? "Granted. OpenDrop can mirror notifications in the background."
          : settings?.notification_sync
            ? "Grant Notification Access so notifications keep arriving when OpenDrop is closed."
            : "Only needed for notification mirroring.",
        status: notificationAccess
          ? "ok"
          : settings?.notification_sync
            ? "action"
            : "off",
        actionLabel:
          !notificationAccess && settings?.notification_sync ? "Grant" : undefined,
        onAction: openNotificationAccessSettings,
      },
      {
        id: "notifications_permission",
        label: "Visible notification",
        detail: postNotifications
          ? "Allowed. The ongoing sync notification stays visible."
          : "Allow notifications so the persistent sync notice and clipboard alerts are visible.",
        status: !syncWanted ? "off" : postNotifications ? "ok" : "action",
        actionLabel: syncWanted && !postNotifications ? "Allow" : undefined,
        onAction: requestPostNotificationsPermission,
      },
      {
        id: "battery_unrestricted",
        label: "Unrestricted battery",
        detail: batteryUnrestricted
          ? "Battery optimization is off for OpenDrop."
          : "Set OpenDrop to Unrestricted so Android does not pause background sync.",
        status: batteryUnrestricted ? "ok" : "limited",
        actionLabel: batteryUnrestricted ? undefined : "Open settings",
        onAction: openBatteryOptimizationSettings,
      },
      {
        id: "sync_service",
        label: "Background sync",
        detail: !syncWanted
          ? "Turned off in Settings."
          : paused
            ? "Paused from the ongoing notification. Resume to keep syncing."
            : running
              ? "Running with an ongoing notification."
              : "Not running yet. Start the foreground service to keep syncing after closing OpenDrop.",
        status: !syncWanted ? "off" : paused || !running ? "limited" : "ok",
        actionLabel: !syncWanted
          ? undefined
          : paused
            ? "Resume"
            : !running
              ? "Start"
              : undefined,
        onAction: paused
          ? () => {
              setSyncPaused(false);
              refresh();
            }
          : () => {
              startSyncService();
              refresh();
            },
      },
    ];

    let level: BackgroundLevel = "active";
    if (!syncWanted) {
      level = "off";
    } else if (
      checks.some(
        (check) =>
          check.status === "action" &&
          (check.id === "notification_access" || check.id === "notifications_permission"),
      )
    ) {
      level = "needs_permission";
    } else if (checks.some((check) => check.status === "action" || check.status === "limited")) {
      level = "limited";
    }

    const summary =
      level === "active"
        ? "Syncing in the background with a persistent notification."
        : level === "needs_permission"
          ? "Grant the remaining permissions so background sync keeps working."
          : level === "limited"
            ? "Fix the items below for reliable background sync."
            : "Clipboard and notification sync are turned off in Settings.";

    return {
      platform,
      level,
      label: levelLabel(level),
      summary,
      checks,
      refresh,
    };
  }

  if (platform === "macos") {
    const launchChecks: BackgroundCheck[] =
      loginStatus === "enabled"
        ? [
            {
              id: "launch_at_login",
              label: "Launch at Login",
              detail: "OpenDrop starts automatically when you sign in.",
              status: "ok",
            },
          ]
        : loginStatus === "requires_approval"
          ? [
              {
                id: "launch_at_login",
                label: "Launch at Login",
                detail:
                  "Approve OpenDrop in System Settings › General › Login Items.",
                status: "action",
                actionLabel: "Open Login Items",
                onAction: async () => {
                  try {
                    await invoke("open_login_items_settings");
                  } catch (err) {
                    console.warn("opendrop: could not open Login Items settings", err);
                  }
                  refresh();
                },
              },
            ]
          : loginStatus === "not_registered"
            ? [
                {
                  id: "launch_at_login",
                  label: "Launch at Login",
                  detail:
                    "Sync stops after a restart until you open OpenDrop again.",
                  status: "limited",
                  actionLabel: "Turn on",
                  onAction: async () => {
                    try {
                      const status = await invoke<string>("set_launch_at_login", {
                        enabled: true,
                      });
                      setLoginStatus(status);
                    } catch (err) {
                      console.warn("opendrop: could not enable Launch at Login", err);
                    }
                    refresh();
                  },
                },
              ]
            : [
                {
                  id: "launch_at_login",
                  label: "Launch at Login",
                  detail:
                    loginStatus === "unavailable"
                      ? "This option is not available on this system."
                      : "Could not register OpenDrop as a login item.",
                  status: "unavailable",
                },
              ];

    const checks: BackgroundCheck[] = [
      {
        id: "macos_background",
        label: "Background sync",
        detail: syncWanted
          ? "Closing the window hides OpenDrop in the menu bar and keeps syncing. Quitting with ⌘Q or Quit OpenDrop stops sync."
          : "Clipboard and notification sync are turned off in Settings.",
        status: syncWanted ? "ok" : "off",
      },
      ...launchChecks,
    ];

    let level: BackgroundLevel = "active";
    if (!syncWanted) {
      level = "off";
    } else if (loginStatus === "requires_approval") {
      level = "needs_permission";
    } else if (loginStatus !== "enabled") {
      level = "limited";
    }

    const summary =
      level === "active"
        ? "Active in the menu bar while OpenDrop stays running. Quit OpenDrop to stop sync."
        : level === "needs_permission"
          ? "Approve OpenDrop in Login Items so it can start after you sign in."
          : level === "limited"
            ? "Sync works while OpenDrop is open; turn on Launch at Login so it starts after restarts."
            : "Clipboard and notification sync are turned off in Settings.";

    return {
      platform,
      level,
      label: levelLabel(level),
      summary,
      checks,
      refresh,
    };
  }

  return {
    platform,
    level: syncWanted ? "active" : "off",
    label: levelLabel(syncWanted ? "active" : "off"),
    summary: "Background sync controls are available on macOS and Android.",
    checks: [],
    refresh,
  };
}
