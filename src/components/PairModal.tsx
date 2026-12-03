import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import jsQR from "jsqr";
import { QRCodeSVG } from "qrcode.react";
import {
  Camera,
  CameraOff,
  Check,
  Copy,
  ImagePlus,
  Loader2,
  RefreshCw,
} from "lucide-react";
import type { Identity, PeerDevice } from "../types";
import { parsePairingInput, pairingUri, type PairingInput } from "../utils/pairing";
import { useLocalAddrs } from "../utils/useLocalAddrs";
import { useDirectAddresses } from "../utils/useDirectAddresses";
import { osLabel, humanizeError } from "../utils/format";
import { qrPalette } from "../themes";
import type { Feedback } from "../utils/feedback";
import DirectConnect from "./DirectConnect";
import Modal from "./ui/Modal";
import SegmentedControl from "./ui/SegmentedControl";

interface PairModalProps {
  feedback: Feedback;
  /** This device's identity; the QR code encodes it. */
  identity: Identity | null;
  /** Active theme id, resolved to literal QR colors. */
  theme: string;
  /** Short authentication string from `outgoing-pair-pending`, if any. */
  sasCode: string | null;
  /** SAS of an inbound pairing request, shown while another device scans us. */
  incomingSas: string | null;
  /** A device picked from "Found Nearby": prefill its ID and open Paste. */
  prefill?: { endpointId: string; name?: string } | null;
  onClose: () => void;
  onPaired: (peer: PeerDevice, nickname?: string) => void;
  /** Dial an address when mDNS is unavailable; resolves to the connected peer. */
  onManualConnect: (address: string) => Promise<PeerDevice>;
}

type ScanState = "idle" | "starting" | "scanning" | "pairing" | "error";

const MODES = [
  { id: "show", label: "Show My QR" },
  { id: "scan", label: "Scan QR" },
  { id: "paste", label: "Paste Code / ID" },
  { id: "manual", label: "IP / Tailscale" },
];

/**
 * A MacBook shows its code so a phone can scan it; a phone opens the camera
 * because it is usually the device being pointed at the other screen.
 */
function defaultMode(identity: Identity | null): string {
  const os = identity?.os ?? "";
  return os === "android" || os === "ios" ? "scan" : "show";
}

function cameraMessage(error: unknown): string {
  const name =
    error && typeof error === "object" && "name" in error
      ? String((error as { name: unknown }).name)
      : "";
  if (name === "NotAllowedError" || name === "SecurityError") {
    return "Camera permission was denied. Allow camera access in your system settings, or paste the pairing code instead.";
  }
  if (name === "NotFoundError" || name === "OverconstrainedError") {
    return "No camera is available on this device. Paste the pairing code instead.";
  }
  if (name === "NotReadableError") {
    return "The camera is busy in another app. Close it and try again, or paste the pairing code.";
  }
  return "The camera could not be started. Paste the pairing code instead, or check your camera permissions.";
}

