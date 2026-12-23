import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Cable,
  Check,
  CircleCheck,
  Copy,
  Loader2,
  RefreshCw,
  Stethoscope,
  TriangleAlert,
  WifiOff,
} from "lucide-react";
import type {
  ConnectionCheckItem,
  ConnectionCheckReport,
  ConnectionCheckStatus,
} from "../types";
import type { Feedback } from "../utils/feedback";
import { humanizeError, osLabel } from "../utils/format";

interface ConnectionCheckViewProps {
  /** Bumped by the header refresh button / Cmd+R. */
  refreshNonce?: number;
  feedback: Feedback;
  onOpenDevices: () => void;
  onOpenSettings: () => void;
}

const STATUS_LABEL: Record<ConnectionCheckStatus, string> = {
  ok: "OK",
  warn: "Check",
  fail: "Problem",
};

function overallStatus(report: ConnectionCheckReport): ConnectionCheckStatus {
  if (report.checks.some((check) => check.status === "fail")) return "fail";
  if (report.checks.some((check) => check.status === "warn")) return "warn";
  return "ok";
}

function StatusIcon({ status }: { status: ConnectionCheckStatus }) {
  if (status === "ok") return <CircleCheck size={18} aria-hidden />;
  if (status === "warn") return <TriangleAlert size={18} aria-hidden />;
  return <WifiOff size={18} aria-hidden />;
}

function reportText(report: ConnectionCheckReport): string {
  const lines = [
    "OpenDrop connection check",
    `Device: ${report.device_name} (${osLabel(report.os)})`,
    `Endpoint: ${report.endpoint_id}`,
    `Discovery: mDNS ${report.mdns_active ? "on" : "off"}, UDP beacon ${report.beacon_active ? "on" : "off"} (${report.beacon_port})`,
    `Direct connect: TCP ${report.probe_port} (default ${report.default_probe_port})`,
    `Addresses: ${
      report.addresses.length > 0
        ? report.addresses.map((entry) => entry.address).join(", ")
        : "none"
    }`,
    `Peers: ${report.nearby_peers} nearby, ${report.paired_peers} paired`,
    "",
  ];
  for (const check of report.checks) {
    lines.push(`[${STATUS_LABEL[check.status]}] ${check.title}: ${check.detail}`);
    if (check.fix) lines.push(`  Fix: ${check.fix}`);
  }
  return lines.join("\n");
}

function CheckRow({ check }: { check: ConnectionCheckItem }) {
  return (
    <li className={`check-row is-${check.status}`}>
      <span className="check-row-icon" aria-hidden>
        <StatusIcon status={check.status} />
      </span>
      <div className="check-row-copy">
        <div className="check-row-title">
          <strong>{check.title}</strong>
          <span className={`check-badge is-${check.status}`}>
            {STATUS_LABEL[check.status]}
          </span>
        </div>
        <p className="check-detail">{check.detail}</p>
        {check.fix && <p className="check-fix">{check.fix}</p>}
      </div>
    </li>
  );
}

/**
 * "Why can't I find my device?" in one screen: listener health, network
 * addresses, nearby peers and the exact next step for anything that failed.
 */
