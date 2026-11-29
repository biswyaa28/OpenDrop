import { Check, File, Folder, Loader2, ShieldCheck, X } from "lucide-react";
import type { TransferOffer } from "../types";
import { formatBytes, itemSummary, osLabel } from "../utils/format";
import Modal from "./ui/Modal";

interface OfferModalProps {
  offer: TransferOffer;
  responding: boolean;
  onAccept: () => void;
  onDecline: () => void;
}

export default function OfferModal({
  offer,
  responding,
  onAccept,
  onDecline,
}: OfferModalProps) {
  const totalFiles = offer.items.length;
  const folders = new Set(
    offer.items
      .filter((item) => item.relative_path.includes("/"))
      .map((item) => item.relative_path.split("/")[0]),
  ).size;

  return (
    <Modal
      title="Incoming transfer"
      subtitle="Review the offer before anything is written to disk."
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
            onClick={onAccept}
            disabled={responding}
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
            {osLabel(offer.sender_os)} · {formatBytes(offer.total_size)}
          </span>
        </div>
        <span className="offer-trust">
          <ShieldCheck size={13} />
          Encrypted QUIC
        </span>
      </div>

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
          <strong>{formatBytes(offer.total_size)}</strong>
          <small>total size</small>
        </span>
      </div>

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
              <span className="offer-item-size">{formatBytes(item.size)}</span>
            </div>
          );
        })}
      </div>

      <p className="offer-note">
        Files are saved to your configured download folder. OpenDrop verifies
        every byte with BLAKE3 before reporting completion.
      </p>
    </Modal>
  );
}
