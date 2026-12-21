import { describe, expect, it } from "vitest";
import {
  MAX_CABIN_SHAKE_PX,
  NIGHT_DIMMER_BRIGHTNESS,
  computeCabinShakeOffset,
  computeHomographyMatrix3d,
  computeInCabStyle,
  computeNightDimmerBrightness,
} from "../inCabTransform";

describe("inCabTransform", () => {
  it("computes identity-like matrix3d for zero corner offsets", () => {
    const m = computeHomographyMatrix3d(420, 252, [
      [0, 0],
      [0, 0],
      [0, 0],
      [0, 0],
    ]);
    expect(m).not.toBeNull();
    expect(m).toContain("matrix3d(");
    expect(m).not.toContain("NaN");
    expect(m).not.toContain("Infinity");
  });

  it("computes stable projective matrix3d for angled in-cab GPS placement", () => {
    const m = computeHomographyMatrix3d(420, 252, [
      [12, 8],
      [-10, 4],
      [6, -12],
      [-4, 10],
    ]);
    expect(m).not.toBeNull();
    expect(m!.startsWith("matrix3d(")).toBe(true);
    expect(m).not.toContain("NaN");
  });

  it("returns null and safely falls back to tilt matrix on degenerate/collapsed quad", () => {
    const collapsed = computeHomographyMatrix3d(420, 252, [
      [0, 0],
      [-420, 0],
      [-420, -252],
      [0, -252],
    ]);
    expect(collapsed).toBeNull();

    const style = computeInCabStyle(
      {
        tilt_x_deg: 10,
        tilt_y_deg: -15,
        rotate_z_deg: 2,
        perspective_px: 900,
        corner_offsets: [
          [0, 0],
          [-420, 0],
          [-420, -252],
          [0, -252],
        ],
        opacity: 0.9,
        bezel_enabled: true,
        dimmer_enabled: true,
        cabin_shake_strength: 0.5,
        hide_on_pause: true,
      },
      { cabin_offset_x: 0, cabin_offset_y: 0, low_beam: false },
      { width: 420, height: 252 }
    );
    expect(style.usedFallbackFromHomography).toBe(true);
    expect(style.transform).toContain("perspective(900px)");
    expect(style.transform).not.toContain("NaN");
  });

  it("clamps cabin shake strictly to +-12px even on extreme offsets", () => {
    const shake = computeCabinShakeOffset(
      { cabin_offset_x: 5.0, cabin_offset_y: -5.0 },
      1.0
    );
    expect(shake.x).toBe(MAX_CABIN_SHAKE_PX);
    expect(shake.y).toBe(MAX_CABIN_SHAKE_PX);

    const negShake = computeCabinShakeOffset(
      { cabin_offset_x: -5.0, cabin_offset_y: 5.0 },
      2.0
    );
    expect(negShake.x).toBe(-MAX_CABIN_SHAKE_PX);
    expect(negShake.y).toBe(-MAX_CABIN_SHAKE_PX);
  });

  it("applies night dimmer only when enabled and lights are on", () => {
    expect(computeNightDimmerBrightness(true, { low_beam: true })).toBe(
      NIGHT_DIMMER_BRIGHTNESS
    );
    expect(computeNightDimmerBrightness(true, { parking_light: true })).toBe(
      NIGHT_DIMMER_BRIGHTNESS
    );
    expect(computeNightDimmerBrightness(true, { low_beam: false })).toBe(1);
    expect(computeNightDimmerBrightness(false, { low_beam: true })).toBe(1);
  });
});
