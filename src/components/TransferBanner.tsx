import {
  ArrowDownLeft,
  ArrowUpRight,
  Check,
  Loader2,
  ShieldCheck,
  Wifi,
  X,
  Zap,
} from "lucide-react";
import type { TransferProgressEvent } from "../types";
import { formatPercent, formatRate } from "../utils/format";

interface TransferBannerProps {
  transfer: TransferProgressEvent | null;
  /** The outbound Quick Share PIN Android is comparing, while it waits. */
  pin?: string | null;
  onCancel?: (transferId: string) => void;
}

const SEGMENTS = 24;

/**
 * Remaining time at the current rate, e.g. `12s`, `2m 10s` or `1h 4m`.
 * `null` when there is nothing meaningful to show (no speed yet, or done).
 */
function formatEta(remainingBytes: number, speedBps: number): string | null {
  if (!Number.isFinite(speedBps) || speedBps <= 0) return null;
  if (!Number.isFinite(remainingBytes) || remainingBytes <= 0) return null;

  const seconds = Math.ceil(remainingBytes / speedBps);
  if (seconds < 60) return `${seconds}s`;

  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  if (minutes < 60) return rest === 0 ? `${minutes}m` : `${minutes}m ${rest}s`;

  return `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

export default function TransferBanner({
  transfer,
  pin,
  onCancel,
}: TransferBannerProps) {
  if (!transfer) return null;

  const percent = formatPercent(
    transfer.bytes_transferred,
    transfer.total_bytes,
  );
  const incoming = transfer.direction === "receive";
  const terminal = ["completed", "declined", "failed", "cancelled"].includes(
    transfer.status,
  );
  const cancellable =
    transfer.status === "preparing" ||
    transfer.status === "offering" ||
    transfer.status === "transferring" ||
    transfer.status === "reconnecting";
  const eta =
    transfer.status === "transferring"
      ? formatEta(transfer.total_bytes - transfer.bytes_transferred, transfer.speed_bps)
      : null;
  const filled = Math.round((percent / 100) * SEGMENTS);
  const pathLabel =
    transfer.connection_type === "direct"
      ? "DIRECT"
      : transfer.connection_type === "relay"
        ? "RELAY"
        : "LINKING";

  return (
    <aside
      className={`transfer-banner status-${transfer.status}`}
      aria-live="polite"
      aria-label="Active transfer"
    >
      <div className="transfer-banner-head">
        <span className="transfer-direction" aria-hidden>
          {terminal ? (
            transfer.status === "completed" ? (
              <Check size={16} />
            ) : (
              <X size={16} />
            )
          ) : incoming ? (
            <ArrowDownLeft size={16} />
          ) : (
            <ArrowUpRight size={16} />
          )}
        </span>
        <div className="transfer-banner-copy">
          <strong>
            {transfer.status === "preparing"
              ? "Preparing files…"
              : transfer.status === "offering"
              ? "Waiting for acceptance"
              : transfer.status === "transferring"
                ? incoming
                  ? "Receiving"
                  : "Sending"
                : transfer.status === "reconnecting"
                  ? "Reconnecting"
                  : transfer.status === "completed"
                  ? incoming
                    ? "Received"
                    : "Sent"
                  : transfer.status === "declined"
                    ? "Declined"
                    : transfer.status === "cancelled"
                      ? "Cancelled"
                      : "Transfer failed"}
          </strong>
          <span title={transfer.file_name}>{transfer.file_name}</span>
        </div>
        <span className={`path-badge path-${pathLabel.toLowerCase()}`}>
          {transfer.connection_type === "direct" ? (
            <Wifi size={11} />
          ) : transfer.connection_type === "relay" ? (
            <ShieldCheck size={11} />
          ) : (
            <Loader2 size={11} className="spin" />
          )}
          {pathLabel}
        </span>
        {cancellable && onCancel && (
          <button
            type="button"
            className="m3-button m3-button-outlined m3-button-small transfer-cancel"
            onClick={() => onCancel(transfer.transfer_id)}
          >
            <X size={13} />
            Cancel
          </button>
        )}
      </div>

      {pin && transfer.status === "offering" && (
        <div className="transfer-pin" role="note">
          <span>Quick Share PIN</span>
          <strong>{pin}</strong>
          <span>Must match the code on the other device.</span>
        </div>
      )}

      <div
        className="segment-track"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
      >
        {Array.from({ length: SEGMENTS }, (_, index) => (
          <span
            key={index}
            className={`segment ${index < filled ? "is-filled" : ""}`}
          />
        ))}
      </div>

      <div className="transfer-banner-foot">
        <span className="transfer-percent">{percent}%</span>
        {transfer.status === "transferring" ? (
          <span className="transfer-metrics">
            <span className="transfer-rate">
              <Zap size={12} />
              {formatRate(transfer.speed_bps)}
            </span>
            {eta && <span className="transfer-eta">ETA {eta}</span>}
          </span>
        ) : (
          <span className="transfer-rate">
            {transfer.error ? transfer.error : transfer.status}
          </span>
        )}
      </div>
    </aside>
  );
}
