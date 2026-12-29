import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import SendView, { isPeerOffline } from "./SendView";
import type { PeerDevice } from "../types";

const feedback = { tap: () => undefined, success: () => undefined, error: () => undefined };

function peer(overrides: Partial<PeerDevice>): PeerDevice {
  return {
    endpoint_id: "peer-1",
    name: "Phone",
    os: "android",
    is_paired: true,
    is_nearby_lan: true,
    is_online: true,
    last_seen: 0,
    ...overrides,
  };
}

describe("SendView offline peers", () => {
  it("treats paired peers as offline only without LAN, manual or relay presence", () => {
    expect(
      isPeerOffline(peer({ is_paired: true, is_online: false, is_nearby_lan: false })),
    ).toBe(true);
    expect(
      isPeerOffline(peer({ is_paired: true, is_online: true, is_nearby_lan: false })),
    ).toBe(false);
    expect(
      isPeerOffline(peer({ is_paired: true, is_online: true, is_nearby_lan: true })),
    ).toBe(false);
    expect(
      isPeerOffline(peer({ is_paired: false, is_online: false, is_nearby_lan: false })),
    ).toBe(false);
  });

  it("shows an unreachable paired device as Offline with its card disabled", () => {
    const markup = renderToStaticMarkup(
      createElement(SendView, {
        peers: [
          peer({
            endpoint_id: "offline-peer",
            name: "Tablet",
            is_paired: true,
            is_nearby_lan: false,
            is_online: false,
          }),
          peer({
            endpoint_id: "online-peer",
            name: "Laptop",
            is_paired: true,
            is_nearby_lan: false,
            is_online: true,
          }),
        ],
        quickSharePeers: [],
        staged: [],
        totalSize: 0,
        measuring: false,
        busyPeerId: null,
        feedback,
        onAddPaths: () => undefined,
        onRemoveStaged: () => undefined,
        onClearStaged: () => undefined,
        onPeerTap: () => undefined,
        onQuickShareTap: () => undefined,
        onError: () => undefined,
      }),
    );

    expect(markup).toContain("Offline");
    expect(markup).toContain("peer-card is-offline");
    expect(markup).toContain('aria-disabled="true"');
    expect(markup).toMatch(/<button[^>]*class="peer-card is-offline"[^>]*disabled/);
    expect(markup).not.toMatch(/<button[^>]*class="peer-card "[^>]*disabled/);
    expect(markup).not.toContain("<h2>Send</h2>");
    expect(markup).toContain("<h2>Send to</h2>");
  });
});
