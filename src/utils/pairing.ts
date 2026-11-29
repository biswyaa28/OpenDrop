export interface PairingInput {
  endpointId: string;
  name?: string;
  os?: string;
  /** Direct `ip:port` hints for the sending device, when the QR carried them. */
  addrs?: string[];
}

const ENDPOINT_ID = /^[A-Za-z0-9_-]{64}$/;
// Either `192.168.43.1:4433` or `[fe80::1]:4433`.
const SOCKET_ADDR = /^(?:[A-Za-z0-9.-]+|\[[0-9A-Fa-f:]+\]):\d{1,5}$/;

/**
 * Scan the comma-separated `addrs` parameter. Entries that are not `ip:port`
 * are dropped rather than failing the whole pairing attempt.
 */
function parseAddrs(raw: string | null): string[] | undefined {
  if (!raw) return undefined;
  const addrs = raw
    .split(",")
    .map((value) => value.trim())
    .filter((value) => SOCKET_ADDR.test(value));
  return addrs.length > 0 ? addrs : undefined;
}

/**
 * Accept either a raw 64-character iroh EndpointId or the URI encoded by the
 * Receive tab: `opendrop://pair?id=<endpoint_id>&name=<name>&os=<os>`, with an
 * optional `addrs=<ip:port>,<ip:port>` list of direct socket addresses.
 */
export function parsePairingInput(raw: string): PairingInput {
  const value = raw.trim();
  if (!value) {
    throw new Error("Paste an endpoint ID or a OpenDrop pairing link.");
  }

  if (value.toLowerCase().startsWith("opendrop://")) {
    let url: URL;
    try {
      url = new URL(value);
    } catch {
      throw new Error("That pairing link is not a valid URL.");
    }
    const endpointId = url.searchParams.get("id")?.trim() ?? "";
    if (!ENDPOINT_ID.test(endpointId)) {
      throw new Error("The pairing link does not contain a valid endpoint ID.");
    }
    return {
      endpointId,
      name: url.searchParams.get("name")?.trim() || undefined,
      os: url.searchParams.get("os")?.trim() || undefined,
      addrs: parseAddrs(url.searchParams.get("addrs")),
    };
  }

  if (!ENDPOINT_ID.test(value)) {
    throw new Error(
      "An endpoint ID is exactly 64 letters or digits. Check the code and try again.",
    );
  }
  return { endpointId: value };
}

export function pairingUri(
  endpointId: string,
  name: string,
  os: string,
  addrs: string[] = [],
): string {
  const params = new URLSearchParams({
    id: endpointId,
    name,
    os,
  });
  // Direct addresses let the scanning device dial over the local network or a
  // Personal Hotspot immediately, before relay/DNS discovery resolves.
  if (addrs.length > 0) {
    params.set("addrs", addrs.join(","));
  }
  return `opendrop://pair?${params.toString()}`;
}
