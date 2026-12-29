import React, { useEffect } from "react";
import { CornerDownLeft, Move, Pin } from "lucide-react";
import type { InCabProfile, OverlayState, TelemetryData } from "../../types/tachograph";
import { computeInCabStyle } from "../../lib/inCabTransform";

interface DtsShellProps {
  overlayState: OverlayState;
  isSos: boolean;
  inCabEnabled?: boolean;
  inCabVisible?: boolean;
  inCabPlacementMode?: boolean;
  inCabInteractionMode?: boolean;
  inCabInteractionPinned?: boolean;
  inCabInteractHotkey?: string;
  inCabPlacementHotkey?: string;
  inCabHideForDx11?: boolean;
  inCabPoweredOff?: boolean;
  inCabProfile?: InCabProfile;
  telemetry?: TelemetryData;
  shutdownCountdownSec?: number | null;
  onToggleInteractionPin?: () => void;
  onOpenPlacementFromInteraction?: () => void;
  onExitInteraction?: () => void;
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
  inCabInteractionMode = false,
  inCabInteractionPinned = false,
  inCabInteractHotkey = "Alt+T",
  inCabPlacementHotkey = "Alt+P",
  inCabHideForDx11 = false,
  inCabPoweredOff = false,
  inCabProfile,
  telemetry,
  shutdownCountdownSec = null,
  onToggleInteractionPin,
  onOpenPlacementFromInteraction,
  onExitInteraction,
  topBar,
  rightSidebar,
  bottomBar,
  children,
}) => {
  const opacity = overlayState.enabled
    ? Math.max(0.25, Math.min(1.0, overlayState.opacity))
    : 1.0;

  // Esc closes interaction mode immediately and returns focus to the game
  useEffect(() => {
    if (!inCabEnabled || !inCabInteractionMode) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onExitInteraction?.();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [inCabEnabled, inCabInteractionMode, onExitInteraction]);

  if (inCabEnabled && inCabProfile && !inCabHideForDx11) {
    const pausedHide =
      inCabProfile.hide_on_pause &&
      !inCabPlacementMode &&
      !inCabInteractionMode &&
      Boolean(telemetry?.paused);
    const shouldShow = (inCabVisible || inCabInteractionMode || inCabPlacementMode) && !pausedHide;
    const isCardInteractive =
      inCabInteractionMode || inCabPlacementMode || (shouldShow && !inCabPoweredOff && !overlayState.clickThrough);
    const tx = computeInCabStyle(inCabProfile, telemetry ?? {}, {
      width: inCabProfile.width,
      height: inCabProfile.height,
    });

    const showBarAbove = inCabProfile.y >= 44;
    const LOGICAL_WIDTH = 800;
    const LOGICAL_HEIGHT = 480;
    const scaleX = inCabProfile.width / LOGICAL_WIDTH;
    const scaleY = inCabProfile.height / LOGICAL_HEIGHT;

    return (
      <div
        onMouseDown={(e) => {
          if (inCabInteractionMode && e.target === e.currentTarget) {
            onExitInteraction?.();
          }
        }}
        className={`h-screen w-screen bg-transparent overflow-hidden relative select-none ${
          inCabInteractionMode ? "pointer-events-auto" : "pointer-events-none"
        }`}
      >
        {inCabInteractionMode && (
          <div
            style={{
              position: "absolute",
              left: inCabProfile.x,
              top: showBarAbove
                ? inCabProfile.y - 38
                : inCabProfile.y + inCabProfile.height + 8,
              minWidth: Math.min(inCabProfile.width, 320),
            }}
            className="pointer-events-auto z-50 flex flex-wrap items-center gap-1.5 rounded-lg bg-[#121217]/95 backdrop-blur-xl border border-[#ff1155]/60 shadow-[0_0_20px_rgba(255,17,85,0.28)] px-2 py-1 text-[10px] text-white"
          >
            <span className="font-bold text-[#ff3377] shrink-0">操作モード中</span>
            {onToggleInteractionPin && (
              <button
                type="button"
                onClick={onToggleInteractionPin}
                className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded font-bold border transition-colors ${
                  inCabInteractionPinned
                    ? "bg-[#ff1155] border-[#ff1155] text-white"
                    : "bg-white/10 border-white/15 text-zinc-200 hover:bg-white/15"
                }`}
                title="ONのときはボタンを押しても自動でゲームへ戻りません"
              >
                <Pin className="w-3 h-3" />
                <span>連続操作</span>
              </button>
            )}
            {onOpenPlacementFromInteraction && (
              <button
                type="button"
                onClick={onOpenPlacementFromInteraction}
                className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-white/10 hover:bg-white/15 border border-white/15 text-zinc-200 font-bold"
              >
                <Move className="w-3 h-3" />
                <span>位置調整 ({inCabPlacementHotkey})</span>
              </button>
            )}
            {onExitInteraction && (
              <button
                type="button"
                onClick={onExitInteraction}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-[#ff1155] hover:bg-[#e00e4b] text-white font-bold ml-auto"
              >
                <CornerDownLeft className="w-3 h-3" />
                <span>ゲームへ戻る (Esc / {inCabInteractHotkey})</span>
              </button>
            )}
          </div>
        )}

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
          className={`bg-black text-white font-sans overflow-hidden transition-opacity duration-200 motion-reduce:transition-none relative ${
            inCabInteractionMode
              ? "ring-2 ring-[#ff1155] shadow-[0_0_24px_rgba(255,17,85,0.4)]"
              : isSos
                ? "ring-2 ring-inset ring-red-600"
                : ""
          }`}
        >
          <div
            data-testid="dts-incab-logical-canvas"
            style={{
              width: LOGICAL_WIDTH,
              height: LOGICAL_HEIGHT,
              transform: `scale(${scaleX.toFixed(4)}, ${scaleY.toFixed(4)})`,
              transformOrigin: "0 0",
            }}
            className="flex flex-col bg-black text-white font-sans overflow-hidden relative"
          >
            {inCabPoweredOff && !inCabInteractionMode && (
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
      </div>
    );
  }

  return (
    <div
      style={{ opacity }}
      className={`h-screen w-screen flex flex-col bg-black text-white font-sans overflow-hidden select-none relative ${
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
