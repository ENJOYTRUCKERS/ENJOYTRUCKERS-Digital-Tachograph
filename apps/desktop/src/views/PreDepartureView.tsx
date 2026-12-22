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
    "bg-[#494968] hover:bg-[#57577a] active:bg-[#3c3c56] text-white h-[56px] text-[15px] font-bold flex items-center justify-center relative select-none";

  const toggleItem = (item: string) => {
    setCheckedItems((prev) =>
      prev.includes(item) ? prev.filter((x) => x !== item) : [...prev, item]
    );
  };

  return (
    <div className="flex-1 bg-[#0c0f1a] flex flex-col justify-between min-h-0 relative">
      <div className="flex-1 flex flex-col justify-center px-8 space-y-3">
        {/* 車両モード切替（トラック / Coach DLC バス / 自動） */}
        <div className="flex items-center gap-2 pb-1">
          <span className="w-36 text-[13px] font-bold text-zinc-300 shrink-0">
            車両モード
          </span>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => onChangeVehicleMode?.("truck", false)}
              className={`px-2.5 py-1 text-xs font-bold rounded-[2px] flex items-center gap-1 border ${
                !vehicleModeAuto && vehicleMode === "truck"
                  ? "bg-[#0c6b73] border-[#49c5cf] text-white"
                  : "bg-[#1a1e30] border-[#303652] text-zinc-300"
              }`}
            >
              <Truck className="w-3.5 h-3.5" />
              トラック
            </button>
            <button
              type="button"
              onClick={() => onChangeVehicleMode?.("bus", false)}
              className={`px-2.5 py-1 text-xs font-bold rounded-[2px] flex items-center gap-1 border ${
                !vehicleModeAuto && vehicleMode === "bus"
                  ? "bg-[#0c6b73] border-[#49c5cf] text-white"
                  : "bg-[#1a1e30] border-[#303652] text-zinc-300"
              }`}
            >
              <Bus className="w-3.5 h-3.5" />
              バス (Coach)
            </button>
            <button
              type="button"
              onClick={() => onChangeVehicleMode?.(vehicleMode, true)}
              className={`px-2.5 py-1 text-xs font-bold rounded-[2px] border ${
                vehicleModeAuto
                  ? "bg-[#26939e] border-[#64c4ed] text-white"
                  : "bg-[#1a1e30] border-[#303652] text-zinc-300"
              }`}
            >
              自動 ({vehicleMode === "bus" ? "バス" : "トラック"})
            </button>
          </div>
        </div>

        <div className="flex items-baseline">
          <span className="w-36 text-[17px] font-bold text-zinc-100 shrink-0">
            乗務員番号
          </span>
          <span className="text-white text-[19px] font-bold tabular-nums">
            {loginId || "---"}
          </span>
        </div>

        <div className="flex items-baseline">
          <span className="w-36 text-[17px] font-bold text-zinc-100 shrink-0">
            乗務員名
          </span>
          <span className="text-white text-[19px] font-bold truncate">
            {loginName}
          </span>
        </div>

        <div className="flex items-center flex-wrap gap-3 pt-1 text-xs">
          <button
            type="button"
            onClick={() => {
              setAlcoholInput("0.00");
              setShowAlcoholModal(true);
            }}
            className={`px-2.5 py-1 rounded-[2px] font-bold flex items-center gap-1 border ${
              alcoholPreChecked
                ? "bg-emerald-900/60 border-emerald-500 text-emerald-200"
                : "bg-[#1a1e30] border-[#3c4263] text-amber-300 hover:bg-[#242a42]"
            }`}
          >
            <ShieldCheck className="w-3.5 h-3.5" />
            {alcoholPreChecked
              ? `出庫前ALC: 正常 (${(lastAlcoholMgL ?? 0).toFixed(2)})`
              : "出庫前アルコール測定"}
          </button>

          {effectiveInspectionDone && (
            <span className="text-[#64c4ed] font-bold">始業点検: 確認済</span>
          )}
          {effectiveTwoMan && (
            <span className="text-[#64c4ed] font-bold">
              ツーマン{coDriverName ? `（副: ${coDriverName}）` : ""}
            </span>
          )}
          {citySyncResult && citySyncResult.length > 0 && (
            <span className="text-zinc-400">
              都市辞書:{" "}
              {citySyncResult
                .map((s) => `${s.game.toUpperCase()}:${s.syncedCount}`)
                .join(" / ")}
            </span>
          )}
        </div>
      </div>

      {/* 実機 5列×2行 始業操作パッド */}
      <div className="grid grid-cols-5 grid-rows-2 gap-[2px] bg-[#1a1c2a] p-[2px] select-none">
        <button
          type="button"
          onClick={() => setShowInspectionModal(true)}
          className={
            effectiveInspectionDone
              ? "bg-[#26939e] hover:bg-[#2daab6] text-white h-[56px] text-[15px] font-bold"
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
              ? "bg-[#26939e] hover:bg-[#2daab6] text-white h-[56px] text-[15px] font-bold"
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

        <div className="bg-[#1b1c2a] h-[56px]" aria-hidden="true" />

        <button
          type="button"
          onClick={() => onDepart(effectiveTwoMan)}
          className="bg-gradient-to-b from-[#49b3e3] to-[#3293c4] hover:from-[#57bef0] hover:to-[#3ea1d2] active:from-[#2c88b5] active:to-[#24729b] text-white h-[56px] text-[18px] font-bold"
        >
          出庫
        </button>
      </div>

      {/* 日常点検チェックリストモーダル */}
      {showInspectionModal && (
        <div className="fixed inset-0 z-50 bg-black/80 flex items-center justify-center p-3">
          <div className="bg-[#121626] border border-[#3fa7da] rounded p-3.5 w-full max-w-md space-y-2.5">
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
                        ? "bg-[#1a3342] border-[#49b3e3] text-white"
                        : "bg-[#1a1e30] border-[#2e3450] text-zinc-300"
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
                className="bg-[#525074] hover:bg-[#62608a] text-white h-8 px-4 text-xs font-bold rounded-[2px]"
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
                className="bg-gradient-to-b from-[#55b9ea] to-[#3999cb] text-white h-8 px-6 text-xs font-bold rounded-[2px]"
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
          <div className="bg-[#121626] border border-[#3fa7da] rounded p-4 w-full max-w-sm space-y-3">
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
                className="bg-[#525074] hover:bg-[#62608a] text-white h-8 px-3 text-xs font-bold rounded-[2px]"
              >
                解除
              </button>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => setShowCoDriverModal(false)}
                  className="bg-[#393b52] text-white h-8 px-3 text-xs font-bold rounded-[2px]"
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
                  className="bg-gradient-to-b from-[#55b9ea] to-[#3999cb] text-white h-8 px-5 text-xs font-bold rounded-[2px]"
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
          <div className="bg-[#121626] border border-[#3fa7da] rounded p-4 w-full max-w-sm space-y-3">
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
                className="bg-[#525074] text-white h-8 px-4 text-xs font-bold rounded-[2px]"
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
                className="bg-gradient-to-b from-[#55b9ea] to-[#3999cb] text-white h-8 px-6 text-xs font-bold rounded-[2px]"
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
