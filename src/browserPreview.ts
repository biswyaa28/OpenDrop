// Vite-only fixtures for reviewing the shared screens without a native engine.
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { AppSettings } from "./types";

const mobile = window.matchMedia("(max-width: 879px)").matches;
let settings: AppSettings = {
  device_name: mobile ? "Android phone" : "MacBook Air",
  theme: "paper", shape_style: "rounded", surface_style: "flat", mono_font: false,
  auto_accept_trusted: false, show_telemetry: false, sound_effects: false,
  haptics: true, download_dir: null, quick_share_enabled: false,
  receiving_paused: false, clipboard_sync: false, clipboard_history_persist: false,
  clipboard_history_ttl_hours: 24, notification_sync: false,
  muted_notification_apps: [], auto_updates: false, remind_updates: true,
};
const peers = [
  mobile ? ["MacBook Air", "macos"] : ["Pixel 9 Pro", "android"],
  ["iPad Air", "ios"], ["MacBook Pro", "macos"],
].map(([name, os], index) => ({
  name, os, endpoint_id: `preview-${index}`, is_paired: index < 2,
  is_nearby_lan: true, is_online: true, last_seen: Date.now(),
}));
const files = new Map<string, number>();
function pickFiles(directory: boolean) {
  return new Promise<string[]>((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    input.webkitdirectory = directory;
    input.oncancel = () => resolve([]);
    input.onchange = () => {
      const names = new Set<string>();
      for (const file of Array.from(input.files ?? [])) {
        const name = file.webkitRelativePath.split("/")[0] || file.name;
        files.set(name, (names.has(name) ? files.get(name)! : 0) + file.size);
        names.add(name);
      }
      resolve([...names]);
    };
    input.click();
  });
}

mockWindows("main");
mockIPC((cmd, payload) => {
  const args = payload as { settings: AppSettings; paths: string[]; options: { directory?: boolean } };
  switch (cmd) {
    case "get_identity": return { endpoint_id: "preview-only", device_name: settings.device_name, os: mobile ? "android" : "macos", ticket: "" };
    case "get_settings": return settings;
    case "update_settings": settings = args.settings; return settings;
    case "get_peers": return peers;
    case "get_storage_info": return null;
    case "get_direct_addresses": return { port: 0, default_port: 0, addresses: [] };
    case "get_quickshare_peers": case "get_transfer_history": case "get_phone_notifications":
    case "get_clipboard_history": case "get_local_addrs": return [];
    case "plugin:dialog|open": return pickFiles(!!args.options.directory);
    case "prepare_staged_paths": return args.paths.map(name => ({ name, path: name, size: files.get(name), isTempArchive: false }));
    case "measure_paths": return args.paths.map(name => ({ path: name, name, kind: files.has(name) ? "folder" : "file", size: files.get(name) ?? 0, complete: files.has(name) }));
    case "cleanup_staged_paths": return;
    default: throw new Error("This action requires the Android or macOS app.");
  }
}, { shouldMockEvents: true });
