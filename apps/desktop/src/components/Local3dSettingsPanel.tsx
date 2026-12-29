import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Box, Trash2, RefreshCw } from "lucide-react";

interface Local3dStatus {
  available: boolean;
  enabled: boolean;
  baseUrl: string | null;
  token: string;
  quality: string;
  games: string[];
  detectedPaths: Record<string, string>;
  cacheBytes: number;
  maxCacheBytes: number;
  cacheDir: string;
}

function formatMb(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 MB";
  const mb = bytes / (1024 * 1024);
  return mb >= 1024 ? `${(mb / 1024).toFixed(2)} GB` : `${mb.toFixed(1)} MB`;
}

export const Local3dSettingsPanel: React.FC = () => {
  const [status, setStatus] = useState<Local3dStatus | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = () => {
    invoke<Local3dStatus>("get_local_3d_status")
      .then((s) => setStatus(s))
      .catch(() => {});
  };

  useEffect(() => {
    refresh();
  }, []);

  if (!status) return null;

  const update = async (patch: {
    enabled?: boolean;
    quality?: string;
    maxCacheMb?: number;
  }) => {
    setBusy(true);
    try {
      const next = await invoke<Local3dStatus>("set_local_3d_settings", {
        config: {
          enabled: patch.enabled ?? status.enabled,
          quality: patch.quality ?? status.quality,
          maxCacheMb:
            patch.maxCacheMb ?? Math.round(status.maxCacheBytes / (1024 * 1024)),
          customEts2Dir: status.detectedPaths.ets2 ?? null,
          customAtsDir: status.detectedPaths.ats ?? null,
        },
      });
      setStatus(next);
    } catch {
      // ignore
    } finally {
      setBusy(false);
    }
  };

  const clearCache = async () => {
    setBusy(true);
    try {
      await invoke<number>("clear_local_3d_cache");
      refresh();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="bg-[#161922] border border-[#2c334a] rounded-[2px] p-3 space-y-2 text-xs text-white">
      <div className="flex items-center justify-between">
        <div className="font-bold text-[#64c4ed] flex items-center gap-1.5">
          <Box className="w-4 h-4" />
          <span>ローカル実データ 3D ワールド（PC 内 `.scs` 直読）</span>
        </div>
        <button
          type="button"
          onClick={refresh}
          className="p-1 text-zinc-400 hover:text-white"
          title="状態更新"
        >
          <RefreshCw className="w-3.5 h-3.5" />
        </button>
      </div>

      <p className="text-[11px] text-zinc-300 leading-snug">
        お使いの PC 内の Steam `.scs` から建物・標識・信号機・路面標示・実トラック／トレーラーを直接読み込みます（外部送信・再配布ゼロ）。
      </p>

      <div className="flex items-center justify-between bg-[#0f121a] border border-[#262b3d] rounded-[2px] px-2.5 py-1.5">
        <span>自動有効化（3Dモード時）</span>
        <button
          type="button"
          disabled={busy || !status.available}
          onClick={() => void update({ enabled: !status.enabled })}
          className={`px-2.5 py-0.5 rounded-[2px] text-[11px] font-bold ${
            status.enabled
              ? "bg-[#0c6b73] text-white"
              : "bg-zinc-800 text-zinc-400"
          }`}
        >
          {!status.available ? "ゲーム未検出" : status.enabled ? "ON" : "OFF"}
        </button>
      </div>

      <div className="grid grid-cols-2 gap-2">
        <label className="flex flex-col gap-1 text-[10px] text-zinc-400">
          描画品質
          <select
            disabled={busy}
            value={status.quality}
            onChange={(e) => void update({ quality: e.target.value })}
            className="bg-[#0f121a] border border-[#2c334a] rounded-[2px] px-2 py-1 text-xs text-white"
          >
            <option value="low">Low（軽量）</option>
            <option value="medium">Medium（標準）</option>
            <option value="high">High（高精細）</option>
            <option value="ultra">Ultra（最高）</option>
          </select>
        </label>
        <label className="flex flex-col gap-1 text-[10px] text-zinc-400">
          キャッシュ上限
          <select
            disabled={busy}
            value={Math.round(status.maxCacheBytes / (1024 * 1024))}
            onChange={(e) => void update({ maxCacheMb: Number(e.target.value) })}
            className="bg-[#0f121a] border border-[#2c334a] rounded-[2px] px-2 py-1 text-xs text-white"
          >
            <option value={512}>512 MB</option>
            <option value={1024}>1 GB</option>
            <option value={2048}>2 GB（推奨）</option>
            <option value={4096}>4 GB</option>
          </select>
        </label>
      </div>

      <div className="flex items-center justify-between text-[11px] bg-[#0f121a] border border-[#262b3d] rounded-[2px] px-2.5 py-1.5">
        <span className="text-zinc-300">
          使用量: {formatMb(status.cacheBytes)} / {formatMb(status.maxCacheBytes)}
        </span>
        <button
          type="button"
          disabled={busy}
          onClick={() => void clearCache()}
          className="px-2 py-0.5 bg-[#4a1d28] hover:bg-[#662535] border border-red-500/50 rounded-[2px] text-[10px] font-bold text-red-100 flex items-center gap-1"
        >
          <Trash2 className="w-3 h-3" />
          キャッシュ削除
        </button>
      </div>

      {status.games.length > 0 && (
        <div className="text-[10px] text-zinc-400 space-y-0.5">
          {Object.entries(status.detectedPaths).map(([g, p]) => (
            <div key={g} className="truncate">
              [{g.toUpperCase()}] {p}
            </div>
          ))}
        </div>
      )}
    </div>
  );
};
