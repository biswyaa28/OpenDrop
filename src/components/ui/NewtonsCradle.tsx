import type { CSSProperties } from "react";

interface NewtonsCradleProps {
  /** Edge length of the square the cradle occupies, in px. */
  size?: number;
  /** Duration of one full left-right cycle, in seconds. */
  speed?: number;
  /** Dot colour. Defaults to currentColor so it follows the active theme. */
  color?: string;
  /** Announced to screen readers while the loader is on screen. */
  label?: string;
  className?: string;
}

/**
 * Newton's cradle loader. The outer dots swing out and back while the middle
 * two stay parked, mimicking the desk toy. Transform-only animation, so it
 * composites cheaply in the Android WebView and on macOS alike.
 *
 * Styles live in index.css (`.newtons-cradle`); size, speed and colour are
 * driven by the `--uib-*` custom properties set here.
 */
export default function NewtonsCradle({
  size = 50,
  speed = 1.2,
  color,
  label = "Loading",
  className,
}: NewtonsCradleProps) {
  const style = {
    "--uib-size": `${size}px`,
    "--uib-speed": `${speed}s`,
    ...(color ? { "--uib-color": color } : {}),
  } as CSSProperties;

  return (
    <div
      role="status"
      aria-label={label}
      className={className ? `newtons-cradle ${className}` : "newtons-cradle"}
      style={style}
    >
      <div className="newtons-cradle__dot" aria-hidden />
      <div className="newtons-cradle__dot" aria-hidden />
      <div className="newtons-cradle__dot" aria-hidden />
      <div className="newtons-cradle__dot" aria-hidden />
    </div>
  );
}
