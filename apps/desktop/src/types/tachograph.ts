export interface TrailerData {
  index: number;
  connected: boolean;
  x: number;
  y: number;
  altitude: number;
  heading: number;
  pitch: number;
  roll: number;
  cargo_damage: number;
  wear_body: number;
  wear_chassis: number;
  wear_wheels: number;
  bodyType?: string;
  chainType?: string;
}

export interface GameplayEventData {
  seq: number;
  id: string;
  sim_time: number;
  attributes: Record<string, unknown>;
}

export type VehicleMode = "truck" | "bus";

export interface CargoDetailInput {
  cargoCode: string;
  cargoName: string;
  quantity?: number | null;
  weightTons?: number | null;
  shipperCode?: string | null;
  orderNo?: string | null;
}

export interface SafetyAlertEvent {
  kind: "speeding" | "high_rpm" | "long_idle" | "shoulder_offroad";
  severity: string;
  message: string;
  value: number;
  threshold: number;
  speedKmh: number;
  speedLimitKmh: number;
}

export interface TelemetryData {
  sdk_version: number;
  token: string;
  game: string;
  server?: string;
  paused: boolean;
  simulation_time: number;
  paused_simulation_time: number;
  local_scale: number;
  game_time: number;
  multiplayer_time_offset: number;
  rest_stop: number;
  mandatory_break: number;

  x: number;
  y: number;
  z: number;
  heading: number;
  pitch: number;
  roll: number;

  accel_x: number;
  accel_y: number;
  accel_z: number;
  g_lateral: number;
  g_vertical: number;
  g_longitudinal: number;
  g_jerk: number;

  vel_angular_x?: number;
  vel_angular_y?: number;
  vel_angular_z?: number;
  cabin_angular_vel_x?: number;
  cabin_angular_vel_y?: number;
  cabin_angular_vel_z?: number;

  cabin_offset_x?: number;
  cabin_offset_y?: number;
  cabin_offset_z?: number;

  temp_ch1?: number | null;
  temp_ch2?: number | null;
  temp_ch3?: number | null;
  temp_ch4?: number | null;
  door_cargo_open?: boolean;
  door_passenger_open?: boolean;
  alcohol_mg_l?: number | null;
  bp_sys?: number | null;
  bp_dia?: number | null;
  body_temp_c?: number | null;

  speed: number;
  engine_rpm: number;
  rpm_limit: number;
  engine_gear: number;
  gear: number;
  cruise_control: number;

  input_steering: number;
  input_throttle: number;
  input_brake: number;
  input_clutch: number;
  effective_steering: number;
  effective_throttle: number;
  brake: number;
  effective_clutch: number;

  parking_brake: boolean;
  motor_brake: boolean;
  retarder: number;
  retarder_steps: number;
  brake_air_pressure: number;
  brake_air_warning: boolean;
  brake_air_emergency: boolean;
  brake_temperature: number;

  odometer: number;
  fuel: number;
  fuel_capacity: number;
  fuel_warning: boolean;
  fuel_avg_consumption: number;
  fuel_range: number;
  adblue: number;
  adblue_warning: boolean;

  oil_pressure_warning: boolean;
  water_temp_warning: boolean;
  battery_voltage_warning: boolean;
  electric_enabled: boolean;
  engine_enabled: boolean;

  lblinker: boolean;
  rblinker: boolean;
  hazard: boolean;
  parking_light: boolean;
  low_beam: boolean;
  high_beam: boolean;
  aux_front: boolean;
  aux_roof: boolean;
  beacon: boolean;
  brake_light: boolean;
  reverse_light: boolean;
  wipers: boolean;
  differential_lock: boolean;
  lift_axle: boolean;
  trailer_lift_axle: boolean;
  wheel_offroad: boolean;

  wear_engine: number;
  wear_transmission: number;
  wear_cabin: number;
  wear_chassis: number;
  wear_wheels: number;

  nav_distance: number;
  nav_time: number;
  speed_limit: number;
  cargo_damage: number;

