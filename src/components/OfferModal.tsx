import { useEffect, useState } from "react";
import {
  Check,
  File,
  Folder,
  HardDrive,
  Loader2,
  ShieldCheck,
  TriangleAlert,
  X,
} from "lucide-react";
import type { ConflictPolicy, StorageInfo, TransferOffer } from "../types";
import { formatBytes, itemSummary, osLabel } from "../utils/format";
import Modal from "./ui/Modal";

interface OfferModalProps {
  offer: TransferOffer;
  responding: boolean;
  storage?: StorageInfo | null;
  onAccept: (policy: ConflictPolicy) => void;
  onDecline: () => void;
}

const CONFLICT_OPTIONS: {
  id: ConflictPolicy;
  label: string;
  hint: string;
}[] = [
  {
    id: "replace",
    label: "Replace",
    hint: "Overwrite the existing files with the incoming copies.",
  },
  {
    id: "keep",
    label: "Keep",
    hint: "Keep the existing files and save the incoming copies with a suffix.",
  },
  {
    id: "skip",
    label: "Skip",
    hint: "Leave the existing files untouched and skip the clashing incoming files.",
  },
];

export default function OfferModal({
  offer,
  responding,
  storage,
  onAccept,
  onDecline,
}: OfferModalProps) {
  const conflicts = offer.conflicts ?? [];
  const [policy, setPolicy] = useState<ConflictPolicy | null>(
    conflicts.length > 0 ? null : "keep",
  );

  useEffect(() => {
    setPolicy(conflicts.length > 0 ? null : "keep");
  }, [offer.transfer_id, conflicts.length]);

  const totalFiles = offer.items.length;
  const folders = new Set(
    offer.items
      .filter((item) => item.relative_path.includes("/"))
      .map((item) => item.relative_path.split("/")[0]),
  ).size;
  const notEnoughSpace =
    Boolean(storage && storage.total_bytes > 0) &&
    offer.total_size > (storage?.available_bytes ?? 0);
  const selectedHint = CONFLICT_OPTIONS.find((option) => option.id === policy)?.hint;

  return (
    <Modal
      title="Incoming transfer"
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
            onClick={() => onAccept(policy ?? "keep")}
            disabled={responding || (conflicts.length > 0 && policy === null)}
          >
            {responding ? <Loader2 size={16} className="spin" /> : <Check size={16} />}
            Accept
          </button>
        </>
      }
    >
      <div className="offer-sender">
        <span className="offer-avatar" aria-hidden>
          {offer.sender_name.slice(0, 2).toUpperCase()}
        </span>
        <div>
          <strong>{offer.sender_name}</strong>
          <span>
            {osLabel(offer.sender_os)} · <span className="mono">{formatBytes(offer.total_size)}</span>
          </span>
        </div>
        <span className="offer-trust">
          <ShieldCheck size={13} />
          Encrypted QUIC
        </span>
      </div>

      {offer?.pin && (
        <div className="offer-pin" role="note">
          <span>Confirm this PIN on the sending device</span>
          <strong>{offer.pin}</strong>
        </div>
      )}

      <div className="offer-stats">
        <span>
          <strong>{itemSummary(totalFiles)}</strong>
          <small>in this offer</small>
        </span>
        {folders > 0 && (
          <span>
            <strong>{folders}</strong>
            <small>{folders === 1 ? "folder" : "folders"}</small>
          </span>
        )}
        <span>
          <strong className="mono">{formatBytes(offer.total_size)}</strong>
          <small>total size</small>
        </span>
      </div>

      {storage && (
        <p className={`offer-storage${notEnoughSpace ? " is-warning" : ""}`}>
          <HardDrive size={14} aria-hidden />
          <span>
            <span className="mono">{formatBytes(storage.available_bytes)}</span> available
            {storage.total_bytes > 0 && (
              <>
                {" "}
                · <span className="mono">{formatBytes(storage.used_bytes)}</span> used
              </>
            )}
          </span>
          {notEnoughSpace && <strong>May not fit</strong>}
        </p>
      )}

      {conflicts.length > 0 && (
        <div className="offer-conflicts">
          <div className="offer-conflicts-head">
            <TriangleAlert size={15} aria-hidden />
            <span>
              <strong>
                {conflicts.length} name {conflicts.length === 1 ? "clash" : "clashes"}
              </strong>{" "}
              in your download folder
            </span>
          </div>
          <ul className="offer-conflict-list" aria-label="Clashing files">
            {conflicts.map((name) => (
              <li key={name} title={name}>
                {name}
              </li>
            ))}
          </ul>
          <div
            className="offer-conflict-options"
            role="group"
            aria-label="How to handle name clashes"
          >
            {CONFLICT_OPTIONS.map((option) => (
              <button
                key={option.id}
                type="button"
                className={`m3-button m3-button-outlined offer-conflict-option${
                  policy === option.id ? " is-selected" : ""
                }`}
                aria-pressed={policy === option.id}
                onClick={() => setPolicy(option.id)}
                disabled={responding}
              >
                {option.label}
              </button>
            ))}
          </div>
          <p className="offer-conflict-hint">
            {selectedHint ?? "Choose Replace, Keep or Skip before accepting."}
          </p>
        </div>
      )}

      <div className="offer-list" role="list" aria-label="Offered files">
        {offer.items.map((item, index) => {
          const isFolder = item.relative_path.includes("/");
          return (
            <div className="offer-item" role="listitem" key={`${item.relative_path}-${index}`}>
              <span className="offer-item-icon" aria-hidden>
                {isFolder ? <Folder size={15} /> : <File size={15} />}
              </span>
              <span className="offer-item-name" title={item.relative_path}>
                {item.relative_path}
              </span>
              <span className="offer-item-size mono">{formatBytes(item.size)}</span>
            </div>
          );
        })}
      </div>
    </Modal>
  );
}
