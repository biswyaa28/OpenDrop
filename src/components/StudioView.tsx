import { useEffect, useId, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Bell,
  Check,
  ChevronDown,
  Clipboard,
  Download,
  FolderOpen,
  Loader2,
  Palette,
  RefreshCw,
  RotateCcw,
  Save,
  SlidersHorizontal,
  Smartphone,
  Volume2,
  Vibrate,
  Zap,
} from "lucide-react";
import type { AppSettings } from "../types";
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
import type { ClipboardSyncScope } from "../types";
import M3Switch from "./ui/M3Switch";
import NewtonsCradle from "./ui/NewtonsCradle";
import SegmentedControl from "./ui/SegmentedControl";

const LIVE_SCOPE_OPTIONS: { id: string; label: string }[] = [
  { id: "paired", label: "Paired only" },
  { id: "all", label: "All discovered" },
];

interface StudioViewProps {
  settings: AppSettings | null;
  feedback: Feedback;
  /** Shared with the launch check and the banner in App. */
  updater: Updater;
  onSave: (patch: Partial<AppSettings>) => void;
  onError: (message: string) => void;
}

interface SwitchRowProps {
  title: string;
  icon: React.ReactNode;
  checked: boolean;
  badge?: string;
  /** Optional second line: what the switch actually does. */
  hint?: string;
  onChange: (checked: boolean) => void;
}

function SwitchRow({
  title,
  icon,
  checked,
  badge,
  hint,
  onChange,
}: SwitchRowProps) {
  return (
    <div className="setting-row">
      <span className="setting-icon" aria-hidden>
        {icon}
      </span>
      <div className="setting-copy">
        <span className="setting-title">
          {title}
          {badge && <span className="soft-badge">{badge}</span>}
        </span>
        {hint && <span className="setting-hint">{hint}</span>}
      </div>
      <M3Switch checked={checked} onChange={onChange} label={title} />
    </div>
  );
}

interface SettingsSectionProps {
  icon: React.ReactNode;
  title: string;
  /** One-line state shown in the collapsed header. */
  summary: string;
  defaultOpen?: boolean;
  children: React.ReactNode;
}

/**
 * One collapsible Preferences section.
 *
 * The flat list had eleven rows and no grouping, which made the page hard to
 * scan. Each section now collapses to a single line that still reports its own
 * state in `summary`, so nothing is hidden behind a click except the controls.
 */
function SettingsSection({
  icon,
  title,
  summary,
  defaultOpen = false,
  children,
}: SettingsSectionProps) {
  const [open, setOpen] = useState(defaultOpen);
  const bodyId = useId();

  return (
    <section className={`m3-card settings-section ${open ? "is-open" : ""}`}>
      <button
        type="button"
        className="settings-section-toggle"
        aria-expanded={open}
        aria-controls={bodyId}
        onClick={() => setOpen((value) => !value)}
      >
        <span className="setting-icon" aria-hidden>
          {icon}
        </span>
        <span className="settings-section-copy">
          <span className="settings-section-title">{title}</span>
          <span className="setting-hint">{summary}</span>
        </span>
        <ChevronDown size={16} className="settings-section-chevron" aria-hidden />
      </button>
      {open && (
        <div className="settings-section-body" id={bodyId}>
          {children}
        </div>
      )}
    </section>
  );
}

