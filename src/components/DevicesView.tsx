import { useState } from "react";
import {
  Cable,
  MonitorSmartphone,
  Plus,
  Send,
  Trash2,
  Wifi,
} from "lucide-react";
import type { PeerDevice, QuickSharePeer } from "../types";
import { osLabel, shortEndpoint } from "../utils/format";
import type { Feedback } from "../utils/feedback";
import { useDirectAddresses } from "../utils/useDirectAddresses";
import DirectConnect from "./DirectConnect";
import OSIcon from "./ui/OSIcon";

interface DevicesViewProps {
  peers: PeerDevice[];
  /** Android Quick Share receivers found over mDNS; empty on mobile. */
  quickSharePeers: QuickSharePeer[];
  feedback: Feedback;
  onQuickShareSend: (peer: QuickSharePeer) => void;
  onPairNew: () => void;
  /** Pair a device that is already visible on this network. */
  onPairDiscovered: (peer: PeerDevice) => void;
  /** Dial a `host:port` when multicast discovery is blocked. */
  onConnectManual: (address: string) => Promise<PeerDevice>;
  onRemove: (peer: PeerDevice) => void;
  onOpenCheck?: () => void;
}

export default function DevicesView({
  peers,
  quickSharePeers,
  feedback,
  onQuickShareSend,
  onPairNew,
  onPairDiscovered,
  onConnectManual,
  onRemove,
  onOpenCheck,
}: DevicesViewProps) {
  // Unpairing is destructive and only needs a second tap, not a modal.
  const [confirming, setConfirming] = useState<string | null>(null);
  const direct = useDirectAddresses();
  const paired = peers.filter((peer) => peer.is_paired);
  const discovered = peers.filter((peer) => !peer.is_paired);
  // Quick Share targets have no pairing flow; they only support sending.
  const nearbyCount = discovered.length + quickSharePeers.length;

  return (
    <div className="view-stack devices-view">
      <section className="m3-card devices-card devices-paired">
        <div className="section-heading">
          <div className="heading-with-icon">
            <MonitorSmartphone size={18} aria-hidden />
            <h2>Devices</h2>
          </div>
          <div className="heading-actions">
            {onOpenCheck && (
              <button
                type="button"
                className="m3-button m3-button-tonal m3-button-small"
                onClick={() => {
                  feedback.tap();
                  onOpenCheck();
                }}
              >
                Connection check
              </button>
            )}
            <button
              type="button"
              className="m3-button m3-button-filled"
              onClick={() => {
                feedback.tap();
                onPairNew();
              }}
            >
              <Plus size={16} />
              Pair device
            </button>
          </div>
        </div>

        {paired.length === 0 ? (
          <div className="devices-empty">
            <MonitorSmartphone size={24} />
            <strong>No paired devices</strong>
            <button
              type="button"
              className="m3-button m3-button-tonal"
              onClick={() => {
                feedback.tap();
                onPairNew();
              }}
            >
              <Plus size={16} />
              Pair device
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

      <section className="m3-card devices-card devices-direct">
        <DirectConnect info={direct} onConnect={onConnectManual} />
      </section>

      {nearbyCount > 0 && (
        <section className="m3-card devices-card devices-nearby">
          <div className="section-heading">
            <div className="heading-with-icon">
              <Wifi size={18} aria-hidden />
              <h2>Found nearby</h2>
            </div>
            <span className="count-pill">{nearbyCount}</span>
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
                    {peer.source === "manual" ? (
                      <span className="reach-badge is-wan">
                        <Cable size={11} /> DIRECT
                      </span>
                    ) : (
                      <span className="reach-badge is-lan">
                        <Wifi size={11} /> LAN
                      </span>
                    )}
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

            {quickSharePeers.map((peer) => (
              <li
                key={`quickshare-${peer.endpoint_id}`}
                className="device-row is-muted"
              >
                <span className="device-avatar">
                  <OSIcon os={peer.os} size={19} />
                </span>
                <div className="device-copy">
                  <div className="device-name-row">
                    <strong>{peer.name}</strong>
                    <span className="mini-badge is-quickshare">Quick Share</span>
                  </div>
                  <span className="device-meta">
                    {osLabel(peer.os)} · {peer.device_type}
                  </span>
                </div>
                <button
                  type="button"
                  className="m3-button m3-button-outlined m3-button-small"
                  onClick={() => {
                    feedback.tap();
                    onQuickShareSend(peer);
                  }}
                  title={`Send to ${peer.name} with Quick Share`}
                >
                  <Send size={13} />
                  Send
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
