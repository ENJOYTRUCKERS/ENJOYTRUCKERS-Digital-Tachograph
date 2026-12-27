import React, { useEffect, useState } from "react";
import { Check, LayoutGrid, Move, RotateCcw, SlidersHorizontal, X } from "lucide-react";
import type { InCabProfile } from "../../types/tachograph";
import {
  PLACEMENT_QUICK_PRESETS,
  profileToNormalized,
  scalePresetToViewport,
} from "../../lib/inCabPresets";

interface InCabPlacementOverlayProps {
  profile: InCabProfile;
  truckId: string;
  placementHotkey?: string;
  onChangeProfile: (next: InCabProfile) => void;
  onSaveProfile: (truckId: string, next: InCabProfile) => void;
  onResetProfile: () => void;
  onClose: () => void;
}

const DEFAULT_CORNERS: [[number, number], [number, number], [number, number], [number, number]] = [
  [0, 0],
  [0, 0],
  [0, 0],
  [0, 0],
];

export const InCabPlacementOverlay: React.FC<InCabPlacementOverlayProps> = ({
  profile,
  truckId,
  placementHotkey = "Alt+P",
  onChangeProfile,
  onSaveProfile,
  onResetProfile,
  onClose,
}) => {
  const [draggingCorner, setDraggingCorner] = useState<number | null>(null);
  const [dragStart, setDragStart] = useState<{
    mx: number;
    my: number;
    baseOffsets: [[number, number], [number, number], [number, number], [number, number]];
  } | null>(null);

  // Keyboard placement controls
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) {
        return;
      }
      const step = e.shiftKey ? 10 : 2;
      if (e.altKey && (e.key === "q" || e.key === "Q")) {
        e.preventDefault();
        onResetProfile();
      } else if (e.key === "Enter") {
        e.preventDefault();
        const normalized = profileToNormalized(
          profile,
          window.innerWidth || 1920,
          window.innerHeight || 1080
        );
        onSaveProfile(truckId.trim() || "default", normalized);
        onClose();
      } else if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        onChangeProfile({ ...profile, y: profile.y - step });
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        onChangeProfile({ ...profile, y: profile.y + step });
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        onChangeProfile({ ...profile, x: profile.x - step });
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        onChangeProfile({ ...profile, x: profile.x + step });
      } else if (e.key === "a" || e.key === "A") {
        e.preventDefault();
        onChangeProfile({
          ...profile,
          tilt_y_deg: Math.max(-35, profile.tilt_y_deg - 2),
        });
      } else if (e.key === "d" || e.key === "D") {
        e.preventDefault();
        onChangeProfile({
          ...profile,
          tilt_y_deg: Math.min(35, profile.tilt_y_deg + 2),
        });
      } else if (e.key === "w" || e.key === "W") {
        e.preventDefault();
        onChangeProfile({
          ...profile,
          tilt_x_deg: Math.min(35, profile.tilt_x_deg + 2),
        });
      } else if (e.key === "s" || e.key === "S") {
        e.preventDefault();
        onChangeProfile({
          ...profile,
          tilt_x_deg: Math.max(-35, profile.tilt_x_deg - 2),
        });
      } else if (e.key === "q" || e.key === "Q") {
        e.preventDefault();
        const nextW = Math.min(1200, Math.round(profile.width * 1.04));
        const nextH = Math.round((nextW * 480) / 800);
        onChangeProfile({ ...profile, width: nextW, height: nextH });
      } else if (e.key === "e" || e.key === "E") {
        e.preventDefault();
        const nextW = Math.max(240, Math.round(profile.width * 0.96));
        const nextH = Math.round((nextW * 480) / 800);
        onChangeProfile({ ...profile, width: nextW, height: nextH });
      }
    };
    const onWheel = (e: WheelEvent) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) {
        return;
      }
      e.preventDefault();
      const factor = e.deltaY < 0 ? 1.04 : 0.96;
      const nextW = Math.max(240, Math.min(1200, Math.round(profile.width * factor)));
      const nextH = Math.round((nextW * 480) / 800);
      onChangeProfile({ ...profile, width: nextW, height: nextH });
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("wheel", onWheel);
    };
  }, [profile, truckId, onChangeProfile, onSaveProfile, onResetProfile, onClose]);

  useEffect(() => {
    if (draggingCorner === null || !dragStart) return;
    const onMove = (e: MouseEvent) => {
      const dx = e.clientX - dragStart.mx;
      const dy = e.clientY - dragStart.my;
      const nextOffsets: [[number, number], [number, number], [number, number], [number, number]] = [
        [...dragStart.baseOffsets[0]] as [number, number],
        [...dragStart.baseOffsets[1]] as [number, number],
        [...dragStart.baseOffsets[2]] as [number, number],
        [...dragStart.baseOffsets[3]] as [number, number],
      ];
      nextOffsets[draggingCorner] = [
        Math.round(dragStart.baseOffsets[draggingCorner][0] + dx),
        Math.round(dragStart.baseOffsets[draggingCorner][1] + dy),
      ];
      onChangeProfile({ ...profile, corner_offsets: nextOffsets });
    };
    const onUp = () => {
      setDraggingCorner(null);
      setDragStart(null);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, [draggingCorner, dragStart, onChangeProfile, profile]);

  const corners = profile.corner_offsets ?? DEFAULT_CORNERS;
  const cornerPositions = [
    { label: "左上", left: profile.x + corners[0][0], top: profile.y + corners[0][1] },
    { label: "右上", left: profile.x + profile.width + corners[1][0], top: profile.y + corners[1][1] },
    { label: "右下", left: profile.x + profile.width + corners[2][0], top: profile.y + profile.height + corners[2][1] },
    { label: "左下", left: profile.x + corners[3][0], top: profile.y + profile.height + corners[3][1] },
  ];

  const effectiveTruckKey = truckId.trim() || "default";

  return (
    <div className="fixed inset-0 z-40 pointer-events-none select-none">
      {/* Subtle placement frame border */}
      <div
        className="absolute border-2 border-dashed border-[#ff1155] pointer-events-none"
        style={{
          left: profile.x,
          top: profile.y,
          width: profile.width,
          height: profile.height,
        }}
      />

      {/* 4 draggable corner handles */}
      {cornerPositions.map((pos, idx) => (
        <button
          key={pos.label}
          type="button"
          aria-label={`${pos.label}コーナーを調整`}
          onMouseDown={(e) => {
            e.preventDefault();
            setDraggingCorner(idx);
            setDragStart({
              mx: e.clientX,
              my: e.clientY,
              baseOffsets: [
                [...corners[0]] as [number, number],
                [...corners[1]] as [number, number],
                [...corners[2]] as [number, number],
                [...corners[3]] as [number, number],
              ],
            });
          }}
          style={{ left: pos.left - 10, top: pos.top - 10 }}
          className="pointer-events-auto absolute w-5 h-5 rounded-full bg-[#ff1155] hover:bg-[#ff3377] border-2 border-white shadow cursor-grab active:cursor-grabbing"
          title={`${pos.label}をドラッグしてパース変形`}
        />
      ))}

      {/* Compact Adjustment HUD */}
      <div className="pointer-events-auto fixed bottom-3 left-1/2 -translate-x-1/2 w-[min(640px,96vw)] rounded-xl bg-[#121217]/95 backdrop-blur-xl border border-[#ff1155]/50 shadow-2xl p-3 text-xs text-white space-y-2.5">
        <div className="flex items-center justify-between gap-2 border-b border-white/10 pb-1.5">
          <div className="flex items-center gap-1.5 font-bold">
            <SlidersHorizontal className="w-4 h-4 text-[#ff1155]" />
            <span>インキャブ 3D 配置調整モード</span>
            <span className="ml-1 px-1.5 py-0.5 rounded bg-white/10 font-mono text-[10px] text-zinc-200">
              {effectiveTruckKey}
            </span>
          </div>
          <span className="text-[10px] text-zinc-300 inline-flex items-center gap-1">
            <Move className="w-3 h-3" />
            ホイール:サイズ / A・D:回転 / W・S:傾き / 矢印:移動 / Enter:確定 / Esc・{placementHotkey}:戻す
          </span>
        </div>

        {/* One-click quick placement presets */}
        <div className="flex flex-wrap items-center gap-1.5 text-[10px]">
          <span className="inline-flex items-center gap-1 text-zinc-300 font-bold shrink-0">
            <LayoutGrid className="w-3 h-3 text-[#ff1155]" />
            <span>クイック配置:</span>
          </span>
          {PLACEMENT_QUICK_PRESETS.map((opt) => (
            <button
              key={opt.id}
              type="button"
              onClick={() => {
                const vw = typeof window !== "undefined" ? window.innerWidth || 1920 : 1920;
                const vh = typeof window !== "undefined" ? window.innerHeight || 1080 : 1080;
                const scaled = scalePresetToViewport(opt.preset, effectiveTruckKey, vw, vh);
                onChangeProfile({
                  ...profile,
                  x: scaled.x,
                  y: scaled.y,
                  width: scaled.width,
                  height: scaled.height,
                  rel_x: scaled.rel_x,
                  rel_y: scaled.rel_y,
                  rel_w: scaled.rel_w,
                  rel_h: scaled.rel_h,
                  tilt_x_deg: scaled.tilt_x_deg,
                  tilt_y_deg: scaled.tilt_y_deg,
                  rotate_z_deg: scaled.rotate_z_deg,
                  corner_offsets: null,
                });
              }}
              className="px-2 py-0.5 rounded bg-white/10 hover:bg-[#ff1155]/30 border border-white/15 hover:border-[#ff1155]/60 text-zinc-100 font-bold"
            >
              {opt.label}
            </button>
          ))}
        </div>

        <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-[11px]">
          <label className="space-y-0.5">
            <div className="flex justify-between text-zinc-300">
              <span>上下傾き</span>
              <span className="font-mono tabular-nums">{profile.tilt_x_deg}°</span>
            </div>
            <input
              type="range"
              min={-35}
              max={35}
              value={profile.tilt_x_deg}
              onChange={(e) =>
                onChangeProfile({ ...profile, tilt_x_deg: Number(e.target.value) })
              }
              className="w-full accent-[#ff1155]"
            />
          </label>
          <label className="space-y-0.5">
            <div className="flex justify-between text-zinc-300">
              <span>左右傾き</span>
              <span className="font-mono tabular-nums">{profile.tilt_y_deg}°</span>
            </div>
            <input
              type="range"
              min={-35}
              max={35}
              value={profile.tilt_y_deg}
              onChange={(e) =>
                onChangeProfile({ ...profile, tilt_y_deg: Number(e.target.value) })
              }
              className="w-full accent-[#ff1155]"
            />
          </label>
          <label className="space-y-0.5">
            <div className="flex justify-between text-zinc-300">
              <span>回転 Z</span>
              <span className="font-mono tabular-nums">{profile.rotate_z_deg}°</span>
            </div>
            <input
              type="range"
              min={-25}
              max={25}
              value={profile.rotate_z_deg}
              onChange={(e) =>
                onChangeProfile({ ...profile, rotate_z_deg: Number(e.target.value) })
              }
              className="w-full accent-[#ff1155]"
            />
          </label>
          <label className="space-y-0.5">
            <div className="flex justify-between text-zinc-300">
              <span>揺れ連動</span>
              <span className="font-mono tabular-nums">
                {Math.round(profile.cabin_shake_strength * 100)}%
              </span>
            </div>
            <input
              type="range"
              min={0}
              max={150}
              value={Math.round(profile.cabin_shake_strength * 100)}
              onChange={(e) =>
                onChangeProfile({
                  ...profile,
                  cabin_shake_strength: Number(e.target.value) / 100,
                })
              }
              className="w-full accent-[#ff1155]"
            />
          </label>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() =>
                onChangeProfile({ ...profile, dimmer_enabled: !profile.dimmer_enabled })
              }
              className={`px-2 py-1 rounded text-[11px] font-bold border ${
                profile.dimmer_enabled
                  ? "bg-[#ff1155]/20 border-[#ff1155] text-white"
                  : "bg-white/5 border-white/10 text-zinc-400"
              }`}
            >
              夜間ディマー {profile.dimmer_enabled ? "ON" : "OFF"}
            </button>
            <button
              type="button"
              onClick={() =>
                onChangeProfile({ ...profile, hide_on_pause: !profile.hide_on_pause })
              }
              className={`px-2 py-1 rounded text-[11px] font-bold border ${
                profile.hide_on_pause
                  ? "bg-[#ff1155]/20 border-[#ff1155] text-white"
                  : "bg-white/5 border-white/10 text-zinc-400"
              }`}
            >
              ポーズ非表示 {profile.hide_on_pause ? "ON" : "OFF"}
            </button>
          </div>

          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={onResetProfile}
              className="px-2.5 py-1 rounded bg-white/10 hover:bg-white/15 text-zinc-200 font-bold inline-flex items-center gap-1"
            >
              <RotateCcw className="w-3.5 h-3.5" />
              <span>初期化</span>
            </button>
            <button
              type="button"
              onClick={() => {
                const vw = typeof window !== "undefined" ? window.innerWidth || 1920 : 1920;
                const vh = typeof window !== "undefined" ? window.innerHeight || 1080 : 1080;
                onSaveProfile(effectiveTruckKey, profileToNormalized(profile, vw, vh));
              }}
              className="px-3 py-1 rounded bg-[#ff1155] hover:bg-[#e00e4b] text-white font-bold inline-flex items-center gap-1"
            >
              <Check className="w-3.5 h-3.5" />
              <span>この車種に保存</span>
            </button>
            <button
              type="button"
              onClick={onClose}
              className="px-2.5 py-1 rounded bg-[#3b3b58] hover:bg-[#49496b] text-white font-bold inline-flex items-center gap-1"
            >
              <X className="w-3.5 h-3.5" />
              <span>完了</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
