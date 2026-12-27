import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { BottomTelemetryBar } from "../../components/shell/BottomTelemetryBar";
import {
  DEFAULT_FEATURE_FLAGS,
  type TelemetryData,
  type WorkState,
} from "../../types/tachograph";
import { ActiveWorkView } from "../ActiveWorkView";
import { DrivingView } from "../DrivingView";

const OS_EMOJI_REGEX = /\p{Extended_Pictographic}/u;

function createWorkState(overrides: Partial<WorkState> = {}): WorkState {
  return {
    status: "Resting",
    work_type: "rest",
    road_type: "local",
    is_loaded: false,
    is_smart_auto_mode: true,
    work_seconds: 0,
    rest_seconds: 0,
    continuous_driving_seconds: 0,
    total_driving_seconds: 0,
    current_break_seconds: 0,
    total_break_seconds: 0,
    break_bank_seconds: 0,
    max_continuous_driving_sec: 0,
    start_odometer: 0,
    max_speed: 0,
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
    active_session_id: "sess-1",
    distance_driven_km: 0,
    work_status_label: "休憩中",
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
    ...overrides,
  };
}

function createTelemetry(overrides: Partial<TelemetryData> = {}): TelemetryData {
  return {
    sdk_version: 16,
    token: "",
    game: "ets2",
    paused: true,
    simulation_time: 0,
    paused_simulation_time: 0,
    local_scale: 1,
    game_time: 0,
    multiplayer_time_offset: 0,
    rest_stop: 0,
    mandatory_break: 0,
    x: 0,
    y: 0,
    z: 0,
    heading: 0,
    pitch: 0,
    roll: 0,
    accel_x: 0,
    accel_y: 0,
    accel_z: 0,
    g_lateral: 0,
    g_vertical: 0,
    g_longitudinal: 0,
    g_jerk: 0,
    speed: 0,
    engine_rpm: 0,
    rpm_limit: 2500,
    engine_gear: 0,
    gear: 0,
    cruise_control: 0,
    input_steering: 0,
    input_throttle: 0,
    input_brake: 0,
    input_clutch: 0,
    effective_steering: 0,
    effective_throttle: 0,
    brake: 0,
    effective_clutch: 0,
    parking_brake: true,
    motor_brake: false,
    retarder: 0,
    retarder_steps: 0,
    brake_air_pressure: 0,
    brake_air_warning: false,
    brake_air_emergency: false,
    brake_temperature: 0,
    odometer: 0,
    fuel: 100,
    fuel_capacity: 400,
    fuel_warning: false,
    fuel_avg_consumption: 0,
    fuel_range: 0,
    adblue: 0,
    adblue_warning: false,
    oil_pressure_warning: false,
    water_temp_warning: false,
    battery_voltage_warning: false,
    electric_enabled: true,
    engine_enabled: false,
    lblinker: false,
    rblinker: false,
    hazard: false,
    parking_light: false,
    low_beam: false,
    high_beam: false,
    aux_front: false,
    aux_roof: false,
    beacon: false,
    brake_light: false,
    reverse_light: false,
    wipers: false,
    differential_lock: false,
    lift_axle: false,
    trailer_lift_axle: false,
    wheel_offroad: false,
    wear_engine: 0,
    wear_transmission: 0,
    wear_cabin: 0,
    wear_chassis: 0,
    wear_wheels: 0,
    nav_distance: 0,
    nav_time: 0,
    speed_limit: 0,
    cargo_damage: 0,
    trailer_connected: false,
    trailer_x: 0,
    trailer_y: 0,
    trailer_z: 0,
    trailer_heading: 0,
    trailer_pitch: 0,
    trailer_roll: 0,
    trailer_body_type: "",
    trailer_chain_type: "",
    trailers: [],
    truck_brand_id: "",
    truck_brand: "",
    truck_id: "",
    truck_name: "",
    license_plate: "",
    license_plate_country: "",
    cargo_id: "",
    cargo_name: "",
    cargo_mass: 0,
    source_city_id: "",
    source_city: "",
    destination_city_id: "",
    destination_city: "",
    source_company_id: "",
    source_company: "",
    destination_company_id: "",
    destination_company: "",
    planned_distance_km: 0,
    job_income: 0,
    delivery_time: 0,
    cargo_loaded: false,
    job_market: "",
    is_special_job: false,
    events: [],
    timestamp: 0,
    ...overrides,
  };
}

