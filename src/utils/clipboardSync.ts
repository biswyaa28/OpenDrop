/**
 * Clipboard payload policy shared by the WebView-side watcher.
 *
 * The Rust engine performs the same checks on desktop and on inbound sync; the
 * Android shell cannot call Rust directly for a local change, so the WebView
 * computes the SHA-256 and keeps a short-lived copy of the last remote digest
 * before forwarding a capture. Together they stop a Mac ↔ Android echo loop.
 */

/** Payloads above 256 KB are skipped instead of bloating every control frame. */
export const MAX_LIVE_CLIPBOARD_BYTES = 256 * 1024;

/** How long a remote clip is remembered for echo suppression. */
const ECHO_WINDOW_MS = 15_000;

interface AppliedRemoteClip {
  hash: string;
  at: number;
}

let lastApplied: AppliedRemoteClip | null = null;

/** Empty/whitespace-only and oversized values are never synced. */
export function clipboardPayloadAllowed(text: string): boolean {
  if (!text.trim()) return false;
  try {
    return new TextEncoder().encode(text).length <= MAX_LIVE_CLIPBOARD_BYTES;
  } catch {
    // An environment without TextEncoder is already unusual; fall back to the
    // UTF-16 length, which can only reject a value that is close to the limit.
    return text.length <= MAX_LIVE_CLIPBOARD_BYTES;
  }
}

/** Lowercase hex SHA-256 of the UTF-8 payload. */
export async function sha256Hex(text: string): Promise<string> {
  const bytes = new TextEncoder().encode(text);
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(digest))
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}

/**
 * Remember the clip OpenDrop just applied to the OS clipboard. The watcher
 * ignores this exact digest for a few seconds so the value is not echoed back
 * to the device that sent it.
 */
export async function noteAppliedRemoteClipboard(text: string): Promise<void> {
  if (!text) return;
  try {
    lastApplied = { hash: await sha256Hex(text), at: Date.now() };
  } catch {
    // Hashing is a safety net, not a requirement: never block the write.
  }
}

/** Drop the guard early, e.g. when live sync is switched off. */
export function clearAppliedRemoteClipboard(): void {
  lastApplied = null;
}

/**
 * Whether a local clipboard capture should be pushed. Combines the size/blank
 * policy with the short-lived remote-echo guard.
 */
export async function shouldSyncLocalClipboard(text: string): Promise<boolean> {
  if (!clipboardPayloadAllowed(text)) return false;
  const applied = lastApplied;
  if (!applied) return true;
  if (Date.now() - applied.at > ECHO_WINDOW_MS) {
    lastApplied = null;
    return true;
  }
  try {
    return (await sha256Hex(text)) !== applied.hash;
  } catch {
    // If hashing fails, allow the push; the Rust/Kotlin dedupe is the last
    // line of defence and dropping a real change would be worse.
    return true;
  }
}
