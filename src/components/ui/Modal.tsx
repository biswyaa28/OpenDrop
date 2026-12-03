import { useEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";

/**
 * Sheets can stack (a pairing request arrives over the pairing sheet), so they
 * share one scroll lock and one LIFO stack of close handlers.
 *
 * Saving `body.overflow` per instance restored "hidden" whenever a nested sheet
 * closed first, which left the whole page unscrollable until reload.
 */
let openModals = 0;
const closeStack: Array<() => void> = [];

function handleEscape(event: KeyboardEvent) {
  if (event.key !== "Escape" || event.defaultPrevented) return;
  const top = closeStack[closeStack.length - 1];
  if (!top) return;
  // Only the topmost sheet answers, so Escape never closes the wrong one.
  // Exactly one listener is bound no matter how many sheets are stacked,
  // otherwise every mounted sheet would answer the same keydown.
  event.preventDefault();
  event.stopPropagation();
  top();
}

function pushModal(onClose: () => void) {
  openModals += 1;
  if (openModals === 1) {
    document.body.style.overflow = "hidden";
    document.addEventListener("keydown", handleEscape);
  }
  closeStack.push(onClose);

  return () => {
    const index = closeStack.lastIndexOf(onClose);
    if (index !== -1) closeStack.splice(index, 1);
    openModals = Math.max(0, openModals - 1);
    if (openModals === 0) {
      document.body.style.overflow = "";
      document.removeEventListener("keydown", handleEscape);
    }
  };
}

interface ModalProps {
  title: string;
  subtitle?: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  /** `sheet` docks to the bottom edge on phones and centers on desktop. */
  variant?: "dialog" | "sheet";
  className?: string;
}

export default function Modal({
  title,
  subtitle,
  onClose,
  children,
  footer,
  variant = "dialog",
  className = "",
}: ModalProps) {
  // Keep the latest handler without re-registering (which would reorder the
  // LIFO stack whenever the parent re-renders).
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    // Whatever had focus (usually the button that opened the sheet) gets it
    // back when the sheet closes, otherwise keyboard focus drops to <body>
    // and the next Tab starts from the top of the page.
    const previous = document.activeElement as HTMLElement | null;
    const release = pushModal(() => onCloseRef.current());

    return () => {
      release();
      if (!previous || previous === document.body || !document.contains(previous)) {
        return;
      }
      // Wait for React to commit the removal before restoring focus.
      window.requestAnimationFrame(() => {
        if (document.contains(previous)) previous.focus({ preventScroll: true });
      });
    };
  }, []);

  return createPortal(
    <div
      className={`m3-scrim ${variant === "sheet" ? "is-sheet" : ""}`}
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className={`m3-modal ${variant === "sheet" ? "m3-sheet" : ""} ${className}`}
      >
        {variant === "sheet" && <span className="m3-sheet-handle" aria-hidden />}
        <header className="m3-modal-header">
          <div className="m3-modal-heading">
            <h2 className="m3-modal-title">{title}</h2>
            {subtitle && <p className="m3-modal-subtitle">{subtitle}</p>}
          </div>
          <button
            type="button"
            className="m3-icon-button m3-modal-close"
            onClick={onClose}
            aria-label="Close"
            data-tauri-drag-region="false"
          >
            <X size={18} />
          </button>
        </header>
        <div className="m3-modal-body">{children}</div>
        {footer && <footer className="m3-modal-footer">{footer}</footer>}
      </div>
    </div>,
    document.body,
  );
}
