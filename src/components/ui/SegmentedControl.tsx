import { useRef, type KeyboardEvent } from "react";

interface SegmentOption {
  id: string;
  label: string;
}

interface SegmentedControlProps {
  options: readonly SegmentOption[];
  value: string;
  onChange: (value: string) => void;
  ariaLabel: string;
}

export function getNextSegmentIndex(
  key: string,
  currentIndex: number,
  optionCount: number,
): number | null {
  if (optionCount === 0) return null;
  if (key === "Home") return 0;
  if (key === "End") return optionCount - 1;
  if (key === "ArrowLeft" || key === "ArrowUp") {
    return (currentIndex - 1 + optionCount) % optionCount;
  }
  if (key === "ArrowRight" || key === "ArrowDown") {
    return (currentIndex + 1) % optionCount;
  }
  return null;
}

/** Material 3 segmented pill selector with sliding glider. */
export default function SegmentedControl({
  options,
  value,
  onChange,
  ariaLabel,
}: SegmentedControlProps) {
  const selectedIndex = Math.max(
    0,
    options.findIndex((option) => option.id === value),
  );
  const buttonRefs = useRef<Array<HTMLButtonElement | null>>([]);

  function handleKeyDown(
    event: KeyboardEvent<HTMLButtonElement>,
    index: number,
  ) {
    const nextIndex = getNextSegmentIndex(event.key, index, options.length);
    if (nextIndex === null) return;

    event.preventDefault();
    onChange(options[nextIndex].id);
    buttonRefs.current[nextIndex]?.focus();
  }

  return (
    <div
      className="m3-segmented"
      role="radiogroup"
      aria-label={ariaLabel}
      style={
        {
          "--seg-index": selectedIndex,
          "--seg-count": options.length,
        } as React.CSSProperties
      }
    >
      <span className="segmented-glider" aria-hidden />
      {options.map((option, index) => {
        const selected = index === selectedIndex;
        return (
          <button
            key={option.id}
            ref={(element) => {
              buttonRefs.current[index] = element;
            }}
            type="button"
            role="radio"
            aria-checked={selected}
            tabIndex={selected ? 0 : -1}
            className={`m3-segment ${selected ? "is-selected" : ""}`}
            onClick={() => onChange(option.id)}
            onKeyDown={(event) => handleKeyDown(event, index)}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
}
