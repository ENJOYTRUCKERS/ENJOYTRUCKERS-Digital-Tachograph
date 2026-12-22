import { describe, expect, it } from "vitest";
import {
  DAILY_INSPECTION_ITEMS,
  evaluateAlcoholCheck,
  formatCargoDetailSummary,
  getLoadedStateLabel,
  resolveLoadedStateOnWorkFinish,
} from "../phase1Helpers";

describe("phase1Helpers", () => {
  it("resolves loaded labels for truck and bus (Coach DLC) modes", () => {
    expect(getLoadedStateLabel(false, "truck")).toBe("空車");
    expect(getLoadedStateLabel(true, "truck")).toBe("実車");
    expect(getLoadedStateLabel(false, "bus")).toBe("回送");
    expect(getLoadedStateLabel(true, "bus")).toBe("実車");
  });

  it("follows real DTS-G1D video 08 asymmetric rule on work finish", () => {
    // Loading always sets loaded = true
    expect(resolveLoadedStateOnWorkFinish("loading", false, false)).toBe(true);
    expect(resolveLoadedStateOnWorkFinish("bus_boarding", false, false)).toBe(true);
    // Unloading keeps loaded = true by default (manual switch required)
    expect(resolveLoadedStateOnWorkFinish("unloading", true, false)).toBe(true);
    // Optional smart auto-empty switches to false
    expect(resolveLoadedStateOnWorkFinish("unloading", true, true)).toBe(false);
  });

  it("evaluates alcohol check results accurately", () => {
    expect(evaluateAlcoholCheck(0)).toEqual({
      mgL: 0,
      passed: true,
      label: "異常なし (0.00 mg/L)",
    });
    const failed = evaluateAlcoholCheck(0.15);
    expect(failed.passed).toBe(false);
    expect(failed.mgL).toBe(0.15);
    expect(failed.label).toContain("検知あり");
  });

  it("formats cargo detail summaries and exposes 8 daily inspection items", () => {
    expect(DAILY_INSPECTION_ITEMS).toHaveLength(8);
    expect(
      formatCargoDetailSummary({
        shipperName: "荷主A",
        orderNo: "ORD-12/A",
        quantity: "10",
        tons: "14.5",
      })
    ).toBe("荷主A オーダー:ORD-12/A 10個 / 14.5t");
  });
});