  trailer_connected: boolean;
  trailer_x: number;
  trailer_y: number;
  trailer_z: number;
  trailer_heading: number;
  trailer_pitch: number;
  trailer_roll: number;
  trailer_body_type: string;
  trailer_chain_type: string;
  trailers: TrailerData[];

  truck_brand_id: string;
  truck_brand: string;
  truck_id: string;
  truck_name: string;
  license_plate: string;
  license_plate_country: string;

  cargo_id: string;
  cargo_name: string;
  cargo_mass: number;
  source_city_id: string;
  source_city: string;
  destination_city_id: string;
  destination_city: string;
  source_company_id: string;
  source_company: string;
  destination_company_id: string;
  destination_company: string;
  planned_distance_km: number;
  job_income: number;
  delivery_time: number;
  cargo_loaded: boolean;
  job_market: string;
  is_special_job: boolean;

  events: GameplayEventData[];
  timestamp: number;

  map_environment?: "standard" | "truckersmp" | "promods" | "sakurajimap" | string;
  is_truckersmp?: boolean;
  is_convoy?: boolean;
  convoy_session_id?: string | null;
  connected_server_id?: number | null;
  connected_server_name?: string | null;
  connected_server_ip?: string | null;
  weather_sync?: "server" | "local" | "convoy" | "unknown" | string;
  mounted_mods?: string[];
  env_detection_source?: "sdk" | "log" | "none" | string;
}

export interface SdkNearbyPlayer {
  playerId: number;
  accountId: number;
  steamId: string;
  username: string;
  tagText: string;
  tagColor: string;
  isPatron: boolean;
  isGameModerator: boolean;
  isTeamMember: boolean;
  isManager: boolean;
  latencyMs: number;
  x: number;
  y: number;
  z: number;
  qw: number;
  qx: number;
  qy: number;
  qz: number;
  vx: number;
  vy: number;
  vz: number;
  bboxW: number;
  bboxH: number;
  bboxL: number;
  hasTrailer: boolean;
  trailerX: number;
  trailerY: number;
  trailerZ: number;
  trailerQw: number;
  trailerQx: number;
  trailerQy: number;
  trailerQz: number;
}

export type WorkStatus = "Idle" | "Working" | "Resting";
export type WorkType =
  | "driving"
  | "loading"
  | "unloading"
  | "load_arrive"
  | "unload_arrive"
  | "rest"
  | "break"
  | "ferry"
  | "train"
  | "refuel"
  | "wash"
  | "inspect"
  | "wait"
  | "cargo_wait"
  | "cargo_aux"
  | "vehicle_aux"
  | "other_work"
  | "bus_deadhead"
  | "bus_passenger_wait"
  | "bus_sightseeing_wait"
  | "bus_boarding"
  | "bus_guide_meeting"
  | "idle";
export type RoadType = "city" | "local" | "highway" | "private";

export interface WorkState {
  status: WorkStatus;
  work_type: WorkType;
  road_type: RoadType;
  is_loaded: boolean;
  is_smart_auto_mode: boolean;
  work_seconds: number;
  rest_seconds: number;
  continuous_driving_seconds: number;
  total_driving_seconds: number;
  current_break_seconds: number;
  total_break_seconds: number;
  break_bank_seconds: number;
  active_work_elapsed_seconds?: number;
  max_continuous_driving_sec: number;
  start_odometer: number;
  max_speed: number;
  is_430_warning: boolean;
  is_430_violation: boolean;
  violation_430_count: number;
  live_g_long: number;
  live_g_lat: number;
  live_g_vert: number;
  max_forward_g: number;
  max_brake_g: number;
  max_lateral_g: number;
  max_vertical_g: number;
  g_score: number;
  g_rank: string;
  harsh_accel_count: number;
  harsh_brake_count: number;
  harsh_corner_count: number;
  high_jerk_count: number;
  impact_count: number;
  is_sos: boolean;
  sos_message: string;
  active_session_id: string;
  distance_driven_km: number;
  work_status_label: string;
  pending_queue_count: number;
  vehicle_mode?: VehicleMode;
  vehicle_mode_auto?: boolean;
  two_man_mode?: boolean;
  co_driver_id?: string;
  co_driver_name?: string;
  daily_inspection_done?: boolean;
  alcohol_pre_checked?: boolean;
  alcohol_post_checked?: boolean;
  last_alcohol_mg_l?: number | null;
}

