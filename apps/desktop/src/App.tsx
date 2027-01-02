import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getVersion } from "@tauri-apps/api/app";
import { enable, isEnabled } from "@tauri-apps/plugin-autostart";
import { message, open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Maximize2, MonitorSmartphone, Volume2, VolumeX, Wifi, WifiOff } from "lucide-react";

import "./App.css";
import { BottomTelemetryBar } from "./components/shell/BottomTelemetryBar";
import { DtsShell } from "./components/shell/DtsShell";
import { GreenModal } from "./components/shell/GreenModal";
import { InCabPlacementOverlay } from "./components/shell/InCabPlacementOverlay";
import { RightSidebar } from "./components/shell/RightSidebar";
import { TopStatusBar } from "./components/shell/TopStatusBar";
import {
  configureVoiceEngine,
  playDtsChime,
  playDtsPhrase,
  speakJapanese,
  unlockVoiceAudio,
} from "./lib/voiceEngine";
import {
  createInitialPowerState,
  isIgnitionPowerConditionMet,
  resolvePostSplashView,
  stepPowerState,
  type IgnitionOffBehavior,
  type IgnitionPowerMode,
  type PowerMachineState,
} from "./lib/powerStateMachine";
import {
  isTauriRuntime,
  postCompanionAction,
  subscribeCompanionEvents,
  verifyCompanionPin,
} from "./lib/runtimeBridge";
import {
  DEFAULT_FEATURE_FLAGS,
  type AppConfig,
  type AutoUpdaterStatus,
  type CargoDetailInput,
  type CitySyncSummary,
  type CompanionInfo,
  type DesktopFeatureFlags,
  type DetectedGEvent,
  type DispatchEventItem,
  type DispatchOrderItem,
  type DtsViewId,
  type GameDisplayModeInfo,
  type InCabConfig,
  type InCabProfile,
  type InCabRuntimeState,
  type InGameRenderStatus,
  type MapPlayerVisibility,
  type MonitorInfo,
  type OverlayState,
  type RoadType,
  type SafetyAlertEvent,
  type SdkNearbyPlayer,
  type SessionUploadSummary,
  type SmartWorkProposal,
  type SystemDiagnosticsReport,
  type TachographMessageItem,
  type TelemetryData,
  type TelemetryPortStatus,
  type VehicleMode,
  type WindowDisplayConfig,
  type WorkState,
  type WorkType,
} from "./types/tachograph";
import {
  resolveLoadedStateOnWorkFinish,
  resolveWorkStartPhraseId,
  shouldResumeDrivingAfterFerryOrTrain,
} from "./lib/phase1Helpers";
import {
  profileToNormalized,
  resolveInCabProfileForViewport,
  scalePresetToViewport,
  DEFAULT_DASHBOARD_NAV_PRESET,
} from "./lib/inCabPresets";
import { ActiveWorkView } from "./views/ActiveWorkView";
import { AcademyExamView } from "./views/AcademyExamView";
import { ContactView } from "./views/ContactView";
import { DiagnosticsView } from "./views/DiagnosticsView";
import { DispatchView } from "./views/DispatchView";
import { DrivingView } from "./views/DrivingView";
import { LoginView } from "./views/LoginView";
import { NavView } from "./views/NavView";
import { PowerOffView } from "./views/PowerOffView";
import { PreDepartureView } from "./views/PreDepartureView";
import { ReturnGarageView } from "./views/ReturnGarageView";
import { SettingsView } from "./views/SettingsView";
import { SplashView } from "./views/SplashView";
import { WorkMenuView } from "./views/WorkMenuView";

const DEFAULT_IN_CAB_PROFILE: InCabProfile = {
  truck_id: "default",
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
  bezel_enabled: false,
  dimmer_enabled: true,
  cabin_shake_strength: 0.35,
  hide_on_pause: false,
};

const DEFAULT_IN_CAB_CONFIG: InCabConfig = {
  enabled: false,
  toggle_visible_hotkey: "Alt+H",
  placement_mode_hotkey: "Alt+P",
  interact_hotkey: "Alt+T",
  cycle_nav_target_hotkey: "Alt+N",
  auto_return_to_game: true,
  hide_overlay_when_dx11_nav_active: true,
  auto_show_with_game: true,
  hotkey_schema_version: 2,
  profiles: { default: DEFAULT_IN_CAB_PROFILE },
};

const DEFAULT_WINDOW_DISPLAY_CONFIG: WindowDisplayConfig = {
  targetMonitorName: null,
  alwaysFullscreen: false,
  windowLocked: false,
  borderlessFixed: false,
  alwaysOnTop: false,
  savedBounds: null,
  layoutPresets: [],
};

interface DetectedDlc {
  id?: string | null;
  name: string;
}

interface DlcDetectionResult {
  ets2: DetectedDlc[];
  ats: DetectedDlc[];
}

interface HazardSpot {
  x: number;
  y: number;
  count: number;
  dominantType: string;
}

const INITIAL_TELEMETRY: TelemetryData = {
  sdk_version: 16,
  token: "",
  game: "ets2",
  paused: false,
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
  parking_brake: false,
  motor_brake: false,
  retarder: 0,
  retarder_steps: 0,
  brake_air_pressure: 0,
  brake_air_warning: false,
  brake_air_emergency: false,
  brake_temperature: 0,
  odometer: 0,
  fuel: 0,
  fuel_capacity: 0,
  fuel_warning: false,
  fuel_avg_consumption: 0,
  fuel_range: 0,
  adblue: 0,
  adblue_warning: false,
  oil_pressure_warning: false,
  water_temp_warning: false,
  battery_voltage_warning: false,
  electric_enabled: false,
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
};

const INITIAL_WORK_STATE: WorkState = {
  status: "Idle",
  work_type: "idle",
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
  active_work_elapsed_seconds: 0,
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
  active_session_id: "",
  distance_driven_km: 0,
  work_status_label: "業務終了",
  pending_queue_count: 0,
  vehicle_mode: "truck",
  vehicle_mode_auto: true,
  two_man_mode: false,
  co_driver_id: "",
  co_driver_name: "",
  daily_inspection_done: false,
  alcohol_pre_checked: false,
  alcohol_post_checked: false,
  last_alcohol_mg_l: null,
};

const ROAD_CYCLE: RoadType[] = ["city", "local", "highway", "private"];

function formatClockHm(ms: number): string {
  const safeMs = Number.isFinite(ms) ? ms : Date.now();
  const now = new Date(safeMs);
  const hh = String(now.getHours()).padStart(2, "0");
  const mm = String(now.getMinutes()).padStart(2, "0");
  return `${hh}:${mm}`;
}

