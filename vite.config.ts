import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
// @ts-expect-error type error without @types/node package
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [react(), tailwindcss()],

  // Relative asset URLs so the bundle also resolves under Tauri's
  // https://tauri.localhost/ origin on Android.
  base: "./",
  build: {
    // Tailwind v4 emits oklch()/@property/color-mix(), which needs a modern
    // engine, so lowering cssTarget would only produce CSS that lies about its
    // support. Android keeps System WebView updatable through Play; a device
    // that never received an update is caught at runtime by the capability
    // check in main.tsx, which shows an explanation instead of a blank window.
    target: "es2020",
    cssTarget: "chrome90",
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    // Allow the sandbox preview host (and TAURI_DEV_HOST) through Vite's
    // dev-server Host header check so the app can be previewed in a browser.
    allowedHosts: true,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