export default function PairModal({
  feedback,
  identity,
  theme,
  sasCode,
  incomingSas,
  prefill,
  onClose,
  onPaired,
  onManualConnect,
}: PairModalProps) {
  const [mode, setMode] = useState(() =>
    prefill ? "paste" : defaultMode(identity),
  );
  const [code, setCode] = useState(prefill?.endpointId ?? "");
  const [nickname, setNickname] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [scanState, setScanState] = useState<ScanState>("idle");
  const [scanError, setScanError] = useState<string | null>(null);
  /** Network/pairing failure, shown in its own banner instead of the viewfinder. */
  const [pairError, setPairError] = useState<string | null>(null);
  /** A QR was decoded, so the camera is closed and the scan view must not return. */
  const [scanned, setScanned] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [copied, setCopied] = useState(false);
  /** Decoding a screenshot, kept separate from the live camera state. */
  const [importing, setImporting] = useState(false);
  const [importError, setImportError] = useState<string | null>(null);

  const localAddrs = useLocalAddrs();
  const direct = useDirectAddresses();

  const videoRef = useRef<HTMLVideoElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const imageInputRef = useRef<HTMLInputElement | null>(null);
  const streamRef = useRef<MediaStream | null>(null);
  const frameRef = useRef<number | null>(null);
  const handledRef = useRef(false);
  const copyTimer = useRef<number | null>(null);
  const lastAttempt = useRef<{
    endpointId: string;
    alias?: string;
    addrs?: string[];
    nickname?: string;
  } | null>(null);

  const stopCamera = useCallback(() => {
    if (frameRef.current !== null) {
      cancelAnimationFrame(frameRef.current);
      frameRef.current = null;
    }
    const video = videoRef.current;
    const stream = streamRef.current;
    streamRef.current = null;
    if (video) {
      // Detach first: stopping a track ends the stream, and an `onended`
      // handler firing now would be reported as a lost camera mid-pairing.
      video.onended = null;
      video.srcObject = null;
    }
    if (stream) {
      for (const track of stream.getTracks()) {
        track.onended = null;
        track.stop();
      }
    }
  }, []);

  useEffect(() => {
    return () => {
      if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
    };
  }, []);

  const pairEndpoint = useCallback(
    async (
      endpointId: string,
      alias?: string,
      addrs?: string[],
      nickname?: string,
    ) => {
      setPending(true);
      setError(null);
      setPairError(null);
      lastAttempt.current = { endpointId, alias, addrs, nickname };
      try {
        const peer = await invoke<PeerDevice>("pair_with_peer", {
          endpoint_id: endpointId,
          addrs: addrs ?? [],
          nickname: nickname?.trim() || undefined,
        });
        feedback.success();
        onPaired(peer, alias);
      } catch (err) {
        // A network failure is not a camera problem: keep it out of the
        // viewfinder and offer a retry that reuses the same target.
        setPairError(humanizeError(String(err)));
        feedback.error();
      } finally {
        setPending(false);
      }
    },
    [feedback, onPaired],
  );

  const retryPairing = useCallback(() => {
    const last = lastAttempt.current;
    if (!last) return;
    void pairEndpoint(last.endpointId, last.alias, last.addrs, last.nickname);
  }, [pairEndpoint]);

  /**
   * Decode a QR screenshot. Mobile galleries hold 2340x1080 captures, where a
   * whole-screen QR is tiny; scaling the longest edge down to 1400 keeps the
   * modules crisp enough for jsQR while staying fast on a phone.
   */
  const importQrImage = useCallback(
    async (file: File) => {
      setImporting(true);
      setImportError(null);
      try {
        const url = URL.createObjectURL(file);
        let bitmap: HTMLImageElement;
        try {
          bitmap = await new Promise<HTMLImageElement>((resolve, reject) => {
            const image = new Image();
            image.onload = () => resolve(image);
            image.onerror = () =>
              reject(new Error("That image could not be read."));
            image.src = url;
          });
        } finally {
          URL.revokeObjectURL(url);
        }

        const longestEdge = Math.max(bitmap.naturalWidth, bitmap.naturalHeight);
        const scale = longestEdge > 1400 ? 1400 / longestEdge : 1;
        const canvas = document.createElement("canvas");
        canvas.width = Math.max(1, Math.round(bitmap.naturalWidth * scale));
        canvas.height = Math.max(1, Math.round(bitmap.naturalHeight * scale));

        const context = canvas.getContext("2d", { willReadFrequently: true });
        if (!context) throw new Error("Canvas 2D context unavailable");
        context.imageSmoothingEnabled = true;
        context.imageSmoothingQuality = "high";
        context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);

        const image = context.getImageData(0, 0, canvas.width, canvas.height);
        const result = jsQR(image.data, image.width, image.height, {
          // Screenshots can be captured in dark mode, where the QR is inverted.
          inversionAttempts: "attemptBoth",
        });
        if (!result) {
          throw new Error(
            "No QR code was found in that image. Try a clearer screenshot or crop around the code.",
          );
        }

        let parsed: PairingInput;
        try {
          parsed = parsePairingInput(result.data);
        } catch {
          throw new Error(
            "That image contains a QR code, but it is not a OpenDrop pairing code.",
          );
        }

        handledRef.current = true;
        setScanned(true);
        setScanState("pairing");
        stopCamera();
        void pairEndpoint(parsed.endpointId, parsed.name, parsed.addrs);
      } catch (err) {
        setImportError(
          err instanceof Error && err.message
            ? err.message
            : "That image could not be decoded.",
        );
        feedback.error();
      } finally {
        setImporting(false);
      }
    },
    [feedback, pairEndpoint, stopCamera],
  );

  useEffect(() => {
    if (mode !== "scan") return;
    let cancelled = false;
    let raf = 0;
    handledRef.current = false;
    setScanError(null);
    setPairError(null);
    setScanned(false);
    setScanState("starting");

    async function start() {
      if (!navigator.mediaDevices?.getUserMedia) {
        setScanState("error");
        setScanError(
          "Camera access is unavailable in this webview. Paste the pairing code instead.",
        );
        return;
      }

      try {
        const stream = await navigator.mediaDevices.getUserMedia({
          video: { facingMode: "environment" },
          audio: false,
        });
        if (cancelled) {
          for (const track of stream.getTracks()) track.stop();
          return;
        }
        streamRef.current = stream;
        const video = videoRef.current;
        const canvas = canvasRef.current;
        if (!video || !canvas) return;

        video.srcObject = stream;
        await video.play();
        setScanState("scanning");

        const context = canvas.getContext("2d", { willReadFrequently: true });
        if (!context) throw new Error("Canvas 2D context unavailable");

        const tick = () => {
          if (cancelled || handledRef.current) return;
          if (
            video.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA &&
            video.videoWidth > 0 &&
            video.videoHeight > 0
          ) {
            const scale = Math.min(1, 640 / video.videoWidth);
            canvas.width = Math.max(1, Math.round(video.videoWidth * scale));
            canvas.height = Math.max(1, Math.round(video.videoHeight * scale));
            context.drawImage(video, 0, 0, canvas.width, canvas.height);
            const image = context.getImageData(0, 0, canvas.width, canvas.height);
            const result = jsQR(image.data, image.width, image.height, {
              inversionAttempts: "dontInvert",
            });
            if (result) {
              try {
                const parsed = parsePairingInput(result.data);
                handledRef.current = true;
                // Close the camera before dialing. The stream is ended once,
                // with its handlers detached, so nothing reports the stop as a
                // lost camera while the SAS panel is on screen.
                setScanned(true);
                setScanState("pairing");
                stopCamera();
                void pairEndpoint(parsed.endpointId, parsed.name, parsed.addrs);
                return;
              } catch {
                handledRef.current = true;
                stopCamera();
                setScanState("error");
                setScanError(
                  "That QR code is not a OpenDrop pairing code. Open the other device's Pair modal and try again.",
                );
                return;
              }
            }
          }
          raf = requestAnimationFrame(tick);
        };
        raf = requestAnimationFrame(tick);
      } catch (err) {
        if (cancelled) return;
        stopCamera();
        setScanState("error");
        setScanError(cameraMessage(err));
      }
    }

    void start();

    return () => {
      cancelled = true;
      cancelAnimationFrame(raf);
      handledRef.current = true;
      stopCamera();
    };
  }, [mode, attempt, pairEndpoint, stopCamera]);

  useEffect(() => {
    if (mode !== "scan") {
      stopCamera();
      setScanState("idle");
      setScanned(false);
      setPairError(null);
      setImportError(null);
    }
  }, [mode, stopCamera]);

  async function copyEndpointId() {
    if (!identity) return;
    try {
      await navigator.clipboard.writeText(identity.endpoint_id);
      setCopied(true);
      feedback.success();
      if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => setCopied(false), 1800);
    } catch (err) {
      setError(`Could not copy the endpoint ID: ${String(err)}`);
      feedback.error();
    }
  }

  async function submitPaste(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setError(null);
    let parsed: PairingInput;
    try {
      parsed = parsePairingInput(code);
    } catch (err) {
      setError(String(err));
      feedback.error();
      return;
    }
    setPending(true);
    try {
      const peer = await invoke<PeerDevice>("pair_with_peer", {
        endpoint_id: parsed.endpointId,
        addrs: parsed.addrs ?? [],
        nickname: nickname.trim() || undefined,
      });
      feedback.success();
      onPaired(peer, nickname.trim() || undefined);
    } catch (err) {
      setError(humanizeError(String(err)));
      feedback.error();
    } finally {
      setPending(false);
    }
  }

  // While showing our QR, the other device is the initiator, so the code to
  // compare arrives with its inbound pair request rather than our own call.
  const activeSas = mode === "show" ? (incomingSas ?? sasCode) : sasCode;
  /** Waiting for the other human to approve the code: no live preview needed. */
  const awaitingApproval = pending && Boolean(activeSas);
  const qr = qrPalette(theme);
  const uri = identity
    ? pairingUri(identity.endpoint_id, identity.device_name, identity.os, localAddrs)
    : "";

  return (
    <Modal
      title="Pair Device"
      variant="sheet"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="m3-button m3-button-text" onClick={onClose}>
            {mode === "show" ? "Close" : "Cancel"}
          </button>
          {mode === "paste" ? (
            <button
              type="submit"
              form="pair-form"
              className="m3-button m3-button-filled"
              disabled={pending || !code.trim()}
            >
              {pending ? <Loader2 size={16} className="spin" /> : <Check size={16} />}
              Pair Device
            </button>
          ) : mode === "scan" && scanState === "error" ? (
            <button
              type="button"
              className="m3-button m3-button-filled"
              onClick={() => {
                setAttempt((value) => value + 1);
              }}
            >
              <Camera size={16} />
              Try Again
            </button>
          ) : null}
        </>
      }
    >
      {activeSas && !pairError && (
        <div className="sas-panel" role="status" aria-live="polite">
          <span className="eyebrow">Verify code</span>
          <div
            className="sas-code"
            aria-label={`Verification code ${activeSas.split("").join(" ")}`}
          >
            {activeSas.split("").map((digit, index) => (
              <span key={index}>{digit}</span>
            ))}
          </div>
        </div>
      )}

      <SegmentedControl
        options={MODES}
        value={mode}
        onChange={(next) => {
          setError(null);
          setScanError(null);
          setImportError(null);
          setMode(next);
        }}
        ariaLabel="Pairing method"
      />

      {mode === "show" ? (
        <div className="pair-show-panel">
          <div className="qr-frame" aria-label="Your OpenDrop pairing QR code">
            {identity ? (
              <QRCodeSVG
                value={uri}
                size={216}
                bgColor={qr.bg}
                fgColor={qr.fg}
                level="M"
                marginSize={2}
                title={`Pair with ${identity.device_name}`}
                className="qr-code"
              />
            ) : (
              <span className="qr-skeleton" aria-label="Generating QR code" />
            )}
          </div>

          <div className="identity-details">
            <span className="identity-name" title={identity?.device_name}>
              {identity?.device_name ?? "Connecting to engine…"}
            </span>
            <span className="identity-os">
              {identity ? `${osLabel(identity.os)} · iroh EndpointId` : "—"}
            </span>
            <code className="endpoint-code" title={identity?.endpoint_id}>
              {identity?.endpoint_id ?? "…"}
            </code>
          </div>

          <button
            type="button"
            className={`m3-button copy-endpoint ${copied ? "is-copied" : "m3-button-filled"}`}
            onClick={() => void copyEndpointId()}
            disabled={!identity}
          >
            {copied ? <Check size={16} /> : <Copy size={16} />}
            {copied ? "Copied" : "Copy ID"}
          </button>

          {error && (
            <p className="form-error" role="alert">
              {error}
            </p>
          )}
        </div>
      ) : mode === "paste" ? (
        <form id="pair-form" className="pair-paste-form" onSubmit={(event) => void submitPaste(event)}>
          <label className="m3-field">
            <span className="m3-field-label">Endpoint ID or Link</span>
            <textarea
              className="m3-input m3-textarea"
              value={code}
              onChange={(event) => {
                setCode(event.target.value);
                setError(null);
              }}
              placeholder={"opendrop://pair?id=…&name=…&os=…\nor a 64-character EndpointId"}
              rows={3}
              spellCheck={false}
              autoCapitalize="off"
              autoCorrect="off"
            />
          </label>
          <label className="m3-field">
            <span className="m3-field-label">
              Nickname <span className="optional">Optional</span>
            </span>
            <input
              className="m3-input"
              value={nickname}
              onChange={(event) => setNickname(event.target.value)}
              placeholder="Studio Mac"
              maxLength={64}
              enterKeyHint="done"
            />
          </label>
          {error && (
            <p className="form-error" role="alert">
              {error}
            </p>
          )}
        </form>
      ) : mode === "manual" ? (
        <div className="pair-manual-panel">
          <DirectConnect
            info={direct}
            onConnect={onManualConnect}
            onConnected={onClose}
          />
        </div>
      ) : scanned || awaitingApproval ? (
        <div className="pair-wait-panel">
          {pairError ? (
            <div className="pair-error-banner" role="alert">
              <span className="pair-error-title">Pairing failed</span>
              <p className="pair-error-message">{pairError}</p>
              <button
                type="button"
                className="m3-button m3-button-filled"
                onClick={retryPairing}
                disabled={pending}
              >
                {pending ? (
                  <Loader2 size={16} className="spin" />
                ) : (
                  <RefreshCw size={16} />
                )}
                Retry Pairing
              </button>
            </div>
          ) : (
            <div className="pair-waiting" role="status" aria-live="polite">
              <Loader2 size={22} className="spin" />
              <span>
                {awaitingApproval
                  ? "Waiting for the other device to approve the code…"
                  : "Pairing…"}
              </span>
            </div>
          )}
        </div>
      ) : (
        <div className="scan-panel">
          <div className={`scan-viewport scan-${scanState}`}>
            <video
              ref={videoRef}
              className="scan-video"
              playsInline
              muted
              aria-label="Camera preview for QR scanning"
            />
            <canvas ref={canvasRef} className="scan-canvas" aria-hidden />
            <div className="scan-frame" aria-hidden>
              <span className="scan-corner tl" />
              <span className="scan-corner tr" />
              <span className="scan-corner bl" />
              <span className="scan-corner br" />
              <span className="scan-line" />
            </div>
            {(scanState === "starting" || scanState === "pairing") && (
              <div className="scan-overlay">
                <Loader2 size={22} className="spin" />
                <span>
                  {scanState === "pairing" ? "Pairing…" : "Starting camera…"}
                </span>
              </div>
            )}
            {scanState === "error" && (
              <div className="scan-overlay scan-error">
                <CameraOff size={24} />
                <span>{scanError}</span>
              </div>
            )}
          </div>

          <div className="scan-import-row">
            <button
              type="button"
              className="m3-button m3-button-outlined scan-import-button"
              onClick={() => {
                setImportError(null);
                imageInputRef.current?.click();
              }}
              disabled={importing}
            >
              {importing ? (
                <Loader2 size={16} className="spin" />
              ) : (
                <ImagePlus size={16} />
              )}
              {importing ? "Decoding image…" : "Import QR Image"}
            </button>
            <input
              ref={imageInputRef}
              type="file"
              accept="image/*"
              className="scan-import-input"
              onChange={(event) => {
                const file = event.target.files?.[0];
                // Reset first: picking the same screenshot twice must trigger
                // another decode attempt.
                event.target.value = "";
                if (file) void importQrImage(file);
              }}
            />
          </div>

          {importError && (
            <p className="form-error scan-import-error" role="alert">
              {importError}
            </p>
          )}
        </div>
      )}
    </Modal>
  );
}
