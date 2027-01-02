use aes_gcm::{
    aead::{Aead, AeadCore, KeyInit, OsRng},
    Aes256Gcm, Key, Nonce,
};
use base64::{engine::general_purpose::STANDARD as b64, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;

pub const PORTAL_BASE_URL: &str = "https://portal.truckers.jp";

fn default_true() -> bool {
    true
}

fn default_driving_pattern() -> String {
    "A".to_string()
}

fn default_overlay_opacity() -> f64 {
    0.92
}

fn default_telemetry_port() -> u16 {
    3001
}

fn default_companion_port() -> u16 {
    3002
}

fn default_in_cab_toggle_hotkey() -> String {
    "Alt+H".to_string()
}

fn default_in_cab_placement_hotkey() -> String {
    "Alt+P".to_string()
}

fn default_in_cab_interact_hotkey() -> String {
    "Alt+T".to_string()
}

fn default_in_cab_cycle_nav_hotkey() -> String {
    "Alt+N".to_string()
}

fn default_in_cab_hotkey_schema_version() -> u8 {
    2
}

fn default_in_cab_width() -> f64 {
    420.0
}

fn default_in_cab_height() -> f64 {
    252.0
}

fn default_perspective_px() -> f64 {
    900.0
}

fn default_cabin_shake_strength() -> f64 {
    0.35
}

fn default_ignition_power_mode() -> String {
    "always_on".to_string()
}

fn default_ignition_off_behavior() -> String {
    "blackout".to_string()
}

fn default_ignition_shutdown_delay_sec() -> u16 {
    5
}

fn default_update_channel() -> String {
    "public".to_string()
}

fn default_auto_update_mode() -> String {
    "auto".to_string()
}

fn default_map_player_visibility() -> String {
    "auto".to_string()
}

fn default_error_log_level() -> String {
    "off".to_string()
}

fn default_error_log_upload_mode() -> String {
    "manual".to_string()
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct ErrorLogConfig {
    #[serde(default = "default_error_log_level")]
    pub level: String,
    #[serde(default = "default_error_log_upload_mode")]
    pub upload_mode: String,
    #[serde(default = "default_true")]
    pub include_game_log: bool,
    #[serde(default = "default_true")]
    pub include_game_crash: bool,
    #[serde(default = "default_true")]
    pub include_dx11_log: bool,
    #[serde(default = "default_true")]
    pub include_app_log: bool,
    #[serde(default)]
    pub last_sent_hash: Option<String>,
    #[serde(default)]
    pub last_sent_unix: Option<u64>,
}

impl Default for ErrorLogConfig {
    fn default() -> Self {
        Self {
            level: default_error_log_level(),
            upload_mode: default_error_log_upload_mode(),
            include_game_log: true,
            include_game_crash: true,
            include_dx11_log: true,
            include_app_log: true,
            last_sent_hash: None,
            last_sent_unix: None,
        }
    }
}

pub fn normalize_update_channel(raw: &str) -> String {
    if raw.trim().eq_ignore_ascii_case("dev") {
        "dev".to_string()
    } else {
        "public".to_string()
    }
}

pub fn normalize_auto_update_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "notify_only" | "notify" => "notify_only".to_string(),
        "off" | "disabled" | "manual" => "off".to_string(),
        _ => "auto".to_string(),
    }
}

pub fn normalize_map_player_visibility(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "vtc_only" | "vtc" => "vtc_only".to_string(),
        "hidden" | "off" | "none" => "hidden".to_string(),
        _ => "auto".to_string(),
    }
}

pub fn normalize_error_log_level(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "basic" | "standard" => "basic".to_string(),
        "detailed" | "full" => "detailed".to_string(),
        _ => "off".to_string(),
    }
}