describe("Break timer display and 430 feedback", () => {
  it("renders seconds elapsed and 10-minute validity hint in ActiveWorkView", () => {
    const html = renderToStaticMarkup(
      React.createElement(ActiveWorkView, {
        workState: createWorkState({
          work_type: "rest",
          current_break_seconds: 45,
        }),
        telemetry: createTelemetry(),
        displayLabel: "休憩中",
        alarmMinutesRemaining: null,
        onSetAlarmMinutes: () => {},
        onToggleLoaded: () => {},
        onFinishWork: () => {},
        onOpenDrivingStatus: () => {},
        onNavigate: () => {},
      })
    );
    expect(html).toContain("45");
    expect(html).toContain("秒経過");
    expect(html).toContain("10分以上から有効");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("renders HH:MM:SS break counter in BottomTelemetryBar while Resting", () => {
    const html = renderToStaticMarkup(
      React.createElement(BottomTelemetryBar, {
        workState: createWorkState({
          status: "Resting",
          current_break_seconds: 45,
        }),
      })
    );
    expect(html).toContain("00:00:45");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("renders active sub-10-minute break measurement hint in DrivingView Pattern D", () => {
    const html = renderToStaticMarkup(
      React.createElement(DrivingView, {
        pattern: "D",
        loginName: "Test Driver",
        telemetry: createTelemetry(),
        workState: createWorkState({
          status: "Resting",
          current_break_seconds: 125,
        }),
        featureFlags: DEFAULT_FEATURE_FLAGS,
        hazardWarningText: null,
        onChangePattern: () => {},
        onSetRoadType: () => {},
        onNavigate: () => {},
        onScsInputCommand: () => {},
      })
    );
    expect(html).toContain("計測中 2:05 (10分〜有効)");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("renders active sub-10-minute break measurement hint in DrivingView Pattern C", () => {
    const html = renderToStaticMarkup(
      React.createElement(DrivingView, {
        pattern: "C",
        loginName: "Test Driver",
        telemetry: createTelemetry(),
        workState: createWorkState({
          status: "Resting",
          current_break_seconds: 95,
        }),
        featureFlags: DEFAULT_FEATURE_FLAGS,
        hazardWarningText: null,
        onChangePattern: () => {},
        onSetRoadType: () => {},
        onNavigate: () => {},
        onScsInputCommand: () => {},
      })
    );
    expect(html).toContain("計測中 1:35 (10分〜有効)");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("shows live 0:00 measurement immediately upon starting rest before the first tick", () => {
    const html = renderToStaticMarkup(
      React.createElement(DrivingView, {
        pattern: "D",
        loginName: "Test Driver",
        telemetry: createTelemetry(),
        workState: createWorkState({
          status: "Resting",
          current_break_seconds: 0,
        }),
        featureFlags: DEFAULT_FEATURE_FLAGS,
        hazardWarningText: null,
        onChangePattern: () => {},
        onSetRoadType: () => {},
        onNavigate: () => {},
        onScsInputCommand: () => {},
      })
    );
    expect(html).toContain("計測中 0:00 (10分〜有効)");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("tracks active_work_elapsed_seconds independently and shows reset state after 30m break", () => {
    const html = renderToStaticMarkup(
      React.createElement(ActiveWorkView, {
        workState: createWorkState({
          work_type: "rest",
          continuous_driving_seconds: 0,
          break_bank_seconds: 0,
          current_break_seconds: 0,
          active_work_elapsed_seconds: 72,
          total_break_seconds: 1800,
        }),
        telemetry: createTelemetry(),
        displayLabel: "休憩中",
        alarmMinutesRemaining: null,
        onSetAlarmMinutes: () => {},
        onToggleLoaded: () => {},
        onFinishWork: () => {},
        onOpenDrivingStatus: () => {},
        onNavigate: () => {},
      })
    );
    expect(html).toContain("01");
    expect(html).toContain("12");
    expect(html).toContain("430連続走行リセット済（次の走行開始まで 0:00）");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("resets BottomTelemetryBar break display to 0:00 after 30m cycle reset when Working and ticks while Resting", () => {
    const workingResetHtml = renderToStaticMarkup(
      React.createElement(BottomTelemetryBar, {
        workState: createWorkState({
          status: "Working",
          work_type: "driving",
          break_bank_seconds: 0,
          current_break_seconds: 0,
          total_break_seconds: 1800,
        }),
      })
    );
    expect(workingResetHtml).toContain("0:00");
    expect(workingResetHtml).not.toContain("0:30");

    const restingHtml = renderToStaticMarkup(
      React.createElement(BottomTelemetryBar, {
        workState: createWorkState({
          status: "Resting",
          current_break_seconds: 0,
          active_work_elapsed_seconds: 45,
        }),
      })
    );
    expect(restingHtml).toContain("00:00:45");
    expect(OS_EMOJI_REGEX.test(workingResetHtml)).toBe(false);
    expect(OS_EMOJI_REGEX.test(restingHtml)).toBe(false);
  });
});
