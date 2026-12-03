import { RefreshCw, Zap } from "lucide-react";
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
    // The macOS overlay title bar floats above this bar, so the header chrome
    // and its non-interactive flex wrappers act as the window drag handle while
    // every pill and button opts out explicitly.
    <header className="app-header" data-tauri-drag-region>
      <div className="brand" data-tauri-drag-region>
        {/* Full lockup (icon + wordmark) on wide screens, icon only on
            narrow ones. Light/dark variants swap with the active theme:
            oled-noir and graphite-studio are the dark themes. */}
        <img
          className="brand-logo brand-logo-full brand-logo-light"
          src="./logo-full.svg"
          width={1248}
          height={520}
          draggable={false}
          alt="OpenDrop logo"
        />
        <img
          className="brand-logo brand-logo-full brand-logo-dark"
          src="./logo-full-white.svg"
          width={1248}
          height={520}
          draggable={false}
          alt=""
          aria-hidden="true"
        />
        <img
          className="brand-logo brand-logo-icon brand-logo-light"
          src="./logo-icon.svg"
          width={685}
          height={1024}
          draggable={false}
          alt="OpenDrop logo"
        />
        <img
          className="brand-logo brand-logo-icon brand-logo-dark"
          src="./logo-icon-white.svg"
          width={685}
          height={1024}
          draggable={false}
          alt=""
          aria-hidden="true"
        />
      </div>

      <div className="header-pills" data-tauri-drag-region>
        <span
          className="mobile-readiness-pill"
          aria-label="Peer status"
          data-tauri-drag-region="false"
        >
          <span className="mobile-readiness-dot" aria-hidden />
          <span>{nearbyCount > 0 ? `${nearbyCount} nearby` : "Ready"}</span>
        </span>

        <span
          className="device-pill"
          title={identity?.endpoint_id ?? "Connecting"}
          data-tauri-drag-region="false"
        >
          <span className="device-pill-dot" aria-hidden />
          <span className="device-pill-name">
            {identity?.device_name ?? "Connecting…"}
          </span>
          {identity && (
            <span className="device-pill-os">{osLabel(identity.os)}</span>
          )}
        </span>

        {settings?.show_telemetry && (
          <span
            className="telemetry-pill"
            aria-live="polite"
            data-tauri-drag-region="false"
          >
            <span className="telemetry-dot" aria-hidden />
            {telemetry}
          </span>
        )}

        {speedBps > 0 && (
          <span className="speed-pill" data-tauri-drag-region="false">
            <Zap size={12} />
            {formatRate(speedBps)}
          </span>
        )}

        <button
          type="button"
          className="m3-icon-button header-refresh"
          onClick={onRefresh}
          aria-label="Refresh devices"
          title="Refresh devices"
          data-tauri-drag-region="false"
        >
          <RefreshCw size={16} className={refreshing ? "spin" : undefined} />
        </button>
      </div>
    </header>
  );
}
