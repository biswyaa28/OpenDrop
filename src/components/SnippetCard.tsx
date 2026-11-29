import { useEffect, useState } from "react";
import { Check, Clipboard, X } from "lucide-react";
import { writeSecret, writeText } from "@tauri-apps/plugin-clipboard-manager";
import type { TextSnippetEvent } from "../types";
import { shortEndpoint } from "../utils/format";

interface SnippetCardProps {
  snippet: TextSnippetEvent;
  onDismiss: () => void;
  onError: (message: string) => void;
}

/**
 * A received text/clipboard snippet. Sensitive snippets are copied through the
 * OS "secret" clipboard path so clipboard history and cloud sync skip them.
 */
export default function SnippetCard({
  snippet,
  onDismiss,
  onError,
}: SnippetCardProps) {
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 2200);
    return () => window.clearTimeout(timer);
  }, [copied]);

  async function copy() {
    try {
      if (snippet.is_secret) {
        await writeSecret(snippet.text);
      } else {
        await writeText(snippet.text);
      }
      setCopied(true);
    } catch (err) {
      onError(String(err));
    }
  }

  return (
    <aside
      className="snippet-card"
      aria-live="polite"
      aria-label="Received text snippet"
    >
      <div className="snippet-head">
        <span className="snippet-mark" aria-hidden>
          <Clipboard size={15} />
        </span>
        <div className="snippet-copy">
          <strong>{snippet.sender_name}</strong>
          <span>
            {snippet.is_secret ? "Sensitive text" : "Text"} ·{" "}
            {shortEndpoint(snippet.sender_id)}
          </span>
        </div>
        <button
          type="button"
          className="m3-icon-button snippet-close"
          onClick={onDismiss}
          aria-label="Dismiss snippet"
        >
          <X size={14} />
        </button>
      </div>

      <p className="snippet-text">{snippet.text}</p>

      <div className="snippet-actions">
        <button
          type="button"
          className="m3-button m3-button-tonal m3-button-small"
          onClick={() => void copy()}
        >
          {copied ? <Check size={14} /> : <Clipboard size={14} />}
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
    </aside>
  );
}
