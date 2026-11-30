import {
  ClipboardList,
  MonitorSmartphone,
  QrCode,
  Send,
  SlidersHorizontal,
  type LucideIcon,
} from "lucide-react";
import type { CSSProperties } from "react";
import { TABS } from "../themes";
import type { TabId } from "../types";

const ICONS: Record<TabId, LucideIcon> = {
  send: Send,
  receive: QrCode,
  clipboard: ClipboardList,
  devices: MonitorSmartphone,
  studio: SlidersHorizontal,
};

interface DockNavigationProps {
  activeTab: TabId;
  onTabChange: (tab: TabId) => void;
  stagedCount: number;
  pairedCount: number;
}

function badgeFor(tab: TabId, stagedCount: number, pairedCount: number) {
  if (tab === "send" && stagedCount > 0) return stagedCount;
  if (tab === "devices" && pairedCount > 0) return pairedCount;
  return null;
}

/**
 * Primary navigation. A monochrome rail on wide windows and a floating
 * bottom dock on phones; both preserve the 44px touch target the views use.
 */
export function DockNavigation({
  activeTab,
  onTabChange,
  stagedCount,
  pairedCount,
}: DockNavigationProps) {
  const activeIndex = Math.max(
    0,
    TABS.findIndex((tab) => tab.id === activeTab),
  );

  return (
    <>
      <nav className="m3-rail" aria-label="Primary navigation">
        <div className="rail-tabs">
          {TABS.map((tab) => {
            const Icon = ICONS[tab.id];
            const badge = badgeFor(tab.id, stagedCount, pairedCount);
            return (
              <button
                key={tab.id}
                type="button"
                className={`rail-item ${activeTab === tab.id ? "is-active" : ""}`}
                onClick={() => onTabChange(tab.id)}
                aria-current={activeTab === tab.id ? "page" : undefined}
              >
                <span className="rail-indicator">
                  <Icon size={19} />
                  {badge !== null && <span className="nav-badge">{badge}</span>}
                </span>
                <span className="rail-label">{tab.label}</span>
              </button>
            );
          })}
        </div>
      </nav>

      <nav
        className="m3-bottom-nav"
        aria-label="Primary navigation"
        style={{ "--nav-index": activeIndex } as CSSProperties}
      >
        <span className="bottom-nav-glider" aria-hidden />
        {TABS.map((tab) => {
          const Icon = ICONS[tab.id];
          const badge = badgeFor(tab.id, stagedCount, pairedCount);
          return (
            <button
              key={tab.id}
              type="button"
              className={`bottom-nav-item ${activeTab === tab.id ? "is-active" : ""}`}
              onClick={() => onTabChange(tab.id)}
              aria-current={activeTab === tab.id ? "page" : undefined}
            >
              <span className="bottom-nav-indicator">
                <Icon size={18} />
                {badge !== null && <span className="nav-badge">{badge}</span>}
              </span>
              <span>{tab.label}</span>
            </button>
          );
        })}
      </nav>
    </>
  );
}

export default DockNavigation;
