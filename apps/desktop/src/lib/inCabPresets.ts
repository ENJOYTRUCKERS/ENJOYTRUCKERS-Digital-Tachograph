import type { InCabProfile } from "../types/tachograph";

export interface NormalizedNavPreset {
  rel_x: number;
  rel_y: number;
  rel_w: number;
  tilt_x_deg: number;
  tilt_y_deg: number;
  rotate_z_deg: number;
}

const ASPECT_RATIO = 480 / 800; // 0.6

export const DEFAULT_DASHBOARD_NAV_PRESET: NormalizedNavPreset = {
  rel_x: 0.56,
  rel_y: 0.56,
  rel_w: 0.22,
  tilt_x_deg: 4,
  tilt_y_deg: -10,
  rotate_z_deg: 0,
};

/**
 * Default normalized coordinates placing the tachograph near each truck's
 * dashboard built-in navigation slot in the standard interior camera view.
 */
export const TRUCK_NAV_PRESETS: Record<string, NormalizedNavPreset> = {
  // ETS2
  "scania.s_2016": { rel_x: 0.56, rel_y: 0.57, rel_w: 0.21, tilt_x_deg: 4, tilt_y_deg: -12, rotate_z_deg: 0 },
  "scania.r_2016": { rel_x: 0.56, rel_y: 0.57, rel_w: 0.21, tilt_x_deg: 4, tilt_y_deg: -12, rotate_z_deg: 0 },
  "scania.streamline": { rel_x: 0.55, rel_y: 0.60, rel_w: 0.20, tilt_x_deg: 5, tilt_y_deg: -14, rotate_z_deg: 0 },
  "volvo.fh16_2012": { rel_x: 0.58, rel_y: 0.55, rel_w: 0.21, tilt_x_deg: 3, tilt_y_deg: -10, rotate_z_deg: 0 },
  "volvo.fh_2021": { rel_x: 0.57, rel_y: 0.54, rel_w: 0.22, tilt_x_deg: 3, tilt_y_deg: -8, rotate_z_deg: 0 },
  "mercedes.actros2014": { rel_x: 0.56, rel_y: 0.58, rel_w: 0.21, tilt_x_deg: 4, tilt_y_deg: -10, rotate_z_deg: 0 },
  "daf.2021": { rel_x: 0.58, rel_y: 0.54, rel_w: 0.21, tilt_x_deg: 4, tilt_y_deg: -9, rotate_z_deg: 0 },
  "daf.xf_euro6": { rel_x: 0.57, rel_y: 0.59, rel_w: 0.20, tilt_x_deg: 5, tilt_y_deg: -12, rotate_z_deg: 0 },
  "man.tgx_2020": { rel_x: 0.57, rel_y: 0.53, rel_w: 0.22, tilt_x_deg: 3, tilt_y_deg: -11, rotate_z_deg: 0 },
  "renault.t": { rel_x: 0.58, rel_y: 0.58, rel_w: 0.21, tilt_x_deg: 4, tilt_y_deg: -10, rotate_z_deg: 0 },
  "iveco.hiway": { rel_x: 0.57, rel_y: 0.60, rel_w: 0.20, tilt_x_deg: 5, tilt_y_deg: -11, rotate_z_deg: 0 },
  // ATS (brand-level defaults)
  kenworth: { rel_x: 0.58, rel_y: 0.58, rel_w: 0.21, tilt_x_deg: 4, tilt_y_deg: -10, rotate_z_deg: 0 },
  peterbilt: { rel_x: 0.59, rel_y: 0.59, rel_w: 0.21, tilt_x_deg: 4, tilt_y_deg: -11, rotate_z_deg: 0 },
  freightliner: { rel_x: 0.57, rel_y: 0.56, rel_w: 0.22, tilt_x_deg: 3, tilt_y_deg: -9, rotate_z_deg: 0 },
  westernstar: { rel_x: 0.58, rel_y: 0.57, rel_w: 0.21, tilt_x_deg: 4, tilt_y_deg: -10, rotate_z_deg: 0 },
  "volvo.vnl": { rel_x: 0.57, rel_y: 0.56, rel_w: 0.22, tilt_x_deg: 4, tilt_y_deg: -9, rotate_z_deg: 0 },
  default: DEFAULT_DASHBOARD_NAV_PRESET,
};

export interface QuickPlacementOption {
  id: "dashboard_center" | "route_advisor" | "dashboard_left";
  label: string;
  preset: NormalizedNavPreset;
}

export const PLACEMENT_QUICK_PRESETS: QuickPlacementOption[] = [
  {
    id: "dashboard_center",
    label: "ダッシュボードナビ (標準)",
    preset: DEFAULT_DASHBOARD_NAV_PRESET,
  },
  {
    id: "route_advisor",
    label: "右下ナビ枠",
    preset: { rel_x: 0.72, rel_y: 0.68, rel_w: 0.26, tilt_x_deg: 0, tilt_y_deg: 0, rotate_z_deg: 0 },
  },
  {
    id: "dashboard_left",
    label: "左下",
    preset: { rel_x: 0.03, rel_y: 0.68, rel_w: 0.26, tilt_x_deg: 0, tilt_y_deg: 0, rotate_z_deg: 0 },
  },
];

function clamp(v: number, min: number, max: number): number {
  if (!Number.isFinite(v)) return min;
  return Math.max(min, Math.min(max, v));
}

