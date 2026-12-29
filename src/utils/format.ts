const UNITS = ["B", "KB", "MB", "GB", "TB"] as const;

/** Human size using binary units, e.g. `4.2 MB`. */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value >= 10 || unit === 0 ? 0 : 1)} ${UNITS[unit]}`;
}

export function formatRate(bytesPerSecond: number): string {
  if (!Number.isFinite(bytesPerSecond) || bytesPerSecond <= 0) return "0 B/s";
  return `${formatBytes(bytesPerSecond)}/s`;
}

/** Live transfer speed in MB/s, e.g. `4.2 MB/s` or `0.50 MB/s`. */
export function formatMbps(bytesPerSecond: number): string {
  if (!Number.isFinite(bytesPerSecond) || bytesPerSecond <= 0) return "0 MB/s";
  const mbps = bytesPerSecond / (1024 * 1024);
  if (mbps >= 10) return `${mbps.toFixed(0)} MB/s`;
  if (mbps >= 1) return `${mbps.toFixed(1)} MB/s`;
  return `${mbps.toFixed(2)} MB/s`;
}

export function formatPercent(done: number, total: number): number {
  if (total <= 0) return 0;
  return Math.min(100, Math.max(0, Math.round((done / total) * 100)));
}

export function shortEndpoint(endpointId: string): string {
  if (endpointId.length <= 20) return endpointId;
  return `${endpointId.slice(0, 10)}…${endpointId.slice(-6)}`;
}

export function basename(path: string): string {
  const normalized = path.replace(/[\\/]+$/, "");
  const parts = normalized.split(/[\\/]/);
  return parts[parts.length - 1] || normalized;
}

export function relativeTime(timestamp: number): string {
  if (!timestamp) return "just now";
  const delta = Date.now() - timestamp;
  if (delta < 45_000) return "just now";
  if (delta < 3_600_000) return `${Math.round(delta / 60_000)}m ago`;
  if (delta < 86_400_000) return `${Math.round(delta / 3_600_000)}h ago`;
  if (delta < 604_800_000) return `${Math.round(delta / 86_400_000)}d ago`;
  return new Date(timestamp).toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
  });
}

export function itemSummary(count: number, isFolder = false): string {
  if (count === 1) return isFolder ? "1 folder" : "1 file";
  return `${count} ${isFolder ? "folders" : "files"}`;
}

/**
 * Turn a raw Rust/`iroh` error chain into one readable sentence.
 *
 * The backend formats errors with `anyhow`, so a toast can otherwise show
 * several stacked contexts (`connecting to peer: connection closed: ...`). The
 * known failure modes get a plain-language line; anything else falls back to
 * the most specific (last) segment of the chain, capitalized.
 */
export function humanizeError(raw: string): string {
  const text = (raw ?? "").trim();
  if (!text) return "Something went wrong. Try again.";

  const lower = text.toLowerCase();

  if (lower.includes("timed out") || lower.includes("timeout")) {
    return "The other device did not respond in time. Make sure OpenDrop is open there, then try again.";
  }
  if (
    lower.includes("connection closed") ||
    lower.includes("closed before") ||
    lower.includes("connection lost") ||
    lower.includes("not connected")
  ) {
    return "The connection dropped before the transfer finished.";
  }
  if (
    lower.includes("refused") ||
    lower.includes("unreachable") ||
    lower.includes("no route") ||
    lower.includes("connect") && lower.includes("failed")
  ) {
    return "Could not reach that device. Check that it is online and paired with this one.";
  }
  if (lower.includes("not paired") || lower.includes("only accepted from paired")) {
    return "That device is not paired with this one yet.";
  }
  if (lower.includes("cancel")) {
    return "The transfer was cancelled.";
  }
  if (lower.includes("expired") || lower.includes("no longer pending")) {
    return "That request expired before it was answered.";
  }
  if (lower.includes("stalled") || lower.includes("no progress")) {
    return "The transfer stalled. Check the network and try again.";
  }

  const tail = text.split(": ").pop()?.trim() || text;
  return tail.charAt(0).toUpperCase() + tail.slice(1);
}

export function osLabel(os: string): string {
  switch (os) {
    case "macos":
      return "macOS";
    case "ios":
      return "iOS";
    case "windows":
      return "Windows";
    case "android":
      return "Android";
    case "linux":
      return "Linux";
    default:
      return os || "Unknown OS";
  }
}

/** Older peers can still advertise a DNS hostname instead of a display name. */
export function deviceLabel(name: string): string {
  if (/^android[-_][a-f\d]{6,}$/i.test(name)) return "Android phone";
  if (!/[.-]local(?:\.mac)?\.?$/i.test(name)) return name;
  const host = name.replace(/[.-]local(?:\.mac)?\.?$/i, "");
  const model = host.replace(/[._-]/g, "").toLowerCase();
  if (model.includes("macbookair")) return "MacBook Air";
  if (model.includes("macbookpro")) return "MacBook Pro";
  if (model.includes("macbook")) return "MacBook";
  if (model.endsWith("mac")) return "Mac";
  return host.replace(/[._-]+/g, " ").trim() || "Device";
}
