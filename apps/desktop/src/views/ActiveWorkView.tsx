import React, { useState } from "react";
import {
  Anchor,
  Bed,
  Bus,
  Coffee,
  Droplets,
  Fuel,
  Hourglass,
  Package,
  PackageOpen,
  ShieldCheck,
  TrainFront,
  Users,
} from "lucide-react";
import { AlphanumericPad } from "../components/shell/AlphanumericPad";
import { GreenModal } from "../components/shell/GreenModal";
import { NumericKeypad } from "../components/shell/NumericKeypad";
import type { DtsPhraseId } from "../lib/dtsVoiceCatalog";
import {
  evaluateAlcoholCheck,
  formatCargoDetailSummary,
  getLoadedStateLabel,
} from "../lib/phase1Helpers";
import type {
  CargoDetailInput,
  DtsViewId,
  TelemetryData,
  VehicleMode,
  WorkState,
} from "../types/tachograph";

type WorkSubScreen = "main" | "fuel" | "alarm" | "product" | "quantity" | "detail";

interface ActiveWorkViewProps {
  workState: WorkState;
  telemetry: TelemetryData;
  displayLabel: string;
  vehicleMode?: VehicleMode;
  alarmMinutesRemaining: number | null;
  onSetAlarmMinutes: (minutes: number | null) => void;
  onToggleLoaded: () => void;
  onFinishWork: () => void;
  onOpenDrivingStatus: () => void;
  onNavigate: (view: DtsViewId) => void;
  onSpeakPhrase?: (id: DtsPhraseId) => void;
  onPlayBeep?: () => void;
  onSaveFuelEntry?: (stationType: string, liters: number, oilChecked: boolean) => void;
  onSaveCargoDetail?: (detail: CargoDetailInput) => void;
  onRecordAlcoholCheck?: (timing: string, mgL: number, passed: boolean) => void;
}

const FUEL_TYPE_OPTIONS = ["ウィング", "宇佐美", "エネフリ", "その他"];
const PRODUCT_OPTIONS = [
  { code: "1", name: "商品A" },
  { code: "2", name: "商品B" },
  { code: "3", name: "商品C" },
  { code: "4", name: "商品D" },
];
const SHIPPER_OPTIONS = [
  { code: "1001", name: "荷主A" },
  { code: "1002", name: "荷主B" },
  { code: "1003", name: "荷主C" },
  { code: "1004", name: "荷主D" },
];

