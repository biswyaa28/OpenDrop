import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

/**
 * Direct `ip:port` addresses this device is reachable on, used to make pairing
 * QR codes dialable over a LAN or Personal Hotspot without discovery.
 *
 * Best effort: an empty list is normal before networking settles, and pairing
 * still works through relay/DNS/mDNS discovery in that case.
 *
 * The value is shared process-wide. The Receive tab and the pairing sheet both
 * mount this hook, and each used to install its own `focus`/`online` listeners
 * and issue its own IPC call.
 */

type Listener = (addrs: string[]) => void;

let cached: string[] = [];
let inFlight = false;
let installed = false;
const listeners = new Set<Listener>();

const onVisible = () => {
  if (document.visibilityState === "visible") load();
};

function publish(next: string[]) {
  cached = next;
  for (const listener of listeners) listener(next);
}

function load() {
  if (inFlight) return;
  inFlight = true;
  invoke<string[]>("get_local_addrs")
    .then(publish)
    .catch(() => {
      /* Discovery paths remain available; the QR simply omits hints. */
    })
    .finally(() => {
      inFlight = false;
    });
}

function install() {
  if (installed) return;
  installed = true;
  // The address set changes when Wi-Fi switches or the app returns to the
  // foreground, so a once-per-lifetime fetch bakes in a stale QR code.
  window.addEventListener("online", load);
  window.addEventListener("focus", load);
  document.addEventListener("visibilitychange", onVisible);
}

function uninstall() {
  if (!installed) return;
  installed = false;
  window.removeEventListener("online", load);
  window.removeEventListener("focus", load);
  document.removeEventListener("visibilitychange", onVisible);
}

export function useLocalAddrs(): string[] {
  const [addrs, setAddrs] = useState<string[]>(cached);

  useEffect(() => {
    listeners.add(setAddrs);
    install();
    load();
    return () => {
      listeners.delete(setAddrs);
      if (listeners.size === 0) uninstall();
    };
  }, []);

  return addrs;
}
