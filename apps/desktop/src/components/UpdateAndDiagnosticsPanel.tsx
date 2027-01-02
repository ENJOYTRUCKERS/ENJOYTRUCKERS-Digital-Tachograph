import React, { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  Eye,
  FileWarning,
  GitBranch,
  RefreshCw,
  Send,
  ShieldCheck,
  Users,
} from "lucide-react";
import type {
  AutoUpdateMode,
  AutoUpdaterStatus,
  DistributionInfo,
  ErrorLogBundlePreview,
  ErrorLogConfig,
  ErrorLogLevel,
  ErrorLogUploadMode,
  ErrorReportSendResult,
  MapPlayerVisibility,
  UpdateChannel,
} from "../types/tachograph";

const DEFAULT_ERROR_LOG_CONFIG: ErrorLogConfig = {
  level: "off",
  upload_mode: "manual",
  include_game_log: true,
  include_game_crash: true,
  include_dx11_log: true,
  include_app_log: true,
};

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${Math.round(bytes)} B`;
}

function formatUnixTime(unix?: number | null): string {
  if (!unix) return "未実行";
  try {
    return new Date(unix * 1000).toLocaleString("ja-JP", {
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
    });
  } catch {
    return "不明";
  }
}

interface UpdateAndDiagnosticsPanelProps {
  mapPlayerVisibility: MapPlayerVisibility;
  onChangeMapPlayerVisibility: (next: MapPlayerVisibility) => void;
}

export const UpdateAndDiagnosticsPanel: React.FC<UpdateAndDiagnosticsPanelProps> = ({
  mapPlayerVisibility,
  onChangeMapPlayerVisibility,
}) => {
  const [distInfo, setDistInfo] = useState<DistributionInfo | null>(null);
  const [updaterStatus, setUpdaterStatus] = useState<AutoUpdaterStatus | null>(null);
  const [savingUpdater, setSavingUpdater] = useState(false);
  const [updaterNotice, setUpdaterNotice] = useState<string | null>(null);

  const [logCfg, setLogCfg] = useState<ErrorLogConfig>(DEFAULT_ERROR_LOG_CONFIG);
  const [savingLogCfg, setSavingLogCfg] = useState(false);
  const [preview, setPreview] = useState<ErrorLogBundlePreview | null>(null);
  const [previewOpen, setPreviewOpen] = useState(false);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [userNote, setUserNote] = useState("");
  const [sendingReport, setSendingReport] = useState(false);
  const [reportNotice, setReportNotice] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => {
    invoke<DistributionInfo>("get_distribution_info")
      .then((info) => setDistInfo(info))
      .catch(() => {});

    invoke<AutoUpdaterStatus>("get_auto_updater_status")
      .then((st) => setUpdaterStatus(st))
      .catch(() => {});

    invoke<ErrorLogConfig>("get_error_log_config")
      .then((cfg) => setLogCfg({ ...DEFAULT_ERROR_LOG_CONFIG, ...cfg }))
      .catch(() => {});

    let unlisten: (() => void) | null = null;
    listen<AutoUpdaterStatus>("auto_updater_status", (event) => {
      setUpdaterStatus(event.payload);
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});

    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const currentChannel: UpdateChannel =
    updaterStatus?.channel === "dev" ? "dev" : "public";
  const currentMode: AutoUpdateMode =
    updaterStatus?.autoUpdateMode === "notify_only"
      ? "notify_only"
      : updaterStatus?.autoUpdateMode === "off"
        ? "off"
        : "auto";
  const isStoreManaged =
    distInfo?.channel === "microsoft_store" || distInfo?.selfUpdaterEnabled === false;

  const updateUpdaterPrefs = useCallback(
    async (channel: UpdateChannel, mode: AutoUpdateMode) => {
      setSavingUpdater(true);
      setUpdaterNotice(null);
      try {
        const next = await invoke<AutoUpdaterStatus>("set_updater_preferences", {
          channel,
          autoUpdateMode: mode,
        });
        setUpdaterStatus(next);
        setUpdaterNotice(
          channel === "dev"
            ? "デベロッパチャネル (dev) へ切り替えました。最新のテスト版を確認します。"
            : mode === "off"
              ? "自動アップデートを無効化しました。手動ボタンでのみ更新を確認します。"
              : mode === "notify_only"
                ? "通知のみモードへ変更しました。自動ダウンロード・実行は行いません。"
                : "アップデート設定を保存しました。"
        );
      } catch (err) {
        setUpdaterNotice(`設定保存に失敗しました: ${String(err)}`);
      } finally {
        setSavingUpdater(false);
      }
    },
    []
  );

  const handleManualCheck = async () => {
    setUpdaterNotice(null);
    try {
      const next = await invoke<AutoUpdaterStatus>("trigger_update_check");
      setUpdaterStatus(next);
      setUpdaterNotice("更新確認を開始しました。");
    } catch (err) {
      setUpdaterNotice(`更新確認に失敗しました: ${String(err)}`);
    }
  };

  const handleManualInstall = async () => {
    setUpdaterNotice(null);
    const isSwitch = updaterStatus?.phase === "channel_switch_available";
    try {
      const next = await invoke<AutoUpdaterStatus>("install_available_update", {
        allowDowngrade: isSwitch,
      });
      setUpdaterStatus(next);
      setUpdaterNotice("選択したバージョンのダウンロードと適用を開始しました。");
    } catch (err) {
      setUpdaterNotice(`更新適用に失敗しました: ${String(err)}`);
    }
  };

  const saveLogConfig = useCallback(async (next: ErrorLogConfig) => {
    setLogCfg(next);
    setSavingLogCfg(true);
    setReportNotice(null);
    try {
      const saved = await invoke<ErrorLogConfig>("save_error_log_config", {
        config: next,
      });
      setLogCfg({ ...DEFAULT_ERROR_LOG_CONFIG, ...saved });
    } catch (err) {
      setReportNotice({ ok: false, text: `設定保存失敗: ${String(err)}` });
    } finally {
      setSavingLogCfg(false);
    }
  }, []);

  const handlePreview = async () => {
    setPreviewLoading(true);
    setPreviewOpen(true);
    setReportNotice(null);
    try {
      const data = await invoke<ErrorLogBundlePreview>("preview_error_log_bundle", {
        levelOverride: logCfg.level === "off" ? "detailed" : logCfg.level,
      });
      setPreview(data);
    } catch (err) {
      setReportNotice({ ok: false, text: `プレビュー取得失敗: ${String(err)}` });
    } finally {
      setPreviewLoading(false);
    }
  };

  const handleSendReport = async () => {
    setSendingReport(true);
    setReportNotice(null);
    try {
      const res = await invoke<ErrorReportSendResult>("send_error_log_report", {
        userNote: userNote.trim() || null,
        trigger: "manual_submit",
      });
      setReportNotice({ ok: res.sent || res.skippedDuplicate, text: res.message });
      if (res.sent && res.sentUnix) {
        setLogCfg((prev) => ({
          ...prev,
          last_sent_hash: res.reportHash,
          last_sent_unix: res.sentUnix,
        }));
        setUserNote("");
      }
    } catch (err) {
      setReportNotice({ ok: false, text: String(err) });
    } finally {
      setSendingReport(false);
    }
  };

  return (
    <div className="space-y-2.5">
      {/* 1. Update Channel & Auto-Update Mode */}
      <div className="bg-[#141519] border border-[#2a2c32] p-2.5 space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#2a2c32] pb-1">
          <span className="font-bold text-[#64c4ed] inline-flex items-center gap-1.5">
            <GitBranch className="w-3.5 h-3.5" />
            <span>バージョンチャネル・自動アップデート設定</span>
          </span>
          <span className="text-[10px] font-mono tabular-nums px-1.5 py-0.5 bg-[#0a0a0c] border border-[#2a2c32] text-zinc-200 rounded-[2px]">
            v{updaterStatus?.currentVersion ?? distInfo?.appVersion ?? "---"} ({currentChannel === "dev" ? "dev" : "main"})
          </span>
        </div>

        {isStoreManaged ? (
          <div className="text-[10px] text-zinc-300 bg-[#0a0a0c] border border-[#2a2c32] p-2 rounded-[2px]">
            Microsoft Store (MSIX) 版は Store 側で更新が管理されるため、リリースチャネル切替・自動更新制御の対象外です。
          </div>
        ) : (
          <>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
              <button
                type="button"
                disabled={savingUpdater}
                onClick={() => void updateUpdaterPrefs("public", currentMode)}
                className={`p-2 rounded-[2px] border text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155] ${
                  currentChannel === "public"
                    ? "bg-[#3ca4d4]/20 border-[#3ca4d4] text-white"
                    : "bg-[#0e101c] border-[#25283d] text-zinc-300 hover:border-white/25"
                }`}
              >
                <div className="text-[11px] font-bold">パブリック (main / 安定版)</div>
                <div className="text-[10px] text-zinc-400 mt-0.5">
                  動作確認済みの通常リリースを受け取ります（推奨）
                </div>
              </button>
              <button
                type="button"
                disabled={savingUpdater}
                onClick={() => void updateUpdaterPrefs("dev", currentMode)}
                className={`p-2 rounded-[2px] border text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155] ${
                  currentChannel === "dev"
                    ? "bg-[#ff1155]/20 border-[#ff1155] text-white"
                    : "bg-[#0e101c] border-[#25283d] text-zinc-300 hover:border-white/25"
                }`}
              >
                <div className="text-[11px] font-bold">デベロッパ (dev / 先行テスト版)</div>
                <div className="text-[10px] text-zinc-400 mt-0.5">
                  最新の修正や試験機能（プレリリース）を先行検証できます
                </div>
              </button>
            </div>

            {currentChannel === "dev" && (
              <div className="flex items-start gap-1.5 text-[10px] text-amber-200 bg-amber-500/10 border border-amber-400/40 px-2 py-1.5 rounded-[2px]">
                <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5 text-amber-300" />
                <span>
                  デベロッパチャネルは開発中のビルドが配信されるため、予期しない不具合が発生する場合があります。問題時はパブリックチャネルへ戻してください。
                </span>
              </div>
            )}

            <div className="space-y-1">
              <div className="text-[10px] font-bold text-zinc-300">自動アップデート動作</div>
              <div className="grid grid-cols-3 gap-1.5 text-[10px]">
                {(
                  [
                    { id: "auto", label: "自動更新（待機時）" },
                    { id: "notify_only", label: "通知のみ（手動）" },
                    { id: "off", label: "無効（確認OFF）" },
                  ] as const
                ).map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    disabled={savingUpdater}
                    onClick={() => void updateUpdaterPrefs(currentChannel, item.id)}
                    className={`px-2 py-1.5 rounded-[2px] border font-bold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155] ${
                      currentMode === item.id
                        ? "bg-[#193044] border-[#3ca4d4] text-white"
                        : "bg-[#0e101c] border-[#25283d] text-zinc-400 hover:text-zinc-200"
                    }`}
                  >
                    {item.label}
                  </button>
                ))}
              </div>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 bg-[#0a0a0c] border border-[#2a2c32] px-2.5 py-1.5 rounded-[2px] text-[10px]">
              <div className="text-zinc-300">
                状態:{" "}
                <span className="font-bold text-white">
                  {updaterStatus?.phase === "checking"
                    ? "更新確認中..."
                    : updaterStatus?.phase === "downloading"
                      ? `v${updaterStatus.availableVersion || ""} ダウンロード中...`
                      : updaterStatus?.phase === "installing"
                        ? `v${updaterStatus.availableVersion || ""} 適用中...`
                        : updaterStatus?.phase === "update_available"
                          ? `新バージョン v${updaterStatus.availableVersion || ""} が利用可能です`
                          : updaterStatus?.phase === "channel_switch_available"
                            ? `チャネル切替先 v${updaterStatus.availableVersion || ""} に切替可能`
                            : updaterStatus?.phase === "waiting_for_idle"
                              ? `v${updaterStatus.availableVersion || ""} 待機中 (${updaterStatus.blockedReason || "待機"})`
                              : updaterStatus?.phase === "disabled"
                                ? "自動確認 OFF"
                                : updaterStatus?.phase === "error"
                                  ? `エラー (${updaterStatus.lastError || "不明"})`
                                  : "最新"}
                </span>
                <span className="ml-2 text-zinc-500">
                  最終確認: {formatUnixTime(updaterStatus?.lastCheckedUnix)}
                </span>
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => void handleManualCheck()}
                  className="px-2 py-1 bg-[#2d2f45] hover:bg-[#3d3f5a] text-white font-bold rounded-[2px] inline-flex items-center gap-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155]"
                >
                  <RefreshCw className="w-3 h-3" />
                  <span>今すぐ確認</span>
                </button>
                {updaterStatus?.availableVersion && (
                  <button
                    type="button"
                    onClick={() => void handleManualInstall()}
                    className="px-2 py-1 bg-[#ff1155] hover:bg-[#e00e4b] text-white font-bold rounded-[2px] inline-flex items-center gap-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155]"
                  >
                    <Download className="w-3 h-3" />
                    <span>
                      {updaterStatus.phase === "channel_switch_available"
                        ? `v${updaterStatus.availableVersion} へ切替`
                        : `v${updaterStatus.availableVersion} を適用`}
                    </span>
                  </button>
                )}
              </div>
            </div>

            {updaterNotice && (
              <p className="text-[10px] text-sky-200 bg-sky-500/10 border border-sky-400/30 px-2 py-1 rounded-[2px]">
                {updaterNotice}
              </p>
            )}
          </>
        )}
      </div>

      {/* 2. Error Log Collection Settings (game.log etc.) */}
      <div className="bg-[#141519] border border-[#2a2c32] p-2.5 space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#2a2c32] pb-1">
          <span className="font-bold text-[#64c4ed] inline-flex items-center gap-1.5">
            <FileWarning className="w-3.5 h-3.5" />
            <span>診断・エラーログ収集（game.log.txt 等）</span>
          </span>
          <span className="text-[10px] text-zinc-400 inline-flex items-center gap-1">
            <ShieldCheck className="w-3 h-3 text-emerald-400" />
            <span>ユーザー名・トークン・LAN IPは自動マスク</span>
          </span>
        </div>

        <div className="grid grid-cols-3 gap-1.5 text-[10px]">
          {(
            [
              { id: "off", title: "OFF（送信しない）", desc: "端末内のみ保持" },
              { id: "basic", title: "標準（診断・DX11）", desc: "アプリ/プラグイン異常" },
              { id: "detailed", title: "詳細（game.log含む）", desc: "ETS2/ATSクラッシュ解析" },
            ] as { id: ErrorLogLevel; title: string; desc: string }[]
          ).map((opt) => (
            <button
              key={opt.id}
              type="button"
              disabled={savingLogCfg}
              onClick={() => void saveLogConfig({ ...logCfg, level: opt.id })}
              className={`p-2 rounded-[2px] border text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155] ${
                logCfg.level === opt.id
                  ? opt.id === "off"
                    ? "bg-[#2d2f45] border-zinc-400 text-white"
                    : "bg-[#193044] border-[#3ca4d4] text-white"
                  : "bg-[#0e101c] border-[#25283d] text-zinc-400 hover:text-zinc-200"
              }`}
            >
              <div className="font-bold">{opt.title}</div>
              <div className="text-[9px] text-zinc-400 mt-0.5">{opt.desc}</div>
            </button>
          ))}
        </div>

        {logCfg.level !== "off" && (
          <div className="space-y-2 pt-1">
            <div className="flex flex-wrap items-center justify-between gap-2 text-[10px]">
              <span className="font-bold text-zinc-300">送信タイミング</span>
              <div className="flex gap-1.5">
                {(
                  [
                    { id: "manual", label: "手動送信のみ" },
                    { id: "auto", label: "異常検知時に自動送信" },
                  ] as { id: ErrorLogUploadMode; label: string }[]
                ).map((m) => (
                  <button
                    key={m.id}
                    type="button"
                    disabled={savingLogCfg}
                    onClick={() => void saveLogConfig({ ...logCfg, upload_mode: m.id })}
                    className={`px-2.5 py-1 rounded-[2px] border font-bold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155] ${
                      logCfg.upload_mode === m.id
                        ? "bg-[#3ca4d4]/25 border-[#3ca4d4] text-white"
                        : "bg-[#0e101c] border-[#25283d] text-zinc-400"
                    }`}
                  >
                    {m.label}
                  </button>
                ))}
              </div>
            </div>

            <div className="grid grid-cols-2 sm:grid-cols-4 gap-1.5 text-[10px]">
              {(
                [
                  { key: "include_app_log", label: "アプリエラー/Panic" },
                  { key: "include_dx11_log", label: "enjoy_dx11.log" },
                  {
                    key: "include_game_log",
                    label: "game.log.txt",
                    disabled: logCfg.level !== "detailed",
                  },
                  {
                    key: "include_game_crash",
                    label: "game.crash.txt",
                    disabled: logCfg.level !== "detailed",
                  },
                ] as const
              ).map((item) => {
                const disabled = "disabled" in item ? Boolean(item.disabled) : false;
                const checked = Boolean(logCfg[item.key]);
                return (
                  <label
                    key={item.key}
                    className={`flex items-center gap-1.5 px-2 py-1 border rounded-[2px] ${
                      disabled
                        ? "bg-[#0a0a0c] border-[#22242b] text-zinc-600 cursor-not-allowed"
                        : "bg-[#0a0a0c] border-[#2a2c32] text-zinc-200 cursor-pointer"
                    }`}
                  >
                    <input
                      type="checkbox"
                      disabled={disabled || savingLogCfg}
                      checked={checked}
                      onChange={(e) =>
                        void saveLogConfig({
                          ...logCfg,
                          [item.key]: e.target.checked,
                        })
                      }
                      className="accent-[#ff1155]"
                    />
                    <span className="truncate">{item.label}</span>
                  </label>
                );
              })}
            </div>

            <div className="flex flex-wrap items-center gap-1.5">
              <input
                type="text"
                value={userNote}
                onChange={(e) => setUserNote(e.target.value)}
                maxLength={200}
                placeholder="状況メモ（任意: 例 起動直後に落ちる / 他プラグイン名など）"
                className="flex-1 min-w-[200px] bg-[#0a0a0c] border border-[#2a2c32] px-2 py-1 text-[10px] text-white rounded-[2px] focus:border-[#3ca4d4] focus:outline-none"
              />
              <button
                type="button"
                disabled={previewLoading}
                onClick={() => void handlePreview()}
                className="px-2.5 py-1 bg-[#2d2f45] hover:bg-[#3d3f5a] text-white text-[10px] font-bold rounded-[2px] inline-flex items-center gap-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155]"
              >
                <Eye className="w-3 h-3" />
                <span>{previewLoading ? "読込中..." : "内容プレビュー"}</span>
              </button>
              <button
                type="button"
                disabled={sendingReport}
                onClick={() => void handleSendReport()}
                className="px-2.5 py-1 bg-[#ff1155] hover:bg-[#e00e4b] disabled:opacity-60 text-white text-[10px] font-bold rounded-[2px] inline-flex items-center gap-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155]"
              >
                <Send className="w-3 h-3" />
                <span>{sendingReport ? "送信中..." : "診断ログを送信"}</span>
              </button>
            </div>

            <div className="text-[10px] text-zinc-500">
              最終送信: {formatUnixTime(logCfg.last_sent_unix)}
            </div>
          </div>
        )}

        {previewOpen && preview && (
          <div className="bg-[#0a0a0c] border border-[#2a2c32] p-2 rounded-[2px] space-y-1.5 text-[10px]">
            <div className="flex items-center justify-between">
              <span className="font-bold text-zinc-200">
                送信予定内容（合計 {formatBytes(preview.totalBytes)} / {preview.files.length}件）
              </span>
              <button
                type="button"
                onClick={() => setPreviewOpen(false)}
                className="text-zinc-400 hover:text-white underline"
              >
                閉じる
              </button>
            </div>
            {preview.files.length === 0 ? (
              <div className="text-zinc-500">対象ログファイルは見つかりませんでした。</div>
            ) : (
              <div className="space-y-1 max-h-36 overflow-y-auto">
                {preview.files.map((f) => (
                  <div
                    key={f.name}
                    className="border border-[#23252c] p-1.5 bg-[#111216] space-y-0.5"
                  >
                    <div className="flex items-center justify-between font-mono text-[9px] text-[#64c4ed]">
                      <span>{f.name}</span>
                      <span>
                        {formatBytes(f.byteSize)}
                        {f.truncated ? " (抜粋)" : ""}
                      </span>
                    </div>
                    <pre className="text-[9px] text-zinc-400 whitespace-pre-wrap break-all max-h-16 overflow-y-auto">
                      {f.content.slice(-500)}
                    </pre>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        {reportNotice && (
          <div
            className={`flex items-center gap-1.5 text-[10px] px-2 py-1 rounded-[2px] border ${
              reportNotice.ok
                ? "text-emerald-200 bg-emerald-500/10 border-emerald-400/30"
                : "text-rose-200 bg-rose-500/10 border-rose-400/30"
            }`}
          >
            {reportNotice.ok ? (
              <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
            ) : (
              <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
            )}
            <span>{reportNotice.text}</span>
          </div>
        )}
      </div>

      {/* 3. Map Other Players Visibility (syncs to DtsNavViewport) */}
      <div className="bg-[#141519] border border-[#2a2c32] p-2.5 flex flex-wrap items-center justify-between gap-2">
        <div className="space-y-0.5">
          <div className="font-bold text-[#64c4ed] inline-flex items-center gap-1.5">
            <Users className="w-3.5 h-3.5" />
            <span>地図上の他プレイヤー表示</span>
          </div>
          <p className="text-[10px] text-zinc-400">
            シングルプレイ時は TruckersMP プレイヤーを自動除外し、ETS2 / ATS / ProMods を混在させません。
          </p>
        </div>
        <div className="flex gap-1.5 text-[10px]">
          {(
            [
              { id: "auto", label: "自動（環境一致）" },
              { id: "vtc_only", label: "VTCメンバーのみ" },
              { id: "hidden", label: "非表示" },
            ] as { id: MapPlayerVisibility; label: string }[]
          ).map((opt) => (
            <button
              key={opt.id}
              type="button"
              onClick={() => onChangeMapPlayerVisibility(opt.id)}
              className={`px-2.5 py-1 rounded-[2px] border font-bold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#ff1155] ${
                mapPlayerVisibility === opt.id
                  ? "bg-[#193044] border-[#3ca4d4] text-white"
                  : "bg-[#0e101c] border-[#25283d] text-zinc-400 hover:text-zinc-200"
              }`}
            >
              {opt.label}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
};