pub fn normalize_error_log_upload_mode(raw: &str) -> String {
    if raw.trim().eq_ignore_ascii_case("auto") {
        "auto".to_string()
    } else {
        "manual".to_string()
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub struct InCabProfile {
    pub truck_id: String,
    pub x: f64,
    pub y: f64,
    #[serde(default = "default_in_cab_width")]
    pub width: f64,
    #[serde(default = "default_in_cab_height")]
    pub height: f64,
    #[serde(default)]
    pub rel_x: Option<f64>,
    #[serde(default)]
    pub rel_y: Option<f64>,
    #[serde(default)]
    pub rel_w: Option<f64>,
    #[serde(default)]
    pub rel_h: Option<f64>,
    pub tilt_x_deg: f64,
    pub tilt_y_deg: f64,
    pub rotate_z_deg: f64,
    #[serde(default = "default_perspective_px")]
    pub perspective_px: f64,
    pub corner_offsets: Option<[[f64; 2]; 4]>,
    #[serde(default = "default_overlay_opacity")]
    pub opacity: f64,
    #[serde(default)]
    pub bezel_enabled: bool,
    #[serde(default = "default_true")]
    pub dimmer_enabled: bool,
    #[serde(default = "default_cabin_shake_strength")]
    pub cabin_shake_strength: f64,
    #[serde(default)]
    pub hide_on_pause: bool,
}

impl Default for InCabProfile {
    fn default() -> Self {
        Self {
            truck_id: "default".to_string(),
            x: 1075.0,
            y: 604.0,
            width: 420.0,
            height: 252.0,
            rel_x: Some(0.56),
            rel_y: Some(0.56),
            rel_w: Some(0.22),
            rel_h: Some(0.23),
            tilt_x_deg: 4.0,
            tilt_y_deg: -10.0,
            rotate_z_deg: 0.0,
            perspective_px: 900.0,
            corner_offsets: None,
            opacity: 0.94,
            bezel_enabled: false,
            dimmer_enabled: true,
            cabin_shake_strength: 0.35,
            hide_on_pause: true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct InCabConfig {
    pub enabled: bool,
    #[serde(default = "default_in_cab_toggle_hotkey")]
    pub toggle_visible_hotkey: String,
    #[serde(default = "default_in_cab_placement_hotkey")]
    pub placement_mode_hotkey: String,
    #[serde(default = "default_in_cab_interact_hotkey")]
    pub interact_hotkey: String,
    #[serde(default = "default_in_cab_cycle_nav_hotkey")]
    pub cycle_nav_target_hotkey: String,
    #[serde(default = "default_true")]
    pub auto_return_to_game: bool,
    #[serde(default = "default_true")]
    pub hide_overlay_when_dx11_nav_active: bool,
    #[serde(default = "default_true")]
    pub auto_show_with_game: bool,
    #[serde(default)]
    pub hotkey_schema_version: u8,
    pub profiles: HashMap<String, InCabProfile>,
}

impl Default for InCabConfig {
    fn default() -> Self {
        let mut profiles = HashMap::new();
        profiles.insert("default".to_string(), InCabProfile::default());
        Self {
            enabled: false,
            toggle_visible_hotkey: default_in_cab_toggle_hotkey(),
            placement_mode_hotkey: default_in_cab_placement_hotkey(),
            interact_hotkey: default_in_cab_interact_hotkey(),
            cycle_nav_target_hotkey: default_in_cab_cycle_nav_hotkey(),
            auto_return_to_game: true,
            hide_overlay_when_dx11_nav_active: true,
            auto_show_with_game: true,
            hotkey_schema_version: default_in_cab_hotkey_schema_version(),
            profiles,
        }
    }
}

pub fn migrate_legacy_in_cab_hotkeys(cfg: &mut InCabConfig) -> bool {
    if cfg.hotkey_schema_version >= 2 {
        return false;
    }
    let is_legacy_trio = cfg.toggle_visible_hotkey.trim().eq_ignore_ascii_case("F8")
        && cfg.placement_mode_hotkey.trim().eq_ignore_ascii_case("F9")
        && cfg.interact_hotkey.trim().eq_ignore_ascii_case("Ctrl+1");
    if is_legacy_trio {
        cfg.toggle_visible_hotkey = default_in_cab_toggle_hotkey();
        cfg.placement_mode_hotkey = default_in_cab_placement_hotkey();
        cfg.interact_hotkey = default_in_cab_interact_hotkey();
    }
    if cfg.cycle_nav_target_hotkey.trim().is_empty() {
        cfg.cycle_nav_target_hotkey = default_in_cab_cycle_nav_hotkey();
    }
    cfg.hotkey_schema_version = 2;
    true
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WindowLayoutPreset {
    pub id: String,
    pub name: String,
    pub target_monitor_name: Option<String>,
    pub always_fullscreen: bool,
    pub window_locked: bool,
    pub borderless_fixed: bool,
    pub always_on_top: bool,
    pub bounds: Option<WindowBounds>,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowDisplayConfig {
    pub target_monitor_name: Option<String>,
    pub always_fullscreen: bool,
    pub window_locked: bool,
    pub borderless_fixed: bool,
    pub always_on_top: bool,
    pub saved_bounds: Option<WindowBounds>,
    pub layout_presets: Vec<WindowLayoutPreset>,
}

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct WheelConfigData {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub radius: f64,
    pub steerable: bool,
    pub powered: bool,
    pub liftable: bool,
}

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct TrailerData {
    pub index: usize,
    pub connected: bool,
    pub x: f64,
    pub y: f64,
    pub altitude: f64,
    pub heading: f64,
    pub pitch: f64,
    pub roll: f64,
    pub cargo_damage: f64,
    pub wear_body: f64,
    pub wear_chassis: f64,
    pub wear_wheels: f64,
    #[serde(rename = "bodyType")]
    pub body_type: String,
    #[serde(rename = "chainType")]
    pub chain_type: String,
    pub brand_id: String,
    pub brand: String,
    pub id: String,
    pub name: String,
    pub hook_pos: Option<[f64; 3]>,
    pub wheels: Vec<WheelConfigData>,
}

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct GameplayEventData {
    pub seq: u64,
    pub id: String,
    pub sim_time: f64,
    pub attributes: serde_json::Value,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum VehicleMode {
    #[default]
    Truck,
    Bus,
}

impl VehicleMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            VehicleMode::Truck => "truck",
            VehicleMode::Bus => "bus",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "bus" | "coach" => VehicleMode::Bus,
            _ => VehicleMode::Truck,
        }
    }

    pub fn ja_label(&self) -> &'static str {
        match self {
            VehicleMode::Truck => "トラック",
            VehicleMode::Bus => "バス",
        }
    }
}

pub fn detect_vehicle_mode_from_telemetry(tel: &TelemetryData) -> Option<VehicleMode> {
    let haystack = [
        tel.truck_brand_id.as_str(),
        tel.truck_id.as_str(),
        tel.truck_name.as_str(),
        tel.cargo_id.as_str(),
        tel.cargo_name.as_str(),
        tel.job_market.as_str(),
        tel.trailer_body_type.as_str(),
    ]
    .join(" ")
    .to_ascii_lowercase();

    if haystack.trim().is_empty() {
        return None;
    }

    const BUS_KEYWORDS: &[&str] = &[
        "coach",
        "bus",
        "passenger",
        "touring",
        "tourismo",
        "setra",
        "lions_coach",
        "lion's coach",
        "volvo_9700",
        "irizar",
        "neoplan",
        "travego",
        "interlink",
        "crossway",
    ];
    if BUS_KEYWORDS.iter().any(|kw| haystack.contains(kw)) {
        return Some(VehicleMode::Bus);
    }

    if !tel.truck_id.trim().is_empty()
        || !tel.truck_brand_id.trim().is_empty()
        || !tel.cargo_id.trim().is_empty()
    {
        return Some(VehicleMode::Truck);
    }

    None
}

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct TelemetryData {
    pub sdk_version: u32,
    pub token: String,
    pub game: String,
    pub server: String,

    pub paused: bool,
    pub simulation_time: f64,
    pub paused_simulation_time: f64,
    pub local_scale: f64,
    pub game_time: i64,
    pub multiplayer_time_offset: i64,
    pub rest_stop: i64,
    pub mandatory_break: i64,

    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub heading: f64,
    pub pitch: f64,
    pub roll: f64,

    // 3-axis G & acceleration from SDK 1.16
    pub accel_x: f64,
    pub accel_y: f64,
    pub accel_z: f64,
    pub g_lateral: f64,
    pub g_vertical: f64,
    pub g_longitudinal: f64,
    pub g_jerk: f64,

    // Gyro angular velocities from SDK 1.16
    pub vel_angular_x: f64,
    pub vel_angular_y: f64,
    pub vel_angular_z: f64,
    pub cabin_angular_vel_x: f64,
    pub cabin_angular_vel_y: f64,
    pub cabin_angular_vel_z: f64,

    // Cabin offset (meters) for optional in-cab shake linkage
    pub cabin_offset_x: f64,
    pub cabin_offset_y: f64,
    pub cabin_offset_z: f64,

    // Optional vehicle & peripheral sensors (4ch temp, doors, health/alcohol)
    pub temp_ch1: Option<f64>,
    pub temp_ch2: Option<f64>,
    pub temp_ch3: Option<f64>,
    pub temp_ch4: Option<f64>,
    pub door_cargo_open: bool,
    pub door_passenger_open: bool,
    pub alcohol_mg_l: Option<f64>,
    pub bp_sys: Option<u16>,
    pub bp_dia: Option<u16>,
    pub body_temp_c: Option<f64>,

    pub speed: f64,
    pub engine_rpm: f64,
    pub rpm_limit: f64,
    pub engine_gear: i32,
    pub gear: i32,
    pub cruise_control: f64,

    pub input_steering: f64,
    pub input_throttle: f64,
    pub input_brake: f64,
    pub input_clutch: f64,
    pub effective_steering: f64,
    pub effective_throttle: f64,
    pub brake: f64,
    pub effective_clutch: f64,

    pub parking_brake: bool,
    pub motor_brake: bool,
    pub retarder: f64,
    pub retarder_steps: i32,
    pub brake_air_pressure: f64,
    pub brake_air_warning: bool,
    pub brake_air_emergency: bool,
    pub brake_temperature: f64,

    pub odometer: f64,
    pub fuel: f64,
    pub fuel_capacity: f64,
    pub fuel_warning: bool,
    pub fuel_avg_consumption: f64,
    pub fuel_range: f64,
    pub adblue: f64,
    pub adblue_warning: bool,

    pub oil_pressure_warning: bool,
    pub water_temp_warning: bool,
    pub battery_voltage_warning: bool,
    pub electric_enabled: bool,
    pub engine_enabled: bool,

    pub lblinker: bool,
    pub rblinker: bool,
    pub hazard: bool,
    pub parking_light: bool,
    pub low_beam: bool,
    pub high_beam: bool,
    pub aux_front: bool,
    pub aux_roof: bool,
    pub beacon: bool,
    pub brake_light: bool,
    pub reverse_light: bool,
    pub wipers: bool,
    pub differential_lock: bool,
    pub lift_axle: bool,
    pub trailer_lift_axle: bool,
    pub wheel_offroad: bool,

    pub wear_engine: f64,
    pub wear_transmission: f64,
    pub wear_cabin: f64,
    pub wear_chassis: f64,
    pub wear_wheels: f64,

    pub nav_distance: f64,
    pub nav_time: f64,
    pub speed_limit: f64,
    pub cargo_damage: f64,

    pub trailer_connected: bool,
    pub trailer_x: f64,
    pub trailer_y: f64,
    pub trailer_z: f64,
    pub trailer_heading: f64,
    pub trailer_pitch: f64,
    pub trailer_roll: f64,
    pub trailer_body_type: String,
    pub trailer_chain_type: String,
    pub trailer_hook_pos: Option<[f64; 3]>,
    pub trailer_wheels: Vec<WheelConfigData>,
    pub trailers: Vec<TrailerData>,

    pub truck_brand_id: String,
    pub truck_brand: String,
    pub truck_id: String,
    pub truck_name: String,
    pub license_plate: String,
    pub license_plate_country: String,
    pub truck_cabin_pos: Option<[f64; 3]>,
    pub truck_head_pos: Option<[f64; 3]>,
    pub truck_hook_pos: Option<[f64; 3]>,
    pub truck_wheels: Vec<WheelConfigData>,

    pub cargo_id: String,
    pub cargo_name: String,
    pub cargo_mass: f64,
    pub source_city_id: String,
    pub source_city: String,
    pub destination_city_id: String,
    pub destination_city: String,
    pub source_company_id: String,
    pub source_company: String,
    pub destination_company_id: String,
    pub destination_company: String,
    pub planned_distance_km: u32,
    pub job_income: i64,
    pub delivery_time: i64,
    pub cargo_loaded: bool,
    pub job_market: String,
    pub is_special_job: bool,

    pub events: Vec<GameplayEventData>,
    pub timestamp: u64,

    // Auto-detected map/server/convoy/weather environment
    pub map_environment: String,
    pub is_truckersmp: bool,
    pub is_convoy: bool,
    pub convoy_session_id: Option<String>,
    pub connected_server_id: Option<u32>,
    pub connected_server_name: Option<String>,
    pub connected_server_ip: Option<String>,
    pub weather_sync: String,
    pub mounted_mods: Vec<String>,
    pub env_detection_source: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
pub enum WorkStatus {
    Idle,
    Working,
    Resting,
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum WorkType {
    Driving,
    Loading,
    Unloading,
    LoadArrive,
    UnloadArrive,
    Rest,
    Break,
    Ferry,
    Train,
    Refuel,
    Wash,
    Inspect,
    Wait,
    CargoWait,
    CargoAux,
    VehicleAux,
    OtherWork,
    BusDeadhead,
    BusPassengerWait,
    BusSightseeingWait,
    BusBoarding,
    BusGuideMeeting,
    Idle,
}

impl WorkType {
    pub fn as_str(&self) -> &'static str {
        match self {
            WorkType::Driving => "driving",
            WorkType::Loading => "loading",
            WorkType::Unloading => "unloading",
            WorkType::LoadArrive => "load_arrive",
            WorkType::UnloadArrive => "unload_arrive",
            WorkType::Rest => "rest",
            WorkType::Break => "break",
            WorkType::Ferry => "ferry",
            WorkType::Train => "train",
            WorkType::Refuel => "refuel",
            WorkType::Wash => "wash",
            WorkType::Inspect => "inspect",
            WorkType::Wait => "wait",
            WorkType::CargoWait => "cargo_wait",
            WorkType::CargoAux => "cargo_aux",
            WorkType::VehicleAux => "vehicle_aux",
            WorkType::OtherWork => "other_work",
            WorkType::BusDeadhead => "bus_deadhead",
            WorkType::BusPassengerWait => "bus_passenger_wait",
            WorkType::BusSightseeingWait => "bus_sightseeing_wait",
            WorkType::BusBoarding => "bus_boarding",
            WorkType::BusGuideMeeting => "bus_guide_meeting",
            WorkType::Idle => "idle",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "driving" | "drive" => WorkType::Driving,
            "loading" | "load" => WorkType::Loading,
            "unloading" | "unload" => WorkType::Unloading,
            "load_arrive" => WorkType::LoadArrive,
            "unload_arrive" => WorkType::UnloadArrive,
            "rest" | "resting" => WorkType::Rest,
            "break" | "sleep" => WorkType::Break,
            "ferry" => WorkType::Ferry,
            "train" => WorkType::Train,
            "refuel" | "fuel" => WorkType::Refuel,
            "wash" | "car_wash" => WorkType::Wash,
            "inspect" | "inspection" => WorkType::Inspect,
            "wait" | "waiting" => WorkType::Wait,
            "cargo_wait" => WorkType::CargoWait,
            "cargo_aux" => WorkType::CargoAux,
            "vehicle_aux" => WorkType::VehicleAux,
            "other_work" => WorkType::OtherWork,
            "bus_deadhead" | "deadhead" => WorkType::BusDeadhead,
            "bus_passenger_wait" | "passenger_wait" => WorkType::BusPassengerWait,
            "bus_sightseeing_wait" | "sightseeing_wait" => WorkType::BusSightseeingWait,
            "bus_boarding" | "boarding" => WorkType::BusBoarding,
            "bus_guide_meeting" | "guide_meeting" => WorkType::BusGuideMeeting,
            _ => WorkType::Idle,
        }
    }

    pub fn ja_label(&self) -> &'static str {
        match self {
            WorkType::Driving => "走行中",
            WorkType::Loading => "荷積中",
            WorkType::Unloading => "荷卸中",
            WorkType::LoadArrive => "積着",
            WorkType::UnloadArrive => "卸着",
            WorkType::Rest => "休憩中",
            WorkType::Break => "休憩",
            WorkType::Ferry => "フェリー",
            WorkType::Train => "鉄道移動",
            WorkType::Refuel => "給油中",
            WorkType::Wash => "洗車中",
            WorkType::Inspect => "点検中",
            WorkType::Wait => "待機中",
            WorkType::CargoWait => "荷待中",
            WorkType::CargoAux => "荷附帯",
            WorkType::VehicleAux => "自附帯",
            WorkType::OtherWork => "他作業",
            WorkType::BusDeadhead => "回送中",
            WorkType::BusPassengerWait => "乗客待機",
            WorkType::BusSightseeingWait => "観光待機",
            WorkType::BusBoarding => "乗降中",
            WorkType::BusGuideMeeting => "ガイド打合せ",
            WorkType::Idle => "業務終了",
        }
    }

    pub fn is_driving_work(&self) -> bool {
        matches!(self, WorkType::Driving | WorkType::BusDeadhead)
    }

    pub fn is_rest_like(&self) -> bool {
        matches!(
            self,
            WorkType::Rest | WorkType::Break | WorkType::Ferry | WorkType::Train
        )
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum RoadType {
    City,
    Local,
    Highway,
    Private,
}

impl RoadType {
    pub fn as_str(&self) -> &'static str {
        match self {
            RoadType::City => "city",
            RoadType::Local => "local",
            RoadType::Highway => "highway",
            RoadType::Private => "private",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "city" => RoadType::City,
            "highway" => RoadType::Highway,
            "private" => RoadType::Private,
            _ => RoadType::Local,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct WorkState {
    pub status: WorkStatus,
    pub work_type: WorkType,
    pub road_type: RoadType,
    pub is_loaded: bool,
    pub is_smart_auto_mode: bool,
    pub work_seconds: u64,
    pub rest_seconds: u64,
    pub continuous_driving_seconds: u64,
    pub total_driving_seconds: u64,
    pub current_break_seconds: u64,
    pub total_break_seconds: u64,
    pub break_bank_seconds: u64,
    #[serde(default)]
    pub active_work_elapsed_seconds: u64,
    pub max_continuous_driving_sec: u64,
    pub start_odometer: f64,
    pub max_speed: f64,
    pub is_430_warning: bool,
    pub is_430_violation: bool,
    pub violation_430_count: u32,
    // Live G & safety snapshot
    pub live_g_long: f64,
    pub live_g_lat: f64,
    pub live_g_vert: f64,
    pub max_forward_g: f64,
    pub max_brake_g: f64,
    pub max_lateral_g: f64,
    pub max_vertical_g: f64,
    pub g_score: f64,
    pub g_rank: String,
    pub harsh_accel_count: u32,
    pub harsh_brake_count: u32,
    pub harsh_corner_count: u32,
    pub high_jerk_count: u32,
    pub impact_count: u32,
    pub is_sos: bool,
    pub sos_message: String,
    pub active_session_id: String,
    pub distance_driven_km: f64,
    pub work_status_label: String,
    pub pending_queue_count: usize,
    // Vehicle mode (Truck / Coach DLC Bus) & Pre-departure / Crew state
    pub vehicle_mode: VehicleMode,
    pub vehicle_mode_auto: bool,
    pub two_man_mode: bool,
    pub co_driver_id: String,
    pub co_driver_name: String,
    pub daily_inspection_done: bool,
    pub alcohol_pre_checked: bool,
    pub alcohol_post_checked: bool,
    pub last_alcohol_mg_l: Option<f64>,
}

impl Default for WorkState {
    fn default() -> Self {
        Self {
            status: WorkStatus::Idle,
            work_type: WorkType::Idle,
            road_type: RoadType::Local,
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
            start_odometer: 0.0,
            max_speed: 0.0,
            is_430_warning: false,
            is_430_violation: false,
            violation_430_count: 0,
            live_g_long: 0.0,
            live_g_lat: 0.0,
            live_g_vert: 0.0,
            max_forward_g: 0.0,
            max_brake_g: 0.0,
            max_lateral_g: 0.0,
            max_vertical_g: 0.0,
            g_score: 100.0,
            g_rank: "S".to_string(),
            harsh_accel_count: 0,
            harsh_brake_count: 0,
            harsh_corner_count: 0,
            high_jerk_count: 0,
            impact_count: 0,
            is_sos: false,
            sos_message: String::new(),
            active_session_id: String::new(),
            distance_driven_km: 0.0,
            work_status_label: "業務終了".to_string(),
            pending_queue_count: 0,
            vehicle_mode: VehicleMode::Truck,
            vehicle_mode_auto: true,
            two_man_mode: false,
            co_driver_id: String::new(),
            co_driver_name: String::new(),
            daily_inspection_done: false,
            alcohol_pre_checked: false,
            alcohol_post_checked: false,
            last_alcohol_mg_l: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct AppConfig {
    pub telemetry_token: String,
    #[serde(default = "default_true")]
    pub smart_auto_mode: bool,
    #[serde(default = "default_driving_pattern")]
    pub driving_view_pattern: String,
    #[serde(default = "default_overlay_opacity")]
    pub overlay_opacity: f64,
    #[serde(default = "default_true")]
    pub voice_enabled: bool,
    #[serde(default)]
    pub voice_extra_cab_eq: bool,
    #[serde(default)]
    pub lan_companion_enabled: bool,
    #[serde(default = "default_telemetry_port")]
    pub preferred_telemetry_port: u16,
    #[serde(default = "default_companion_port")]
    pub preferred_companion_port: u16,
    #[serde(default)]
    pub companion_pin_enabled: bool,
    #[serde(default)]
    pub companion_pin_code: String,
    #[serde(default)]
    pub in_cab: InCabConfig,
    #[serde(default)]
    pub window_display: WindowDisplayConfig,
    #[serde(default = "default_ignition_power_mode")]
    pub ignition_power_mode: String,
    #[serde(default = "default_ignition_off_behavior")]
    pub ignition_off_behavior: String,
    #[serde(default = "default_ignition_shutdown_delay_sec")]
    pub ignition_shutdown_delay_sec: u16,
    #[serde(default)]
    pub vehicle_mode: VehicleMode,
    #[serde(default = "default_true")]
    pub vehicle_mode_auto: bool,
    #[serde(default)]
    pub auto_empty_after_unload: bool,
    #[serde(default)]
    pub hardware_frame_enabled: bool,
    #[serde(default)]
    pub six_status_widget_enabled: bool,
    #[serde(default = "default_true")]
    pub dts_teal_theme: bool,
    #[serde(default)]
    pub custom_work_labels: HashMap<String, String>,
    #[serde(default)]
    pub feature_flags: HashMap<String, bool>,
    #[serde(default)]
    pub dashcam: crate::dashcam::DashcamConfig,
    #[serde(default)]
    pub local_3d: crate::local_3d_cache::Local3dConfig,
    #[serde(default = "default_update_channel")]
    pub update_channel: String,
    #[serde(default = "default_auto_update_mode")]
    pub auto_update_mode: String,
    #[serde(default = "default_map_player_visibility")]
    pub map_player_visibility: String,
    #[serde(default)]
    pub error_log: ErrorLogConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            telemetry_token: String::new(),
            smart_auto_mode: default_true(),
            driving_view_pattern: default_driving_pattern(),
            overlay_opacity: default_overlay_opacity(),
            voice_enabled: default_true(),
            voice_extra_cab_eq: false,
            lan_companion_enabled: false,
            preferred_telemetry_port: default_telemetry_port(),
            preferred_companion_port: default_companion_port(),
            companion_pin_enabled: false,
            companion_pin_code: String::new(),
            in_cab: InCabConfig::default(),
            window_display: WindowDisplayConfig::default(),
            ignition_power_mode: default_ignition_power_mode(),
            ignition_off_behavior: default_ignition_off_behavior(),
            ignition_shutdown_delay_sec: default_ignition_shutdown_delay_sec(),
            vehicle_mode: VehicleMode::Truck,
            vehicle_mode_auto: default_true(),
            auto_empty_after_unload: false,
            hardware_frame_enabled: false,
            six_status_widget_enabled: false,
            dts_teal_theme: default_true(),
            custom_work_labels: HashMap::new(),
            feature_flags: HashMap::new(),
            dashcam: crate::dashcam::DashcamConfig::default(),
            local_3d: crate::local_3d_cache::Local3dConfig::default(),
            update_channel: default_update_channel(),
            auto_update_mode: default_auto_update_mode(),
            map_player_visibility: default_map_player_visibility(),
            error_log: ErrorLogConfig::default(),
        }
    }
}

pub fn get_config_path(app: &tauri::AppHandle) -> PathBuf {
    let mut path = match app.path().app_data_dir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("Failed to get app data directory: {}. Falling back to current directory.", e);
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
        }
    };
    let _ = fs::create_dir_all(&path);
    path.push("config.enc");
    path
}

fn get_crypto_key() -> Result<Key<Aes256Gcm>, String> {
    let hw_id = match machine_uid::get() {
        Ok(id) if !id.trim().is_empty() => id,
        Ok(_) => return Err("Machine UID is empty".to_string()),
        Err(e) => {
            eprintln!("Failed to get machine UID: {}", e);
            return Err(format!("Failed to get machine UID: {}", e));
        }
    };
    let mut hasher = Sha256::new();
    hasher.update(b"ENJOYTRUCKERS_SECURE_SALT_991823");
    hasher.update(hw_id.as_bytes());
    let result = hasher.finalize();
    Ok(*Key::<Aes256Gcm>::from_slice(&result))
}

pub fn encrypt_data(plaintext: &str) -> Result<String, String> {
    let key = get_crypto_key()?;
    let cipher = Aes256Gcm::new(&key);
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ciphertext = cipher
        .encrypt(&nonce, plaintext.as_bytes())
        .map_err(|e| format!("Encryption failed: {}", e))?;
    let mut payload = nonce.to_vec();
    payload.extend_from_slice(&ciphertext);
    Ok(b64.encode(&payload))
}

pub fn decrypt_data(encoded: &str) -> Result<String, String> {
    let payload = b64.decode(encoded).map_err(|e| e.to_string())?;
    if payload.len() < 12 {
        return Err("Payload too short".into());
    }
    let (nonce_bytes, ciphertext) = payload.split_at(12);
    let nonce = Nonce::from_slice(nonce_bytes);
    let key = get_crypto_key()?;
    let cipher = Aes256Gcm::new(&key);
    let plaintext = cipher
        .decrypt(nonce, ciphertext)
        .map_err(|e| e.to_string())?;
    String::from_utf8(plaintext).map_err(|e| e.to_string())
}

pub fn read_app_config(app: &tauri::AppHandle) -> AppConfig {
    let path = get_config_path(app);
    if let Ok(content) = fs::read_to_string(&path) {
        if let Ok(decrypted) = decrypt_data(&content) {
            return serde_json::from_str(&decrypted).unwrap_or_default();
        }
    }
    AppConfig::default()
}

pub fn write_app_config(app: &tauri::AppHandle, config: &AppConfig) -> Result<(), String> {
    let path = get_config_path(app);
    let json = serde_json::to_string(config).map_err(|e| e.to_string())?;
    let encrypted = encrypt_data(&json)?;
    fs::write(path, encrypted).map_err(|e| e.to_string())
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Converts UNIX epoch seconds to an ISO 8601 UTC string using Howard Hinnant's civil-from-days formula.
pub fn unix_secs_to_iso8601(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year, m, d, hour, minute, second
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_config_legacy_json_defaults_safely() {
        let legacy = r#"{"telemetry_token":"abc","smart_auto_mode":false,"driving_view_pattern":"B"}"#;
        let cfg: AppConfig = serde_json::from_str(legacy).expect("deserialize legacy AppConfig");
        assert_eq!(cfg.telemetry_token, "abc");
        assert!(!cfg.smart_auto_mode);
        assert_eq!(cfg.driving_view_pattern, "B");
        assert_eq!(cfg.preferred_telemetry_port, 3001);
        assert_eq!(cfg.preferred_companion_port, 3002);
        assert!(!cfg.companion_pin_enabled);
        assert_eq!(cfg.in_cab.toggle_visible_hotkey, "Alt+H");
        assert_eq!(cfg.in_cab.placement_mode_hotkey, "Alt+P");
        assert_eq!(cfg.in_cab.interact_hotkey, "Alt+T");
        assert_eq!(cfg.in_cab.cycle_nav_target_hotkey, "Alt+N");
        assert_eq!(cfg.ignition_power_mode, "always_on");
        assert_eq!(cfg.ignition_off_behavior, "blackout");
        assert_eq!(cfg.ignition_shutdown_delay_sec, 5);
        assert!(!cfg.window_display.always_fullscreen);
        assert!(!cfg.window_display.window_locked);
        assert!(!cfg.voice_extra_cab_eq);
        assert_eq!(cfg.update_channel, "public");
        assert_eq!(cfg.auto_update_mode, "auto");
        assert_eq!(cfg.map_player_visibility, "auto");
        assert_eq!(cfg.error_log.level, "off");
        assert_eq!(cfg.error_log.upload_mode, "manual");
        assert!(cfg.error_log.include_game_log);
        assert!(cfg.error_log.include_game_crash);
    }

    #[test]
    fn legacy_voice_cab_dsp_resets_to_false_on_migration() {
        let legacy = r#"{"telemetry_token":"abc","voice_cab_dsp":true}"#;
        let cfg: AppConfig = serde_json::from_str(legacy).expect("deserialize legacy EQ config");
        assert!(!cfg.voice_extra_cab_eq);
    }

    #[test]
    fn encrypt_decrypt_roundtrip_and_random_nonce() {
        if get_crypto_key().is_err() {
            // Skip roundtrip assertion in environments without a machine UID
            return;
        }
        let secret = "vtc_telemetry_token_example";
        let c1 = encrypt_data(secret).expect("encrypt_data c1");
        let c2 = encrypt_data(secret).expect("encrypt_data c2");
        assert_ne!(c1, c2, "Random nonce should produce distinct ciphertexts");
        assert_eq!(decrypt_data(&c1).expect("decrypt c1"), secret);
        assert_eq!(decrypt_data(&c2).expect("decrypt c2"), secret);
    }
}
