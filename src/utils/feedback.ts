import { useMemo } from "react";
import type { AppSettings } from "../types";
import { playChime, playClick, playError } from "./sound";

export interface Feedback {
  tap: () => void;
  success: () => void;
  error: () => void;
}

function buzz(pattern: number | number[]) {
  if (typeof navigator === "undefined" || !("vibrate" in navigator)) return;
  try {
    navigator.vibrate(pattern);
  } catch {
    // Vibration is a progressive enhancement; never let it break an action.
  }
}

/** Audio + haptic feedback honoring the persisted Studio switches. */
export function useFeedback(settings: AppSettings | null): Feedback {
  const sound = settings?.sound_effects ?? false;
  const haptics = settings?.haptics ?? false;

  return useMemo<Feedback>(
    () => ({
      tap: () => {
        if (sound) playClick();
        if (haptics) buzz(12);
      },
      success: () => {
        if (sound) playChime();
        if (haptics) buzz([12, 40, 18]);
      },
      error: () => {
        if (sound) playError();
        if (haptics) buzz([24, 50, 24]);
      },
    }),
    [sound, haptics],
  );
}
