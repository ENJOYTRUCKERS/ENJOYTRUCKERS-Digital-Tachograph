import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import {
  DEFAULT_FEATURE_FLAGS,
  type InCabProfile,
  type TelemetryData,
  type WorkState,
} from "../../../types/tachograph";
import { PeripheralManagerPanel } from "../../PeripheralManagerPanel";
import { DrivingView } from "../../../views/DrivingView";
import { DtsShell } from "../DtsShell";
import { InCabPlacementOverlay } from "../InCabPlacementOverlay";

const OS_EMOJI_REGEX = /\p{Extended_Pictographic}/u;

const SAMPLE_WORK_STATE: WorkState = {
  status: "Driving",
  work_type: "driving",
  road_type: "local",
  is_loaded: true,
  is_smart_auto_mode: true,
  work_seconds: 1200,
  rest_seconds: 0,
  continuous_driving_seconds: 720,
  total_driving_seconds: 720,
  current_break_seconds: 0,
  total_break_seconds: 0,
  break_bank_seconds: 0,
  max_continuous_driving_sec: 720,
  start_odometer: 0,
  max_speed: 60,
  is_430_warning: false,
  is_430_violation: false,
  violation_430_count: 0,
  live_g_long: 0,
  live_g_lat: 0,
  live_g_vert: 0,
  max_forward_g: 0,
  max_brake_g: 0,
  max_lateral_g: 0,
  max_vertical_g: 0,
  g_score: 100,
  g_rank: "S",
  harsh_accel_count: 0,
  harsh_brake_count: 0,
  harsh_corner_count: 0,
  high_jerk_count: 0,
  impact_count: 0,
  is_sos: false,
  sos_message: "",
  active_session_id: "sess-fidelity",
  distance_driven_km: 12.4,
  work_status_label: "運転中",
  pending_queue_count: 0,
  vehicle_mode: "truck",
  vehicle_mode_auto: true,
  two_man_mode: false,
  co_driver_id: "",
  co_driver_name: "",
  daily_inspection_done: true,
  alcohol_pre_checked: true,
  alcohol_post_checked: false,
  last_alcohol_mg_l: 0,
};

const SAMPLE_TELEMETRY = {
  paused: false,
  speed: 60,
  speed_limit: 60,
  engine_rpm: 1350,
} as TelemetryData;

const LEGACY_BEZEL_PROFILE: InCabProfile = {
  truck_id: "scania.s_2016",
  x: 24,
  y: 24,
  width: 420,
  height: 252,
  tilt_x_deg: 0,
  tilt_y_deg: 0,
  rotate_z_deg: 0,
  perspective_px: 900,
  corner_offsets: null,
  opacity: 0.94,
  bezel_enabled: true,
  dimmer_enabled: true,
  cabin_shake_strength: 0.35,
  hide_on_pause: false,
};

describe("DTS-G1D3 screen-only fidelity", () => {
  it("renders DtsShell without hardware frame, nameplate, LED lamps, or physical keys", () => {
    const normalHtml = renderToStaticMarkup(
      React.createElement(
        DtsShell,
        {
          overlayState: {
            enabled: false,
            clickThrough: false,
            alwaysOnTop: false,
            opacity: 1,
          },
          isSos: false,
        },
        React.createElement("div", null, "SCREEN_CONTENT")
      )
    );
    expect(normalHtml).toContain("SCREEN_CONTENT");
    expect(normalHtml).not.toContain("border-x-[6px]");
    expect(normalHtml).not.toContain("自 TDⅡ-94");
    expect(normalHtml).not.toContain("メモリ");
    expect(normalHtml).not.toContain("書込中");
    expect(normalHtml).not.toContain("DTS-G1D3");
    expect(normalHtml).not.toContain(">REC<");
    expect(OS_EMOJI_REGEX.test(normalHtml)).toBe(false);
  });

  it("ignores legacy bezel_enabled=true in in-cab mode", () => {
    const inCabHtml = renderToStaticMarkup(
      React.createElement(
        DtsShell,
        {
          overlayState: {
            enabled: true,
            clickThrough: false,
            alwaysOnTop: true,
            opacity: 0.94,
          },
          isSos: false,
          inCabEnabled: true,
          inCabVisible: true,
          inCabProfile: LEGACY_BEZEL_PROFILE,
          telemetry: SAMPLE_TELEMETRY,
        },
        React.createElement("div", null, "INCAB_SCREEN")
      )
    );
    expect(inCabHtml).toContain("INCAB_SCREEN");
    expect(inCabHtml).not.toContain("border-[6px]");
    expect(inCabHtml).not.toContain("rounded-lg");
    expect(inCabHtml).not.toContain("自 TDⅡ-94");
    expect(inCabHtml).not.toContain("書込中");
    expect(OS_EMOJI_REGEX.test(inCabHtml)).toBe(false);
  });

  it("renders DrivingView Pattern D matching real DTS-G1D3 compliance screen without fabricated chrome", () => {
    const html = renderToStaticMarkup(
      React.createElement(DrivingView, {
        pattern: "D",
        loginName: "Test Driver",
        telemetry: SAMPLE_TELEMETRY,
        workState: SAMPLE_WORK_STATE,
        featureFlags: DEFAULT_FEATURE_FLAGS,
        hazardWarningText: null,
        onChangePattern: () => {},
        onSetRoadType: () => {},
        onNavigate: () => {},
        onScsInputCommand: () => {},
      })
    );
    expect(html).toContain("連続走行");
    expect(html).toContain("休憩時間");
    expect(html).toContain("違反");
    expect(html).not.toContain("法令順守モニター");
    expect(html).not.toContain("目標 30分");
    expect(html).not.toContain("一般道");
    expect(html).not.toContain("高速道");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("removes fabricated hardware frame and 6-switch toggles from PeripheralManagerPanel", () => {
    const html = renderToStaticMarkup(
      React.createElement(PeripheralManagerPanel, { dtsTealTheme: true })
    );
    expect(html).toContain("G1D3 ティール配色 ON");
    expect(html).not.toContain("実機筐体・物理3キー");
    expect(html).not.toContain("外付け6ステータスSW");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("removes bezel toggle from InCabPlacementOverlay", () => {
    const html = renderToStaticMarkup(
      React.createElement(InCabPlacementOverlay, {
        truckId: "scania.s_2016",
        profile: LEGACY_BEZEL_PROFILE,
        onChangeProfile: () => {},
        onSaveProfile: () => {},
        onResetProfile: () => {},
        onClose: () => {},
      })
    );
    expect(html).not.toContain("実機ベゼル");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });
});
