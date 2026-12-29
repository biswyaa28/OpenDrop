/** Shared IPC and view-model types. Field names mirror the Rust structs. */

/**
 * Who receives an automatic live-clipboard capture.
 *
 * `paired` is the default and matches OpenDrop's trust boundary; `all` also
 * includes OpenDrop peers currently visible on the local network.
 */
export type ClipboardSyncScope = "paired" | "all";

export interface Identity {
  endpoint_id: string;
  device_name: string;
  os: string;
  ticket: string;
}

export interface AppSettings {
  device_name: string;
  theme: string;
  shape_style: string;
  surface_style: string;
  mono_font: boolean;
  auto_accept_trusted: boolean;
  show_telemetry: boolean;
  sound_effects: boolean;
  haptics: boolean;
  download_dir: string | null;
  quick_share_enabled: boolean;
  /** Decline incoming file offers without showing the approval sheet. */
  receiving_paused: boolean;
  /** Mirror the OS clipboard across paired devices, including automatic
   * capture while the app is in the foreground. Single switch: it gates both
   * the inbound write path and the outbound watcher. */
  clipboard_sync: boolean;
  /** Keep recent synced clips on disk so the Clipboard view survives restarts. */
  clipboard_history_persist: boolean;
  /** Hours a remembered clip stays available; `0` never expires. */
  clipboard_history_ttl_hours: number;
  /** Mirror Android notifications onto paired desktops. */
  notification_sync: boolean;
  /** Android package names whose notifications are never mirrored. */
  muted_notification_apps: string[];
  /** Install newer releases automatically; applies after the next restart. */
  auto_updates: boolean;
  /** Pop the update notification when a newer release is available. */
  remind_updates: boolean;
}

export interface PeerDevice {
  endpoint_id: string;
  name: string;
  os: string;
  is_paired: boolean;
  is_nearby_lan: boolean;
  /** Reachable now over LAN/manual discovery or a recent relay presence probe. */
  is_online: boolean;
  last_seen: number;
  /** How the peer was found: `lan`, `manual`, `paired`, or empty for older records. */
  source?: string;
}

/** One address another device can dial without mDNS. */
export interface DirectAddress {
  /** Ready-to-copy `ip:port`. */
  address: string;
  ip: string;
  port: number;
  kind: "lan" | "tailscale";
}

/** Payload of `get_direct_addresses`; drives the Connect by IP panel. */
export interface DirectInfo {
  port: number;
  /** Port assumed when the user types a bare IP. */
  default_port: number;
  addresses: DirectAddress[];
}

export type ConnectionCheckStatus = "ok" | "warn" | "fail";

/** One diagnostic row returned by `get_connection_check`. */
export interface ConnectionCheckItem {
  id: string;
  title: string;
  status: ConnectionCheckStatus;
  detail: string;
  fix: string | null;
}

/** Payload of `get_connection_check`; drives the Connection check screen. */
export interface ConnectionCheckReport {
  generated_at: number;
  device_name: string;
  os: string;
  endpoint_id: string;
  quic_port: number;
  beacon_port: number;
  probe_port: number;
  default_probe_port: number;
  mdns_active: boolean;
  beacon_active: boolean;
  addresses: DirectAddress[];
  nearby_peers: number;
  paired_peers: number;
  receiving_paused: boolean;
  checks: ConnectionCheckItem[];
}

/** An Android Quick Share receiver found over mDNS. */
export interface QuickSharePeer {
  endpoint_id: string;
  name: string;
  os: string;
  address: string;
  port: number;
  device_type: string;
  kind: "quickshare";
  last_seen: number;
}

/** One path returned by `prepare_staged_paths`. */
export interface PreparedStagedPath {
  path: string;
  name: string;
  size: number;
  isTempArchive: boolean;
}

/** One path measured by the native staging helper. */
export interface MeasuredStagedPath {
  path: string;
  name: string;
  kind: StagedKind;
  size: number;
  complete: boolean;
}

