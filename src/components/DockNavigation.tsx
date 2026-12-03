import {
  ClipboardList,
  MonitorSmartphone,
  QrCode,
  Send,
  SlidersHorizontal,
  type LucideIcon,
} from "lucide-react";
import {
  useCallback,
  useRef,
  type CSSProperties,
  type MouseEvent,
  type ReactNode,
} from "react";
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
  os?: string;
}

const DEFAULT_ICON_SIZE = 44;
const MAGNIFIED_ICON_SIZE = 56;
const MAGNIFICATION_DISTANCE = 130;

function badgeFor(tab: TabId, stagedCount: number, pairedCount: number) {
  if (tab === "send" && stagedCount > 0) return stagedCount;
  if (tab === "devices" && pairedCount > 0) return pairedCount;
  return null;
}

function canMagnifyPointer(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return (
    window.matchMedia("(hover: hover) and (pointer: fine)").matches &&
    !window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

interface DockProps {
  orientation: "vertical" | "horizontal";
  className?: string;
  ariaLabel: string;
  children: ReactNode;
  itemRefs: React.MutableRefObject<Array<HTMLDivElement | null>>;
  enableMagnification?: boolean;
  style?: CSSProperties;
}

/**
 * MagicUI-inspired monochrome Dock container with smooth pointer-distance
 * magnification along its primary axis on fine-pointer desktop devices.
 */
function Dock({
  orientation,
  className,
  ariaLabel,
  children,
  itemRefs,
  enableMagnification = true,
  style,
}: DockProps) {
  const rafRef = useRef<number | null>(null);

  const resetMagnification = useCallback(() => {
    if (rafRef.current !== null) {
      cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
    for (const el of itemRefs.current) {
      if (!el) continue;
      el.style.removeProperty("--dock-size");
      el.style.removeProperty("--dock-icon-scale");
    }
  }, [itemRefs]);

  const handleMouseMove = useCallback(
    (event: MouseEvent<HTMLElement>) => {
      if (!enableMagnification || !canMagnifyPointer()) return;
      const pointer =
        orientation === "vertical" ? event.clientY : event.clientX;

      if (rafRef.current !== null) {
        cancelAnimationFrame(rafRef.current);
      }

      rafRef.current = requestAnimationFrame(() => {
        rafRef.current = null;
        for (const el of itemRefs.current) {
          if (!el) continue;
          const rect = el.getBoundingClientRect();
          const center =
            orientation === "vertical"
              ? rect.top + rect.height / 2
              : rect.left + rect.width / 2;
          const distance = Math.abs(pointer - center);
          const ratio = Math.max(0, 1 - distance / MAGNIFICATION_DISTANCE);
          const eased = 0.5 * (1 - Math.cos(Math.PI * ratio));
          const size =
            DEFAULT_ICON_SIZE +
            (MAGNIFIED_ICON_SIZE - DEFAULT_ICON_SIZE) * eased;
          const iconScale = 1 + 0.2 * eased;

          el.style.setProperty("--dock-size", `${size.toFixed(1)}px`);
          el.style.setProperty("--dock-icon-scale", iconScale.toFixed(3));
        }
      });
    },
    [enableMagnification, itemRefs, orientation],
  );

  return (
    <nav
      className={className}
      aria-label={ariaLabel}
      onMouseMove={handleMouseMove}
      onMouseLeave={resetMagnification}
      style={style}
    >
      {children}
    </nav>
  );
}

interface DockIconProps {
  children: ReactNode;
  className?: string;
  setRef?: (el: HTMLDivElement | null) => void;
}

function DockIcon({ children, className = "", setRef }: DockIconProps) {
  return (
    <div ref={setRef} className={`dock-icon-slot ${className}`.trim()}>
      {children}
    </div>
  );
}

/**
 * Primary navigation. A MagicUI-style monochrome vertical dock on desktop
 * viewports and a floating monochrome bottom dock on mobile/Android; both
 * preserve >= 44px touch targets and tab badges.
 */
export function DockNavigation({
  activeTab,
  onTabChange,
  stagedCount,
  pairedCount,
  os,
}: DockNavigationProps) {
  const desktopItemRefs = useRef<Array<HTMLDivElement | null>>([]);
  const mobileItemRefs = useRef<Array<HTMLDivElement | null>>([]);
  const isMac = os === "macos";

  const activeIndex = Math.max(
    0,
    TABS.findIndex((tab) => tab.id === activeTab),
  );

  return (
    <>
      {/* Desktop vertical left dock (>= 880px) */}
      <aside className="m3-rail dock-rail" aria-label="Primary navigation">
        <Dock
          orientation="vertical"
          className="magic-dock magic-dock-vertical"
          ariaLabel="Primary navigation"
          itemRefs={desktopItemRefs}
        >
          {TABS.map((tab, index) => {
            const Icon = ICONS[tab.id];
            const badge = badgeFor(tab.id, stagedCount, pairedCount);
            const isActive = activeTab === tab.id;
            const showSeparator = tab.id === "studio";
            const shortcut = isMac ? `⌘${index + 1}` : `Ctrl+${index + 1}`;

            return (
              <div key={tab.id} className="dock-item-group">
                {showSeparator && (
                  <span
                    className="dock-separator dock-separator-horizontal"
                    role="separator"
                    aria-orientation="horizontal"
                  />
                )}
                <DockIcon
                  setRef={(el) => {
                    desktopItemRefs.current[index] = el;
                  }}
                >
                  <button
                    type="button"
                    className={`dock-button ${isActive ? "is-active" : ""}`}
                    onClick={() => onTabChange(tab.id)}
                    aria-label={`${tab.label} (${shortcut})`}
                    aria-current={isActive ? "page" : undefined}
                  >
                    <span className="dock-icon-glyph">
                      <Icon size={19} />
                    </span>
                    {badge !== null && (
                      <span className="nav-badge">{badge}</span>
                    )}
                  </button>
                  <span className="dock-tooltip" role="tooltip">
                    <span>{tab.label}</span>
                    <kbd className="dock-kbd">{shortcut}</kbd>
                  </span>
                </DockIcon>
              </div>
            );
          })}
        </Dock>
      </aside>

      {/* Mobile / Android floating bottom dock (< 880px) */}
      <Dock
        orientation="horizontal"
        className="m3-bottom-nav magic-dock-bottom"
        ariaLabel="Primary navigation"
        itemRefs={mobileItemRefs}
        enableMagnification={false}
        style={{ "--nav-index": activeIndex } as CSSProperties}
      >
        <span className="bottom-nav-glider" aria-hidden />
        {TABS.map((tab, index) => {
          const Icon = ICONS[tab.id];
          const badge = badgeFor(tab.id, stagedCount, pairedCount);
          const isActive = activeTab === tab.id;

          return (
            <DockIcon
              key={tab.id}
              className="dock-icon-slot-mobile"
              setRef={(el) => {
                mobileItemRefs.current[index] = el;
              }}
            >
              <button
                type="button"
                className={`bottom-nav-item ${isActive ? "is-active" : ""}`}
                onClick={() => onTabChange(tab.id)}
                aria-label={tab.label}
                aria-current={isActive ? "page" : undefined}
              >
                <span className="bottom-nav-indicator">
                  <Icon size={18} />
                  {badge !== null && <span className="nav-badge">{badge}</span>}
                </span>
                <span className="bottom-nav-label">{tab.label}</span>
              </button>
            </DockIcon>
          );
        })}
      </Dock>
    </>
  );
}

export default DockNavigation;