export default function StudioView({
  settings,
  feedback,
  updater,
  onSave,
  onError,
}: StudioViewProps) {
  const [deviceName, setDeviceName] = useState(settings?.device_name ?? "");
  const [notificationAccess, setNotificationAccess] = useState(false);
  const [galleryAutoSave, setGalleryAutoSave] = useState(isGalleryAutoSaveEnabled);
  // Live capture mirrors `settings.clipboard_sync` through the shared store;
  // App.tsx reconciles it, so this is a read-only view of the same switch.
  const liveClipboard = useLiveClipboardSync();
  // Android hands the picker back content:// URIs, which are not usable as a
  // filesystem download directory. Received files go to Download/OpenDrop.
  const androidDownloads = hasAndroidBridge();
  const android = currentPlatform() === "android";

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
          <NewtonsCradle size={40} label="Loading studio" />
          Loading customization studio…
        </div>
      </div>
    );
  }

  const dirtyName =
    deviceName.trim().length > 0 && deviceName.trim() !== settings.device_name;

  // Collapsed-section summaries: each header still reports its own state so a
  // closed dropdown never hides whether a feature is on.
  const clipboardSummary = settings.clipboard_sync
    ? `On · ${liveClipboard.scope === "all" ? "all discovered peers" : "paired devices"}`
    : "Off";
  const sharingSummary = [
    ...(androidDownloads
      ? []
      : [settings.quick_share_enabled ? "Quick Share on" : "Quick Share off"]),
    settings.auto_accept_trusted ? "Auto-accept on" : "Auto-accept off",
  ].join(" · ");
  const soundSummary = `Sounds ${settings.sound_effects ? "on" : "off"} · Haptics ${
    settings.haptics ? "on" : "off"
  }`;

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

  return (
    <div className="view-stack studio-view">
      <section className="m3-card theme-panel">
        <div className="section-heading">
          <div className="heading-with-icon">
            <Palette size={18} aria-hidden />
            <h2>Themes</h2>
          </div>
          <span className="count-pill">{THEMES.length}</span>
        </div>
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
                  style={{
                    background: theme.preview.canvas,
                    borderColor: theme.preview.border,
                  }}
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


      <div className="settings-group">
        <div className="settings-group-heading">
          <SlidersHorizontal size={16} aria-hidden />
          <h2>Preferences</h2>
        </div>

        <SettingsSection
          icon={<Smartphone size={16} />}
          title="General"
          summary={deviceName.trim() || "Unnamed device"}
          defaultOpen
        >
          <div className="field-row">
            <label className="m3-field">
              <span className="m3-field-label">Device Name</span>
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

          <div className="download-row">
            <FolderOpen size={18} />
            <div className="download-copy">
              <span className="m3-field-label">Download Folder</span>
              <code title={settings.download_dir ?? undefined}>
                {androidDownloads
                  ? "Download/OpenDrop (managed by Android)"
                  : (settings.download_dir ?? "System Downloads")}
              </code>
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

        </SettingsSection>

        <SettingsSection
          icon={<Clipboard size={16} />}
          title="Clipboard"
          summary={clipboardSummary}
        >
          <div className="setting-list">
            <SwitchRow
              icon={<Clipboard size={16} />}
              title="Clipboard Sync"
              checked={settings.clipboard_sync}
              hint="Copy on one device, paste on another automatically."
              onChange={(value) => onSave({ clipboard_sync: value })}
            />
          </div>
          {settings.clipboard_sync && (
            <div className="control-block live-clipboard-scope">
              <div className="control-label">
                <span className="setting-icon" aria-hidden>
                  <Clipboard size={16} />
                </span>
                <div>
                  <strong>Sync Scope</strong>
                  <span className="setting-hint">
                    Who receives an automatic clipboard capture.
                  </span>
                </div>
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
        </SettingsSection>

        <SettingsSection
          icon={<ShieldIcon />}
          title="Sharing"
          summary={sharingSummary}
        >
          <div className="setting-list">
            <SwitchRow
              icon={<ShieldIcon />}
              title="Auto-Accept Trusted Devices"
              checked={settings.auto_accept_trusted}
              hint="Skip the accept prompt for a device already paired here."
              onChange={(value) => onSave({ auto_accept_trusted: value })}
            />
            {!androidDownloads && (
              <SwitchRow
                icon={<Smartphone size={16} />}
                title="Quick Share"
                checked={settings.quick_share_enabled}
                hint="Show up in Android's nearby share sheet."
                onChange={(value) => onSave({ quick_share_enabled: value })}
              />
            )}
          </div>
        </SettingsSection>

        <SettingsSection
          icon={<Bell size={16} />}
          title="Notifications"
          summary={settings.notification_sync ? "Mirroring on" : "Mirroring off"}
        >
          <div className="setting-list">
            <SwitchRow
              icon={<Bell size={16} />}
              title="Notification Mirroring"
              hint="Show phone notifications on paired desktops."
              checked={settings.notification_sync}
              onChange={(value) => onSave({ notification_sync: value })}
            />
          </div>
        </SettingsSection>

        <SettingsSection
          icon={<Volume2 size={16} />}
          title="Sound & Haptics"
          summary={soundSummary}
        >
          <div className="setting-list">
            <SwitchRow
              icon={<Volume2 size={16} />}
              title="UI Sounds"
              checked={settings.sound_effects}
              hint="Short tone when a transfer starts or finishes."
              onChange={(value) => onSave({ sound_effects: value })}
            />
            <SwitchRow
              icon={<Vibrate size={16} />}
              title="Haptic Feedback"
              checked={settings.haptics}
              hint="Vibrate on taps and transfer events."
              onChange={(value) => onSave({ haptics: value })}
            />
          </div>
        </SettingsSection>

        <SettingsSection
          icon={<Zap size={16} />}
          title="Interface"
          summary={settings.show_telemetry ? "Status pill visible" : "Status pill hidden"}
        >
          <div className="setting-list">
            <SwitchRow
              icon={<Zap size={16} />}
              title="Telemetry Pill"
              checked={settings.show_telemetry}
              hint="Show the live connection-state chip in the header."
              onChange={(value) => onSave({ show_telemetry: value })}
            />
          </div>
        </SettingsSection>
      </div>

      {androidDownloads && (
        <section className="m3-card android-sync-card">
          <div className="section-heading">
            <div className="heading-with-icon">
              <Smartphone size={18} aria-hidden />
              <h2>Android Sync</h2>
            </div>
            <span
              className={`soft-badge ${notificationAccess ? "is-on" : ""}`}
            >
              {notificationAccess ? "Access granted" : "Access needed"}
            </span>
          </div>

          <div className="setting-list">
            <div className="setting-row">
              <span className="setting-icon" aria-hidden>
                <Bell size={16} />
              </span>
              <div className="setting-copy">
                <span className="setting-title">Notification Access</span>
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

            <div className="setting-row">
              <span className="setting-icon" aria-hidden>
                <Clipboard size={16} />
              </span>
              <div className="setting-copy">
                <span className="setting-title">Quick Settings Tile</span>
              </div>
            </div>

            {android && (
              <SwitchRow
                icon={<Download size={16} />}
                title="Auto-save media to Gallery"
                checked={galleryAutoSave}
                onChange={(value) => {
                  feedback.tap();
                  setGalleryAutoSave(value);
                  setGalleryAutoSaveEnabled(value);
                }}
              />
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
      )}

      <section className="m3-card update-panel">
        <div className="section-heading">
          <div className="heading-with-icon">
            <RefreshCw size={18} aria-hidden />
            <h2>Updates</h2>
          </div>
          <span className="count-pill update-version">
            {updater.currentVersion ? `v${updater.currentVersion}` : "v—"}
          </span>
        </div>

        <div className="update-status-row">
          <div className="setting-copy">
            <span className="setting-title">
              {updateTitle(updater)}
              {updater.platform !== "other" && (
                <span className="soft-badge">
                  {updater.platform === "android" ? "Android" : "macOS"}
                </span>
              )}
            </span>
            {updater.phase === "available" && updater.info?.notes && (
              <p className="update-notes" title={updater.info.notes}>
                {updater.info.notes}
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
                  ? "Install Update"
                  : "Install & Relaunch"}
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
                updater.phase === "permission"
              }
            >
              {updater.phase === "checking" ? (
                <Loader2 size={15} className="spin" />
              ) : (
                <RefreshCw size={15} />
              )}
              Check for Updates
            </button>
          </div>
        </div>
      </section>

      <section className="m3-card reset-panel">
        <button
          type="button"
          className="m3-button m3-button-outlined"
          onClick={() => {
            feedback.tap();
            onSave({
              theme: "paper",
              shape_style: "pill",
              surface_style: "tonal",
              mono_font: true,
            });
          }}
        >
          <RotateCcw size={15} />
          Reset Defaults
        </button>
      </section>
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
    case "error":
      return "Update failed";
    case "up-to-date":
      return "Up to date";
    default:
      return "Current version";
  }
}

function ShieldIcon() {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
    >
      <path d="M20 13c0 5-3.5 7.5-8 9-4.5-1.5-8-4-8-9V5l8-3 8 3z" />
      <path d="m9 12 2 2 4-4" />
    </svg>
  );
}