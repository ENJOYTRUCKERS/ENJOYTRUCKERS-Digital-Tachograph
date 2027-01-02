import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  CheckCircle2,
  Copy,
  FlaskConical,
  FolderOpen,
  FolderOutput,
  Globe,
  GraduationCap,
  HardDriveUpload,
  Lock,
  Monitor,
  PackagePlus,
  Power,
  RefreshCw,
  RotateCcw,
  Settings,
  ShieldCheck,
  Smartphone,
  Trash2,
  X,
} from "lucide-react";
import { QrCodeSvg } from "../components/QrCodeSvg";
import { PeripheralManagerPanel } from "../components/PeripheralManagerPanel";
import { DashcamSettingsPanel } from "../components/DashcamSettingsPanel";
import { Local3dSettingsPanel } from "../components/Local3dSettingsPanel";
import { UpdateAndDiagnosticsPanel } from "../components/UpdateAndDiagnosticsPanel";
import type {
  CompanionInfo,
  DesktopFeatureFlags,
  DetectedEarthSource,
  EarthDatasetId,
  EarthExtractProgressEvent,
  EarthSyncProgressEvent,
  EarthSyncReport,
  GameDisplayModeInfo,
  InCabConfig,
  InCabRuntimeState,
  InGameRenderStatus,
  MapPlayerVisibility,
  MonitorInfo,
  OverlayState,
  TelemetryPortStatus,
  WindowDisplayConfig,
} from "../types/tachograph";

export const DEFAULT_EARTH_LAN_URL = "";

export function resolveEffectiveLanUrlOverride(lanUrl: string): string | null {
  const trimmed = lanUrl.trim();
  if (!trimmed || trimmed === DEFAULT_EARTH_LAN_URL) {
    return null;
  }
  return trimmed;
}

export type TauriInvokeFn = <T>(
  cmd: string,
  args?: Record<string, unknown>
) => Promise<T>;

export function sanitizeEarthError(
  err: unknown,
  secrets: string[] = []
): string {
  let text = err instanceof Error ? err.message : String(err ?? "不明なエラー");
  for (const secret of secrets) {
    const trimmed = secret.trim();
    if (trimmed) {
      text = text.split(trimmed).join("[REDACTED]");
    }
    if (secret && secret !== trimmed) {
      text = text.split(secret).join("[REDACTED]");
    }
  }
  return text;
}

export async function invokeEarthScanSources(
  params: {
    token: string;
    portalUrl?: string;
  },
  invokeFn: TauriInvokeFn = invoke
): Promise<DetectedEarthSource[]> {
  const token = params.token.trim();
  if (!token) {
    throw new Error("ポータル連携ログインが完了していません。");
  }
  try {
    return await invokeFn<DetectedEarthSource[]>("earth_scan_sources", {
      token,
      portalUrl: params.portalUrl?.trim() || null,
    });
  } catch (err) {
    throw new Error(sanitizeEarthError(err, [token]));
  }
}

export async function invokeEarthExtractAndSync(
  params: {
    token: string;
    dataset: EarthDatasetId;
    sourceDirOverride?: string | null;
    modPaths?: string[];
    lanUrlOverride?: string | null;
    exportLocalDir?: string | null;
    portalUrl?: string;
  },
  invokeFn: TauriInvokeFn = invoke
): Promise<EarthSyncReport> {
  const token = params.token.trim();
  if (!token) {
    throw new Error("ポータル連携ログインが完了していません。");
  }
  const modPaths = (params.modPaths ?? [])
    .map((p) => p.trim())
    .filter(Boolean);
  const exportLocalDir = params.exportLocalDir?.trim() || null;
  const lanUrlOverride = exportLocalDir
    ? null
    : params.lanUrlOverride?.trim() || null;

  try {
    return await invokeFn<EarthSyncReport>("earth_extract_and_lan_sync", {
      token,
      dataset: params.dataset,
      sourceDirOverride: params.sourceDirOverride?.trim() || null,
      modPaths,
      lanUrlOverride,
      exportLocalDir,
      portalUrl: params.portalUrl?.trim() || null,
    });
  } catch (err) {
    throw new Error(sanitizeEarthError(err, [token]));
  }
}

const DATASET_OPTIONS: { id: EarthDatasetId; label: string }[] = [
  { id: "ets2", label: "ETS2" },
  { id: "ats", label: "ATS" },
  { id: "sakurajimap", label: "SAKURAJIMAP (Mod)" },
];

const PHASE_LABELS: Record<string, string> = {
  mount: "アーカイブ読込",
  defs: "定義・ロケール解析",
  parse_sectors: "3Dセクタ解析",
  write_chunks: "EJC1 3Dチャンク生成",
  write_2d: "E2D1 2Dタイル生成",
  write_nav: "3Dナビグラフ・POI生成",
  manifest: "SHA-256 マニフェスト検証",
  create_session: "LANセッション作成",
  uploading: "1Gbps LAN 差分転送",
  commit: "アトミック公開",
  export_local: "ローカルフォルダ書き出し",
  done: "完了",
};

function formatPhaseLabel(phase: string): string {
  return PHASE_LABELS[phase] ?? phase;
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }
  if (bytes >= 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }
  if (bytes >= 1024) {
    return `${(bytes / 1024).toFixed(1)} KB`;
  }
  return `${Math.round(bytes)} B`;
}

function formatMegabytesPerSec(speedMbps: number): string {
  if (!Number.isFinite(speedMbps) || speedMbps <= 0) return "0.0 MB/s";
  return `${(speedMbps / 8).toFixed(1)} MB/s`;
}

interface FounderEarthSyncPanelProps {
  telemetryToken: string;
  portalUrl: string;
}

