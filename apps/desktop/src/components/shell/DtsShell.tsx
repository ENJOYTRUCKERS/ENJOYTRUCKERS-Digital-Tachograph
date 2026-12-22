import React from "react";
import type { InCabProfile, OverlayState, TelemetryData } from "../../types/tachograph";
import { computeInCabStyle } from "../../lib/inCabTransform";

interface DtsShellProps {
  overlayState: OverlayState;
  isSos: boolean;
  inCabEnabled?: boolean;
  inCabVisible?: boolean;
  inCabPlacementMode?: boolean;
  inCabPoweredOff?: boolean;
  inCabProfile?: InCabProfile;
  telemetry?: TelemetryData;
  shutdownCountdownSec?: number | null;
  topBar?: React.ReactNode;
  rightSidebar?: React.ReactNode;
  bottomBar?: React.ReactNode;
  children: React.ReactNode;
}

export const DtsShell: React.FC<DtsShellProps> = ({
  overlayState,
  isSos,
  inCabEnabled = false,
  inCabVisible = true,
  inCabPlacementMode = false,
  inCabPoweredOff = false,
  inCabProfile,
  telemetry,
  shutdownCountdownSec = null,
  topBar,
  rightSidebar,
  bottomBar,
  children,
}) => {
  const opacity = overlayState.enabled
    ? Math.max(0.25, Math.min(1.0, overlayState.opacity))
    : 1.0;

  if (inCabEnabled && inCabProfile) {
    const pausedHide =
      inCabProfile.hide_on_pause &&
      !inCabPlacementMode &&
      Boolean(telemetry?.paused);
    const shouldShow = inCabVisible && !pausedHide;
    const isCardInteractive = shouldShow && !inCabPoweredOff;
    const tx = computeInCabStyle(inCabProfile, telemetry ?? {}, {
      width: inCabProfile.width,
      height: inCabProfile.height,
    });

    return (
      <div className="h-screen w-screen bg-transparent overflow-hidden relative select-none">
        <div
          style={{
            position: "absolute",
            left: inCabProfile.x,
            top: inCabProfile.y,
            width: inCabProfile.width,
            height: inCabProfile.height,
            opacity: shouldShow ? tx.opacity : 0,
            pointerEvents: isCardInteractive ? "auto" : "none",
            transform: tx.transform,
            transformOrigin: tx.transformOrigin,
            filter: tx.filter,
          }}
          className={`flex flex-col bg-[#0c0f1a] text-white font-sans overflow-hidden transition-opacity duration-200 motion-reduce:transition-none ${
            inCabProfile.bezel_enabled
              ? "rounded-lg border-[6px] border-[#1f2028] shadow-[0_12px_36px_rgba(0,0,0,0.75)] ring-1 ring-white/15"
              : ""
          } ${isSos ? "ring-2 ring-inset ring-red-600" : ""}`}
        >
          {inCabPoweredOff && (
            <div className="absolute inset-0 z-50 bg-black pointer-events-none" aria-hidden="true" />
          )}
          {topBar}
          <div className="flex-1 flex min-h-0 overflow-hidden">
            <div className="flex-1 flex flex-col min-w-0 overflow-hidden">
              <main className="flex-1 flex flex-col relative overflow-hidden min-h-0">
                {children}
              </main>
              {bottomBar}
            </div>
            {rightSidebar}
          </div>
          {shutdownCountdownSec !== null && shutdownCountdownSec > 0 && (
            <div className="absolute inset-x-0 bottom-0 z-40 bg-black/80 border-t border-[#ff1155]/60 px-3 py-1.5 text-center text-[11px] font-bold text-zinc-100">
              エンジン停止検知：{Math.ceil(shutdownCountdownSec)}秒後に電源OFF
            </div>
          )}
        </div>
      </div>
    );
  }

  return (
    <div
      style={{ opacity }}
      className={`h-screen w-screen flex flex-col bg-[#0c0f1a] text-white font-sans overflow-hidden select-none relative ${
        isSos ? "ring-2 ring-inset ring-red-600" : ""
      }`}
    >
      {topBar}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        <div className="flex-1 flex flex-col min-w-0 overflow-hidden">
          <main className="flex-1 flex flex-col relative overflow-hidden min-h-0">
            {children}
          </main>
          {bottomBar}
        </div>
        {rightSidebar}
      </div>
      {shutdownCountdownSec !== null && shutdownCountdownSec > 0 && (
        <div className="absolute inset-x-0 bottom-8 z-40 flex justify-center pointer-events-none">
          <div className="px-3.5 py-1.5 rounded-lg bg-black/85 border border-[#ff1155]/60 text-xs font-bold text-white shadow-lg">
            エンジン停止検知：{Math.ceil(shutdownCountdownSec)}秒後に電源OFF（再始動でキャンセル）
          </div>
        </div>
      )}
    </div>
  );
};
