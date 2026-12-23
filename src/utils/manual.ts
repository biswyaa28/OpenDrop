/**
 * Validation for the "Connect by IP / Tailscale" field.
 *
 * The backend accepts `host:port` or a bare IP and applies the default probe
 * port itself, but failing here first keeps the inline message specific instead
 * of surfacing a transport error after a round trip.
 */

// Matches manual::DEFAULT_PORT in Rust. LocalSend owns 53317.
const DEFAULT_PORT = 53318;
const IPV4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/;
const HOST_LABEL = /^[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?$/;

function isIpv4(value: string): boolean {
  const match = IPV4.exec(value);
  if (!match) return false;
  return match.slice(1).every((octet) => Number(octet) <= 255);
}

/**
 * Validate an IPv6 literal with the platform parser rather than a hand-rolled
 * regex. Wrapping the value in brackets lets `URL` do the heavy lifting and
 * reject compressed forms it does not understand.
 */
function isIpv6(value: string): boolean {
  if (!value.includes(":")) return false;
  try {
    const parsed = new URL(`http://[${value}]/`);
    return parsed.hostname.startsWith("[") && parsed.hostname.endsWith("]");
  } catch {
    return false;
  }
}

function isHostname(value: string): boolean {
  const host = value.endsWith(".") ? value.slice(0, -1) : value;
  if (!host || host.length > 253) return false;
  return host.split(".").every((label) => HOST_LABEL.test(label));
}

function parsePort(raw: string): number {
  if (!/^\d{1,5}$/.test(raw)) {
    throw new Error("The port must be a number between 1 and 65535.");
  }
  const port = Number(raw);
  if (port < 1 || port > 65535) {
    throw new Error("The port must be a number between 1 and 65535.");
  }
  return port;
}

/**
 * Normalize user input to the `host:port` the backend expects.
 *
 * Throws an `Error` with a message suitable for inline display.
 */
export function normalizeManualAddress(
  raw: string,
  defaultPort = DEFAULT_PORT,
): string {
  const value = raw.trim();
  if (!value) throw new Error("Enter an IP address or host:port.");

  if (/\s/.test(value)) {
    throw new Error("Addresses cannot contain spaces.");
  }
  if (value.includes("://") || value.includes("/")) {
    throw new Error("Enter just the address, not a URL.");
  }

  let host = value;
  let port = defaultPort;

  const bracketed = /^\[([^\]]+)\](?::([^:]*))?$/.exec(value);
  if (bracketed) {
    host = bracketed[1].trim();
    if (bracketed[2] !== undefined) port = parsePort(bracketed[2].trim());
  } else {
    const firstColon = value.indexOf(":");
    const colonCount = (value.match(/:/g) ?? []).length;
    if (firstColon !== -1 && colonCount === 1) {
      host = value.slice(0, firstColon).trim();
      port = parsePort(value.slice(firstColon + 1).trim());
    }
  }

  if (!host) throw new Error("Enter the device's IP address or hostname.");
  const ipv6 = isIpv6(host);
  if (!isIpv4(host) && !ipv6 && !isHostname(host)) {
    throw new Error(
      "Enter an IPv4/IPv6 address (for example 100.64.1.2 or [fd00::1]) " +
        "or a hostname.",
    );
  }

  // A bare IPv6 literal also looks like `host:port` to the backend, so always
  // bracket it before appending the port.
  return ipv6 ? `[${host}]:${port}` : `${host}:${port}`;
}
