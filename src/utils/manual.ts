/**
 * Validation for the "Connect by IP / Tailscale" field.
 *
 * The backend accepts `host:port` or a bare IP and applies the default probe
 * port itself, but failing here first keeps the inline message specific instead
 * of surfacing a transport error after a round trip.
 */

const DEFAULT_PORT = 53317;
const IPV4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/;
const HOST_LABEL = /^[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?$/;

function isIpv4(value: string): boolean {
  const match = IPV4.exec(value);
  if (!match) return false;
  return match.slice(1).every((octet) => Number(octet) <= 255);
}

function isHostname(value: string): boolean {
  const host = value.endsWith(".") ? value.slice(0, -1) : value;
  if (!host || host.length > 253) return false;
  return host.split(".").every((label) => HOST_LABEL.test(label));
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
  const firstColon = value.indexOf(":");
  if (firstColon !== -1) {
    if (value.indexOf(":", firstColon + 1) !== -1) {
      throw new Error(
        "IPv6 is not supported here; enter the IPv4 or Tailscale address.",
      );
    }
    host = value.slice(0, firstColon).trim();
    const parsed = value.slice(firstColon + 1).trim();
    if (!/^\d{1,5}$/.test(parsed)) {
      throw new Error("The port must be a number between 1 and 65535.");
    }
    port = Number(parsed);
    if (port < 1 || port > 65535) {
      throw new Error("The port must be a number between 1 and 65535.");
    }
  }

  if (!host) throw new Error("Enter the device's IP address or hostname.");
  if (!isIpv4(host) && !isHostname(host)) {
    throw new Error(
      "Enter an IPv4 address (for example 100.64.1.2) or a hostname.",
    );
  }

  return `${host}:${port}`;
}
