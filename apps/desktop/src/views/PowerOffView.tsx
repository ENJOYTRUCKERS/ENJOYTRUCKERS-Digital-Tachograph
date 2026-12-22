import React, { useEffect, useState } from "react";
import { Power } from "lucide-react";

interface PowerOffViewProps {
  ignitionMode: "electric" | "engine";
  isGameConnected?: boolean;
  electricEnabled?: boolean;
  engineEnabled?: boolean;
  onManualPowerOn: () => void;
}

/**
 * Full blackout standby screen matching a powered-off in-cab DTS-G1D3 unit.
 * Shows a subtle dark control bar only for 3 seconds after pointer interaction.
 */
export const PowerOffView: React.FC<PowerOffViewProps> = ({
  ignitionMode,
  isGameConnected,
  electricEnabled,
  engineEnabled,
  onManualPowerOn,
}) => {
  const [showControls, setShowControls] = useState(false);

  useEffect(() => {
    if (!showControls) return;
    const t = setTimeout(() => setShowControls(false), 3000);
    return () => clearTimeout(t);
  }, [showControls]);

  return (
    <div
      onMouseMove={() => setShowControls(true)}
      onClick={() => setShowControls(true)}
      onTouchStart={() => setShowControls(true)}
      className="fixed inset-0 z-50 bg-black flex items-end justify-center select-none"
      role="region"
      aria-label="デジタコ電源待機中"
    >
      <div
        className={`mb-6 px-4 py-2.5 rounded-xl bg-[#121217]/90 border border-white/10 backdrop-blur-md flex flex-wrap items-center justify-center gap-3 text-xs text-zinc-300 transition-opacity duration-200 motion-reduce:transition-none ${
          showControls ? "opacity-100 pointer-events-auto" : "opacity-0 pointer-events-none"
        }`}
      >
        <span>
          {ignitionMode === "electric"
            ? "電源待機中（ACC電源ON待ち）"
            : "電源待機中（エンジン始動待ち）"}
        </span>
        {typeof isGameConnected === "boolean" && (
          <span className="inline-flex items-center gap-2 font-mono text-[10px] px-2 py-0.5 rounded bg-black/50 border border-white/10">
            <span className={isGameConnected ? "text-emerald-400" : "text-zinc-500"}>
              ゲーム:{isGameConnected ? "接続中" : "未接続"}
            </span>
            <span className={electricEnabled ? "text-emerald-400" : "text-zinc-500"}>
              ACC:{electricEnabled ? "ON" : "OFF"}
            </span>
            <span className={engineEnabled ? "text-emerald-400" : "text-zinc-500"}>
              ENG:{engineEnabled ? "ON" : "OFF"}
            </span>
          </span>
        )}
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            onManualPowerOn();
          }}
          className="px-3 py-1.5 rounded-lg bg-[#1e1e26] hover:bg-[#ff1155] border border-white/15 text-white font-bold inline-flex items-center gap-1.5 transition-colors"
        >
          <Power className="w-3.5 h-3.5" />
          <span>手動電源ON（設定・整備）</span>
        </button>
      </div>
    </div>
  );
};
