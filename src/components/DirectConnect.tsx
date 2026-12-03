import { useEffect, useRef, useState } from "react";
import {
  Cable,
  Check,
  Copy,
  Loader2,
} from "lucide-react";
import type { DirectInfo, PeerDevice } from "../types";
import { humanizeError } from "../utils/format";
import { normalizeManualAddress } from "../utils/manual";

interface DirectConnectProps {
  info: DirectInfo | null;
  /** Dial one normalized `host:port`; rejects with a display string. */
  onConnect: (address: string) => Promise<PeerDevice>;
  /** Called after a successful connect, for hosts that close on success. */
  onConnected?: (peer: PeerDevice) => void;
}

/**
 * Manual peer connection for networks that drop multicast.
 *
 * Shows this device's own reachable addresses so they can be copied to the
 * other side, then accepts the other side's address. Used by Devices and by
 * the pairing sheet, which is where a user looks when discovery finds nothing.
 */
export default function DirectConnect({ info, onConnect, onConnected }: DirectConnectProps) {
  const [value, setValue] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [connecting, setConnecting] = useState(false);
  const [copied, setCopied] = useState<string | null>(null);
  const copyTimer = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
    };
  }, []);

  async function copyAddress(address: string) {
    try {
      await navigator.clipboard.writeText(address);
      setCopied(address);
      setError(null);
      if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => setCopied(null), 1800);
    } catch (err) {
      setError(`Could not copy the address: ${humanizeError(String(err))}`);
    }
  }

  async function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setError(null);
    setMessage(null);

    let address: string;
    try {
      address = normalizeManualAddress(value, info?.default_port);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      return;
    }

    setConnecting(true);
    try {
      const peer = await onConnect(address);
      if (onConnected) {
        onConnected(peer);
      } else {
        setValue("");
        setMessage(`Connected to ${peer.name || address}.`);
      }
    } catch (err) {
      setError(
        err instanceof Error ? err.message : humanizeError(String(err)),
      );
    } finally {
      setConnecting(false);
    }
  }

  const addresses = info?.addresses ?? [];

  return (
    <div className="direct-connect">
      <div className="section-heading">
        <div className="heading-with-icon">
          <Cable size={18} aria-hidden />
          <h2>Connect by IP / Tailscale</h2>
        </div>
      </div>

      <p className="direct-connect-hint">
        Use this when multicast discovery is blocked. Share one of this
        device&apos;s addresses with the other device, then enter theirs below.
      </p>

      {addresses.length > 0 ? (
        <ul className="direct-address-list">
          {addresses.map((entry) => (
            <li key={entry.address} className="direct-address-row">
              <span className={`reach-badge ${entry.kind === "tailscale" ? "is-wan" : "is-lan"}`}>
                {entry.kind === "tailscale" ? "TAILSCALE" : "LAN"}
              </span>
              <code className="direct-address" title={entry.address}>
                {entry.address}
              </code>
              <button
                type="button"
                className="m3-text-button direct-copy"
                onClick={() => void copyAddress(entry.address)}
                aria-label={`Copy ${entry.kind} address ${entry.address}`}
              >
                {copied === entry.address ? (
                  <Check size={14} />
                ) : (
                  <Copy size={14} />
                )}
                {copied === entry.address ? "Copied" : "Copy"}
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="direct-address-empty">
          No private LAN or Tailscale address yet. Join a network, or enter the
          other device&apos;s address below.
        </p>
      )}

      <form className="direct-connect-form" onSubmit={(event) => void submit(event)}>
        <label className="m3-field">
          <span className="m3-field-label">Device address</span>
          <input
            className="m3-input direct-connect-input"
            value={value}
            onChange={(event) => {
              setValue(event.target.value);
              setError(null);
              setMessage(null);
            }}
            placeholder={
              info ? `100.64.1.2:${info.default_port}` : "100.64.1.2:53317"
            }
            inputMode="url"
            enterKeyHint="go"
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
            aria-invalid={Boolean(error)}
          />
        </label>
        <button
          type="submit"
          className="m3-button m3-button-filled direct-connect-submit"
          disabled={connecting || !value.trim()}
        >
          {connecting ? (
            <Loader2 size={16} className="spin" />
          ) : (
            <Cable size={16} />
          )}
          {connecting ? "Connecting…" : "Connect"}
        </button>
      </form>

      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      {message && (
        <p className="form-success" role="status">
          {message}
        </p>
      )}
    </div>
  );
}
