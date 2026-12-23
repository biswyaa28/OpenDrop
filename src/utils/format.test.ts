import { describe, expect, it } from "vitest";
import { formatMbps, formatRate } from "./format";

describe("transfer speed formatting", () => {
  it("shows live speed in MB/s", () => {
    expect(formatMbps(0)).toBe("0 MB/s");
    expect(formatMbps(512 * 1024)).toBe("0.50 MB/s");
    expect(formatMbps(4.2 * 1024 * 1024)).toBe("4.2 MB/s");
    expect(formatMbps(64.2 * 1024 * 1024)).toBe("64 MB/s");
  });

  it("keeps the compact human rate for header telemetry", () => {
    expect(formatRate(4.2 * 1024 * 1024)).toBe("4.2 MB/s");
    expect(formatRate(512 * 1024)).toBe("512 KB/s");
  });
});