export interface DesktopFeatureFlags {
  feat_ic_license: boolean;
  feat_dispatch_orders: boolean;
  feat_office_chat: boolean;
  feat_parking_image_push: boolean;
  feat_auto_dashcam: boolean;
  feat_ai_review: boolean;
  feat_lan_companion: boolean;
  feat_scs_input: boolean;
  feat_hazard_heatmap: boolean;
  feat_emergency_sos: boolean;
  feat_voice_guidance: boolean;
  feat_overlay_mode: boolean;
}

export const DEFAULT_FEATURE_FLAGS: DesktopFeatureFlags = {
  feat_ic_license: true,
  feat_dispatch_orders: true,
  feat_office_chat: true,
  feat_parking_image_push: true,
  feat_auto_dashcam: true,
  feat_ai_review: true,
  feat_lan_companion: true,
  feat_scs_input: true,
  feat_hazard_heatmap: true,
  feat_emergency_sos: true,
  feat_voice_guidance: true,
  feat_overlay_mode: true,
};

export interface InGameRenderStatus {
  dx11HookActive: boolean;
  dx11PluginEnabled?: boolean;
  navEmbedEnabled: boolean;
  detectedRtCount: number;
  activeRtIndex: number;
  activeRtWidth: number;
  activeRtHeight: number;
  activeRtFormat?: number;
  activeRtScore?: number;
  desiredRtIndex: number;
  extraVisible: boolean;
  placementMode: boolean;
  touchMode: boolean;
  omHookHits?: number;
  navDrawCount?: number;
  framesSent?: number;
  windowMinimized?: boolean;
  overwolfDetected?: boolean;
  dx11Faulted?: boolean;
  hookDelayed?: boolean;
  detectedOverlayMask?: number;
  detectedOverlays?: string[];
  bridgeError?: string | null;
}

export interface InCabProfile {
  truck_id: string;
  x: number;
  y: number;
  width: number;
  height: number;
  rel_x?: number | null;
  rel_y?: number | null;
  rel_w?: number | null;
  rel_h?: number | null;
  tilt_x_deg: number;
  tilt_y_deg: number;
  rotate_z_deg: number;
  perspective_px: number;
  corner_offsets?: [[number, number], [number, number], [number, number], [number, number]] | null;
  opacity: number;
  bezel_enabled: boolean;
  dimmer_enabled: boolean;
  cabin_shake_strength: number;
  hide_on_pause: boolean;
}

export interface InCabConfig {
  enabled: boolean;
  toggle_visible_hotkey: string;
  placement_mode_hotkey: string;
  interact_hotkey: string;
  cycle_nav_target_hotkey?: string;
  auto_return_to_game?: boolean;
  hide_overlay_when_dx11_nav_active?: boolean;
  auto_show_with_game?: boolean;
  hotkey_schema_version?: number;
  profiles: Record<string, InCabProfile>;
}

export interface InCabRuntimeState {
  visible: boolean;
  placementMode: boolean;
  interactionMode?: boolean;
  interactionPinned?: boolean;
  gameDetected?: boolean;
  gameForeground?: boolean;
  gameRectX?: number;
  gameRectY?: number;
  gameRectWidth?: number;
  gameRectHeight?: number;
  dx11NavDisplaying?: boolean;
}

export interface GameDisplayModeInfo {
  game: string;
  configPath: string;
  fullscreenExclusive: boolean;
}

export interface WindowBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface WindowLayoutPreset {
  id: string;
  name: string;
  targetMonitorName: string | null;
  alwaysFullscreen: boolean;
  windowLocked: boolean;
  borderlessFixed: boolean;
  alwaysOnTop: boolean;
  bounds: WindowBounds | null;
}

