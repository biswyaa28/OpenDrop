import { Check, Download, Loader2, TriangleAlert, X } from "lucide-react";
import Modal from "./ui/Modal";
import type { Updater } from "../lib/updater";

interface UpdateBannerProps {
  updater: Updater;
  /** Lift the pill above a visible transfer banner. */
  raised?: boolean;
  popup: boolean;
}

/** Keep update feedback compact while a transfer owns the screen. */
export default function UpdateBanner({
  updater,
  raised = false,
  popup,
}: UpdateBannerProps) {
  const { phase, info, progress, error, platform } = updater;

  if (!updater.bannerVisible) return null;
  if (!info && phase !== "error") return null;

  const percent = progress?.percent ?? null;
  const downloading = phase === "downloading";
  const installing = phase === "installing";
  const waiting = phase === "permission";
  // macOS keeps the retry button after a failed download, so the phase stays
  // "available" while the error still has to be shown.
  const failed = phase === "error" || Boolean(error);
  const installLabel = platform === "android" ? "Install update" : "Install and relaunch";

  if (popup && info) {
    const ready = phase === "ready";
    const working = downloading || installing;
    return (
      <Modal
        title={ready ? "Update installed" : working ? "Updating OpenDrop" : "Update available"}
        variant="sheet"
        onClose={updater.dismiss}
        className="release-popup"
        footer={working || ready ? (
          <button type="button" className="m3-button m3-button-tonal" onClick={updater.dismiss}>
            {ready ? "Done" : "Continue in background"}
          </button>
        ) : (
          <>
            <button type="button" className="m3-button m3-button-tonal" onClick={updater.remindLater}>
              Remind me later
            </button>
            <button type="button" className="m3-button m3-button-filled" onClick={() => void updater.installAndRelaunch()}>
              <Download size={17} /> {installLabel}
            </button>
          </>
        )}
      >
        <div className="release-summary">
          <span className="release-icon">
            {ready ? <Check size={28} /> : working ? <Loader2 size={28} className="spin" /> : <Download size={28} />}
          </span>
          <strong>OpenDrop {info.version}</strong>
          {working ? (
            <div className="release-progress" role="status">
              {installing ? "Installing…" : percent === null ? "Downloading…" : `Downloading · ${percent}%`}
              <span className={`update-progress ${percent === null ? "is-indeterminate" : ""}`}>
                <span style={percent === null ? undefined : { width: `${percent}%` }} />
              </span>
            </div>
          ) : ready ? <p>Restart OpenDrop to use the new version.</p> : info.notes && <p>{info.notes}</p>}
        </div>
      </Modal>
    );
  }

  const heading = failed
    ? "Update failed"
    : phase === "ready"
      ? "Update installed · Restart to finish"
    : downloading
      ? `Downloading OpenDrop ${info?.version ?? ""}`
    : waiting
      ? "Permission needed"
      : installing
        ? `Installing ${info?.version ?? ""}`.trim()
        : `OpenDrop ${info?.version ?? ""} available`;

  const meta = failed
    ? error
    : waiting
      ? 'Turn on "Allow from this source", then return to OpenDrop.'
      : downloading && percent !== null
        ? `${percent}%`
        : null;

  return (
    <aside
      className={`update-banner ${failed ? "is-error" : ""} ${
        raised ? "is-raised" : ""
      }`}
      role="status"
      aria-live="polite"
    >
      <span className="update-banner-icon" aria-hidden>
        {failed ? (
          <TriangleAlert size={15} />
        ) : downloading || installing || waiting ? (
          <Loader2 size={15} className="spin" />
        ) : (
          <Download size={15} />
        )}
      </span>

      <div
        className="update-banner-copy"
        title={info?.notes ?? undefined}
      >
        <strong>{heading}</strong>
        {meta && <span className="update-banner-meta">{meta}</span>}
        {downloading && (
          <span
            className={`update-progress ${percent === null ? "is-indeterminate" : ""}`}
            aria-hidden
          >
            <span style={percent === null ? undefined : { width: `${percent}%` }} />
          </span>
        )}
      </div>

      {phase === "available" ? (
        <div className="update-banner-actions">
          <button
            type="button"
            className="m3-button m3-button-filled m3-button-small update-install"
            onClick={() => void updater.installAndRelaunch()}
          >
            {installLabel}
          </button>
          <button
            type="button"
            className="m3-button m3-button-outlined m3-button-small"
            onClick={updater.remindLater}
            title="Remind me again in 24 hours"
          >
            Remind me later
          </button>
        </div>
      ) : (
        <button
          type="button"
          className="m3-icon-button update-dismiss"
          onClick={updater.dismiss}
          aria-label="Dismiss update notification"
          title="Dismiss"
        >
          <X size={14} />
        </button>
      )}
    </aside>
  );
}
