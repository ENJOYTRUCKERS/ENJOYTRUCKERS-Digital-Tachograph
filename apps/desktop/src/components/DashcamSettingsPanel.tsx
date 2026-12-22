import React, { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Activity,
  HardDrive,
  Play,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Square,
  Video,
} from "lucide-react";

interface MirrorRoiRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

interface DashcamConfigState {
  suppressOnRest: boolean;
  suppressOnBreak: boolean;
  suppressOnReturn: boolean;
  preEventSec: number;
  postEventSec: number;
  sdxcCapacityGb: number;
  qualityPreset: string;
  storageDir: string | null;
  maxStorageGb: number;
  recordGameAudio: boolean;
  cpuGuardThresholdPct: number;
  autoUploadOnEvent: boolean;
  mirrorRoi: {
    left: MirrorRoiRect | null;
    right: MirrorRoiRect | null;
  };
  cameras: any[];
}

interface DashcamRuntimeMetrics {
  ringActive: boolean;
  pausedReason: string | null;
  activePreset: string;
  degradedByGuard: boolean;
  cpuUsagePct: number;
  ringSegmentCount: number;
  ringDiskBytes: number;
  maxStorageBytes: number;
  estimatedHoursCapacity: number;
  droppedFrames: number;
  encodedFrames: number;
  windowFound: boolean;
  hdrEnabled: boolean;
  storageDirResolved: string;
  localProtectedClips: number;
}

const DEFAULT_CFG: DashcamConfigState = {
  suppressOnRest: true,
  suppressOnBreak: true,
  suppressOnReturn: true,
  preEventSec: 15,
  postEventSec: 15,
  sdxcCapacityGb: 128,
  qualityPreset: "full_hd_11fps",
  storageDir: null,
  maxStorageGb: 20,
  recordGameAudio: false,
  cpuGuardThresholdPct: 85,
  autoUploadOnEvent: true,
  mirrorRoi: { left: null, right: null },
  cameras: [],
};

