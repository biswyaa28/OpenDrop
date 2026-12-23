import {
  ClipboardList,
  History,
  MonitorSmartphone,
  Send,
  SlidersHorizontal,
  Stethoscope,
  type LucideIcon,
} from "lucide-react";
import {
  useCallback,
  useRef,
  type MouseEvent,
  type ReactNode,
} from "react";
import { TABS } from "../themes";
import type { TabId } from "../types";

const ICONS: Record<TabId, LucideIcon> = {
  transfer: Send,
  activity: History,
  clipboard: ClipboardList,
  devices: MonitorSmartphone,
  check: Stethoscope,
  settings: SlidersHorizontal,
};

interface DockNavigationProps {
  activeTab: TabId;
  onTabChange: (tab: TabId) => void;
  stagedCount: number;
  pairedCount: number;
}

const DEFAULT_ICON_SIZE = 44;
const MAGNIFIED_ICON_SIZE = 56;
const MAGNIFICATION_DISTANCE = 130;

function badgeFor(tab: TabId, stagedCount: number, pairedCount: number) {
  if (tab === "transfer" && stagedCount > 0) return stagedCount;
  if (tab === "devices" && pairedCount > 0) return pairedCount;
  return null;
}

interface DockProps {
  orientation: "vertical" | "horizontal";
  className?: string;
  ariaLabel: string;
  children: ReactNode;
  itemRefs: React.MutableRefObject<Array<HTMLDivElement | null>>;
  enableMagnification?: boolean;
}

/**
 * MagicUI-inspired monochrome Dock container with smooth pointer-distance
 * magnification along its primary axis.
 */
function Dock({
  orientation,
  className,
  ariaLabel,
  children,
  itemRefs,
  enableMagnification = true,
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
      if (!enableMagnification) return;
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

/** Keyboard hint for the desktop tooltips: Cmd/Ctrl + position. */
function shortcutFor(index: number): string {
  const mac = typeof navigator !== "undefined" && /Mac/i.test(navigator.platform);
  return `${mac ? "⌘" : "Ctrl+"}${index + 1}`;
}

/** A fixed 48dp square: the touch-target minimum, same as the desktop rail. */
const ITEM_SIZE = 48;
const ITEM_GAP = 2;

/**
 * Floating bottom pill for phones. Icons only, exactly like the Mac rail: the
 * active tab never expands, so the other icons stay where they are while you
 * navigate. One highlight slides between fixed-size items.
 */
function BottomPill({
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
    <nav className="m3-bottom-nav is-ready" aria-label="Primary navigation">
      <span
        className="bottom-nav-glider"
        aria-hidden
        style={{
          width: ITEM_SIZE,
          transform: `translateX(${activeIndex * (ITEM_SIZE + ITEM_GAP)}px)`,
        }}
      />
      {TABS.map((tab) => {
        const Icon = ICONS[tab.id];
        const badge = badgeFor(tab.id, stagedCount, pairedCount);
        const isActive = activeTab === tab.id;

        return (
          <button
            key={tab.id}
            type="button"
            className={`bottom-nav-item ${isActive ? "is-active" : ""}`}
            onClick={() => onTabChange(tab.id)}
            aria-label={tab.label}
            title={tab.label}
            aria-current={isActive ? "page" : undefined}
          >
            <span className="bottom-nav-indicator">
              <Icon size={22} aria-hidden />
              {badge !== null && <span className="nav-badge">{badge}</span>}
            </span>
          </button>
        );
      })}
    </nav>
  );
}

/**
 * Primary navigation. A fixed vertical dock with tooltips on desktop
 * viewports, and a floating icon pill on phones.
 */
export function DockNavigation(props: DockNavigationProps) {
  const { activeTab, onTabChange, stagedCount, pairedCount } = props;
  const desktopItemRefs = useRef<Array<HTMLDivElement | null>>([]);

  return (
    <>
      {/* Desktop vertical left dock (>= 880px). Stays put while the page scrolls. */}
      <aside className="m3-rail dock-rail">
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
            const showSeparator = tab.id === "settings";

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
                    aria-label={tab.label}
                    aria-describedby={`dock-tip-${tab.id}`}
                    aria-current={isActive ? "page" : undefined}
                  >
                    <span className="dock-icon-glyph">
                      <Icon size={20} aria-hidden />
                    </span>
                    {badge !== null && (
                      <span className="nav-badge">{badge}</span>
                    )}
                  </button>
                  <span
                    className="dock-tooltip"
                    role="tooltip"
                    id={`dock-tip-${tab.id}`}
                  >
                    {tab.label}
                    <span className="dock-tooltip-key">{shortcutFor(index)}</span>
                  </span>
                </DockIcon>
              </div>
            );
          })}
        </Dock>
      </aside>

      {/* Phone floating pill (< 880px) */}
      <BottomPill {...props} />
    </>
  );
}

export default DockNavigation;
