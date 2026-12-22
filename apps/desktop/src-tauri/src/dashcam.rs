use base64::{engine::general_purpose::STANDARD as b64, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Manager, State};

use crate::mp4_concat;
use crate::telemetry::{now_unix_ms, now_unix_secs, TelemetryData, VehicleMode, PORTAL_BASE_URL};

/// DTS-G1D3 ハードウェア上限: 最大 6 台（デジタル 200万画素 2台 11fps + HDRアナログ 4台 10fps）
pub const MAX_DTS_G1D3_CAMERAS: usize = 6;
pub const MAX_DIGITAL_CAMERAS: usize = 2;
pub const MAX_ANALOG_CAMERAS: usize = 4;
pub const CHARTER_BUS_MAX_CLOUD_CLIPS: usize = 50;
pub const CHARTER_BUS_RETENTION_DAYS: u64 = 30;
pub const TELEMETRY_SYNC_RING_CAPACITY: usize = 3_600; // 10Hz * 360s (6 minutes)
pub const LOOP_SEGMENT_DURATION_MS: u64 = 5_000;

fn default_quality_preset() -> String {
    "full_hd_11fps".to_string()
}

fn default_max_storage_gb() -> u16 {
    20
}

fn default_cpu_guard_threshold_pct() -> u8 {
    85
}

fn default_true() -> bool {
    true
}

fn default_pre_post_sec() -> u16 {
    15
}

