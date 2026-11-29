import { Laptop, Monitor, Smartphone, Tablet } from "lucide-react";

interface OSIconProps {
  os: string;
  size?: number;
  className?: string;
}

export default function OSIcon({ os, size = 18, className }: OSIconProps) {
  const Icon =
    os === "ios" || os === "android"
      ? os === "ios"
        ? Tablet
        : Smartphone
      : os === "windows" || os === "linux"
        ? Monitor
        : Laptop;
  return <Icon size={size} className={className} aria-hidden />;
}