/** Payload of the `outbound-pin` event. */
export interface OutboundPinEvent {
  transfer_id: string;
  peer_name: string;
  pin: string;
}

export interface TransferItem {
  relative_path: string;
  size: number;
}

export interface TransferOffer {
  transfer_id: string;
  sender_id: string;
  sender_name: string;
  sender_os: string;
  items: TransferItem[];
  total_size: number;
  ticket: string;
  /** Four-digit Quick Share PIN; absent for OpenDrop's own P2P offers. */
  pin?: string | null;
  /** Offered paths that already exist in the download folder. */
  conflicts?: string[];
}

export type ConflictPolicy = "keep" | "replace" | "skip";

export interface StorageInfo {
  path: string;
  total_bytes: number;
  used_bytes: number;
  available_bytes: number;
  /** Leftover `.opendrop.part` and `.opendrop-*.meta` files. */
  partial_files: number;
  partial_bytes: number;
}

export interface PartialCleanup {
  files: number;
  bytes: number;
}

export type TransferStatus =
  | "preparing"
  | "offering"
  | "transferring"
  | "reconnecting"
  | "completed"
  | "declined"
  | "failed"
  | "cancelled";

export interface TransferProgressEvent {
  transfer_id: string;
  direction: "send" | "receive";
  /** Device on the other end; empty for Quick Share until an offer exists. */
  peer_name?: string;
  /** Number of files/folders carried; `0` while still preparing. */
  item_count?: number;
  file_name: string;
  bytes_transferred: number;
  total_bytes: number;
  speed_bps: number;
  connection_type: "direct" | "relay" | "connecting" | "unknown";
  status: TransferStatus;
  error: string | null;
}

export interface TransferRecord {
  transfer_id: string;
  direction: "send" | "receive";
  peer_name: string;
  items: TransferItem[];
  total_size: number;
  saved_path: string | null;
  /**
   * Top-level paths a receive wrote (the file, or the folder(s) it created), so
   * the Android mirror copies only this transfer. Missing on older records.
   */
  saved_paths?: string[];
  status: "completed" | "declined" | "failed" | "cancelled";
  timestamp: number;
}

/** An inbound pairing request awaiting explicit approval on this device. */
export interface PairRequestEvent {
  request_id: string;
  endpoint_id: string;
  name: string;
  os: string;
  /** 4-digit code derived from both endpoint ids; must match the other device. */
  sas_code: string;
}

/** The initiating side's view while the remote device decides. */
export interface PairPendingEvent {
  endpoint_id: string;
  sas_code: string;
}

/** One notification mirrored from a paired Android phone. */
export interface PhoneNotification {
  /** Stable Android notification key; an update replaces the earlier post. */
  id: string;
  package_name: string;
  app_name: string;
  title: string;
  text: string;
  /** Unix epoch milliseconds. */
  timestamp: number;
  dismissed: boolean;
}

/** Payload of the `clipboard-synced` event. */
export interface ClipboardSyncedEvent {
  text: string;
  origin_id: string;
  timestamp: number;
}

export type StagedKind = "file" | "folder";

export interface StagedItem {
  path: string;
  name: string;
  kind: StagedKind;
  /** Known size in bytes; `null` while measuring or when unavailable. */
  size: number | null;
  /** False when a folder scan hit its safety cap. */
  complete: boolean;
  /** True when this item is a temporary ZIP made for a staged folder. */
  isTempArchive?: boolean;
}

export type TabId =
  | "transfer"
  | "activity"
  | "clipboard"
  | "devices"
  | "settings";

export type ClipboardDirection = "sent" | "received";

/** One recently synced clipboard value, as shown in the Clipboard view. */
export interface ClipboardEntry {
  id: string;
  text: string;
  direction: ClipboardDirection;
  /** Authenticated peer endpoint id, when the clip crossed the network. */
  peer_id: string | null;
  timestamp: number;
}

export interface ToastMessage {
  id: number;
  title: string;
  detail?: string;
  tone: "neutral" | "success" | "danger";
}
