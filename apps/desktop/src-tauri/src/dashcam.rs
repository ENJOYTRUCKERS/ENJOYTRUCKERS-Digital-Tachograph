use base64::{engine::general_purpose::STANDARD as b64, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Manager, State};

use crate::telemetry::{now_unix_ms, now_unix_secs, VehicleMode, PORTAL_BASE_URL};

/// DTS-G1D3 ハードウェア上限: 最大 6 台（デジタル 200万画素 2台 11fps + HDRアナログ 4台 10fps）
pub const MAX_DTS_G1D3_CAMERAS: usize = 6;
pub const MAX_DIGITAL_CAMERAS: usize = 2;
pub const MAX_ANALOG_CAMERAS: usize = 4;
pub const CHARTER_BUS_MAX_CLOUD_CLIPS: usize = 50;
pub const CHARTER_BUS_RETENTION_DAYS: u64 = 30;

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DashcamChannelConfig {
    pub channel: u8,         // 1..=6
    pub kind: String,        // "digital" (11fps FHD) | "analog" (10fps HDR)
    pub fps: u8,             // 11 or 10
    pub label: String,
    pub mlit_1346_compliant: bool,
    pub enabled: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DashcamConfig {
    pub suppress_on_rest: bool,
    pub suppress_on_break: bool,
    pub suppress_on_return: bool,
    pub pre_event_sec: u16,
    pub post_event_sec: u16,
    pub sdxc_capacity_gb: u16, // 128 or 256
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
                enabled: true,
            },
            DashcamChannelConfig {
                channel: 4,
                kind: "analog".to_string(),
                fps: 10,
                label: "乗降ドア".to_string(),
                mlit_1346_compliant: false,
                enabled: true,
            },
            DashcamChannelConfig {
                channel: 5,
                kind: "analog".to_string(),
                fps: 10,
                label: "左後方".to_string(),
                mlit_1346_compliant: false,
                enabled: true,
            },
            DashcamChannelConfig {
                channel: 6,
                kind: "analog".to_string(),
                fps: 10,
                label: "右後方".to_string(),
                mlit_1346_compliant: false,
                enabled: true,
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
                label: "運転席（200万画素）".to_string(),
                mlit_1346_compliant: true,
                enabled: true,
            },
            DashcamChannelConfig {
                channel: 3,
                kind: "analog".to_string(),
                fps: 10,
                label: "左側面".to_string(),
                mlit_1346_compliant: false,
                enabled: true,
            },
            DashcamChannelConfig {
                channel: 4,
                kind: "analog".to_string(),
                fps: 10,
                label: "右側面".to_string(),
                mlit_1346_compliant: false,
                enabled: true,
            },
            DashcamChannelConfig {
                channel: 5,
                kind: "analog".to_string(),
                fps: 10,
                label: "後方".to_string(),
                mlit_1346_compliant: false,
                enabled: true,
            },
            DashcamChannelConfig {
                channel: 6,
                kind: "analog".to_string(),
                fps: 10,
                label: "荷室・連結部".to_string(),
                mlit_1346_compliant: false,
                enabled: true,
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
            cameras: default_cameras_for_mode(&VehicleMode::Truck),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DashcamClipMeta {
    pub id: String,
    pub vehicle_mode: String,
    pub channel: u8,
    pub camera_label: String,
    pub reason: String,
    pub duration_sec: u16,
    pub created_at_unix: u64,
    pub retain_until_unix: u64,
    pub sha256_hash: String,
    pub suppressed: bool,
}

pub struct DashcamRingManager {
    pub config: Arc<Mutex<DashcamConfig>>,
    pub clips: Arc<Mutex<VecDeque<DashcamClipMeta>>>,
}

impl Default for DashcamRingManager {
    fn default() -> Self {
        Self {
            config: Arc::new(Mutex::new(DashcamConfig::default())),
            clips: Arc::new(Mutex::new(VecDeque::new())),
        }
    }
}

pub fn compute_clip_tamper_hash(id: &str, channel: u8, reason: &str, created_at_unix: u64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("DTS-G1D3|{}|ch{}|{}|{}", id, channel, reason, created_at_unix));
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
    config: DashcamConfig,
    mgr: State<'_, DashcamRingManager>,
) -> Result<DashcamConfig, String> {
    let mut sanitized = config;
    sanitized.cameras = enforce_camera_limits(sanitized.cameras);
    let mut g = mgr.config.lock().map_err(|e| e.to_string())?;
    *g = sanitized.clone();
    Ok(sanitized)
}

#[tauri::command]
pub fn trigger_dashcam_clip(
    reason: String,
    channel: Option<u8>,
    mgr: State<'_, DashcamRingManager>,
    geo_mgr: State<'_, crate::geofence::GeofenceManager>,
    state: State<'_, crate::AppState>,
) -> Result<DashcamClipMeta, String> {
    let (vehicle_mode, work_type) = state
        .work_state
        .lock()
        .map(|w| (w.vehicle_mode.clone(), w.work_type.clone()))
        .unwrap_or((VehicleMode::Truck, crate::telemetry::WorkType::Idle));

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

    let ch = channel.unwrap_or(1).clamp(1, MAX_DTS_G1D3_CAMERAS as u8);
    let cams = default_cameras_for_mode(&vehicle_mode);
    let cam_label = cams
        .iter()
        .find(|c| c.channel == ch)
        .map(|c| c.label.clone())
        .unwrap_or_else(|| format!("CH{}", ch));

    let now = now_unix_secs();
    let id = format!("clip_{}_{}", now, ch);
    let hash = compute_clip_tamper_hash(&id, ch, &reason, now);
    let clip = DashcamClipMeta {
        id,
        vehicle_mode: vehicle_mode.as_str().to_string(),
        channel: ch,
        camera_label: cam_label,
        reason,
        duration_sec: cfg.pre_event_sec.saturating_add(cfg.post_event_sec),
        created_at_unix: now,
        retain_until_unix: now + CHARTER_BUS_RETENTION_DAYS * 86_400,
        sha256_hash: hash,
        suppressed: privacy_suppressed,
    };

    if !privacy_suppressed {
        let mut q = mgr.clips.lock().map_err(|e| e.to_string())?;
        push_clip_with_rotation(&mut q, clip.clone());
    }
    Ok(clip)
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

    let res = client
        .post(&url)
        .json(&body)
        .send()
        .map_err(|e| e.to_string())?;

    let status = res.status();
    let resp_text = res.text().unwrap_or_default();
    if !status.is_success() {
        eprintln!("Dashcam upload HTTP {}: {}", status, resp_text);
        return Err(format!("Dashcam upload failed with status {}: {}", status, resp_text));
    }

    let val: serde_json::Value = serde_json::from_str(&resp_text).map_err(|e| {
        eprintln!("Failed to parse JSON response: {}. Body: {}", e, resp_text);
        format!("Failed to parse JSON response: {}", e)
    })?;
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
        // Attempt to add D2X-style 9 cameras; must stay strictly capped at 6 (2 digital + 4 analog)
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
                    duration_sec: 30,
                    created_at_unix: 1000 + i,
                    retain_until_unix: 1000 + i + 30 * 86_400,
                    sha256_hash: hash,
                    suppressed: false,
                },
            );
        }
        assert_eq!(q.len(), 50);
        assert_eq!(q.front().unwrap().id, "clip_5");
    }
}
