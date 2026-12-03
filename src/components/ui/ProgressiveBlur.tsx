interface ProgressiveBlurProps {
  /** Which viewport scroll edge this frosted dissolve anchors to. */
  position: "top" | "bottom";
  className?: string;
}

/**
 * Stepped progressive backdrop-filter dissolve pinned outside the scroll
 * container (`pointer-events: none`). Four overlapping blur bands with stepped
 * linear-gradient masks ramp the blur radius smoothly toward the edge, paired
 * with a graceful `@supports not (...)` tonal gradient fallback in CSS.
 */
export default function ProgressiveBlur({
  position,
  className = "",
}: ProgressiveBlurProps) {
  return (
    <div
      className={`progressive-blur progressive-blur-${position} ${className}`.trim()}
      aria-hidden="true"
    >
      <span className="progressive-blur-layer layer-1" />
      <span className="progressive-blur-layer layer-2" />
      <span className="progressive-blur-layer layer-3" />
      <span className="progressive-blur-layer layer-4" />
      <span className="progressive-blur-tint" />
    </div>
  );
}
