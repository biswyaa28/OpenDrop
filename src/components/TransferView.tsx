import type { ReactNode } from "react";
import type { TransferMode } from "../navigation";
import SegmentedControl from "./ui/SegmentedControl";

interface TransferViewProps {
  mode: TransferMode;
  onModeChange: (mode: TransferMode) => void;
  sendContent: ReactNode;
  receiveContent: ReactNode;
}

const MODE_OPTIONS = [
  { id: "send", label: "Send" },
  { id: "receive", label: "Receive" },
] as const;

export default function TransferView({
  mode,
  onModeChange,
  sendContent,
  receiveContent,
}: TransferViewProps) {
  return (
    <div className="view-stack transfer-view">
      <SegmentedControl
        options={MODE_OPTIONS}
        value={mode}
        onChange={(value) => onModeChange(value as TransferMode)}
        ariaLabel="Transfer mode"
      />
      {mode === "send" ? sendContent : receiveContent}
    </div>
  );
}
