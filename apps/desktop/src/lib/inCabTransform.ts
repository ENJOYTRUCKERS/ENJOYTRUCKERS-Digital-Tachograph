export type CornerOffsets = [
  [number, number],
  [number, number],
  [number, number],
  [number, number]
];

export interface InCabTransformProfile {
  tilt_x_deg: number;
  tilt_y_deg: number;
  rotate_z_deg: number;
  perspective_px: number;
  corner_offsets?: CornerOffsets | null;
  opacity: number;
  bezel_enabled: boolean;
  dimmer_enabled: boolean;
  cabin_shake_strength: number;
  hide_on_pause: boolean;
}

export interface InCabTelemetrySample {
  cabin_offset_x?: number;
  cabin_offset_y?: number;
  cabin_offset_z?: number;
  low_beam?: boolean;
  parking_light?: boolean;
  paused?: boolean;
}

export const MAX_CABIN_SHAKE_PX = 12;
export const NIGHT_DIMMER_BRIGHTNESS = 0.72;

function clamp(v: number, min: number, max: number): number {
  if (!Number.isFinite(v)) return 0;
  return Math.max(min, Math.min(max, v));
}

/**
 * Solves an 8x8 linear system A * x = b using Gaussian elimination with partial pivoting.
 * Returns null when the system is singular or produces non-finite values.
 */
function solve8x8(matrix: number[][], rhs: number[]): number[] | null {
  const n = 8;
  const a = matrix.map((row, i) => [...row, rhs[i]]);

  for (let col = 0; col < n; col++) {
    let pivotRow = col;
    let maxAbs = Math.abs(a[col][col]);
    for (let r = col + 1; r < n; r++) {
      const val = Math.abs(a[r][col]);
      if (val > maxAbs) {
        maxAbs = val;
        pivotRow = r;
      }
    }
    if (!Number.isFinite(maxAbs) || maxAbs < 1e-8) {
      return null;
    }
    if (pivotRow !== col) {
      const tmp = a[col];
      a[col] = a[pivotRow];
      a[pivotRow] = tmp;
    }
    const pivot = a[col][col];
    for (let c = col; c <= n; c++) {
      a[col][c] /= pivot;
    }
    for (let r = 0; r < n; r++) {
      if (r === col) continue;
      const factor = a[r][col];
      for (let c = col; c <= n; c++) {
        a[r][c] -= factor * a[col][c];
      }
    }
  }

  const sol = a.map((row) => row[n]);
  if (sol.some((v) => !Number.isFinite(v))) {
    return null;
  }
  return sol;
}

/**
 * Computes a CSS matrix3d(...) projective homography mapping the rectangle
 * (0,0)-(w,0)-(w,h)-(0,h) to corners shifted by `offsets` ([TL, TR, BR, BL]).
 * Returns null if the resulting quadrilateral is degenerate or unstable.
 */
export function computeHomographyMatrix3d(
  width: number,
  height: number,
  offsets: CornerOffsets
): string | null {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width < 40 || height < 40) {
    return null;
  }

  for (const [dx, dy] of offsets) {
    if (!Number.isFinite(dx) || !Number.isFinite(dy)) {
      return null;
    }
  }

  const src: [number, number][] = [
    [0, 0],
    [width, 0],
    [width, height],
    [0, height],
  ];
  const dst: [number, number][] = src.map(([sx, sy], i) => [
    sx + offsets[i][0],
    sy + offsets[i][1],
  ]);

  for (const [x, y] of src) {
    if (!Number.isFinite(x) || !Number.isFinite(y)) {
      return null;
    }
  }
  for (const [x, y] of dst) {
    if (!Number.isFinite(x) || !Number.isFinite(y)) {
      return null;
    }
  }

  // Reject self-intersecting / collapsed quads using signed triangle area
  const signedArea = (a: [number, number], b: [number, number], c: [number, number]) =>
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
  const areas = [
    signedArea(dst[0], dst[1], dst[2]),
    signedArea(dst[1], dst[2], dst[3]),
    signedArea(dst[2], dst[3], dst[0]),
    signedArea(dst[3], dst[0], dst[1]),
  ];
  const minAreaThreshold = width * height * 0.05;
  if (areas.some((ar) => !Number.isFinite(ar) || ar < minAreaThreshold)) {
    return null;
  }

  const m: number[][] = [];
  const b: number[] = [];
  for (let i = 0; i < 4; i++) {
    const [x, y] = src[i];
    const [u, v] = dst[i];
    m.push([x, y, 1, 0, 0, 0, -u * x, -u * y]);
    b.push(u);
    m.push([0, 0, 0, x, y, 1, -v * x, -v * y]);
    b.push(v);
  }

  const h = solve8x8(m, b);
  if (!h) {
    return null;
  }

  const [h11, h12, h13, h21, h22, h23, h31, h32] = h;
  // Column-major 4x4 matrix3d for CSS
  const entries = [
    h11, h21, 0, h31,
    h12, h22, 0, h32,
    0, 0, 1, 0,
    h13, h23, 0, 1,
  ];
  if (entries.some((e) => !Number.isFinite(e))) {
    return null;
  }
  return `matrix3d(${entries.map((e) => Number(e.toFixed(6))).join(", ")})`;
}

