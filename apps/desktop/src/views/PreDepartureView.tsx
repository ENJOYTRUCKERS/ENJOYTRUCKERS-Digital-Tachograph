import React, { useState } from "react";
import { Bus, CheckSquare, ShieldCheck, Square, Truck, Users } from "lucide-react";
import {
  DAILY_INSPECTION_ITEMS,
  evaluateAlcoholCheck,
} from "../lib/phase1Helpers";
import type {
  CitySyncSummary,
  DtsViewId,
  VehicleMode,
} from "../types/tachograph";

interface PreDepartureViewProps {
  loginId: string;
  loginName: string;
  citySyncResult: CitySyncSummary[] | null;
  activeDispatchCount: number;
  vehicleMode?: VehicleMode;
  vehicleModeAuto?: boolean;
  dailyInspectionDone?: boolean;
  twoManMode?: boolean;
  coDriverId?: string;
  coDriverName?: string;
  alcoholPreChecked?: boolean;
  lastAlcoholMgL?: number | null;
  onDepart: (twoManMode: boolean) => void;
  onBackToLogin: () => void;
  onNavigate: (view: DtsViewId) => void;
  onChangeVehicleMode?: (mode: VehicleMode, autoDetect: boolean) => void;
  onCompleteDailyInspection?: (items: string[]) => void;
  onSetCoDriver?: (enabled: boolean, id: string, name: string) => void;
  onRecordAlcoholCheck?: (timing: string, mgL: number, passed: boolean) => void;
}