function fmtMb(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 MB";
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

const PAUSED_REASON_LABELS: Record<string, string> = {
  waiting_for_game: "ゲーム起動待機中",
  academy_exam_recording: "技能試験録画中のため自動一時停止",
  wgc_start_failed_exclusive_fullscreen:
    "排他フルスクリーンのため取得不可（ボーダーレス推奨）",
  windows_only_capture: "Windows 版デスクトップ専用機能",
  stopped: "停止中",
  "preset:off": "録画OFF",
  "preset:snapshot_only": "静止画フォールバックモード",
};

export const DashcamSettingsPanel: React.FC = () => {
  const [cfg, setCfg] = useState<DashcamConfigState>(DEFAULT_CFG);
  const [metrics, setMetrics] = useState<DashcamRuntimeMetrics | null>(null);
  const [saving, setSaving] = useState(false);
  const [savedMsg, setSavedMsg] = useState<string | null>(null);

  const loadAll = useCallback(async () => {
    try {
      const [loadedCfg, rt] = await Promise.all([
        invoke<DashcamConfigState>("get_dashcam_config"),
        invoke<DashcamRuntimeMetrics>("get_dashcam_runtime_metrics"),
      ]);
      if (loadedCfg) setCfg(loadedCfg);
      if (rt) setMetrics(rt);
    } catch {
      // Browser preview fallback
    }
  }, []);

  useEffect(() => {
    loadAll();
    const timer = window.setInterval(() => {
      invoke<DashcamRuntimeMetrics>("get_dashcam_runtime_metrics")
        .then((rt) => setMetrics(rt))
        .catch(() => {});
    }, 3000);
    return () => window.clearInterval(timer);
  }, [loadAll]);

  const persist = async (next: DashcamConfigState) => {
    setCfg(next);
    setSaving(true);
    setSavedMsg(null);
    try {
      const saved = await invoke<DashcamConfigState>("save_dashcam_config", {
        config: next,
      });
      setCfg(saved);
      const rt = await invoke<DashcamRuntimeMetrics>(
        "get_dashcam_runtime_metrics"
      );
      setMetrics(rt);
      setSavedMsg("保存しました");
      window.setTimeout(() => setSavedMsg(null), 2000);
    } catch {
      setSavedMsg("保存エラー");
    } finally {
      setSaving(false);
    }
  };

  const handleToggleRing = async () => {
    try {
      const rt = metrics?.ringActive
        ? await invoke<DashcamRuntimeMetrics>("stop_dashcam_ring")
        : await invoke<DashcamRuntimeMetrics>("start_dashcam_ring");
      setMetrics(rt);
    } catch {
      // ignore
    }
  };

  const setRoiPreset = (side: "left" | "right", enabled: boolean) => {
    const defaultRect: MirrorRoiRect =
      side === "left"
        ? { x: 0.01, y: 0.06, w: 0.2, h: 0.26 }
        : { x: 0.79, y: 0.06, w: 0.2, h: 0.26 };
    persist({
      ...cfg,
      mirrorRoi: {
        ...cfg.mirrorRoi,
        [side]: enabled ? defaultRect : null,
      },
    });
  };

  const updateRoiField = (
    side: "left" | "right",
    field: keyof MirrorRoiRect,
    value: number
  ) => {
    const current = cfg.mirrorRoi[side] ?? { x: 0.01, y: 0.06, w: 0.2, h: 0.26 };
    persist({
      ...cfg,
      mirrorRoi: {
        ...cfg.mirrorRoi,
        [side]: { ...current, [field]: Math.max(0, Math.min(1, value)) },
      },
    });
  };

  const statusText = metrics?.ringActive
    ? metrics.pausedReason
      ? PAUSED_REASON_LABELS[metrics.pausedReason] || metrics.pausedReason
      : "常時循環録画中（低優先度・ゲーム非干渉）"
    : metrics?.pausedReason
      ? PAUSED_REASON_LABELS[metrics.pausedReason] || metrics.pausedReason
      : "停止中";

  return (
    <div className="bg-[#151828] border border-[#2a2e45] p-2.5 space-y-2.5">
      <div className="flex items-center justify-between gap-2">
        <div className="font-bold text-[#64c4ed] flex items-center gap-1.5">
          <Video className="w-3.5 h-3.5 shrink-0" />
          <span>DTS-G1D3 ゼロインパクト証拠ドラレコ</span>
        </div>
        <div className="flex items-center gap-1.5">
          {savedMsg && (
            <span className="text-[10px] text-emerald-400 font-bold">
              {savedMsg}
            </span>
          )}
          <button
            type="button"
            onClick={handleToggleRing}
            className={`px-2 py-1 text-[10px] font-bold rounded-[2px] flex items-center gap-1 ${
              metrics?.ringActive
                ? "bg-rose-600/80 hover:bg-rose-500 text-white"
                : "bg-[#0c6b73] hover:bg-[#108690] text-white"
            }`}
          >
            {metrics?.ringActive ? (
              <>
                <Square className="w-3 h-3" />
                <span>録画停止</span>
              </>
            ) : (
              <>
                <Play className="w-3 h-3" />
                <span>録画開始</span>
              </>
            )}
          </button>
        </div>
      </div>

      {/* Runtime metrics */}
      <div className="grid grid-cols-4 gap-1.5 text-[10px] bg-[#0e101c] border border-[#25283d] p-2">
        <div>
          <div className="text-zinc-500 flex items-center gap-1">
            <Activity className="w-3 h-3" />
            状態
          </div>
          <div className="font-bold text-zinc-200 truncate" title={statusText}>
            {statusText}
          </div>
        </div>
        <div>
          <div className="text-zinc-500">ローカル使用 / 上限</div>
          <div className="font-mono font-bold text-[#5ce1ec]">
            {fmtMb(metrics?.ringDiskBytes || 0)} / {cfg.maxStorageGb}GB
          </div>
        </div>
        <div>
          <div className="text-zinc-500">録画可能目安</div>
          <div className="font-mono font-bold text-emerald-400">
            約 {metrics?.estimatedHoursCapacity?.toFixed(1) || "11.0"} 時間
          </div>
        </div>
        <div>
          <div className="text-zinc-500">CPU / 破棄フレーム</div>
          <div className="font-mono font-bold text-zinc-200">
            {(metrics?.cpuUsagePct || 0).toFixed(0)}% /{" "}
            {metrics?.droppedFrames || 0}
          </div>
        </div>
      </div>

      <p className="text-[10px] text-zinc-400 leading-snug flex items-center gap-1">
        <ShieldCheck className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
        <span>
          実 Web カメラ・マイクは一切使用しません。Windows Graphics Capture
          でゲーム画面のみを枠線なし・低優先度で録画し、FPS 低下を防ぎます。
        </span>
      </p>

      {/* Preset & SDXC quota */}
      <div className="grid grid-cols-2 gap-2 text-[11px]">
        <label className="space-y-1">
          <span className="text-zinc-400 text-[10px] block">
            画質・フレームレートプリセット
          </span>
          <select
            value={cfg.qualityPreset}
            disabled={saving}
            onChange={(e) => persist({ ...cfg, qualityPreset: e.target.value })}
            className="w-full bg-[#0e101c] border border-[#2d324d] px-2 py-1 text-[11px] text-white"
          >
            <option value="full_hd_11fps">
              実機同等 1080p @ 11fps（推奨・4Mbps）
            </option>
            <option value="hd_10fps">省負荷 720p @ 10fps（2.2Mbps）</option>
            <option value="snapshot_only">超軽量（静止画のみ）</option>
            <option value="off">録画OFF</option>
          </select>
        </label>
        <label className="space-y-1">
          <span className="text-zinc-400 text-[10px] flex items-center gap-1">
            <HardDrive className="w-3 h-3" />
            ローカル常時録画容量（SDXC 相当）
          </span>
          <select
            value={cfg.maxStorageGb}
            disabled={saving}
            onChange={(e) =>
              persist({ ...cfg, maxStorageGb: Number(e.target.value) || 20 })
            }
            className="w-full bg-[#0e101c] border border-[#2d324d] px-2 py-1 text-[11px] text-white"
          >
            <option value={5}>5 GB（約 2.8 時間）</option>
            <option value={20}>20 GB（約 11 時間・標準）</option>
            <option value={50}>50 GB（約 28 時間）</option>
            <option value={128}>128 GB（約 71 時間）</option>
            <option value={256}>256 GB（約 142 時間）</option>
          </select>
        </label>
      </div>

      {/* Suppression & guard checkboxes */}
      <div className="grid grid-cols-3 gap-1.5 text-[10px]">
        {[
          { key: "suppressOnRest" as const, label: "休息中は撮影抑止" },
          { key: "suppressOnBreak" as const, label: "休憩中は撮影抑止" },
          { key: "suppressOnReturn" as const, label: "帰庫中は撮影抑止" },
          { key: "autoUploadOnEvent" as const, label: "衝撃時自動送信" },
          { key: "recordGameAudio" as const, label: "ゲーム音同梱(マイク不使用)" },
        ].map((item) => (
          <button
            key={item.key}
            type="button"
            onClick={() => persist({ ...cfg, [item.key]: !cfg[item.key] })}
            className={`px-2 py-1 border text-left font-bold flex items-center justify-between ${
              cfg[item.key]
                ? "bg-[#193044] border-[#3ca4d4] text-white"
                : "bg-[#0e101c] border-[#25283d] text-zinc-500"
            }`}
          >
            <span className="truncate">{item.label}</span>
            <span className="ml-1">{cfg[item.key] ? "ON" : "OFF"}</span>
          </button>
        ))}
        <button
          type="button"
          onClick={loadAll}
          className="px-2 py-1 border bg-[#0e101c] border-[#25283d] text-zinc-300 font-bold flex items-center justify-center gap-1 hover:bg-[#1a1e30]"
        >
          <RefreshCw className="w-3 h-3" />
          <span>状態更新</span>
        </button>
      </div>

      {/* Optional Mirror ROI (zero extra game load) */}
      <div className="bg-[#0e101c] border border-[#25283d] p-2 space-y-1.5 text-[10px]">
        <div className="flex items-center justify-between">
          <span className="font-bold text-zinc-300">
            任意ミラー切り出し ROI（再生時CH3/CH4・走行負荷0%）
          </span>
          <button
            type="button"
            onClick={() =>
              persist({ ...cfg, mirrorRoi: { left: null, right: null } })
            }
            className="text-zinc-400 hover:text-white flex items-center gap-1"
          >
            <RotateCcw className="w-3 h-3" />
            <span>未接続に戻す</span>
          </button>
        </div>
        <div className="grid grid-cols-2 gap-2">
          {(["left", "right"] as const).map((side) => {
            const rect = cfg.mirrorRoi[side];
            return (
              <div key={side} className="space-y-1 border border-[#25283d] p-1.5">
                <div className="flex items-center justify-between">
                  <span className="font-bold text-zinc-200">
                    {side === "left" ? "CH3 左ミラー" : "CH4 右ミラー"}
                  </span>
                  <button
                    type="button"
                    onClick={() => setRoiPreset(side, !rect)}
                    className={`px-1.5 py-0.5 text-[9px] font-bold ${
                      rect
                        ? "bg-emerald-600 text-white"
                        : "bg-zinc-700 text-zinc-300"
                    }`}
                  >
                    {rect ? "有効" : "未接続"}
                  </button>
                </div>
                {rect && (
                  <div className="grid grid-cols-4 gap-1">
                    {(["x", "y", "w", "h"] as const).map((f) => (
                      <label key={f} className="flex flex-col text-[9px] text-zinc-400">
                        {f.toUpperCase()}
                        <input
                          type="number"
                          step="0.01"
                          min="0"
                          max="1"
                          value={rect[f]}
                          onChange={(e) =>
                            updateRoiField(
                              side,
                              f,
                              parseFloat(e.target.value) || 0
                            )
                          }
                          className="bg-[#151828] border border-[#2d324d] px-1 py-0.5 text-white font-mono"
                        />
                      </label>
                    ))}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>

      {metrics?.storageDirResolved && (
        <div className="text-[9px] text-zinc-500 font-mono truncate">
          保存先: {metrics.storageDirResolved}
        </div>
      )}
    </div>
  );
};
