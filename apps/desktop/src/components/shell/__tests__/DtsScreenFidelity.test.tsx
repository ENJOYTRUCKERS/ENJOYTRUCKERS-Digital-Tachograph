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
import { LoginView } from "../../../views/LoginView";
import { PreDepartureView } from "../../../views/PreDepartureView";
import { SplashView } from "../../../views/SplashView";
import { WorkMenuView } from "../../../views/WorkMenuView";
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

  it("scales in-cab content from an 800x480 logical canvas", () => {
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
        React.createElement("div", null, "SCALED_CONTENT")
      )
    );
    expect(inCabHtml).toContain('data-testid="dts-incab-logical-canvas"');
    expect(inCabHtml).toContain("width:800px;height:480px");
    expect(inCabHtml).toContain("scale(0.5250, 0.5250)");
  });

  it("renders SplashView, LoginView, PreDepartureView, and WorkMenuView faithfully without OS emojis", () => {
    const splashHtml = renderToStaticMarkup(
      React.createElement(SplashView, {
        appVersion: "0.1.48",
        onStart: () => {},
      })
    );
    expect(splashHtml).toContain("実際の交通規制に従って走行してください。");
    expect(splashHtml).toContain("タップして乗務員ログインへ");
    expect(OS_EMOJI_REGEX.test(splashHtml)).toBe(false);

    const loginHtml = renderToStaticMarkup(
      React.createElement(LoginView, {
        loginId: "426",
        loginName: "乗務員不明",
        linkedDriverName: "佐藤次郎",
        expectedEmployeeId: "426",
        appVersion: "0.1.48",
        icLicenseEnabled: true,
        onDigit: () => {},
        onBackspace: () => {},
        onClear: () => {},
        onConfirmLogin: () => {},
        onIcCardFastAuth: () => {},
        onOpenBrowserAuth: () => {},
      })
    );
    expect(loginHtml).toContain("乗務員番号");
    expect(loginHtml).toContain("乗務員名");
    expect(loginHtml).toContain("佐藤次郎");
    expect(loginHtml).toContain("積算修正");
    expect(loginHtml).toContain("確定");
    expect(OS_EMOJI_REGEX.test(loginHtml)).toBe(false);

    const preDepHtml = renderToStaticMarkup(
      React.createElement(PreDepartureView, {
        loginId: "426",
        loginName: "佐藤次郎",
        citySyncResult: null,
        activeDispatchCount: 1,
        onDepart: () => {},
        onBackToLogin: () => {},
        onNavigate: () => {},
      })
    );
    expect(preDepHtml).toContain("乗務員番号");
    expect(preDepHtml).toContain("乗務員名");
    expect(preDepHtml).toContain("アルコール");
    expect(preDepHtml).toContain("出庫");
    expect(OS_EMOJI_REGEX.test(preDepHtml)).toBe(false);

    const workMenuHtml = renderToStaticMarkup(
      React.createElement(WorkMenuView, {
        canSyncCities: false,
        onSelectWorkType: () => {},
        onNavigate: () => {},
        onOpenDrivingPattern: () => {},
        onToggleOverlay: () => {},
        onToggleVoice: () => {},
        onSyncDlc: () => {},
        onSyncCities: () => {},
        onFlushQueue: () => {},
        onScsInputCommand: () => {},
        onTriggerSos: () => {},
      })
    );
    expect(workMenuHtml).toContain("荷積");
    expect(workMenuHtml).toContain("帰庫");
    expect(OS_EMOJI_REGEX.test(workMenuHtml)).toBe(false);
  });
});
