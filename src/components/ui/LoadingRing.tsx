interface LoadingRingProps {
  size: number;
  label: string;
}

export default function LoadingRing({ size, label }: LoadingRingProps) {
  return (
    <svg
      className="loading-ring"
      role="status"
      aria-label={label}
      width={size}
      height={size}
      viewBox="0 0 40 40"
      fill="none"
      stroke="currentColor"
      strokeWidth={3}
    >
      <circle cx={20} cy={20} r={16} opacity={0.12} />
      <circle cx={20} cy={20} r={16} strokeLinecap="round" strokeDasharray="32 69" />
    </svg>
  );
}
