import { Download, Loader2, TriangleAlert, X } from "lucide-react";
import type { Updater } from "../lib/updater";

interface UpdateBannerProps {
  updater: Updater;
  /** Lift the pill above a visible transfer banner. */
  raised?: boolean;
}

/**
 * Non-intrusive update pill. It only appears once a newer signed release has
 * been found (or a manual check failed), and never blocks the transfer UI.
 */
export default function UpdateBanner({
  updater,
  raised = false,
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
  const installLabel = platform === "android" ? "Install Update" : "Install & Relaunch";

  const heading = failed
    ? "Update failed"
    : waiting
      ? "Waiting for install permission"
      : installing
        ? `Installing OpenDrop ${info?.version ?? ""}`.trim()
        : `OpenDrop ${info?.version ?? ""} is available`;

  const meta = failed
    ? error
    : waiting
      ? "Allow OpenDrop to install apps in Settings, then come back."
      : installing
        ? platform === "android"
          ? "Finish the install in Android's package installer."
          : "Installing — OpenDrop will relaunch."
        : downloading
          ? percent === null
            ? "Downloading the signed update…"
            : `Downloading ${percent}%`
          : platform === "android"
            ? "Tap Install Update to download the signed APK."
            : "Signed with the OpenDrop release key.";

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
        <span className="update-banner-meta">{meta}</span>
        {downloading && (
          <span
            className={`update-progress ${percent === null ? "is-indeterminate" : ""}`}
            aria-hidden
          >
            <span style={percent === null ? undefined : { width: `${percent}%` }} />
          </span>
        )}
      </div>

      {phase === "available" && (
        <button
          type="button"
          className="m3-button m3-button-filled m3-button-small update-install"
          onClick={() => void updater.installAndRelaunch()}
        >
          {installLabel}
        </button>
      )}

      <button
        type="button"
        className="m3-icon-button update-dismiss"
        onClick={updater.dismiss}
        aria-label="Dismiss update notification"
        title="Dismiss"
      >
        <X size={14} />
      </button>
    </aside>
  );
}
