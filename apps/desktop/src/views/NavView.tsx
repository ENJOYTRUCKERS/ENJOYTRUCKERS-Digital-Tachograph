import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { AlertTriangle, Image as ImageIcon, X } from "lucide-react";
import { playDtsChime, speakJapanese } from "../lib/voiceEngine";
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
  voiceEnabled?: boolean;
  onRequestToggleFullScreen: () => void;
  onNavigate: (view: DtsViewId) => void;
}

export const NavView: React.FC<NavViewProps> = ({
  portalUrl,
  iframeRef,
  isVisible = true,
  telemetry,
  featureFlags,
  isFullScreenMap: _isFullScreenMap,
  hazardWarningText,
  activeOrder,
  upcomingEvent,
  voiceEnabled = true,
  onRequestToggleFullScreen,
  onNavigate,
}) => {
  const [showParkingModal, setShowParkingModal] = useState(false);
  const [splitDispatchMode, setSplitDispatchMode] = useState(false);
  const [local3dBridge, setLocal3dBridge] = useState<{
    baseUrl?: string | null;
    token?: string;
    quality?: string;
    enabled?: boolean;
    games?: string[];
  } | null>(null);

  useEffect(() => {
    let alive = true;
    invoke<{
      available: boolean;
      enabled: boolean;
      baseUrl: string | null;
      token: string;
      quality: string;
      games: string[];
      cacheBytes: number;
      maxCacheBytes: number;
    }>("get_local_3d_status")
      .then((status) => {
        if (!alive || !status?.baseUrl) return;
        setLocal3dBridge(status);
        iframeRef.current?.contentWindow?.postMessage(
          {
            type: "ENJOY_LOCAL_3D_BRIDGE",
            payload: status,
          },
          "*"
        );
      })
      .catch(() => {
        // Running outside Tauri (web preview) — local 3D stays gracefully disabled
      });
    return () => {
      alive = false;
    };
  }, [iframeRef]);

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

  // Unified command bridge from embedded DTS-G1D3 nav menu (eliminates duplicate floating toolbar)
  useEffect(() => {
    const onMsg = (ev: MessageEvent) => {
      const msg = ev.data;
      if (!msg || typeof msg !== "object") return;
      if (msg.type === "ENJOY_NAV_VOICE_CUE" && msg.payload) {
        if (!voiceEnabled) return;
        const cue = msg.payload as {
          textJa?: string;
          chime?: "none" | "confirm" | "warning" | "alarm";
          priority?: "low" | "normal" | "high";
        };
        if (cue.chime && cue.chime !== "none") {
          playDtsChime(cue.chime, true);
        }
        if (cue.textJa) {
          void speakJapanese(cue.textJa, true, {
            interrupt: cue.priority === "high",
          });
        }
        return;
      }
      if (msg.type !== "ENJOY_NAV_UI_COMMAND") {
        return;
      }
      switch (msg.command) {
        case "toggle_split_dispatch":
          setSplitDispatchMode((v) => !v);
          break;
        case "open_parking":
          if (featureFlags.feat_parking_image_push && parkingImageUrl) {
            setShowParkingModal(true);
          }
          break;
        case "toggle_fullscreen":
          onRequestToggleFullScreen();
          break;
        case "open_dispatch":
          onNavigate("dispatch");
          break;
        case "open_settings":
          onNavigate("settings");
          break;
        default:
          break;
      }
    };
    window.addEventListener("message", onMsg);
    return () => window.removeEventListener("message", onMsg);
  }, [
    featureFlags.feat_parking_image_push,
    onNavigate,
    onRequestToggleFullScreen,
    parkingImageUrl,
    voiceEnabled,
  ]);

  return (
    <div
      className={
        isVisible
          ? "flex-1 bg-black relative flex flex-col overflow-hidden min-h-0"
          : "hidden pointer-events-none"
      }
    >
      {hazardWarningText && (
        <div className="absolute top-2 left-16 z-20 px-2.5 py-1 bg-red-600/95 text-white text-xs font-bold flex items-center gap-1.5 shadow animate-pulse">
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
            if (local3dBridge?.baseUrl) {
              win.postMessage(
                { type: "ENJOY_LOCAL_3D_BRIDGE", payload: local3dBridge },
                "*"
              );
            }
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
                  hasParkingImage: Boolean(
                    featureFlags.feat_parking_image_push && parkingImageUrl
                  ),
                },
              },
              "*"
            );
          }}
          className={
            splitDispatchMode
              ? "w-[55%] h-full border-0 min-h-0"
              : "w-full flex-1 border-0 min-h-0"
          }
          title="ENJOYTRUCKERS Live Navigation"
        />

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