export default function ConnectionCheckView({
  refreshNonce = 0,
  feedback,
  onOpenDevices,
  onOpenSettings,
}: ConnectionCheckViewProps) {
  const [report, setReport] = useState<ConnectionCheckReport | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const copyTimer = useRef<number | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const next = await invoke<ConnectionCheckReport>("get_connection_check");
      setReport(next);
      setError(null);
    } catch (err) {
      setError(humanizeError(String(err)));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load, refreshNonce]);

  useEffect(() => {
    const onVisible = () => {
      if (document.visibilityState === "visible") void load();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [load]);

  useEffect(() => {
    return () => {
      if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
    };
  }, []);

  async function copyReport() {
    if (!report) return;
    try {
      await navigator.clipboard.writeText(reportText(report));
      feedback.success();
      setCopied(true);
      if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => setCopied(false), 1800);
    } catch (err) {
      setError(`Could not copy the report: ${humanizeError(String(err))}`);
    }
  }

  const overall = report ? overallStatus(report) : "warn";
  const problems = report
    ? report.checks.filter((check) => check.status === "fail").length
    : 0;
  const warnings = report
    ? report.checks.filter((check) => check.status === "warn").length
    : 0;
  const passed = report
    ? report.checks.filter((check) => check.status === "ok").length
    : 0;
  const summary = !report
    ? "Running connection checks…"
    : problems > 0
      ? `${problems} problem${problems === 1 ? "" : "s"} stopped discovery from working.`
      : warnings > 0
        ? `${warnings} item${warnings === 1 ? "" : "s"} need attention.`
        : "Everything looks ready.";

  return (
    <div className="view-stack connection-check-view">
      <section className={`m3-card check-summary is-${overall}`}>
        <div className="section-heading">
          <div className="heading-with-icon">
            <Stethoscope size={18} aria-hidden />
            <h2>Connection check</h2>
          </div>
          <div className="heading-actions">
            <button
              type="button"
              className="m3-button m3-button-filled m3-button-small"
              onClick={() => {
                feedback.tap();
                void load();
              }}
              disabled={loading}
            >
              {loading ? (
                <Loader2 size={14} className="spin" />
              ) : (
                <RefreshCw size={14} />
              )}
              {loading ? "Checking…" : "Re-run"}
            </button>
            <button
              type="button"
              className="m3-button m3-button-outlined m3-button-small"
              onClick={() => void copyReport()}
              disabled={!report}
            >
              {copied ? <Check size={14} /> : <Copy size={14} />}
              {copied ? "Copied" : "Copy report"}
            </button>
          </div>
        </div>

        <p className="check-summary-line" role="status" aria-live="polite">
          {summary}
        </p>
        {report && (
          <p className="check-summary-meta">
            {report.device_name} · {osLabel(report.os)} ·{" "}
            {report.nearby_peers} nearby · {report.paired_peers} paired
          </p>
        )}
      </section>

      {error && (
        <p className="form-error check-error" role="alert">
          {error}
        </p>
      )}

      {!report && loading && (
        <div className="m3-card loading-card">
          <Loader2 size={22} className="spin" aria-hidden />
          Running connection checks…
        </div>
      )}

      {report && (
        <>
          <section className="m3-card check-list-card">
            <div className="section-heading">
              <div className="heading-with-icon">
                <CircleCheck size={18} aria-hidden />
                <h2>Checks</h2>
              </div>
              <span className="count-pill">
                {passed}/{report.checks.length}
              </span>
            </div>
            <ul className="check-list">
              {report.checks.map((check) => (
                <CheckRow key={check.id} check={check} />
              ))}
            </ul>
          </section>

          <section className="m3-card check-details-card">
            <h2 className="section-title">This device</h2>
            <dl className="check-details">
              <div>
                <dt>Reachable at</dt>
                <dd>
                  {report.addresses.length > 0 ? (
                    <span className="check-address-list">
                      {report.addresses.map((entry) => (
                        <code key={entry.address}>{entry.address}</code>
                      ))}
                    </span>
                  ) : (
                    "No LAN or Tailscale address"
                  )}
                </dd>
              </div>
              <div>
                <dt>Endpoint</dt>
                <dd>
                  <code>{report.endpoint_id}</code>
                </dd>
              </div>
              <div>
                <dt>Discovery</dt>
                <dd>
                  mDNS {report.mdns_active ? "on" : "off"} · UDP beacon{" "}
                  {report.beacon_active ? "on" : "off"} ({report.beacon_port})
                </dd>
              </div>
              <div>
                <dt>Direct connect</dt>
                <dd>
                  TCP {report.probe_port}
                  {report.probe_port !== report.default_probe_port
                    ? ` (default ${report.default_probe_port})`
                    : ""}
                  {report.quic_port > 0 ? ` · QUIC ${report.quic_port}` : ""}
                </dd>
              </div>
              <div>
                <dt>Peers</dt>
                <dd>
                  {report.nearby_peers} nearby · {report.paired_peers} paired
                </dd>
              </div>
            </dl>
            <div className="check-actions">
              <button
                type="button"
                className="m3-button m3-button-tonal m3-button-small"
                onClick={() => {
                  feedback.tap();
                  onOpenDevices();
                }}
              >
                <Cable size={14} />
                Connect by IP / Tailscale
              </button>
              <button
                type="button"
                className="m3-button m3-button-outlined m3-button-small"
                onClick={() => {
                  feedback.tap();
                  onOpenSettings();
                }}
              >
                Open settings
              </button>
            </div>
          </section>
        </>
      )}
    </div>
  );
}