export function scalePresetToViewport(
  preset: NormalizedNavPreset,
  truckId: string,
  viewportW: number,
  viewportH: number
): InCabProfile {
  const safeW = Math.max(640, Number.isFinite(viewportW) ? viewportW : 1920);
  const safeH = Math.max(360, Number.isFinite(viewportH) ? viewportH : 1080);
  const width = Math.round(clamp(preset.rel_w * safeW, 240, Math.min(1200, safeW * 0.9)));
  const height = Math.round(width * ASPECT_RATIO);
  const x = Math.round(clamp(preset.rel_x * safeW, 0, Math.max(0, safeW - width)));
  const y = Math.round(clamp(preset.rel_y * safeH, 0, Math.max(0, safeH - height)));

  return {
    truck_id: truckId || "default",
    x,
    y,
    width,
    height,
    rel_x: Number((x / safeW).toFixed(4)),
    rel_y: Number((y / safeH).toFixed(4)),
    rel_w: Number((width / safeW).toFixed(4)),
    rel_h: Number((height / safeH).toFixed(4)),
    tilt_x_deg: preset.tilt_x_deg,
    tilt_y_deg: preset.tilt_y_deg,
    rotate_z_deg: preset.rotate_z_deg,
    perspective_px: 900,
    corner_offsets: null,
    opacity: 0.94,
    bezel_enabled: false,
    dimmer_enabled: true,
    cabin_shake_strength: 0.35,
    hide_on_pause: true,
  };
}

export function findTruckNavPreset(truckId: string): NormalizedNavPreset | null {
  const norm = (truckId || "").trim().toLowerCase();
  if (!norm || norm === "default") {
    return null;
  }
  if (TRUCK_NAV_PRESETS[norm]) {
    return TRUCK_NAV_PRESETS[norm];
  }
  const brand = norm.split(".")[0];
  if (brand && TRUCK_NAV_PRESETS[brand]) {
    return TRUCK_NAV_PRESETS[brand];
  }
  for (const [key, preset] of Object.entries(TRUCK_NAV_PRESETS)) {
    if (key !== "default" && norm.startsWith(key)) {
      return preset;
    }
  }
  return null;
}

function hydrateNormalizedProfile(
  profile: InCabProfile,
  viewportW: number,
  viewportH: number
): InCabProfile {
  const safeW = Math.max(640, Number.isFinite(viewportW) ? viewportW : 1920);
  const safeH = Math.max(360, Number.isFinite(viewportH) ? viewportH : 1080);

  if (
    typeof profile.rel_x === "number" &&
    typeof profile.rel_y === "number" &&
    typeof profile.rel_w === "number" &&
    Number.isFinite(profile.rel_x) &&
    Number.isFinite(profile.rel_y) &&
    Number.isFinite(profile.rel_w) &&
    profile.rel_w > 0
  ) {
    const width = Math.round(clamp(profile.rel_w * safeW, 240, Math.min(1200, safeW * 0.9)));
    const height = Math.round(width * ASPECT_RATIO);
    const x = Math.round(clamp(profile.rel_x * safeW, 0, Math.max(0, safeW - width)));
    const y = Math.round(clamp(profile.rel_y * safeH, 0, Math.max(0, safeH - height)));
    return {
      ...profile,
      x,
      y,
      width,
      height,
      rel_h: Number((height / safeH).toFixed(4)),
    };
  }

  // Clamp legacy pixel-only profiles into the active viewport so they can never render off-screen.
  const rawW = Number.isFinite(profile.width) && profile.width > 0 ? profile.width : 420;
  const width = Math.round(clamp(rawW, 240, Math.min(1200, safeW * 0.95)));
  const rawH =
    Number.isFinite(profile.height) && profile.height > 0
      ? profile.height
      : Math.round(width * ASPECT_RATIO);
  const height = Math.round(clamp(rawH, 144, Math.min(720, safeH * 0.95)));
  const x = Math.round(clamp(profile.x, 0, Math.max(0, safeW - width)));
  const y = Math.round(clamp(profile.y, 0, Math.max(0, safeH - height)));
  return {
    ...profile,
    x,
    y,
    width,
    height,
  };
}

export function profileToNormalized(
  profile: InCabProfile,
  viewportW: number,
  viewportH: number
): InCabProfile {
  const safeW = Math.max(640, Number.isFinite(viewportW) ? viewportW : 1920);
  const safeH = Math.max(360, Number.isFinite(viewportH) ? viewportH : 1080);
  return {
    ...profile,
    rel_x: Number(clamp(profile.x / safeW, 0, 1).toFixed(4)),
    rel_y: Number(clamp(profile.y / safeH, 0, 1).toFixed(4)),
    rel_w: Number(clamp(profile.width / safeW, 0.08, 0.95).toFixed(4)),
    rel_h: Number(clamp(profile.height / safeH, 0.08, 0.95).toFixed(4)),
  };
}

export function resolveInCabProfileForViewport(
  truckId: string,
  savedProfiles: Record<string, InCabProfile> | undefined,
  viewportW: number,
  viewportH: number
): InCabProfile {
  const key = (truckId || "").trim() || "default";
  const profiles = savedProfiles ?? {};

  // 1. Exact user-saved profile for this truck
  if (profiles[key] && key !== "default") {
    return hydrateNormalizedProfile(profiles[key], viewportW, viewportH);
  }

  // 2. Built-in truck-specific dashboard nav preset (exact or brand match)
  const truckPreset = findTruckNavPreset(key);
  if (truckPreset) {
    return scalePresetToViewport(truckPreset, key, viewportW, viewportH);
  }

  // 3. User-saved default profile
  if (profiles["default"]) {
    return hydrateNormalizedProfile(profiles["default"], viewportW, viewportH);
  }

  // 4. Built-in default dashboard nav preset
  return scalePresetToViewport(DEFAULT_DASHBOARD_NAV_PRESET, key, viewportW, viewportH);
}
