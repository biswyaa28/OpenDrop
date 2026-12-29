import { describe, expect, it } from "vitest";
import {
  androidDownloadUrl,
  isUpdateReminderActive,
  parseUpdateReminder,
  REMIND_LATER_MS,
  UPDATE_ENDPOINTS,
} from "./updater";

const GITHUB =
  "https://github.com/biswyaa28/OpenDrop/releases/download/v0.4.0/OpenDrop-v0.4.0-android-arm64.apk";
const PAGES =
  "https://opendrop-downloads.pages.dev/v0.4.0/OpenDrop-v0.4.0-android-arm64.apk";

describe("androidDownloadUrl", () => {
  it("prefers the Cloudflare Pages mirror over the GitHub fallback", () => {
    expect(androidDownloadUrl({ url: GITHUB, cdn_url: PAGES }, "0.4.0")).toBe(
      PAGES,
    );
  });

  it("falls back to url for manifests without cdn_url", () => {
    expect(androidDownloadUrl({ url: GITHUB }, "0.4.0")).toBe(GITHUB);
  });

  it("ignores blank values and falls back to the GitHub release path", () => {
    expect(androidDownloadUrl({ url: "  ", cdn_url: "" }, "0.4.0")).toBe(
      GITHUB,
    );
    expect(androidDownloadUrl(undefined, "0.4.0")).toBe(GITHUB);
  });
});

describe("update manifest endpoints", () => {
  it("prefers the Cloudflare Pages mirror and keeps GitHub as a fallback", () => {
    expect(UPDATE_ENDPOINTS[0]).toBe(
      "https://opendrop-downloads.pages.dev/latest.json",
    );
    expect(UPDATE_ENDPOINTS[1]).toBe(
      "https://github.com/biswyaa28/OpenDrop/releases/latest/download/latest.json",
    );
  });
});

describe("update reminders", () => {
  it("snoozes the notification for one day", () => {
    expect(REMIND_LATER_MS).toBe(24 * 60 * 60 * 1000);
  });

  it("parses a stored reminder and rejects malformed payloads", () => {
    expect(
      parseUpdateReminder(JSON.stringify({ version: "0.4.0", until: 123 })),
    ).toEqual({ version: "0.4.0", until: 123 });
    expect(parseUpdateReminder(null)).toBeNull();
    expect(parseUpdateReminder("not json")).toBeNull();
    expect(parseUpdateReminder('{"version":"0.4.0"}')).toBeNull();
    expect(parseUpdateReminder('{"version":"","until":1}')).toBeNull();
    expect(parseUpdateReminder('{"version":"0.4.0","until":"later"}')).toBeNull();
  });

  it("keeps the banner hidden only for the same version before the deadline", () => {
    const reminder = { version: "0.4.0", until: 1_000 };
    expect(isUpdateReminderActive(reminder, "0.4.0", 999)).toBe(true);
    expect(isUpdateReminderActive(reminder, "0.4.0", 1_000)).toBe(false);
    expect(isUpdateReminderActive(reminder, "0.5.0", 999)).toBe(false);
    expect(isUpdateReminderActive(null, "0.4.0", 999)).toBe(false);
  });
});
