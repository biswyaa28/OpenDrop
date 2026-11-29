import { useEffect, useState } from "react";
import { Check, Loader2, ShieldCheck, X } from "lucide-react";
import type { PairRequestEvent } from "../types";
import { osLabel } from "../utils/format";
import Modal from "./ui/Modal";

/** Matches `PAIR_CONFIRM_TIMEOUT` in the engine. */
const EXPIRY_SECONDS = 60;

interface PairRequestModalProps {
  request: PairRequestEvent;
  responding: boolean;
  onApprove: () => void;
  onDecline: () => void;
}

/**
 * Mutual-approval pairing sheet. Nothing is trusted until the user approves,
 * and the 4-digit code must match the one shown on the other device.
 */
export default function PairRequestModal({
  request,
  responding,
  onApprove,
  onDecline,
}: PairRequestModalProps) {
  const shortId = `${request.endpoint_id.slice(0, 8)}…${request.endpoint_id.slice(-6)}`;
  const digits = request.sas_code.split("");
  // The engine refuses an answer after 60 s; showing the window prevents the
  // "I approved it and nothing happened" case.
  const [remaining, setRemaining] = useState(EXPIRY_SECONDS);

  useEffect(() => {
    setRemaining(EXPIRY_SECONDS);
    const timer = window.setInterval(() => {
      setRemaining((value) => (value > 0 ? value - 1 : 0));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [request.request_id]);

  return (
    <Modal
      title="Pairing request"
      subtitle="Compare the code with the other device before you approve."
      variant="sheet"
      onClose={() => {
        if (!responding) onDecline();
      }}
      footer={
        <>
          <button
            type="button"
            className="m3-button m3-button-outlined"
            onClick={onDecline}
            disabled={responding}
          >
            <X size={16} />
            Decline
          </button>
          <button
            type="button"
            className="m3-button m3-button-filled"
            onClick={onApprove}
            disabled={responding}
          >
            {responding ? (
              <Loader2 size={16} className="spin" />
            ) : (
              <Check size={16} />
            )}
            Approve &amp; Pair
          </button>
        </>
      }
    >
      <div className="offer-sender">
        <span className="offer-avatar" aria-hidden>
          {request.name.slice(0, 2).toUpperCase()}
        </span>
        <div>
          <strong>{request.name}</strong>
          <span>
            {osLabel(request.os)} · {shortId}
          </span>
        </div>
        <span className="offer-trust">
          <ShieldCheck size={13} />
          Direct
        </span>
      </div>

      <div className="sas-panel" role="status" aria-live="polite">
        <span className="eyebrow">
          Confirm this code matches the other device
        </span>
        <div
          className="sas-code"
          aria-label={`Verification code ${digits.join(" ")}`}
        >
          {digits.map((digit, index) => (
            <span key={index}>{digit}</span>
          ))}
        </div>
        <span
          className={`sas-expiry ${remaining === 0 ? "is-expired" : ""}`}
          aria-live="polite"
        >
          {remaining > 0
            ? `Expires in ${remaining}s`
            : "Expired — decline to dismiss"}
        </span>
      </div>

      <p className="offer-note">
        Approving trusts this device for future transfers on any network. Only
        approve if the digits match and you recognize the device.
      </p>
    </Modal>
  );
}