export function computeCabinShakeOffset(
  telemetry: InCabTelemetrySample,
  strength: number
): { x: number; y: number } {
  const safeStrength = clamp(strength, 0, 2);
  if (safeStrength <= 0) {
    return { x: 0, y: 0 };
  }
  const ox = Number.isFinite(telemetry.cabin_offset_x ?? 0)
    ? (telemetry.cabin_offset_x ?? 0)
    : 0;
  if (!Number.isFinite(ox)) {
    return { x: 0, y: 0 };
  }
  const oy = Number.isFinite(telemetry.cabin_offset_y ?? 0)
    ? (telemetry.cabin_offset_y ?? 0)
    : 0;
  if (!Number.isFinite(oy)) {
    return { x: 0, y: 0 };
  }
  // Convert meters to subtle screen pixels and clamp strictly within +-12px
  return {
    x: clamp(ox * 120 * safeStrength, -MAX_CABIN_SHAKE_PX, MAX_CABIN_SHAKE_PX),
    y: clamp(-oy * 120 * safeStrength, -MAX_CABIN_SHAKE_PX, MAX_CABIN_SHAKE_PX),
  };
}

export function computeNightDimmerBrightness(
  dimmerEnabled: boolean,
  telemetry: InCabTelemetrySample
): number {
  if (!dimmerEnabled) return 1;
  if (!Number.isFinite(telemetry.low_beam) || !Number.isFinite(telemetry.parking_light)) return 1; return telemetry.low_beam || telemetry.parking_light
    ? NIGHT_DIMMER_BRIGHTNESS
    : 1;
}

export function hasNonZeroCornerOffsets(offsets?: CornerOffsets | null): boolean {
  if (!offsets) return false;
  return offsets.some(([dx, dy]) => Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5);
}

export function computeInCabStyle(
  profile: InCabTransformProfile,
  telemetry: InCabTelemetrySample,
  size: { width: number; height: number }
): {
  transform: string;
  transformOrigin: string;
  filter: string;
  opacity: number;
  usedFallbackFromHomography: boolean;
} {
  const shake = computeCabinShakeOffset(telemetry, profile.cabin_shake_strength);
  const perspective = clamp(profile.perspective_px || 900, 250, 4000);
  const tiltX = clamp(profile.tilt_x_deg, -45, 45);
  const tiltY = clamp(profile.tilt_y_deg, -45, 45);
  const rotZ = clamp(profile.rotate_z_deg, -30, 30);

  const tiltTransform = `perspective(${perspective}px) rotateX(${tiltX}deg) rotateY(${tiltY}deg) rotateZ(${rotZ}deg)`;
  const shakePrefix =
    shake.x !== 0 || shake.y !== 0
      ? `translate3d(${shake.x.toFixed(2)}px, ${shake.y.toFixed(2)}px, 0px) `
      : "";

  let coreTransform = tiltTransform;
  let transformOrigin = "center center";
  let usedFallbackFromHomography = false;

  if (hasNonZeroCornerOffsets(profile.corner_offsets)) {
    const homo = computeHomographyMatrix3d(
      size.width,
      size.height,
      profile.corner_offsets as CornerOffsets
    );
    if (homo) {
      coreTransform = homo;
      transformOrigin = "0 0";
    } else {
      usedFallbackFromHomography = true;
    }
  }

  const brightness = computeNightDimmerBrightness(profile.dimmer_enabled, telemetry);
  return {
    transform: `${shakePrefix}${coreTransform}`,
    transformOrigin,
    filter: brightness < 1 ? `brightness(${brightness})` : "none",
    opacity: clamp(profile.opacity, 0.25, 1),
    usedFallbackFromHomography,
  };
}
