import React, { useState } from "react";
import {
  AlertTriangle,
  Image as ImageIcon,
  Maximize2,
  Menu,
  Minimize2,
  X,
} from "lucide-react";
import { DtsSearchIcon } from "../components/shell/DtsIcons";
import type {
  DesktopFeatureFlags,
  DispatchEventItem,
  DispatchOrderItem,
  DtsViewId,
  TelemetryData,
} from "../types/tachograph";

interface NavViewProps {
  portalUrl: string;
  iframeRef: React.RefObject<HTMLIFrameElement | null>;
  isVisible?: boolean;
  telemetry: TelemetryData;
  featureFlags: DesktopFeatureFlags;
  isFullScreenMap: boolean;
  hazardWarningText: string | null;
  activeOrder: DispatchOrderItem | null;
  upcomingEvent: DispatchEventItem | null;
  onRequestToggleFullScreen: () => void;
  onNavigate: (view: DtsViewId) => void;
}

export const NavView: React.FC<NavViewProps> = ({
  portalUrl,
  iframeRef,
  isVisible = true,
  telemetry,
  featureFlags,
  isFullScreenMap,
  hazardWarningText,
  activeOrder,
  upcomingEvent,
  onRequestToggleFullScreen,
  onNavigate,
}) => {
  const [showParkingModal, setShowParkingModal] = useState(false);
  const [splitDispatchMode, setSplitDispatchMode] = useState(false);

  const parkingImageUrl =
    activeOrder?.parkingImageUrl ||
    upcomingEvent?.parkingImageUrl ||
    upcomingEvent?.mapImageUrl ||
    null;

  const srcCity =
    telemetry.source_city ||
    activeOrder?.sourceCity ||
    upcomingEvent?.departure ||
    "";
  const dstCity =
    telemetry.destination_city ||
    activeOrder?.destinationCity ||
    upcomingEvent?.destination ||
    "";

  return (
    <div
      className={
        isVisible
          ? "flex-1 bg-black relative flex flex-col overflow-hidden min-h-0"
          : "hidden pointer-events-none"
      }
    >
      {hazardWarningText && (
        <div className="absolute top-2 left-2 z-20 px-2.5 py-1 bg-red-600/95 text-white text-xs font-bold flex items-center gap-1.5 shadow animate-pulse">
          <AlertTriangle className="w-3.5 h-3.5" />
          {hazardWarningText}
        </div>
      )}

      <div className="flex-1 flex min-h-0 overflow-hidden relative">
        <iframe
          ref={iframeRef}
          src={`${portalUrl}/map?embed=desktop`}
          onLoad={() => {
            const win = iframeRef.current?.contentWindow;
            if (!win) return;
            win.postMessage(
              { type: "ENJOY_DESKTOP_VISIBILITY", visible: isVisible },
              "*"
            );
            const stops = [
              ...(srcCity ? [{ kind: "load", label: srcCity }] : []),
              ...(activeOrder?.notes ? [{ kind: "rest", label: activeOrder.notes }] : []),
              ...(dstCity ? [{ kind: "unload", label: dstCity }] : []),
            ];
            win.postMessage(
              {
                type: "ENJOY_DISPATCH_STATE",
                payload: {
                  orderTitle: activeOrder?.title || upcomingEvent?.title || null,
                  stops,
                },
              },
              "*"
            );
          }}
          className={splitDispatchMode ? "w-[55%] h-full border-0 min-h-0" : "w-full flex-1 border-0 min-h-0"}
          title="ENJOYTRUCKERS Live Navigation"
        />

        {/* Compact Top-Right Action Strip (avoids duplicating DtsNavShell bottom footer) */}
        <div className="absolute top-1.5 right-28 z-20 flex items-center gap-1 select-none">
          <button
            type="button"
            onClick={() => setSplitDispatchMode((v) => !v)}
            className={`px-2 py-0.5 text-white text-[10px] font-bold rounded-[2px] border shadow ${
              splitDispatchMode
                ? "bg-[#0c6b73] border-[#49c5cf]"
                : "bg-[#181e36]/90 border-[#4b618c] hover:bg-[#252d4f]"
            }`}
          >
            指示書分割
          </button>
          {featureFlags.feat_parking_image_push && parkingImageUrl && (
            <button
              type="button"
              onClick={() => setShowParkingModal(true)}
              className="px-2 py-0.5 bg-[#4e4c73]/95 hover:bg-[#5c5a86] border border-[#8481b3] text-white text-[10px] font-bold flex items-center gap-1 rounded-[2px] shadow"
            >
              <ImageIcon className="w-3 h-3" />
              駐車図
            </button>
          )}
          <button
            type="button"
            onClick={onRequestToggleFullScreen}
            className="p-1 bg-[#181e36]/90 hover:bg-[#252d4f] border border-[#4b618c] text-zinc-100 rounded-[2px] shadow"
            title={
              isFullScreenMap
                ? "通常表示へ戻す (Numpad - 長押し)"
                : "全画面表示 (Numpad + 長押し)"
            }
          >
            {isFullScreenMap ? (
              <Minimize2 className="w-3.5 h-3.5" />
            ) : (
              <Maximize2 className="w-3.5 h-3.5" />
            )}
          </button>
          <button
            type="button"
            onClick={() => onNavigate("dispatch")}
            className="p-1 bg-[#181e36]/90 hover:bg-[#252d4f] border border-[#4b618c] text-zinc-100 rounded-[2px] shadow"
            title="目的地・運行指示書"
          >
            <DtsSearchIcon className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => onNavigate("settings")}
            className="p-1 bg-[#181e36]/90 hover:bg-[#252d4f] border border-[#4b618c] text-zinc-100 rounded-[2px] shadow"
            title="ナビ・設定"
          >
            <Menu className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* DTS-G1D3 運行指示書＋駐車場/観光地画像スプリット表示 (g1d3_img08.jpg) */}
        {splitDispatchMode && (
          <div className="w-[45%] h-full bg-[#101422] border-l border-[#2d334d] flex flex-col p-2 gap-2 text-xs text-white overflow-y-auto shrink-0">
            <div className="flex items-center justify-between border-b border-[#252b42] pb-1">
              <span className="font-bold text-[#64c4ed] truncate">
                {activeOrder?.title || upcomingEvent?.title || "運行指示書・停車地"}
              </span>
              <button
                type="button"
                onClick={() => setSplitDispatchMode(false)}
                className="text-zinc-400 hover:text-white"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
            {parkingImageUrl ? (
              <div className="bg-[#090c14] border border-[#252b42] rounded overflow-hidden">
                <img
                  src={parkingImageUrl}
                  alt="停車地・駐車場案内"
                  className="w-full h-32 object-cover cursor-pointer"
                  onClick={() => setShowParkingModal(true)}
                />
                <div className="px-2 py-1 text-[10px] text-zinc-300 flex items-center justify-between">
                  <span>タップで拡大表示</span>
                  <span className="text-[#64c4ed] font-bold">駐車場/観光地</span>
                </div>
              </div>
            ) : (
              <div className="h-28 bg-[#090c14] border border-dashed border-[#2d334d] rounded flex items-center justify-center text-[11px] text-zinc-400">
                駐車場・停車地画像は未配信です
              </div>
            )}
            <div className="flex gap-1.5 overflow-x-auto pb-1">
              {[
                { label: "出発", city: srcCity || "未設定" },
                { label: "経由", city: activeOrder?.notes || "直行" },
                { label: "到着", city: dstCity || "未設定" },
              ].map((step) => (
                <div
                  key={step.label}
                  className="min-w-[84px] bg-[#181d30] border border-[#2e3552] rounded-[2px] p-1.5 shrink-0"
                >
                  <div className="text-[9px] text-[#64c4ed] font-bold">{step.label}</div>
                  <div className="text-[11px] font-bold truncate">{step.city}</div>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>

      {/* Parking / Convoy Guide Image Modal */}
      {showParkingModal && parkingImageUrl && (
        <div className="absolute inset-0 z-30 bg-black/85 flex flex-col p-3">
          <div className="flex items-center justify-between pb-2">
            <span className="text-xs font-bold text-[#64c4ed] flex items-center gap-1.5">
              <ImageIcon className="w-4 h-4" />
              駐車場案内画像 ({activeOrder?.title || upcomingEvent?.title})
            </span>
            <button
              type="button"
              onClick={() => setShowParkingModal(false)}
              className="px-2.5 py-1 bg-[#4e4c73] hover:bg-[#5c5a86] text-white text-xs font-bold flex items-center gap-1 rounded-[2px]"
            >
              <X className="w-3.5 h-3.5" />
              閉じる
            </button>
          </div>
          <div className="flex-1 bg-[#0c0f1a] border border-[#2a2e45] flex items-center justify-center overflow-hidden">
            <img
              src={parkingImageUrl}
              alt="Parking Guide"
              className="max-w-full max-h-full object-contain"
            />
          </div>
        </div>
      )}
    </div>
  );
};
