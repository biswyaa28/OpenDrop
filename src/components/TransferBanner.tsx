import {
  ArrowDownLeft,
  ArrowUpRight,
  CircleAlert,
  CircleCheck,
  CircleSlash,
  Globe,
  Loader2,
  RotateCcw,
  X,
  Zap,
} from "lucide-react";
import { useRef } from "react";
import type { TransferProgressEvent } from "../types";
import { formatBytes, formatMbps, formatPercent } from "../utils/format";

interface TransferBannerProps {
  transfer: TransferProgressEvent | null;
  /** The outbound Quick Share PIN Android is comparing, while it waits. */
  pin?: string | null;
  onCancel?: (transferId: string) => void;
  /** Present only when the app can resend this transfer (outgoing ones). */
  onRetry?: (transferId: string) => void;
}

type Phase = "connecting" | "transferring" | "done" | "failed" | "cancelled";

function phaseOf(status: TransferProgressEvent["status"]): Phase {
  switch (status) {
    case "completed":
      return "done";
    case "failed":
      return "failed";
    case "cancelled":
    case "declined":
      return "cancelled";
    case "transferring":
      return "transferring";
    default:
      return "connecting";
  }
}

/**
 * Remaining time at the given rate, e.g. `12s`, `2m 10s` or `1h 4m`.
 * `null` when there is nothing meaningful to show.
 */