export const ActiveWorkView: React.FC<ActiveWorkViewProps> = ({
  workState,
  telemetry,
  displayLabel,
  vehicleMode = "truck",
  alarmMinutesRemaining,
  onSetAlarmMinutes,
  onToggleLoaded,
  onFinishWork,
  onOpenDrivingStatus,
  onNavigate,
  onSpeakPhrase,
  onPlayBeep,
  onSaveFuelEntry,
  onSaveCargoDetail,
  onRecordAlcoholCheck,
}) => {
  const [subScreen, setSubScreen] = useState<WorkSubScreen>("main");
  const [showKeypad, setShowKeypad] = useState(false);

  // Fuel states (#43-#49)
  const [fuelType, setFuelType] = useState("ウィング");
  const [showFuelTypeModal, setShowFuelTypeModal] = useState(false);
  const [fuelLiters, setFuelLiters] = useState("");
  const [savedFuelNote, setSavedFuelNote] = useState<string | null>(null);

  // Alarm states (#56-#59)
  const [alarmInput, setAlarmInput] = useState("");

  // Cargo / Product states (#76-#83 & Video 18-20 [詳細])
  const [productCode, setProductCode] = useState("");
  const [cargoCount, setCargoCount] = useState("");
  const [cargoTons, setCargoTons] = useState("");
  const [quantityFocus, setQuantityFocus] = useState<"count" | "tons">("count");
  const [shipperCode, setShipperCode] = useState("");
  const [orderNo, setOrderNo] = useState("");
  const [detailFocus, setDetailFocus] = useState<"none" | "shipper" | "order">("none");
  const [savedCargoNote, setSavedCargoNote] = useState<string | null>(null);

  // Mid-trip Alcohol check modal (Video 17 timing 2)
  const [showAlcoholModal, setShowAlcoholModal] = useState(false);
  const [alcoholInput, setAlcoholInput] = useState("0.00");

  // Green toast notification (`登録しました`)
  const [toastText, setToastText] = useState<string | null>(null);

  const showQuickToast = (text: string, onDone?: () => void) => {
    setToastText(text);
    setTimeout(() => {
      setToastText(null);
      if (onDone) onDone();
    }, 1200);
  };

  const elapsedSec = Math.max(
    0,
    Math.floor(
      (workState.active_work_elapsed_seconds ??
        workState.current_break_seconds) ||
        0
    )
  );
  const elapsedHrs = Math.floor(elapsedSec / 3600);
  const elapsedMins = Math.floor((elapsedSec % 3600) / 60);
  const elapsedRemSecs = elapsedSec % 60;

  const is430ResetDone =
    workState.continuous_driving_seconds === 0 &&
    workState.break_bank_seconds === 0 &&
    workState.total_break_seconds > 0;
  const isPreDriveIdleRest =
    !is430ResetDone &&
    workState.continuous_driving_seconds === 0 &&
    workState.break_bank_seconds === 0 &&
    workState.current_break_seconds === 0 &&
    workState.total_break_seconds === 0 &&
    elapsedSec > 0;

  const effectiveLabel = displayLabel || workState.work_status_label || "作業中";
  const isWashMode = workState.work_type === "wash" || effectiveLabel === "洗車中";
  const isRefuel = workState.work_type === "refuel";
  const isBusMode = vehicleMode === "bus";
  const isCargoWork =
    workState.work_type === "loading" ||
    workState.work_type === "unloading" ||
    workState.work_type === "bus_boarding";
  const isWaitOrRest =
    !isWashMode &&
    (workState.work_type === "wait" ||
      workState.work_type === "rest" ||
      workState.work_type === "break" ||
      workState.work_type === "bus_passenger_wait" ||
      workState.work_type === "bus_sightseeing_wait" ||
      workState.work_type === "bus_guide_meeting");

  const splitQualified = workState.current_break_seconds >= 600;
  const totalEffectiveBreakMin = Math.floor(
    (workState.break_bank_seconds +
      (splitQualified ? workState.current_break_seconds : 0)) /
      60
  );

  const renderBannerIcon = () => {
    if (isWashMode) return <Droplets className="w-6 h-6" />;
    switch (workState.work_type) {
      case "refuel":
        return <Fuel className="w-6 h-6" />;
      case "loading":
        return <Package className="w-6 h-6" />;
      case "unloading":
        return <PackageOpen className="w-6 h-6" />;
      case "bus_boarding":
        return <Users className="w-6 h-6" />;
      case "bus_passenger_wait":
      case "bus_sightseeing_wait":
      case "bus_guide_meeting":
      case "bus_deadhead":
        return <Bus className="w-6 h-6" />;
      case "wait":
        return <Hourglass className="w-6 h-6" />;
      case "rest":
        return <Coffee className="w-6 h-6" />;
      case "break":
        return <Bed className="w-6 h-6" />;
      case "ferry":
        return <Anchor className="w-6 h-6" />;
      case "train":
        return <TrainFront className="w-6 h-6" />;
      default:
        return <Hourglass className="w-6 h-6" />;
    }
  };

  const slateBtn =
    "bg-[#3d3f44] hover:bg-[#4c4e54] active:bg-[#2f3034] text-white h-10 px-4 text-sm font-bold rounded-[2px]";
  const cyanFinishBtn =
    "bg-[#0e7a82] hover:bg-[#128f98] active:bg-[#0a5a61] text-white h-10 px-9 text-base font-bold rounded-[2px]";

  // 1. Sub-screen: 燃料量入力 (#43-#49)
  if (subScreen === "fuel") {
    return (
      <div className="flex-1 bg-black flex flex-col justify-between min-h-0">
        <div className="h-11 bg-[#0c6b73] px-4 flex items-center text-white font-bold text-lg shrink-0">
          燃料量
        </div>

        <div className="flex-1 flex flex-col justify-center px-10 space-y-5">
          <div className="flex items-center gap-4">
            <span className="w-28 text-base font-bold text-white">
              タイプ選択
            </span>
            <button
              type="button"
              onClick={() => {
                onPlayBeep?.();
                setShowKeypad(false);
                setShowFuelTypeModal(true);
                onSpeakPhrase?.("prompt_select");
              }}
              className="flex-1 bg-white text-black h-10 px-3 flex items-center justify-between text-base font-medium"
            >
              <span>{fuelType}</span>
              <span className="text-sm">▼</span>
            </button>
          </div>

          <div className="flex items-center gap-4">
            <span className="w-28 text-base font-bold text-white">
              数量(L)
            </span>
            <button
              type="button"
              onClick={() => setShowKeypad(true)}
              className="flex-1 bg-white text-black h-10 px-3 flex items-center text-left text-lg font-bold tabular-nums"
            >
              {fuelLiters}
            </button>
          </div>
        </div>

        {showKeypad ? (
          <NumericKeypad
            variant="input"
            allowDecimal
            confirmLabel="確定"
            onDigit={(d) => {
              if (d === "." && fuelLiters.includes(".")) return;
              if (fuelLiters.length < 7) setFuelLiters((v) => v + d);
            }}
            onBackspace={() => setFuelLiters((v) => v.slice(0, -1))}
            onConfirm={() => setShowKeypad(false)}
          />
        ) : (
          <div className="bg-[#1a1b1f] px-4 py-2.5 border-t border-[#2c2e33] flex items-center justify-between shrink-0">
            <button
              type="button"
              onClick={() => {
                setShowKeypad(false);
                setSubScreen("main");
              }}
              className={slateBtn}
            >
              戻る
            </button>
            <button
              type="button"
              onClick={() => {
                onPlayBeep?.();
                const parsedLiters = Number.parseFloat(fuelLiters);
                if (Number.isFinite(parsedLiters) && parsedLiters > 0) {
                  setSavedFuelNote(`${fuelType} ${parsedLiters} L`);
                  onSaveFuelEntry?.(fuelType, parsedLiters, false);
                } else {
                  onSaveFuelEntry?.(fuelType, 0, false);
                }
                onSpeakPhrase?.("setting_saved");
                showQuickToast("登録しました", () => setSubScreen("main"));
              }}
              className={cyanFinishBtn}
            >
              確定
            </button>
          </div>
        )}

        <GreenModal
          open={showFuelTypeModal}
          title="選択してください"
          message=""
          options={FUEL_TYPE_OPTIONS}
          onSelectOption={(opt) => {
            setFuelType(opt);
            setShowFuelTypeModal(false);
          }}
          onConfirm={() => setShowFuelTypeModal(false)}
          onCancel={() => setShowFuelTypeModal(false)}
        />

        <GreenModal
          open={Boolean(toastText)}
          title="通知"
          message={toastText || ""}
          hideButtons
          onConfirm={() => setToastText(null)}
          onCancel={() => setToastText(null)}
        />
      </div>
    );
  }

  // 2. Sub-screen: アラーム時間設定 (#56-#58)
  if (subScreen === "alarm") {
    return (
      <div className="flex-1 bg-black flex flex-col justify-between min-h-0">
        <div className="flex-1 flex flex-col items-center justify-center px-8 space-y-4">
          <div className="text-base font-bold text-white">
            1～120分の範囲で設定してください
          </div>
          <div className="flex items-center gap-3">
            <button
              type="button"
              onClick={() => setShowKeypad(true)}
              className="w-40 bg-white text-black h-10 px-3 flex items-center text-left text-lg font-bold tabular-nums"
            >
              {alarmInput}
            </button>
            <span className="text-base font-bold text-white">分後</span>
          </div>
        </div>

        {showKeypad ? (
          <NumericKeypad
            variant="input"
            allowDecimal
            confirmLabel="確定"
            onDigit={(d) => {
              if (d === ".") return;
              if (alarmInput.length < 3) setAlarmInput((v) => v + d);
            }}
            onBackspace={() => setAlarmInput((v) => v.slice(0, -1))}
            onConfirm={() => setShowKeypad(false)}
          />
        ) : (
          <div className="bg-[#1a1b1f] px-4 py-2.5 border-t border-[#2c2e33] flex items-center justify-between shrink-0">
            <button
              type="button"
              onClick={() => {
                setShowKeypad(false);
                setSubScreen("main");
              }}
              className={slateBtn}
            >
              戻る
            </button>
            <button
              type="button"
              onClick={() => {
                onPlayBeep?.();
                const parsed = Number.parseInt(alarmInput, 10);
                if (Number.isFinite(parsed) && parsed >= 1 && parsed <= 120) {
                  onSetAlarmMinutes(parsed);
                  onSpeakPhrase?.("setting_saved");
                }
                setSubScreen("main");
              }}
              className={cyanFinishBtn}
            >
              確定
            </button>
          </div>
        )}
      </div>
    );
  }

  // 3. Sub-screen: 商品選択 (#76-#79)
  if (subScreen === "product") {
    return (
      <div className="flex-1 bg-black flex flex-col justify-between min-h-0">
        <div className="h-11 bg-[#0c6b73] px-4 flex items-center text-white font-bold text-lg shrink-0">
          商品選択
        </div>

        <div className="flex-1 overflow-y-auto px-4 py-2 divide-y divide-zinc-700">
          <div className="flex items-center gap-4 pb-2.5">
            <span className="w-28 text-base font-bold text-white shrink-0">
              商品コード
            </span>
            <button
              type="button"
              onClick={() => setShowKeypad(true)}
              className="flex-1 bg-white text-black h-9 px-3 flex items-center text-left text-base font-bold tabular-nums"
            >
              {productCode}
            </button>
          </div>
          {PRODUCT_OPTIONS.map((item) => (
            <button
              key={item.code}
              type="button"
              onClick={() => {
                setProductCode(item.code);
                setShowKeypad(false);
              }}
              className={`w-full text-left py-2.5 px-2 text-base font-bold ${
                productCode === item.code
                  ? "bg-[#22344d] text-[#64c4ed]"
                  : "text-white hover:bg-[#171b2d]"
              }`}
            >
              {item.name}
            </button>
          ))}
        </div>

        {showKeypad ? (
          <NumericKeypad
            variant="input"
            allowDecimal={false}
            confirmLabel="確定"
            onDigit={(d) => {
              if (productCode.length < 8) setProductCode((v) => v + d);
            }}
            onBackspace={() => setProductCode((v) => v.slice(0, -1))}
            onConfirm={() => setShowKeypad(false)}
          />
        ) : (
          <div className="bg-[#1a1b1f] px-4 py-2.5 border-t border-[#2c2e33] flex items-center justify-between shrink-0">
            <button
              type="button"
              onClick={() => {
                setShowKeypad(false);
                setSubScreen("main");
              }}
              className={slateBtn}
            >
              戻る
            </button>
            <button
              type="button"
              onClick={() => {
                onPlayBeep?.();
                setShowKeypad(false);
                onSpeakPhrase?.("setting_saved_input");
                setSubScreen("quantity");
              }}
              className={cyanFinishBtn}
            >
              確定
            </button>
          </div>
        )}
      </div>
    );
  }

  // 4. Sub-screen: 個数トン数 (#80-#83)
  if (subScreen === "quantity") {
    const paddedCode = (productCode || "1").padStart(8, "0");
    return (
      <div className="flex-1 bg-black flex flex-col justify-between min-h-0">
        <div className="h-11 bg-[#0c6b73] px-4 flex items-center text-white font-bold text-lg shrink-0">
          個数トン数
        </div>

        <div className="flex-1 flex flex-col justify-center px-10 space-y-3">
          <div className="flex items-center gap-3">
            <button
              type="button"
              onClick={() => {
                setQuantityFocus("count");
                setShowKeypad(true);
              }}
              className="w-56 bg-white text-black h-9 px-3 flex items-center text-left text-base font-bold tabular-nums"
            >
              {cargoCount}
            </button>
            <span className="text-base font-bold text-white">個数</span>
          </div>

          <div className="flex items-center gap-3">
            <button
              type="button"
              onClick={() => {
                setQuantityFocus("tons");
                setShowKeypad(true);
              }}
              className="w-56 bg-white text-black h-9 px-3 flex items-center text-left text-base font-bold tabular-nums"
            >
              {cargoTons}
            </button>
            <span className="text-base font-bold text-white">トン</span>
          </div>

          <div className="flex items-center justify-between pt-1 text-sm font-bold text-zinc-300">
            <span>オーダー番号</span>
            <span className="tabular-nums text-white">{paddedCode}</span>
          </div>
        </div>

        {showKeypad ? (
          <NumericKeypad
            variant="input"
            allowDecimal={quantityFocus === "tons"}
            confirmLabel="確定"
            onDigit={(d) => {
              if (quantityFocus === "count") {
                if (d === ".") return;
                if (cargoCount.length < 6) setCargoCount((v) => v + d);
              } else {
                if (d === "." && cargoTons.includes(".")) return;
                if (cargoTons.length < 6) setCargoTons((v) => v + d);
              }
            }}
            onBackspace={() => {
              if (quantityFocus === "count") {
                setCargoCount((v) => v.slice(0, -1));
              } else {
                setCargoTons((v) => v.slice(0, -1));
              }
            }}
            onConfirm={() => setShowKeypad(false)}
          />
        ) : (
          <div className="bg-[#1a1b1f] px-4 py-2.5 border-t border-[#2c2e33] flex items-center justify-between shrink-0">
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => {
                  setShowKeypad(false);
                  setSubScreen("product");
                }}
                className={slateBtn}
              >
                戻る
              </button>
              <button
                type="button"
                onClick={() => {
                  onPlayBeep?.();
                  setShowKeypad(false);
                  setDetailFocus("none");
                  setSubScreen("detail");
                  onSpeakPhrase?.("prompt_select");
                }}
                className={slateBtn}
              >
                詳細
              </button>
            </div>
            <button
              type="button"
              onClick={() => {
                onPlayBeep?.();
                const selectedProduct = PRODUCT_OPTIONS.find(
                  (p) => p.code === productCode
                );
                const selectedShipper = SHIPPER_OPTIONS.find(
                  (s) => s.code === shipperCode
                );
                const qtyVal = Number.parseFloat(cargoCount);
                const tonsVal = Number.parseFloat(cargoTons);
                onSaveCargoDetail?.({
                  cargoCode: paddedCode,
                  cargoName: selectedProduct?.name || telemetry.cargo_name || `商品${paddedCode}`,
                  quantity: Number.isFinite(qtyVal) ? qtyVal : null,
                  weightTons: Number.isFinite(tonsVal) ? tonsVal : null,
                  shipperCode: shipperCode || null,
                  orderNo: orderNo || null,
                });
                setSavedCargoNote(
                  formatCargoDetailSummary({
                    shipperName: selectedShipper?.name,
                    orderNo: orderNo || paddedCode,
                    quantity: cargoCount,
                    tons: cargoTons,
                  })
                );
                onSpeakPhrase?.("setting_saved");
                showQuickToast("登録しました", () => setSubScreen("main"));
              }}
              className={cyanFinishBtn}
            >
              確定
            </button>
          </div>
        )}

        <GreenModal
          open={Boolean(toastText)}
          title="通知"
          message={toastText || ""}
          hideButtons
          onConfirm={() => setToastText(null)}
          onCancel={() => setToastText(null)}
        />
      </div>
    );
  }

  // 5. Sub-screen: 詳細登録（荷主選択・オーダー番号・英数パッド）[動画18〜20]
  if (subScreen === "detail") {
    const paddedCode = (productCode || "1").padStart(8, "0");
    return (
      <div className="flex-1 bg-black flex flex-col justify-between min-h-0">
        <div className="h-11 bg-[#0c6b73] px-4 flex items-center text-white font-bold text-lg shrink-0">
          詳細登録（荷主・オーダー）
        </div>

        <div className="flex-1 overflow-y-auto px-4 py-2 space-y-2.5">
          <div className="flex items-center gap-3">
            <span className="w-24 text-sm font-bold text-white shrink-0">
              荷主コード
            </span>
            <button
              type="button"
              onClick={() => setDetailFocus("shipper")}
              className="flex-1 bg-white text-black h-9 px-3 flex items-center text-left text-base font-bold tabular-nums"
            >
              {shipperCode || <span className="text-zinc-400 text-xs">コード入力または選択</span>}
            </button>
          </div>

          <div className="grid grid-cols-4 gap-1.5">
            {SHIPPER_OPTIONS.map((s) => (
              <button
                key={s.code}
                type="button"
                onClick={() => {
                  setShipperCode(s.code);
                  setDetailFocus("none");
                }}
                className={`py-1.5 px-2 text-xs font-bold rounded-[2px] border ${
                  shipperCode === s.code
                    ? "bg-[#22344d] border-[#64c4ed] text-[#64c4ed]"
                    : "bg-[#171b2d] border-[#2e334d] text-white hover:bg-[#20263f]"
                }`}
              >
                {s.name}
              </button>
            ))}
          </div>

          <div className="flex items-center gap-3 pt-1">
            <span className="w-24 text-sm font-bold text-white shrink-0">
              オーダー番号
            </span>
            <button
              type="button"
              onClick={() => setDetailFocus("order")}
              className="flex-1 bg-white text-black h-9 px-3 flex items-center text-left text-base font-mono font-bold"
            >
              {orderNo || <span className="text-zinc-400 text-xs font-sans font-normal">英数字入力</span>}
            </button>
          </div>
        </div>

        {detailFocus === "shipper" ? (
          <NumericKeypad
            variant="input"
            allowDecimal={false}
            confirmLabel="確定"
            onDigit={(d) => {
              if (shipperCode.length < 8) setShipperCode((v) => v + d);
            }}
            onBackspace={() => setShipperCode((v) => v.slice(0, -1))}
            onConfirm={() => setDetailFocus("none")}
          />
        ) : detailFocus === "order" ? (
          <AlphanumericPad
            value={orderNo}
            placeholder="オーダー番号 (例: ORD-102/A)"
            maxLength={20}
            onChange={setOrderNo}
            onConfirm={() => setDetailFocus("none")}
          />
        ) : (
          <div className="bg-[#1a1b1f] px-4 py-2.5 border-t border-[#2c2e33] flex items-center justify-between shrink-0">
            <button
              type="button"
              onClick={() => setSubScreen("quantity")}
              className={slateBtn}
            >
              戻る
            </button>
            <button
              type="button"
              onClick={() => {
                onPlayBeep?.();
                const selectedProduct = PRODUCT_OPTIONS.find(
                  (p) => p.code === productCode
                );
                const selectedShipper = SHIPPER_OPTIONS.find(
                  (s) => s.code === shipperCode
                );
                const qtyVal = Number.parseFloat(cargoCount);
                const tonsVal = Number.parseFloat(cargoTons);
                onSaveCargoDetail?.({
                  cargoCode: paddedCode,
                  cargoName: selectedProduct?.name || telemetry.cargo_name || `商品${paddedCode}`,
                  quantity: Number.isFinite(qtyVal) ? qtyVal : null,
                  weightTons: Number.isFinite(tonsVal) ? tonsVal : null,
                  shipperCode: shipperCode || null,
                  orderNo: orderNo || null,
                });
                setSavedCargoNote(
                  formatCargoDetailSummary({
                    shipperName: selectedShipper?.name,
                    orderNo: orderNo || paddedCode,
                    quantity: cargoCount,
                    tons: cargoTons,
                  })
                );
                onSpeakPhrase?.("setting_saved");
                showQuickToast("登録しました", () => setSubScreen("main"));
              }}
              className={cyanFinishBtn}
            >
              確定
            </button>
          </div>
        )}

        <GreenModal
          open={Boolean(toastText)}
          title="通知"
          message={toastText || ""}
          hideButtons
          onConfirm={() => setToastText(null)}
          onCancel={() => setToastText(null)}
        />
      </div>
    );
  }

  // Main Active Work View (給油中 / 荷積中 / 荷卸中 / 待機中 / 休憩中 / 洗車中 / 休息中)
  return (
    <div className="flex-1 bg-black flex flex-col justify-between min-h-0">
      {/* Teal Banner (matching real DTS-G1D3 g1d3_img10.jpg) */}
      <div className="h-11 bg-[#0c6b73] px-4 flex items-center justify-between text-white shrink-0">
        <div className="flex items-center gap-2.5 font-bold text-lg">
          {renderBannerIcon()}
          <span>{effectiveLabel}</span>
        </div>
        {telemetry.source_city && (
          <span className="text-xs font-bold text-white/90">
            {telemetry.source_city}
          </span>
        )}
      </div>

      {/* Giant Centered Elapsed Timer */}
      <div className="flex-1 flex flex-col items-center justify-center px-4">
        <div className="flex items-baseline gap-1.5 text-white">
          <span className="text-[48px] font-bold tabular-nums leading-none">
            {elapsedHrs}
          </span>
          <span className="text-lg font-bold text-zinc-200">時間</span>
          <span className="text-[48px] font-bold tabular-nums leading-none ml-1.5">
            {String(elapsedMins).padStart(2, "0")}
          </span>
          <span className="text-lg font-bold text-zinc-200">分</span>
          <span className="text-[48px] font-bold tabular-nums leading-none ml-1.5 text-[#64c4ed]">
            {String(elapsedRemSecs).padStart(2, "0")}
          </span>
          <span className="text-lg font-bold text-zinc-200">秒経過</span>
        </div>

        {(isWaitOrRest || workState.work_type === "ferry" || workState.work_type === "train") && (
          <div className="mt-3 text-xs text-zinc-300">
            {is430ResetDone
              ? "430連続走行リセット済（次の走行開始まで 0:00）"
              : isPreDriveIdleRest
              ? "連続走行 0:00（走行開始後に430休憩を自動計測）"
              : `430有効休憩: ${Math.min(30, totalEffectiveBreakMin)}分 / 30分（${
                  splitQualified
                    ? "10分以上有効加算中"
                    : `10分以上から有効・あと${Math.max(1, Math.ceil((600 - workState.current_break_seconds) / 60))}分`
                }）`}
          </div>
        )}

        {savedFuelNote && isRefuel && (
          <div className="mt-3 text-xs text-[#64c4ed] font-bold">
            給油登録: {savedFuelNote}
          </div>
        )}
        {savedCargoNote && isCargoWork && (
          <div className="mt-3 text-xs text-[#64c4ed] font-bold">
            積載登録: {savedCargoNote}
          </div>
        )}
      </div>

      {/* Bottom Dark Gray Action Bar matching exact DTS-G1D3 layout per work type */}
      <div className="bg-[#1a1b1f] px-3 py-2 border-t border-[#2c2e33] shrink-0">
        {isRefuel ? (
          <div className="space-y-1.5">
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => {
                  onPlayBeep?.();
                  setSubScreen("fuel");
                  onSpeakPhrase?.("prompt_input");
                }}
                className={`${slateBtn} w-28`}
              >
                燃料
              </button>
              <button
                type="button"
                onClick={() => {
                  onPlayBeep?.();
                  onSaveFuelEntry?.(fuelType, 0, true);
                  showQuickToast("オイル点検を記録しました");
                }}
                className={`${slateBtn} w-28`}
              >
                オイル
              </button>
            </div>
            <div className="flex items-center justify-between gap-1.5">
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={onOpenDrivingStatus}
                  className={`${slateBtn} w-28`}
                >
                  運転状況
                </button>
                <button
                  type="button"
                  onClick={onOpenDrivingStatus}
                  className={`${slateBtn} w-28`}
                >
                  違反
                </button>
              </div>
              <button
                type="button"
                onClick={onFinishWork}
                className={cyanFinishBtn}
              >
                終了
              </button>
            </div>
          </div>
        ) : isCargoWork ? (
          <div className="space-y-1.5">
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={onToggleLoaded}
                className={`${slateBtn} w-28`}
              >
                {isBusMode
                  ? getLoadedStateLabel(workState.is_loaded, "bus")
                  : "積載"}
              </button>
              <button
                type="button"
                onClick={() => {
                  onPlayBeep?.();
                  setSubScreen("product");
                  onSpeakPhrase?.("prompt_select");
                }}
                className={`${slateBtn} w-28`}
              >
                {workState.work_type === "loading" ? "積選択" : "卸選択"}
              </button>
              <button
                type="button"
                onClick={() => onNavigate("nav")}
                className={`${slateBtn} w-28`}
              >
                地点
              </button>
            </div>
            <div className="flex justify-end">
              <button
                type="button"
                onClick={onFinishWork}
                className={cyanFinishBtn}
              >
                終了
              </button>
            </div>
          </div>
        ) : isWaitOrRest ? (
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-1.5">
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={onOpenDrivingStatus}
                  className={`${slateBtn} w-28`}
                >
                  運転状況
                </button>
                <button
                  type="button"
                  onClick={onOpenDrivingStatus}
                  className={`${slateBtn} w-28`}
                >
                  違反
                </button>
                <button
                  type="button"
                  onClick={() => onNavigate("nav")}
                  className={`${slateBtn} w-28`}
                >
                  地点
                </button>
              </div>
              {alarmMinutesRemaining !== null && (
                <span className="text-sm font-bold text-white pr-2">
                  アラーム {alarmMinutesRemaining} 分後
                </span>
              )}
            </div>
            <div className="flex items-center justify-between gap-1.5">
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    onPlayBeep?.();
                    setSubScreen("alarm");
                    onSpeakPhrase?.("prompt_input");
                  }}
                  className={`${slateBtn} w-28`}
                >
                  アラーム
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onPlayBeep?.();
                    setAlcoholInput("0.00");
                    setShowAlcoholModal(true);
                  }}
                  className={`${slateBtn} w-28`}
                >
                  アルコール
                </button>
              </div>
              <button
                type="button"
                onClick={onFinishWork}
                className={cyanFinishBtn}
              >
                終了
              </button>
            </div>
          </div>
        ) : (
          /* 洗車中・フェリー・鉄道移動: 1段構成 (#98, #99) */
          <div className="flex items-center justify-between gap-1.5">
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={onOpenDrivingStatus}
                className={`${slateBtn} w-28`}
              >
                運転状況
              </button>
              <button
                type="button"
                onClick={onOpenDrivingStatus}
                className={`${slateBtn} w-28`}
              >
                違反
              </button>
            </div>
            <button
              type="button"
              onClick={onFinishWork}
              className={cyanFinishBtn}
            >
              終了
            </button>
          </div>
        )}
      </div>

      <GreenModal
        open={Boolean(toastText)}
        title="通知"
        message={toastText || ""}
        hideButtons
        onConfirm={() => setToastText(null)}
        onCancel={() => setToastText(null)}
      />

      {showAlcoholModal && (
        <div className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4">
          <div className="bg-[#141519] border border-[#0e7a82] rounded p-4 w-full max-w-sm space-y-3">
            <div className="flex items-center gap-2 text-[#64c4ed] font-bold text-base">
              <ShieldCheck className="w-5 h-5" />
              <span>乗務中アルコール測定（動画17）</span>
            </div>
            <div className="text-xs text-zinc-300">
              検知器の測定値を入力するか、「0.00（正常）」で記録してください。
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
            <div className="flex items-center justify-between gap-2 pt-1">
              <button
                type="button"
                onClick={() => setShowAlcoholModal(false)}
                className="bg-[#3d3f44] hover:bg-[#4c4e54] text-white h-9 px-4 text-xs font-bold rounded-[2px]"
              >
                取消
              </button>
              <button
                type="button"
                onClick={() => {
                  const res = evaluateAlcoholCheck(Number.parseFloat(alcoholInput));
                  onRecordAlcoholCheck?.("mid_trip", res.mgL, res.passed);
                  setShowAlcoholModal(false);
                  showQuickToast(`測定記録: ${res.label}`);
                }}
                className="bg-[#0e7a82] hover:bg-[#1398a3] text-white h-9 px-6 text-xs font-bold rounded-[2px]"
              >
                記録
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
