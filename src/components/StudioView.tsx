import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Bell,
  Check,
  ChevronLeft,
  ChevronRight,
  ClipboardList,
  Download,
  FolderOpen,
  HardDrive,
  Info,
  Loader2,
  Palette,
  RefreshCw,
  RotateCcw,
  Save,
  Share2,
  ShieldCheck,
  Wrench,
  type LucideIcon,
} from "lucide-react";
import type { AppSettings, ClipboardSyncScope } from "../types";
import { isThemeSelected, THEMES } from "../themes";
import type { Updater } from "../lib/updater";
import type { Feedback } from "../utils/feedback";
import {
  hasAndroidBridge,
  isGalleryAutoSaveEnabled,
  isNotificationAccessEnabled,
  openNotificationAccessSettings,
  setGalleryAutoSaveEnabled,
} from "../utils/androidBridge";
import { currentPlatform } from "../utils/open";
import { normalizeSelection } from "../utils/files";
import { useLiveClipboardSync } from "../utils/liveClipboard";
import { useBackgroundSyncStatus } from "../utils/backgroundStatus";
import M3Switch from "./ui/M3Switch";
import Modal from "./ui/Modal";
import NewtonsCradle from "./ui/NewtonsCradle";
import SegmentedControl from "./ui/SegmentedControl";

export type SettingsCategory =
  | "appearance"
  | "device"
  | "sharing"
  | "clipboard"
  | "notifications"
  | "advanced"
  | "about";

const LIVE_SCOPE_OPTIONS: { id: string; label: string }[] = [
  { id: "paired", label: "Paired only" },
  { id: "all", label: "All discovered" },
];

/** Hours; `0` disables expiry entirely. */
const RETENTION_OPTIONS: { id: string; label: string }[] = [
  { id: "1", label: "1 hour" },
  { id: "24", label: "24 hours" },
  { id: "168", label: "7 days" },
  { id: "0", label: "Never" },
];

interface StudioViewProps {
  settings: AppSettings | null;
  feedback: Feedback;
  /** Shared with the launch check and the banner in App. */
  updater: Updater;
  /** The open category, or `null` for the overview. Owned by App so the
   * Android Back button and the Clipboard tab's link can drive it. */
  category: SettingsCategory | null;
  onCategoryChange: (category: SettingsCategory | null) => void;
  onSave: (patch: Partial<AppSettings>) => void;
  onOpenBackgroundSetup?: () => void;
  onError: (message: string) => void;
}

interface SwitchRowProps {
  title: string;
  /** One line saying what the switch does. */
  hint: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}

function SwitchRow({ title, hint, checked, onChange }: SwitchRowProps) {
  const id = useId();
  return (
    <div className="setting-row">
      <div className="setting-copy">
        <span className="setting-title" id={id}>
          {title}
        </span>
        <span className="setting-hint">{hint}</span>
      </div>
      <M3Switch checked={checked} onChange={onChange} label={title} />
    </div>
  );
}

interface CategoryMeta {
  id: SettingsCategory;
  title: string;
  icon: LucideIcon;
}

const CATEGORIES: CategoryMeta[] = [
  { id: "appearance", title: "Appearance", icon: Palette },
  { id: "device", title: "Device & files", icon: HardDrive },
  { id: "sharing", title: "Sharing", icon: Share2 },
  { id: "clipboard", title: "Clipboard", icon: ClipboardList },
  { id: "notifications", title: "Notifications", icon: Bell },
  { id: "advanced", title: "Advanced", icon: Wrench },
  { id: "about", title: "About & updates", icon: Info },
];

