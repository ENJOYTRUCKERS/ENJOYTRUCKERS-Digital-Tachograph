import React from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { AlertTriangle, Lock, Mail, Phone } from "lucide-react";
import type {
  DtsViewId,
  OverlayState,
  TelemetryData,
  TelemetryPortStatus,
  WorkState,
} from "../../types/tachograph";
import { isTauriRuntime } from "../../lib/runtimeBridge";
import { DtsSignalIcon } from "./DtsIcons";

interface TopStatusBarProps {
  time: string;
  isOnline: boolean;
  isGameConnected: boolean;
  telemetry?: TelemetryData;
  workState: WorkState;
  overlayState: OverlayState;
  portStatus?: TelemetryPortStatus | null;
  windowLocked?: boolean;
  interactHotkey?: string;
  currentView?: DtsViewId;
  activeDestinationLabel?: string | null;
  unreadMessageCount?: number;
  onToggleOverlay: () => void;
  onExitOverlay?: () => void;
  onToggleSos: () => void;
  onOpenDiagnostics?: () => void;
}

export const TopStatusBar: React.FC<TopStatusBarProps> = ({
  time,
  isOnline,
  isGameConnected,
  workState,
  overlayState,
  portStatus,
  windowLocked = false,
  interactHotkey = "Ctrl+1",
  activeDestinationLabel = null,
  unreadMessageCount = 0,
  onToggleOverlay,
  onExitOverlay,
  onToggleSos,
  onOpenDiagnostics,
}) => {
  const canDrag = isTauriRuntime() && !windowLocked;

  const handleHeaderMouseDown = (e: React.MouseEvent<HTMLElement>) => {
    if (!canDrag || e.button !== 0) return;
    if ((e.target as HTMLElement).closest("button, a, input, select")) {
      return;
    }
    getCurrentWindow().startDragging().catch(() => {});
  };

  return (
    <header
      onMouseDown={handleHeaderMouseDown}
      data-tauri-drag-region={canDrag ? true : undefined}
      className={`h-8 bg-[#1b1e2c] border-b border-[#4aa8d8] px-3 flex items-center justify-between select-none shrink-0 ${
        canDrag ? "cursor-move" : ""
      }`}
    >
      <div className="flex items-center gap-1.5 min-w-0">
        {workState.is_sos && (
          <button
            type="button"
            onClick={onToggleSos}
            className="px-2 py-0.5 bg-red-600 text-white text-[11px] font-bold tracking-wider animate-pulse"
            title="クリックでSOS解除"
          >
            SOS発信中
          </button>
        )}
        {overlayState.enabled && (
          <>
            {onExitOverlay && (
              <button
                type="button"
                onClick={onExitOverlay}
                className="px-2 py-0.5 bg-[#3ca4d4] hover:bg-[#4eb4e4] text-white text-[11px] font-bold"
                title="通常ウィンドウ（タイトルバーあり）へ戻す"
              >
                透過解除
              </button>
            )}
            <button
              type="button"
              onClick={onToggleOverlay}
              className="px-2 py-0.5 bg-[#4e4c73]/90 hover:bg-[#5c5a86] text-white text-[11px] font-bold"
              title={`${interactHotkey} でクリック透過切替`}
            >
              {overlayState.clickThrough ? `透過中 (${interactHotkey})` : "操作可能"}
            </button>
          </>
        )}
        {windowLocked && (
          <span
            className="px-1.5 py-0.5 bg-white/10 text-zinc-200 text-[10px] font-bold inline-flex items-center gap-1"
            title="Ctrl+Shift+L でロック解除"
          >
            <Lock className="w-3 h-3" />
            固定中
          </span>
        )}
        {portStatus && (portStatus.fallbackActive || !portStatus.running) && (
          <button
            type="button"
            onClick={onOpenDiagnostics}
            className={`px-1.5 py-0.5 text-[10px] font-bold inline-flex items-center gap-1 ${
              !portStatus.running
                ? "bg-red-600/90 text-white"
                : "bg-amber-500/20 border border-amber-400/50 text-amber-200"
            }`}
            title="クリックでシステム診断を開く"
          >
            <AlertTriangle className="w-3 h-3 shrink-0" />
            <span>
              {!portStatus.running
                ? "受信停止"
                : `Port ${portStatus.activePort}`}
            </span>
          </button>
        )}
        {workState.is_430_violation && (
          <span className="px-2 py-0.5 bg-red-600 text-white text-[11px] font-bold">
            430超過
          </span>
        )}
        {activeDestinationLabel && (
          <span className="px-2 py-0.5 bg-[#0c6b73]/80 text-white text-[11px] font-bold truncate max-w-[200px]">
            ▶ {activeDestinationLabel}
          </span>
        )}
        {unreadMessageCount > 0 && (
          <span className="flex items-center gap-1 text-amber-300 text-[11px] font-bold shrink-0">
            <Phone className="w-3.5 h-3.5" />
            <Mail className="w-3.5 h-3.5" />
            <span className="tabular-nums">{unreadMessageCount}</span>
          </span>
        )}
      </div>

      <div className="flex items-center gap-2 shrink-0">
        <DtsSignalIcon isOnline={isOnline} isGameConnected={isGameConnected} />
        <span className="tabular-nums text-[15px] font-bold tracking-tight text-white">
          {time}
        </span>
      </div>
    </header>
  );
};
