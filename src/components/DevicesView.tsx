import { useState } from "react";
import { MonitorSmartphone, Plus, Trash2, Wifi } from "lucide-react";
import type { PeerDevice } from "../types";
import { osLabel, relativeTime, shortEndpoint } from "../utils/format";
import type { Feedback } from "../utils/feedback";
import OSIcon from "./ui/OSIcon";

interface DevicesViewProps {
  peers: PeerDevice[];
  feedback: Feedback;
  onPairNew: () => void;
  /** Pair a device that is already visible on this network. */
  onPairDiscovered: (peer: PeerDevice) => void;
  onRemove: (peer: PeerDevice) => void;
}

export default function DevicesView({
  peers,
  feedback,
  onPairNew,
  onPairDiscovered,
  onRemove,
}: DevicesViewProps) {
  // Unpairing is destructive and only needs a second tap, not a modal.
  const [confirming, setConfirming] = useState<string | null>(null);
  const paired = peers.filter((peer) => peer.is_paired);
  const discovered = peers.filter((peer) => !peer.is_paired);

  return (
    <div className="view-stack devices-view">
      <section className="m3-card devices-card">
        <div className="section-heading">
          <div>
            <span className="eyebrow">Trusted devices</span>
            <h1 className="view-title">Your devices</h1>
            <p className="section-caption">
              Paired devices can be reached over any network, not only this Wi-Fi.
            </p>
          </div>
          <button
            type="button"
            className="m3-button m3-button-filled"
            onClick={() => {
              feedback.tap();
              onPairNew();
            }}
          >
            <Plus size={16} />
            Pair New Device
          </button>
        </div>

        {paired.length === 0 ? (
          <div className="devices-empty">
            <MonitorSmartphone size={24} />
            <strong>No paired devices yet</strong>
            <p>
              Scan another device&apos;s Receive QR code, or paste its endpoint
              ID to create a trusted link.
            </p>
            <button
              type="button"
              className="m3-button m3-button-tonal"
              onClick={() => {
                feedback.tap();
                onPairNew();
              }}
            >
              <Plus size={16} />
              Pair your first device
            </button>
          </div>
        ) : (
          <ul className="device-list">
            {paired.map((peer) => (
              <li key={peer.endpoint_id} className="device-row">
                <span className="device-avatar">
                  <OSIcon os={peer.os} size={19} />
                </span>
                <div className="device-copy">
                  <div className="device-name-row">
                    <strong>{peer.name}</strong>
                    <span className={`reach-badge ${peer.is_nearby_lan ? "is-lan" : "is-wan"}`}>
                      {peer.is_nearby_lan ? (
                        <>
                          <Wifi size={11} /> LAN
                        </>
                      ) : (
                        <>WAN</>
                      )}
                    </span>
                  </div>
                  <span className="device-meta">
                    {osLabel(peer.os)} · <code>{shortEndpoint(peer.endpoint_id)}</code>
                  </span>
                  <span className="device-seen">
                    {peer.is_nearby_lan ? "Visible on this network" : "Saved for any network"} ·{" "}
                    {relativeTime(peer.last_seen)}
                  </span>
                </div>
                {confirming === peer.endpoint_id ? (
                  <span className="confirm-unpair">
                    <span className="confirm-unpair-label">Unpair?</span>
                    <button
                      type="button"
                      className="m3-text-button danger-text"
                      onClick={() => {
                        setConfirming(null);
                        feedback.tap();
                        onRemove(peer);
                      }}
                    >
                      Yes, unpair
                    </button>
                    <button
                      type="button"
                      className="m3-text-button"
                      onClick={() => {
                        setConfirming(null);
                        feedback.tap();
                      }}
                    >
                      Cancel
                    </button>
                  </span>
                ) : (
                  <button
                    type="button"
                    className="m3-text-button danger-text"
                    onClick={() => {
                      feedback.tap();
                      setConfirming(peer.endpoint_id);
                    }}
                    title={`Remove ${peer.name}`}
                  >
                    <Trash2 size={14} />
                    Remove
                  </button>
                )}
              </li>
            ))}
          </ul>
        )}
      </section>

      {discovered.length > 0 && (
        <section className="m3-card devices-card">
          <div className="section-heading">
            <div>
              <h2>Found Nearby</h2>
              <p className="section-caption">
                These devices are visible over mDNS but not paired yet.
              </p>
            </div>
            <span className="count-pill">{discovered.length}</span>
          </div>
          <ul className="device-list">
            {discovered.map((peer) => (
              <li key={peer.endpoint_id} className="device-row is-muted">
                <span className="device-avatar">
                  <OSIcon os={peer.os} size={19} />
                </span>
                <div className="device-copy">
                  <div className="device-name-row">
                    <strong>{peer.name}</strong>
                    <span className="reach-badge is-lan">
                      <Wifi size={11} /> LAN
                    </span>
                  </div>
                  <span className="device-meta">
                    {osLabel(peer.os)} · <code>{shortEndpoint(peer.endpoint_id)}</code>
                  </span>
                </div>
                <button
                  type="button"
                  className="m3-button m3-button-outlined m3-button-small"
                  onClick={() => {
                    feedback.tap();
                    onPairDiscovered(peer);
                  }}
                  title={`Pair with ${peer.name}`}
                >
                  Pair
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
