import { useState } from "react";
import { QRCodeSVG } from "qrcode.react";
import {
  ArrowDownLeft,
  Check,
  Copy,
  HardDrive,
  Loader2,
  Trash2,
} from "lucide-react";
import type { Identity, StorageInfo } from "../types";
import { formatBytes, osLabel, shortEndpoint } from "../utils/format";
import { pairingUri } from "../utils/pairing";
import { useLocalAddrs } from "../utils/useLocalAddrs";
import { qrPalette } from "../themes";
import type { Feedback } from "../utils/feedback";

interface ReceiveViewProps {
  identity: Identity | null;
  /** Active theme id, resolved to literal QR colors. */
  theme: string;
  feedback: Feedback;
  storage?: StorageInfo | null;
  cleanupBusy?: boolean;
  onCleanupPartials?: () => void;
  onError: (message: string) => void;
}

export default function ReceiveView({
  identity,
  theme,
  feedback,
  storage,
  cleanupBusy = false,
  onCleanupPartials,
  onError,
}: ReceiveViewProps) {
  const [copied, setCopied] = useState(false);
  const localAddrs = useLocalAddrs();
  const uri = identity
    ? pairingUri(identity.endpoint_id, identity.device_name, identity.os, localAddrs)
    : "";
  // SVG fills need literal hex values; CSS variables do not resolve reliably
  // in Android's WebView, which would leave the QR blank or unstyled.
  const qr = qrPalette(theme);

  async function copyEndpointId() {
    if (!identity) return;
    try {
      await navigator.clipboard.writeText(identity.endpoint_id);
      setCopied(true);
      feedback.success();
      window.setTimeout(() => setCopied(false), 1800);
    } catch (err) {
      onError(`Could not copy the endpoint ID: ${String(err)}`);
    }
  }

  return (
    <div className="view-stack receive-view">
      <section className="m3-card identity-card">
        <div className="identity-card-head">
          <div className="heading-with-icon">
            <ArrowDownLeft size={18} aria-hidden />
            <h2>Receive</h2>
          </div>
          <span className="live-tag">
            <span aria-hidden />
            READY
          </span>
        </div>

        <div className="qr-frame" aria-label="OpenDrop pairing QR code">
          {identity ? (
            <QRCodeSVG
              value={uri}
              size={216}
              bgColor={qr.bg}
              fgColor={qr.fg}
              level="M"
              marginSize={2}
              title={`Pair with ${identity.device_name}`}
              className="qr-code"
            />
          ) : (
            <span className="qr-skeleton" aria-label="Generating QR code" />
          )}
        </div>

        <div className="identity-details">
          <span className="identity-name">
            {identity?.device_name ?? "Connecting…"}
          </span>
          <span className="identity-os">
            {identity ? osLabel(identity.os) : "—"}
          </span>
          <code className="endpoint-code" title={identity?.endpoint_id}>
            {identity ? shortEndpoint(identity.endpoint_id) : "…"}
          </code>
        </div>

        <button
          type="button"
          className={`m3-button copy-endpoint ${copied ? "is-copied" : "m3-button-filled"}`}
          onClick={() => void copyEndpointId()}
          disabled={!identity}
        >
          {copied ? <Check size={16} /> : <Copy size={16} />}
          {copied ? "Copied" : "Copy ID"}
        </button>
      </section>

      {storage && (
        <section className="m3-card storage-card" aria-label="Download storage">
          <div className="storage-card-head">
            <div className="heading-with-icon">
              <HardDrive size={16} aria-hidden />
              <h2>Storage</h2>
            </div>
            <span className="storage-available mono">
              {formatBytes(storage.available_bytes)} free
            </span>
          </div>

          <div
            className="storage-meter"
            role="meter"
            aria-label="Disk space used"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={
              storage.total_bytes > 0
                ? Math.round((storage.used_bytes / storage.total_bytes) * 100)
                : 0
            }
          >
            <span
              style={{
                transform: `scaleX(${
                  storage.total_bytes > 0
                    ? Math.min(1, storage.used_bytes / storage.total_bytes)
                    : 0
                })`,
              }}
            />
          </div>

          <p className="storage-detail">
            <span className="mono">{formatBytes(storage.used_bytes)}</span> used
            {storage.total_bytes > 0 && (
              <>
                {" "}
                of <span className="mono">{formatBytes(storage.total_bytes)}</span>
              </>
            )}
            {" "}· <span className="mono">{formatBytes(storage.available_bytes)}</span>{" "}
            available
          </p>

          {storage.partial_files > 0 && onCleanupPartials && (
            <div className="storage-partials">
              <div>
                <strong>
                  {storage.partial_files} leftover partial{" "}
                  {storage.partial_files === 1 ? "file" : "files"}
                </strong>
                <span className="mono">{formatBytes(storage.partial_bytes)}</span>
              </div>
              <button
                type="button"
                className="m3-button m3-button-outlined m3-button-small"
                onClick={onCleanupPartials}
                disabled={cleanupBusy}
              >
                {cleanupBusy ? (
                  <Loader2 size={14} className="spin" aria-hidden />
                ) : (
                  <Trash2 size={14} aria-hidden />
                )}
                {cleanupBusy ? "Cleaning…" : "Clean up"}
              </button>
            </div>
          )}
        </section>
      )}
    </div>
  );
}
