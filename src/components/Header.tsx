import { Activity, CircleCheck, Laptop, RefreshCw, Smartphone, Wifi, Zap } from "lucide-react";
import type { AppSettings, Identity } from "../types";
import { formatRate, osLabel } from "../utils/format";

interface HeaderProps {
  identity: Identity | null;
  settings: AppSettings | null;
  telemetry: string;
  speedBps: number;
  refreshing: boolean;
  onRefresh: () => void;
  nearbyCount?: number;
}

export default function Header({
  identity,
  settings,
  telemetry,
  speedBps,
  refreshing,
  onRefresh,
  nearbyCount = 0,
}: HeaderProps) {
  return (
    // The macOS overlay title bar floats above this bar, so the whole header
    // is the window's drag handle. "deep" lets empty space and inert pills
    // drag the window while clickable children (the refresh button) keep
    // their own clicks; double-click toggles maximize via Tauri's handler.
    <header className="app-header" data-tauri-drag-region="deep">
      <div className="brand">
        {/* Full lockup (icon + wordmark) on wide screens, icon only on
            narrow ones. Light/dark variants swap with the active theme:
            graphite and oled are the dark themes. */}
        <img
          className="brand-logo brand-logo-full brand-logo-light"
          src="./logo-full.svg"
          width={1248}
          height={520}
          alt="OpenDrop logo"
          draggable={false}
        />
        <img
          className="brand-logo brand-logo-full brand-logo-dark"
          src="./logo-full-white.svg"
          width={1248}
          height={520}
          alt=""
          aria-hidden="true"
          draggable={false}
        />
        <img
          className="brand-logo brand-logo-icon brand-logo-light"
          src="./logo-icon.svg"
          width={685}
          height={1024}
          alt="OpenDrop logo"
          draggable={false}
        />
        <img
          className="brand-logo brand-logo-icon brand-logo-dark"
          src="./logo-icon-white.svg"
          width={685}
          height={1024}
          alt=""
          aria-hidden="true"
          draggable={false}
        />
      </div>

      <div className="header-pills">
        <span className="mobile-readiness-pill" aria-label="Peer status">
          {nearbyCount > 0 ? (
            <Wifi size={14} aria-hidden />
          ) : (
            <CircleCheck size={14} aria-hidden />
          )}
          <span>{nearbyCount > 0 ? `${nearbyCount} nearby` : "Ready"}</span>
        </span>

        <span className="device-pill" title={identity?.endpoint_id ?? "Connecting"}>
          {identity?.os === "android" ? (
            <Smartphone size={14} className="device-pill-icon" aria-hidden />
          ) : (
            <Laptop size={14} className="device-pill-icon" aria-hidden />
          )}
          <span className="device-pill-name">
            {identity?.device_name ?? "Connecting…"}
          </span>
          {identity && (
            <span className="device-pill-os">{osLabel(identity.os)}</span>
          )}
        </span>

        {settings?.show_telemetry && (
          <span className="telemetry-pill" aria-live="polite">
            <Activity size={14} aria-hidden />
            {telemetry}
          </span>
        )}

        {speedBps > 0 && (
          <span className="speed-pill">
            <Zap size={14} aria-hidden />
            {formatRate(speedBps)}
          </span>
        )}

        <button
          type="button"
          className="m3-icon-button header-refresh"
          onClick={onRefresh}
          aria-label="Refresh devices and clipboard"
          title="Refresh devices and clipboard (⌘R)"
        >
          <RefreshCw size={16} className={refreshing ? "spin" : undefined} />
        </button>
      </div>
    </header>
  );
}
