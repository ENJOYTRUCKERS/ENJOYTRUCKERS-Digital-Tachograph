import type { VehicleMode, WorkType } from "../types/tachograph";
import type { DtsPhraseId } from "./dtsVoiceCatalog";

export const DAILY_INSPECTION_ITEMS = [
  "ブレーキの効き・エア圧",
  "タイヤ溝・空気圧・損傷",
  "灯火類・方向指示器・ハザード",
  "エンジンオイル・冷却水量",
  "ミラー・ガラス視界・ワイパー",
  "非常信号用具・消火器",
  "免許証・車検証・保険証携帯",
  "乗務前アルコール検知確認",
] as const;

export const ALCOHOL_PASS_THRESHOLD_MG_L = 0.00;

export function getUnloadedLabel(vehicleMode: VehicleMode = "truck"): string {
  return vehicleMode === "bus" ? "回送" : "空車";
}

export function getLoadedStateLabel(
  isLoaded: boolean,
  vehicleMode: VehicleMode = "truck"
): string {
  return isLoaded ? "実車" : getUnloadedLabel(vehicleMode);
}

/**
 * DTS-G1D / G1D3 動画08 実機非対称ルール:
 * - 荷積（loading）終了時は自動で実車（is_loaded=true）へ切り替える
 * - 荷卸（unloading）終了時は autoEmptyAfterUnload=true でない限り自動で空車にしない
 */
export function resolveLoadedStateOnWorkFinish(
  finishedWorkType: WorkType,
  currentIsLoaded: boolean,
  autoEmptyAfterUnload = false
): boolean {
  if (finishedWorkType === "loading" || finishedWorkType === "bus_boarding") {
    return true;
  }
  if (finishedWorkType === "unloading" && autoEmptyAfterUnload) {
    return false;
  }
  return currentIsLoaded;
}

export function evaluateAlcoholCheck(mgL: number): {
  mgL: number;
  passed: boolean;
  label: string;
} {
  const safe = Number.isFinite(mgL) && mgL >= 0 ? Math.round(mgL * 1000) / 1000 : 0;
  const passed = safe <= ALCOHOL_PASS_THRESHOLD_MG_L;
  return {
    mgL: safe,
    passed,
    label: passed ? "異常なし (0.00 mg/L)" : `検知あり (${safe.toFixed(2)} mg/L)`,
  };
}

export function resolveWorkStartPhraseId(
  workType: WorkType,
  displayLabel = ""
): DtsPhraseId | null {
  switch (workType) {
    case "loading":
      return "work_loading";
    case "unloading":
      return "work_unloading";
    case "refuel":
      return "work_refuel";
    case "rest":
    case "break":
      return "work_rest";
    case "wash":
      return "work_wash";
    case "wait":
      return displayLabel.includes("洗車") ? "work_wash" : "work_wait";
    case "bus_passenger_wait":
    case "bus_sightseeing_wait":
      return "work_wait";
    case "bus_boarding":
      return "bus_boarding";
    case "bus_deadhead":
      return "bus_deadhead";
    default:
      return null;
  }
}

export function formatCargoDetailSummary(input: {
  orderNo?: string;
  shipperName?: string;
  quantity?: string;
  tons?: string;
}): string {
  const parts: string[] = [];
  if (input.shipperName?.trim()) parts.push(input.shipperName.trim());
  if (input.orderNo?.trim()) parts.push(`オーダー:${input.orderNo.trim()}`);
  parts.push(`${input.quantity?.trim() || "0"}個 / ${input.tons?.trim() || "0"}t`);
  return parts.join(" ");
}

export const FERRY_RESUME_COOLDOWN_MS = 5000;
export const FERRY_RESUME_MIN_MOVING_MS = 2000;
export const FERRY_RESUME_MIN_ODOMETER_KM = 0.05;
export const FERRY_RESUME_SPEED_THRESHOLD_KMH = 5;

/**
 * Determines whether a session in `ferry` / `train` mode should automatically
 * resume to `driving` after disembarking.
 * Fixes Discord #1586210884710309928 where rest mode never cleared after ferry travel.
 */
export function shouldResumeDrivingAfterFerryOrTrain(params: {
  workType: WorkType;
  paused: boolean;
  speedKmh: number;
  odometerKm: number;
  enteredAtMs: number;
  enteredOdometerKm: number;
  movingSinceMs: number | null;
  nowMs: number;
}): { shouldResume: boolean; nextMovingSinceMs: number | null } {
  if (params.workType !== "ferry" && params.workType !== "train") {
    return { shouldResume: false, nextMovingSinceMs: null };
  }
  const absSpeed = Math.abs(params.speedKmh || 0);
  if (params.paused || absSpeed <= FERRY_RESUME_SPEED_THRESHOLD_KMH) {
    return { shouldResume: false, nextMovingSinceMs: null };
  }
  const elapsedSinceEnter = params.nowMs - params.enteredAtMs;
  if (elapsedSinceEnter < FERRY_RESUME_COOLDOWN_MS) {
    return { shouldResume: false, nextMovingSinceMs: null };
  }
  const nextMovingSinceMs = params.movingSinceMs ?? params.nowMs;
  const movingElapsed = params.nowMs - nextMovingSinceMs;
  const odometerDelta =
    params.enteredOdometerKm > 0 && params.odometerKm > 0
      ? params.odometerKm - params.enteredOdometerKm
      : 0;
  const shouldResume =
    movingElapsed >= FERRY_RESUME_MIN_MOVING_MS ||
    odometerDelta >= FERRY_RESUME_MIN_ODOMETER_KM;
  return { shouldResume, nextMovingSinceMs };
}
