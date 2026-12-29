import { describe, expect, it } from "vitest";
import {
  DEFAULT_DASHBOARD_NAV_PRESET,
  PLACEMENT_QUICK_PRESETS,
  findTruckNavPreset,
  profileToNormalized,
  resolveInCabProfileForViewport,
  scalePresetToViewport,
} from "../inCabPresets";

describe("inCabPresets", () => {
  it("resolves exact ETS2 truck preset and scales cleanly to 1920x1080 and 2560x1440", () => {
    const p1080 = resolveInCabProfileForViewport("scania.s_2016", {}, 1920, 1080);
    const p1440 = resolveInCabProfileForViewport("scania.s_2016", {}, 2560, 1440);

    expect(p1080.truck_id).toBe("scania.s_2016");
    expect(p1080.x).toBeGreaterThan(900);
    expect(p1080.y).toBeGreaterThan(500);
    expect(p1080.hide_on_pause).toBe(true);
    expect(p1440.width).toBeGreaterThan(p1080.width);
    expect(Math.abs(p1440.x / 2560 - p1080.x / 1920)).toBeLessThan(0.02);
  });

  it("falls back to ATS brand prefix match when exact model is unknown", () => {
    const preset = findTruckNavPreset("kenworth.w900");
    expect(preset).not.toBeNull();
    expect(preset?.rel_x).toBeCloseTo(0.58, 2);
  });

  it("prefers saved truck profile over built-in preset and hydrates normalized coords", () => {
    const saved = {
      "scania.s_2016": {
        ...scalePresetToViewport(DEFAULT_DASHBOARD_NAV_PRESET, "scania.s_2016", 1920, 1080),
        rel_x: 0.25,
        rel_y: 0.5,
        rel_w: 0.3,
      },
    };
    const resolved = resolveInCabProfileForViewport("scania.s_2016", saved, 1000, 600);
    expect(resolved.x).toBe(250);
    expect(resolved.y).toBe(300);
    expect(resolved.width).toBe(300);
    expect(resolved.height).toBe(180);
  });

  it("converts pixel coordinates into normalized values via profileToNormalized", () => {
    const base = scalePresetToViewport(DEFAULT_DASHBOARD_NAV_PRESET, "default", 1920, 1080);
    const norm = profileToNormalized({ ...base, x: 960, y: 540, width: 384, height: 230 }, 1920, 1080);
    expect(norm.rel_x).toBeCloseTo(0.5, 3);
    expect(norm.rel_y).toBeCloseTo(0.5, 3);
    expect(norm.rel_w).toBeCloseTo(0.2, 3);
  });

  it("exposes all 3 quick placement presets", () => {
    expect(PLACEMENT_QUICK_PRESETS.map((p) => p.id)).toEqual([
      "dashboard_center",
      "route_advisor",
      "dashboard_left",
    ]);
  });

  it("clamps legacy pixel-only profiles without rel_x into an 800x480 viewport", () => {
    const legacy = {
      truck_id: "scania.s_2016",
      x: 1075,
      y: 604,
      width: 420,
      height: 252,
      tilt_x_deg: 4,
      tilt_y_deg: -10,
      rotate_z_deg: 0,
      perspective_px: 900,
      corner_offsets: null,
      opacity: 0.94,
      bezel_enabled: false,
      dimmer_enabled: true,
      cabin_shake_strength: 0.35,
      hide_on_pause: true,
    };
    const clamped = resolveInCabProfileForViewport("scania.s_2016", { "scania.s_2016": legacy }, 800, 480);
    expect(clamped.x).toBeGreaterThanOrEqual(0);
    expect(clamped.y).toBeGreaterThanOrEqual(0);
    expect(clamped.x + clamped.width).toBeLessThanOrEqual(800);
    expect(clamped.y + clamped.height).toBeLessThanOrEqual(480);
  });
});
