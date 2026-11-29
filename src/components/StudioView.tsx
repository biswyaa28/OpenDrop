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
  isNotificationAccessEnabled,
  openNotificationAccessSettings,
} from "../utils/androidBridge";
import { normalizeSelection } from "../utils/files";
import M3Switch from "./ui/M3Switch";
import SegmentedControl from "./ui/SegmentedControl";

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
  description: string;
  icon: React.ReactNode;
  checked: boolean;
  badge?: string;
  onChange: (checked: boolean) => void;
}

function SwitchRow({
  title,
  description,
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
        <span className="setting-description">{description}</span>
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
  // Android hands the picker back content:// URIs, which are not usable as a
  // filesystem download directory. Received files go to Download/OpenDrop.
  const androidDownloads = hasAndroidBridge();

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
        <div className="m3-card loading-card">Loading customization studio…</div>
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
      <section className="m3-card studio-hero">
        <div>
          <span className="eyebrow">Customization Studio</span>
          <h1 className="view-title">Make it yours</h1>
          <p className="muted">
            Every control applies live and is written to{" "}
            <code>settings.json</code> through <code>update_settings</code>.
          </p>
        </div>
        <span className="studio-badge">
          <Palette size={14} />
          MONOCHROME ONLY
        </span>
      </section>

      <section className="m3-card theme-panel">
        <div className="section-heading">
          <div>
            <h2>Monochrome Themes</h2>
            <p className="section-caption">
              Zero chromatic hues. Pure canvas, ink and tonal contrast.
            </p>
          </div>
          <span className="count-pill">6</span>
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
                  <span
                    className="preview-pill"
                    style={{
                      background: theme.preview.accent,
                      color: theme.preview.accentInk,
                    }}
                  >
                    MD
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
          <div>
            <h2>Geometry & Surface</h2>
            <p className="section-caption">
              Shape radius, elevation treatment and typographic voice.
            </p>
          </div>
          <Shapes size={18} />
        </div>

        <div className="control-block">
          <div className="control-label">
            <span className="setting-icon" aria-hidden>
              <Shapes size={16} />
            </span>
            <div>
              <strong>Shape</strong>
              <span>Corner geometry for cards, chips and pills.</span>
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
              <strong>Surface Style</strong>
              <span>How containers separate from the canvas.</span>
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
              <span>Geometric grotesk or technical monospace.</span>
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
          <div>
            <h2>Device & Transfer Preferences</h2>
            <p className="section-caption">
              Local-only settings, persisted atomically on this device.
            </p>
          </div>
        </div>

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

        <div className="setting-list">
          <SwitchRow
            icon={<ShieldIcon />}
            title="Auto-Accept from Paired Devices"
            description="Skip the offer sheet when the sender is already trusted."
            checked={settings.auto_accept_trusted}
            onChange={(value) => onSave({ auto_accept_trusted: value })}
          />
          <SwitchRow
            icon={<Clipboard size={16} />}
            title="Cross-Device Clipboard Sync"
            description="Copy text on one paired device and it lands on the others over iroh."
            checked={settings.clipboard_sync}
            onChange={(value) => onSave({ clipboard_sync: value })}
          />
          <SwitchRow
            icon={<Bell size={16} />}
            title="Phone Notification Mirroring"
            description="Show Android notifications on this device. Requires Notification Access on the phone."
            checked={settings.notification_sync}
            onChange={(value) => onSave({ notification_sync: value })}
          />
          <SwitchRow
            icon={<Wifi size={16} />}
            title="Allow Free Relay Fallback"
            description="Fall back to public N0 relays when NAT traversal fails."
            checked={settings.allow_relay_fallback}
            badge={relayTouched ? "Applies after restart" : undefined}
            onChange={(value) => {
              setRelayTouched(true);
              onSave({ allow_relay_fallback: value });
            }}
          />
          <SwitchRow
            icon={<Zap size={16} />}
            title="Show QUIC Telemetry Pill"
            description="Display the live connection mode in the header."
            checked={settings.show_telemetry}
            onChange={(value) => onSave({ show_telemetry: value })}
          />
          <SwitchRow
            icon={<Volume2 size={16} />}
            title="Synthesized UI Sound Effects"
            description="Subtle Web Audio tones only — no audio files shipped."
            checked={settings.sound_effects}
            onChange={(value) => onSave({ sound_effects: value })}
          />
          <SwitchRow
            icon={<Vibrate size={16} />}
            title="Haptic Feedback"
            description="A short 12 ms vibration on supported devices."
            checked={settings.haptics}
            onChange={(value) => onSave({ haptics: value })}
          />
        </div>
      </section>

      {androidDownloads && (
        <section className="m3-card android-sync-card">
          <div className="section-heading">
            <div className="heading-with-icon">
              <Smartphone size={17} />
              <div>
                <h2>Android Sync</h2>
                <p className="section-caption">
                  Notification mirroring and the Quick Settings clipboard tile.
                </p>
              </div>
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
                <span className="setting-description">
                  {notificationAccess
                    ? "OpenDrop can read notifications from this phone."
                    : "Grant Notification Access so OpenDrop can mirror phone notifications."}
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
                {notificationAccess ? "Enabled" : "Grant Notification Access"}
              </button>
            </div>

            <div className="setting-row">
              <span className="setting-icon" aria-hidden>
                <Clipboard size={16} />
              </span>
              <div className="setting-copy">
                <span className="setting-title">Quick Settings Tile</span>
                <span className="setting-description">
                  Add “Sync Clipboard” from the Quick Settings edit screen to
                  push the current clip without opening OpenDrop.
                </span>
              </div>
            </div>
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
            <RefreshCw size={17} />
            <div>
              <h2>Updates</h2>
              <p className="section-caption">
                Signed releases from GitHub. Checked silently at launch.
              </p>
            </div>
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
            <span className="setting-description">
              {updateDescription(updater)}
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

      <section className="m3-card reset-note">
        <RotateCcw size={17} />
        <div>
          <strong>Everything is reversible</strong>
          <p>
            Settings live in <code>app_data_dir/settings.json</code>. Clear them
            to return to the E-Ink Paper defaults.
          </p>
        </div>
        <span className="reset-theme-label">{settings.theme}</span>
      </section>
    </div>
  );
}

function updateTitle(updater: Updater): string {
  switch (updater.phase) {
    case "checking":
      return "Checking for updates…";
    case "available":
      return `OpenDrop ${updater.info?.version ?? ""} is available`;
    case "downloading":
      return `Downloading OpenDrop ${updater.info?.version ?? ""}`;
    case "installing":
      return "Installing update";
    case "permission":
      return "Waiting for install permission";
    case "error":
      return "Update failed";
    case "up-to-date":
      return "You are up to date";
    default:
      return "Current version";
  }
}

function updateDescription(updater: Updater): string {
  switch (updater.phase) {
    case "checking":
      return "Looking for a signed release on GitHub.";
    case "available":
      return updater.platform === "android"
        ? "The signed APK downloads in-app, then Android's package installer takes over."
        : "The update downloads, installs and relaunches OpenDrop.";
    case "downloading":
      return updater.progress?.percent === null
        ? "Downloading the signed update…"
        : `${updater.progress?.percent ?? 0}% downloaded`;
    case "installing":
      return updater.platform === "android"
        ? "Finish the install in Android's package installer."
        : "OpenDrop will relaunch as soon as the update is in place.";
    case "permission":
      return "Allow OpenDrop to install unknown apps in Settings, then return here.";
    case "error":
      return "The update did not finish. Try again in a moment.";
    case "up-to-date":
      return `OpenDrop ${updater.currentVersion ?? ""} is the latest release.`;
    default:
      return `OpenDrop ${updater.currentVersion ?? ""} · automatic checks run at launch.`;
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
