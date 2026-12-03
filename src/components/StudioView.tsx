import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Bell,
  Check,
  Clipboard,
  Download,
  FolderOpen,
  Loader2,
  Palette,
  RefreshCw,
  RotateCcw,
  Save,
  Shapes,
  Smartphone,
  Type,
  Volume2,
  Vibrate,
  Wifi,
  Zap,
} from "lucide-react";
import type { AppSettings } from "../types";
import {
  FONT_OPTIONS,
  SHAPE_OPTIONS,
  SURFACE_OPTIONS,
  THEMES,
} from "../themes";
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
  onChange: (checked: boolean) => void;
}

function SwitchRow({
  title,
  icon,
  checked,
  badge,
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
      </div>
      <M3Switch checked={checked} onChange={onChange} label={title} />
    </div>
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
  const [relayTouched, setRelayTouched] = useState(false);
  const [notificationAccess, setNotificationAccess] = useState(false);
  const [galleryAutoSave, setGalleryAutoSave] = useState(isGalleryAutoSaveEnabled);
  // Opt-in live capture. Persisted in localStorage by the shared store and
  // mirrored into Rust/Android by App.tsx.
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
            const active = settings.theme === theme.id;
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
                  <span>{theme.tagline}</span>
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

      <section className="m3-card controls-panel">
        <div className="section-heading">
          <div className="heading-with-icon">
            <Shapes size={18} aria-hidden />
            <h2>Appearance</h2>
          </div>
        </div>

        <div className="control-block">
          <div className="control-label">
            <span className="setting-icon" aria-hidden>
              <Shapes size={16} />
            </span>
            <div>
              <strong>Shape</strong>
            </div>
          </div>
          <SegmentedControl
            options={SHAPE_OPTIONS}
            value={settings.shape_style}
            onChange={(value) => onSave({ shape_style: value })}
            ariaLabel="Shape geometry"
          />
        </div>

        <div className="control-block">
          <div className="control-label">
            <span className="setting-icon" aria-hidden>
              <Download size={16} />
            </span>
            <div>
              <strong>Surface</strong>
            </div>
          </div>
          <SegmentedControl
            options={SURFACE_OPTIONS}
            value={settings.surface_style}
            onChange={(value) => onSave({ surface_style: value })}
            ariaLabel="Surface rendering"
          />
        </div>

        <div className="control-block">
          <div className="control-label">
            <span className="setting-icon" aria-hidden>
              <Type size={16} />
            </span>
            <div>
              <strong>Typography</strong>
            </div>
          </div>
          <SegmentedControl
            options={FONT_OPTIONS}
            value={settings.mono_font ? "mono" : "sans"}
            onChange={(value) => onSave({ mono_font: value === "mono" })}
            ariaLabel="Typography"
          />
        </div>
      </section>

      <section className="m3-card preferences-panel">
        <div className="section-heading">
          <div className="heading-with-icon">
            <Smartphone size={18} aria-hidden />
            <h2>Preferences</h2>
          </div>
        </div>

        <div className="field-row">
          <label className="m3-field">
            <span className="m3-field-label">Device Name</span>
            <input
              className="m3-input"
              value={deviceName}
              maxLength={64}
              enterKeyHint="done"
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

        <div className="setting-list">
          <SwitchRow
            icon={<ShieldIcon />}
            title="Auto-Accept"
            checked={settings.auto_accept_trusted}
            onChange={(value) => onSave({ auto_accept_trusted: value })}
          />
          {!androidDownloads && (
            <SwitchRow
              icon={<Smartphone size={16} />}
              title="Quick Share"
              checked={settings.quick_share_enabled}
              onChange={(value) => onSave({ quick_share_enabled: value })}
            />
          )}
          <SwitchRow
            icon={<Clipboard size={16} />}
            title="Clipboard Sync"
            checked={settings.clipboard_sync}
            onChange={(value) => onSave({ clipboard_sync: value })}
          />
          <SwitchRow
            icon={<Clipboard size={16} />}
            title="Live Clipboard Sync"
            checked={liveClipboard.enabled}
            badge={liveClipboard.enabled ? "Live" : undefined}
            onChange={liveClipboard.setEnabled}
          />
          {liveClipboard.enabled && (
            <div className="control-block live-clipboard-scope">
              <div className="control-label">
                <span className="setting-icon" aria-hidden>
                  <Clipboard size={16} />
                </span>
                <div>
                  <strong>Live Sync Scope</strong>
                  <span className="setting-hint">
                    Automatic clipboard capture only while this app is active.
                  </span>
                </div>
              </div>
              <SegmentedControl
                options={LIVE_SCOPE_OPTIONS}
                value={liveClipboard.scope}
                onChange={(value) =>
                  liveClipboard.setScope(value as ClipboardSyncScope)
                }
                ariaLabel="Live clipboard sync scope"
              />
            </div>
          )}
          <SwitchRow
            icon={<Bell size={16} />}
            title="Notification Mirroring"
            checked={settings.notification_sync}
            onChange={(value) => onSave({ notification_sync: value })}
          />
          <SwitchRow
            icon={<Wifi size={16} />}
            title="Relay Fallback"
            checked={settings.allow_relay_fallback}
            badge={relayTouched ? "Restart" : undefined}
            onChange={(value) => {
              setRelayTouched(true);
              onSave({ allow_relay_fallback: value });
            }}
          />
          <SwitchRow
            icon={<Zap size={16} />}
            title="Telemetry Pill"
            checked={settings.show_telemetry}
            onChange={(value) => onSave({ show_telemetry: value })}
          />
          <SwitchRow
            icon={<Volume2 size={16} />}
            title="UI Sounds"
            checked={settings.sound_effects}
            onChange={(value) => onSave({ sound_effects: value })}
          />
          <SwitchRow
            icon={<Vibrate size={16} />}
            title="Haptic Feedback"
            checked={settings.haptics}
            onChange={(value) => onSave({ haptics: value })}
          />
        </div>
      </section>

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
              theme: "eink-paper",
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