export const PreDepartureView: React.FC<PreDepartureViewProps> = ({
  loginId,
  loginName,
  citySyncResult,
  activeDispatchCount,
  vehicleMode = "truck",
  vehicleModeAuto = true,
  dailyInspectionDone = false,
  twoManMode = false,
  coDriverId = "",
  coDriverName = "",
  alcoholPreChecked = false,
  lastAlcoholMgL = null,
  onDepart,
  onBackToLogin,
  onNavigate,
  onChangeVehicleMode,
  onCompleteDailyInspection,
  onSetCoDriver,
  onRecordAlcoholCheck,
}) => {
  const [localInspectionDone, setLocalInspectionDone] = useState(false);
  const [localTwoManMode, setLocalTwoManMode] = useState(false);
  const [showInspectionModal, setShowInspectionModal] = useState(false);
  const [checkedItems, setCheckedItems] = useState<string[]>([]);
  const [showCoDriverModal, setShowCoDriverModal] = useState(false);
  const [draftCoId, setDraftCoId] = useState(coDriverId);
  const [draftCoName, setDraftCoName] = useState(coDriverName);
  const [showAlcoholModal, setShowAlcoholModal] = useState(false);
  const [alcoholInput, setAlcoholInput] = useState("0.00");

  const effectiveInspectionDone = dailyInspectionDone || localInspectionDone;
  const effectiveTwoMan = twoManMode || localTwoManMode;

  const btnStyle =
    "bg-[#3d3f44] hover:bg-[#4c4e54] active:bg-[#2f3034] border-t border-white/10 text-white h-[56px] text-[15px] font-bold flex items-center justify-center relative select-none transition-colors";

  const toggleItem = (item: string) => {
    setCheckedItems((prev) =>
      prev.includes(item) ? prev.filter((x) => x !== item) : [...prev, item]
    );
  };

  return (
    <div className="flex-1 bg-black flex flex-col justify-between min-h-0 relative">
      <div className="flex-1 flex flex-col justify-center px-10 space-y-4">
        <div className="flex items-baseline">
          <span className="w-36 text-[18px] font-bold text-zinc-200 shrink-0">
            乗務員番号
          </span>
          <span className="text-white text-[26px] font-bold tabular-nums tracking-wider">
            {loginId || "---"}
          </span>
        </div>

        <div className="flex items-baseline">
          <span className="w-36 text-[18px] font-bold text-zinc-200 shrink-0">
            乗務員名
          </span>
          <span className="text-white text-[28px] font-bold truncate">
            {loginName}
          </span>
        </div>

        {/* コンパクト1行ステータス＆車両モードバー */}
        <div className="flex items-center flex-wrap gap-2 pt-2 border-t border-[#222326] text-[11px]">
          <div className="flex items-center gap-1 shrink-0">
            <button
              type="button"
              onClick={() => onChangeVehicleMode?.("truck", false)}
              className={`px-2 py-0.5 font-bold rounded-[2px] flex items-center gap-1 border transition-colors ${
                !vehicleModeAuto && vehicleMode === "truck"
                  ? "bg-[#0e7a82] border-[#1398a3] text-white"
                  : "bg-[#1a1b1f] border-[#2e3036] text-zinc-300 hover:bg-[#26282e]"
              }`}
            >
              <Truck className="w-3 h-3" />
              トラック
            </button>
            <button
              type="button"
              onClick={() => onChangeVehicleMode?.("bus", false)}
              className={`px-2 py-0.5 font-bold rounded-[2px] flex items-center gap-1 border transition-colors ${
                !vehicleModeAuto && vehicleMode === "bus"
                  ? "bg-[#0e7a82] border-[#1398a3] text-white"
                  : "bg-[#1a1b1f] border-[#2e3036] text-zinc-300 hover:bg-[#26282e]"
              }`}
            >
              <Bus className="w-3 h-3" />
              バス
            </button>
            <button
              type="button"
              onClick={() => onChangeVehicleMode?.(vehicleMode, true)}
              className={`px-2 py-0.5 font-bold rounded-[2px] border transition-colors ${
                vehicleModeAuto
                  ? "bg-[#0c6b73] border-[#49c5cf] text-white"
                  : "bg-[#1a1b1f] border-[#2e3036] text-zinc-300 hover:bg-[#26282e]"
              }`}
            >
              自動({vehicleMode === "bus" ? "バス" : "トラック"})
            </button>
          </div>

          {alcoholPreChecked && (
            <span className="px-2 py-0.5 bg-emerald-900/50 border border-emerald-500/70 text-emerald-200 font-bold rounded-[2px] inline-flex items-center gap-1">
              <ShieldCheck className="w-3 h-3" />
              ALC正常 ({(lastAlcoholMgL ?? 0).toFixed(2)})
            </span>
          )}
          {effectiveInspectionDone && (
            <span className="text-[#64c4ed] font-bold">始業点検済</span>
          )}
          {effectiveTwoMan && (
            <span className="text-[#64c4ed] font-bold">
              ツーマン{coDriverName ? `(${coDriverName})` : ""}
            </span>
          )}
          {citySyncResult && citySyncResult.length > 0 && (
            <span className="text-zinc-400 ml-auto tabular-nums">
              辞書:{" "}
              {citySyncResult
                .map((s) => `${s.game.toUpperCase()}:${s.syncedCount}`)
                .join(" / ")}
            </span>
          )}
        </div>
      </div>

      {/* 実機 5列×2行 始業操作パッド */}
      <div className="grid grid-cols-5 grid-rows-2 gap-[2px] bg-[#141518] p-[2px] select-none">
        <button
          type="button"
          onClick={() => setShowInspectionModal(true)}
          className={
            effectiveInspectionDone
              ? "bg-[#0c6b73] hover:bg-[#108690] border-t border-white/15 text-white h-[56px] text-[15px] font-bold transition-colors"
              : btnStyle
          }
        >
          始業点検
        </button>

        <button
          type="button"
          onClick={() => onNavigate("diagnostics")}
          className={btnStyle}
        >
          点検
        </button>

        <button
          type="button"
          onClick={() => onNavigate("settings")}
          className={btnStyle}
        >
          設定確認
        </button>

        <button
          type="button"
          onClick={() => {
            setDraftCoId(coDriverId);
            setDraftCoName(coDriverName);
            setShowCoDriverModal(true);
          }}
          className={
            effectiveTwoMan
              ? "bg-[#0c6b73] hover:bg-[#108690] border-t border-white/15 text-white h-[56px] text-[15px] font-bold transition-colors"
              : btnStyle
          }
        >
          ツーマン
        </button>

        <button
          type="button"
          onClick={() => onNavigate("academy_exam")}
          className="bg-[#5a2942] hover:bg-[#703352] active:bg-[#471f34] text-white h-[56px] text-[14px] font-bold flex items-center justify-center relative select-none"
        >
          技能試験
        </button>

        <button type="button" onClick={onBackToLogin} className={btnStyle}>
          戻る
        </button>

        <button
          type="button"
          onClick={() => onNavigate("dispatch")}
          className={btnStyle}
        >
          指示書
          {activeDispatchCount > 0 && (
            <span className="absolute top-1 right-1.5 w-2 h-2 rounded-full bg-amber-400" />
          )}
        </button>

        <button
          type="button"
          onClick={() => onNavigate("nav")}
          className={btnStyle}
        >
          コース
        </button>

        <button
          type="button"
          onClick={() => {
            setAlcoholInput("0.00");
            setShowAlcoholModal(true);
          }}
          className={
            alcoholPreChecked
              ? "bg-[#0c6b73] hover:bg-[#108690] border-t border-white/15 text-white h-[56px] text-[15px] font-bold flex items-center justify-center gap-1 transition-colors"
              : "bg-[#3d3f44] hover:bg-[#4c4e54] active:bg-[#2f3034] border-t border-white/10 text-amber-200 h-[56px] text-[14px] font-bold flex items-center justify-center gap-1 transition-colors"
          }
        >
          <ShieldCheck className="w-4 h-4 shrink-0" />
          アルコール
        </button>

        <button
          type="button"
          onClick={() => onDepart(effectiveTwoMan)}
          className="bg-[#0e7a82] hover:bg-[#1398a3] active:bg-[#0a5a61] border-t border-white/20 text-white h-[56px] text-[18px] font-bold transition-colors"
        >
          出庫
        </button>
      </div>

      {/* 日常点検チェックリストモーダル */}
      {showInspectionModal && (
        <div className="fixed inset-0 z-50 bg-black/80 flex items-center justify-center p-3">
          <div className="bg-[#141519] border border-[#0e7a82] rounded-[2px] p-3.5 w-full max-w-md space-y-2.5">
            <div className="flex items-center justify-between">
              <span className="text-sm font-bold text-[#64c4ed]">
                日常点検チェックリスト（8項目）
              </span>
              <button
                type="button"
                onClick={() => setCheckedItems([...DAILY_INSPECTION_ITEMS])}
                className="px-2 py-1 bg-[#0c6b73] hover:bg-[#108690] text-white text-[11px] font-bold rounded-[2px]"
              >
                全項目異常なし
              </button>
            </div>
            <div className="grid grid-cols-2 gap-1.5 max-h-56 overflow-y-auto">
              {DAILY_INSPECTION_ITEMS.map((item) => {
                const checked = checkedItems.includes(item);
                return (
                  <button
                    key={item}
                    type="button"
                    onClick={() => toggleItem(item)}
                    className={`flex items-center gap-1.5 p-2 text-left text-[11px] font-bold rounded-[2px] border ${
                      checked
                        ? "bg-[#0c6b73]/40 border-[#49c5cf] text-white"
                        : "bg-[#1a1b1f] border-[#2e3036] text-zinc-300"
                    }`}
                  >
                    {checked ? (
                      <CheckSquare className="w-3.5 h-3.5 text-[#49b3e3] shrink-0" />
                    ) : (
                      <Square className="w-3.5 h-3.5 text-zinc-500 shrink-0" />
                    )}
                    <span>{item}</span>
                  </button>
                );
              })}
            </div>
            <div className="flex items-center justify-between pt-1">
              <button
                type="button"
                onClick={() => setShowInspectionModal(false)}
                className="bg-[#3d3f44] hover:bg-[#4c4e54] text-white h-8 px-4 text-xs font-bold rounded-[2px]"
              >
                戻る
              </button>
              <button
                type="button"
                onClick={() => {
                  const finalItems =
                    checkedItems.length > 0
                      ? checkedItems
                      : [...DAILY_INSPECTION_ITEMS];
                  setLocalInspectionDone(true);
                  onCompleteDailyInspection?.(finalItems);
                  setShowInspectionModal(false);
                }}
                className="bg-[#0e7a82] hover:bg-[#1398a3] text-white h-8 px-6 text-xs font-bold rounded-[2px]"
              >
                点検確定
              </button>
            </div>
          </div>
        </div>
      )}

      {/* ツーマン副乗務員登録モーダル */}
      {showCoDriverModal && (
        <div className="fixed inset-0 z-50 bg-black/80 flex items-center justify-center p-3">
          <div className="bg-[#141519] border border-[#0e7a82] rounded-[2px] p-4 w-full max-w-sm space-y-3">
            <div className="flex items-center gap-2 text-[#64c4ed] font-bold text-sm">
              <Users className="w-4 h-4" />
              <span>ツーマン運行・副乗務員登録</span>
            </div>
            <div className="space-y-2 text-xs">
              <label className="block">
                <span className="text-zinc-300 font-bold">副乗務員番号</span>
                <input
                  type="text"
                  value={draftCoId}
                  onChange={(e) => setDraftCoId(e.target.value)}
                  placeholder="例: 1002"
                  className="mt-1 w-full bg-white text-black h-8 px-2.5 font-bold tabular-nums rounded-[2px]"
                />
              </label>
              <label className="block">
                <span className="text-zinc-300 font-bold">副乗務員名</span>
                <input
                  type="text"
                  value={draftCoName}
                  onChange={(e) => setDraftCoName(e.target.value)}
                  placeholder="例: 交代ドライバー"
                  className="mt-1 w-full bg-white text-black h-8 px-2.5 font-bold rounded-[2px]"
                />
              </label>
            </div>
            <div className="flex items-center justify-between pt-1">
              <button
                type="button"
                onClick={() => {
                  setLocalTwoManMode(false);
                  onSetCoDriver?.(false, "", "");
                  setShowCoDriverModal(false);
                }}
                className="bg-[#3d3f44] hover:bg-[#4c4e54] text-white h-8 px-3 text-xs font-bold rounded-[2px]"
              >
                解除
              </button>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => setShowCoDriverModal(false)}
                  className="bg-[#26282e] hover:bg-[#34363e] text-white h-8 px-3 text-xs font-bold rounded-[2px]"
                >
                  戻る
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setLocalTwoManMode(true);
                    onSetCoDriver?.(
                      true,
                      draftCoId.trim(),
                      draftCoName.trim() || "副乗務員"
                    );
                    setShowCoDriverModal(false);
                  }}
                  className="bg-[#0e7a82] hover:bg-[#1398a3] text-white h-8 px-5 text-xs font-bold rounded-[2px]"
                >
                  登録
                </button>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* 出庫前アルコール測定モーダル（動画17） */}
      {showAlcoholModal && (
        <div className="fixed inset-0 z-50 bg-black/80 flex items-center justify-center p-3">
          <div className="bg-[#141519] border border-[#0e7a82] rounded-[2px] p-4 w-full max-w-sm space-y-3">
            <div className="flex items-center gap-2 text-[#64c4ed] font-bold text-sm">
              <ShieldCheck className="w-4 h-4" />
              <span>出庫前アルコール測定（動画17）</span>
            </div>
            <div className="flex items-center gap-2">
              <input
                type="number"
                step="0.01"
                min="0"
                value={alcoholInput}
                onChange={(e) => setAlcoholInput(e.target.value)}
                className="flex-1 bg-white text-black h-9 px-3 font-bold tabular-nums rounded-[2px]"
              />
              <span className="text-xs font-bold text-white">mg/L</span>
            </div>
            <div className="flex items-center justify-between pt-1">
              <button
                type="button"
                onClick={() => setShowAlcoholModal(false)}
                className="bg-[#3d3f44] text-white h-8 px-4 text-xs font-bold rounded-[2px]"
              >
                戻る
              </button>
              <button
                type="button"
                onClick={() => {
                  const res = evaluateAlcoholCheck(
                    Number.parseFloat(alcoholInput)
                  );
                  onRecordAlcoholCheck?.("pre_departure", res.mgL, res.passed);
                  setShowAlcoholModal(false);
                }}
                className="bg-[#0e7a82] hover:bg-[#1398a3] text-white h-8 px-6 text-xs font-bold rounded-[2px]"
              >
                測定記録
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
