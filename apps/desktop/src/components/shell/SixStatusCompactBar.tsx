import React from "react";
import type { VehicleMode } from "../../types/tachograph";

interface SixStatusCompactBarProps {
  vehicleMode: VehicleMode;
  onSelectSlot: (slot: number) => void;
}

const TRUCK_SLOTS = ["荷積", "待機", "荷卸", "給油", "休憩", "休息"];
const BUS_SLOTS = ["乗降", "乗客待", "観光待", "回送", "休憩", "休息"];

export const SixStatusCompactBar: React.FC<SixStatusCompactBarProps> = ({
  vehicleMode,
  onSelectSlot,
}) => {
  const labels = vehicleMode === "bus" ? BUS_SLOTS : TRUCK_SLOTS;
  return (
    <div className="bg-[#0e111d] border-t border-[#262b42] px-2 py-1 flex items-center gap-1 shrink-0 select-none">
      <span className="text-[9px] font-bold text-zinc-400 px-1 shrink-0">
        6SW
      </span>
      {labels.map((label, idx) => (
        <button
          key={label}
          type="button"
          onClick={() => onSelectSlot(idx)}
          className="flex-1 h-6 bg-[#1e2438] hover:bg-[#0c6b73] text-white text-[10px] font-bold rounded-[2px] border border-[#2f3652] transition-colors"
        >
          {idx + 1}:{label}
        </button>
      ))}
    </div>
  );
};