function formatTimeLeft(remainingBytes: number, speedBps: number): string | null {
  if (!Number.isFinite(speedBps) || speedBps <= 0) return null;
  if (!Number.isFinite(remainingBytes) || remainingBytes <= 0) return null;

  const seconds = Math.ceil(remainingBytes / speedBps);
  if (seconds < 60) return `${seconds}s`;

  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  if (minutes < 60) return rest === 0 ? `${minutes}m` : `${minutes}m ${rest}s`;

  return `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

/**
 * Exponentially smoothed copy of the engine's reported speed, so the speed and
 * time-left readouts stop jittering. It only ever blends real samples; it never
 * invents a rate, and resets whenever the transfer changes or stops moving.
 */
function useSmoothedSpeed(transferId: string | undefined, speedBps: number): number {
  const state = useRef<{ id?: string; value: number }>({ value: 0 });
  if (state.current.id !== transferId) {
    state.current = { id: transferId, value: 0 };
  }
  if (!Number.isFinite(speedBps) || speedBps <= 0) {
    state.current.value = 0;
  } else if (state.current.value === 0) {
    state.current.value = speedBps;
  } else {
    state.current.value += (speedBps - state.current.value) * 0.3;
  }
  return state.current.value;
}

/**
 * The transfer progress card, shared by sending and receiving.
 *
 * The bar is a thin rounded track whose fill is scaled with `transform:
 * scaleX`. The engine reports progress in steps; a short linear CSS transition
 * glides the fill between two reports. The fill therefore always trails the
 * last real value and can never run ahead of it, and nothing moves while the
 * engine is silent. Under reduced motion the transition is dropped and the fill
 * jumps straight to each reported value.
 */
export default function TransferBanner({
  transfer,
  pin,
  onCancel,
  onRetry,
}: TransferBannerProps) {
  const speed = useSmoothedSpeed(transfer?.transfer_id, transfer?.speed_bps ?? 0);

  if (!transfer) return null;

  const phase = phaseOf(transfer.status);
  const incoming = transfer.direction === "receive";
  const percent = formatPercent(transfer.bytes_transferred, transfer.total_bytes);
  const fraction = phase === "done" ? 1 : percent / 100;
  const device = transfer.peer_name?.trim() || null;
  const remaining = transfer.total_bytes - transfer.bytes_transferred;
  const timeLeft =
    phase === "transferring" ? formatTimeLeft(remaining, speed) : null;
  const cancellable =
    phase === "connecting" || phase === "transferring";

  const heading = (() => {
    switch (transfer.status) {
      case "preparing":
        return "Connecting";
      case "offering":
        return "Connecting";
      case "reconnecting":
        return "Reconnecting";
      case "transferring":
        return incoming ? "Receiving" : "Sending";
      case "completed":
        return incoming ? "Received" : "Sent";
      case "declined":
        return "Declined";
      case "cancelled":
        return "Cancelled";
      default:
        return "Failed";
    }
  })();

  const detail = (() => {
    switch (transfer.status) {
      case "preparing":
        return "Preparing files…";
      case "offering":
        return device
          ? `Waiting for ${device} to accept…`
          : "Waiting for the other device to accept…";
      case "reconnecting":
        return "The connection dropped. Trying to resume…";
      case "declined":
        return device ? `${device} declined the transfer.` : "The transfer was declined.";
      case "failed":
        return transfer.error || "The transfer did not finish.";
      case "cancelled":
        return "The transfer was cancelled.";
      default:
        return null;
    }
  })();

  const StatusIcon =
    phase === "done"
      ? CircleCheck
      : phase === "failed"
        ? CircleAlert
        : phase === "cancelled"
          ? CircleSlash
          : incoming
            ? ArrowDownLeft
            : ArrowUpRight;

  const route = incoming ? "from" : "to";
  const connection =
    transfer.connection_type === "direct" ||
    transfer.connection_type === "relay"
      ? transfer.connection_type
      : null;

  return (
    <aside
      className={`transfer-card is-${phase}`}
      aria-label="Active transfer"
      data-direction={transfer.direction}
    >
      <div className="transfer-card-head">
        <span key={phase} className="transfer-card-icon" aria-hidden>
          {phase === "connecting" ? (
            <Loader2 size={18} className="spin" />
          ) : (
            <StatusIcon size={18} />
          )}
        </span>
        <div className="transfer-card-copy">
          <span className="transfer-card-state" role="status" aria-live="polite">
            {heading}
            {device && phase !== "connecting" && (
              <span className="transfer-card-device">
                {" "}
                {route} {device}
              </span>
            )}
          </span>
          <strong className="transfer-card-file" title={transfer.file_name}>
            {transfer.file_name}
          </strong>
        </div>
        {cancellable && onCancel && (
          <button
            type="button"
            className="m3-button m3-button-tonal m3-button-small transfer-card-action"
            onClick={() => onCancel(transfer.transfer_id)}
          >
            <X size={14} aria-hidden />
            Cancel
          </button>
        )}
        {phase === "failed" && onRetry && (
          <button
            type="button"
            className="m3-button m3-button-filled m3-button-small transfer-card-action"
            onClick={() => onRetry(transfer.transfer_id)}
          >
            <RotateCcw size={14} aria-hidden />
            Retry
          </button>
        )}
      </div>

      {connection && (
        <p className="transfer-card-route">
          <span
            className={`transfer-route is-${connection}`}
            title={
              connection === "direct"
                ? "Direct peer-to-peer connection"
                : "Encrypted connection relayed through a server"
            }
          >
            {connection === "direct" ? (
              <Zap size={12} aria-hidden />
            ) : (
              <Globe size={12} aria-hidden />
            )}
            {connection === "direct" ? "Direct" : "Relay"}
          </span>
          <span>
            {connection === "direct" ? "Peer-to-peer path" : "Relayed path"}
          </span>
        </p>
      )}

      {pin && transfer.status === "offering" && (
        <div className="transfer-pin" role="note">
          <span>Quick Share PIN</span>
          <strong>{pin}</strong>
          <span>Must match the code on the other device.</span>
        </div>
      )}

      {phase === "connecting" && device && transfer.status !== "offering" && (
        <p className="transfer-card-detail">
          {route === "to" ? "To" : "From"} {device}
        </p>
      )}

      {(phase === "connecting" || phase === "transferring" || phase === "done") && (
        <div
          className="transfer-bar"
          role="progressbar"
          aria-label={`${heading} ${transfer.file_name}`}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={phase === "connecting" ? undefined : percent}
          aria-valuetext={
            phase === "connecting" ? heading : `${phase === "done" ? 100 : percent}%`
          }
        >
          <span
            className="transfer-bar-fill"
            style={{ transform: `scaleX(${phase === "connecting" ? 0 : fraction})` }}
          />
        </div>
      )}

      {detail && phase !== "done" && (
        <p className="transfer-card-detail">{detail}</p>
      )}

      {phase === "transferring" && (
        <dl className="transfer-stats">
          <div>
            <dt className="sr-only">Progress</dt>
            <dd className="transfer-stat-main">{percent}%</dd>
          </div>
          <div>
            <dt className="sr-only">Speed</dt>
            <dd className="mono">{speed > 0 ? formatMbps(speed) : "Measuring speed…"}</dd>
          </div>
          <div>
            <dt className="sr-only">Time left</dt>
            <dd>{timeLeft ? `${timeLeft} left` : "Estimating time…"}</dd>
          </div>
          {transfer.total_bytes > 0 && (
            <div className="transfer-stat-size">
              <dt className="sr-only">Transferred</dt>
              <dd className="mono">
                {formatBytes(transfer.bytes_transferred)} of {formatBytes(transfer.total_bytes)}
              </dd>
            </div>
          )}
        </dl>
      )}

      {phase === "done" && (
        <p className="transfer-card-detail">
          {transfer.total_bytes > 0 ? (
            <>
              <span className="mono">{formatBytes(transfer.total_bytes)}</span>{" "}
              {incoming ? "received" : "sent"}
            </>
          ) : incoming ? (
            "Received"
          ) : (
            "Sent"
          )}
        </p>
      )}
    </aside>
  );
}
