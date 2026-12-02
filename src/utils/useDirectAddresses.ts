import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { DirectInfo } from "../types";

/**
 * LAN/Tailscale addresses this device is reachable on plus the live probe port.
 *
 * Shared process-wide like `useLocalAddrs`: Devices and the pairing sheet can
 * both mount it without issuing duplicate IPC calls or installing duplicate
 * focus listeners. Best effort — `null` until the first successful fetch.
 */

type Listener = (info: DirectInfo) => void;

let cached: DirectInfo | null = null;
let inFlight = false;
let installed = false;
const listeners = new Set<Listener>();

const onVisible = () => {
  if (document.visibilityState === "visible") load();
};

function publish(next: DirectInfo) {
  cached = next;
  for (const listener of listeners) listener(next);
}

function load() {
  if (inFlight) return;
  inFlight = true;
  invoke<DirectInfo>("get_direct_addresses")
    .then(publish)
    .catch(() => {
      /* The peer still works over mDNS; the panel simply stays empty. */
    })
    .finally(() => {
      inFlight = false;
    });
}

function install() {
  if (installed) return;
  installed = true;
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

export function useDirectAddresses(): DirectInfo | null {
  const [info, setInfo] = useState<DirectInfo | null>(cached);

  useEffect(() => {
    listeners.add(setInfo);
    install();
    load();
    return () => {
      listeners.delete(setInfo);
      if (listeners.size === 0) uninstall();
    };
  }, []);

  return info;
}
