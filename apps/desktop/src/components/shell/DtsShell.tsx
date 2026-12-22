import React from "react";
import type { InCabProfile, OverlayState, TelemetryData } from "../../types/tachograph";
import { computeInCabStyle } from "../../lib/inCabTransform";

interface DtsShellProps {
  overlayState: OverlayState;
  isSos: boolean;
  isRecording?: boolean;
  hardwareFrameEnabled?: boolean;
  onTopKeyPlus?: () => void;
  onTopKeyMinus?: () => void;
  onTopKeyAction?: () => void;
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
  isRecording = false,
  hardwareFrameEnabled = false,
  onTopKeyPlus,
  onTopKeyMinus,
  onTopKeyAction,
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
        hardwareFrameEnabled
          ? "border-x-[6px] border-[#1d1f26] bg-[#14161c]"
          : ""
      } ${isSos ? "ring-2 ring-inset ring-red-600" : ""}`}
    >
      {/* DTS-G1D3 上面物理キー ×3（正面左上 ＋ / －、右上第 3 キー） */}
      {hardwareFrameEnabled && (
        <div className="h-5 bg-gradient-to-b from-[#2b2e38] to-[#1a1c22] border-b border-[#0d0e12] px-4 flex items-center justify-between shrink-0">
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={onTopKeyPlus}
              title="上面物理キー: ＋ (拡大 / 音量+)"
              className="px-2.5 h-3.5 bg-[#3b3f4c] hover:bg-[#4c5161] border border-[#111318] rounded-[2px] text-[10px] font-bold leading-none text-zinc-100"
            >
              +
            </button>
            <button
              type="button"
              onClick={onTopKeyMinus}
              title="上面物理キー: － (縮小 / 音量-)"
              className="px-2.5 h-3.5 bg-[#3b3f4c] hover:bg-[#4c5161] border border-[#111318] rounded-[2px] text-[10px] font-bold leading-none text-zinc-100"
            >
              -
            </button>
          </div>
          <span className="text-[9px] tracking-[0.22em] text-zinc-400 font-bold">
            DTS-G1D3
          </span>
          <button
            type="button"
            onClick={onTopKeyAction}
            title="上面物理キー: 第3キー (表示切替 / 手動記録)"
            className="px-2.5 h-3.5 bg-[#3b3f4c] hover:bg-[#4c5161] border border-[#111318] rounded-[2px] text-[9px] font-bold leading-none text-zinc-100"
          >
            REC
          </button>
        </div>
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

      {/* DTS-G1D3 下部銘板プレート（自 TDⅡ-94・メモリ/書込中 LED・青アイコン・スピーカーグリル） */}
      {hardwareFrameEnabled && (
        <div className="h-5 bg-gradient-to-b from-[#1e2027] to-[#121318] border-t border-[#2d303a] px-4 flex items-center justify-between text-[9px] text-zinc-400 shrink-0">
          <div className="flex items-center gap-3">
            <span className="font-mono font-bold tracking-wider text-zinc-300 border border-zinc-600/70 px-1.5 leading-tight">
              自 TDⅡ-94
            </span>
            <span className="flex items-center gap-1">
              <span
                className={`w-2 h-2 rounded-full ${
                  isRecording ? "bg-emerald-400 shadow-[0_0_5px_#34d399]" : "bg-emerald-900"
                }`}
              />
              メモリ
            </span>
            <span className="flex items-center gap-1">
              <span
                className={`w-2 h-2 rounded-full ${
                  isRecording ? "bg-emerald-400 animate-pulse shadow-[0_0_5px_#34d399]" : "bg-zinc-700"
                }`}
              />
              書込中
            </span>
          </div>
          <div className="flex items-center gap-1" aria-hidden="true">
            {Array.from({ length: 12 }).map((_, i) => (
              <span key={i} className="w-[2px] h-2 bg-zinc-700 rounded-full" />
            ))}
          </div>
          <span className="w-2.5 h-2.5 rounded-sm bg-[#2563eb]" title="DTS-G1D3 Status" />
        </div>
      )}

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
