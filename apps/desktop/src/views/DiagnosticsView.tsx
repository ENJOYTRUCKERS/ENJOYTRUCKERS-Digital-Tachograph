import React from "react";
import { RefreshCw, Stethoscope } from "lucide-react";
import type {
  AutoUpdaterStatus,
  CitySyncSummary,
  SystemDiagnosticsReport,
} from "../types/tachograph";

interface DiagnosticsViewProps {
  report: SystemDiagnosticsReport | null;
  updaterStatus?: AutoUpdaterStatus | null;
  isRunning: boolean;
  isRepairing: boolean;
  canSyncCities: boolean;
  isSyncingDlc: boolean;
  isSyncingCities: boolean;
  citySyncResult: CitySyncSummary[] | null;
  onRunDiagnostics: () => void;
  onRepairPlugin: () => void;
  onManualInstallPlugin: () => void;
  onFlushQueue: () => void;
  onSyncDlc: () => void;
  onSyncCities: () => void;
  onBack: () => void;
}

export const DiagnosticsView: React.FC<DiagnosticsViewProps> = ({
  report,
  updaterStatus = null,
  isRunning,
  isRepairing,
  canSyncCities,
  isSyncingDlc,
  isSyncingCities,
  citySyncResult,
  onRunDiagnostics,
  onRepairPlugin,
  onManualInstallPlugin,
  onFlushQueue,
  onSyncDlc,
  onSyncCities,
  onBack,
}) => {
  return (
    <div className="flex-1 bg-black flex flex-col justify-between overflow-hidden min-h-0">
      <div className="h-11 bg-[#0c6b73] px-4 flex items-center justify-between text-white shrink-0">
        <span className="flex items-center gap-2 font-bold text-lg">
          <Stethoscope className="w-5 h-5" />
          点検・システム診断
        </span>
        <button
          type="button"
          onClick={onRunDiagnostics}
          disabled={isRunning}
          className="px-2.5 py-1 bg-[#0a5a61] hover:bg-[#0e7a82] text-white text-xs font-bold flex items-center gap-1 rounded-[2px]"
        >
          <RefreshCw className={`w-3.5 h-3.5 ${isRunning ? "animate-spin" : ""}`} />
          再診断
        </button>
      </div>

      <div className="flex-1 overflow-y-auto space-y-2 p-3">
        {report ? (
          <>
            <div className="grid grid-cols-3 gap-2 text-xs">
              <div className="bg-[#141519] border border-[#2a2c32] p-2.5 flex items-center justify-between">
                <span className="text-zinc-300">認証トークン</span>
                <span
                  className={`font-bold ${
                    report.tokenConfigured ? "text-[#4ee05c]" : "text-red-400"
                  }`}
                >
                  {report.tokenConfigured ? "OK" : "未設定"}
                </span>
              </div>
              <div className="bg-[#141519] border border-[#2a2c32] p-2.5 flex items-center justify-between">
                <span className="text-zinc-300">ポータル通信</span>
                <span
                  className={`font-bold ${
                    report.portalReachable ? "text-[#4ee05c]" : "text-red-400"
                  }`}
                >
                  {report.portalReachable ? "正常" : "切断"}
                </span>
              </div>
              <div className="bg-[#141519] border border-[#2a2c32] p-2.5 flex items-center justify-between">
                <span className="text-zinc-300">未送信キュー</span>
                <span className="font-bold text-white tabular-nums">
                  {report.pendingQueueCount} 件
                </span>
              </div>
            </div>

            <div className="grid grid-cols-2 gap-2 text-[11px]">
              <div className="bg-[#141519] border border-[#2a2c32] px-2.5 py-1.5 flex items-center justify-between gap-2">
                <span className="text-zinc-400">テレメトリ受信ポート</span>
                <span
                  className={`font-mono font-bold ${
                    report.telemetryListenerRunning === false
                      ? "text-red-400"
                      : report.telemetryPortFallbackActive
                      ? "text-amber-300"
                      : "text-[#4ee05c]"
                  }`}
                >
                  {report.telemetryListenerRunning === false
                    ? "停止"
                    : `127.0.0.1:${report.localTelemetryPort}${
                        report.telemetryPortFallbackActive ? " (自動回避)" : ""
                      }`}
                </span>
              </div>
              <div className="bg-[#141519] border border-[#2a2c32] px-2.5 py-1.5 flex items-center justify-between gap-2">
                <span className="text-zinc-400">LANコンパニオンポート</span>
                <span
                  className={`font-mono font-bold ${
                    report.companionPortFallbackActive
                      ? "text-amber-300"
                      : "text-white"
                  }`}
                >
                  :{report.companionPort}
                  {report.companionPortFallbackActive ? " (自動回避)" : ""}
                </span>
              </div>
            </div>

            {report.telemetryBindError && (
              <div className="bg-red-950/60 border border-red-500/60 p-2 text-[11px] text-red-200 leading-relaxed">
                ポートバインドエラー: {report.telemetryBindError}
              </div>
            )}

            <div className="grid grid-cols-2 gap-2 text-[11px]">
              <div className="bg-[#141519] border border-[#2a2c32] px-2.5 py-1.5 flex items-center justify-between gap-2">
                <span className="text-zinc-400 shrink-0">配布チャネル / 更新</span>
                <span className="font-bold text-white text-right truncate">
                  {report.distributionChannel === "microsoft_store"
                    ? "Microsoft Store (MSIX・Store管理)"
                    : updaterStatus?.phase === "checking"
                      ? "更新を確認中..."
                      : updaterStatus?.phase === "downloading"
                        ? `v${updaterStatus.availableVersion || ""} ダウンロード中`
                        : updaterStatus?.phase === "waiting_for_idle"
                          ? `v${updaterStatus.availableVersion || ""} 待機中 (${
                              updaterStatus.blockedReason || "準備完了後に自動適用"
                            })`
                          : updaterStatus?.phase === "update_available"
                            ? `v${updaterStatus.availableVersion || ""} 利用可能 (手動更新待ち)`
                            : updaterStatus?.phase === "channel_switch_available"
                              ? `v${updaterStatus.availableVersion || ""} チャネル切替準備完了`
                              : updaterStatus?.phase === "disabled"
                                ? `自動更新OFF (${updaterStatus.channel === "dev" ? "dev" : "main"})`
                                : updaterStatus?.phase === "installing"
                                  ? `v${updaterStatus.availableVersion || ""} 自動適用中`
                                  : updaterStatus?.phase === "error"
                                    ? "自動更新エラー (後で再試行)"
                                    : updaterStatus?.channel === "dev"
                                      ? "通常インストーラー版 (Developer / dev)"
                                      : "通常インストーラー版 (起動時・待機時自動更新)"}
                </span>
              </div>
              <div className="bg-[#141519] border border-[#2a2c32] px-2.5 py-1.5 flex items-center justify-between gap-2">
                <span className="text-zinc-400">同梱DLL</span>
                <span
                  className={`font-mono font-bold ${
                    report.bundledPluginAvailable ? "text-[#4ee05c]" : "text-zinc-300"
                  }`}
                >
                  {report.bundledPluginAvailable
                    ? `同梱済 (${report.bundledPluginSha256?.slice(0, 12) || "verified"})`
                    : "ポータル同期"}
                </span>
              </div>
            </div>

            {report.distributionChannel !== "microsoft_store" &&
              updaterStatus?.lastError && (
                <div className="bg-amber-950/60 border border-amber-500/60 p-2 text-[11px] text-amber-200 leading-relaxed">
                  自動更新エラー詳細: {updaterStatus.lastError}
                </div>
              )}

            {report.lastError && (
              <div className="bg-amber-950/60 border border-amber-500/60 p-2 text-[11px] text-amber-200 leading-relaxed">
                {report.lastError}
              </div>
            )}

            {report.games.map((g) => (
              <div
                key={g.path}
                className="bg-[#141519] border border-[#2a2c32] p-2.5 text-xs space-y-1"
              >
                <div className="flex items-center justify-between">
                  <span className="font-bold text-white">{g.game}</span>
                  <span className="text-[11px] text-zinc-400 truncate max-w-[360px]">
                    {g.path}
                  </span>
                </div>
                <div className="grid grid-cols-4 gap-2 text-[11px] pt-0.5">
                  <span className={g.dllExists ? "text-[#4ee05c]" : "text-red-400"}>
                    DLL: {g.dllExists ? "OK" : "未配置"}
                  </span>
                  <span className={g.iniExists ? "text-[#4ee05c]" : "text-red-400"}>
                    INI: {g.iniExists ? "OK" : "未生成"}
                  </span>
                  <span
                    className={g.iniTokenOk ? "text-[#4ee05c]" : "text-amber-300"}
                  >
                    Token: {g.iniTokenOk ? "同期済" : "要修復"}
                  </span>
                  <span
                    className={g.iniPortOk ? "text-[#4ee05c]" : "text-amber-300"}
                  >
                    Port: {g.iniPortOk ? "OK" : "要修復"}
                  </span>
                </div>
              </div>
            ))}

            {report.games.length === 0 && (
              <div className="bg-[#141519] border border-[#2a2c32] p-3 text-xs text-amber-300">
                ETS2 / ATS インストール先が未検出です。ゲーム起動後に「DLL/INI修復」を実行してください。
              </div>
            )}
          </>
        ) : (
          <div className="h-36 flex items-center justify-center text-xs text-zinc-400">
            診断データを取得しています...
          </div>
        )}

        {citySyncResult && citySyncResult.length > 0 && (
          <div className="bg-[#151828] border border-[#3ca4d4] p-2.5 text-xs text-[#64c4ed]">
            都市辞書同期結果:{" "}
            {citySyncResult
              .map(
                (s) =>
                  `${s.game.toUpperCase()} (${s.buildId || "N/A"}: 抽出${s.extractedCount} / 同期${s.syncedCount})`
              )
              .join(" ・ ")}
          </div>
        )}
      </div>

      <div className="bg-[#1a1b1f] px-3 py-2 border-t border-[#2c2e33] flex items-center gap-1.5 shrink-0">
        <button
          type="button"
          onClick={onBack}
          className="h-10 px-4 bg-[#3d3f44] hover:bg-[#4c4e54] text-white text-xs font-bold rounded-[2px]"
        >
          戻る
        </button>
        <button
          type="button"
          onClick={onSyncDlc}
          disabled={isSyncingDlc}
          className="h-10 px-3 bg-[#3d3f44] hover:bg-[#4c4e54] text-white text-xs font-bold rounded-[2px]"
        >
          {isSyncingDlc ? "DLC同期中..." : "DLC同期"}
        </button>
        <button
          type="button"
          onClick={onFlushQueue}
          className="h-10 px-3 bg-[#3d3f44] hover:bg-[#4c4e54] text-white text-xs font-bold rounded-[2px]"
        >
          未送信再送
        </button>
        {canSyncCities && (
          <button
            type="button"
            onClick={onSyncCities}
            disabled={isSyncingCities}
            className="h-10 px-3 bg-[#3d3f44] hover:bg-[#4c4e54] text-white text-xs font-bold rounded-[2px]"
          >
            {isSyncingCities ? "抽出中..." : "都市辞書"}
          </button>
        )}
        <button
          type="button"
          onClick={onManualInstallPlugin}
          disabled={isRepairing}
          className="ml-auto h-10 px-3 bg-[#3d3f44] hover:bg-[#4c4e54] text-white text-xs font-bold rounded-[2px]"
          title="ETS2 / ATS のフォルダを手動で指定して DLL / INI を配置します"
        >
          手動フォルダ配置
        </button>
        <button
          type="button"
          onClick={onRepairPlugin}
          disabled={isRepairing}
          className="h-10 px-4 bg-[#0e7a82] hover:bg-[#1398a3] text-white text-xs font-bold rounded-[2px]"
        >
          {isRepairing ? "修復中..." : "DLL/INI修復"}
        </button>
      </div>
    </div>
  );
};
