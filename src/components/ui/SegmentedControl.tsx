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
      {options.map((option) => {
        const selected = option.id === value;
        return (
          <button
            key={option.id}
            type="button"
            role="radio"
            aria-checked={selected}
            className={`m3-segment ${selected ? "is-selected" : ""}`}
            onClick={() => onChange(option.id)}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
}
