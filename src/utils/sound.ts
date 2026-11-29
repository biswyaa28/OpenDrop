/**
 * Tiny synthesized UI sounds. No audio files, no network requests: every tone
 * is shaped with the Web Audio API on demand.
 */

let context: AudioContext | null = null;

function audioContext(): AudioContext | null {
  if (typeof window === "undefined") return null;
  const Ctor =
    window.AudioContext ??
    (window as unknown as { webkitAudioContext?: typeof AudioContext })
      .webkitAudioContext;
  if (!Ctor) return null;
  if (!context) context = new Ctor();
  if (context.state === "suspended") void context.resume();
  return context;
}

function tone(
  frequency: number,
  duration: number,
  type: OscillatorType,
  volume: number,
  delay = 0,
) {
  const ctx = audioContext();
  if (!ctx) return;
  const start = ctx.currentTime + delay;
  const oscillator = ctx.createOscillator();
  const gain = ctx.createGain();

  oscillator.type = type;
  oscillator.frequency.setValueAtTime(frequency, start);
  gain.gain.setValueAtTime(0.0001, start);
  gain.gain.exponentialRampToValueAtTime(volume, start + 0.008);
  gain.gain.exponentialRampToValueAtTime(0.0001, start + duration);

  oscillator.connect(gain);
  gain.connect(ctx.destination);
  oscillator.start(start);
  oscillator.stop(start + duration + 0.02);
}

/** Short, dry tap for navigation and selection. */
export function playClick() {
  tone(740, 0.055, "triangle", 0.035);
}

/** Soft two-note confirmation for completed actions. */
export function playChime() {
  tone(523.25, 0.14, "sine", 0.045);
  tone(783.99, 0.2, "sine", 0.04, 0.075);
}

/** Low double-thud for failures. */
export function playError() {
  tone(196, 0.11, "square", 0.022);
  tone(146.83, 0.16, "square", 0.018, 0.08);
}
