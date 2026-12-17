import { useEffect, useRef } from "react";
import { resolveSwipeDirection } from "../navigation";

interface SwipeNavigationOptions {
  /** Swiping left moves to the next section in the tab order. */
  onSwipeLeft: () => void;
  /** Swiping right moves to the previous section. */
  onSwipeRight: () => void;
  /** Turn gestures off while a sheet owns the screen. */
  enabled?: boolean;
}

/**
 * Horizontal swipe navigation for the scrollable content area.
 *
 * Vertical scrolling stays native: only a decisive horizontal gesture (see
 * `resolveSwipeDirection`) changes the active tab. Touch listeners are
 * passive, so they never block the browser's own scrolling.
 */
export function useSwipeNavigation<T extends HTMLElement>({
  onSwipeLeft,
  onSwipeRight,
  enabled = true,
}: SwipeNavigationOptions) {
  const ref = useRef<T>(null);
  const start = useRef<{ x: number; y: number } | null>(null);

  useEffect(() => {
    const element = ref.current;
    if (!element || !enabled) return;

    const handleStart = (event: TouchEvent) => {
      if (event.touches.length !== 1) {
        start.current = null;
        return;
      }
      const touch = event.touches[0];
      start.current = { x: touch.clientX, y: touch.clientY };
    };

    const handleEnd = (event: TouchEvent) => {
      const origin = start.current;
      start.current = null;
      const touch = event.changedTouches[0];
      if (!origin || !touch) return;

      const direction = resolveSwipeDirection(
        touch.clientX - origin.x,
        touch.clientY - origin.y,
      );
      if (direction === 1) onSwipeLeft();
      else if (direction === -1) onSwipeRight();
    };

    const handleCancel = () => {
      start.current = null;
    };

    element.addEventListener("touchstart", handleStart, { passive: true });
    element.addEventListener("touchend", handleEnd, { passive: true });
    element.addEventListener("touchcancel", handleCancel, { passive: true });
    return () => {
      element.removeEventListener("touchstart", handleStart);
      element.removeEventListener("touchend", handleEnd);
      element.removeEventListener("touchcancel", handleCancel);
    };
  }, [enabled, onSwipeLeft, onSwipeRight]);

  return ref;
}