export interface WindowDisplayConfig {
  targetMonitorName: string | null;
  alwaysFullscreen: boolean;
  windowLocked: boolean;
  borderlessFixed: boolean;
  alwaysOnTop: boolean;
  savedBounds: WindowBounds | null;
  layoutPresets: WindowLayoutPreset[];
}

export interface MonitorInfo {
  name: string;
  x: number;
  y: number;
  width: number;
  height: number;
  scaleFactor: number;
  isPrimary: boolean;
}

export interface TelemetryPortStatus {
  activePort: number;
  preferredPort: number;
  fallbackActive: boolean;
  running: boolean;
  bindError: string | null;
}

export type PeripheralKind =
  | "ic_card_reader"
  | "alcohol_checker"
  | "blood_pressure_monitor"
  | "thermometer"
  | "voice_handset"
  | "operation_pad_six_status";

export interface PeripheralDeviceInfo {
  id: string;
  kind: PeripheralKind;
  vendor: string;
  model: string;
  transport: string;
  connected: boolean;
  mode: string;
  notes: string;
}

export interface PeripheralConfig {
  preferRealHardware: Record<string, boolean>;
  alcoholWatchDir: string;
  localIcSalt: string;
  sixStatusBindings: string[];
}

export interface PeripheralTestResult {
  deviceId: string;
  kind: PeripheralKind;
  ok: boolean;
  mode: string;
  message: string;
  sampleValue?: Record<string, unknown> | null;
}

export interface AppConfig {
  telemetry_token: string;
  smart_auto_mode: boolean;
  driving_view_pattern: "A" | "B" | "C" | "D";
  overlay_opacity: number;
  voice_enabled: boolean;
  voice_extra_cab_eq?: boolean;
  lan_companion_enabled: boolean;
  preferred_telemetry_port?: number;
  preferred_companion_port?: number;
  companion_pin_enabled?: boolean;
  companion_pin_code?: string;
  in_cab?: InCabConfig;
  window_display?: WindowDisplayConfig;
  ignition_power_mode?: "always_on" | "electric" | "engine";
  ignition_off_behavior?: "blackout" | "hide_window";
  ignition_shutdown_delay_sec?: number;
  vehicle_mode?: VehicleMode;
  vehicle_mode_auto?: boolean;
  auto_empty_after_unload?: boolean;
  hardware_frame_enabled?: boolean;
  six_status_widget_enabled?: boolean;
  dts_teal_theme?: boolean;
  custom_work_labels?: Record<string, string>;
  feature_flags: Record<string, boolean>;
  update_channel?: "public" | "dev";
  auto_update_mode?: "auto" | "notify_only" | "off";
  map_player_visibility?: "auto" | "vtc_only" | "hidden";
  error_log?: ErrorLogConfig;
}

export type UpdateChannel = "public" | "dev";
export type AutoUpdateMode = "auto" | "notify_only" | "off";
export type MapPlayerVisibility = "auto" | "vtc_only" | "hidden";
export type ErrorLogLevel = "off" | "basic" | "detailed";
export type ErrorLogUploadMode = "manual" | "auto";

export interface ErrorLogConfig {
  level: ErrorLogLevel;
  upload_mode: ErrorLogUploadMode;
  include_game_log: boolean;
  include_game_crash: boolean;
  include_dx11_log: boolean;
  include_app_log: boolean;
  last_sent_hash?: string | null;
  last_sent_unix?: number | null;
}

export interface CollectedLogItem {
  name: string;
  sourceKind: string;
  byteSize: number;
  truncated: boolean;
  content: string;
}

export interface ErrorLogBundlePreview {
  level: ErrorLogLevel;
  channel: UpdateChannel;
  appVersion: string;
  osInfo: string;
  reportHash: string;
  totalBytes: number;
  files: CollectedLogItem[];
  hasCrashMarker: boolean;
}

export interface ErrorReportSendResult {
  sent: boolean;
  skippedDuplicate: boolean;
  reportHash: string;
  statusCode: number | null;
  message: string;
  sentUnix: number | null;
}

export interface OverlayState {
  enabled: boolean;
  clickThrough: boolean;
  alwaysOnTop: boolean;
  opacity: number;
}

