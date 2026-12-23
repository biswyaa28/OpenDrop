import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import TransferBanner from "./TransferBanner";
import type { TransferProgressEvent } from "../types";

function transfer(
  overrides: Partial<TransferProgressEvent> = {},
): TransferProgressEvent {
  return {
    transfer_id: "transfer-1",
    direction: "receive",
    peer_name: "Phone",
    item_count: 1,
    file_name: "big.iso",
    bytes_transferred: 512 * 1024 * 1024,
    total_bytes: 1024 * 1024 * 1024,
    speed_bps: 64 * 1024 * 1024,
    connection_type: "direct",
    status: "transferring",
    error: null,
    ...overrides,
  };
}

describe("TransferBanner", () => {
  it("shows the route type and live speed in MB/s", () => {
    const direct = renderToStaticMarkup(
      createElement(TransferBanner, { transfer: transfer() }),
    );
    expect(direct).toContain("transfer-route is-direct");
    expect(direct).toContain("Direct");
    expect(direct).toContain("64 MB/s");

    const relay = renderToStaticMarkup(
      createElement(TransferBanner, {
        transfer: transfer({ connection_type: "relay", speed_bps: 512 * 1024 }),
      }),
    );
    expect(relay).toContain("transfer-route is-relay");
    expect(relay).toContain("Relay");
    expect(relay).toContain("0.50 MB/s");
  });
});