function App() {
  const isDesktopTauri = isTauriRuntime();
  const portalUrl =
    import.meta.env.VITE_PORTAL_URL || "https://portal.truckers.jp";

  const [currentView, setCurrentView] = useState<DtsViewId>(
    isDesktopTauri ? "splash" : "driving"
  );
  const [previousView, setPreviousView] = useState<DtsViewId>("work_menu");
  const [isFullScreenMap, setIsFullScreenMap] = useState(false);

  const [portStatus, setPortStatus] = useState<TelemetryPortStatus | null>(null);
  const [inCabConfig, setInCabConfig] = useState<InCabConfig>(DEFAULT_IN_CAB_CONFIG);
  const [inCabRuntime, setInCabRuntime] = useState<InCabRuntimeState>({
    visible: true,
    placementMode: false,
    interactionMode: false,
    interactionPinned: false,
    gameDetected: false,
    gameForeground: false,
    dx11NavDisplaying: false,
  });
  const [gameDisplayModes, setGameDisplayModes] = useState<GameDisplayModeInfo[]>([]);
  const [viewportSize, setViewportSize] = useState<{ width: number; height: number }>(() => ({
    width: typeof window !== "undefined" ? window.innerWidth || 1920 : 1920,
    height: typeof window !== "undefined" ? window.innerHeight || 1080 : 1080,
  }));
  const inCabRuntimeRef = useRef<InCabRuntimeState>(inCabRuntime);
  const inCabConfigRef = useRef<InCabConfig>(inCabConfig);
  const autoReturnTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [draftInCabProfile, setDraftInCabProfile] = useState<InCabProfile | null>(null);
  const [inGameStatus, setInGameStatus] = useState<InGameRenderStatus | null>(null);
  const [inGameNavEmbedEnabled, setInGameNavEmbedEnabled] = useState<boolean>(true);
  const [pluginDx11Enabled, setPluginDx11Enabled] = useState<boolean>(true);
  const [pluginDx11Saving, setPluginDx11Saving] = useState<boolean>(false);
  const [pluginDx11Notice, setPluginDx11Notice] = useState<string | null>(null);
  const prevTruckIdRef = useRef<string>("");

  const [windowDisplayConfig, setWindowDisplayConfig] = useState<WindowDisplayConfig>(
    DEFAULT_WINDOW_DISPLAY_CONFIG
  );
  const [monitors, setMonitors] = useState<MonitorInfo[]>([]);

  const [ignitionPowerMode, setIgnitionPowerMode] =
    useState<IgnitionPowerMode>("always_on");
  const [ignitionOffBehavior, setIgnitionOffBehavior] =
    useState<IgnitionOffBehavior>("blackout");
  const [ignitionShutdownDelaySec, setIgnitionShutdownDelaySec] = useState<number>(5);
  const [manualPowerOverride, setManualPowerOverride] = useState<boolean>(false);
  const [powerMachineState, setPowerMachineState] = useState<PowerMachineState>(() =>
    createInitialPowerState("always_on")
  );
  const powerStateRef = useRef<PowerMachineState>(powerMachineState);
  const ignitionRef = useRef({
    mode: "always_on" as IgnitionPowerMode,
    offBehavior: "blackout" as IgnitionOffBehavior,
    shutdownDelaySec: 5,
    manualOverride: false,
  });

  // LAN Companion Browser-only states
  const [companionMirrorMode, setCompanionMirrorMode] = useState<boolean>(true);
  const [companionAudioEnabled, setCompanionAudioEnabled] = useState<boolean>(false);
  const [companionPinRequired, setCompanionPinRequired] = useState<boolean>(false);
  const [companionPinInput, setCompanionPinInput] = useState<string>("");
  const [companionPinError, setCompanionPinError] = useState<string>("");
  const [companionConnected, setCompanionConnected] = useState<boolean>(false);
  const [companionPowerState, setCompanionPowerState] = useState<
    "off" | "booting" | "on" | "shutting_down"
  >("on");
  const companionMirrorRef = useRef<boolean>(true);

  const [loginId, setLoginId] = useState("");
  const [loginName, setLoginName] = useState("乗務員不明");
  const [linkedDriverName, setLinkedDriverName] = useState("");
  const [expectedEmployeeId, setExpectedEmployeeId] = useState("");
  const [isTraineeOnly, setIsTraineeOnly] = useState(false);
  const [canUseTestMode, setCanUseTestMode] = useState(false);
  const [canExtractEarthMap, setCanExtractEarthMap] = useState(false);
  const authRequestSeqRef = useRef(0);
  const [isAcademyTestMode, setIsAcademyTestMode] = useState(false);
  const [traineeId, setTraineeId] = useState("");
  const [userSteamId, setUserSteamId] = useState("");
  const [canSyncCities, setCanSyncCities] = useState(false);
  const [telemetryToken, setTelemetryToken] = useState("");

  const [time, setTime] = useState<string>(() => formatClockHm(Date.now()));
  const [appVersion, setAppVersion] = useState("0.1.24");
  const [updaterStatus, setUpdaterStatus] = useState<AutoUpdaterStatus | null>(
    null
  );
  const [isOnline, setIsOnline] = useState(false);

  const [telemetry, setTelemetry] = useState<TelemetryData>(INITIAL_TELEMETRY);
  const [workState, setWorkState] = useState<WorkState>(INITIAL_WORK_STATE);
  const [activeWorkDisplayLabel, setActiveWorkDisplayLabel] =
    useState<string>("");
  const [drivingPattern, setDrivingPattern] = useState<"A" | "B" | "C" | "D">("A");
  const [dtsTealTheme, setDtsTealTheme] = useState(true);
  const [mapPlayerVisibility, setMapPlayerVisibility] =
    useState<MapPlayerVisibility>("auto");
  const mapPlayerVisibilityRef = useRef<MapPlayerVisibility>("auto");
  useEffect(() => {
    mapPlayerVisibilityRef.current = mapPlayerVisibility;
  }, [mapPlayerVisibility]);
  const [customWorkLabels, setCustomWorkLabels] = useState<Record<string, string>>({});
  const [voiceEnabled, setVoiceEnabled] = useState(true);
  const [voiceCabDsp, setVoiceCabDsp] = useState(false);
  const [autoEmptyAfterUnload, setAutoEmptyAfterUnload] = useState(false);
  const [featureFlags, setFeatureFlags] = useState<DesktopFeatureFlags>(
    DEFAULT_FEATURE_FLAGS
  );
  const [overlayState, setOverlayState] = useState<OverlayState>({
    enabled: false,
    clickThrough: false,
    alwaysOnTop: false,
    opacity: 0.92,
  });
  const [companionInfo, setCompanionInfo] = useState<CompanionInfo | null>(
    null
  );

  // Proposal GreenModal state
  const [modalProposal, setModalProposal] = useState<{
    open: boolean;
    workType: WorkType;
    title: string;
    message: string;
    subMessage?: string;
    countdown?: number;
  } | null>(null);

  // Fullscreen map confirmation + hint modal (234104.png / 234113.png)
  const [navFullscreenConfirm, setNavFullscreenConfirm] = useState(false);
  const [navFullscreenHint, setNavFullscreenHint] = useState(false);

  // Wait / Rest alarm state (233824.png / 233844.png)
  const [alarmTargetMs, setAlarmTargetMs] = useState<number | null>(null);
  const [alarmMinutesRemaining, setAlarmMinutesRemaining] = useState<
    number | null
  >(null);
  const [alarmTriggeredModal, setAlarmTriggeredModal] = useState(false);

  // Portal data states
  const [dispatchOrders, setDispatchOrders] = useState<DispatchOrderItem[]>([]);
  const [dispatchEvents, setDispatchEvents] = useState<DispatchEventItem[]>([]);
  const [isLoadingDispatch, setIsLoadingDispatch] = useState(false);
  const [officeMessages, setOfficeMessages] = useState<TachographMessageItem[]>(
    []
  );
  const [isLoadingMessages, setIsLoadingMessages] = useState(false);

  const [diagnosticsReport, setDiagnosticsReport] =
    useState<SystemDiagnosticsReport | null>(null);
  const [isRunningDiagnostics, setIsRunningDiagnostics] = useState(false);
  const [isRepairingPlugin, setIsRepairingPlugin] = useState(false);
  const [isSyncingDlc, setIsSyncingDlc] = useState(false);
  const [isSyncingCities, setIsSyncingCities] = useState(false);
  const [citySyncResult, setCitySyncResult] = useState<
    CitySyncSummary[] | null
  >(null);
  const [isCapturingDashcam, setIsCapturingDashcam] = useState(false);

  const [aiReviewText, setAiReviewText] = useState<string | null>(null);
  const [isRequestingAiReview, setIsRequestingAiReview] = useState(false);
  const [isFinishingDuty, setIsFinishingDuty] = useState(false);
  const [lastFinishedSummary, setLastFinishedSummary] = useState<{
    distanceKm: number;
    gScore: number;
    gRank: string;
    is430Violation: boolean;
    maxContinuousSec: number;
    harshTotal: number;
  } | null>(null);

  const [hazardSpots, setHazardSpots] = useState<HazardSpot[]>([]);
  const [hazardWarningText, setHazardWarningText] = useState<string | null>(
    null
  );

  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const pressTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const workStateRef = useRef<WorkState>(workState);
  const loginIdRef = useRef<string>(loginId);
  const currentViewRef = useRef<DtsViewId>(currentView);
  const lastSpoken430StopRef = useRef<string | null>(null);
  const previousViewRef = useRef<DtsViewId>(previousView);
  const isFullScreenMapRef = useRef<boolean>(isFullScreenMap);
  const isTraineeOnlyRef = useRef<boolean>(false);
  const isAcademyTestModeRef = useRef<boolean>(false);
  const profileNameRef = useRef<string>("");
  const wsAuthTokenRef = useRef<string>("");
  const voiceEnabledRef = useRef<boolean>(true);
  const hasSpokenBootPromptRef = useRef<boolean>(false);
  const prevGuidingRef = useRef<boolean>(false);
  const featureFlagsRef = useRef<DesktopFeatureFlags>(DEFAULT_FEATURE_FLAGS);
  const telemetryRef = useRef<TelemetryData>(telemetry);
  const nearbyTmpPlayersRef = useRef<SdkNearbyPlayer[]>([]);
  const telemetryTokenRef = useRef<string>(telemetryToken);
  const fetchProfileWithTokenRef = useRef<
    (token: string, autoPopulateLogin?: boolean) => Promise<void>
  >(async () => {});
  const alarmTargetMsRef = useRef<number | null>(null);
  const alerted430WarnRef = useRef(false);
  const alerted430ViolRef = useRef(false);
  const lastHazardAlertTimeRef = useRef(0);
  const prevSpeedRef = useRef<number>(0);
  const ferryStateRef = useRef<{
    active: boolean;
    enteredAtMs: number;
    enteredOdometerKm: number;
    movingSinceMs: number | null;
  }>({
    active: false,
    enteredAtMs: 0,
    enteredOdometerKm: 0,
    movingSinceMs: null,
  });
  const ferryResumeInFlightRef = useRef(false);

  useEffect(() => {
    workStateRef.current = workState;
  }, [workState]);

  useEffect(() => {
    inCabRuntimeRef.current = inCabRuntime;
  }, [inCabRuntime]);

  useEffect(() => {
    inCabConfigRef.current = inCabConfig;
  }, [inCabConfig]);

  useEffect(() => {
    const onResize = () => {
      setViewportSize({
        width: window.innerWidth || 1920,
        height: window.innerHeight || 1080,
      });
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  useEffect(() => {
    loginIdRef.current = loginId;
  }, [loginId]);

  useEffect(() => {
    currentViewRef.current = currentView;
    previousViewRef.current = previousView;
    isFullScreenMapRef.current = isFullScreenMap;
    isTraineeOnlyRef.current = isTraineeOnly;
    isAcademyTestModeRef.current = isAcademyTestMode;
  }, [
    currentView,
    previousView,
    isFullScreenMap,
    isTraineeOnly,
    isAcademyTestMode,
  ]);

  useEffect(() => {
    alarmTargetMsRef.current = alarmTargetMs;
  }, [alarmTargetMs]);

  useEffect(() => {
    voiceEnabledRef.current =
      voiceEnabled && featureFlags.feat_voice_guidance;
    featureFlagsRef.current = featureFlags;
  }, [voiceEnabled, featureFlags]);

  useEffect(() => {
    telemetryRef.current = telemetry;
  }, [telemetry]);

  useEffect(() => {
    telemetryTokenRef.current = telemetryToken;
  }, [telemetryToken]);

  useEffect(() => {
    const onFirstGesture = () => {
      void unlockVoiceAudio();
    };
    window.addEventListener("pointerdown", onFirstGesture, {
      passive: true,
      once: true,
    });
    window.addEventListener("keydown", onFirstGesture, { once: true });
    return () => {
      window.removeEventListener("pointerdown", onFirstGesture);
      window.removeEventListener("keydown", onFirstGesture);
    };
  }, []);

  useEffect(() => {
    configureVoiceEngine({
      portalUrl,
      telemetryToken,
      cabDspEnabled: voiceCabDsp,
    });
  }, [portalUrl, telemetryToken, voiceCabDsp]);

  useEffect(() => {
    if (currentView === "login" && !hasSpokenBootPromptRef.current) {
      hasSpokenBootPromptRef.current = true;
      playDtsPhrase("boot_prompt", voiceEnabledRef.current);
    }
  }, [currentView]);

  const navigateTo = useCallback((next: DtsViewId) => {
    const lockedToAcademy =
      isTraineeOnlyRef.current || isAcademyTestModeRef.current;
    if (
      lockedToAcademy &&
      next !== "academy_exam" &&
      next !== "diagnostics" &&
      next !== "login"
    ) {
      next = "academy_exam";
    }
    playDtsChime("beep", voiceEnabledRef.current);
    setPreviousView(currentViewRef.current);
    setCurrentView(next);
    if (next !== "nav") {
      setIsFullScreenMap(false);
    }
    if (next === "return_garage") {
      playDtsPhrase("return_confirm", voiceEnabledRef.current);
    }
  }, []);

  const navigateBack = useCallback(() => {
    playDtsChime("beep", voiceEnabledRef.current);
    if (isTraineeOnlyRef.current || isAcademyTestModeRef.current) {
      setCurrentView("academy_exam");
      return;
    }
    const target =
      previousViewRef.current &&
      previousViewRef.current !== currentViewRef.current &&
      previousViewRef.current !== "splash"
        ? previousViewRef.current
        : workStateRef.current.status === "Idle"
        ? "pre_departure"
        : "work_menu";
    setCurrentView(target);
    setIsFullScreenMap(false);
  }, []);

  const syncInstalledDlcs = useCallback(
    async (explicitToken?: string, showFeedback = false) => {
      try {
        setIsSyncingDlc(true);
        const token =
          explicitToken ||
          telemetryToken ||
          (await invoke<AppConfig>("get_config")).telemetry_token;
        if (!token) {
          if (showFeedback) {
            await message("先にポータル連携ログインを完了してください。", {
              title: "DLC同期",
              kind: "warning",
            });
          }
          return;
        }
        const detected = await invoke<DlcDetectionResult>(
          "detect_installed_dlcs"
        );
        const ets2Dlcs = detected?.ets2 || [];
        const atsDlcs = detected?.ats || [];
        if (ets2Dlcs.length === 0 && atsDlcs.length === 0) {
          if (showFeedback) {
            await message("導入済みのETS2 / ATS DLCが検出されませんでした。", {
              title: "DLC同期",
              kind: "warning",
            });
          }
          return;
        }

        let ets2Count = 0;
        let atsCount = 0;
        if (ets2Dlcs.length > 0) {
          const r = await fetch(`${portalUrl}/api/desktop/dlc`, {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({
              telemetryToken: token,
              game: "ets2",
              dlcs: ets2Dlcs,
            }),
          });
          if (r.ok) {
            const d = await r.json();
            ets2Count = Number(d?.count ?? ets2Dlcs.length);
          }
        }
        if (atsDlcs.length > 0) {
          const r = await fetch(`${portalUrl}/api/desktop/dlc`, {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({
              telemetryToken: token,
              game: "ats",
              dlcs: atsDlcs,
            }),
          });
          if (r.ok) {
            const d = await r.json();
            atsCount = Number(d?.count ?? atsDlcs.length);
          }
        }

        if (showFeedback) {
          await message(
            `DLC同期が完了しました。\nETS2: ${ets2Count}件 / ATS: ${atsCount}件`,
            { title: "DLC同期完了", kind: "info" }
          );
        }
      } catch (e) {
        console.error("Failed to sync DLCs:", e);
      } finally {
        setIsSyncingDlc(false);
      }
    },
    [portalUrl, telemetryToken]
  );

  const handleSyncCities = useCallback(
    async (force = true, silent = false) => {
      try {
        setIsSyncingCities(true);
        const token =
          telemetryToken ||
          (await invoke<AppConfig>("get_config")).telemetry_token;
        if (!token) return;
        const summaries = await invoke<CitySyncSummary[]>(
          "sync_official_cities",
          { token, force }
        );
        setCitySyncResult(summaries);
        if (!silent && summaries.length > 0) {
          const text = summaries
            .map(
              (s) =>
                `${s.game.toUpperCase()}: ${
                  s.skipped
                    ? "最新のためスキップ"
                    : `抽出 ${s.extractedCount}件 / 同期 ${s.syncedCount}件`
                }`
            )
            .join("\n");
          await message(`公式.scs都市辞書の同期が完了しました。\n${text}`, {
            title: "都市辞書抽出完了",
            kind: "info",
          });
        }
      } catch (e) {
        if (!silent) {
          await message(`都市辞書同期エラー: ${String(e)}`, {
            title: "エラー",
            kind: "error",
          });
        }
      } finally {
        setIsSyncingCities(false);
      }
    },
    [telemetryToken]
  );

  const fetchDispatchAndEvents = useCallback(
    async (tokenOverride?: string) => {
      const tok = tokenOverride || telemetryToken;
      if (!tok) return;
      try {
        setIsLoadingDispatch(true);
        const res = await fetch(
          `${portalUrl}/api/desktop/dispatch?token=${encodeURIComponent(tok)}`
        );
        if (res.ok) {
          const data = await res.json();
          const rawOrders = Array.isArray(data?.orders) ? data.orders : [];
          setDispatchOrders(
            rawOrders.map((o: Record<string, unknown>) => ({
              id: String(o.id ?? ""),
              title: String(o.title ?? "運行指示"),
              sourceCity:
                (o.sourceCityJa as string | null) ??
                (o.sourceCityId as string | null) ??
                (o.sourceCity as string | null) ??
                null,
              destinationCity:
                (o.destinationCityJa as string | null) ??
                (o.destinationCityId as string | null) ??
                (o.destinationCity as string | null) ??
                null,
              cargoName:
                (o.cargoHint as string | null) ??
                (o.cargoName as string | null) ??
                null,
              notes: (o.notes as string | null) ?? null,
              parkingImageUrl: (o.parkingImageUrl as string | null) ?? null,
              status:
                o.status === "accepted"
                  ? "in_progress"
                  : String(o.status ?? "published"),
              scheduledAt:
                (o.sentAt as string | null) ??
                (o.scheduledAt as string | null) ??
                null,
              createdAt: String(o.createdAt ?? ""),
            }))
          );

          const rawEvents = Array.isArray(data?.upcomingEvents)
            ? data.upcomingEvents
            : Array.isArray(data?.events)
            ? data.events
            : [];
          setDispatchEvents(
            rawEvents.map((ev: Record<string, unknown>) => ({
              id: String(ev.id ?? ""),
              title: String(ev.name ?? ev.title ?? "公式コンボイ"),
              departure:
                (ev.departureJa as string | null) ??
                (ev.departure as string | null) ??
                null,
              destination:
                (ev.destinationJa as string | null) ??
                (ev.destination as string | null) ??
                null,
              startAt: String(ev.startAt ?? ""),
              meetupAt: (ev.meetupAt as string | null) ?? null,
              parkingImageUrl: (ev.parkingImageUrl as string | null) ?? null,
              mapImageUrl: (ev.mapImageUrl as string | null) ?? null,
              server:
                (ev.serverName as string | null) ??
                (ev.server as string | null) ??
                null,
            }))
          );
        }
      } catch {
        // Ignore offline errors
      } finally {
        setIsLoadingDispatch(false);
      }
    },
    [portalUrl, telemetryToken]
  );

  const fetchOfficeMessages = useCallback(
    async (tokenOverride?: string, speakUnread = false) => {
      const tok = tokenOverride || telemetryToken;
      if (!tok) return;
      try {
        setIsLoadingMessages(true);
        const res = await fetch(
          `${portalUrl}/api/desktop/messages?token=${encodeURIComponent(tok)}`
        );
        if (res.ok) {
          const data = await res.json();
          const rawList = Array.isArray(data?.messages) ? data.messages : [];
          const list: TachographMessageItem[] = rawList.map(
            (m: Record<string, unknown>) => {
              const senderUser = m.senderUser as
                | { name?: string | null }
                | undefined;
              const isToVehicle =
                m.direction === "office_to_driver" ||
                m.direction === "to_vehicle";
              return {
                id: String(m.id ?? ""),
                direction: isToVehicle ? "to_vehicle" : "from_vehicle",
                senderName:
                  (m.senderName as string | null) ?? senderUser?.name ?? null,
                content: String(m.content ?? ""),
                quickReply:
                  (m.quickReply as string | null) ??
                  (m.messageType as string | null) ??
                  null,
                isRead: Boolean(m.isRead),
                createdAt: String(m.createdAt ?? ""),
              };
            }
          );
          setOfficeMessages(list);
          if (speakUnread) {
            const firstUnread = list.find(
              (m) => m.direction === "to_vehicle" && !m.isRead
            );
            if (firstUnread) {
              playDtsChime("message", voiceEnabledRef.current);
              playDtsPhrase("msg_received", voiceEnabledRef.current);
              if (firstUnread.content.trim()) {
                speakJapanese(firstUnread.content, voiceEnabledRef.current, {
                  interrupt: false,
                });
              }
            }
          }
        }
      } catch {
        // Ignore offline errors
      } finally {
        setIsLoadingMessages(false);
      }
    },
    [portalUrl, telemetryToken]
  );

  const fetchHazardHotspots = useCallback(async () => {
    try {
      const res = await fetch(`${portalUrl}/api/map/hazards?days=90`);
      if (res.ok) {
        const data = await res.json();
        setHazardSpots(
          (data.hotspots || []).map(
            (h: {
              gameX: number;
              gameY: number;
              count: number;
              dominantType: string;
            }) => ({
              x: h.gameX,
              y: h.gameY,
              count: h.count,
              dominantType: h.dominantType,
            })
          )
        );
      }
    } catch {
      // Ignore offline errors
    }
  }, [portalUrl]);

  const fetchProfileWithToken = useCallback(
    async (token: string, autoPopulateLogin = false) => {
      const requestSeq = ++authRequestSeqRef.current;
      if (!token) {
        setCanUseTestMode(false);
        setCanExtractEarthMap(false);
        return;
      }
      setTelemetryToken(token);
      setCanExtractEarthMap(false);
      try {
        const res = await fetch(`${portalUrl}/api/desktop/auth`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ telemetryToken: token }),
        });
        if (authRequestSeqRef.current !== requestSeq) {
          return;
        }
        if (res.ok) {
          const data = await res.json();
          if (authRequestSeqRef.current !== requestSeq) {
            return;
          }
          setIsOnline(true);
          if (data.wsAuthToken) {
            wsAuthTokenRef.current = data.wsAuthToken;
          }
          if (data.featureFlags) {
            setFeatureFlags((prev) => ({ ...prev, ...data.featureFlags }));
          }
          if (data.user) {
            const traineeOnly = Boolean(data.user.isTraineeOnly);
            const allowTestMode = Boolean(data.user.canUseTestMode);
            const allowEarthExtract = Boolean(data.user.canExtractEarthMap);
            const tId = String(data.user.traineeId || "");
            const empId = String(
              data.user.employeeId || (traineeOnly ? tId || data.user.id || "" : "")
            );
            const fetchedName = String(data.user.name || "名称未設定");
            const allowCities = Boolean(
              data.user.canSyncCities ?? data.canSyncCities
            );
            isTraineeOnlyRef.current = traineeOnly;
            setIsTraineeOnly(traineeOnly);
            setCanUseTestMode(allowTestMode);
            setCanExtractEarthMap(allowEarthExtract);
            if (!allowTestMode) {
              isAcademyTestModeRef.current = false;
              setIsAcademyTestMode(false);
            }
            setTraineeId(tId);
            setExpectedEmployeeId(empId);
            profileNameRef.current = fetchedName;
            setLinkedDriverName(fetchedName);
            setUserSteamId(String(data.user.steamId || ""));
            setCanSyncCities(allowCities);

            if (traineeOnly) {
              setLoginId(empId);
              setLoginName(fetchedName);
              if (currentViewRef.current !== "splash") {
                setCurrentView("academy_exam");
              }
            } else if (autoPopulateLogin) {
              setLoginId(empId);
              setLoginName(fetchedName);
              if (currentViewRef.current === "login" && empId) {
                playDtsChime("confirm", voiceEnabledRef.current);
                setCurrentView("pre_departure");
              }
            }

            syncInstalledDlcs(token);
            fetchDispatchAndEvents(token);
            fetchOfficeMessages(token, false);
            fetchHazardHotspots();

            if (allowCities) {
              invoke<CitySyncSummary[]>("sync_official_cities", {
                token,
                force: false,
              })
                .then((resList) => setCitySyncResult(resList))
                .catch(() => {});
            }
          } else {
            setCanUseTestMode(false);
            setCanExtractEarthMap(false);
          }
        } else {
          setCanUseTestMode(false);
          setCanExtractEarthMap(false);
        }
      } catch (e) {
        if (authRequestSeqRef.current === requestSeq) {
          setCanUseTestMode(false);
          setCanExtractEarthMap(false);
        }
        console.error("Failed to fetch profile with token", e);
      }
    },
    [
      portalUrl,
      syncInstalledDlcs,
      fetchDispatchAndEvents,
      fetchOfficeMessages,
      fetchHazardHotspots,
    ]
  );

  useEffect(() => {
    fetchProfileWithTokenRef.current = fetchProfileWithToken;
  }, [fetchProfileWithToken]);

  useEffect(() => {
    if (!telemetryToken) {
      authRequestSeqRef.current += 1;
      setCanUseTestMode(false);
      setCanExtractEarthMap(false);
    }
  }, [telemetryToken]);

  // Splash 3s auto-transition matching real DTS-G1D boot sequence
  useEffect(() => {
    if (currentView !== "splash") return;
    const t = setTimeout(() => {
      setCurrentView(
        resolvePostSplashView({
          isTraineeOnly: isTraineeOnlyRef.current,
          isAcademyTestMode: isAcademyTestModeRef.current,
          workStatus: workStateRef.current.status,
          workType: workStateRef.current.work_type,
          isAuthenticatedDriver: Boolean(loginIdRef.current),
        })
      );
    }, 3000);
    return () => clearTimeout(t);
  }, [currentView]);

  // Sync refs for power/mirror logic
  useEffect(() => {
    powerStateRef.current = powerMachineState;
  }, [powerMachineState]);

  useEffect(() => {
    ignitionRef.current = {
      mode: ignitionPowerMode,
      offBehavior: ignitionOffBehavior,
      shutdownDelaySec: ignitionShutdownDelaySec,
      manualOverride: manualPowerOverride,
    };
  }, [ignitionPowerMode, ignitionOffBehavior, ignitionShutdownDelaySec, manualPowerOverride]);

  useEffect(() => {
    companionMirrorRef.current = companionMirrorMode;
  }, [companionMirrorMode]);

  // Clear draft in-cab profile whenever truck_id changes so truck-specific layout loads automatically
  useEffect(() => {
    const tid = (telemetry.truck_id || "").trim();
    if (tid && tid !== prevTruckIdRef.current) {
      prevTruckIdRef.current = tid;
      setDraftInCabProfile(null);
    }
  }, [telemetry.truck_id]);

  // LAN Companion Browser Mode: SSE subscription + Screen Wake Lock
  useEffect(() => {
    if (isDesktopTauri) return;

    let wakeLock: { release?: () => Promise<void> } | null = null;
    const reqWakeLock = async () => {
      try {
        const nav = navigator as Navigator & {
          wakeLock?: { request: (type: "screen") => Promise<{ release: () => Promise<void> }> };
        };
        if (nav.wakeLock) {
          wakeLock = await nav.wakeLock.request("screen");
        }
      } catch {
        // Ignore unsupported or denied wake lock
      }
    };
    reqWakeLock();

    const unsub = subscribeCompanionEvents({
      onState: (data) => {
        setCompanionPinRequired(false);
        setCompanionPinError("");
        if (data.telemetry) setTelemetry(data.telemetry);
        if (data.workState) setWorkState(data.workState);
        if (data.uiState) {
          setIsOnline(Boolean(data.uiState.isOnline));
          if (data.uiState.driverDisplayName) {
            setLoginName(data.uiState.driverDisplayName);
          }
          if (data.uiState.powerState) {
            setCompanionPowerState(data.uiState.powerState);
          }
          if (data.uiState.alarmMinutesRemaining !== undefined) {
            setAlarmMinutesRemaining(data.uiState.alarmMinutesRemaining);
          }
          if (data.uiState.featureFlags) {
            setFeatureFlags((prev) => ({ ...prev, ...data.uiState.featureFlags }));
          }
          if (Array.isArray(data.uiState.dispatchOrders)) {
            setDispatchOrders(data.uiState.dispatchOrders);
          }
          if (Array.isArray(data.uiState.officeMessages)) {
            setOfficeMessages(data.uiState.officeMessages);
          }
          if (companionMirrorRef.current) {
            if (data.uiState.currentView && data.uiState.currentView !== "splash") {
              setCurrentView(data.uiState.currentView);
            }
            if (data.uiState.drivingPattern) {
              setDrivingPattern(data.uiState.drivingPattern);
            }
          }
        }
      },
      onPinRequired: () => {
        setCompanionPinRequired(true);
      },
      onConnectionChange: (connected) => {
        setCompanionConnected(connected);
      },
    });

    return () => {
      unsub();
      wakeLock?.release?.().catch(() => {});
    };
  }, [isDesktopTauri]);

  // Initial Startup Effect (Tauri Desktop only)
  useEffect(() => {
    if (!isDesktopTauri) return;

    const handleGlobalError = (event: ErrorEvent) => {
      invoke("report_frontend_error", {
        source: "window.error",
        message: event.message || "Unknown frontend error",
        stack: event.error?.stack ?? null,
      }).catch(() => {});
    };
    const handleUnhandledRejection = (event: PromiseRejectionEvent) => {
      const reason = event.reason;
      invoke("report_frontend_error", {
        source: "unhandledrejection",
        message: reason instanceof Error ? reason.message : String(reason ?? "Unhandled promise rejection"),
        stack: reason instanceof Error ? reason.stack ?? null : null,
      }).catch(() => {});
    };
    window.addEventListener("error", handleGlobalError);
    window.addEventListener("unhandledrejection", handleUnhandledRejection);

    getVersion().then(setAppVersion).catch(() => {});

    isEnabled()
      .then((enabled) => {
        if (!enabled) return enable();
      })
      .catch(() => {});

    invoke<AppConfig>("get_config")
      .then((cfg) => {
        if (cfg.driving_view_pattern) {
          setDrivingPattern(cfg.driving_view_pattern);
        }
        setVoiceEnabled(cfg.voice_enabled ?? true);
        setVoiceCabDsp(cfg.voice_extra_cab_eq ?? false);
        setAutoEmptyAfterUnload(cfg.auto_empty_after_unload ?? false);
        setDtsTealTheme(cfg.dts_teal_theme ?? true);
        if (
          cfg.map_player_visibility === "auto" ||
          cfg.map_player_visibility === "vtc_only" ||
          cfg.map_player_visibility === "hidden"
        ) {
          setMapPlayerVisibility(cfg.map_player_visibility);
          mapPlayerVisibilityRef.current = cfg.map_player_visibility;
        }
        setCustomWorkLabels(cfg.custom_work_labels ?? {});
        if (cfg.in_cab) {
          setInCabConfig(cfg.in_cab);
        }
        if (cfg.window_display) {
          setWindowDisplayConfig(cfg.window_display);
        }
        const mode = (cfg.ignition_power_mode as IgnitionPowerMode) || "always_on";
        setIgnitionPowerMode(mode);
        setIgnitionOffBehavior(
          (cfg.ignition_off_behavior as IgnitionOffBehavior) || "blackout"
        );
        setIgnitionShutdownDelaySec(cfg.ignition_shutdown_delay_sec ?? 5);
        setPowerMachineState(createInitialPowerState(mode));
        if (cfg.telemetry_token) {
          fetchProfileWithTokenRef.current(cfg.telemetry_token, false);
        }
      })
      .catch(() => {});

    invoke<TelemetryPortStatus>("get_telemetry_port_status")
      .then((st) => setPortStatus(st))
      .catch(() => {});

    invoke<InCabConfig>("get_in_cab_config")
      .then((ic) => setInCabConfig(ic))
      .catch(() => {});

    invoke<WindowDisplayConfig>("get_window_display_config")
      .then((wd) => setWindowDisplayConfig(wd))
      .catch(() => {});

    invoke<MonitorInfo[]>("list_monitors")
      .then((ms) => setMonitors(ms))
      .catch(() => {});

    invoke<WorkState>("get_work_state")
      .then((ws) => setWorkState(ws))
      .catch(() => {});

    invoke<OverlayState>("get_overlay_state")
      .then((ov) => setOverlayState(ov))
      .catch(() => {});

    invoke<CompanionInfo>("get_companion_info")
      .then((ci) => setCompanionInfo(ci))
      .catch(() => {});

    const unlistenPortStatus = listen<TelemetryPortStatus>(
      "telemetry_port_status",
      (event) => {
        setPortStatus(event.payload);
      }
    );

    const unlistenInCabCfg = listen<InCabConfig>(
      "in_cab_config_changed",
      (event) => {
        setInCabConfig(event.payload);
      }
    );

    const unlistenInCabRt = listen<InCabRuntimeState>(
      "in_cab_runtime_changed",
      (event) => {
        setInCabRuntime(event.payload);
      }
    );

    const unlistenWindowDisplay = listen<WindowDisplayConfig>(
      "window_display_changed",
      (event) => {
        setWindowDisplayConfig(event.payload);
      }
    );

    // Simulated in-game pointer injection is superseded by native one-key interaction mode.

    const unlistenManualPower = listen<boolean>(
      "manual_power_override",
      () => {
        setManualPowerOverride(true);
        setPowerMachineState({
          state: "on",
          shutdownRemainingSec: null,
          bootRemainingMs: 0,
        });
        setCurrentView("settings");
      }
    );

    const unlistenCompanionAction = listen<{
      action: string;
      payload: Record<string, unknown>;
    }>("companion_action", (event) => {
      const { action, payload } = event.payload || { action: "", payload: {} };
      switch (action) {
        case "set_detailed_work_type": {
          const wt = String(payload.workType || payload.work_type || "driving") as WorkType;
          invoke<WorkState>("set_detailed_work_type", { workType: wt })
            .then((ws) => {
              setWorkState(ws);
              setActiveWorkDisplayLabel(ws.work_status_label || "");
              setCurrentView(wt === "driving" ? "driving" : "active_work");
            })
            .catch(() => {});
          break;
        }
        case "set_road_type": {
          const rt = String(payload.roadType || payload.road_type || "local") as RoadType;
          invoke<WorkState>("set_road_type", { roadType: rt })
            .then((ws) => setWorkState(ws))
            .catch(() => {});
          break;
        }
        case "set_loaded_state": {
          const loaded = Boolean(payload.isLoaded ?? payload.is_loaded);
          invoke<WorkState>("set_loaded_state", { isLoaded: loaded })
            .then((ws) => setWorkState(ws))
            .catch(() => {});
          break;
        }
        case "set_smart_auto_mode": {
          invoke<WorkState>("set_smart_auto_mode", { enabled: Boolean(payload.enabled) })
            .then((ws) => setWorkState(ws))
            .catch(() => {});
          break;
        }
        case "trigger_sos": {
          const nextSos =
            typeof payload.active === "boolean"
              ? payload.active
              : !workStateRef.current.is_sos;
          invoke<WorkState>("trigger_sos", {
            active: nextSos,
            reason: String(payload.reason || "LANコンパニオンからのSOS操作"),
          })
            .then((ws) => setWorkState(ws))
            .catch(() => {});
          break;
        }
        case "send_scs_input_command": {
          invoke("send_scs_input_command", {
            command: String(payload.command || ""),
          }).catch(() => {});
          break;
        }
        case "capture_dashcam": {
          const tok = telemetryTokenRef.current;
          if (tok) {
            invoke("capture_dashcam_screenshot", {
              token: tok,
              reason: "LANコンパニオン遠隔撮影",
              eventId: null,
            }).catch(() => {});
          }
          break;
        }
        case "set_ui_view": {
          const view = String(payload.view || "") as DtsViewId;
          if (view && view !== "splash") {
            setCurrentView(view);
          }
          break;
        }
        case "set_driving_pattern": {
          const p = String(payload.pattern || "");
          if (p === "A" || p === "B" || p === "C") {
            setDrivingPattern(p);
          }
          break;
        }
        case "set_alarm_minutes": {
          const m = payload.minutes;
          if (m === null) {
            setAlarmTargetMs(null);
            setAlarmMinutesRemaining(null);
          } else if (Number.isFinite(Number(m))) {
            const mins = Number(m);
            setAlarmTargetMs(Date.now() + mins * 60 * 1000);
            setAlarmMinutesRemaining(mins);
          }
          break;
        }
        case "set_manual_power_override": {
          const en = Boolean(payload.enabled ?? true);
          setManualPowerOverride(en);
          if (en) {
            setPowerMachineState({
              state: "on",
              shutdownRemainingSec: null,
              bootRemainingMs: 0,
            });
          }
          break;
        }
        default:
          break;
      }
    });

    const unlistenAuth = listen<string>("auth_success", (event) => {
      if (event.payload) {
        fetchProfileWithTokenRef.current(event.payload, true);
      }
    });

    const unlistenWork = listen<WorkState>("work_state_update", (event) => {
      const next = event.payload;
      setWorkState(next);

      if (next.is_430_warning && !alerted430WarnRef.current) {
        alerted430WarnRef.current = true;
        playDtsChime("warning", voiceEnabledRef.current);
      }
      if (!next.is_430_warning) {
        alerted430WarnRef.current = false;
      }

      if (next.is_430_violation && !alerted430ViolRef.current) {
        alerted430ViolRef.current = true;
        playDtsChime("critical", voiceEnabledRef.current);
      }
      if (!next.is_430_violation) {
        alerted430ViolRef.current = false;
      }
    });

    const unlistenOverlay = listen<OverlayState>(
      "overlay_state_changed",
      (event) => {
        setOverlayState(event.payload);
      }
    );

    const unlistenProposal = listen<SmartWorkProposal>(
      "smart_work_proposal",
      (event) => {
        const p = event.payload;
        const wt = (p.suggested_work_type || "rest") as WorkType;
        if (p.auto_applied) {
          setActiveWorkDisplayLabel("");
          if (
            wt !== "driving" &&
            wt !== "bus_deadhead" &&
            (currentViewRef.current === "driving" ||
              currentViewRef.current === "work_menu")
          ) {
            setCurrentView("active_work");
          }
          const phraseId = resolveWorkStartPhraseId(wt);
          if (phraseId) {
            playDtsPhrase(phraseId, voiceEnabledRef.current);
          } else {
            playDtsChime("confirm", voiceEnabledRef.current);
          }
        } else {
          playDtsChime("confirm", voiceEnabledRef.current);
          setModalProposal({
            open: true,
            workType: wt,
            title: "通知",
            message: `${p.reason}。作業を開始しますか？`,
            subMessage: "6秒後に自動で確定します",
            countdown: 6,
          });
        }
      }
    );

    const unlistenGEvent = listen<DetectedGEvent>(
      "tachograph_g_event",
      (event) => {
        const gev = event.payload;
        if (gev.kind === "impact") {
          playDtsChime("critical", voiceEnabledRef.current);
          const tok = telemetryTokenRef.current;
          if (featureFlagsRef.current.feat_auto_dashcam && tok) {
            invoke<{ id: string; localPath?: string | null }>("trigger_dashcam_clip", {
              reason: "衝撃検知オートドラレコ",
              channel: 1,
              triggerFactor: "impact",
            })
              .then((clip) => {
                if (clip?.localPath) {
                  return invoke("upload_dashcam_clip_to_portal", {
                    token: tok,
                    clipId: clip.id,
                    fetchRequestId: null,
                  });
                }
                return invoke("capture_dashcam_screenshot", {
                  token: tok,
                  reason: "衝撃検知オートドラレコ",
                  eventId: null,
                });
              })
              .catch(() => {});
          }
        } else if (gev.kind === "harsh_brake") {
          playDtsChime("warning", voiceEnabledRef.current);
        } else if (gev.kind === "harsh_corner") {
          playDtsChime("warning", voiceEnabledRef.current);
        } else if (gev.kind === "harsh_accel") {
          playDtsChime("warning", voiceEnabledRef.current);
        }
      }
    );

    const unlistenCompanionWork = listen<string>(
      "companion_work_command",
      (event) => {
        const wt = event.payload as WorkType;
        invoke<WorkState>("set_detailed_work_type", { workType: wt })
          .then((ws) => {
            setWorkState(ws);
            setActiveWorkDisplayLabel(ws.work_status_label || "");
            setCurrentView(wt === "driving" ? "driving" : "active_work");
          })
          .catch(() => {});
      }
    );

    const unlistenCompanionSos = listen<boolean>(
      "companion_sos_toggle",
      () => {
        const nextSos = !workStateRef.current.is_sos;
        invoke<WorkState>("trigger_sos", {
          active: nextSos,
          reason: "LANコンパニオンからの緊急SOS",
        })
          .then((ws) => setWorkState(ws))
          .catch(() => {});
      }
    );

    const unlistenUploaded = listen<SessionUploadSummary>(
      "tachograph_session_uploaded",
      () => {
        playDtsChime("confirm", voiceEnabledRef.current);
      }
    );

    const unlistenSafetyAlert = listen<SafetyAlertEvent>(
      "tachograph_safety_alert",
      (event) => {
        const alert = event.payload;
        playDtsChime(
          alert.severity === "critical" ? "critical" : "warning",
          voiceEnabledRef.current
        );
        if (voiceEnabledRef.current && alert.message) {
          speakJapanese(alert.message, false);
        }
      }
    );

    const unlistenFine = listen<{ offence?: string; amount?: number }>(
      "tachograph_fine",
      () => {
        playDtsChime("warning", voiceEnabledRef.current);
      }
    );

    const unlistenSoftReset = listen<WorkState>("unit_soft_reset", (event) => {
      setWorkState(event.payload);
      setCurrentView("splash");
      setTimeout(() => {
        setCurrentView(
          event.payload.status === "Idle" ? "pre_departure" : "work_menu"
        );
      }, 900);
    });

    const unlistenReset = listen("reset_view", () => {
      if (isTraineeOnlyRef.current) {
        setCurrentView("academy_exam");
        return;
      }
      if (workStateRef.current.status === "Idle") {
        setLoginId("");
        setLoginName("乗務員不明");
        setCurrentView("splash");
      }
    });

    return () => {
      window.removeEventListener("error", handleGlobalError);
      window.removeEventListener("unhandledrejection", handleUnhandledRejection);
      unlistenPortStatus.then((f) => f());
      unlistenInCabCfg.then((f) => f());
      unlistenInCabRt.then((f) => f());
      unlistenWindowDisplay.then((f) => f());
      unlistenManualPower.then((f) => f());
      unlistenCompanionAction.then((f) => f());
      unlistenAuth.then((f) => f());
      unlistenWork.then((f) => f());
      unlistenOverlay.then((f) => f());
      unlistenProposal.then((f) => f());
      unlistenGEvent.then((f) => f());
      unlistenCompanionWork.then((f) => f());
      unlistenCompanionSos.then((f) => f());
      unlistenUploaded.then((f) => f());
      unlistenSafetyAlert.then((f) => f());
      unlistenFine.then((f) => f());
      unlistenSoftReset.then((f) => f());
      unlistenReset.then((f) => f());
    };
  }, [isDesktopTauri]);

  // Single-mount auto-updater status subscription & throttled user-activity reporting
  useEffect(() => {
    if (!isDesktopTauri) return;
    let cancelled = false;
    invoke<AutoUpdaterStatus>("get_auto_updater_status")
      .then((status) => {
        if (!cancelled) setUpdaterStatus(status);
      })
      .catch(() => {});

    const unlistenUpdater = listen<AutoUpdaterStatus>(
      "auto_updater_status",
      (event) => {
        setUpdaterStatus(event.payload);
      }
    );

    let lastSentMs = 0;
    const handleActivity = () => {
      const now = Date.now();
      if (now - lastSentMs < 5_000) return;
      lastSentMs = now;
      invoke("notify_user_activity").catch(() => {});
    };

    window.addEventListener("pointerdown", handleActivity, { passive: true });
    window.addEventListener("keydown", handleActivity, { passive: true });
    window.addEventListener("wheel", handleActivity, { passive: true });

    return () => {
      cancelled = true;
      unlistenUpdater.then((f) => f());
      window.removeEventListener("pointerdown", handleActivity);
      window.removeEventListener("keydown", handleActivity);
      window.removeEventListener("wheel", handleActivity);
    };
  }, [isDesktopTauri]);

  // Sync PC UI state to LAN Companion SSE stream (zero secrets)
  useEffect(() => {
    if (!isDesktopTauri) return;
    invoke("sync_companion_ui_state", {
      uiState: {
        currentView,
        drivingPattern,
        driverDisplayName:
          loginName !== "乗務員不明"
            ? loginName
            : profileNameRef.current || "乗務員",
        isOnline,
        powerState: powerMachineState.state,
        shutdownCountdownSec: powerMachineState.shutdownRemainingSec,
        alarmMinutesRemaining,
        featureFlags,
        dispatchOrders,
        officeMessages,
        version: 0,
      },
    }).catch(() => {});
  }, [
    isDesktopTauri,
    currentView,
    drivingPattern,
    loginName,
    isOnline,
    powerMachineState,
    alarmMinutesRemaining,
    featureFlags,
    dispatchOrders,
    officeMessages,
  ]);

  const evaluatePowerStep = useCallback((elapsedSec: number) => {
    const cfg = ignitionRef.current;
    const tel = telemetryRef.current;
    const connected =
      tel.timestamp > 0 &&
      Math.floor(Date.now() / 1000) - tel.timestamp <= 3;
    const isSettingsOpen = currentViewRef.current === "settings";
    const powerMet = isIgnitionPowerConditionMet(
      cfg.mode,
      connected,
      Boolean(tel.electric_enabled),
      Boolean(tel.engine_enabled)
    );

    // Auto-clear manual override once user leaves settings and ignition condition is satisfied
    let effectiveManual = cfg.manualOverride;
    if (effectiveManual && !isSettingsOpen && cfg.mode !== "always_on" && powerMet) {
      effectiveManual = false;
      ignitionRef.current = { ...cfg, manualOverride: false };
      setManualPowerOverride(false);
    }

    const res = stepPowerState(powerStateRef.current, {
      mode: cfg.mode,
      offBehavior: cfg.offBehavior,
      shutdownDelaySec: cfg.shutdownDelaySec,
      hasTelemetryToken: Boolean(telemetryTokenRef.current),
      isTraineeOrTestMode:
        isTraineeOnlyRef.current || isAcademyTestModeRef.current,
      isSettingsOpen,
      manualOverride: effectiveManual,
      isGameConnected: connected,
      electricEnabled: Boolean(tel.electric_enabled),
      engineEnabled: Boolean(tel.engine_enabled),
      elapsedSec,
    });

    if (
      res.next.state !== powerStateRef.current.state ||
      res.next.shutdownRemainingSec !==
        powerStateRef.current.shutdownRemainingSec ||
      res.next.bootRemainingMs !== powerStateRef.current.bootRemainingMs
    ) {
      powerStateRef.current = res.next;
      setPowerMachineState(res.next);
    }

    if (res.shouldShowWindow) {
      invoke("set_window_power_visibility", { visible: true }).catch(() => {});
    }
    if (res.shouldHideWindow) {
      invoke("set_window_power_visibility", { visible: false }).catch(() => {});
    }
    if (res.shouldPlayBootChime) {
      playDtsChime("confirm", voiceEnabledRef.current);
    }
    if (res.shouldShowSplash && currentViewRef.current !== "splash") {
      setCurrentView("splash");
    }
  }, []);

  // Phase 6: 1Hz Ignition Power State Machine (stable interval independent of 20Hz telemetry)
  useEffect(() => {
    if (!isDesktopTauri) return;
    evaluatePowerStep(0);
    const timer = setInterval(() => {
      evaluatePowerStep(1);
    }, 1000);
    return () => clearInterval(timer);
  }, [isDesktopTauri, evaluatePowerStep]);

  // Poll DX11 in-game bridge status (2s) and keep nav-embed / power / dimmer options synced
  useEffect(() => {
    if (!isDesktopTauri) return;
    const poll = () => {
      invoke<InGameRenderStatus>("get_in_game_render_status")
        .then((st) => setInGameStatus(st))
        .catch(() => {});
    };
    invoke<boolean>("get_plugin_dx11_enabled")
      .then((enabled) => setPluginDx11Enabled(Boolean(enabled)))
      .catch(() => {});
    invoke<GameDisplayModeInfo[]>("check_game_display_mode")
      .then((modes) => setGameDisplayModes(Array.isArray(modes) ? modes : []))
      .catch(() => {});
    poll();
    const id = setInterval(poll, 2000);
    return () => clearInterval(id);
  }, [isDesktopTauri]);

  useEffect(() => {
    if (!isDesktopTauri) return;
    const key = (telemetry.truck_id || "").trim() || "default";
    const profile =
      inCabConfig.profiles[key] ??
      inCabConfig.profiles["default"] ??
      DEFAULT_IN_CAB_PROFILE;
    invoke<InGameRenderStatus>("set_in_game_render_options", {
      navEmbedEnabled: inGameNavEmbedEnabled,
      poweredOff: powerMachineState.state === "off",
      nightDimmer: Boolean(profile.dimmer_enabled && telemetry.low_beam),
      dx11PluginEnabled: pluginDx11Enabled,
    }).catch(() => {});
  }, [
    isDesktopTauri,
    inGameNavEmbedEnabled,
    pluginDx11Enabled,
    powerMachineState.state,
    telemetry.low_beam,
    telemetry.truck_id,
    inCabConfig.profiles,
  ]);

  // Phase 5: Escape & Kiosk hotkeys (F11 fullscreen, Ctrl+Shift+L lock toggle)
  useEffect(() => {
    if (!isDesktopTauri) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "F11") {
        e.preventDefault();
        invoke<WindowDisplayConfig>("toggle_fullscreen")
          .then((wd) => setWindowDisplayConfig(wd))
          .catch(() => {});
      } else if (e.ctrlKey && e.shiftKey && e.key.toUpperCase() === "L") {
        e.preventDefault();
        invoke<WindowDisplayConfig>("toggle_window_lock")
          .then((wd) => setWindowDisplayConfig(wd))
          .catch(() => {});
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isDesktopTauri]);

  // Clock Sync (/api/desktop/time returns { serverTime }) & Wait/Rest Alarm Ticker
  useEffect(() => {
    let timeOffset = 0;

    const syncServerTime = async () => {
      try {
        const start = Date.now();
        const res = await fetch(`${portalUrl}/api/desktop/time`);
        if (res.ok) {
          const data = await res.json();
          const end = Date.now();
          const latency = (end - start) / 2;
          const serverMs = Number(data?.serverTime ?? data?.timestamp);
          if (Number.isFinite(serverMs)) {
            timeOffset = serverMs + latency - end;
          }
          setIsOnline(true);
        } else {
          setIsOnline(false);
        }
      } catch {
        setIsOnline(false);
      }
    };

    syncServerTime();
    const syncTimer = setInterval(syncServerTime, 15000);

    const clockTimer = setInterval(() => {
      const nowMs = Date.now();
      setTime(formatClockHm(nowMs + (Number.isFinite(timeOffset) ? timeOffset : 0)));

      const target = alarmTargetMsRef.current;
      if (target !== null) {
        const diffMs = target - nowMs;
        if (diffMs <= 0) {
          alarmTargetMsRef.current = null;
          setAlarmTargetMs(null);
          setAlarmMinutesRemaining(null);
          setAlarmTriggeredModal(true);
          playDtsChime("alarm", voiceEnabledRef.current);
        } else {
          setAlarmMinutesRemaining(Math.max(1, Math.ceil(diffMs / 60000)));
        }
      }
    }, 1000);

    return () => {
      clearInterval(syncTimer);
      clearInterval(clockTimer);
    };
  }, [portalUrl]);

  // Periodic Office Message & Dispatch Polling
  useEffect(() => {
    if (!telemetryToken) return;
    const poll = setInterval(() => {
      if (featureFlagsRef.current.feat_office_chat) {
        fetchOfficeMessages(telemetryToken, true);
      }
      if (featureFlagsRef.current.feat_dispatch_orders) {
        fetchDispatchAndEvents(telemetryToken);
      }
    }, 30000);
    return () => clearInterval(poll);
  }, [telemetryToken, fetchOfficeMessages, fetchDispatchAndEvents]);

  // 20Hz Telemetry Listener + WebSocket Sender + Real DTS-G1D Driving Transition + Hazard Warning
  useEffect(() => {
    let wsClient: WebSocket | null = null;
    let lastSendTime = 0;
    let lastNavPostTime = 0;
    let unlistenTelemetry: (() => void) | null = null;
    let isReconnecting = false;
    let reconnectTimeout: ReturnType<typeof setTimeout> | null = null;

    const connect = () => {
      if (
        wsClient &&
        (wsClient.readyState === WebSocket.OPEN ||
          wsClient.readyState === WebSocket.CONNECTING)
      ) {
        return;
      }

      const wsUrl = import.meta.env.VITE_WS_URL || "wss://ws.truckers.jp";
      wsClient = new WebSocket(wsUrl);

      wsClient.onopen = () => {
        isReconnecting = false;
        if (
          wsAuthTokenRef.current &&
          wsClient?.readyState === WebSocket.OPEN
        ) {
          wsClient.send(
            JSON.stringify({
              type: "auth",
              token: wsAuthTokenRef.current,
            })
          );
        }
      };

      wsClient.onclose = () => {
        if (!isReconnecting) {
          isReconnecting = true;
          reconnectTimeout = setTimeout(connect, 3000);
        }
      };

      wsClient.onerror = () => {
        if (wsClient) wsClient.close();
      };
    };

    if (userSteamId) {
      connect();
    }

    let unlistenTmpSdk: (() => void) | null = null;
    listen<SdkNearbyPlayer[]>("tmp_sdk_players", (event) => {
      if (Array.isArray(event.payload)) {
        nearbyTmpPlayersRef.current = event.payload;
      }
    }).then((f) => {
      unlistenTmpSdk = f;
    });

    listen<TelemetryData>("telemetry_update", (event) => {
      const ev = event.payload;
      telemetryRef.current = ev;
      setTelemetry(ev);
      if (isDesktopTauri) {
        const cfg = ignitionRef.current;
        if (
          cfg.mode !== "always_on" &&
          powerStateRef.current.state !== "on" &&
          isIgnitionPowerConditionMet(
            cfg.mode,
            true,
            Boolean(ev.electric_enabled),
            Boolean(ev.engine_enabled)
          )
        ) {
          evaluatePowerStep(0);
        }
      }

      const currSpeed = Math.abs(ev.speed || 0);
      const prevSpeed = prevSpeedRef.current;
      prevSpeedRef.current = currSpeed;

      const ws = workStateRef.current;
      const isFerryOrTrain =
        ws.work_type === "ferry" || ws.work_type === "train";
      if (isFerryOrTrain && !ferryStateRef.current.active) {
        ferryStateRef.current = {
          active: true,
          enteredAtMs: Date.now(),
          enteredOdometerKm: Number(ev.odometer || 0),
          movingSinceMs: null,
        };
      } else if (!isFerryOrTrain && ferryStateRef.current.active) {
        ferryStateRef.current = {
          active: false,
          enteredAtMs: 0,
          enteredOdometerKm: 0,
          movingSinceMs: null,
        };
      }

      if (ws.status !== "Idle" && !ev.paused && currSpeed > 5) {
        const ferryCheck = isFerryOrTrain
          ? shouldResumeDrivingAfterFerryOrTrain({
              workType: ws.work_type,
              paused: Boolean(ev.paused),
              speedKmh: currSpeed,
              odometerKm: Number(ev.odometer || 0),
              enteredAtMs: ferryStateRef.current.enteredAtMs,
              enteredOdometerKm: ferryStateRef.current.enteredOdometerKm,
              movingSinceMs: ferryStateRef.current.movingSinceMs,
              nowMs: Date.now(),
            })
          : { shouldResume: false, nextMovingSinceMs: null };
        if (isFerryOrTrain) {
          ferryStateRef.current.movingSinceMs = ferryCheck.nextMovingSinceMs;
        }

        const shouldAutoResume =
          ws.is_smart_auto_mode &&
          ws.work_type !== "driving" &&
          (!isFerryOrTrain || ferryCheck.shouldResume) &&
          !ferryResumeInFlightRef.current;

        if (shouldAutoResume) {
          ferryResumeInFlightRef.current = true;
          const finishLoading = ws.work_type === "loading";
          Promise.resolve(
            finishLoading && !ws.is_loaded
              ? invoke<WorkState>("set_loaded_state", { isLoaded: true })
              : ws
          )
            .then(() =>
              invoke<WorkState>("set_detailed_work_type", {
                workType: "driving",
              })
            )
            .then((updated) => {
              setWorkState(updated);
              setActiveWorkDisplayLabel("");
              const isHw = updated.road_type === "highway";
              const phraseId = isHw
                ? updated.is_loaded
                  ? "resume_highway_loaded"
                  : "resume_highway_empty"
                : updated.is_loaded
                ? "resume_local_loaded"
                : "resume_local_empty";
              playDtsPhrase(phraseId, voiceEnabledRef.current);
              if (currentViewRef.current === "active_work") {
                setCurrentView("driving");
              }
            })
            .catch(() => {})
            .finally(() => {
              ferryResumeInFlightRef.current = false;
            });
        } else if (
          prevSpeed <= 5 &&
          currentViewRef.current === "work_menu"
        ) {
          setCurrentView("driving");
        }
      } else if (isFerryOrTrain) {
        ferryStateRef.current.movingSinceMs = null;
      }

      // Hazard Hotspot Proximity Warning (feat_hazard_heatmap)
      if (
        featureFlagsRef.current.feat_hazard_heatmap &&
        hazardSpots.length > 0 &&
        currSpeed > 25
      ) {
        const near = hazardSpots.find((h) => {
          const dx = ev.x - h.x;
          const dz = ev.z - h.y;
          return dx * dx + dz * dz < 650 * 650 && h.count >= 2;
        });
        if (near) {
          setHazardWarningText(
            `注意: 急減速多発地点 (${near.count}件)`
          );
          const nowMs = Date.now();
          if (nowMs - lastHazardAlertTimeRef.current > 90000) {
            lastHazardAlertTimeRef.current = nowMs;
            playDtsChime("warning", voiceEnabledRef.current);
          }
        } else {
          setHazardWarningText(null);
        }
      }

      const now = Date.now();
      if (userSteamId && now - lastSendTime > 50) {
        lastSendTime = now;
        const displayName =
          loginName !== "乗務員不明"
            ? loginName
            : profileNameRef.current || "Driver";

        const telemetryPayload = {
          steamId: userSteamId,
          name: displayName,
          game: ev.game,
          x: ev.x,
          y: ev.z,
          z: ev.y,
          heading: ev.heading,
          pitch: ev.pitch,
          roll: ev.roll,
          speed: ev.speed,
          rpm: ev.engine_rpm,
          maxRpm: ev.rpm_limit,
          odometer: ev.odometer,
          fuel: ev.fuel,
          fuelCapacity: ev.fuel_capacity,
          cruiseControl: ev.cruise_control,
          brake: ev.brake,
          retarder: ev.retarder,
          gear: ev.gear,
          gLateral: ev.g_lateral,
          gVertical: ev.g_vertical,
          gLongitudinal: ev.g_longitudinal,
          gScore: workStateRef.current.g_score,
          gRank: workStateRef.current.g_rank,
          continuousDrivingSec:
            workStateRef.current.continuous_driving_seconds,
          is430Warning: workStateRef.current.is_430_warning,
          is430Violation: workStateRef.current.is_430_violation,
          isSos: workStateRef.current.is_sos,
          lights: {
            blinkerLeft: Boolean(ev.lblinker),
            blinkerRight: Boolean(ev.rblinker),
            hazard: Boolean(ev.hazard),
            beacon: Boolean(ev.beacon),
            brake: Boolean(ev.brake_light),
            lowBeam: Boolean(ev.low_beam),
            highBeam: Boolean(ev.high_beam),
          },
          trailer_connected: Boolean(ev.trailer_connected),
          trailers:
            ev.trailers && ev.trailers.length > 0
              ? ev.trailers.map((t) => ({
                  index: t.index,
                  connected: t.connected,
                  x: t.x,
                  y: t.y,
                  z: t.altitude,
                  heading: t.heading,
                  pitch: t.pitch,
                  roll: t.roll,
                  bodyType: t.bodyType || undefined,
                  chainType: t.chainType || undefined,
                }))
              : ev.trailer_connected
              ? [
                  {
                    index: 0,
                    connected: true,
                    x: ev.trailer_x ?? 0,
                    y: ev.trailer_z ?? 0,
                    z: ev.trailer_y,
                    heading: ev.trailer_heading ?? 0,
                    pitch: ev.trailer_pitch,
                    roll: ev.trailer_roll,
                    bodyType: ev.trailer_body_type || undefined,
                    chainType: ev.trailer_chain_type || undefined,
                  },
                ]
              : [],
          truck:
            ev.truck_brand || ev.truck_name
              ? {
                  brand: ev.truck_brand || undefined,
                  name: ev.truck_name || undefined,
                  licensePlate: ev.license_plate || undefined,
                }
              : undefined,
          job:
            ev.cargo_name || ev.destination_city || ev.nav_distance
              ? {
                  cargo: ev.cargo_name || undefined,
                  cargoMassKg: ev.cargo_mass || undefined,
                  sourceCity: ev.source_city || undefined,
                  destinationCity: ev.destination_city || undefined,
                  sourceCompany: ev.source_company || undefined,
                  destinationCompany: ev.destination_company || undefined,
                  plannedDistanceKm: ev.planned_distance_km || undefined,
                  navDistanceMeters: ev.nav_distance || undefined,
                  speedLimitKph: ev.speed_limit || undefined,
                  cargoDamage: ev.cargo_damage || undefined,
                }
              : undefined,
          workState: workStateRef.current,
        };

        if (wsClient && wsClient.readyState === WebSocket.OPEN) {
          wsClient.send(
            JSON.stringify({
              type: "telemetry_update",
              ...(wsAuthTokenRef.current
                ? { wsAuthToken: wsAuthTokenRef.current }
                : {}),
              payload: telemetryPayload,
            })
          );
        }
      }

      // Always feed live telemetry (~20Hz) to embedded navigation iframe, even before Steam login
      if (now - lastNavPostTime > 50) {
        lastNavPostTime = now;
        const wsState = workStateRef.current;
        const continuousDriven = Number(wsState?.continuous_driving_seconds ?? 0);
        const remain430 = Math.max(0, 4 * 3600 - continuousDriven);
        iframeRef.current?.contentWindow?.postMessage(
          {
            type: "ENJOY_DESKTOP_TELEMETRY",
            payload: {
              x: ev.x,
              y: ev.z,
              z: ev.y,
              elev: ev.y,
              heading: ev.heading,
              speed: ev.speed,
              game: ev.game,
              game_time: ev.game_time,
              multiplayer_time_offset: ev.multiplayer_time_offset,
              speed_limit: ev.speed_limit,
              mapEnvironment: ev.map_environment,
              isTruckersMp: Boolean(ev.is_truckersmp),
              isConvoy: Boolean(ev.is_convoy),
              convoySessionId: ev.convoy_session_id ?? null,
              connectedServerId: ev.connected_server_id ?? null,
              connectedServerName: ev.connected_server_name ?? null,
              connectedServerIp: ev.connected_server_ip ?? null,
              weatherSync: ev.weather_sync ?? "unknown",
              mountedMods: ev.mounted_mods ?? [],
              envDetectionSource: ev.env_detection_source ?? "none",
              map_player_visibility: mapPlayerVisibilityRef.current,
              nearby_tmp_players: nearbyTmpPlayersRef.current,
              is_430_warning: Boolean(wsState?.is_430_warning),
              continuousDrivingRemainingSec: remain430,
              fuel_range_km: (ev as { fuel_range?: number }).fuel_range,
              lights: {
                blinkerLeft: Boolean(ev.lblinker),
                blinkerRight: Boolean(ev.rblinker),
                hazard: Boolean(ev.hazard),
                beacon: Boolean(ev.beacon),
                brake: Boolean(ev.brake_light),
                lowBeam: Boolean(ev.low_beam),
                highBeam: Boolean(ev.high_beam),
              },
              trailer_connected: Boolean(ev.trailer_connected),
            },
          },
          "*"
        );
      }
    }).then((f) => {
      unlistenTelemetry = f;
    });

    return () => {
      if (unlistenTelemetry) unlistenTelemetry();
      if (unlistenTmpSdk) unlistenTmpSdk();
      if (reconnectTimeout) clearTimeout(reconnectTimeout);
      if (wsClient) {
        wsClient.onclose = null;
        wsClient.close();
      }
    };
  }, [userSteamId, loginName, hazardSpots]);

  const requestNavFullscreen = useCallback(() => {
    if (isFullScreenMapRef.current) {
      playDtsChime("beep", voiceEnabledRef.current);
      setIsFullScreenMap(false);
    } else {
      playDtsChime("beep", voiceEnabledRef.current);
      setNavFullscreenConfirm(true);
    }
  }, []);

  const confirmEnterFullscreenMap = useCallback(() => {
    setNavFullscreenConfirm(false);
    setCurrentView("nav");
    setIsFullScreenMap(true);
    playDtsChime("confirm", voiceEnabledRef.current);
    setNavFullscreenHint(true);
    setTimeout(() => {
      setNavFullscreenHint(false);
    }, 2000);
  }, []);

  // Sync visibility of embedded ENJOY Earth NavView (halts WebGL rAF -> 0% GPU when hidden)
  useEffect(() => {
    iframeRef.current?.contentWindow?.postMessage(
      { type: "ENJOY_DESKTOP_VISIBILITY", visible: currentView === "nav" },
      "*"
    );
  }, [currentView]);

  // Sync active dispatch order / upcoming event stops into embedded DTS-G1D3 navigation bar
  useEffect(() => {
    const order =
      dispatchOrders.find((o) => o.status === "in_progress") ||
      dispatchOrders[0] ||
      null;
    const ev = dispatchEvents[0] || null;
    const src = order?.sourceCity || ev?.departure || "";
    const dst = order?.destinationCity || ev?.destination || "";
    const stops = [
      ...(src ? [{ kind: "load", label: src }] : []),
      ...(order?.notes ? [{ kind: "rest", label: order.notes }] : []),
      ...(dst ? [{ kind: "unload", label: dst }] : []),
    ];
    iframeRef.current?.contentWindow?.postMessage(
      {
        type: "ENJOY_DISPATCH_STATE",
        payload: {
          orderTitle: order?.title || ev?.title || null,
          stops,
        },
      },
      "*"
    );
  }, [dispatchOrders, dispatchEvents]);

  // Listen to continuous 1Hz ENJOY_NAV_STATE from embedded navigation (keeps audio & overlay live even when hidden)
  useEffect(() => {
    const onNavStateMessage = (ev: MessageEvent) => {
      const msg = ev.data;
      if (!msg || typeof msg !== "object" || msg.type !== "ENJOY_NAV_STATE" || !msg.payload) {
        return;
      }
      const p = msg.payload as {
        isGuiding?: boolean;
        voiceTextJa?: string | null;
        is430Warning?: boolean;
        recommendedRestStop?: { nameJa?: string } | null;
      };
      const nowGuiding = Boolean(p.isGuiding);
      const justStartedGuiding = nowGuiding && !prevGuidingRef.current;
      prevGuidingRef.current = nowGuiding;

      if (justStartedGuiding) {
        playDtsPhrase("nav_start", voiceEnabledRef.current);
      }
      if (p.voiceTextJa) {
        speakJapanese(p.voiceTextJa, voiceEnabledRef.current, {
          interrupt: !justStartedGuiding,
        });
      }
      if (p.is430Warning && p.recommendedRestStop?.nameJa) {
        if (lastSpoken430StopRef.current !== p.recommendedRestStop.nameJa) {
          lastSpoken430StopRef.current = p.recommendedRestStop.nameJa;
        }
      } else if (!p.is430Warning) {
        lastSpoken430StopRef.current = null;
      }
    };
    window.addEventListener("message", onNavStateMessage);
    return () => window.removeEventListener("message", onNavStateMessage);
  }, []);

  // Numpad + / - Hotkeys matching real hardware top physical + / - buttons
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.code === "NumpadAdd" || e.code === "NumpadSubtract") {
        e.preventDefault();
        if (!pressTimer.current) {
          pressTimer.current = setTimeout(() => {
            pressTimer.current = null;
            if (e.code === "NumpadSubtract") {
              if (isFullScreenMapRef.current) {
                setIsFullScreenMap(false);
                playDtsChime("beep", voiceEnabledRef.current);
              } else if (currentViewRef.current === "nav") {
                const target =
                  previousViewRef.current && previousViewRef.current !== "nav"
                    ? previousViewRef.current
                    : "work_menu";
                setCurrentView(target);
              }
            } else if (e.code === "NumpadAdd") {
              if (currentViewRef.current === "nav") {
                requestNavFullscreen();
              } else {
                setPreviousView(currentViewRef.current);
                setCurrentView("nav");
                setNavFullscreenConfirm(true);
              }
            }
          }, 800);
        }
      }
    };

    const handleKeyUp = (e: KeyboardEvent) => {
      if (e.code === "NumpadAdd" || e.code === "NumpadSubtract") {
        e.preventDefault();
        if (pressTimer.current) {
          clearTimeout(pressTimer.current);
          pressTimer.current = null;
          if (
            currentViewRef.current === "nav" &&
            iframeRef.current?.contentWindow
          ) {
            iframeRef.current.contentWindow.postMessage(
              e.code === "NumpadAdd" ? "zoomIn" : "zoomOut",
              "*"
            );
          }
        }
      }
    };

    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("keyup", handleKeyUp);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("keyup", handleKeyUp);
    };
  }, [requestNavFullscreen]);

  const isGameConnected =
    telemetry.timestamp > 0 &&
    Math.floor(Date.now() / 1000) - telemetry.timestamp <= 3;

  const openLoginBrowser = async () => {
    if (!isDesktopTauri) return;
    try {
      let port = portStatus?.activePort || 3001;
      try {
        const latest = await invoke<TelemetryPortStatus>(
          "get_telemetry_port_status"
        );
        setPortStatus(latest);
        if (latest.activePort >= 1024) {
          port = latest.activePort;
        }
      } catch {
        // Fallback to cached port
      }
      await openUrl(`${portalUrl}/auth/desktop?port=${port}`);
    } catch (e) {
      console.error(e);
    }
  };

  const handleConfirmLogin = async () => {
    if (!expectedEmployeeId) {
      await openLoginBrowser();
      return;
    }
    if (!loginId) {
      setLoginId(expectedEmployeeId);
    }
    const checkId = loginId || expectedEmployeeId;
    if (checkId === expectedEmployeeId) {
      const resolvedName =
        profileNameRef.current ||
        (loginName !== "乗務員不明" ? loginName : "認証ドライバー");
      setLoginId(checkId);
      setLoginName(resolvedName);
      playDtsChime("confirm", voiceEnabledRef.current);
      setCurrentView(
        resolvePostSplashView({
          isTraineeOnly: isTraineeOnlyRef.current,
          isAcademyTestMode: isAcademyTestModeRef.current,
          workStatus: workStateRef.current.status,
          workType: workStateRef.current.work_type,
          isAuthenticatedDriver: true,
        })
      );
    } else {
      playDtsChime("warning", voiceEnabledRef.current);
      setLoginId("");
      setLoginName("乗務員不明");
      await message("乗務員番号が一致しません。", {
        title: "認証エラー",
        kind: "error",
      });
    }
  };

  const handleIcCardFastAuth = () => {
    if (!expectedEmployeeId) return;
    const resolvedName =
      profileNameRef.current ||
      (loginName !== "乗務員不明" ? loginName : "認証ドライバー");
    setLoginId(expectedEmployeeId);
    setLoginName(resolvedName);
    playDtsChime("ic_card", voiceEnabledRef.current);
    setCurrentView(
      resolvePostSplashView({
        isTraineeOnly: isTraineeOnlyRef.current,
        isAcademyTestMode: isAcademyTestModeRef.current,
        workStatus: workStateRef.current.status,
        workType: workStateRef.current.work_type,
        isAuthenticatedDriver: true,
      })
    );
  };

  const handleDepart = async (_twoManMode = false) => {
    try {
      setLastFinishedSummary(null);
      setAiReviewText(null);
      setActiveWorkDisplayLabel("");
      const ws = await invoke<WorkState>("set_detailed_work_type", {
        workType: "driving",
      });
      setWorkState(ws);
      playDtsChime("beep", voiceEnabledRef.current);
      playDtsPhrase("depart", voiceEnabledRef.current);
      const movingNow = Math.abs(telemetry.speed || 0) > 5;
      setCurrentView(movingNow ? "driving" : "work_menu");
      scheduleAutoReturnToGame();
    } catch (e) {
      console.error(e);
    }
  };

  const scheduleAutoReturnToGame = useCallback(() => {
    if (!isDesktopTauri) return;
    const rt = inCabRuntimeRef.current;
    const cfg = inCabConfigRef.current;
    if (
      !rt.interactionMode ||
      rt.interactionPinned ||
      !(cfg.auto_return_to_game ?? true)
    ) {
      return;
    }
    if (autoReturnTimerRef.current) {
      clearTimeout(autoReturnTimerRef.current);
    }
    autoReturnTimerRef.current = setTimeout(() => {
      autoReturnTimerRef.current = null;
      if (inCabRuntimeRef.current.interactionMode && !inCabRuntimeRef.current.interactionPinned) {
        invoke("exit_in_game_interaction").catch(() => {});
      }
    }, 220);
  }, [isDesktopTauri]);

  const handleExitInteraction = useCallback(() => {
    if (!isDesktopTauri) return;
    if (autoReturnTimerRef.current) {
      clearTimeout(autoReturnTimerRef.current);
      autoReturnTimerRef.current = null;
    }
    invoke("exit_in_game_interaction").catch(() => {});
  }, [isDesktopTauri]);

  const handleToggleInteractionPin = useCallback(() => {
    if (!isDesktopTauri) return;
    const nextPinned = !inCabRuntimeRef.current.interactionPinned;
    invoke<InCabRuntimeState>("set_in_game_interaction_pinned", {
      pinned: nextPinned,
    })
      .then((rt) => setInCabRuntime(rt))
      .catch(() => {});
  }, [isDesktopTauri]);

  const handleSelectWorkType = async (wt: WorkType, displayLabel: string) => {
    try {
      const ws = await invoke<WorkState>("set_detailed_work_type", {
        workType: wt,
      });
      setWorkState(ws);
      setActiveWorkDisplayLabel(displayLabel || ws.work_status_label || "");
      if (wt === "driving" || wt === "bus_deadhead") {
        playDtsChime("confirm", voiceEnabledRef.current);
        if (wt === "bus_deadhead") {
          playDtsPhrase("bus_deadhead", voiceEnabledRef.current);
        }
        setCurrentView("driving");
      } else {
        playDtsChime("beep", voiceEnabledRef.current);
        const phraseId = resolveWorkStartPhraseId(wt, displayLabel);
        if (phraseId) {
          playDtsPhrase(phraseId, voiceEnabledRef.current);
        }
        setCurrentView("active_work");
      }
      scheduleAutoReturnToGame();
    } catch (e) {
      console.error(e);
    }
  };

  const handleFinishActiveWork = async () => {
    try {
      const finishedType = workStateRef.current.work_type;
      const currentLoaded = workStateRef.current.is_loaded;
      setAlarmTargetMs(null);
      setAlarmMinutesRemaining(null);
      // 動画08 非対称ルール: 荷積終了は自動で実車、荷卸終了は設定がONでない限り手動空車
      const nextLoaded = resolveLoadedStateOnWorkFinish(
        finishedType,
        currentLoaded,
        autoEmptyAfterUnload
      );
      if (nextLoaded !== currentLoaded) {
        await invoke<WorkState>("set_loaded_state", { isLoaded: nextLoaded });
      }
      const ws = await invoke<WorkState>("set_detailed_work_type", {
        workType: "driving",
      });
      setWorkState(ws);
      setActiveWorkDisplayLabel("");
      playDtsChime("confirm", voiceEnabledRef.current);
      const movingNow = Math.abs(telemetry.speed || 0) > 5;
      setCurrentView(movingNow ? "driving" : "work_menu");
      scheduleAutoReturnToGame();
    } catch (e) {
      console.error(e);
    }
  };

  const handleSaveFuelEntry = async (
    stationType: string,
    liters: number,
    oilChecked: boolean
  ) => {
    try {
      await invoke("record_fuel_entry", { stationType, liters, oilChecked });
    } catch (e) {
      console.error(e);
    }
  };

  const handleSaveCargoDetail = async (detail: CargoDetailInput) => {
    try {
      await invoke("record_cargo_detail", {
        cargoCode: detail.cargoCode,
        cargoName: detail.cargoName,
        quantity: detail.quantity ?? null,
        weightTons: detail.weightTons ?? null,
        shipperCode: detail.shipperCode ?? null,
        orderNo: detail.orderNo ?? null,
      });
    } catch (e) {
      console.error(e);
    }
  };

  const handleCompleteDailyInspection = async (items: string[]) => {
    try {
      const ws = await invoke<WorkState>("record_daily_inspection", { items });
      setWorkState(ws);
      playDtsChime("confirm", voiceEnabledRef.current);
      playDtsPhrase("setting_saved", voiceEnabledRef.current);
    } catch (e) {
      console.error(e);
    }
  };

  const handleSetCoDriver = async (
    enabled: boolean,
    coDriverId: string,
    coDriverName: string
  ) => {
    try {
      const ws = await invoke<WorkState>("set_co_driver", {
        enabled,
        coDriverId,
        coDriverName,
      });
      setWorkState(ws);
      playDtsChime("confirm", voiceEnabledRef.current);
    } catch (e) {
      console.error(e);
    }
  };

  const handleRecordAlcoholCheck = async (
    timing: string,
    mgL: number,
    passed: boolean
  ) => {
    try {
      const ws = await invoke<WorkState>("record_alcohol_check", {
        timing,
        mgL,
        passed,
        deviceName: "virtual",
      });
      setWorkState(ws);
      playDtsChime(passed ? "confirm" : "critical", voiceEnabledRef.current);
    } catch (e) {
      console.error(e);
    }
  };

  const handleChangeVehicleMode = async (
    mode: VehicleMode,
    autoDetect: boolean
  ) => {
    try {
      const ws = await invoke<WorkState>("set_vehicle_mode", {
        mode,
        autoDetect,
      });
      setWorkState(ws);
      playDtsChime("beep", voiceEnabledRef.current);
    } catch (e) {
      console.error(e);
    }
  };

  // DTS-G1D / G1D3 動画11: 本体リセット（稼働中状態・WALを保持したまま再起動）
  const handleSoftResetUnit = async () => {
    try {
      playDtsPhrase("card_cover", voiceEnabledRef.current);
      const ws = await invoke<WorkState>("soft_reset_unit");
      setWorkState(ws);
      setCurrentView("splash");
      setTimeout(() => {
        setCurrentView(ws.status === "Idle" ? "pre_departure" : "work_menu");
      }, 900);
    } catch (e) {
      console.error(e);
    }
  };

  const handleSetRoadType = async (roadType: RoadType) => {
    try {
      const ws = await invoke<WorkState>("set_road_type", { roadType });
      setWorkState(ws);
      playDtsChime("beep", voiceEnabledRef.current);
      if (roadType === "highway") {
        playDtsPhrase("road_highway", voiceEnabledRef.current);
      } else if (roadType === "local" || roadType === "city") {
        playDtsPhrase("road_local", voiceEnabledRef.current);
      }
      iframeRef.current?.contentWindow?.postMessage(
        { type: "ENJOY_ROAD_MODE_CHANGE", payload: { mode: roadType } },
        "*"
      );
      scheduleAutoReturnToGame();
    } catch (e) {
      console.error(e);
    }
  };

  const handleCycleRoadType = async () => {
    const idx = ROAD_CYCLE.indexOf(workState.road_type);
    const next = ROAD_CYCLE[(idx + 1) % ROAD_CYCLE.length];
    await handleSetRoadType(next);
  };

  const handleToggleLoaded = async () => {
    try {
      const ws = await invoke<WorkState>("set_loaded_state", {
        isLoaded: !workState.is_loaded,
      });
      setWorkState(ws);
      playDtsChime("beep", voiceEnabledRef.current);
      playDtsPhrase(
        ws.is_loaded ? "load_loaded" : "load_empty",
        voiceEnabledRef.current
      );
      scheduleAutoReturnToGame();
    } catch (e) {
      console.error(e);
    }
  };

  useEffect(() => {
    if (!isDesktopTauri) return;
    if (currentView === "academy_exam" || !featureFlags.feat_auto_dashcam) {
      invoke("stop_dashcam_ring").catch(() => {});
      return;
    }
    // Delay DXGI Desktop Duplication startup slightly after game connect so
    // ETS2/ATS and third-party overlays (e.g. Trucky / Overwolf) finish DX11 init first.
    let dashcamStartTimer: number | null = null;
    if (isGameConnected) {
      dashcamStartTimer = window.setTimeout(() => {
        invoke("start_dashcam_ring").catch(() => {});
      }, 5000);
    }
    let poller: number | null = null;
    if (telemetryToken) {
      poller = window.setInterval(() => {
        invoke("poll_and_fulfill_dashcam_fetch_requests", {
          token: telemetryToken,
        }).catch(() => {});
      }, 30000);
    }
    return () => {
      if (dashcamStartTimer !== null) window.clearTimeout(dashcamStartTimer);
      if (poller !== null) window.clearInterval(poller);
    };
  }, [isDesktopTauri, currentView, featureFlags.feat_auto_dashcam, isGameConnected, telemetryToken]);

  const handleCaptureDashcam = async () => {
    if (!telemetryToken || isCapturingDashcam) return;
    try {
      setIsCapturingDashcam(true);
      playDtsChime("beep", voiceEnabledRef.current);
      const clip = await invoke<{ id: string; localPath?: string | null }>(
        "trigger_dashcam_clip",
        {
          reason: "車載機手動撮影",
          channel: 1,
          triggerFactor: "driver_capture",
        }
      ).catch(() => null);
      if (clip?.localPath) {
        await invoke("upload_dashcam_clip_to_portal", {
          token: telemetryToken,
          clipId: clip.id,
          fetchRequestId: null,
        });
      } else {
        await invoke("capture_dashcam_screenshot", {
          token: telemetryToken,
          reason: "車載機手動撮影",
          eventId: null,
        });
      }
      playDtsChime("confirm", voiceEnabledRef.current);
      scheduleAutoReturnToGame();
    } catch (e) {
      console.warn("Dashcam capture error:", e);
    } finally {
      setIsCapturingDashcam(false);
    }
  };

  const handleToggleOverlay = async () => {
    if (!isDesktopTauri) return;
    try {
      const next = await invoke<OverlayState>("toggle_overlay_click_through");
      setOverlayState(next);
    } catch (e) {
      console.error(e);
    }
  };

  const handleToggleOverlayMode = async () => {
    if (!isDesktopTauri) return;
    try {
      const next = await invoke<OverlayState>("toggle_overlay_mode");
      setOverlayState(next);
    } catch (e) {
      console.error(e);
    }
  };

  const handleRebindTelemetryPort = async (port: number) => {
    if (!isDesktopTauri) return;
    try {
      const st = await invoke<TelemetryPortStatus>("rebind_telemetry_port", {
        port,
      });
      setPortStatus(st);
      playDtsChime("confirm", voiceEnabledRef.current);
    } catch (e) {
      await message(String(e), {
        title: "ポート変更エラー",
        kind: "error",
      });
    }
  };

  const handleUpdateInCabConfig = async (next: InCabConfig) => {
    setInCabConfig(next);
    if (!isDesktopTauri) return;
    try {
      const saved = await invoke<InCabConfig>("set_in_cab_config", {
        config: next,
      });
      setInCabConfig(saved);
    } catch (e) {
      console.error(e);
    }
  };

  const handleSaveInCabProfile = async (truckId: string, profile: InCabProfile) => {
    if (!isDesktopTauri) return;
    try {
      const saved = await invoke<InCabConfig>("save_in_cab_profile", {
        truckId,
        profile,
      });
      setInCabConfig(saved);
      setDraftInCabProfile(null);
      playDtsChime("confirm", voiceEnabledRef.current);
    } catch (e) {
      console.error(e);
    }
  };

  const handleSetInCabPlacementMode = async (placementMode: boolean) => {
    if (!isDesktopTauri) return;
    try {
      const rt = await invoke<InCabRuntimeState>("set_in_cab_runtime_state", {
        visible: true,
        placementMode,
      });
      setInCabRuntime(rt);
      if (!placementMode) {
        setDraftInCabProfile(null);
      }
    } catch (e) {
      console.error(e);
    }
  };

  const handleRefreshMonitors = async () => {
    if (!isDesktopTauri) return;
    try {
      const ms = await invoke<MonitorInfo[]>("list_monitors");
      setMonitors(ms);
    } catch (e) {
      console.error(e);
    }
  };

  const handleUpdateWindowDisplay = async (next: WindowDisplayConfig) => {
    setWindowDisplayConfig(next);
    if (!isDesktopTauri) return;
    try {
      const saved = await invoke<WindowDisplayConfig>("set_window_display_config", {
        config: next,
      });
      setWindowDisplayConfig(saved);
    } catch (e) {
      console.error(e);
    }
  };

  const handleSaveWindowPreset = async (name: string) => {
    if (!isDesktopTauri) return;
    try {
      const saved = await invoke<WindowDisplayConfig>("save_window_layout_preset", {
        name,
      });
      setWindowDisplayConfig(saved);
      playDtsChime("confirm", voiceEnabledRef.current);
    } catch (e) {
      console.error(e);
    }
  };

  const handleApplyWindowPreset = async (presetId: string) => {
    if (!isDesktopTauri) return;
    try {
      const saved = await invoke<WindowDisplayConfig>("apply_window_layout_preset", {
        presetId,
      });
      setWindowDisplayConfig(saved);
      playDtsChime("confirm", voiceEnabledRef.current);
    } catch (e) {
      console.error(e);
    }
  };

  const handleDeleteWindowPreset = async (presetId: string) => {
    if (!isDesktopTauri) return;
    try {
      const saved = await invoke<WindowDisplayConfig>("delete_window_layout_preset", {
        presetId,
      });
      setWindowDisplayConfig(saved);
    } catch (e) {
      console.error(e);
    }
  };

  const handleResetWindowNormal = async () => {
    if (!isDesktopTauri) return;
    try {
      await invoke("reset_window_to_normal");
      setDraftInCabProfile(null);
      playDtsChime("confirm", voiceEnabledRef.current);
    } catch (e) {
      console.error(e);
    }
  };

  const handleChangeIgnitionSettings = async (settings: {
    mode: IgnitionPowerMode;
    offBehavior: IgnitionOffBehavior;
    shutdownDelaySec: number;
  }) => {
    setIgnitionPowerMode(settings.mode);
    setIgnitionOffBehavior(settings.offBehavior);
    setIgnitionShutdownDelaySec(settings.shutdownDelaySec);
    setManualPowerOverride(false);
    ignitionRef.current = {
      mode: settings.mode,
      offBehavior: settings.offBehavior,
      shutdownDelaySec: settings.shutdownDelaySec,
      manualOverride: false,
    };
    if (currentViewRef.current !== "settings") {
      const nextPower = createInitialPowerState(settings.mode);
      powerStateRef.current = nextPower;
      setPowerMachineState(nextPower);
    } else {
      const onPower: PowerMachineState = {
        state: "on",
        shutdownRemainingSec: null,
        bootRemainingMs: 0,
      };
      powerStateRef.current = onPower;
      setPowerMachineState(onPower);
    }
    if (!isDesktopTauri) return;
    try {
      const cfg = await invoke<AppConfig>("get_config");
      await invoke("save_app_preferences", {
        preferences: {
          ...cfg,
          ignition_power_mode: settings.mode,
          ignition_off_behavior: settings.offBehavior,
          ignition_shutdown_delay_sec: settings.shutdownDelaySec,
        },
      });
    } catch {
      // Ignore
    }
  };

  const handleToggleCompanionPin = async (enabled: boolean) => {
    if (!isDesktopTauri) return;
    try {
      const ci = await invoke<CompanionInfo>("set_companion_pin_config", {
        enabled,
        pinCode: null,
      });
      setCompanionInfo(ci);
    } catch (e) {
      console.error(e);
    }
  };

  const handleCompanionPinSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const ok = await verifyCompanionPin(companionPinInput.trim());
    if (ok) {
      setCompanionPinRequired(false);
      setCompanionPinError("");
      setCompanionPinInput("");
      window.location.reload();
    } else {
      setCompanionPinError("PINコードが正しくありません。");
    }
  };

  const handleUpdateOverlay = async (
    enabled: boolean,
    clickThrough: boolean,
    alwaysOnTop: boolean,
    opacity: number
  ) => {
    try {
      const next = await invoke<OverlayState>("set_overlay_mode", {
        enabled,
        clickThrough,
        alwaysOnTop,
        opacity,
      });
      setOverlayState(next);
    } catch (e) {
      console.error(e);
    }
  };

  const handleUpdateOverlayOpacity = async (opacity: number) => {
    setOverlayState((prev) => ({
      ...prev,
      opacity: Math.min(1, Math.max(0.25, opacity)),
    }));
    if (!isDesktopTauri) return;
    try {
      const next = await invoke<OverlayState>("set_overlay_opacity", {
        opacity,
      });
      setOverlayState(next);
    } catch (e) {
      console.error(e);
    }
  };

  const handleToggleVoice = async (enabled: boolean) => {
    setVoiceEnabled(enabled);
    try {
      const cfg = await invoke<AppConfig>("get_config");
      await invoke("save_app_preferences", {
        preferences: { ...cfg, voice_enabled: enabled },
      });
    } catch {
      // Ignore
    }
  };

  const handleToggleVoiceCabDsp = async (enabled: boolean) => {
    setVoiceCabDsp(enabled);
    try {
      const cfg = await invoke<AppConfig>("get_config");
      await invoke("save_app_preferences", {
        preferences: { ...cfg, voice_extra_cab_eq: enabled },
      });
    } catch {
      // Ignore
    }
  };

  const handleToggleSos = async () => {
    const nextActive = !workState.is_sos;
    try {
      const ws = await invoke<WorkState>("trigger_sos", {
        active: nextActive,
        reason: nextActive ? "車載機SOSスイッチ発報" : "SOS解除",
      });
      setWorkState(ws);
      if (nextActive) {
        playDtsChime("critical", voiceEnabledRef.current);
      }
      scheduleAutoReturnToGame();
    } catch (e) {
      console.error(e);
    }
  };

  const handleRequestAiReview = useCallback(
    async (overrideMetrics?: {
      distanceKm: number;
      gScore: number;
      gRank: string;
      is430Violation: boolean;
      maxContinuousSec: number;
    }) => {
      if (!telemetryToken) return;
      try {
        setIsRequestingAiReview(true);
        const m = overrideMetrics || {
          distanceKm: workState.distance_driven_km,
          gScore: workState.g_score,
          gRank: workState.g_rank,
          is430Violation: workState.is_430_violation,
          maxContinuousSec: workState.max_continuous_driving_sec,
        };
        const res = await fetch(`${portalUrl}/api/desktop/ai-review`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            token: telemetryToken,
            sessionId: workState.active_session_id || undefined,
            metrics: {
              distanceDrivenKm: m.distanceKm,
              gScore: m.gScore,
              gRank: m.gRank,
              is430Violation: m.is430Violation,
              maxContinuousDrivingSec: m.maxContinuousSec,
              harshAccelCount: workState.harsh_accel_count,
              harshBrakeCount: workState.harsh_brake_count,
              harshCornerCount: workState.harsh_corner_count,
              sourceCity: telemetry.source_city,
              destinationCity: telemetry.destination_city,
              cargoName: telemetry.cargo_name,
            },
          }),
        });
        if (res.ok) {
          const data = await res.json();
          const reviewText = data.aiReviewText || data.review;
          if (reviewText) {
            setAiReviewText(reviewText);
          }
        }
      } catch {
        // Ignore offline errors
      } finally {
        setIsRequestingAiReview(false);
      }
    },
    [portalUrl, telemetryToken, workState, telemetry]
  );

  const handleConfirmReturnGarage = async () => {
    try {
      setIsFinishingDuty(true);
      setAlarmTargetMs(null);
      setAlarmMinutesRemaining(null);
      const snapshot = {
        distanceKm: workState.distance_driven_km,
        gScore: workState.g_score,
        gRank: workState.g_rank,
        is430Violation: workState.is_430_violation,
        maxContinuousSec: workState.max_continuous_driving_sec,
        harshTotal:
          workState.harsh_accel_count +
          workState.harsh_brake_count +
          workState.harsh_corner_count +
          workState.impact_count,
      };
      setLastFinishedSummary(snapshot);

      await invoke("set_work_status", { status: "IDLE" });
      const ws = await invoke<WorkState>("get_work_state");
      setWorkState(ws);

      playDtsChime("beep", voiceEnabledRef.current);
      playDtsPhrase("otsukare", voiceEnabledRef.current);

      if (featureFlags.feat_ai_review) {
        handleRequestAiReview(snapshot);
      }
    } catch (e) {
      console.error(e);
    } finally {
      setIsFinishingDuty(false);
    }
  };

  const handleRunDiagnostics = useCallback(async () => {
    try {
      setIsRunningDiagnostics(true);
      const rep = await invoke<SystemDiagnosticsReport>(
        "run_system_diagnostics"
      );
      setDiagnosticsReport(rep);
      invoke<AutoUpdaterStatus>("trigger_update_check")
        .then((status) => setUpdaterStatus(status))
        .catch(() => {});
    } catch (e) {
      console.error(e);
    } finally {
      setIsRunningDiagnostics(false);
    }
  }, []);

  const handleRepairPlugin = async () => {
    try {
      setIsRepairingPlugin(true);
      const rep = await invoke<SystemDiagnosticsReport>(
        "repair_plugin_installation"
      );
      setDiagnosticsReport(rep);
      playDtsChime("confirm", voiceEnabledRef.current);
    } catch (e) {
      console.error(e);
    } finally {
      setIsRepairingPlugin(false);
    }
  };

  const handleManualInstallPlugin = async () => {
    try {
      const selected = await openDialog({
        directory: true,
        multiple: false,
        title: "ETS2 / ATS のインストールフォルダを選択",
      });
      if (!selected || Array.isArray(selected)) return;
      setIsRepairingPlugin(true);
      const rep = await invoke<SystemDiagnosticsReport>(
        "install_plugin_to_directory",
        { dirPath: selected }
      );
      setDiagnosticsReport(rep);
      playDtsChime("confirm", voiceEnabledRef.current);
      await message("テレメトリプラグイン (DLL / INI) の配置が完了しました。", {
        title: "プラグイン配置完了",
        kind: "info",
      });
    } catch (e) {
      await message(String(e), {
        title: "プラグイン配置エラー",
        kind: "error",
      });
    } finally {
      setIsRepairingPlugin(false);
    }
  };

  useEffect(() => {
    if (currentView === "diagnostics") {
      handleRunDiagnostics();
    }
  }, [currentView, handleRunDiagnostics]);

  const handleFlushQueue = async () => {
    try {
      await invoke<number>("flush_offline_queue");
      if (currentView === "diagnostics") {
        handleRunDiagnostics();
      }
    } catch (e) {
      console.error(e);
    }
  };

  const handleUpdateOrderStatus = async (
    orderId: string,
    action: "accept" | "complete"
  ) => {
    if (!telemetryToken) return;
    try {
      const res = await fetch(`${portalUrl}/api/desktop/dispatch`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ token: telemetryToken, orderId, action }),
      });
      if (res.ok) {
        playDtsChime("confirm", voiceEnabledRef.current);
        fetchDispatchAndEvents(telemetryToken);
      }
    } catch {
      // Ignore offline errors
    }
  };

  const handleSendQuickReply = async (
    content: string,
    quickReplyCode: string
  ) => {
    if (quickReplyCode === "BREAK_START") {
      await handleSelectWorkType("rest", "休憩中");
    }
    if (!telemetryToken) return;
    try {
      const res = await fetch(`${portalUrl}/api/desktop/messages`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          token: telemetryToken,
          content,
          messageType: quickReplyCode,
        }),
      });
      if (res.ok) {
        if (quickReplyCode !== "BREAK_START") {
          playDtsChime("confirm", voiceEnabledRef.current);
        }
        fetchOfficeMessages(telemetryToken, false);
      }
    } catch {
      // Ignore offline errors
    }
  };

  const handleToggleFeatureFlag = async (key: keyof DesktopFeatureFlags) => {
    const nextFlags = { ...featureFlags, [key]: !featureFlags[key] };
    setFeatureFlags(nextFlags);
    try {
      const cfg = await invoke<AppConfig>("get_config");
      await invoke("save_app_preferences", {
        preferences: {
          ...cfg,
          feature_flags: nextFlags,
        },
      });
      if (telemetryToken) {
        await fetch(`${portalUrl}/api/desktop/flags`, {
          method: "PUT",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ token: telemetryToken, flags: nextFlags }),
        }).catch(() => {});
      }
    } catch {
      // Ignore errors
    }
  };

  const handleSetAlarmMinutes = (minutes: number | null) => {
    if (minutes === null) {
      setAlarmTargetMs(null);
      setAlarmMinutesRemaining(null);
    } else {
      setAlarmTargetMs(Date.now() + minutes * 60 * 1000);
      setAlarmMinutesRemaining(minutes);
      playDtsChime("confirm", voiceEnabledRef.current);
    }
  };

  const unreadMessageCount = officeMessages.filter(
    (m) => m.direction === "to_vehicle" && !m.isRead
  ).length;
  const activeDispatchCount =
    dispatchOrders.filter((o) => o.status !== "completed").length +
    dispatchEvents.length;

  const handleEnterAcademyTestMode = useCallback(() => {
    if (!canUseTestMode) return;
    playDtsChime("confirm", voiceEnabledRef.current);
    isAcademyTestModeRef.current = true;
    setIsAcademyTestMode(true);
    setIsFullScreenMap(false);
    setPreviousView("settings");
    setCurrentView("academy_exam");
  }, [canUseTestMode]);

  const handleExitAcademyTestMode = useCallback(() => {
    playDtsChime("beep", voiceEnabledRef.current);
    isAcademyTestModeRef.current = false;
    setIsAcademyTestMode(false);
    setIsFullScreenMap(false);
    setCurrentView("settings");
  }, []);

  const activeTruckKey = (telemetry.truck_id || "").trim() || "default";
  const resolvedInCabProfile: InCabProfile =
    draftInCabProfile ??
    resolveInCabProfileForViewport(
      activeTruckKey,
      inCabConfig.profiles,
      viewportSize.width,
      viewportSize.height
    );

  const hideNativeOverlayForDx11 = Boolean(
    isDesktopTauri &&
      inCabConfig.enabled &&
      (inCabConfig.hide_overlay_when_dx11_nav_active ?? true) &&
      inCabRuntime.dx11NavDisplaying &&
      !inCabRuntime.interactionMode &&
      !inCabRuntime.placementMode
  );

  useEffect(() => {
    if (!isDesktopTauri) return;
    if (inCabConfig.enabled && !hideNativeOverlayForDx11) {
      const dpr = typeof window !== "undefined" ? window.devicePixelRatio || 1 : 1;
      invoke("set_in_game_capture_crop", {
        x: Math.round(resolvedInCabProfile.x * dpr),
        y: Math.round(resolvedInCabProfile.y * dpr),
        width: Math.round(resolvedInCabProfile.width * dpr),
        height: Math.round(resolvedInCabProfile.height * dpr),
      }).catch(() => {});
    } else {
      invoke("set_in_game_capture_crop", {
        x: null,
        y: null,
        width: null,
        height: null,
      }).catch(() => {});
    }
  }, [
    isDesktopTauri,
    inCabConfig.enabled,
    hideNativeOverlayForDx11,
    resolvedInCabProfile.x,
    resolvedInCabProfile.y,
    resolvedInCabProfile.width,
    resolvedInCabProfile.height,
  ]);

  const effectivePowerState = isDesktopTauri
    ? powerMachineState.state
    : companionPowerState;
  const effectiveShutdownCountdown = isDesktopTauri
    ? powerMachineState.shutdownRemainingSec
    : null;

  const shouldRenderInCabCard = Boolean(
    isDesktopTauri &&
      inCabConfig.enabled &&
      !hideNativeOverlayForDx11 &&
      (inCabRuntime.gameDetected ||
        inCabRuntime.placementMode ||
        inCabRuntime.interactionMode) &&
      viewportSize.width >= 1024 &&
      viewportSize.height >= 640
  );

  const showChrome =
    currentView !== "splash" &&
    !isFullScreenMap &&
    !((isTraineeOnly || isAcademyTestMode) && currentView === "academy_exam");
  const isDrivingMoving =
    currentView === "driving" && Math.abs(telemetry.speed || 0) > 1;
  const isActiveWork = currentView === "active_work";

  const handleReturnFromNav = () => {
    if (workState.status === "Idle") {
      navigateTo(loginId ? "pre_departure" : "login");
    } else {
      navigateTo("work_menu");
    }
  };

  if (!isDesktopTauri && companionPinRequired) {
    return (
      <div className="h-screen w-screen bg-[#09090b] text-white flex items-center justify-center p-4">
        <form
          onSubmit={handleCompanionPinSubmit}
          className="w-full max-w-xs rounded-2xl bg-[#18181f] border border-white/10 p-5 space-y-3"
        >
          <h1 className="text-base font-bold text-center text-white">
            ENJOYTRUCKERS デジタコ 副端末認証
          </h1>
          <p className="text-xs text-zinc-400 text-center">
            PC版設定画面に表示されている4桁のPINコードを入力してください。
          </p>
          <input
            type="password"
            inputMode="numeric"
            maxLength={4}
            value={companionPinInput}
            onChange={(e) => setCompanionPinInput(e.target.value)}
            placeholder="0000"
            className="w-full text-center text-2xl tracking-[0.4em] font-mono bg-[#0e0e12] border border-white/15 rounded-lg py-2 text-white"
          />
          {companionPinError && (
            <p className="text-xs text-red-400 text-center">{companionPinError}</p>
          )}
          <button
            type="submit"
            className="w-full py-2.5 rounded-lg bg-[#ff1155] hover:bg-[#e00e4b] font-bold text-sm"
          >
            接続する
          </button>
        </form>
      </div>
    );
  }

  return (
    <>
      {!isDesktopTauri && (
        <div className="fixed top-1 left-1 z-50 flex items-center gap-1 bg-black/70 backdrop-blur border border-white/10 rounded-full px-2 py-0.5 text-[10px] text-zinc-200 select-none">
          {companionConnected ? (
            <Wifi className="w-3 h-3 text-emerald-400" />
          ) : (
            <WifiOff className="w-3 h-3 text-amber-400" />
          )}
          <button
            type="button"
            onClick={() => setCompanionMirrorMode((v) => !v)}
            className="inline-flex items-center gap-1 px-1 hover:text-white font-bold"
            title="PCと画面を完全同期するか、別画面を独立表示するか切替"
          >
            <MonitorSmartphone className="w-3 h-3" />
            <span>{companionMirrorMode ? "ミラー同期" : "独立表示"}</span>
          </button>
          <button
            type="button"
            onClick={() => {
              const next = !companionAudioEnabled;
              setCompanionAudioEnabled(next);
              setVoiceEnabled(next);
            }}
            className="p-0.5 hover:text-white"
            title={companionAudioEnabled ? "スマホ側音声ON" : "スマホ側音声ミュート"}
          >
            {companionAudioEnabled ? (
              <Volume2 className="w-3 h-3 text-[#3ca4d4]" />
            ) : (
              <VolumeX className="w-3 h-3 text-zinc-400" />
            )}
          </button>
          <button
            type="button"
            onClick={() => {
              if (!document.fullscreenElement) {
                document.documentElement.requestFullscreen?.().catch(() => {});
              } else {
                document.exitFullscreen?.().catch(() => {});
              }
            }}
            className="p-0.5 hover:text-white"
            title="全画面表示切替"
          >
            <Maximize2 className="w-3 h-3" />
          </button>
        </div>
      )}

      {effectivePowerState === "off" && !shouldRenderInCabCard && (
        <PowerOffView
          ignitionMode={ignitionPowerMode === "electric" ? "electric" : "engine"}
          isGameConnected={isGameConnected}
          electricEnabled={Boolean(telemetry.electric_enabled)}
          engineEnabled={Boolean(telemetry.engine_enabled)}
          onManualPowerOn={() => {
            if (isDesktopTauri) {
              setManualPowerOverride(true);
              setPowerMachineState({
                state: "on",
                shutdownRemainingSec: null,
                bootRemainingMs: 0,
              });
              setCurrentView("settings");
            } else {
              postCompanionAction("set_manual_power_override", { enabled: true }).catch(
                () => {}
              );
            }
          }}
        />
      )}

      {isDesktopTauri && inCabConfig.enabled && inCabRuntime.placementMode && (
        <InCabPlacementOverlay
          profile={resolvedInCabProfile}
          truckId={telemetry.truck_id || "default"}
          placementHotkey={inCabConfig.placement_mode_hotkey || "Alt+P"}
          onChangeProfile={(next) => setDraftInCabProfile(next)}
          onSaveProfile={handleSaveInCabProfile}
          onResetProfile={() =>
            setDraftInCabProfile(
              profileToNormalized(
                scalePresetToViewport(
                  DEFAULT_DASHBOARD_NAV_PRESET,
                  activeTruckKey,
                  viewportSize.width,
                  viewportSize.height
                ),
                viewportSize.width,
                viewportSize.height
              )
            )
          }
          onClose={() => handleSetInCabPlacementMode(false)}
        />
      )}

    <DtsShell
      overlayState={overlayState}
      isSos={workState.is_sos}
      inCabEnabled={shouldRenderInCabCard}
      inCabVisible={inCabRuntime.visible}
      inCabPlacementMode={inCabRuntime.placementMode}
      inCabInteractionMode={Boolean(inCabRuntime.interactionMode)}
      inCabInteractionPinned={Boolean(inCabRuntime.interactionPinned)}
      inCabInteractHotkey={inCabConfig.interact_hotkey || "Alt+T"}
      inCabPlacementHotkey={inCabConfig.placement_mode_hotkey || "Alt+P"}
      inCabHideForDx11={hideNativeOverlayForDx11}
      inCabPoweredOff={shouldRenderInCabCard && effectivePowerState === "off"}
      inCabProfile={resolvedInCabProfile}
      telemetry={telemetry}
      shutdownCountdownSec={effectiveShutdownCountdown}
      onToggleInteractionPin={handleToggleInteractionPin}
      onOpenPlacementFromInteraction={() => handleSetInCabPlacementMode(true)}
      onExitInteraction={handleExitInteraction}
      topBar={
        showChrome ? (
          <TopStatusBar
            time={time}
            isOnline={isOnline}
            isGameConnected={isGameConnected}
            telemetry={telemetry}
            workState={workState}
            overlayState={overlayState}
            portStatus={portStatus}
            windowLocked={windowDisplayConfig.windowLocked}
            interactHotkey={inCabConfig.interact_hotkey || "Ctrl+1"}
            currentView={currentView}
            activeDestinationLabel={
              telemetry.destination_city ||
              dispatchOrders.find((o) => o.status === "in_progress")?.destinationCity ||
              null
            }
            unreadMessageCount={unreadMessageCount}
            onToggleOverlay={handleToggleOverlay}
            onExitOverlay={handleToggleOverlayMode}
            onToggleSos={handleToggleSos}
            onOpenDiagnostics={() => navigateTo("diagnostics")}
          />
        ) : null
      }
      rightSidebar={
        showChrome ? (
          <RightSidebar
            currentView={currentView}
            workState={workState}
            featureFlags={featureFlags}
            unreadMessageCount={unreadMessageCount}
            compact={currentView === "nav"}
            isCapturingDashcam={isCapturingDashcam}
            isDrivingMoving={isDrivingMoving}
            isActiveWork={isActiveWork}
            onNavigate={navigateTo}
            onCycleRoadType={handleCycleRoadType}
            onToggleLoaded={handleToggleLoaded}
            onCaptureDashcam={handleCaptureDashcam}
            onReturnFromNav={handleReturnFromNav}
            onOpenSearchFromNav={() => navigateTo("dispatch")}
          />
        ) : null
      }
      bottomBar={
        showChrome ? (
          <BottomTelemetryBar
            workState={workState}
            onFlushQueue={handleFlushQueue}
          />
        ) : null
      }
    >
      {currentView === "splash" && (
        <SplashView
          appVersion={appVersion}
          onStart={() =>
            setCurrentView(
              resolvePostSplashView({
                isTraineeOnly: isTraineeOnlyRef.current,
                isAcademyTestMode: isAcademyTestModeRef.current,
                workStatus: workStateRef.current.status,
                workType: workStateRef.current.work_type,
                isAuthenticatedDriver: Boolean(loginIdRef.current),
              })
            )
          }
        />
      )}

      {currentView === "login" && (
        <LoginView
          loginId={loginId}
          loginName={loginName}
          linkedDriverName={linkedDriverName}
          expectedEmployeeId={expectedEmployeeId}
          appVersion={appVersion}
          icLicenseEnabled={featureFlags.feat_ic_license}
          onDigit={(d) => {
            playDtsChime("beep", voiceEnabledRef.current);
            setLoginId((v) => (v.length < 8 ? v + d : v));
          }}
          onBackspace={() => {
            playDtsChime("beep", voiceEnabledRef.current);
            setLoginId((v) => v.slice(0, -1));
          }}
          onClear={() => {
            playDtsChime("beep", voiceEnabledRef.current);
            setLoginId("");
          }}
          onConfirmLogin={handleConfirmLogin}
          onIcCardFastAuth={handleIcCardFastAuth}
          onOpenBrowserAuth={openLoginBrowser}
          onOpenSettings={() => navigateTo("settings")}
        />
      )}

      {currentView === "pre_departure" && (
        <PreDepartureView
          loginId={loginId}
          loginName={loginName}
          citySyncResult={citySyncResult}
          activeDispatchCount={activeDispatchCount}
          vehicleMode={workState.vehicle_mode || "truck"}
          vehicleModeAuto={workState.vehicle_mode_auto ?? true}
          dailyInspectionDone={Boolean(workState.daily_inspection_done)}
          twoManMode={Boolean(workState.two_man_mode)}
          coDriverId={workState.co_driver_id || ""}
          coDriverName={workState.co_driver_name || ""}
          alcoholPreChecked={Boolean(workState.alcohol_pre_checked)}
          lastAlcoholMgL={workState.last_alcohol_mg_l ?? null}
          onDepart={handleDepart}
          onBackToLogin={() => navigateTo("login")}
          onNavigate={navigateTo}
          onChangeVehicleMode={handleChangeVehicleMode}
          onCompleteDailyInspection={handleCompleteDailyInspection}
          onSetCoDriver={handleSetCoDriver}
          onRecordAlcoholCheck={handleRecordAlcoholCheck}
        />
      )}

      {currentView === "driving" && (
        <DrivingView
          pattern={drivingPattern}
          loginName={loginName !== "乗務員不明" ? loginName : profileNameRef.current || "ドライバー"}
          telemetry={telemetry}
          workState={workState}
          featureFlags={featureFlags}
          hazardWarningText={hazardWarningText}
          onChangePattern={(p) => setDrivingPattern(p)}
          onSetRoadType={handleSetRoadType}
          onNavigate={navigateTo}
          onScsInputCommand={(cmd) => {
            invoke("send_scs_input_command", { command: cmd }).catch(() => {});
            playDtsChime("beep", voiceEnabledRef.current);
            scheduleAutoReturnToGame();
          }}
        />
      )}

      {currentView === "work_menu" && (
        <WorkMenuView
          canSyncCities={canSyncCities}
          vehicleMode={workState.vehicle_mode || "truck"}
          tealTheme={dtsTealTheme}
          customLabels={customWorkLabels}
          onSelectWorkType={handleSelectWorkType}
          onNavigate={navigateTo}
          onOpenDrivingPattern={(p) => {
            setDrivingPattern(p);
            navigateTo("driving");
          }}
          onToggleOverlay={handleToggleOverlayMode}
          onToggleVoice={() => handleToggleVoice(!voiceEnabled)}
          onSyncDlc={() => syncInstalledDlcs(undefined, true)}
          onSyncCities={() => handleSyncCities(true, false)}
          onFlushQueue={handleFlushQueue}
          onScsInputCommand={(cmd) => {
            invoke("send_scs_input_command", { command: cmd }).catch(() => {});
            playDtsChime("beep", voiceEnabledRef.current);
            scheduleAutoReturnToGame();
          }}
          onTriggerSos={handleToggleSos}
          onSoftResetUnit={handleSoftResetUnit}
        />
      )}

      {currentView === "active_work" && (
        <ActiveWorkView
          workState={workState}
          telemetry={telemetry}
          displayLabel={activeWorkDisplayLabel}
          vehicleMode={workState.vehicle_mode || "truck"}
          alarmMinutesRemaining={alarmMinutesRemaining}
          onSetAlarmMinutes={handleSetAlarmMinutes}
          onToggleLoaded={handleToggleLoaded}
          onFinishWork={handleFinishActiveWork}
          onOpenDrivingStatus={() => {
            setDrivingPattern("C");
            navigateTo("driving");
          }}
          onNavigate={navigateTo}
          onSpeakPhrase={(id) => playDtsPhrase(id, voiceEnabledRef.current)}
          onPlayBeep={() => playDtsChime("beep", voiceEnabledRef.current)}
          onSaveFuelEntry={handleSaveFuelEntry}
          onSaveCargoDetail={handleSaveCargoDetail}
          onRecordAlcoholCheck={handleRecordAlcoholCheck}
        />
      )}

      {currentView !== "splash" && currentView !== "login" && (
        <NavView
          portalUrl={portalUrl}
          iframeRef={iframeRef}
          isVisible={currentView === "nav"}
          telemetry={telemetry}
          featureFlags={featureFlags}
          isFullScreenMap={isFullScreenMap}
          hazardWarningText={hazardWarningText}
          activeOrder={
            dispatchOrders.find((o) => o.status === "in_progress") ||
            dispatchOrders[0] ||
            null
          }
          upcomingEvent={dispatchEvents[0] || null}
          voiceEnabled={voiceEnabled && featureFlags.feat_voice_guidance}
          onRequestToggleFullScreen={requestNavFullscreen}
          onNavigate={navigateTo}
        />
      )}

      {currentView === "dispatch" && (
        <DispatchView
          orders={dispatchOrders}
          events={dispatchEvents}
          isLoading={isLoadingDispatch}
          onRefresh={() => fetchDispatchAndEvents()}
          onUpdateOrderStatus={handleUpdateOrderStatus}
          onBack={navigateBack}
        />
      )}

      {currentView === "contact" && (
        <ContactView
          messages={officeMessages}
          isLoading={isLoadingMessages}
          onRefresh={() => fetchOfficeMessages(undefined, false)}
          onSendQuickReply={handleSendQuickReply}
          onReadAloud={(txt) => speakJapanese(txt, true)}
          onBack={navigateBack}
        />
      )}

      {currentView === "return_garage" && (
        <ReturnGarageView
          workState={workState}
          vehicleMode={workState.vehicle_mode || "truck"}
          alcoholPostChecked={Boolean(workState.alcohol_post_checked)}
          lastAlcoholMgL={workState.last_alcohol_mg_l ?? null}
          aiReviewEnabled={featureFlags.feat_ai_review}
          aiReviewText={aiReviewText}
          isRequestingAiReview={isRequestingAiReview}
          isFinishingDuty={isFinishingDuty}
          lastFinishedSummary={lastFinishedSummary}
          onConfirmReturnGarage={handleConfirmReturnGarage}
          onRequestAiReview={() => handleRequestAiReview()}
          onRecordAlcoholCheck={handleRecordAlcoholCheck}
          onBack={navigateBack}
          onNavigate={navigateTo}
        />
      )}

      {currentView === "diagnostics" && (
        <DiagnosticsView
          report={diagnosticsReport}
          updaterStatus={updaterStatus}
          isRunning={isRunningDiagnostics}
          isRepairing={isRepairingPlugin}
          canSyncCities={canSyncCities}
          isSyncingDlc={isSyncingDlc}
          isSyncingCities={isSyncingCities}
          citySyncResult={citySyncResult}
          onRunDiagnostics={handleRunDiagnostics}
          onRepairPlugin={handleRepairPlugin}
          onManualInstallPlugin={handleManualInstallPlugin}
          onFlushQueue={handleFlushQueue}
          onSyncDlc={() => syncInstalledDlcs(undefined, true)}
          onSyncCities={() => handleSyncCities(true, false)}
          onBack={navigateBack}
        />
      )}

      {currentView === "settings" && (
        <SettingsView
          smartAutoMode={workState.is_smart_auto_mode}
          voiceEnabled={voiceEnabled}
          voiceCabDspEnabled={voiceCabDsp}
          drivingPattern={drivingPattern}
          dtsTealTheme={dtsTealTheme}
          onToggleTealTheme={async () => {
            const next = !dtsTealTheme;
            setDtsTealTheme(next);
            try {
              const cfg = await invoke<AppConfig>("get_config");
              await invoke("save_app_preferences", {
                preferences: { ...cfg, dts_teal_theme: next },
              });
            } catch {
              // ignore
            }
          }}
          mapPlayerVisibility={mapPlayerVisibility}
          onChangeMapPlayerVisibility={async (next) => {
            setMapPlayerVisibility(next);
            mapPlayerVisibilityRef.current = next;
            try {
              const cfg = await invoke<AppConfig>("get_config");
              await invoke("save_app_preferences", {
                preferences: { ...cfg, map_player_visibility: next },
              });
            } catch {
              // ignore
            }
          }}
          overlayState={overlayState}
          companionInfo={companionInfo}
          featureFlags={featureFlags}
          canUseTestMode={canUseTestMode}
          canExtractEarthMap={canExtractEarthMap}
          telemetryToken={telemetryToken}
          portalUrl={portalUrl}
          portStatus={portStatus}
          inCabConfig={inCabConfig}
          inCabRuntime={inCabRuntime}
          gameDisplayModes={gameDisplayModes}
          windowDisplayConfig={windowDisplayConfig}
          monitors={monitors}
          ignitionPowerMode={ignitionPowerMode}
          ignitionOffBehavior={ignitionOffBehavior}
          ignitionShutdownDelaySec={ignitionShutdownDelaySec}
          isGameConnected={isGameConnected}
          electricEnabled={Boolean(telemetry.electric_enabled)}
          engineEnabled={Boolean(telemetry.engine_enabled)}
          manualPowerOverride={manualPowerOverride}
          onResumeAutoIgnition={() => {
            setManualPowerOverride(false);
            ignitionRef.current = { ...ignitionRef.current, manualOverride: false };
            setCurrentView(workState.status === "Idle" ? "pre_departure" : "driving");
          }}
          onTestVoicePhrase={(id) => {
            void unlockVoiceAudio().then(() => {
              void playDtsPhrase(id, true, { interrupt: true });
            });
          }}
          inGameStatus={inGameStatus}
          inGameNavEmbedEnabled={inGameNavEmbedEnabled}
          onToggleInGameNavEmbed={(enabled) => setInGameNavEmbedEnabled(enabled)}
          pluginDx11Enabled={pluginDx11Enabled}
          pluginDx11Saving={pluginDx11Saving}
          pluginDx11Notice={pluginDx11Notice}
          onTogglePluginDx11={async (enabled) => {
            setPluginDx11Saving(true);
            setPluginDx11Notice(null);
            try {
              const saved = await invoke<boolean>("set_plugin_dx11_enabled", { enabled });
              setPluginDx11Enabled(Boolean(saved));
              setPluginDx11Notice(
                saved
                  ? "ゲーム内 DX11 描画フックを ON に保存しました（次回ゲーム起動時から反映）。"
                  : "ゲーム内 DX11 描画フックを OFF に保存しました（次回ゲーム起動時から反映）。"
              );
              const st = await invoke<InGameRenderStatus>("get_in_game_render_status").catch(
                () => null
              );
              if (st) setInGameStatus(st);
            } catch (err) {
              setPluginDx11Notice(
                `設定の保存に失敗しました: ${err instanceof Error ? err.message : String(err)}`
              );
            } finally {
              setPluginDx11Saving(false);
            }
          }}
          onCycleInGameNavTarget={() => {
            invoke<InGameRenderStatus>("cycle_in_game_nav_target")
              .then((st) => setInGameStatus(st))
              .catch(() => {});
          }}
          onResetInGameExtraScreen={() => {
            invoke<InGameRenderStatus>("reset_in_game_extra_screen")
              .then((st) => setInGameStatus(st))
              .catch(() => {});
          }}
          onEnterAcademyTestMode={handleEnterAcademyTestMode}
          onToggleSmartAuto={(enabled) => {
            invoke<WorkState>("set_smart_auto_mode", { enabled })
              .then((ws) => setWorkState(ws))
              .catch(() => {});
          }}
          onToggleVoice={handleToggleVoice}
          onToggleVoiceCabDsp={handleToggleVoiceCabDsp}
          onChangeDrivingPattern={async (p) => {
            setDrivingPattern(p);
            try {
              const cfg = await invoke<AppConfig>("get_config");
              await invoke("save_app_preferences", {
                preferences: { ...cfg, driving_view_pattern: p },
              });
            } catch {
              // Ignore
            }
          }}
          onUpdateOverlay={handleUpdateOverlay}
          onUpdateOverlayOpacity={handleUpdateOverlayOpacity}
          onToggleCompanion={async (enabled) => {
            try {
              const ci = await invoke<CompanionInfo>(
                "set_lan_companion_enabled",
                { enabled }
              );
              setCompanionInfo(ci);
              const cfg = await invoke<AppConfig>("get_config");
              await invoke("save_app_preferences", {
                preferences: { ...cfg, lan_companion_enabled: enabled },
              });
            } catch (e) {
              console.error(e);
            }
          }}
          onToggleCompanionPin={handleToggleCompanionPin}
          onRebindTelemetryPort={handleRebindTelemetryPort}
          onUpdateInCabConfig={handleUpdateInCabConfig}
          onOpenInCabPlacement={() => handleSetInCabPlacementMode(true)}
          onRefreshMonitors={handleRefreshMonitors}
          onUpdateWindowDisplay={handleUpdateWindowDisplay}
          onSaveWindowPreset={handleSaveWindowPreset}
          onApplyWindowPreset={handleApplyWindowPreset}
          onDeleteWindowPreset={handleDeleteWindowPreset}
          onResetWindowNormal={handleResetWindowNormal}
          onChangeIgnitionSettings={handleChangeIgnitionSettings}
          onToggleFeatureFlag={handleToggleFeatureFlag}
          onBack={navigateBack}
        />
      )}

      {currentView === "academy_exam" && (
        <AcademyExamView
          portalUrl={portalUrl}
          telemetryToken={telemetryToken}
          telemetry={telemetry}
          isGameConnected={isGameConnected}
          isTraineeOnly={isTraineeOnly || isAcademyTestMode}
          isTestMode={isAcademyTestMode}
          driverName={
            loginName !== "乗務員不明"
              ? loginName
              : profileNameRef.current || "研修生"
          }
          traineeId={traineeId || expectedEmployeeId}
          onOpenDiagnostics={() => navigateTo("diagnostics")}
          onSwitchAccount={openLoginBrowser}
          onExitTestMode={
            isAcademyTestMode ? handleExitAcademyTestMode : undefined
          }
          onOverlayChange={(next) => setOverlayState(next)}
          onBack={navigateBack}
        />
      )}

      {/* Location-linked Smart Work Proposal Modal */}
      <GreenModal
        open={Boolean(modalProposal?.open)}
        title={modalProposal?.title || "通知"}
        message={modalProposal?.message || ""}
        subMessage={modalProposal?.subMessage}
        autoConfirmSeconds={modalProposal?.countdown}
        onConfirm={() => {
          if (modalProposal) {
            const wt = modalProposal.workType;
            setModalProposal(null);
            handleSelectWorkType(wt, "");
          }
        }}
        onCancel={() => setModalProposal(null)}
      />

      {/* Nav Fullscreen Confirmation Modal (#70: 234104.png) */}
      <GreenModal
        open={navFullscreenConfirm}
        title="通知"
        message="ナビを全画面表示しますか？"
        cancelLabel="取消"
        confirmLabel="確認"
        onConfirm={confirmEnterFullscreenMap}
        onCancel={() => setNavFullscreenConfirm(false)}
      />

      {/* Nav Fullscreen Return Hint (#71: 234113.png) */}
      <GreenModal
        open={navFullscreenHint}
        title="通知"
        message="ーボタン長押しで戻ります"
        hideButtons
        onConfirm={() => setNavFullscreenHint(false)}
        onCancel={() => setNavFullscreenHint(false)}
      />

      {/* Wait / Rest Alarm Trigger Modal (#60: 233844.png) */}
      <GreenModal
        open={alarmTriggeredModal}
        title="待機中アラーム。"
        message="時間になりました。"
        confirmLabel="確定"
        singleConfirm
        onConfirm={() => setAlarmTriggeredModal(false)}
        onCancel={() => setAlarmTriggeredModal(false)}
      />
    </DtsShell>
    </>
  );
}

export default App;
