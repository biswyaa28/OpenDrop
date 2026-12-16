import { describe, expect, it } from "vitest";
import { androidDownloadUrl } from "./updater";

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
