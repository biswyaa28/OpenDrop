import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./index.css";

/**
 * Tailwind v4's output targets a modern engine (`oklch`, `@property`,
 * `color-mix`). An Android device whose System WebView was never updated parses
 * the bundle but renders an unstyled or empty page, with nothing to tell the
 * user why. Detect that once, up front, and say what to do instead.
 */
function supportsModernCss(): boolean {
  if (typeof CSS === "undefined" || typeof CSS.supports !== "function") {
    return false;
  }
  // oklch() is the newest colour space the sheet depends on; every browser
  // that understands it also understands @property and color-mix().
  return CSS.supports("color", "oklch(0.6 0.1 200)");
}

function UnsupportedWebView() {
  return (
    <div
      style={{
        minHeight: "100vh",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        padding: "32px",
        margin: 0,
        background: "#F4F3EF",
        color: "#141413",
        fontFamily: '"Geist", system-ui, sans-serif',
      }}
    >
      <div style={{ maxWidth: "34rem" }}>
        <p
          style={{
            fontSize: "13px",
            margin: "0 0 12px",
          }}
        >
          OpenDrop
        </p>
        <h1 style={{ fontSize: "1.5rem", margin: "0 0 12px", lineHeight: 1.2 }}>
          This WebView is too old
        </h1>
        <p style={{ fontSize: "0.95rem", lineHeight: 1.6, margin: 0 }}>
          OpenDrop needs a browser engine that understands modern CSS. Update
          Android System WebView (or Chrome) from the Play Store, then reopen
          OpenDrop.
        </p>
      </div>
    </div>
  );
}

function render() {
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      {supportsModernCss() ? <App /> : <UnsupportedWebView />}
    </React.StrictMode>,
  );
}

if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
  if (new URLSearchParams(location.search).has("app")) {
    void import("./browserPreview").then(render);
  } else {
    location.replace(`./website/${location.hash}`);
  }
} else {
  render();
}