export default function StudioView({
  settings,
  feedback,
  updater,
  category,
  onCategoryChange,
  onSave,
  onOpenBackgroundSetup,
  onError,
}: StudioViewProps) {
  const backgroundStatus = useBackgroundSyncStatus(settings);
  const [deviceName, setDeviceName] = useState(settings?.device_name ?? "");
  const [notificationAccess, setNotificationAccess] = useState(false);
  const [galleryAutoSave, setGalleryAutoSave] = useState(isGalleryAutoSaveEnabled);
  const [confirmReset, setConfirmReset] = useState(false);
  // Live capture mirrors `settings.clipboard_sync` through the shared store;
  // App.tsx reconciles it, so this is a read-only view of the same switch.
  const liveClipboard = useLiveClipboardSync();
  // Android hands the picker back content:// URIs, which are not usable as a
  // filesystem download directory. Received files go to Download/OpenDrop.
  const androidDownloads = hasAndroidBridge();
  const android = currentPlatform() === "android";

  const titleRef = useRef<HTMLHeadingElement>(null);
  const previousCategory = useRef<SettingsCategory | null>(category);
  // Focus follows navigation so keyboard and screen-reader users land on the
  // new page title instead of a control that no longer exists.
  useEffect(() => {
    if (previousCategory.current !== category) {
      titleRef.current?.focus({ preventScroll: true });
    }
    previousCategory.current = category;
  }, [category]);

  useEffect(() => {
    setDeviceName(settings?.device_name ?? "");
  }, [settings?.device_name]);

  // Notification Access is granted in a separate system screen, so refresh the
  // status when the user comes back to the app.
  useEffect(() => {
    if (!androidDownloads) return;
    const refresh = () => setNotificationAccess(isNotificationAccessEnabled());
    refresh();
    window.addEventListener("focus", refresh);
    document.addEventListener("visibilitychange", refresh);
    return () => {
      window.removeEventListener("focus", refresh);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [androidDownloads]);

  if (!settings) {
    return (
      <div className="view-stack studio-view">
        <div className="m3-card loading-card">
          <NewtonsCradle size={40} label="Loading settings" />
          Loading settings…
        </div>
      </div>
    );
  }

  const dirtyName =
    deviceName.trim().length > 0 && deviceName.trim() !== settings.device_name;

  const themeName =
    THEMES.find((theme) => isThemeSelected(settings.theme, theme.id))?.name ??
    "Paper";

  // Each card reports the state of what is inside, so the overview answers
  // "is this on?" without opening anything.
  const summaries: Record<SettingsCategory, string> = {
    appearance: `${themeName} theme · sounds ${settings.sound_effects ? "on" : "off"}`,
    device: deviceName.trim() || settings.device_name || "Unnamed device",
    sharing: [
      settings.auto_accept_trusted ? "Auto-accept on" : "Auto-accept off",
      ...(androidDownloads
        ? []
        : [settings.quick_share_enabled ? "Quick Share on" : "Quick Share off"]),
    ].join(" · "),
    clipboard: settings.clipboard_sync
      ? `Sync on · ${liveClipboard.scope === "all" ? "all discovered" : "paired only"}`
      : "Sync off",
    notifications: settings.notification_sync ? "Mirroring on" : "Mirroring off",
    advanced: settings.show_telemetry ? "Status pill shown" : "Status pill hidden",
    about:
      updater.phase === "ready"
        ? "Restart to finish updating"
        : updater.currentVersion
          ? `Version ${updater.currentVersion}`
          : "Check for updates",
  };

  function saveName() {
    if (!dirtyName) return;
    feedback.success();
    onSave({ device_name: deviceName.trim() });
  }

  async function changeDownloadFolder() {
    if (androidDownloads) {
      onError(
        "Android always writes received files to Download/OpenDrop; the folder cannot be changed here.",
      );
      return;
    }
    feedback.tap();
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        title: "Choose OpenDrop download folder",
      });
      const [path] = normalizeSelection(picked);
      if (path) onSave({ download_dir: path });
    } catch (err) {
      onError(String(err));
    }
  }

  function renderCategory(id: SettingsCategory, settings: AppSettings): ReactNode {
    switch (id) {
      case "appearance":
        return (
          <>
            <section className="m3-card">
              <h2 className="section-title">Theme</h2>
              <p className="setting-hint section-sub">
                Black, white and grey only. Pick the one that suits your light.
              </p>
              <div className="theme-grid" role="radiogroup" aria-label="Theme">
                {THEMES.map((theme) => {
                  const active = isThemeSelected(settings.theme, theme.id);
                  return (
                    <button
                      key={theme.id}
                      type="button"
                      role="radio"
                      aria-checked={active}
                      className={`theme-card ${active ? "is-active" : ""}`}
                      onClick={() => {
                        feedback.tap();
                        onSave({ theme: theme.id });
                      }}
                    >
                      <span
                        className="theme-preview"
                        style={{ background: theme.preview.canvas }}
                        aria-hidden
                      >
                        <span
                          className="preview-bar preview-bar-wide"
                          style={{ background: theme.preview.surface }}
                        />
                        <span className="preview-line-group">
                          <span
                            className="preview-bar"
                            style={{ background: theme.preview.ink }}
                          />
                          <span
                            className="preview-bar preview-bar-muted"
                            style={{ background: theme.preview.ink, opacity: 0.35 }}
                          />
                        </span>
                      </span>
                      <span className="theme-card-copy">
                        <strong>{theme.name}</strong>
                        <span className="setting-hint">{theme.tagline}</span>
                      </span>
                      {active && (
                        <span className="theme-check" aria-hidden>
                          <Check size={13} />
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            </section>

            <section className="m3-card">
              <h2 className="section-title">Feedback</h2>
              <div className="setting-list">
                <SwitchRow
                  title="UI sounds"
                  hint="Play a short tone when a transfer starts or finishes."
                  checked={settings.sound_effects}
                  onChange={(value) => onSave({ sound_effects: value })}
                />
                <SwitchRow
                  title="Haptic feedback"
                  hint="Vibrate on taps and transfer events."
                  checked={settings.haptics}
                  onChange={(value) => onSave({ haptics: value })}
                />
              </div>
            </section>
          </>
        );

      case "device":
        return (
          <section className="m3-card">
            <h2 className="section-title">This device</h2>
            <div className="field-row">
              <label className="m3-field">
                <span className="m3-field-label">Device name</span>
                <input
                  className="m3-input"
                  value={deviceName}
                  maxLength={64}
                  onChange={(event) => setDeviceName(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") saveName();
                  }}
                />
              </label>
              <button
                type="button"
                className="m3-button m3-button-filled"
                onClick={saveName}
                disabled={!dirtyName}
              >
                <Save size={15} />
                Save
              </button>
            </div>
            <p className="setting-hint">
              Other devices see this name when they find you nearby.
            </p>

            <div className="download-row">
              <FolderOpen size={18} aria-hidden />
              <div className="download-copy">
                <span className="setting-title">Download folder</span>
                <span
                  className="download-path"
                  title={settings.download_dir ?? undefined}
                >
                  {androidDownloads
                    ? "Download/OpenDrop (managed by Android)"
                    : (settings.download_dir ?? "System Downloads")}
                </span>
              </div>
              <button
                type="button"
                className="m3-button m3-button-outlined"
                onClick={() => void changeDownloadFolder()}
                disabled={androidDownloads}
                title={
                  androidDownloads
                    ? "Android manages the public download folder"
                    : "Choose the folder received files are saved to"
                }
              >
                {androidDownloads ? "Managed" : "Change"}
              </button>
            </div>

            {androidDownloads && android && (
              <div className="setting-list">
                <SwitchRow
                  title="Auto-save media to Gallery"
                  hint="Copy received photos and videos into your Gallery."
                  checked={galleryAutoSave}
                  onChange={(value) => {
                    feedback.tap();
                    setGalleryAutoSave(value);
                    setGalleryAutoSaveEnabled(value);
                  }}
                />
              </div>
            )}
          </section>
        );

      case "sharing":
        return (
          <section className="m3-card">
            <h2 className="section-title">Who can send to you</h2>
            <div className="setting-list">
              <SwitchRow
                title="Auto-accept trusted devices"
                hint="Skip the accept prompt for a device already paired here."
                checked={settings.auto_accept_trusted}
                onChange={(value) => onSave({ auto_accept_trusted: value })}
              />
              {!androidDownloads && (
                <SwitchRow
                  title="Quick Share"
                  hint="Appear in Android's nearby share sheet so phones can send to this Mac."
                  checked={settings.quick_share_enabled}
                  onChange={(value) => onSave({ quick_share_enabled: value })}
                />
              )}
            </div>
          </section>
        );

      case "clipboard":
        return (
          <>
            <section className="m3-card">
              <h2 className="section-title">Sync</h2>
              <div className="setting-list">
                <SwitchRow
                  title="Clipboard sync"
                  hint="Copy on one device, paste on another automatically."
                  checked={settings.clipboard_sync}
                  onChange={(value) => onSave({ clipboard_sync: value })}
                />
              </div>
              {settings.clipboard_sync && (
                <div className="control-block">
                  <div className="setting-copy">
                    <span className="setting-title">Sync scope</span>
                    <span className="setting-hint">
                      Who receives an automatic clipboard capture.
                    </span>
                  </div>
                  <SegmentedControl
                    options={LIVE_SCOPE_OPTIONS}
                    value={liveClipboard.scope}
                    onChange={(value) =>
                      liveClipboard.setScope(value as ClipboardSyncScope)
                    }
                    ariaLabel="Clipboard sync scope"
                  />
                </div>
              )}
            </section>

            <section className="m3-card">
              <h2 className="section-title">History</h2>
              <div className="setting-list">
                <SwitchRow
                  title="Keep history"
                  hint="Remember recent clips on this device so they survive a restart."
                  checked={settings.clipboard_history_persist}
                  onChange={(value) => onSave({ clipboard_history_persist: value })}
                />
              </div>
              <div className="control-block">
                <div className="setting-copy">
                  <span className="setting-title">Keep clips for</span>
                  <span className="setting-hint">
                    Older clips are removed automatically.
                  </span>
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
              {androidDownloads && (
                <div className="setting-row">
                  <div className="setting-copy">
                    <span className="setting-title">Quick Settings tile</span>
                    <span className="setting-hint">
                      Add the OpenDrop tile from Android's Quick Settings to
                      send your clipboard in one tap.
                    </span>
                  </div>
                </div>
              )}
            </section>
          </>
        );

      case "notifications":
        return (
          <section className="m3-card">
            <h2 className="section-title">Mirroring</h2>
            <div className="setting-list">
              <SwitchRow
                title="Notification mirroring"
                hint="Show your phone's notifications on paired desktops."
                checked={settings.notification_sync}
                onChange={(value) => onSave({ notification_sync: value })}
              />
              {androidDownloads && (
                <div className="setting-row">
                  <div className="setting-copy">
                    <span className="setting-title">Notification access</span>
                    <span className="setting-hint">
                      {notificationAccess
                        ? "Granted. OpenDrop can read notifications to mirror them."
                        : "Android needs your permission before OpenDrop can read notifications."}
                    </span>
                  </div>
                  <button
                    type="button"
                    className={`m3-button ${
                      notificationAccess ? "m3-button-outlined" : "m3-button-filled"
                    }`}
                    onClick={() => {
                      feedback.tap();
                      openNotificationAccessSettings();
                    }}
                    disabled={notificationAccess}
                  >
                    {notificationAccess ? <Check size={15} /> : <Bell size={15} />}
                    {notificationAccess ? "Enabled" : "Grant"}
                  </button>
                </div>
              )}
            </div>

            {settings.muted_notification_apps.length > 0 && (
              <div className="muted-apps">
                <span className="muted-apps-label">Muted apps</span>
                {settings.muted_notification_apps.map((packageName) => (
                  <button
                    key={packageName}
                    type="button"
                    className="filter-chip"
                    onClick={() =>
                      onSave({
                        muted_notification_apps:
                          settings.muted_notification_apps.filter(
                            (entry) => entry !== packageName,
                          ),
                      })
                    }
                    title={`Unmute ${packageName}`}
                  >
                    {packageName} · Unmute
                  </button>
                ))}
              </div>
            )}
          </section>
        );

      case "advanced":
        return (
          <>
            <section className="m3-card">
              <h2 className="section-title">Connection</h2>
              <div className="setting-list">
                <div className="setting-row">
                  <div className="setting-copy">
                    <span className="setting-title">Relay fallback</span>
                    <span className="setting-hint">
                      When two devices cannot connect directly, OpenDrop relays
                      the encrypted traffic instead. This is automatic and
                      cannot be changed here.
                    </span>
                  </div>
                  <span className="soft-badge">Automatic</span>
                </div>
                <SwitchRow
                  title="Telemetry pill"
                  hint="Show a live connection status chip in the header."
                  checked={settings.show_telemetry}
                  onChange={(value) => onSave({ show_telemetry: value })}
                />
              </div>
            </section>

            <section className="m3-card">
              <h2 className="section-title">Reset</h2>
              <div className="setting-row">
                <div className="setting-copy">
                  <span className="setting-title">Reset defaults</span>
                  <span className="setting-hint">
                    Restore the default theme and display options. Paired
                    devices and files are not touched.
                  </span>
                </div>
                <button
                  type="button"
                  className="m3-button m3-button-outlined"
                  onClick={() => setConfirmReset(true)}
                >
                  <RotateCcw size={15} />
                  Reset
                </button>
              </div>
            </section>
          </>
        );

      case "about":
        return (
          <section className="m3-card">
            <h2 className="section-title">OpenDrop</h2>
            <p className="setting-hint section-sub">
              <span className="mono">
                {updater.currentVersion ? `v${updater.currentVersion}` : "Version unknown"}
              </span>
            </p>
            <div className="update-status-row">
              <div className="setting-copy">
                <span className="setting-title">{updateTitle(updater)}</span>
                {updater.phase === "available" && updater.info?.notes && (
                  <p className="update-notes" title={updater.info.notes}>
                    {updater.info.notes}
                  </p>
                )}
                {updater.phase === "ready" && (
                  <p className="update-notes">
                    OpenDrop {updater.info?.version} is installed. Restart the
                    app to use it.
                  </p>
                )}
                {updater.phase === "downloading" && (
                  <span
                    className={`update-progress ${
                      updater.progress?.percent === null ? "is-indeterminate" : ""
                    }`}
                    aria-hidden
                  >
                    <span
                      style={
                        updater.progress?.percent === null
                          ? undefined
                          : { width: `${updater.progress?.percent ?? 0}%` }
                      }
                    />
                  </span>
                )}
                {updater.error && (
                  <span className="update-error">{updater.error}</span>
                )}
              </div>

              <div className="update-actions">
                {updater.phase === "available" && (
                  <button
                    type="button"
                    className="m3-button m3-button-filled"
                    onClick={() => void updater.installAndRelaunch()}
                  >
                    <Download size={15} />
                    {updater.platform === "android"
                      ? "Install update"
                      : "Install and relaunch"}
                  </button>
                )}
                <button
                  type="button"
                  className="m3-button m3-button-outlined"
                  onClick={() => void updater.check(true)}
                  disabled={
                    updater.phase === "checking" ||
                    updater.phase === "downloading" ||
                    updater.phase === "installing" ||
                    updater.phase === "permission" ||
                    updater.phase === "ready"
                  }
                >
                  {updater.phase === "checking" ? (
                    <Loader2 size={15} className="spin" />
                  ) : (
                    <RefreshCw size={15} />
                  )}
                  Check for updates
                </button>
              </div>
            </div>

            <div className="setting-list update-preferences">
              <SwitchRow
                title="Auto updates"
                hint="Download and install new versions automatically when found. The update applies after you restart OpenDrop."
                checked={settings.auto_updates}
                onChange={(value) => onSave({ auto_updates: value })}
              />
              <SwitchRow
                title="Remind me about updates"
                hint="Show a popup when a new update is available."
                checked={settings.remind_updates}
                onChange={(value) => onSave({ remind_updates: value })}
              />
            </div>
          </section>
        );
    }
  }

  const current = CATEGORIES.find((entry) => entry.id === category) ?? null;

  return (
    <div className="studio-view">
      {current ? (
        // Keyed so each category mounts fresh and plays the slide-in.
        <div className="view-stack settings-pane is-forward" key={current.id}>
          <div className="settings-pane-head">
            <button
              type="button"
              className="m3-button m3-button-tonal settings-back"
              onClick={() => {
                feedback.tap();
                onCategoryChange(null);
              }}
            >
              <ChevronLeft size={18} aria-hidden />
              Back
            </button>
            <h1 className="page-title" tabIndex={-1} ref={titleRef}>
              {current.title}
            </h1>
          </div>
          <div className="settings-pane-body">
            {renderCategory(current.id, settings)}
          </div>
        </div>
      ) : (
        <div className="view-stack settings-pane is-back" key="overview">
          <h1 className="page-title" tabIndex={-1} ref={titleRef}>
            Settings
          </h1>
          <div className="settings-pane-body settings-overview">
            <button
              type="button"
              className={`background-status-card is-${backgroundStatus.level}`}
              onClick={() => {
                feedback.tap();
                onOpenBackgroundSetup?.();
              }}
              disabled={!onOpenBackgroundSetup}
            >
              <span className="background-status-card-icon" aria-hidden>
                <ShieldCheck size={18} />
              </span>
              <span className="setting-copy">
                <span className="setting-title">
                  Background sync
                  <span className={`background-status-tag is-${backgroundStatus.level}`}>
                    {backgroundStatus.label}
                  </span>
                </span>
                <span className="setting-hint">{backgroundStatus.summary}</span>
              </span>
              <ChevronRight size={18} className="settings-card-chevron" aria-hidden />
            </button>
            <div className="settings-grid">
              {CATEGORIES.map(({ id, title, icon: Icon }) => (
                <button
                  key={id}
                  type="button"
                  className="settings-card"
                  onClick={() => {
                    feedback.tap();
                    onCategoryChange(id);
                  }}
                >
                  <span className="settings-card-icon" aria-hidden>
                    <Icon size={20} />
                  </span>
                  <span className="settings-card-copy">
                    <span className="settings-card-title">{title}</span>
                    <span className="setting-hint">{summaries[id]}</span>
                  </span>
                  <ChevronRight size={18} className="settings-card-chevron" aria-hidden />
                </button>
              ))}
            </div>
          </div>
        </div>
      )}

      {confirmReset && (
        <Modal
          title="Reset defaults?"
          onClose={() => setConfirmReset(false)}
          footer={
            <>
              <button
                type="button"
                className="m3-button m3-button-tonal"
                onClick={() => setConfirmReset(false)}
              >
                Cancel
              </button>
              <button
                type="button"
                className="m3-button m3-button-filled"
                onClick={() => {
                  feedback.tap();
                  onSave({
                    theme: "paper",
                    shape_style: "pill",
                    surface_style: "tonal",
                    mono_font: true,
                  });
                  setConfirmReset(false);
                }}
              >
                Reset defaults
              </button>
            </>
          }
        >
          <p className="setting-hint">
            This switches back to the Paper theme and the default display
            options. Your paired devices, files and sharing settings stay as
            they are.
          </p>
        </Modal>
      )}
    </div>
  );
}

function updateTitle(updater: Updater): string {
  switch (updater.phase) {
    case "checking":
      return "Checking…";
    case "available":
      return `OpenDrop ${updater.info?.version ?? ""} available`;
    case "downloading":
      return `Downloading ${updater.info?.version ?? ""}`;
    case "installing":
      return "Installing";
    case "permission":
      return "Permission needed";
    case "ready":
      return "Restart to finish updating";
    case "error":
      return "Update failed";
    case "up-to-date":
      return "You're up to date";
    default:
      return "Current version";
  }
}
