interface M3SwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  disabled?: boolean;
}

/** Material 3 switch with a track + thumb, both driven by theme tokens. */
export default function M3Switch({
  checked,
  onChange,
  label,
  disabled = false,
}: M3SwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      className={`m3-switch ${checked ? "is-on" : ""}`}
      onClick={() => onChange(!checked)}
    >
      <span className="m3-switch-thumb" />
    </button>
  );
}