fn default_sdxc_gb() -> u16 {
    128
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MirrorRoiRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl MirrorRoiRect {
    pub fn normalized(&self) -> Option<Self> {
        if ![self.x, self.y, self.w, self.h].iter().all(|v| v.is_finite()) {
            return None;
        }
        if self.w < 0.03 || self.h < 0.03 || self.w > 1.0 || self.h > 1.0 {
            return None;
        }
        let cx = self.x.clamp(0.0, 1.0 - self.w);
        let cy = self.y.clamp(0.0, 1.0 - self.h);
        Some(Self {
            x: (cx * 10_000.0).round() / 10_000.0,
            y: (cy * 10_000.0).round() / 10_000.0,
            w: (self.w * 10_000.0).round() / 10_000.0,
            h: (self.h * 10_000.0).round() / 10_000.0,
        })
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DashcamMirrorRoi {
    pub left: Option<MirrorRoiRect>,
    pub right: Option<MirrorRoiRect>,
}

impl DashcamMirrorRoi {
    pub fn normalized(&self) -> Self {
        Self {
            left: self.left.as_ref().and_then(|r| r.normalized()),
            right: self.right.as_ref().and_then(|r| r.normalized()),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct DashcamChannelConfig {
    pub channel: u8,  // 1..=6
    pub kind: String, // "digital" (11fps FHD) | "analog" (10fps HDR)
    pub fps: u8,      // 11 or 10
    pub label: String,
    pub mlit_1346_compliant: bool,
    pub enabled: bool,
}

impl Default for DashcamChannelConfig {
    fn default() -> Self {
        Self {
            channel: 1,
            kind: "digital".to_string(),
            fps: 11,
            label: "前方（200万画素）".to_string(),
            mlit_1346_compliant: true,
            enabled: true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct DashcamConfig {
    #[serde(default = "default_true")]
    pub suppress_on_rest: bool,
    #[serde(default = "default_true")]
    pub suppress_on_break: bool,
    #[serde(default = "default_true")]
    pub suppress_on_return: bool,
    #[serde(default = "default_pre_post_sec")]
    pub pre_event_sec: u16,
    #[serde(default = "default_pre_post_sec")]
    pub post_event_sec: u16,
    #[serde(default = "default_sdxc_gb")]
    pub sdxc_capacity_gb: u16, // legacy field
    #[serde(default = "default_quality_preset")]
    pub quality_preset: String, // "full_hd_11fps" | "hd_10fps" | "snapshot_only" | "off"
    pub storage_dir: Option<String>,
    #[serde(default = "default_max_storage_gb")]
    pub max_storage_gb: u16, // 5..=256 (local SDXC-equivalent ring)
    pub record_game_audio: bool, // default false (never uses microphone)
    #[serde(default = "default_cpu_guard_threshold_pct")]
    pub cpu_guard_threshold_pct: u8, // default 85
    #[serde(default = "default_true")]
    pub auto_upload_on_event: bool,
    pub mirror_roi: DashcamMirrorRoi,
    pub cameras: Vec<DashcamChannelConfig>,
}

pub fn default_cameras_for_mode(mode: &VehicleMode) -> Vec<DashcamChannelConfig> {
    match mode {
        VehicleMode::Bus => vec![
            DashcamChannelConfig {
                channel: 1,
                kind: "digital".to_string(),
                fps: 11,
                label: "前方（200万画素）".to_string(),
                mlit_1346_compliant: true,
                enabled: true,
            },
            DashcamChannelConfig {
                channel: 2,
                kind: "digital".to_string(),
                fps: 11,
                label: "客席全体（貸切バス告示1346号）".to_string(),
                mlit_1346_compliant: true,
                enabled: true,
            },
            DashcamChannelConfig {
                channel: 3,
                kind: "analog".to_string(),
                fps: 10,
                label: "運転席".to_string(),
                mlit_1346_compliant: false,
                enabled: false,
            },
            DashcamChannelConfig {
                channel: 4,
                kind: "analog".to_string(),
                fps: 10,
                label: "乗降ドア".to_string(),
                mlit_1346_compliant: false,
                enabled: false,
            },
            DashcamChannelConfig {
                channel: 5,
                kind: "analog".to_string(),
                fps: 10,
                label: "左後方".to_string(),
                mlit_1346_compliant: false,
                enabled: false,
            },
            DashcamChannelConfig {
                channel: 6,
                kind: "analog".to_string(),
                fps: 10,
                label: "右後方".to_string(),
                mlit_1346_compliant: false,
                enabled: false,
            },
        ],
        VehicleMode::Truck => vec![
            DashcamChannelConfig {
                channel: 1,
                kind: "digital".to_string(),
                fps: 11,
                label: "前方（200万画素）".to_string(),
                mlit_1346_compliant: true,
                enabled: true,
            },
            DashcamChannelConfig {
                channel: 2,
                kind: "digital".to_string(),
                fps: 11,
                label: "デジタル操作計器（実カメラ不使用）".to_string(),
                mlit_1346_compliant: true,
                enabled: true,
            },
            DashcamChannelConfig {
                channel: 3,
                kind: "analog".to_string(),
                fps: 10,
                label: "左ミラー（ROI切出）".to_string(),
                mlit_1346_compliant: false,
                enabled: false,
            },
            DashcamChannelConfig {
                channel: 4,
                kind: "analog".to_string(),
                fps: 10,
                label: "右ミラー（ROI切出）".to_string(),
                mlit_1346_compliant: false,
                enabled: false,
            },
            DashcamChannelConfig {
                channel: 5,
                kind: "analog".to_string(),
                fps: 10,
                label: "荷室（未接続）".to_string(),
                mlit_1346_compliant: false,
                enabled: false,
            },
            DashcamChannelConfig {
                channel: 6,
                kind: "analog".to_string(),
                fps: 10,
                label: "後方（未接続）".to_string(),
                mlit_1346_compliant: false,
                enabled: false,
            },
        ],
    }
}

impl Default for DashcamConfig {
    fn default() -> Self {
        Self {
            suppress_on_rest: true,
            suppress_on_break: true,
            suppress_on_return: true,
            pre_event_sec: 15,
            post_event_sec: 15,
            sdxc_capacity_gb: 128,
            quality_preset: default_quality_preset(),
            storage_dir: None,
            max_storage_gb: default_max_storage_gb(),
            record_game_audio: false,
            cpu_guard_threshold_pct: default_cpu_guard_threshold_pct(),
            auto_upload_on_event: true,
            mirror_roi: DashcamMirrorRoi::default(),
            cameras: default_cameras_for_mode(&VehicleMode::Truck),
        }
    }
}

pub fn preset_params(preset: &str) -> (u32, u32, u32, u32) {
    // (width_cap, height_cap, fps, bitrate_bps)
    match preset {
        "hd_10fps" => (1280, 720, 10, 2_200_000),
        "full_hd_11fps" => (1920, 1080, 11, 4_000_000),
        _ => (1920, 1080, 11, 4_000_000),
    }
}

pub fn estimate_hours_for_quota_gb(max_storage_gb: u16, preset: &str) -> f64 {
    let (_, _, _, bitrate_bps) = preset_params(preset);
    let bytes_per_hour = (bitrate_bps as f64 / 8.0) * 3600.0;
    let quota_bytes = (max_storage_gb as f64) * 1_073_741_824.0;
    if bytes_per_hour <= 0.0 {
        return 0.0;
    }
    ((quota_bytes / bytes_per_hour) * 10.0).round() / 10.0
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DashcamTelemetrySample {
    pub t_unix_ms: u64,
    pub speed_kmh: f64,
    pub limit_kmh: Option<f64>,
    pub gyro_yaw: f64,
    pub g_lat: f64,
    pub g_long: f64,
    pub g_vert: f64,
    pub lblinker: bool,
    pub rblinker: bool,
    pub hazard: bool,
    pub brake: f64,
    pub brake_light: bool,
    pub throttle: f64,
    pub steer: f64,
    pub gear: i32,
    pub rpm: f64,
    pub x: f64,
    pub z: f64,
    pub heading: f64,
    pub trailer_heading: Option<f64>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LocalLoopSegmentMeta {
    pub path: String,
    pub start_unix_ms: u64,
    pub end_unix_ms: u64,
    pub size_bytes: u64,
    pub resolution: String,
    pub fps: u32,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DashcamRuntimeMetrics {
    pub ring_active: bool,
    pub paused_reason: Option<String>,
    pub active_preset: String,
    pub degraded_by_guard: bool,
    pub cpu_usage_pct: f32,
    pub ring_segment_count: usize,
    pub ring_disk_bytes: u64,
    pub max_storage_bytes: u64,
    pub estimated_hours_capacity: f64,
    pub dropped_frames: u64,
    pub encoded_frames: u64,
    pub window_found: bool,
    pub hdr_enabled: bool,
    pub storage_dir_resolved: String,
    pub local_protected_clips: usize,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DashcamClipMeta {
    pub id: String,
    pub vehicle_mode: String,
    pub channel: u8,
    pub camera_label: String,
    pub reason: String,
    pub trigger_factor: String,
    pub duration_sec: u16,
    pub created_at_unix: u64,
    pub retain_until_unix: u64,
    pub sha256_hash: String,
    pub file_sha256: Option<String>,
    pub local_path: Option<String>,
    pub resolution: String,
    pub fps: u32,
    pub suppressed: bool,
    pub cargo_status: String,
    pub vehicle_name: Option<String>,
    pub x: Option<f64>,
    pub z: Option<f64>,
    pub telemetry_sync: Vec<DashcamTelemetrySample>,
}

/// Pure CPU guard state transition: degrades preset when high CPU persists.
pub fn evaluate_cpu_guard_step(
    current_preset: &str,
    cpu_pct: f32,
    threshold_pct: u8,
    high_cpu_streak: u8,
) -> (String, u8, bool) {
    if cpu_pct >= threshold_pct as f32 {
        let next_streak = high_cpu_streak.saturating_add(1);
        if next_streak >= 3 {
            let next_preset = match current_preset {
                "full_hd_11fps" => "hd_10fps".to_string(),
                "hd_10fps" => "snapshot_only".to_string(),
                other => other.to_string(),
            };
            let degraded = next_preset != current_preset;
            return (next_preset, 0, degraded);
        }
        return (current_preset.to_string(), next_streak, false);
    }
    (current_preset.to_string(), 0, false)
}

/// Pure LRU loop quota enforcement returning removed segments.
pub fn enforce_loop_storage_quota_list(
    queue: &mut VecDeque<LocalLoopSegmentMeta>,
    max_bytes: u64,
) -> Vec<LocalLoopSegmentMeta> {
    let mut removed = Vec::new();
    let mut total: u64 = queue.iter().map(|s| s.size_bytes).sum();
    while total > max_bytes && !queue.is_empty() {
        if let Some(old) = queue.pop_front() {
            total = total.saturating_sub(old.size_bytes);
            removed.push(old);
        }
    }
    removed
}

/// Select local loop segments overlapping [start_unix_ms, end_unix_ms].
pub fn extract_segments_for_window(
    segments: &VecDeque<LocalLoopSegmentMeta>,
    start_unix_ms: u64,
    end_unix_ms: u64,
) -> Vec<LocalLoopSegmentMeta> {
    segments
        .iter()
        .filter(|s| s.end_unix_ms >= start_unix_ms && s.start_unix_ms <= end_unix_ms)
        .cloned()
        .collect()
}

pub fn compute_file_sha256(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("Failed to read file for SHA-256: {}", e))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(hasher.finalize().iter().map(|b| format!("{:02x}", b)).collect())
}

pub fn compute_clip_tamper_hash(id: &str, channel: u8, reason: &str, created_at_unix: u64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("DTS-G1D3|{}|ch{}|{}|{}", id, channel, reason, created_at_unix));
    hasher.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn compute_evidence_bundle_hash(
    id: &str,
    file_sha256: &str,
    captured_at_unix: u64,
    driver_mode: &str,
    sample_count: usize,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!(
        "DTS-G1D3-EVIDENCE|{}|{}|{}|{}|{}",
        id, file_sha256, captured_at_unix, driver_mode, sample_count
    ));
    hasher.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn enforce_camera_limits(cameras: Vec<DashcamChannelConfig>) -> Vec<DashcamChannelConfig> {
    let mut out = Vec::new();
    let mut digital = 0usize;
    let mut analog = 0usize;
    for mut cam in cameras {
        if out.len() >= MAX_DTS_G1D3_CAMERAS {
            break;
        }
        if cam.kind == "digital" {
            if digital >= MAX_DIGITAL_CAMERAS {
                continue;
            }
            digital += 1;
            cam.fps = 11;
        } else {
            if analog >= MAX_ANALOG_CAMERAS {
                continue;
            }
            analog += 1;
            cam.kind = "analog".to_string();
            cam.fps = 10;
        }
        cam.channel = (out.len() + 1) as u8;
        out.push(cam);
    }
    out
}

pub fn push_clip_with_rotation(queue: &mut VecDeque<DashcamClipMeta>, clip: DashcamClipMeta) {
    queue.push_back(clip);
    while queue.len() > CHARTER_BUS_MAX_CLOUD_CLIPS {
        queue.pop_front();
    }
}

pub fn resolve_dashcam_storage_dir(app: &tauri::AppHandle, cfg: &DashcamConfig) -> PathBuf {
    if let Some(ref custom) = cfg.storage_dir {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    app.path()
        .app_local_data_dir()
        .or_else(|_| app.path().app_data_dir())
        .unwrap_or_else(|_| std::env::temp_dir().join("enjoytruckers"))
        .join("dashcam")
}

pub struct DashcamRingManager {
    pub config: Arc<Mutex<DashcamConfig>>,
    pub clips: Arc<Mutex<VecDeque<DashcamClipMeta>>>,
    pub telemetry_ring: Arc<Mutex<VecDeque<DashcamTelemetrySample>>>,
    pub loop_segments: Arc<Mutex<VecDeque<LocalLoopSegmentMeta>>>,
    pub metrics: Arc<Mutex<DashcamRuntimeMetrics>>,
    pub stop_flag: Arc<AtomicBool>,
    pub ring_running: Arc<AtomicBool>,
    pub last_sample_ms: Arc<AtomicU64>,
    pub dropped_frames: Arc<AtomicU64>,
    pub encoded_frames: Arc<AtomicU64>,
}

impl Default for DashcamRingManager {
    fn default() -> Self {
        Self {
            config: Arc::new(Mutex::new(DashcamConfig::default())),
            clips: Arc::new(Mutex::new(VecDeque::new())),
            telemetry_ring: Arc::new(Mutex::new(VecDeque::with_capacity(
                TELEMETRY_SYNC_RING_CAPACITY,
            ))),
            loop_segments: Arc::new(Mutex::new(VecDeque::new())),
            metrics: Arc::new(Mutex::new(DashcamRuntimeMetrics::default())),
            stop_flag: Arc::new(AtomicBool::new(false)),
            ring_running: Arc::new(AtomicBool::new(false)),
            last_sample_ms: Arc::new(AtomicU64::new(0)),
            dropped_frames: Arc::new(AtomicU64::new(0)),
            encoded_frames: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl DashcamRingManager {
    pub fn load_config_and_index(&self, app: &tauri::AppHandle, cfg: DashcamConfig) {
        let mut sanitized = cfg;
        sanitized.cameras = enforce_camera_limits(sanitized.cameras);
        sanitized.max_storage_gb = sanitized.max_storage_gb.clamp(5, 256);
        sanitized.cpu_guard_threshold_pct = sanitized.cpu_guard_threshold_pct.clamp(50, 99);
        sanitized.mirror_roi = sanitized.mirror_roi.normalized();

        let base_dir = resolve_dashcam_storage_dir(app, &sanitized);
        let index_path = base_dir.join("loop").join("index.json");
        if let Ok(raw) = fs::read_to_string(&index_path) {
            if let Ok(mut list) = serde_json::from_str::<Vec<LocalLoopSegmentMeta>>(&raw) {
                list.retain(|seg| Path::new(&seg.path).is_file());
                if let Ok(mut g) = self.loop_segments.lock() {
                    *g = VecDeque::from(list);
                }
            }
        }
        if let Ok(mut m) = self.metrics.lock() {
            m.active_preset = sanitized.quality_preset.clone();
            m.max_storage_bytes = sanitized.max_storage_gb as u64 * 1_073_741_824;
            m.estimated_hours_capacity =
                estimate_hours_for_quota_gb(sanitized.max_storage_gb, &sanitized.quality_preset);
            m.storage_dir_resolved = base_dir.to_string_lossy().to_string();
        }
        if let Ok(mut g) = self.config.lock() {
            *g = sanitized;
        }
    }

    /// 10Hz throttled telemetry push into independent ring buffer (never nests other locks).
    pub fn push_telemetry_sample(&self, tel: &TelemetryData) {
        let now_ms = now_unix_ms() as u64;
        let prev = self.last_sample_ms.load(Ordering::Relaxed);
        if now_ms.saturating_sub(prev) < 95 {
            return;
        }
        self.last_sample_ms.store(now_ms, Ordering::Relaxed);

        let sample = DashcamTelemetrySample {
            t_unix_ms: now_ms,
            speed_kmh: (tel.speed * 3.6 * 10.0).round() / 10.0,
            limit_kmh: if tel.speed_limit > 0.0 {
                Some((tel.speed_limit * 3.6 * 10.0).round() / 10.0)
            } else {
                None
            },
            gyro_yaw: (tel.vel_angular_y * 100.0).round() / 100.0,
            g_lat: (tel.g_lateral * 1000.0).round() / 1000.0,
            g_long: (tel.g_longitudinal * 1000.0).round() / 1000.0,
            g_vert: (tel.g_vertical * 1000.0).round() / 1000.0,
            lblinker: tel.lblinker,
            rblinker: tel.rblinker,
            hazard: tel.hazard,
            brake: (tel.brake.clamp(0.0, 1.0) * 100.0).round() / 100.0,
            brake_light: tel.brake_light || tel.brake > 0.05,
            throttle: (tel.effective_throttle.clamp(0.0, 1.0) * 100.0).round() / 100.0,
            steer: (tel.effective_steering.clamp(-1.0, 1.0) * 1000.0).round() / 1000.0,
            gear: tel.gear,
            rpm: tel.engine_rpm.round(),
            x: (tel.x * 10.0).round() / 10.0,
            z: (tel.z * 10.0).round() / 10.0,
            heading: (tel.heading * 1000.0).round() / 1000.0,
            trailer_heading: if tel.trailer_connected {
                Some((tel.trailer_heading * 1000.0).round() / 1000.0)
            } else {
                None
            },
        };

        if let Ok(mut q) = self.telemetry_ring.lock() {
            if q.len() >= TELEMETRY_SYNC_RING_CAPACITY {
                q.pop_front();
            }
            q.push_back(sample);
        }
    }

    pub fn snapshot_telemetry_window(
        &self,
        start_unix_ms: u64,
        end_unix_ms: u64,
    ) -> Vec<DashcamTelemetrySample> {
        self.telemetry_ring
            .lock()
            .map(|q| {
                q.iter()
                    .filter(|s| s.t_unix_ms >= start_unix_ms && s.t_unix_ms <= end_unix_ms)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn persist_loop_index(base_dir: &Path, queue: &VecDeque<LocalLoopSegmentMeta>) {
    let loop_dir = base_dir.join("loop");
    let _ = fs::create_dir_all(&loop_dir);
    let idx_path = loop_dir.join("index.json");
    if let Ok(json) = serde_json::to_string(&queue.iter().collect::<Vec<_>>()) {
        let _ = fs::write(idx_path, json);
    }
}

#[cfg(target_os = "windows")]
mod win_ring {
    use super::*;
    use crate::native_capture::{
        build_hdr_to_sdr_lut, detect_monitor_hdr_info, find_ets2_window, NativeCaptureManager,
    };
    use std::sync::mpsc;
    use sysinfo::System;
    use tauri::Manager;
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
    use windows_capture::encoder::{
        AudioSettingsBuilder, ContainerSettingsBuilder, VideoEncoder, VideoSettingsBuilder,
        VideoSettingsSubType,
    };
    use windows_capture::frame::Frame;
    use windows_capture::graphics_capture_api::InternalCaptureControl;
    use windows_capture::settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
        MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
    };

    struct FrameJob {
        ts_ticks: i64,
        width: u32,
        height: u32,
        bgra: Vec<u8>,
    }

    struct RingHandlerFlags {
        target_fps: u32,
        hdr_enabled: bool,
        hdr_lut: Vec<u8>,
        stop_flag: Arc<AtomicBool>,
        dropped_frames: Arc<AtomicU64>,
        tx: mpsc::SyncSender<FrameJob>,
    }

    struct RingCaptureHandler {
        flags: RingHandlerFlags,
        last_ticks: Option<i64>,
        scratch: Vec<u8>,
    }

    impl GraphicsCaptureApiHandler for RingCaptureHandler {
        type Flags = RingHandlerFlags;
        type Error = String;

        fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            Ok(Self {
                flags: ctx.flags,
                last_ticks: None,
                scratch: Vec::new(),
            })
        }

        fn on_frame_arrived(
            &mut self,
            frame: &mut Frame,
            capture_control: InternalCaptureControl,
        ) -> Result<(), Self::Error> {
            if self.flags.stop_flag.load(Ordering::Relaxed) {
                capture_control.stop();
                return Ok(());
            }
            let ts_ticks = frame.timestamp().map(|t| t.Duration).unwrap_or(0);
            if let Some(prev) = self.last_ticks {
                let min_interval = ((10_000_000i64 / self.flags.target_fps.max(1) as i64) * 85) / 100;
                if ts_ticks - prev < min_interval {
                    return Ok(());
                }
            }
            self.last_ticks = Some(ts_ticks);

            let width = frame.width().max(320);
            let height = frame.height().max(240);
            let Ok(mut buf) = frame.buffer() else {
                self.flags.dropped_frames.fetch_add(1, Ordering::Relaxed);
                return Ok(());
            };
            let raw = buf.as_nopadding_buffer(&mut self.scratch);
            let bgra = if self.flags.hdr_enabled && !self.flags.hdr_lut.is_empty() {
                let mut out = vec![0u8; (width as usize) * (height as usize) * 4];
                let lut = &self.flags.hdr_lut;
                for y in 0..height as usize {
                    let srow = y * (width as usize) * 8;
                    let drow = y * (width as usize) * 4;
                    for x in 0..width as usize {
                        let si = srow + x * 8;
                        let di = drow + x * 4;
                        if si + 8 <= raw.len() && di + 4 <= out.len() {
                            let r16 = u16::from_le_bytes([raw[si], raw[si + 1]]) as usize;
                            let g16 = u16::from_le_bytes([raw[si + 2], raw[si + 3]]) as usize;
                            let b16 = u16::from_le_bytes([raw[si + 4], raw[si + 5]]) as usize;
                            out[di] = lut[b16];
                            out[di + 1] = lut[g16];
                            out[di + 2] = lut[r16];
                            out[di + 3] = 255;
                        }
                    }
                }
                out
            } else {
                raw.to_vec()
            };

            // Strictly non-blocking send: drop frame instead of ever delaying game/WGC thread.
            if self
                .flags
                .tx
                .try_send(FrameJob {
                    ts_ticks,
                    width,
                    height,
                    bgra,
                })
                .is_err()
            {
                self.flags.dropped_frames.fetch_add(1, Ordering::Relaxed);
            }
            Ok(())
        }
    }

    pub fn spawn_ring_loop(app: tauri::AppHandle) {
        let mgr_state = app.state::<DashcamRingManager>();
        if mgr_state.ring_running.swap(true, Ordering::SeqCst) {
            return;
        }
        mgr_state.stop_flag.store(false, Ordering::SeqCst);

        let config_arc = Arc::clone(&mgr_state.config);
        let loop_arc = Arc::clone(&mgr_state.loop_segments);
        let metrics_arc = Arc::clone(&mgr_state.metrics);
        let stop_arc = Arc::clone(&mgr_state.stop_flag);
        let running_arc = Arc::clone(&mgr_state.ring_running);
        let dropped_arc = Arc::clone(&mgr_state.dropped_frames);
        let encoded_arc = Arc::clone(&mgr_state.encoded_frames);

        std::thread::spawn(move || {
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }

            let mut sys = System::new();
            let mut high_cpu_streak = 0u8;
            let mut active_preset = config_arc
                .lock()
                .map(|c| c.quality_preset.clone())
                .unwrap_or_else(|_| "full_hd_11fps".to_string());
            let mut degraded_by_guard = false;

            while !stop_arc.load(Ordering::Relaxed) {
                let cfg = config_arc.lock().map(|c| c.clone()).unwrap_or_default();
                let base_dir = resolve_dashcam_storage_dir(&app, &cfg);
                let _ = fs::create_dir_all(base_dir.join("loop"));
                let _ = fs::create_dir_all(base_dir.join("protected"));

                sys.refresh_cpu_usage();
                let cpu_pct = sys.global_cpu_usage();
                let (next_preset, next_streak, did_degrade) = evaluate_cpu_guard_step(
                    &active_preset,
                    cpu_pct,
                    cfg.cpu_guard_threshold_pct,
                    high_cpu_streak,
                );
                high_cpu_streak = next_streak;
                if did_degrade {
                    active_preset = next_preset;
                    degraded_by_guard = true;
                }

                // Respect academy exam native recording & preset off/snapshot_only
                let academy_busy = app
                    .state::<NativeCaptureManager>()
                    .is_recording_active();
                let paused_reason = if active_preset == "off" || active_preset == "snapshot_only" {
                    Some(format!("preset:{}", active_preset))
                } else if academy_busy {
                    Some("academy_exam_recording".to_string())
                } else {
                    None
                };

                let Some((window, _pid, _proc, _title, _w, _h)) = find_ets2_window() else {
                    if let Ok(mut m) = metrics_arc.lock() {
                        m.ring_active = true;
                        m.window_found = false;
                        m.paused_reason = Some("waiting_for_game".to_string());
                        m.active_preset = active_preset.clone();
                        m.cpu_usage_pct = cpu_pct;
                        m.degraded_by_guard = degraded_by_guard;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                };

                if let Some(reason) = paused_reason {
                    if let Ok(mut m) = metrics_arc.lock() {
                        m.ring_active = true;
                        m.window_found = true;
                        m.paused_reason = Some(reason);
                        m.active_preset = active_preset.clone();
                        m.cpu_usage_pct = cpu_pct;
                        m.degraded_by_guard = degraded_by_guard;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }

                let dev_name = window.monitor().and_then(|m| m.device_name().ok());
                let (hdr_enabled, sdr_scale) = detect_monitor_hdr_info(dev_name.as_deref());
                let hdr_lut = if hdr_enabled {
                    build_hdr_to_sdr_lut(sdr_scale)
                } else {
                    Vec::new()
                };
                let (w_cap, h_cap, target_fps, bitrate_bps) = preset_params(&active_preset);

                // Bounded channel (capacity 2) keeps RAM tight and strictly non-blocking.
                let (tx, rx) = mpsc::sync_channel::<FrameJob>(2);
                let flags = RingHandlerFlags {
                    target_fps,
                    hdr_enabled,
                    hdr_lut,
                    stop_flag: Arc::clone(&stop_arc),
                    dropped_frames: Arc::clone(&dropped_arc),
                    tx,
                };
                let settings = Settings::new(
                    window,
                    CursorCaptureSettings::WithoutCursor,
                    DrawBorderSettings::WithoutBorder,
                    SecondaryWindowSettings::Default,
                    MinimumUpdateIntervalSettings::Custom(Duration::from_micros(
                        1_000_000 / target_fps.max(1) as u64,
                    )),
                    DirtyRegionSettings::Default,
                    if hdr_enabled {
                        ColorFormat::Rgba16F
                    } else {
                        ColorFormat::Bgra8
                    },
                    flags,
                );

                let Ok(ctrl) = RingCaptureHandler::start_free_threaded(settings) else {
                    if let Ok(mut m) = metrics_arc.lock() {
                        m.paused_reason = Some("wgc_start_failed_exclusive_fullscreen".to_string());
                    }
                    std::thread::sleep(Duration::from_secs(3));
                    continue;
                };

                let mut seg_encoder: Option<VideoEncoder> = None;
                let mut seg_path: Option<PathBuf> = None;
                let mut seg_start_ms: u64 = 0;
                let mut seg_first_ticks: i64 = 0;
                let mut seg_res = format!("{}x{}", w_cap, h_cap);

                while !stop_arc.load(Ordering::Relaxed) {
                    if app.state::<NativeCaptureManager>().is_recording_active() {
                        break;
                    }
                    match rx.recv_timeout(Duration::from_millis(250)) {
                        Ok(job) => {
                            let now_ms = now_unix_ms() as u64;
                            let enc_w = (job.width.min(w_cap) + 1) & !1;
                            let enc_h = (job.height.min(h_cap) + 1) & !1;
                            if seg_encoder.is_none() {
                                let out_p = base_dir
                                    .join("loop")
                                    .join(format!("seg_{}.mp4", now_ms));
                                let enc_res = VideoEncoder::new(
                                    VideoSettingsBuilder::new(enc_w, enc_h)
                                        .sub_type(VideoSettingsSubType::H264)
                                        .bitrate(bitrate_bps)
                                        .frame_rate(target_fps),
                                    AudioSettingsBuilder::new().disabled(true),
                                    ContainerSettingsBuilder::new(),
                                    &out_p,
                                );
                                if let Ok(enc) = enc_res {
                                    seg_encoder = Some(enc);
                                    seg_path = Some(out_p);
                                    seg_start_ms = now_ms;
                                    seg_first_ticks = job.ts_ticks;
                                    seg_res = format!("{}x{}", enc_w, enc_h);
                                } else {
                                    active_preset = "snapshot_only".to_string();
                                    degraded_by_guard = true;
                                    break;
                                }
                            }

                            if let Some(ref mut enc) = seg_encoder {
                                let _ = enc.send_frame_buffer(
                                    &job.bgra,
                                    (job.ts_ticks - seg_first_ticks).max(0),
                                );
                                encoded_arc.fetch_add(1, Ordering::Relaxed);
                            }

                            if now_ms.saturating_sub(seg_start_ms) >= LOOP_SEGMENT_DURATION_MS {
                                if let Some(enc) = seg_encoder.take() {
                                    let _ = enc.finish();
                                }
                                if let Some(path) = seg_path.take() {
                                    if let Ok(md) = fs::metadata(&path) {
                                        let meta = LocalLoopSegmentMeta {
                                            path: path.to_string_lossy().to_string(),
                                            start_unix_ms: seg_start_ms,
                                            end_unix_ms: now_ms,
                                            size_bytes: md.len(),
                                            resolution: seg_res.clone(),
                                            fps: target_fps,
                                        };
                                        let max_bytes =
                                            cfg.max_storage_gb as u64 * 1_073_741_824;
                                        if let Ok(mut q) = loop_arc.lock() {
                                            q.push_back(meta);
                                            let removed =
                                                enforce_loop_storage_quota_list(&mut q, max_bytes);
                                            for r in removed {
                                                let _ = fs::remove_file(&r.path);
                                            }
                                            persist_loop_index(&base_dir, &q);
                                            if let Ok(mut m) = metrics_arc.lock() {
                                                m.ring_active = true;
                                                m.window_found = true;
                                                m.hdr_enabled = hdr_enabled;
                                                m.paused_reason = None;
                                                m.active_preset = active_preset.clone();
                                                m.ring_segment_count = q.len();
                                                m.ring_disk_bytes =
                                                    q.iter().map(|s| s.size_bytes).sum();
                                                m.max_storage_bytes = max_bytes;
                                                m.estimated_hours_capacity =
                                                    estimate_hours_for_quota_gb(
                                                        cfg.max_storage_gb,
                                                        &active_preset,
                                                    );
                                                m.dropped_frames =
                                                    dropped_arc.load(Ordering::Relaxed);
                                                m.encoded_frames =
                                                    encoded_arc.load(Ordering::Relaxed);
                                                m.storage_dir_resolved =
                                                    base_dir.to_string_lossy().to_string();
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }

                if let Some(enc) = seg_encoder.take() {
                    let _ = enc.finish();
                }
                let _ = ctrl.stop();
            }

            if let Ok(mut m) = metrics_arc.lock() {
                m.ring_active = false;
                m.paused_reason = Some("stopped".to_string());
            }
            running_arc.store(false, Ordering::SeqCst);
        });
    }
}

#[tauri::command]
pub fn get_dashcam_config(
    mode: Option<String>,
    mgr: State<'_, DashcamRingManager>,
) -> DashcamConfig {
    let mut cfg = mgr.config.lock().map(|g| g.clone()).unwrap_or_default();
    if let Some(m) = mode {
        let parsed = VehicleMode::from_str_lossy(&m);
        cfg.cameras = default_cameras_for_mode(&parsed);
    }
    cfg
}

#[tauri::command]
pub fn save_dashcam_config(
    app: tauri::AppHandle,
    config: DashcamConfig,
    mgr: State<'_, DashcamRingManager>,
) -> Result<DashcamConfig, String> {
    let mut sanitized = config;
    sanitized.cameras = enforce_camera_limits(sanitized.cameras);
    sanitized.max_storage_gb = sanitized.max_storage_gb.clamp(5, 256);
    sanitized.cpu_guard_threshold_pct = sanitized.cpu_guard_threshold_pct.clamp(50, 99);
    sanitized.mirror_roi = sanitized.mirror_roi.normalized();

    if let Ok(mut g) = mgr.config.lock() {
        *g = sanitized.clone();
    } else {
        return Err("Failed to lock dashcam config".to_string());
    }

    let mut app_cfg = crate::telemetry::read_app_config(&app);
    app_cfg.dashcam = sanitized.clone();
    let _ = crate::telemetry::write_app_config(&app, &app_cfg);

    let base_dir = resolve_dashcam_storage_dir(&app, &sanitized);
    if let Ok(mut m) = mgr.metrics.lock() {
        m.active_preset = sanitized.quality_preset.clone();
        m.max_storage_bytes = sanitized.max_storage_gb as u64 * 1_073_741_824;
        m.estimated_hours_capacity =
            estimate_hours_for_quota_gb(sanitized.max_storage_gb, &sanitized.quality_preset);
        m.storage_dir_resolved = base_dir.to_string_lossy().to_string();
    }
    Ok(sanitized)
}

#[tauri::command]
pub fn save_dashcam_mirror_roi(
    app: tauri::AppHandle,
    roi: DashcamMirrorRoi,
    mgr: State<'_, DashcamRingManager>,
) -> Result<DashcamMirrorRoi, String> {
    let normalized = roi.normalized();
    let mut cfg = mgr.config.lock().map(|g| g.clone()).unwrap_or_default();
    cfg.mirror_roi = normalized.clone();
    let _ = save_dashcam_config(app, cfg, mgr)?;
    Ok(normalized)
}

#[tauri::command]
pub fn start_dashcam_ring(
    app: tauri::AppHandle,
    mgr: State<'_, DashcamRingManager>,
) -> DashcamRuntimeMetrics {
    #[cfg(target_os = "windows")]
    {
        win_ring::spawn_ring_loop(app);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let cfg = mgr.config.lock().map(|c| c.clone()).unwrap_or_default();
        let base_dir = resolve_dashcam_storage_dir(&app, &cfg);
        if let Ok(mut m) = mgr.metrics.lock() {
            m.ring_active = false;
            m.paused_reason = Some("windows_only_capture".to_string());
            m.active_preset = cfg.quality_preset.clone();
            m.max_storage_bytes = cfg.max_storage_gb as u64 * 1_073_741_824;
            m.estimated_hours_capacity =
                estimate_hours_for_quota_gb(cfg.max_storage_gb, &cfg.quality_preset);
            m.storage_dir_resolved = base_dir.to_string_lossy().to_string();
        }
    }
    get_dashcam_runtime_metrics(mgr)
}

#[tauri::command]
pub fn stop_dashcam_ring(mgr: State<'_, DashcamRingManager>) -> DashcamRuntimeMetrics {
    mgr.stop_flag.store(true, Ordering::SeqCst);
    if let Ok(mut m) = mgr.metrics.lock() {
        m.ring_active = false;
        m.paused_reason = Some("stopped".to_string());
    }
    get_dashcam_runtime_metrics(mgr)
}

#[tauri::command]
pub fn get_dashcam_runtime_metrics(mgr: State<'_, DashcamRingManager>) -> DashcamRuntimeMetrics {
    let cfg = mgr.config.lock().map(|c| c.clone()).unwrap_or_default();
    let mut m = mgr.metrics.lock().map(|g| g.clone()).unwrap_or_default();
    if let Ok(q) = mgr.loop_segments.lock() {
        m.ring_segment_count = q.len();
        m.ring_disk_bytes = q.iter().map(|s| s.size_bytes).sum();
    }
    if let Ok(c) = mgr.clips.lock() {
        m.local_protected_clips = c.len();
    }
    m.dropped_frames = mgr.dropped_frames.load(Ordering::Relaxed);
    m.encoded_frames = mgr.encoded_frames.load(Ordering::Relaxed);
    m.max_storage_bytes = cfg.max_storage_gb as u64 * 1_073_741_824;
    m.estimated_hours_capacity =
        estimate_hours_for_quota_gb(cfg.max_storage_gb, &cfg.quality_preset);
    if m.active_preset.is_empty() {
        m.active_preset = cfg.quality_preset;
    }
    m
}

fn build_and_protect_clip(
    app: &tauri::AppHandle,
    mgr: &DashcamRingManager,
    reason: String,
    trigger_factor: String,
    channel: u8,
    vehicle_mode: &VehicleMode,
    is_loaded: bool,
    vehicle_name: Option<String>,
    start_unix_ms: u64,
    end_unix_ms: u64,
    suppressed: bool,
) -> Result<DashcamClipMeta, String> {
    let cfg = mgr.config.lock().map(|g| g.clone()).unwrap_or_default();
    let ch = channel.clamp(1, MAX_DTS_G1D3_CAMERAS as u8);
    let cams = default_cameras_for_mode(vehicle_mode);
    let cam_label = cams
        .iter()
        .find(|c| c.channel == ch)
        .map(|c| c.label.clone())
        .unwrap_or_else(|| format!("CH{}", ch));

    let now_sec = now_unix_secs();
    let id = format!("clip_{}_{}", now_sec, ch);
    let (w, h, fps, _) = preset_params(&cfg.quality_preset);
    let sync = mgr.snapshot_telemetry_window(start_unix_ms, end_unix_ms);
    let last_pt = sync.last();

    let mut local_path: Option<String> = None;
    let mut file_sha256: Option<String> = None;

    if !suppressed {
        let matched = mgr
            .loop_segments
            .lock()
            .map(|q| extract_segments_for_window(&q, start_unix_ms, end_unix_ms))
            .unwrap_or_default();
        if !matched.is_empty() {
            let paths: Vec<PathBuf> = matched.iter().map(|s| PathBuf::from(&s.path)).collect();
            let base_dir = resolve_dashcam_storage_dir(app, &cfg);
            let out_path = base_dir.join("protected").join(format!("{}.mp4", id));
            if mp4_concat::concat_mp4_segments(&paths, &out_path).is_ok() {
                if let Ok(digest) = compute_file_sha256(&out_path) {
                    file_sha256 = Some(digest);
                }
                local_path = Some(out_path.to_string_lossy().to_string());
            }
        }
    }

    let hash = match file_sha256 {
        Some(ref fsha) => compute_evidence_bundle_hash(
            &id,
            fsha,
            now_sec,
            vehicle_mode.as_str(),
            sync.len(),
        ),
        None => compute_clip_tamper_hash(&id, ch, &reason, now_sec),
    };

    let duration_sec = ((end_unix_ms.saturating_sub(start_unix_ms)) / 1000).clamp(5, 60) as u16;
    let clip = DashcamClipMeta {
        id,
        vehicle_mode: vehicle_mode.as_str().to_string(),
        channel: ch,
        camera_label: cam_label,
        reason,
        trigger_factor,
        duration_sec,
        created_at_unix: now_sec,
        retain_until_unix: now_sec + CHARTER_BUS_RETENTION_DAYS * 86_400,
        sha256_hash: hash,
        file_sha256,
        local_path,
        resolution: format!("{}x{}", w, h),
        fps,
        suppressed,
        cargo_status: if is_loaded {
            "loaded".to_string()
        } else {
            "empty".to_string()
        },
        vehicle_name,
        x: last_pt.map(|p| p.x),
        z: last_pt.map(|p| p.z),
        telemetry_sync: sync,
    };

    if !suppressed {
        let mut q = mgr.clips.lock().map_err(|e| e.to_string())?;
        push_clip_with_rotation(&mut q, clip.clone());
    }
    Ok(clip)
}

#[tauri::command]
pub fn trigger_dashcam_clip(
    app: tauri::AppHandle,
    reason: String,
    channel: Option<u8>,
    trigger_factor: Option<String>,
    mgr: State<'_, DashcamRingManager>,
    geo_mgr: State<'_, crate::geofence::GeofenceManager>,
    state: State<'_, crate::AppState>,
) -> Result<DashcamClipMeta, String> {
    let vehicle_name = state
        .telemetry
        .lock()
        .ok()
        .and_then(|t| {
            let s = format!("{} {}", t.truck_brand, t.truck_name).trim().to_string();
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        });
    let (vehicle_mode, work_type, is_loaded) = state
        .work_state
        .lock()
        .map(|w| (w.vehicle_mode.clone(), w.work_type.clone(), w.is_loaded))
        .unwrap_or((VehicleMode::Truck, crate::telemetry::WorkType::Idle, false));

    let cfg = mgr.config.lock().map(|g| g.clone()).unwrap_or_default();
    let geo_suppressed = geo_mgr
        .evaluator
        .lock()
        .map(|ev| ev.is_recording_suppressed())
        .unwrap_or(false);
    let privacy_suppressed = geo_suppressed
        || (cfg.suppress_on_rest && work_type == crate::telemetry::WorkType::Rest)
        || (cfg.suppress_on_break && work_type == crate::telemetry::WorkType::Break)
        || (cfg.suppress_on_return && work_type == crate::telemetry::WorkType::Idle);

    let now_ms = now_unix_ms() as u64;
    let total_ms = (cfg.pre_event_sec.saturating_add(cfg.post_event_sec) as u64).max(10) * 1000;
    let start_ms = now_ms.saturating_sub(total_ms);

    build_and_protect_clip(
        &app,
        &mgr,
        reason,
        trigger_factor.unwrap_or_else(|| "manual".to_string()),
        channel.unwrap_or(1),
        &vehicle_mode,
        is_loaded,
        vehicle_name,
        start_ms,
        now_ms,
        privacy_suppressed,
    )
}

#[tauri::command]
pub fn extract_dashcam_clip_for_time(
    app: tauri::AppHandle,
    target_unix_ms: u64,
    duration_sec: Option<u16>,
    reason: Option<String>,
    mgr: State<'_, DashcamRingManager>,
    state: State<'_, crate::AppState>,
) -> Result<DashcamClipMeta, String> {
    let (vehicle_mode, is_loaded) = state
        .work_state
        .lock()
        .map(|w| (w.vehicle_mode.clone(), w.is_loaded))
        .unwrap_or((VehicleMode::Truck, false));
    let dur_ms = duration_sec.unwrap_or(30).clamp(10, 60) as u64 * 1000;
    build_and_protect_clip(
        &app,
        &mgr,
        reason.unwrap_or_else(|| "時刻指定動画取得".to_string()),
        "on_demand".to_string(),
        1,
        &vehicle_mode,
        is_loaded,
        None,
        target_unix_ms,
        target_unix_ms.saturating_add(dur_ms),
        false,
    )
}

fn upload_clip_file_sync(
    token: &str,
    clip: &DashcamClipMeta,
    fetch_request_id: Option<&str>,
    mirror_roi: &DashcamMirrorRoi,
) -> Result<serde_json::Value, String> {
    let Some(ref path_str) = clip.local_path else {
        return Err("No local MP4 file available for this clip".to_string());
    };
    let bytes = fs::read(path_str).map_err(|e| format!("Failed to read clip MP4: {}", e))?;
    let file_sha256 = clip
        .file_sha256
        .clone()
        .unwrap_or_else(|| {
            let mut h = Sha256::new();
            h.update(&bytes);
            h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
        });

    let metadata = serde_json::json!({
        "cameraChannel": clip.channel,
        "cameraLabel": clip.camera_label,
        "vehicleMode": clip.vehicle_mode,
        "vehicleName": clip.vehicle_name,
        "cargoStatus": clip.cargo_status,
        "triggerReason": clip.reason,
        "triggerFactor": clip.trigger_factor,
        "durationSec": clip.duration_sec,
        "resolution": clip.resolution,
        "fps": clip.fps,
        "fileSha256": file_sha256,
        "capturedAt": crate::telemetry::unix_secs_to_iso8601(clip.created_at_unix),
        "x": clip.x,
        "z": clip.z,
        "mirrorRoi": mirror_roi,
        "telemetrySync": clip.telemetry_sync,
        "fetchRequestId": fetch_request_id,
    });

    let file_part = reqwest::blocking::multipart::Part::bytes(bytes)
        .file_name(format!("{}.mp4", clip.id))
        .mime_str("video/mp4")
        .map_err(|e| e.to_string())?;
    let form = reqwest::blocking::multipart::Form::new()
        .text("token", token.to_string())
        .text("metadata", metadata.to_string())
        .part("video", file_part);

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;

    let url = format!("{}/api/desktop/dashcam/clip", PORTAL_BASE_URL);
    let res = client.post(&url).multipart(form).send().map_err(|e| e.to_string())?;
    let status = res.status();
    let text = res.text().unwrap_or_default();
    if !status.is_success() {
        return Err(format!("Clip upload failed HTTP {}: {}", status, text));
    }
    serde_json::from_str(&text).map_err(|e| format!("Invalid upload response JSON: {}", e))
}

#[tauri::command]
pub fn upload_dashcam_clip_to_portal(
    token: String,
    clip_id: String,
    fetch_request_id: Option<String>,
    mgr: State<'_, DashcamRingManager>,
) -> Result<serde_json::Value, String> {
    if token.trim().is_empty() {
        return Err("Telemetry token required".to_string());
    }
    let clip = mgr
        .clips
        .lock()
        .ok()
        .and_then(|q| q.iter().find(|c| c.id == clip_id).cloned())
        .ok_or_else(|| "Local clip not found".to_string())?;
    let roi = mgr
        .config
        .lock()
        .map(|c| c.mirror_roi.clone())
        .unwrap_or_default();
    upload_clip_file_sync(&token, &clip, fetch_request_id.as_deref(), &roi)
}

#[tauri::command]
pub fn poll_and_fulfill_dashcam_fetch_requests(
    app: tauri::AppHandle,
    token: String,
    mgr: State<'_, DashcamRingManager>,
) -> Result<usize, String> {
    if token.trim().is_empty() {
        return Ok(0);
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let url = format!("{}/api/desktop/dashcam/fetch-requests", PORTAL_BASE_URL);
    let res = client
        .get(&url)
        .bearer_auth(token.trim())
        .send()
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Ok(0);
    }
    let body: serde_json::Value = res.json().unwrap_or_default();
    let Some(list) = body.get("requests").and_then(|v| v.as_array()) else {
        return Ok(0);
    };

    let cfg = mgr.config.lock().map(|c| c.clone()).unwrap_or_default();
    let mut fulfilled = 0usize;
    for req in list {
        let Some(req_id) = req.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let target_ms = req.get("targetUnixMs").and_then(|v| v.as_u64()).unwrap_or(0);
        let dur_sec = req.get("durationSec").and_then(|v| v.as_u64()).unwrap_or(30) as u16;
        if target_ms == 0 {
            continue;
        }
        let clip_res = build_and_protect_clip(
            &app,
            &mgr,
            "時刻指定動画取得".to_string(),
            "on_demand".to_string(),
            1,
            &VehicleMode::Truck,
            false,
            None,
            target_ms,
            target_ms.saturating_add(dur_sec as u64 * 1000),
            false,
        );
        match clip_res {
            Ok(clip) if clip.local_path.is_some() => {
                if upload_clip_file_sync(&token, &clip, Some(req_id), &cfg.mirror_roi).is_ok() {
                    fulfilled += 1;
                }
            }
            _ => {
                let _ = client
                    .patch(&url)
                    .bearer_auth(token.trim())
                    .json(&serde_json::json!({
                        "id": req_id,
                        "status": "not_found",
                        "errorMessage": "ローカル常時録画に対象時刻のセグメントが見つかりませんでした",
                    }))
                    .send();
            }
        }
    }
    Ok(fulfilled)
}

#[tauri::command]
pub fn list_local_dashcam_clips(mgr: State<'_, DashcamRingManager>) -> Vec<DashcamClipMeta> {
    mgr.clips
        .lock()
        .map(|q| q.iter().cloned().collect())
        .unwrap_or_default()
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DashcamUploadResult {
    pub screenshot_id: String,
    pub url: String,
}

#[cfg(target_os = "windows")]
fn capture_primary_screen_png(out_path: &PathBuf) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let escaped = out_path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         Add-Type -AssemblyName System.Drawing; \
         $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; \
         $bmp = New-Object System.Drawing.Bitmap($b.Width, $b.Height); \
         $g = [System.Drawing.Graphics]::FromImage($bmp); \
         $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); \
         $bmp.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); \
         $g.Dispose(); $bmp.Dispose();",
        escaped
    );

    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| format!("Failed to invoke PowerShell dashcam capture: {}", e))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).to_string();
        return Err(format!("PowerShell dashcam capture error: {}", err));
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn capture_primary_screen_png(_out_path: &PathBuf) -> Result<(), String> {
    Err("Dashcam capture is only available on Windows".to_string())
}

/// Legacy fallback screenshot command (used only when WGC ring is unavailable/snapshot_only).
#[tauri::command]
pub fn capture_dashcam_screenshot(
    app: tauri::AppHandle,
    token: String,
    reason: Option<String>,
    event_id: Option<String>,
) -> Result<DashcamUploadResult, String> {
    if token.trim().is_empty() {
        return Err("Telemetry token required".to_string());
    }

    let tmp_dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir());
    let _ = fs::create_dir_all(&tmp_dir);
    let tmp_path = tmp_dir.join(format!("dashcam_{}.png", now_unix_ms()));

    let capture_result = (|| {
        capture_primary_screen_png(&tmp_path)?;
        let read_res = fs::read(&tmp_path).map_err(|e| e.to_string());
        if let Err(e) = fs::remove_file(&tmp_path) {
            eprintln!("Failed to remove temp file {}: {}", tmp_path.display(), e);
        }
        read_res
    })();
    let png_bytes = capture_result?;

    let encoded = b64.encode(&png_bytes);
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;

    let url = format!("{}/api/desktop/dashcam", PORTAL_BASE_URL);
    let body = serde_json::json!({
        "token": token,
        "imageBase64": encoded,
        "mimeType": "image/png",
        "reason": reason,
        "eventId": event_id,
    });

    let res = client.post(&url).json(&body).send().map_err(|e| e.to_string())?;
    let status = res.status();
    let resp_text = res.text().unwrap_or_default();
    if !status.is_success() {
        return Err(format!("Dashcam upload failed with status {}: {}", status, resp_text));
    }

    let val: serde_json::Value = serde_json::from_str(&resp_text)
        .map_err(|e| format!("Failed to parse JSON response: {}", e))?;
    let screenshot_id = val
        .get("screenshotId")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing 'screenshotId' in response".to_string())?
        .to_string();
    let rel_url = val
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing 'url' in response".to_string())?
        .to_string();

    Ok(DashcamUploadResult {
        screenshot_id,
        url: rel_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_dts_g1d3_6ch_hardware_limit() {
        let mut cams = default_cameras_for_mode(&VehicleMode::Bus);
        cams.push(DashcamChannelConfig {
            channel: 7,
            kind: "digital".to_string(),
            fps: 30,
            label: "Extra D".to_string(),
            mlit_1346_compliant: false,
            enabled: true,
        });
        cams.push(DashcamChannelConfig {
            channel: 8,
            kind: "analog".to_string(),
            fps: 30,
            label: "Extra A".to_string(),
            mlit_1346_compliant: false,
            enabled: true,
        });
        let enforced = enforce_camera_limits(cams);
        assert_eq!(enforced.len(), MAX_DTS_G1D3_CAMERAS);
        assert_eq!(enforced.iter().filter(|c| c.kind == "digital").count(), 2);
        assert_eq!(enforced.iter().filter(|c| c.kind == "analog").count(), 4);
        assert_eq!(enforced[0].fps, 11);
        assert_eq!(enforced[2].fps, 10);
    }

    #[test]
    fn bus_preset_includes_mlit_1346_cabin_camera() {
        let bus = default_cameras_for_mode(&VehicleMode::Bus);
        assert_eq!(bus.len(), 6);
        assert!(bus[1].mlit_1346_compliant);
        assert!(bus[1].label.contains("客席"));
    }

    #[test]
    fn rotates_clips_at_charter_bus_50_limit_with_sha256() {
        let mut q = VecDeque::new();
        for i in 0..55 {
            let id = format!("clip_{}", i);
            let hash = compute_clip_tamper_hash(&id, 1, "test", 1000 + i);
            assert_eq!(hash.len(), 64);
            push_clip_with_rotation(
                &mut q,
                DashcamClipMeta {
                    id,
                    vehicle_mode: "bus".to_string(),
                    channel: 1,
                    camera_label: "前方".to_string(),
                    reason: "test".to_string(),
                    trigger_factor: "manual".to_string(),
                    duration_sec: 30,
                    created_at_unix: 1000 + i,
                    retain_until_unix: 1000 + i + 30 * 86_400,
                    sha256_hash: hash,
                    file_sha256: None,
                    local_path: None,
                    resolution: "1920x1080".to_string(),
                    fps: 11,
                    suppressed: false,
                    cargo_status: "empty".to_string(),
                    vehicle_name: None,
                    x: None,
                    z: None,
                    telemetry_sync: Vec::new(),
                },
            );
        }
        assert_eq!(q.len(), 50);
        assert_eq!(q.front().unwrap().id, "clip_5");
    }

    #[test]
    fn normalizes_mirror_roi_and_rejects_tiny_boxes() {
        let roi = DashcamMirrorRoi {
            left: Some(MirrorRoiRect {
                x: -0.2,
                y: 0.3,
                w: 0.25,
                h: 0.4,
            }),
            right: Some(MirrorRoiRect {
                x: 0.5,
                y: 0.5,
                w: 0.01,
                h: 0.2,
            }),
        }
        .normalized();
        assert_eq!(
            roi.left,
            Some(MirrorRoiRect {
                x: 0.0,
                y: 0.3,
                w: 0.25,
                h: 0.4
            })
        );
        assert_eq!(roi.right, None);
    }

    #[test]
    fn cpu_guard_degrades_after_three_consecutive_spikes() {
        let (p1, s1, d1) = evaluate_cpu_guard_step("full_hd_11fps", 90.0, 85, 0);
        assert_eq!((p1.as_str(), s1, d1), ("full_hd_11fps", 1, false));
        let (p2, s2, d2) = evaluate_cpu_guard_step(&p1, 92.0, 85, s1);
        assert_eq!((p2.as_str(), s2, d2), ("full_hd_11fps", 2, false));
        let (p3, s3, d3) = evaluate_cpu_guard_step(&p2, 91.0, 85, s2);
        assert_eq!((p3.as_str(), s3, d3), ("hd_10fps", 0, true));
        let (p4, s4, d4) = evaluate_cpu_guard_step(&p3, 60.0, 85, 2);
        assert_eq!((p4.as_str(), s4, d4), ("hd_10fps", 0, false));
    }

    #[test]
    fn enforces_local_sdxc_loop_quota_lru_and_extracts_time_window() {
        let mut q = VecDeque::new();
        for i in 0..5u64 {
            q.push_back(LocalLoopSegmentMeta {
                path: format!("seg_{}.mp4", i),
                start_unix_ms: i * 5_000,
                end_unix_ms: (i + 1) * 5_000,
                size_bytes: 1_000,
                resolution: "1920x1080".to_string(),
                fps: 11,
            });
        }
        let matched = extract_segments_for_window(&q, 7_000, 16_000);
        assert_eq!(matched.len(), 3);
        assert_eq!(matched[0].path, "seg_1.mp4");
        assert_eq!(matched[2].path, "seg_3.mp4");

        let removed = enforce_loop_storage_quota_list(&mut q, 3_000);
        assert_eq!(removed.len(), 2);
        assert_eq!(q.len(), 3);
        assert_eq!(q.front().unwrap().path, "seg_2.mp4");
    }

    #[test]
    fn computes_file_sha256_and_evidence_bundle_hash() {
        let tmp = std::env::temp_dir().join(format!("dts_sha_test_{}.mp4", std::process::id()));
        fs::write(&tmp, b"hello-dts-evidence").unwrap();
        let digest = compute_file_sha256(&tmp).unwrap();
        let _ = fs::remove_file(&tmp);
        assert_eq!(digest.len(), 64);

        let bundle = compute_evidence_bundle_hash("clip_1", &digest, 1_700_000_000, "truck", 300);
        assert_eq!(bundle.len(), 64);
        assert_ne!(bundle, digest);
    }
}