export interface SmartWorkProposal {
  suggested_work_type: string;
  reason: string;
  auto_applied: boolean;
}

export interface SessionUploadSummary {
  session_id: string;
  flushed: number;
  remaining: number;
}

export interface DetectedGEvent {
  kind: "harsh_accel" | "harsh_brake" | "harsh_corner" | "high_jerk" | "impact";
  gForce: number;
  speedKmh: number;
  speedLimitKmh: number;
  x: number;
  y: number;
}

export interface GameDiagnosticEntry {
  game: string;
  path: string;
  dllExists: boolean;
  iniExists: boolean;
  iniTokenOk: boolean;
  iniPortOk: boolean;
}

export interface DistributionInfo {
  channel: string;
  isPackagedMsix: boolean;
  selfUpdaterEnabled: boolean;
  bundledPluginAvailable: boolean;
  bundledPluginSha256: string | null;
  appVersion: string;
}

export interface AutoUpdaterStatus {
  enabled: boolean;
  channel?: UpdateChannel;
  autoUpdateMode?: AutoUpdateMode;
  updateReadyForManualInstall?: boolean;
  phase: string;
  currentVersion: string;
  availableVersion: string | null;
  lastCheckedUnix: number | null;
  blockedReason: string | null;
  lastError: string | null;
}

export interface SystemDiagnosticsReport {
  tokenConfigured: boolean;
  portalReachable: boolean;
  pendingQueueCount: number;
  localTelemetryPort: number;
  preferredTelemetryPort?: number;
  telemetryPortFallbackActive?: boolean;
  telemetryListenerRunning?: boolean;
  telemetryBindError?: string | null;
  companionPort: number;
  companionPortFallbackActive?: boolean;
  distributionChannel?: string;
  selfUpdaterEnabled?: boolean;
  bundledPluginAvailable?: boolean;
  bundledPluginSha256?: string | null;
  lastError?: string | null;
  games: GameDiagnosticEntry[];
}

export interface CitySyncSummary {
  game: string;
  buildId: string | null;
  skipped: boolean;
  extractedCount: number;
  syncedCount: number;
}

export interface CompanionInfo {
  running: boolean;
  port: number;
  preferredPort?: number;
  fallbackActive?: boolean;
  url: string | null;
  lanIp: string | null;
  connectedClients?: number;
  pinEnabled?: boolean;
  pinCode?: string | null;
}

export interface DispatchOrderItem {
  id: string;
  title: string;
  sourceCity: string | null;
  destinationCity: string | null;
  cargoName: string | null;
  notes: string | null;
  parkingImageUrl: string | null;
  status: string;
  scheduledAt: string | null;
  createdAt: string;
}

export interface DispatchEventItem {
  id: string;
  title: string;
  departure: string | null;
  destination: string | null;
  startAt: string;
  meetupAt: string | null;
  parkingImageUrl: string | null;
  mapImageUrl: string | null;
  server: string | null;
}

export interface TachographMessageItem {
  id: string;
  direction: "to_vehicle" | "from_vehicle";
  senderName: string | null;
  content: string;
  quickReply: string | null;
  isRead: boolean;
  createdAt: string;
}

export type DtsViewId =
  | "splash"
  | "login"
  | "pre_departure"
  | "driving"
  | "work_menu"
  | "active_work"
  | "nav"
  | "dispatch"
  | "contact"
  | "return_garage"
  | "diagnostics"
  | "settings"
  | "academy_exam";

export interface AcademyEnvironmentReport {
  modsClean: boolean;
  activeModsCount: number;
  activeMods: string[];
  gameLogFound: boolean;
  gameLogPath: string | null;
  siiFound: boolean;
  siiPath: string | null;
  siiHash: string | null;
  siiMtime: number | null;
  siiFormat: string;
  completedScenarios: string[];
  scenarioStates: { scenarioId: string; state: number | null; stars: number | null }[];
  prereqBooksVerifiedLocal: boolean;
}