const FounderEarthSyncPanel: React.FC<FounderEarthSyncPanelProps> = ({
  telemetryToken,
  portalUrl,
}) => {
  const [dataset, setDataset] = useState<EarthDatasetId>("ets2");
  const [lanUrl, setLanUrl] = useState<string>(DEFAULT_EARTH_LAN_URL);
  const [sourceDirOverride, setSourceDirOverride] = useState<string>("");
  const [modPaths, setModPaths] = useState<string[]>([]);
  const [detectedSources, setDetectedSources] = useState<DetectedEarthSource[]>(
    []
  );
  const [hasScanned, setHasScanned] = useState<boolean>(false);
  const [isScanning, setIsScanning] = useState<boolean>(false);
  const [isRunning, setIsRunning] = useState<boolean>(false);
  const [extractProgress, setExtractProgress] =
    useState<EarthExtractProgressEvent | null>(null);
  const [syncProgress, setSyncProgress] =
    useState<EarthSyncProgressEvent | null>(null);
  const [syncReport, setSyncReport] = useState<EarthSyncReport | null>(null);
  const [errorText, setErrorText] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const unlistenExtract = listen<EarthExtractProgressEvent>(
      "earth_extract_progress",
      (event) => {
        if (active) {
          setExtractProgress(event.payload);
        }
      }
    ).catch(() => () => {});

    const unlistenSync = listen<EarthSyncProgressEvent>(
      "earth_sync_progress",
      (event) => {
        if (active) {
          setSyncProgress(event.payload);
        }
      }
    ).catch(() => () => {});

    return () => {
      active = false;
      unlistenExtract.then((fn) => fn());
      unlistenSync.then((fn) => fn());
    };
  }, []);

  const matchedSource =
    detectedSources.find((src) => src.dataset === dataset) ?? null;

  const handleScanSources = async () => {
    if (isScanning || isRunning) return;
    setErrorText(null);
    setIsScanning(true);
    try {
      const sources = await invokeEarthScanSources({
        token: telemetryToken,
        portalUrl,
      });
      setDetectedSources(sources);
      setHasScanned(true);
    } catch (err) {
      setErrorText(sanitizeEarthError(err, [telemetryToken]));
    } finally {
      setIsScanning(false);
    }
  };

  const handlePickSourceDir = async () => {
    try {
      const selected = await openDialog({
        directory: true,
        multiple: false,
        title: "ゲームまたは展開済みソースフォルダを選択",
      });
      if (typeof selected === "string" && selected.trim()) {
        setSourceDirOverride(selected.trim());
      }
    } catch (err) {
      setErrorText(sanitizeEarthError(err, [telemetryToken]));
    }
  };

  const handlePickModFiles = async () => {
    try {
      const selected = await openDialog({
        directory: false,
        multiple: true,
        title: "Mod (.scs) ファイルを選択",
        filters: [{ name: "SCS Archive", extensions: ["scs"] }],
      });
      if (!selected) return;
      const incoming = Array.isArray(selected) ? selected : [selected];
      setModPaths((prev) => {
        const next = [...prev];
        for (const item of incoming) {
          const clean = item.trim();
          if (clean && !next.includes(clean)) {
            next.push(clean);
          }
        }
        return next;
      });
    } catch (err) {
      setErrorText(sanitizeEarthError(err, [telemetryToken]));
    }
  };

  const handleRunLanSync = async () => {
    if (isRunning) return;
    setErrorText(null);
    setSyncReport(null);
    setExtractProgress(null);
    setSyncProgress(null);
    setIsRunning(true);
    try {
      const report = await invokeEarthExtractAndSync({
        token: telemetryToken,
        dataset,
        sourceDirOverride: sourceDirOverride || null,
        modPaths,
        lanUrlOverride: resolveEffectiveLanUrlOverride(lanUrl),
        exportLocalDir: null,
        portalUrl,
      });
      setSyncReport(report);
    } catch (err) {
      setErrorText(sanitizeEarthError(err, [telemetryToken]));
    } finally {
      setIsRunning(false);
    }
  };

  const handleRunLocalExport = async () => {
    if (isRunning) return;
    setErrorText(null);
    try {
      const selected = await openDialog({
        directory: true,
        multiple: false,
        title: "書き出し先フォルダを選択 (USB / rsync 用)",
      });
      if (!selected || Array.isArray(selected)) return;

      setSyncReport(null);
      setExtractProgress(null);
      setSyncProgress(null);
      setIsRunning(true);
      try {
        const report = await invokeEarthExtractAndSync({
          token: telemetryToken,
          dataset,
          sourceDirOverride: sourceDirOverride || null,
          modPaths,
          lanUrlOverride: null,
          exportLocalDir: selected,
          portalUrl,
        });
        setSyncReport(report);
      } finally {
        setIsRunning(false);
      }
    } catch (err) {
      setErrorText(sanitizeEarthError(err, [telemetryToken]));
    }
  };

  const activeProgressPercent = (() => {
    if (syncProgress) {
      if (syncProgress.phase === "done") return 100;
      if (syncProgress.totalBytes > 0) {
        return Math.min(
          100,
          Math.max(
            0,
            Math.round((syncProgress.uploadedBytes / syncProgress.totalBytes) * 100)
          )
        );
      }
      if (syncProgress.totalFiles > 0) {
        return Math.min(
          100,
          Math.max(
            0,
            Math.round(
              ((syncProgress.uploadedFiles + syncProgress.reusedFiles) /
                syncProgress.totalFiles) *
                100
            )
          )
        );
      }
      return 10;
    }
    if (extractProgress) {
      return Math.min(100, Math.max(0, Math.round(extractProgress.percent)));
    }
    return 0;
  })();

  const activePhaseLabel = syncProgress
    ? formatPhaseLabel(syncProgress.phase)
    : extractProgress
    ? formatPhaseLabel(extractProgress.phase)
    : "待機中";

  return (
    <div className="bg-[#1b142c] border border-purple-500/40 p-2.5 space-y-2.5">
      <div className="flex items-start justify-between gap-2 border-b border-purple-500/25 pb-2">
        <div className="min-w-0">
          <div className="font-bold text-purple-200 flex items-center gap-1.5">
            <Globe className="w-3.5 h-3.5 shrink-0 text-[#ff1155]" />
            <span>ENJOY Earth マップ抽出・LAN同期 (Founder限定)</span>
          </div>
          <p className="text-[11px] text-zinc-300 mt-0.5 leading-snug">
            SCSゲームデータから著作権クリーンな3D/2D/ナビデータを抽出し、1Gbps LAN 差分同期またはオフライン書き出しを行います。
          </p>
        </div>
        <span className="shrink-0 inline-flex items-center gap-1 px-2 py-0.5 rounded-[2px] bg-[#ff1155]/15 border border-[#ff1155]/40 text-[#ff6692] text-[10px] font-bold">
          <ShieldCheck className="w-3 h-3" />
          <span>3層認可保護</span>
        </span>
      </div>

      {/* Dataset Selector & Steam Scan */}
      <div className="grid grid-cols-2 gap-2">
        <div className="bg-[#141519] border border-[#2a2c32] p-2 space-y-1.5">
          <div className="text-[11px] font-bold text-[#64c4ed]">
            抽出対象データセット
          </div>
          <div className="flex flex-wrap gap-1">
            {DATASET_OPTIONS.map((opt) => {
              const active = dataset === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  disabled={isRunning}
                  onClick={() => setDataset(opt.id)}
                  className={`px-2 py-1 text-[11px] font-bold rounded-[2px] border transition-colors ${
                    active
                      ? "bg-[#ff1155] border-[#ff1155] text-white"
                      : "bg-[#0e101c] border-[#2a2e45] text-zinc-300 hover:border-purple-400/60"
                  }`}
                >
                  {opt.label}
                </button>
              );
            })}
          </div>
          {dataset === "sakurajimap" && (
            <div className="bg-[#182235] border border-[#3ca4d4]/40 px-2 py-1 text-[10px] text-sky-200 leading-snug">
              Phase 2: SAKURAJIMAP (1:1・左側通行) の Mod .scs を追加して抽出・LAN同期できます
            </div>
          )}
          <div className="flex items-center gap-1.5 pt-0.5">
            <button
              type="button"
              disabled={isRunning}
              onClick={handlePickSourceDir}
              className="px-2 py-1 bg-[#25283d] hover:bg-[#313552] text-zinc-200 text-[10px] font-bold rounded-[2px] inline-flex items-center gap-1"
            >
              <FolderOpen className="w-3 h-3" />
              <span>ソースフォルダ指定</span>
            </button>
            <button
              type="button"
              disabled={isRunning}
              onClick={handlePickModFiles}
              className="px-2 py-1 bg-[#25283d] hover:bg-[#313552] text-zinc-200 text-[10px] font-bold rounded-[2px] inline-flex items-center gap-1"
            >
              <PackagePlus className="w-3 h-3" />
              <span>Mod .scs 追加</span>
            </button>
          </div>
          {sourceDirOverride && (
            <div className="flex items-center justify-between gap-1 text-[10px] text-zinc-300 bg-[#0a0a0c] border border-[#2a2c32] px-1.5 py-0.5">
              <span className="truncate">指定: {sourceDirOverride}</span>
              <button
                type="button"
                aria-label="ソース指定を解除"
                onClick={() => setSourceDirOverride("")}
                className="text-zinc-400 hover:text-white shrink-0"
              >
                <X className="w-3 h-3" />
              </button>
            </div>
          )}
        </div>

        <div className="bg-[#141519] border border-[#2a2c32] p-2 space-y-1.5">
          <div className="flex items-center justify-between">
            <span className="text-[11px] font-bold text-[#64c4ed]">
              Steam 環境検出
            </span>
            <button
              type="button"
              disabled={isScanning || isRunning || !telemetryToken}
              onClick={handleScanSources}
              className="px-2 py-0.5 bg-[#3ca4d4] hover:bg-[#3393c0] disabled:opacity-50 text-white text-[10px] font-bold rounded-[2px] inline-flex items-center gap-1"
            >
              <RefreshCw
                className={`w-3 h-3 ${isScanning ? "animate-spin" : ""}`}
              />
              <span>Steam環境をスキャン</span>
            </button>
          </div>

          {matchedSource ? (
            <div className="text-[10px] text-zinc-300 space-y-0.5">
              <div className="flex items-center justify-between">
                <span className="font-bold text-white">
                  {matchedSource.dataset.toUpperCase()}
                </span>
                <span className="font-mono tabular-nums text-[#64c4ed]">
                  Build {matchedSource.buildId || "未取得"} / DLC{" "}
                  {matchedSource.dlcNames.length}件
                </span>
              </div>
              <div className="truncate text-zinc-400">
                {matchedSource.gameDir}
              </div>
            </div>
          ) : (
            <div className="text-[10px] text-zinc-400 leading-snug">
              {hasScanned
                ? `${dataset.toUpperCase()} の自動検出なし（手動指定または Mod .scs を追加してください）`
                : "「Steam環境をスキャン」で導入済みビルドIDとDLCを自動確認できます。"}
            </div>
          )}

          {detectedSources.length > 0 && (
            <div className="text-[10px] text-zinc-400 font-mono tabular-nums">
              検出済み:{" "}
              {detectedSources
                .map(
                  (s) =>
                    `${s.dataset.toUpperCase()}(DLC:${s.dlcNames.length})`
                )
                .join(" / ")}
            </div>
          )}
        </div>
      </div>

      {/* Mod .scs list (highlighted for SAKURAJIMAP or when custom mods are attached) */}
      {(dataset === "sakurajimap" || modPaths.length > 0) && (
        <div className="bg-[#141519] border border-[#2a2c32] p-2 space-y-1">
          <div className="flex items-center justify-between text-[11px]">
            <span className="font-bold text-purple-300">
              追加 Mod アーカイブ ({modPaths.length}件)
            </span>
            {dataset === "sakurajimap" && modPaths.length === 0 && (
              <span className="text-[10px] text-amber-300">
                SAKURAJIMAP の .scs ファイルを追加してください
              </span>
            )}
          </div>
          {modPaths.length > 0 && (
            <div className="space-y-1 max-h-20 overflow-y-auto">
              {modPaths.map((modPath) => (
                <div
                  key={modPath}
                  className="flex items-center justify-between gap-2 bg-[#0a0a0c] border border-[#2a2c32] px-2 py-0.5 text-[10px] text-zinc-200"
                >
                  <span className="truncate font-mono">{modPath}</span>
                  <button
                    type="button"
                    aria-label="Modを削除"
                    disabled={isRunning}
                    onClick={() =>
                      setModPaths((prev) => prev.filter((p) => p !== modPath))
                    }
                    className="text-zinc-400 hover:text-red-400 shrink-0"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* LAN Ingest Endpoint Input */}
      <div className="bg-[#141519] border border-[#2a2c32] p-2 flex items-center gap-2">
        <label
          htmlFor="earth-lan-endpoint"
          className="text-[11px] font-bold text-[#64c4ed] shrink-0"
        >
          LAN 転送先
        </label>
        <input
          id="earth-lan-endpoint"
          type="text"
          value={lanUrl}
          disabled={isRunning}
          onChange={(e) => setLanUrl(e.target.value)}
          placeholder="未指定時はポータル発行の LAN URL を自動使用"
          className="flex-1 bg-[#0a0a0c] border border-[#2a2c32] focus:border-[#3ca4d4] focus:outline-none px-2 py-1 text-[11px] font-mono text-white rounded-[2px]"
        />
      </div>

      {/* Live Progress Bar */}
      {(isRunning || extractProgress || syncProgress) && (
        <div className="bg-[#141519] border border-[#2a2c32] p-2 space-y-1.5">
          <div className="flex items-center justify-between text-[11px]">
            <span className="font-bold text-white">{activePhaseLabel}</span>
            <span className="font-mono tabular-nums text-[#64c4ed] font-bold">
              {activeProgressPercent}%
            </span>
          </div>
          <div className="h-2 bg-[#0a0a0c] border border-[#2a2c32] overflow-hidden rounded-[2px]">
            <div
              className="h-full bg-gradient-to-r from-[#ff1155] to-[#3ca4d4] transition-all duration-150"
              style={{ width: `${activeProgressPercent}%` }}
            />
          </div>
          {syncProgress ? (
            <div className="flex flex-wrap items-center justify-between gap-2 text-[10px] text-zinc-300 font-mono tabular-nums">
              <span>
                再利用 {syncProgress.reusedFiles} / {syncProgress.totalFiles}{" "}
                (転送 {syncProgress.uploadedFiles})
              </span>
              <span>
                {formatMegabytesPerSec(syncProgress.speedMbps)} / 残り{" "}
                {Math.max(0, Math.ceil(syncProgress.etaSeconds))}秒
              </span>
            </div>
          ) : extractProgress ? (
            <div className="flex items-center justify-between gap-2 text-[10px] text-zinc-300">
              <span className="truncate">{extractProgress.message}</span>
              <span className="font-mono tabular-nums shrink-0">
                {extractProgress.current} / {extractProgress.total}
              </span>
            </div>
          ) : null}
        </div>
      )}

      {/* Primary LAN Sync & Offline Local Export Actions */}
      <div className="flex items-center gap-2">
        <button
          type="button"
          disabled={isRunning || !telemetryToken}
          onClick={handleRunLanSync}
          className="flex-1 px-3 py-2 bg-gradient-to-r from-[#ff1155] to-purple-600 hover:opacity-95 disabled:opacity-50 text-white font-bold rounded-[2px] inline-flex items-center justify-center gap-1.5"
        >
          <HardDriveUpload className="w-3.5 h-3.5 shrink-0" />
          <span>{isRunning ? "抽出・転送中..." : "抽出して LAN 転送"}</span>
        </button>
        <button
          type="button"
          disabled={isRunning || !telemetryToken}
          onClick={handleRunLocalExport}
          className="px-3 py-2 bg-[#151828] hover:bg-[#222742] disabled:opacity-50 border border-[#3ca4d4]/60 text-[#64c4ed] font-bold rounded-[2px] inline-flex items-center justify-center gap-1.5 shrink-0"
        >
          <FolderOutput className="w-3.5 h-3.5 shrink-0" />
          <span>ローカルフォルダ書き出し (USB/rsync)</span>
        </button>
      </div>

      {/* Result Banner */}
      {syncReport && (
        <div className="bg-emerald-950/40 border border-emerald-500/40 p-2 text-[11px] text-emerald-200 space-y-1">
          <div className="font-bold flex items-center gap-1.5 text-emerald-300">
            <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
            <span>
              {syncReport.exportedLocalDir
                ? "ローカル書き出しが完了しました"
                : "LAN 差分同期・公開が完了しました"}
            </span>
          </div>
          <div className="grid grid-cols-2 gap-x-3 gap-y-0.5 text-[10px] font-mono tabular-nums text-zinc-200">
            <span>
              対象: {syncReport.dataset.toUpperCase()} ({syncReport.buildId})
            </span>
            <span>抽出セクタ: {syncReport.extractedSectors}</span>
            <span>
              新規転送: {syncReport.uploadedFiles} / 再利用:{" "}
              {syncReport.reusedFiles} / 計: {syncReport.totalFiles}
            </span>
            <span>
              転送量: {formatBytes(syncReport.transferredBytes)} (
              {formatMegabytesPerSec(syncReport.speedMbps)})
            </span>
          </div>
          {syncReport.versionPath && (
            <div className="text-[10px] font-mono text-emerald-300 truncate">
              公開パス: {syncReport.versionPath}
            </div>
          )}
          {syncReport.exportedLocalDir && (
            <div className="text-[10px] font-mono text-emerald-300 truncate">
              書き出し先: {syncReport.exportedLocalDir}
            </div>
          )}
        </div>
      )}

      {/* Error Banner */}
      {errorText && (
        <div className="bg-red-950/40 border border-red-500/40 p-2 text-[11px] text-red-200 flex items-start gap-1.5">
          <AlertTriangle className="w-3.5 h-3.5 shrink-0 text-red-400 mt-0.5" />
          <span className="break-all leading-snug">{errorText}</span>
        </div>
      )}
    </div>
  );
};

interface SettingsViewProps {
  smartAutoMode: boolean;
  voiceEnabled: boolean;
  voiceCabDspEnabled?: boolean;
  drivingPattern: "A" | "B" | "C" | "D";
  dtsTealTheme?: boolean;
  onToggleTealTheme?: () => void;
  mapPlayerVisibility?: MapPlayerVisibility;
  onChangeMapPlayerVisibility?: (next: MapPlayerVisibility) => void;
  overlayState: OverlayState;
  companionInfo: CompanionInfo | null;
  featureFlags: DesktopFeatureFlags;
  canUseTestMode?: boolean;
  canExtractEarthMap?: boolean;
  telemetryToken?: string;
  portalUrl?: string;
  portStatus?: TelemetryPortStatus | null;
  inCabConfig?: InCabConfig | null;
  inCabRuntime?: InCabRuntimeState | null;
  gameDisplayModes?: GameDisplayModeInfo[];
  windowDisplayConfig?: WindowDisplayConfig | null;
  monitors?: MonitorInfo[];
  ignitionPowerMode?: "always_on" | "electric" | "engine";
  ignitionOffBehavior?: "blackout" | "hide_window";
  ignitionShutdownDelaySec?: number;
  isGameConnected?: boolean;
  electricEnabled?: boolean;
  engineEnabled?: boolean;
  manualPowerOverride?: boolean;
  onResumeAutoIgnition?: () => void;
  onTestVoicePhrase?: (id: "boot_prompt" | "depart" | "return_confirm" | "road_highway" | "work_loading") => void;
  inGameStatus?: InGameRenderStatus | null;
  inGameNavEmbedEnabled?: boolean;
  onToggleInGameNavEmbed?: (enabled: boolean) => void;
  pluginDx11Enabled?: boolean;
  pluginDx11Saving?: boolean;
  pluginDx11Notice?: string | null;
  onTogglePluginDx11?: (enabled: boolean) => void;
  onCycleInGameNavTarget?: () => void;
  onResetInGameExtraScreen?: () => void;
  onEnterAcademyTestMode?: () => void;
  onToggleSmartAuto: (enabled: boolean) => void;
  onToggleVoice: (enabled: boolean) => void;
  onToggleVoiceCabDsp?: (enabled: boolean) => void;
  onChangeDrivingPattern: (p: "A" | "B" | "C" | "D") => void;
  onUpdateOverlay: (
    enabled: boolean,
    clickThrough: boolean,
    alwaysOnTop: boolean,
    opacity: number
  ) => void;
  onUpdateOverlayOpacity?: (opacity: number) => void;
  onToggleCompanion: (enabled: boolean) => void;
  onToggleCompanionPin?: (enabled: boolean) => void;
  onRebindTelemetryPort?: (port: number) => void;
  onUpdateInCabConfig?: (next: InCabConfig) => void;
  onOpenInCabPlacement?: () => void;
  onRefreshMonitors?: () => void;
  onUpdateWindowDisplay?: (next: WindowDisplayConfig) => void;
  onSaveWindowPreset?: (name: string) => void;
  onApplyWindowPreset?: (presetId: string) => void;
  onDeleteWindowPreset?: (presetId: string) => void;
  onResetWindowNormal?: () => void;
  onChangeIgnitionSettings?: (settings: {
    mode: "always_on" | "electric" | "engine";
    offBehavior: "blackout" | "hide_window";
    shutdownDelaySec: number;
  }) => void;
  onToggleFeatureFlag: (key: keyof DesktopFeatureFlags) => void;
  onBack: () => void;
}

const FLAG_LABELS: { key: keyof DesktopFeatureFlags; label: string }[] = [
  { key: "feat_ic_license", label: "IC免許証認証" },
  { key: "feat_dispatch_orders", label: "運行指示書連携" },
  { key: "feat_office_chat", label: "事務所連絡" },
  { key: "feat_parking_image_push", label: "駐車場案内図" },
  { key: "feat_auto_dashcam", label: "自動/手動ドラレコ" },
  { key: "feat_ai_review", label: "帰庫後AI講評" },
  { key: "feat_lan_companion", label: "スマホLAN副端末" },
  { key: "feat_scs_input", label: "ハザード/回転灯連携" },
  { key: "feat_hazard_heatmap", label: "急減速地点警告" },
  { key: "feat_emergency_sos", label: "緊急SOS発信" },
  { key: "feat_voice_guidance", label: "日本語音声案内" },
  { key: "feat_overlay_mode", label: "透過オーバーレイ" },
];

export const SettingsView: React.FC<SettingsViewProps> = ({
  smartAutoMode,
  voiceEnabled,
  voiceCabDspEnabled = false,
  drivingPattern,
  dtsTealTheme = true,
  onToggleTealTheme,
  mapPlayerVisibility = "auto",
  onChangeMapPlayerVisibility,
  overlayState,
  companionInfo,
  featureFlags,
  canUseTestMode = false,
  canExtractEarthMap = false,
  telemetryToken = "",
  portalUrl = "https://portal.truckers.jp",
  portStatus = null,
  inCabConfig = null,
  inCabRuntime = null,
  gameDisplayModes = [],
  windowDisplayConfig = null,
  monitors = [],
  ignitionPowerMode = "always_on",
  ignitionOffBehavior = "blackout",
  ignitionShutdownDelaySec = 5,
  isGameConnected,
  electricEnabled,
  engineEnabled,
  manualPowerOverride = false,
  onResumeAutoIgnition,
  onTestVoicePhrase,
  inGameStatus = null,
  inGameNavEmbedEnabled = true,
  onToggleInGameNavEmbed,
  pluginDx11Enabled = true,
  pluginDx11Saving = false,
  pluginDx11Notice = null,
  onTogglePluginDx11,
  onCycleInGameNavTarget,
  onResetInGameExtraScreen,
  onEnterAcademyTestMode,
  onToggleSmartAuto,
  onToggleVoice,
  onToggleVoiceCabDsp,
  onChangeDrivingPattern,
  onUpdateOverlay,
  onUpdateOverlayOpacity,
  onToggleCompanion,
  onToggleCompanionPin,
  onRebindTelemetryPort,
  onUpdateInCabConfig,
  onOpenInCabPlacement,
  onRefreshMonitors,
  onUpdateWindowDisplay,
  onSaveWindowPreset,
  onApplyWindowPreset,
  onDeleteWindowPreset,
  onResetWindowNormal,
  onChangeIgnitionSettings,
  onToggleFeatureFlag,
  onBack,
}) => {
  const [portInput, setPortInput] = useState<string>(
    String(portStatus?.preferredPort ?? portStatus?.activePort ?? 3001)
  );
  const [presetName, setPresetName] = useState<string>("");
  const [copiedUrl, setCopiedUrl] = useState<boolean>(false);

  useEffect(() => {
    if (portStatus?.preferredPort) {
      setPortInput(String(portStatus.preferredPort));
    }
  }, [portStatus?.preferredPort]);

  const handleCopyCompanionUrl = async () => {
    if (!companionInfo?.url) return;
    try {
      await navigator.clipboard.writeText(companionInfo.url);
      setCopiedUrl(true);
      setTimeout(() => setCopiedUrl(false), 2000);
    } catch {
      // Ignore clipboard failure
    }
  };

  const handleApplyPort = () => {
    const parsed = Number.parseInt(portInput, 10);
    if (Number.isInteger(parsed) && parsed >= 1024 && parsed <= 65535) {
      onRebindTelemetryPort?.(parsed);
    }
  };

  return (
    <div className="flex-1 bg-black flex flex-col justify-between overflow-hidden min-h-0">
      <div className="h-11 bg-[#0c6b73] px-4 flex items-center text-white font-bold text-lg shrink-0">
        <Settings className="w-5 h-5 mr-2" />
        設定確認
      </div>

      <div className="flex-1 overflow-y-auto p-3 space-y-2.5 text-xs">
        <div className="grid grid-cols-2 gap-2.5">
          <div className="bg-[#141519] border border-[#2a2c32] p-2.5 space-y-2">
            <div className="font-bold text-[#64c4ed] border-b border-[#2a2c32] pb-1">
              基本動作・走行表示
            </div>
            <div className="flex items-center justify-between">
              <span>スマート自動切替</span>
              <button
                type="button"
                onClick={() => onToggleSmartAuto(!smartAutoMode)}
                className={`px-2.5 py-0.5 font-bold rounded-[2px] ${
                  smartAutoMode
                    ? "bg-[#3ca4d4] text-white"
                    : "bg-[#2d2f45] text-zinc-300"
                }`}
              >
                {smartAutoMode ? "自動 ON" : "手動"}
              </button>
            </div>
            <div className="flex items-center justify-between">
              <span>音声案内・チャイム</span>
              <button
                type="button"
                onClick={() => onToggleVoice(!voiceEnabled)}
                className={`px-2.5 py-0.5 font-bold rounded-[2px] ${
                  voiceEnabled
                    ? "bg-[#3ca4d4] text-white"
                    : "bg-[#2d2f45] text-zinc-300"
                }`}
              >
                {voiceEnabled ? "ON" : "OFF"}
              </button>
            </div>
            <div className="flex items-center justify-between">
              <span>車載スピーカー強調 EQ（OFF=試聴基準）</span>
              <button
                type="button"
                disabled={!onToggleVoiceCabDsp}
                onClick={() => onToggleVoiceCabDsp?.(!voiceCabDspEnabled)}
                className={`px-2.5 py-0.5 font-bold rounded-[2px] ${
                  voiceCabDspEnabled
                    ? "bg-[#3ca4d4] text-white"
                    : "bg-[#2d2f45] text-zinc-300"
                } ${!onToggleVoiceCabDsp ? "opacity-60 cursor-default" : ""}`}
              >
                {voiceCabDspEnabled ? "ON" : "OFF"}
              </button>
            </div>
            {onTestVoicePhrase && (
              <div className="space-y-1">
                <span className="text-[10px] text-zinc-400">同梱音声テスト（実機動画01〜20準拠）</span>
                <div className="flex flex-wrap gap-1">
                  {(
                    [
                      { id: "boot_prompt", label: "起動案内" },
                      { id: "depart", label: "出庫" },
                      { id: "return_confirm", label: "帰庫確認" },
                      { id: "road_highway", label: "高速道" },
                      { id: "work_loading", label: "荷積み" },
                    ] as const
                  ).map((p) => (
                    <button
                      key={p.id}
                      type="button"
                      onClick={() => onTestVoicePhrase(p.id)}
                      className="px-2 py-0.5 bg-[#2d2f45] hover:bg-[#3d3f5a] text-zinc-100 text-[10px] font-bold rounded-[2px]"
                    >
                      試聴: {p.label}
                    </button>
                  ))}
                </div>
              </div>
            )}
            <div className="flex items-center justify-between">
              <span>標準走行画面</span>
              <div className="flex gap-1">
                {(["D", "A", "B", "C"] as const).map((p) => (
                  <button
                    key={p}
                    type="button"
                    onClick={() => onChangeDrivingPattern(p)}
                    className={`px-2 py-0.5 font-bold rounded-[2px] ${
                      drivingPattern === p
                        ? "bg-[#0c6b73] text-white"
                        : "bg-[#2d2f45] text-zinc-300"
                    }`}
                  >
                    {p === "D" ? "D:法令" : p === "A" ? "A:計器" : p === "B" ? "B:簡易" : "C:3軸G"}
                  </button>
                ))}
              </div>
            </div>
          </div>

          <div className="bg-[#141519] border border-[#2a2c32] p-2.5 space-y-2">
            <div className="flex items-center justify-between border-b border-[#2a2c32] pb-1">
              <span className="font-bold text-[#64c4ed]">
                透過オーバーレイ ({inCabConfig?.interact_hotkey || "Ctrl+1"})
              </span>
              <button
                type="button"
                onClick={() =>
                  onUpdateOverlay(
                    !overlayState.enabled,
                    overlayState.clickThrough,
                    !overlayState.enabled,
                    overlayState.opacity
                  )
                }
                className={`px-2.5 py-0.5 font-bold rounded-[2px] ${
                  overlayState.enabled
                    ? "bg-[#3ca4d4] text-white"
                    : "bg-[#2d2f45] text-zinc-300"
                }`}
              >
                {overlayState.enabled ? "有効" : "無効"}
              </button>
            </div>
            <div className="flex items-center gap-2">
              <span className="text-zinc-300">不透明度</span>
              <input
                type="range"
                min={35}
                max={100}
                value={Math.round(overlayState.opacity * 100)}
                onChange={(e) => {
                  const nextOpacity = Number(e.target.value) / 100;
                  if (onUpdateOverlayOpacity) {
                    onUpdateOverlayOpacity(nextOpacity);
                  } else {
                    onUpdateOverlay(
                      overlayState.enabled,
                      overlayState.clickThrough,
                      overlayState.alwaysOnTop,
                      nextOpacity
                    );
                  }
                }}
                className="flex-1 accent-[#3ca4d4]"
              />
              <span className="tabular-nums w-9 text-right">
                {Math.round(overlayState.opacity * 100)}%
              </span>
            </div>
            {featureFlags.feat_lan_companion && (
              <div className="flex items-center justify-between pt-0.5">
                <span className="truncate text-zinc-300">
                  副端末:{" "}
                  <span className="text-[#64c4ed] font-bold">
                    {companionInfo?.running
                      ? companionInfo.url || `Port ${companionInfo.port}`
                      : "停止中"}
                  </span>
                </span>
                <button
                  type="button"
                  onClick={() =>
                    onToggleCompanion(!(companionInfo?.running ?? false))
                  }
                  className={`px-2 py-0.5 font-bold rounded-[2px] ${
                    companionInfo?.running
                      ? "bg-[#3ca4d4] text-white"
                      : "bg-[#2d2f45] text-zinc-300"
                  }`}
                >
                  {companionInfo?.running ? "稼働中" : "起動"}
                </button>
              </div>
            )}
          </div>
        </div>

        {/* Advanced: Port / In-Cab 3D / Dedicated Display / Ignition Power */}
        {(onRebindTelemetryPort || onUpdateInCabConfig || onUpdateWindowDisplay || onChangeIgnitionSettings) && (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
            {onRebindTelemetryPort && (
              <div className="bg-[#141519] border border-[#2a2c32] p-2.5 space-y-2">
                <div className="flex items-center justify-between border-b border-[#2a2c32] pb-1">
                  <span className="font-bold text-[#64c4ed]">
                    ローカル受信ポート設定
                  </span>
                  {portStatus && (
                    <span
                      className={`text-[10px] font-mono font-bold ${
                        portStatus.fallbackActive
                          ? "text-amber-300"
                          : portStatus.running
                          ? "text-[#4ee05c]"
                          : "text-red-400"
                      }`}
                    >
                      使用中: {portStatus.activePort}
                      {portStatus.fallbackActive ? " (自動回避)" : ""}
                    </span>
                  )}
                </div>
                <div className="flex items-center gap-1.5">
                  <input
                    type="number"
                    min={1024}
                    max={65535}
                    value={portInput}
                    onChange={(e) => setPortInput(e.target.value)}
                    aria-label="優先テレメトリ受信ポート"
                    className="w-24 bg-[#0a0a0c] border border-[#2a2c32] px-2 py-1 font-mono text-white rounded-[2px]"
                  />
                  <button
                    type="button"
                    onClick={handleApplyPort}
                    className="px-2.5 py-1 bg-[#3ca4d4] hover:bg-[#4eb4e4] text-white font-bold rounded-[2px]"
                  >
                    再バインド適用
                  </button>
                </div>
                <p className="text-[10px] text-zinc-400 leading-snug">
                  3001 が他ツールで使用中の場合は 39101〜39120 へ自動で切り替わり、ゲーム内プラグイン INI も自動更新されます。
                </p>
              </div>
            )}

            {onChangeIgnitionSettings && (
              <div className="bg-[#141519] border border-[#2a2c32] p-2.5 space-y-2">
                <div className="flex items-center justify-between font-bold text-[#64c4ed] border-b border-[#2a2c32] pb-1">
                  <span className="inline-flex items-center gap-1.5">
                    <Power className="w-3.5 h-3.5" />
                    <span>エンジン始動（電源投入）連動</span>
                  </span>
                  {typeof isGameConnected === "boolean" && (
                    <span className="inline-flex items-center gap-1.5 font-mono text-[9px] font-normal">
                      <span className={isGameConnected ? "text-[#4ee05c]" : "text-zinc-500"}>
                        {isGameConnected ? "接続中" : "未接続"}
                      </span>
                      <span className={electricEnabled ? "text-[#4ee05c]" : "text-zinc-500"}>
                        ACC:{electricEnabled ? "ON" : "OFF"}
                      </span>
                      <span className={engineEnabled ? "text-[#4ee05c]" : "text-zinc-500"}>
                        ENG:{engineEnabled ? "ON" : "OFF"}
                      </span>
                    </span>
                  )}
                </div>
                {manualPowerOverride && onResumeAutoIgnition && (
                  <button
                    type="button"
                    onClick={onResumeAutoIgnition}
                    className="w-full py-1 px-2 text-[10px] font-bold bg-amber-500/20 hover:bg-amber-500/30 border border-amber-400/50 text-amber-200 rounded-[2px]"
                  >
                    手動電源ON中（クリックで連動監視へ戻す）
                  </button>
                )}
                <div className="flex flex-wrap gap-1">
                  {(
                    [
                      { id: "always_on", label: "常時起動" },
                      { id: "electric", label: "ACC電源連動" },
                      { id: "engine", label: "エンジン連動" },
                    ] as const
                  ).map((opt) => (
                    <button
                      key={opt.id}
                      type="button"
                      onClick={() =>
                        onChangeIgnitionSettings({
                          mode: opt.id,
                          offBehavior: ignitionOffBehavior,
                          shutdownDelaySec: ignitionShutdownDelaySec,
                        })
                      }
                      className={`px-2 py-1 text-[10px] font-bold rounded-[2px] border ${
                        ignitionPowerMode === opt.id
                          ? "bg-[#ff1155] border-[#ff1155] text-white"
                          : "bg-[#0e101c] border-[#2a2e45] text-zinc-300"
                      }`}
                    >
                      {opt.label}
                    </button>
                  ))}
                </div>
                {ignitionPowerMode !== "always_on" && (
                  <div className="space-y-1.5 pt-0.5">
                    <div className="flex items-center justify-between text-[10px]">
                      <span className="text-zinc-300">OFF時動作</span>
                      <div className="flex gap-1">
                        <button
                          type="button"
                          onClick={() =>
                            onChangeIgnitionSettings({
                              mode: ignitionPowerMode,
                              offBehavior: "blackout",
                              shutdownDelaySec: ignitionShutdownDelaySec,
                            })
                          }
                          className={`px-2 py-0.5 rounded-[2px] font-bold ${
                            ignitionOffBehavior === "blackout"
                              ? "bg-[#3ca4d4] text-white"
                              : "bg-[#2d2f45] text-zinc-300"
                          }`}
                        >
                          画面消灯
                        </button>
                        <button
                          type="button"
                          onClick={() =>
                            onChangeIgnitionSettings({
                              mode: ignitionPowerMode,
                              offBehavior: "hide_window",
                              shutdownDelaySec: ignitionShutdownDelaySec,
                            })
                          }
                          className={`px-2 py-0.5 rounded-[2px] font-bold ${
                            ignitionOffBehavior === "hide_window"
                              ? "bg-[#3ca4d4] text-white"
                              : "bg-[#2d2f45] text-zinc-300"
                          }`}
                        >
                          非表示
                        </button>
                      </div>
                    </div>
                    <div className="flex items-center gap-2 text-[10px]">
                      <span className="text-zinc-300 shrink-0">停止猶予</span>
                      <input
                        type="range"
                        min={0}
                        max={30}
                        value={ignitionShutdownDelaySec}
                        onChange={(e) =>
                          onChangeIgnitionSettings({
                            mode: ignitionPowerMode,
                            offBehavior: ignitionOffBehavior,
                            shutdownDelaySec: Number(e.target.value),
                          })
                        }
                        className="flex-1 accent-[#ff1155]"
                      />
                      <span className="font-mono tabular-nums w-8 text-right">
                        {ignitionShutdownDelaySec}秒
                      </span>
                    </div>
                  </div>
                )}
              </div>
            )}
          </div>
        )}

        {onUpdateInCabConfig && inCabConfig && (
          <div className="bg-[#141519] border border-[#2a2c32] p-2.5 space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-1.5 border-b border-[#2a2c32] pb-1">
              <span className="font-bold text-[#64c4ed]">
                ゲーム内ナビ自動埋め込み ＆ 3D 追加スクリーン
              </span>
              <div className="flex flex-wrap items-center gap-1.5">
                <span
                  className={`px-1.5 py-0.5 text-[10px] font-mono font-bold rounded-[2px] ${
                    inCabRuntime?.gameDetected
                      ? "bg-emerald-500/20 text-emerald-300 border border-emerald-400/40"
                      : "bg-white/5 text-zinc-400 border border-white/10"
                  }`}
                >
                  {inCabRuntime?.gameDetected ? "ETS2/ATS 検出中" : "ゲーム起動待ち"}
                </span>
                <span
                  className={`px-1.5 py-0.5 text-[10px] font-mono font-bold rounded-[2px] ${
                    !pluginDx11Enabled
                      ? "bg-white/5 text-zinc-400 border border-white/10"
                      : inGameStatus?.dx11Faulted
                        ? "bg-rose-500/20 text-rose-300 border border-rose-400/40"
                        : inGameStatus?.dx11HookActive
                          ? inGameStatus.windowMinimized
                            ? "bg-amber-500/20 text-amber-300 border border-amber-400/40"
                            : "bg-emerald-500/20 text-emerald-300 border border-emerald-400/40"
                          : "bg-white/5 text-zinc-400 border border-white/10"
                  }`}
                >
                  {!pluginDx11Enabled
                    ? "DX11フック無効 (設定OFF)"
                    : inGameStatus?.dx11Faulted
                      ? "DX11セーフ停止 (描画例外保護)"
                      : inGameStatus?.dx11HookActive
                        ? inGameStatus.windowMinimized
                          ? "最小化中（映像停止）"
                          : (inGameStatus.navDrawCount ?? 0) > 0 && inGameStatus.activeRtIndex >= 0
                            ? `ナビ埋込稼働中 [${inGameStatus.activeRtIndex}: ${inGameStatus.activeRtWidth}x${inGameStatus.activeRtHeight}]`
                            : `DX11稼働中 (候補:${inGameStatus.detectedRtCount})`
                        : "DX11ゲーム起動待ち"}
                </span>
                {inGameStatus?.overwolfDetected && (
                  <span className="inline-flex items-center gap-1 px-1.5 py-0.5 text-[10px] font-bold rounded-[2px] bg-sky-500/15 text-sky-300 border border-sky-400/40">
                    <ShieldCheck className="w-3 h-3 shrink-0" />
                    <span>Overwolf共存モード</span>
                  </span>
                )}
                {(inGameStatus?.detectedOverlays?.length ?? 0) > 0 && (
                  <span className="inline-flex items-center gap-1 px-1.5 py-0.5 text-[10px] font-bold rounded-[2px] bg-indigo-500/15 text-indigo-200 border border-indigo-400/40">
                    <ShieldCheck className="w-3 h-3 shrink-0" />
                    <span>他プラグイン共存保護モード</span>
                  </span>
                )}
                {onToggleInGameNavEmbed && (
                  <button
                    type="button"
                    disabled={!pluginDx11Enabled}
                    onClick={() => onToggleInGameNavEmbed(!inGameNavEmbedEnabled)}
                    className={`px-2 py-0.5 text-[10px] font-bold rounded-[2px] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155] ${
                      !pluginDx11Enabled
                        ? "bg-[#242638] text-zinc-500 cursor-not-allowed"
                        : inGameNavEmbedEnabled
                          ? "bg-[#3ca4d4] text-white"
                          : "bg-[#2d2f45] text-zinc-300"
                    }`}
                  >
                    純正ナビ埋込 {inGameNavEmbedEnabled ? "ON" : "OFF"}
                  </button>
                )}
              </div>
            </div>

            {gameDisplayModes.some((m) => m.fullscreenExclusive) && (
              <div className="flex items-start gap-1.5 text-[10px] text-amber-200 bg-amber-500/10 border border-amber-400/40 px-2.5 py-1.5 rounded-[2px]">
                <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5 text-amber-300" />
                <div className="leading-snug">
                  <span className="font-bold">
                    排他フルスクリーン設定を検出（
                    {gameDisplayModes
                      .filter((m) => m.fullscreenExclusive)
                      .map((m) => m.game)
                      .join(" / ")}
                    ）：
                  </span>
                  ゲーム内グラフィック設定を「ウィンドウ（ボーダーレス）」へ変更すると、ゲーム内操作オーバーレイが確実に表示されます。
                </div>
              </div>
            )}

            {/* Mode selector: Hybrid vs Native-only */}
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
              <button
                type="button"
                disabled={pluginDx11Saving}
                onClick={() => {
                  onTogglePluginDx11?.(true);
                  onToggleInGameNavEmbed?.(true);
                  if (!inCabConfig.enabled) {
                    onUpdateInCabConfig({ ...inCabConfig, enabled: true });
                  }
                }}
                className={`p-2 rounded-[2px] border text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155] ${
                  pluginDx11Enabled
                    ? "bg-[#3ca4d4]/20 border-[#3ca4d4] text-white"
                    : "bg-[#0e101c] border-[#2a2e45] text-zinc-300 hover:border-white/25"
                }`}
              >
                <div className="text-[11px] font-bold">ハイブリッド（推奨）</div>
                <div className="text-[10px] text-zinc-400 mt-0.5 leading-snug">
                  DX11 車内3Dナビ自動埋込 ＋ ワンキー操作オーバーレイ
                </div>
              </button>
              <button
                type="button"
                disabled={pluginDx11Saving}
                onClick={() => {
                  onTogglePluginDx11?.(false);
                  if (!inCabConfig.enabled) {
                    onUpdateInCabConfig({ ...inCabConfig, enabled: true });
                  }
                }}
                className={`p-2 rounded-[2px] border text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155] ${
                  !pluginDx11Enabled
                    ? "bg-[#ff1155]/15 border-[#ff1155] text-white"
                    : "bg-[#0e101c] border-[#2a2e45] text-zinc-300 hover:border-white/25"
                }`}
              >
                <div className="text-[11px] font-bold">ネイティブ透過のみ（完全非干渉）</div>
                <div className="text-[10px] text-zinc-400 mt-0.5 leading-snug">
                  DX11フックを完全停止し、他プラグインとの干渉ゼロで動作
                </div>
              </button>
            </div>

            {onTogglePluginDx11 && (
              <div className="flex flex-wrap items-center justify-between gap-2 bg-[#0a0a0c] border border-[#2a2c32] px-2.5 py-2 rounded-[2px]">
                <div className="space-y-0.5 min-w-0">
                  <div className="flex items-center gap-1.5 text-[11px] font-bold text-zinc-100">
                    <ShieldCheck className="w-3.5 h-3.5 text-[#64c4ed] shrink-0" />
                    <span>ゲーム内 DX11 描画フック (InGameDx11)</span>
                  </div>
                  <p className="text-[10px] text-zinc-400 leading-snug">
                    他社オーバーレイとの共存保護（WARPプローブ・遅延接続・WndProc非フック）に対応しています。描画不安定時は OFF にできます（次回ゲーム起動時から反映）。
                  </p>
                </div>
                <button
                  type="button"
                  disabled={pluginDx11Saving}
                  onClick={() => onTogglePluginDx11(!pluginDx11Enabled)}
                  className={`px-2.5 py-1 text-[10px] font-bold rounded-[2px] shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155] ${
                    pluginDx11Enabled
                      ? "bg-[#3ca4d4] hover:bg-[#3293c2] text-white"
                      : "bg-[#2d2f45] hover:bg-[#3a3d58] text-zinc-300"
                  } ${pluginDx11Saving ? "opacity-60 cursor-wait" : ""}`}
                >
                  {pluginDx11Saving ? "保存中..." : pluginDx11Enabled ? "ON (有効)" : "OFF (無効)"}
                </button>
              </div>
            )}

            {pluginDx11Notice && (
              <p className="text-[10px] text-sky-200 bg-sky-500/10 border border-sky-400/30 px-2 py-1 rounded-[2px]">
                {pluginDx11Notice}
              </p>
            )}

            {inGameStatus?.dx11Faulted && (
              <p className="flex items-center gap-1.5 text-[10px] text-rose-200 bg-rose-500/10 border border-rose-400/30 px-2 py-1 rounded-[2px]">
                <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                <span>ゲーム内 DX11 描画中に例外を検知したため、ゲーム保護のためフックを安全停止しました。</span>
              </p>
            )}

            {/* Behavior toggles */}
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-1.5 text-[10px]">
              <button
                type="button"
                onClick={() =>
                  onUpdateInCabConfig({
                    ...inCabConfig,
                    auto_return_to_game: !(inCabConfig.auto_return_to_game ?? true),
                  })
                }
                className={`px-2 py-1.5 rounded-[2px] border font-bold ${
                  (inCabConfig.auto_return_to_game ?? true)
                    ? "bg-[#193044] border-[#3ca4d4] text-white"
                    : "bg-[#0e101c] border-[#25283d] text-zinc-400"
                }`}
              >
                操作後に自動でゲームへ復帰: {(inCabConfig.auto_return_to_game ?? true) ? "ON" : "OFF"}
              </button>
              <button
                type="button"
                onClick={() =>
                  onUpdateInCabConfig({
                    ...inCabConfig,
                    hide_overlay_when_dx11_nav_active: !(inCabConfig.hide_overlay_when_dx11_nav_active ?? true),
                  })
                }
                className={`px-2 py-1.5 rounded-[2px] border font-bold ${
                  (inCabConfig.hide_overlay_when_dx11_nav_active ?? true)
                    ? "bg-[#193044] border-[#3ca4d4] text-white"
                    : "bg-[#0e101c] border-[#25283d] text-zinc-400"
                }`}
              >
                DX11埋込中は重複非表示: {(inCabConfig.hide_overlay_when_dx11_nav_active ?? true) ? "ON" : "OFF"}
              </button>
              <button
                type="button"
                onClick={() =>
                  onUpdateInCabConfig({
                    ...inCabConfig,
                    auto_show_with_game: !(inCabConfig.auto_show_with_game ?? true),
                  })
                }
                className={`px-2 py-1.5 rounded-[2px] border font-bold ${
                  (inCabConfig.auto_show_with_game ?? true)
                    ? "bg-[#193044] border-[#3ca4d4] text-white"
                    : "bg-[#0e101c] border-[#25283d] text-zinc-400"
                }`}
              >
                ゲームと自動追従表示: {(inCabConfig.auto_show_with_game ?? true) ? "ON" : "OFF"}
              </button>
            </div>

            <div className="flex flex-wrap items-center gap-1.5 text-[10px]">
              {onOpenInCabPlacement && (
                <button
                  type="button"
                  onClick={onOpenInCabPlacement}
                  className="px-2 py-1 bg-[#ff1155] hover:bg-[#e00e4b] text-white font-bold rounded-[2px]"
                >
                  車内ナビ位置を調整 ({inCabConfig.placement_mode_hotkey || "Alt+P"})
                </button>
              )}
              {onCycleInGameNavTarget && (
                <button
                  type="button"
                  onClick={onCycleInGameNavTarget}
                  className="px-2 py-1 bg-[#2d2f45] hover:bg-[#3d3f5a] text-white font-bold rounded-[2px]"
                >
                  ナビ枠切替 (Left Alt+N)
                  {inGameStatus && inGameStatus.activeRtIndex >= 0
                    ? ` [${inGameStatus.activeRtIndex}: ${inGameStatus.activeRtWidth}x${inGameStatus.activeRtHeight}]`
                    : ""}
                </button>
              )}
              {onResetInGameExtraScreen && (
                <button
                  type="button"
                  onClick={onResetInGameExtraScreen}
                  className="px-2 py-1 bg-[#2d2f45] hover:bg-[#3d3f5a] text-white font-bold rounded-[2px]"
                >
                  DX11 自動検出へ戻す
                </button>
              )}
              {onResetWindowNormal && (
                <button
                  type="button"
                  onClick={onResetWindowNormal}
                  className="px-2 py-1 bg-[#3d3f44] hover:bg-[#4c4e54] text-white font-bold rounded-[2px]"
                >
                  通常ウィンドウへ戻す
                </button>
              )}
              <button
                type="button"
                onClick={() =>
                  onUpdateInCabConfig({
                    ...inCabConfig,
                    enabled: !inCabConfig.enabled,
                  })
                }
                className={`px-2 py-1 font-bold rounded-[2px] ${
                  inCabConfig.enabled
                    ? "bg-[#3ca4d4] text-white"
                    : "bg-[#2d2f45] text-zinc-300"
                }`}
              >
                インキャブ連携オーバーレイ: {inCabConfig.enabled ? "有効" : "無効"}
              </button>
            </div>

            <div className="bg-[#0a0a0c] border border-[#2a2c32] p-2 rounded-[2px] space-y-1.5">
              <div className="flex flex-wrap items-center justify-between gap-1 text-[10px]">
                <span className="font-bold text-zinc-200">ゲーム内ショートカット（ETS2/ATS前面時のみ反応）</span>
                <button
                  type="button"
                  onClick={() =>
                    onUpdateInCabConfig({
                      ...inCabConfig,
                      interact_hotkey: "Alt+T",
                      toggle_visible_hotkey: "Alt+H",
                      placement_mode_hotkey: "Alt+P",
                      cycle_nav_target_hotkey: "Alt+N",
                      hotkey_schema_version: 2,
                    })
                  }
                  className="px-1.5 py-0.5 bg-[#2d2f45] hover:bg-[#3d3f5a] text-zinc-200 font-bold rounded-[2px]"
                >
                  推奨キーへ戻す
                </button>
              </div>
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-x-3 gap-y-1 text-[10px] text-zinc-300">
                <div><kbd className="font-mono text-white font-bold">{inCabConfig.interact_hotkey || "Alt+T"}</kbd> マウス操作 ON/OFF</div>
                <div><kbd className="font-mono text-white font-bold">{inCabConfig.toggle_visible_hotkey || "Alt+H"}</kbd> 表示 ON/OFF</div>
                <div><kbd className="font-mono text-white font-bold">{inCabConfig.placement_mode_hotkey || "Alt+P"}</kbd> 位置調整 ON/OFF</div>
                <div><kbd className="font-mono text-white font-bold">Left Alt+N</kbd> 純正ナビ枠切替</div>
                <div><kbd className="font-mono text-white font-bold">Esc</kbd> 操作終了・ゲーム復帰</div>
                <div><kbd className="font-mono text-white font-bold">枠外クリック</kbd> 操作終了・復帰</div>
                <div><kbd className="font-mono text-white font-bold">Left Alt+Q</kbd> 初期位置へ戻す</div>
                <div><kbd className="font-mono text-white font-bold">Ctrl+Shift+L</kbd> 緊急ロック解除</div>
              </div>
            </div>

            {inGameStatus?.bridgeError && (
              <p className="text-[10px] text-amber-300 bg-amber-500/10 border border-amber-400/30 px-2 py-1 rounded-[2px]">
                {inGameStatus.bridgeError}
              </p>
            )}

            <p className="text-[10px] text-zinc-400 leading-snug">
              主要車種ごとのダッシュボード純正ナビ位置が自動で適用され、手動調整した位置は車種別に自動保存されます。操作キー（{inCabConfig.interact_hotkey || "Alt+T"}）でマウス操作モードに入ると本物のデジタコ画面を直接クリックでき、操作後は自動でゲームへ復帰します。
            </p>
          </div>
        )}

        {onUpdateWindowDisplay && windowDisplayConfig && (
          <div className="bg-[#141519] border border-[#2a2c32] p-2.5 space-y-2">
            <div className="flex items-center justify-between border-b border-[#2a2c32] pb-1">
              <span className="font-bold text-[#64c4ed] inline-flex items-center gap-1.5">
                <Monitor className="w-3.5 h-3.5" />
                <span>専用ディスプレイ・ウィンドウ固定（実機ナビ向け）</span>
              </span>
              <div className="flex items-center gap-1.5">
                {onRefreshMonitors && (
                  <button
                    type="button"
                    onClick={onRefreshMonitors}
                    className="px-2 py-0.5 bg-[#2d2f45] hover:bg-[#3d3f5a] text-zinc-200 text-[10px] font-bold rounded-[2px] inline-flex items-center gap-1"
                  >
                    <RefreshCw className="w-3 h-3" />
                    <span>再取得</span>
                  </button>
                )}
                {onResetWindowNormal && (
                  <button
                    type="button"
                    onClick={onResetWindowNormal}
                    className="px-2 py-0.5 bg-[#3d3f44] hover:bg-[#4c4e54] text-white text-[10px] font-bold rounded-[2px] inline-flex items-center gap-1"
                  >
                    <RotateCcw className="w-3 h-3" />
                    <span>通常復帰</span>
                  </button>
                )}
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2 text-[11px]">
              <label className="flex items-center gap-1.5">
                <span className="text-zinc-300">表示モニター</span>
                <select
                  value={windowDisplayConfig.targetMonitorName ?? ""}
                  onChange={(e) =>
                    onUpdateWindowDisplay({
                      ...windowDisplayConfig,
                      targetMonitorName: e.target.value || null,
                    })
                  }
                  className="bg-[#0a0a0c] border border-[#2a2c32] px-2 py-1 text-white rounded-[2px]"
                >
                  <option value="">プライマリモニター</option>
                  {monitors.map((m) => (
                    <option key={`${m.name}-${m.x}-${m.y}`} value={m.name}>
                      {m.name} ({m.width}x{m.height}){m.isPrimary ? " [主]" : ""}
                    </option>
                  ))}
                </select>
              </label>
            </div>

            <div className="grid grid-cols-2 sm:grid-cols-4 gap-1.5 text-[10px]">
              <button
                type="button"
                onClick={() =>
                  onUpdateWindowDisplay({
                    ...windowDisplayConfig,
                    alwaysFullscreen: !windowDisplayConfig.alwaysFullscreen,
                  })
                }
                className={`px-2 py-1 border font-bold rounded-[2px] ${
                  windowDisplayConfig.alwaysFullscreen
                    ? "bg-[#193044] border-[#3ca4d4] text-white"
                    : "bg-[#0e101c] border-[#25283d] text-zinc-400"
                }`}
              >
                常時フルスクリーン {windowDisplayConfig.alwaysFullscreen ? "ON" : "OFF"}
              </button>
              <button
                type="button"
                onClick={() =>
                  onUpdateWindowDisplay({
                    ...windowDisplayConfig,
                    windowLocked: !windowDisplayConfig.windowLocked,
                  })
                }
                className={`px-2 py-1 border font-bold rounded-[2px] inline-flex items-center justify-center gap-1 ${
                  windowDisplayConfig.windowLocked
                    ? "bg-[#193044] border-[#3ca4d4] text-white"
                    : "bg-[#0e101c] border-[#25283d] text-zinc-400"
                }`}
              >
                <Lock className="w-3 h-3" />
                <span>位置固定 {windowDisplayConfig.windowLocked ? "ON" : "OFF"}</span>
              </button>
              <button
                type="button"
                onClick={() =>
                  onUpdateWindowDisplay({
                    ...windowDisplayConfig,
                    borderlessFixed: !windowDisplayConfig.borderlessFixed,
                  })
                }
                className={`px-2 py-1 border font-bold rounded-[2px] ${
                  windowDisplayConfig.borderlessFixed
                    ? "bg-[#193044] border-[#3ca4d4] text-white"
                    : "bg-[#0e101c] border-[#25283d] text-zinc-400"
                }`}
              >
                枠なし固定 {windowDisplayConfig.borderlessFixed ? "ON" : "OFF"}
              </button>
              <button
                type="button"
                onClick={() =>
                  onUpdateWindowDisplay({
                    ...windowDisplayConfig,
                    alwaysOnTop: !windowDisplayConfig.alwaysOnTop,
                  })
                }
                className={`px-2 py-1 border font-bold rounded-[2px] ${
                  windowDisplayConfig.alwaysOnTop
                    ? "bg-[#193044] border-[#3ca4d4] text-white"
                    : "bg-[#0e101c] border-[#25283d] text-zinc-400"
                }`}
              >
                最前面固定 {windowDisplayConfig.alwaysOnTop ? "ON" : "OFF"}
              </button>
            </div>

            {onSaveWindowPreset && (
              <div className="space-y-1.5 pt-1 border-t border-[#2a2c32]">
                <div className="flex items-center gap-1.5">
                  <input
                    type="text"
                    value={presetName}
                    onChange={(e) => setPresetName(e.target.value)}
                    placeholder="プリセット名（例: 実機ナビ全画面）"
                    className="flex-1 bg-[#0a0a0c] border border-[#2a2c32] px-2 py-1 text-[11px] text-white rounded-[2px]"
                  />
                  <button
                    type="button"
                    onClick={() => {
                      if (presetName.trim()) {
                        onSaveWindowPreset(presetName.trim());
                        setPresetName("");
                      }
                    }}
                    className="px-2.5 py-1 bg-[#3ca4d4] hover:bg-[#4eb4e4] text-white text-[10px] font-bold rounded-[2px]"
                  >
                    現在配置を保存
                  </button>
                </div>
                {windowDisplayConfig.layoutPresets.length > 0 && (
                  <div className="flex flex-wrap gap-1.5">
                    {windowDisplayConfig.layoutPresets.map((p) => (
                      <div
                        key={p.id}
                        className="inline-flex items-center gap-1 bg-[#0a0a0c] border border-[#2a2c32] px-2 py-0.5 rounded-[2px] text-[10px]"
                      >
                        <button
                          type="button"
                          onClick={() => onApplyWindowPreset?.(p.id)}
                          className="text-sky-300 hover:text-white font-bold"
                        >
                          {p.name}
                        </button>
                        <button
                          type="button"
                          aria-label={`${p.name}を削除`}
                          onClick={() => onDeleteWindowPreset?.(p.id)}
                          className="text-zinc-500 hover:text-red-400"
                        >
                          <Trash2 className="w-3 h-3" />
                        </button>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}
            <p className="text-[10px] text-zinc-400">
              脱出キー: <span className="font-mono text-zinc-200">F11</span> フルスクリーン切替 /{" "}
              <span className="font-mono text-zinc-200">Ctrl+Shift+L</span> 固定解除 / トレイ「通常ウィンドウに戻す」
            </p>
          </div>
        )}

        {featureFlags.feat_lan_companion && companionInfo?.running && companionInfo.url && (
          <div className="bg-[#141519] border border-[#2a2c32] p-2.5 flex items-center gap-3">
            <QrCodeSvg value={companionInfo.url} size={96} />
            <div className="flex-1 min-w-0 space-y-1.5">
              <div className="flex items-center justify-between gap-2">
                <span className="font-bold text-[#64c4ed] inline-flex items-center gap-1.5">
                  <Smartphone className="w-3.5 h-3.5" />
                  <span>スマホ・タブレット完全ミラー配信中</span>
                </span>
                <span className="text-[10px] font-mono text-emerald-300">
                  接続中: {companionInfo.connectedClients ?? 0}/8台
                </span>
              </div>
              <div className="flex items-center gap-1.5">
                <code className="px-2 py-0.5 bg-[#0a0a0c] border border-[#2a2c32] text-[11px] text-white truncate">
                  {companionInfo.url}
                </code>
                <button
                  type="button"
                  onClick={handleCopyCompanionUrl}
                  className="px-2 py-0.5 bg-[#3ca4d4] hover:bg-[#4eb4e4] text-white text-[10px] font-bold rounded-[2px] inline-flex items-center gap-1 shrink-0"
                >
                  <Copy className="w-3 h-3" />
                  <span>{copiedUrl ? "コピー済" : "コピー"}</span>
                </button>
              </div>
              {onToggleCompanionPin && (
                <div className="flex items-center gap-2 text-[10px]">
                  <button
                    type="button"
                    onClick={() => onToggleCompanionPin(!companionInfo.pinEnabled)}
                    className={`px-2 py-0.5 rounded-[2px] font-bold ${
                      companionInfo.pinEnabled
                        ? "bg-[#ff1155] text-white"
                        : "bg-[#2d2f45] text-zinc-300"
                    }`}
                  >
                    4桁PIN保護 {companionInfo.pinEnabled ? "ON" : "OFF"}
                  </button>
                  {companionInfo.pinEnabled && companionInfo.pinCode && (
                    <span className="font-mono text-amber-300 font-bold tracking-widest">
                      PIN: {companionInfo.pinCode}
                    </span>
                  )}
                </div>
              )}
            </div>
          </div>
        )}

        <PeripheralManagerPanel
          dtsTealTheme={dtsTealTheme}
          onToggleTealTheme={onToggleTealTheme}
        />

        <DashcamSettingsPanel />

        <UpdateAndDiagnosticsPanel
          mapPlayerVisibility={mapPlayerVisibility}
          onChangeMapPlayerVisibility={(next) => onChangeMapPlayerVisibility?.(next)}
        />

        <div className="bg-[#141519] border border-[#2a2c32] p-2.5">
          <div className="font-bold text-[#64c4ed] mb-2">
            機能有効設定 (Feature Flags)
          </div>
          <div className="grid grid-cols-3 gap-1.5">
            {FLAG_LABELS.map((item) => {
              const active = featureFlags[item.key];
              return (
                <button
                  key={item.key}
                  type="button"
                  onClick={() => onToggleFeatureFlag(item.key)}
                  className={`px-2 py-1.5 border text-left text-[11px] font-bold flex items-center justify-between ${
                    active
                      ? "bg-[#193044] border-[#3ca4d4] text-white"
                      : "bg-[#0e101c] border-[#25283d] text-zinc-500"
                  }`}
                >
                  <span className="truncate">{item.label}</span>
                  <span className="ml-1">{active ? "ON" : "OFF"}</span>
                </button>
              );
            })}
          </div>
        </div>

        {canUseTestMode && onEnterAcademyTestMode && (
          <div className="bg-[#1b142c] border border-purple-500/40 p-2.5 flex items-center justify-between gap-3">
            <div className="min-w-0">
              <div className="font-bold text-purple-300 flex items-center gap-1.5">
                <FlaskConical className="w-3.5 h-3.5 shrink-0" />
                <span>開発・テストモード (Founder限定)</span>
              </div>
              <p className="text-[11px] text-zinc-300 mt-0.5 leading-snug">
                研修生専用UI・録画・Google Drive・AI一次チェック・審査画面まで本番データを汚さず一気通貫で検証します。
              </p>
            </div>
            <button
              type="button"
              onClick={onEnterAcademyTestMode}
              className="shrink-0 px-3 py-2 bg-gradient-to-r from-[#ff1155] to-purple-600 hover:opacity-95 text-white font-bold rounded-[2px] flex items-center gap-1.5"
            >
              <GraduationCap className="w-3.5 h-3.5" />
              <span>技能研修テストモードを起動</span>
            </button>
          </div>
        )}

        <Local3dSettingsPanel />

        {canExtractEarthMap === true && (
          <FounderEarthSyncPanel
            telemetryToken={telemetryToken}
            portalUrl={portalUrl}
          />
        )}
      </div>

      <div className="bg-[#1a1b1f] px-3 py-2 border-t border-[#2c2e33] flex items-center justify-between shrink-0">
        <button
          type="button"
          onClick={onBack}
          className="h-10 px-6 bg-[#3d3f44] hover:bg-[#4c4e54] text-white text-sm font-bold rounded-[2px]"
        >
          戻る
        </button>
      </div>
    </div>
  );
};
