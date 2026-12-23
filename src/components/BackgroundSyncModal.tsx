import {
  AlertTriangle,
  Check,
  CircleSlash,
  RefreshCw,
  ShieldCheck,
} from "lucide-react";
import type { AppSettings } from "../types";
import {
  useBackgroundSyncStatus,
  type BackgroundCheck,
} from "../utils/backgroundStatus";
import Modal from "./ui/Modal";

interface BackgroundSyncModalProps {
  settings: AppSettings;
  onClose: () => void;
}

function CheckIcon({ status }: { status: BackgroundCheck["status"] }) {
  switch (status) {
    case "ok":
      return <Check size={16} />;
    case "action":
    case "limited":
      return <AlertTriangle size={16} />;
    case "unavailable":
      return <CircleSlash size={16} />;
    default:
      return <CircleSlash size={16} />;
  }
}

/**
 * Post-pairing onboarding checklist and the Settings "Review" sheet. Shows
 * live platform permissions and background-sync service state; every action
 * either opens the exact system screen or performs the native toggle.
 */
export default function BackgroundSyncModal({
  settings,
  onClose,
}: BackgroundSyncModalProps) {
  const status = useBackgroundSyncStatus(settings);
  const isMac = status.platform === "macos";
  const isAndroid = status.platform === "android";

  return (
    <Modal
      title="Keep OpenDrop syncing in the background"
      subtitle={
        isMac
          ? "Closing the window hides OpenDrop in the menu bar. Quit OpenDrop to stop sync."
          : isAndroid
            ? "OpenDrop uses a persistent notification while it syncs notifications and clipboard in the background."
            : "Background sync runs while OpenDrop is open."
      }
      onClose={onClose}
      footer={
        <button
          type="button"
          className="m3-button m3-button-filled"
          onClick={onClose}
        >
          Done
        </button>
      }
    >
      <div className="background-modal">
        <div className={`background-status-pill is-${status.level}`}>
          <ShieldCheck size={16} aria-hidden />
          <span>{status.label}</span>
        </div>
        <p className="setting-hint">{status.summary}</p>

        {status.checks.length > 0 && (
          <ul className="background-check-list">
            {status.checks.map((check) => (
              <li key={check.id} className={`background-check-row is-${check.status}`}>
                <span className="background-check-icon" aria-hidden>
                  <CheckIcon status={check.status} />
                </span>
                <div className="background-check-copy">
                  <span className="setting-title">{check.label}</span>
                  <span className="setting-hint">{check.detail}</span>
                </div>
                {check.actionLabel && check.onAction && (
                  <button
                    type="button"
                    className="m3-button m3-button-outlined background-check-action"
                    onClick={() => void check.onAction?.()}
                  >
                    {check.actionLabel}
                  </button>
                )}
              </li>
            ))}
          </ul>
        )}

        {isAndroid && (
          <p className="setting-hint background-privacy-note">
            Some Android phones also require enabling Autostart for OpenDrop in
            the system battery or app settings. OpenDrop skips clipboard items
            marked sensitive by password managers.
          </p>
        )}

        <button
          type="button"
          className="m3-button m3-button-tonal background-refresh"
          onClick={status.refresh}
        >
          <RefreshCw size={15} aria-hidden />
          Refresh status
        </button>
      </div>
    </Modal>
  );
}