export interface AcademyLiveStats {
  active: boolean;
  examId: string;
  elapsedSec: number;
  sampleCount: number;
  movingSeconds: number;
  stationarySeconds: number;
  isMovingNow: boolean;
  maxSpeedKmh: number;
  gearSwitchCount: number;
  reverseSeconds: number;
  maxForwardG: number;
  maxBrakeG: number;
  maxLateralG: number;
  impactCount: number;
  startTruckDamage: number;
  currentTruckDamage: number;
  damageDelta: number;
  blinkerUsageCount: number;
  hazardUsageCount: number;
}

export interface AcademyExamStatusSubmission {
  id: string;
  examCode: string;
  attemptNumber: number;
  isTest?: boolean;
  status: string;
  statusLabel: string;
  startedAt: string;
  endedAt: string | null;
  durationSec: number;
  modsClean: boolean;
  prereqBooksVerified: boolean;
  gearSwitchCount: number;
  damageDelta: number;
  aiCheckStatus: string;
  aiVerdict: string | null;
  aiScore: number | null;
  aiCameraRulePassed: boolean | null;
  aiDrivingSummary: string | null;
  instructorRating: string | null;
  instructorComment: string | null;
  reviewedAt: string | null;
}

export interface AcademyExamStatusResponse {
  success: boolean;
  isTestMode?: boolean;
  hasApplication: boolean;
  applicationId?: string;
  eligible: boolean;
  ineligibleReason: string | null;
  hasPendingReview?: boolean;
  isWrittenPassed: boolean;
  isPracticalPassed: boolean;
  unlimitedAttempts?: boolean;
  totalAttempts: number;
  remainingAttempts: number | null;
  todayAttempts: number;
  dailyLimit: number | null;
  totalLimit: number | null;
  steamAcademy1CompletedCount: number;
  steamAcademy1Total: number;
  submissions: AcademyExamStatusSubmission[];
}

export interface RecordingQualityPreset {
  id: string;
  label: string;
  width: number;
  height: number;
  fps: number;
  videoBitrateBps: number;
  description: string;
}

export interface SystemRecordingProfile {
  cpuThreads: number;
  totalMemoryGb: number;
  recommendedPresetId: string;
  recommendationReason: string;
  presets: RecordingQualityPreset[];
  gameRunning: boolean;
  gamePid: number | null;
  gameProcessName: string | null;
}

export interface GameAudioCaptureInfo {
  active: boolean;
  pid: number;
  processName: string;
  sampleRate: number;
  channels: number;
}

export interface GameAudioPcmChunk {
  sampleRate: number;
  channels: number;
  pcm16Base64: string;
}

export interface Ets2WindowProbe {
  found: boolean;
  pid: number | null;
  processName: string | null;
  title: string | null;
  width: number;
  height: number;
  nativeSupported: boolean;
  hdrEnabled: boolean;
  sdrWhiteNits: number;
}

export interface NativeRecordingInfo {
  examId: string;
  pid: number;
  processName: string;
  windowTitle: string;
  width: number;
  height: number;
  fps: number;
  mimeType: string;
  ext: string;
  hasAudio: boolean;
  outputPath: string;
  hdrEnabled: boolean;
  sdrWhiteNits: number;
}

export type EarthDatasetId = "ets2" | "ats" | "sakurajimap";

export interface DetectedEarthSource {
  dataset: string;
  gameDir: string;
  buildId: string | null;
  scsFiles: string[];
  dlcNames: string[];
}

export interface EarthExtractProgressEvent {
  phase: string;
  current: number;
  total: number;
  percent: number;
  message: string;
}

export interface EarthSyncProgressEvent {
  phase: string;
  uploadedFiles: number;
  totalFiles: number;
  reusedFiles: number;
  uploadedBytes: number;
  totalBytes: number;
  speedMbps: number;
  etaSeconds: number;
}

export interface EarthSyncReport {
  dataset: string;
  buildId: string;
  extractedSectors: number;
  totalFiles: number;
  uploadedFiles: number;
  reusedFiles: number;
  transferredBytes: number;
  speedMbps: number;
  versionPath: string | null;
  exportedLocalDir: string | null;
}
