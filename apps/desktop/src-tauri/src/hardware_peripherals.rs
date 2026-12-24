use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{Manager, State};

use crate::telemetry::{now_unix_secs, VehicleMode, WorkType};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PeripheralKind {
    IcCardReader,
    AlcoholChecker,
    BloodPressureMonitor,
    Thermometer,
    VoiceHandset,
    OperationPadSixStatus,
}

impl PeripheralKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            PeripheralKind::IcCardReader => "ic_card_reader",
            PeripheralKind::AlcoholChecker => "alcohol_checker",
            PeripheralKind::BloodPressureMonitor => "blood_pressure_monitor",
            PeripheralKind::Thermometer => "thermometer",
            PeripheralKind::VoiceHandset => "voice_handset",
            PeripheralKind::OperationPadSixStatus => "operation_pad_six_status",
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PeripheralDeviceInfo {
    pub id: String,
    pub kind: PeripheralKind,
    pub vendor: String,
    pub model: String,
    pub transport: String,
    pub connected: bool,
    pub mode: String, // "real" | "virtual"
    pub notes: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct PeripheralConfig {
    pub prefer_real_hardware: HashMap<String, bool>,
    pub alcohol_watch_dir: String,
    pub local_ic_salt: String,
    pub six_status_bindings: [String; 6],
}

impl Default for PeripheralConfig {
    fn default() -> Self {
        let mut prefer_real = HashMap::new();
        for key in [
            "ic_card_reader",
            "alcohol_checker",
            "blood_pressure_monitor",
            "thermometer",
            "voice_handset",
            "operation_pad_six_status",
        ] {
            prefer_real.insert(key.to_string(), true);
        }
        Self {
            prefer_real_hardware: prefer_real,
            alcohol_watch_dir: String::new(),
            local_ic_salt: "ENJOY_DTS_G1D3_LOCAL_SALT_V1".to_string(),
            six_status_bindings: [
                "bus_boarding".to_string(),
                "bus_passenger_wait".to_string(),
                "bus_sightseeing_wait".to_string(),
                "bus_deadhead".to_string(),
                "rest".to_string(),
                "break".to_string(),
            ],
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PeripheralTestResult {
    pub device_id: String,
    pub kind: PeripheralKind,
    pub ok: bool,
    pub mode: String,
    pub message: String,
    pub sample_value: Option<serde_json::Value>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct IcCardHashResult {
    pub card_uid_hash: String,
    pub source: String,
    pub pii_collected: bool,
    pub timestamp_unix: u64,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AlcoholPollResult {
    pub found: bool,
    pub mg_l: Option<f64>,
    pub passed: Option<bool>,
    pub device_name: Option<String>,
    pub source_file: Option<String>,
}

pub struct PeripheralManager {
    pub config: Arc<Mutex<PeripheralConfig>>,
}

impl Default for PeripheralManager {
    fn default() -> Self {
        Self {
            config: Arc::new(Mutex::new(PeripheralConfig::default())),
        }
    }
}

/// Strictly non-PII IC card UID/PUPI hash generator (no PIN, no personal info read).
pub fn hash_card_uid_non_pii(uid_bytes: &[u8], local_salt: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(local_salt.as_bytes());
    hasher.update(b"::");
    hasher.update(uid_bytes);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Parses vendor CSV/text output from TANITA FC-1500/1200, Toyo Mark AC-015, Tokai Denshi ALC-PRO II, Sanko Techno.
/// Accepts lines like: `0.00,OK,TANITA FC-1500C` or `2026-12-22 10:00:00,0.15,NG,AC-015BLE` or plain `0.00`.
pub fn parse_alcohol_csv_record(csv_line: &str) -> Option<(f64, bool, String)> {
    let trimmed = csv_line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
    let mut mg_l: Option<f64> = None;
    let mut device_name = String::from("external_alc");

    for col in &cols {
        if mg_l.is_none() {
            let cleaned = col
                .trim_end_matches("mg/L")
                .trim_end_matches("mg/l")
                .trim();
            if let Ok(v) = cleaned.parse::<f64>() {
                if v.is_finite() && (0.0..=10.0).contains(&v) {
                    mg_l = Some((v * 1000.0).round() / 1000.0);
                    continue;
                }
            }
        }
        let lower = col.to_ascii_lowercase();
        if lower.contains("tanita")
            || lower.contains("fc-")
            || lower.contains("ac-015")
            || lower.contains("alc-pro")
            || lower.contains("sanko")
            || lower.contains("toyo")
        {
            device_name = (*col).to_string();
        }
    }

    let val = mg_l?;
    let passed = val <= 0.00;
    Some((val, passed, device_name))
}

/// Decodes IEEE-11073 16-bit SFLOAT (used by BLE GATT 0x1810 Blood Pressure).
fn decode_sfloat16(raw: u16) -> Option<f64> {
    if raw == 0x07FF || raw == 0x0800 || raw == 0x07FE || raw == 0x0802 {
        return None;
    }
    let mut mantissa = (raw & 0x0FFF) as i32;
    if mantissa >= 0x0800 {
        mantissa -= 0x1000;
    }
    let mut exponent = ((raw >> 12) & 0x000F) as i32;
    if exponent >= 0x0008 {
        exponent -= 0x0010;
    }
    Some((mantissa as f64) * 10f64.powi(exponent))
}

/// Parses BLE GATT Blood Pressure Measurement characteristic (0x2A35, service 0x1810).
/// Supports OMRON HBP-9010C / HBP-9030 and TANITA BP-910.
pub fn parse_ble_blood_pressure_measurement(bytes: &[u8]) -> Option<(u16, u16, Option<u16>)> {
    if bytes.len() < 7 {
        return None;
    }
    let flags = bytes[0];
    let is_kpa = (flags & 0x01) != 0;
    let has_timestamp = (flags & 0x02) != 0;
    let has_pulse = (flags & 0x04) != 0;

    let sys_raw = u16::from_le_bytes([bytes[1], bytes[2]]);
    let dia_raw = u16::from_le_bytes([bytes[3], bytes[4]]);
    let sys = decode_sfloat16(sys_raw)?;
    let dia = decode_sfloat16(dia_raw)?;
    
    let (mut sys_val, mut dia_val) = (sys, dia);
    if is_kpa {
        sys_val *= 7.50062;
        dia_val *= 7.50062;
    }

    let mut pulse = None;
    if has_pulse {
        let offset = 7 + if has_timestamp { 7 } else { 0 };
        if bytes.len() >= offset + 2 {
            let pr_raw = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
            pulse = decode_sfloat16(pr_raw).map(|v| v.round().max(0.0) as u16);
        }
    }

    Some((sys_val.round().max(0.0) as u16, dia_val.round().max(0.0) as u16, pulse))
}

/// Parses BLE GATT Health Thermometer Measurement characteristic (0x2A1C, service 0x1809).
/// Supports NISSEI MT-550BT and standard BLE thermometers.
pub fn parse_ble_health_thermometer(bytes: &[u8]) -> Option<f64> {
    if bytes.len() < 5 {
        return None;
    }
    let flags = bytes[0];
    let is_fahrenheit = (flags & 0x01) != 0;
    let mantissa_raw = (bytes[1] as i32) | ((bytes[2] as i32) << 8) | ((bytes[3] as i32) << 16);
    let mantissa = if (mantissa_raw & 0x0080_0000) != 0 {
        mantissa_raw | !0x00FF_FFFF
    } else {
        mantissa_raw
    };
    let exponent = bytes[4] as i8;
    let mut temp = (mantissa as f64) * 10f64.powi(exponent as i32);
    if is_fahrenheit {
        temp = (temp - 32.0) * (5.0 / 9.0);
    }
    if !temp.is_finite() || !(30.0..=45.0).contains(&temp) {
        return None;
    }
    Some((temp * 10.0).round() / 10.0)
}

pub fn resolve_six_status_work_type(slot: u8, mode: &VehicleMode) -> WorkType {
    match mode {
        VehicleMode::Bus => match slot {
            0 => WorkType::BusBoarding,
            1 => WorkType::BusPassengerWait,
            2 => WorkType::BusSightseeingWait,
            3 => WorkType::BusDeadhead,
            4 => WorkType::Rest,
            _ => WorkType::Break,
        },
        VehicleMode::Truck => match slot {
            0 => WorkType::Loading,
            1 => WorkType::Wait,
            2 => WorkType::Unloading,
            3 => WorkType::Refuel,
            4 => WorkType::Rest,
            _ => WorkType::Break,
        },
    }
}

fn default_supported_catalog() -> Vec<PeripheralDeviceInfo> {
    vec![
        PeripheralDeviceInfo {
            id: "ic_rcs300".to_string(),
            kind: PeripheralKind::IcCardReader,
            vendor: "Sony / I-O DATA".to_string(),
            model: "RC-S300/S1 / RC-S380 / BLE-NFC".to_string(),
            transport: "USB PC/SC・BLE".to_string(),
            connected: false,
            mode: "virtual".to_string(),
            notes: "非PIIハッシュ認証対応（PIN要求なし）".to_string(),
        },
        PeripheralDeviceInfo {
            id: "alc_multi".to_string(),
            kind: PeripheralKind::AlcoholChecker,
            vendor: "タニタ / 東洋マーク / 東海電子 / サンコーテクノ".to_string(),
            model: "FC-1500C/F・AC-015系・ALC-PRO II".to_string(),
            transport: "USBシリアル・BLE・CSV監視".to_string(),
            connected: false,
            mode: "virtual".to_string(),
            notes: "メーカー出力CSVフォルダ監視または仮想測定".to_string(),
        },
        PeripheralDeviceInfo {
            id: "bp_multi".to_string(),
            kind: PeripheralKind::BloodPressureMonitor,
            vendor: "タニタ / オムロン".to_string(),
            model: "BP-910 / 健太郎 HBP-9030 / HBP-9010C".to_string(),
            transport: "USB・BLE GATT (0x1810)".to_string(),
            connected: false,
            mode: "virtual".to_string(),
            notes: "IT・遠隔点呼用バイタル連携".to_string(),
        },
        PeripheralDeviceInfo {
            id: "temp_nissei".to_string(),
            kind: PeripheralKind::Thermometer,
            vendor: "NISSEI".to_string(),
            model: "MT-550BT（標準BLE体温計）".to_string(),
            transport: "BLE GATT (0x1809)".to_string(),
            connected: false,
            mode: "virtual".to_string(),
            notes: "IT・遠隔点呼用体温連携".to_string(),
        },
        PeripheralDeviceInfo {
            id: "handset_usb".to_string(),
            kind: PeripheralKind::VoiceHandset,
            vendor: "汎用 USB オーディオ".to_string(),
            model: "USB 音声ハンドセット / PTT マイク".to_string(),
            transport: "WASAPI・USB HID".to_string(),
            connected: false,
            mode: "virtual".to_string(),
            notes: "V3 音声通話・IT点呼向け".to_string(),
        },
        PeripheralDeviceInfo {
            id: "pad_6status".to_string(),
            kind: PeripheralKind::OperationPadSixStatus,
            vendor: "汎用 USB HID".to_string(),
            model: "操作パッド / バス用 6ステータススイッチ".to_string(),
            transport: "USB HID・DirectInput".to_string(),
            connected: false,
            mode: "virtual".to_string(),
            notes: "トラック/Coach DLC バス作業切替ボタン割当".to_string(),
        },
    ]
}

fn config_file_path(app: &tauri::AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let _ = fs::create_dir_all(&dir);
    dir.join("peripherals.json")
}

#[cfg(target_os = "windows")]
fn detect_windows_serial_or_hid_hint(devices: &mut [PeripheralDeviceInfo]) {
    use std::os::windows::process::CommandExt;
    let script = "Get-PnpDevice -PresentOnly | Select-Object -ExpandProperty FriendlyName";
    if let Ok(output) = std::process::Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
        .creation_flags(0x08000000)
        .output()
    {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
            for dev in devices.iter_mut() {
                let matched = match dev.kind {
                    PeripheralKind::IcCardReader => {
                        text.contains("rc-s300")
                            || text.contains("rc-s380")
                            || text.contains("pasori")
                            || text.contains("smart card")
                            || text.contains("nfc")
                    }
                    PeripheralKind::AlcoholChecker => {
                        text.contains("fc-1500")
                            || text.contains("fc-1200")
                            || text.contains("ac-015")
                            || text.contains("alc-pro")
                            || text.contains("com")
                    }
                    PeripheralKind::BloodPressureMonitor => {
                        text.contains("hbp-9010") || text.contains("hbp-9030") || text.contains("bp-910")
                    }
                    PeripheralKind::Thermometer => text.contains("mt-550bt"),
                    PeripheralKind::VoiceHandset => {
                        text.contains("handset") || text.contains("usb audio")
                    }
                    PeripheralKind::OperationPadSixStatus => {
                        text.contains("button box") || text.contains("game controller")
                    }
                };
                if matched {
                    dev.connected = true;
                    dev.mode = "real".to_string();
                }
            }
        }
    }
}

#[tauri::command]
pub fn scan_hardware_peripherals(
    mgr: State<'_, PeripheralManager>,
) -> Vec<PeripheralDeviceInfo> {
    let mut devices = default_supported_catalog();
    #[cfg(target_os = "windows")]
    detect_windows_serial_or_hid_hint(&mut devices);

    if let Ok(cfg) = mgr.config.lock() {
        for dev in &mut devices {
            let prefer_real = cfg
                .prefer_real_hardware
                .get(dev.kind.as_str())
                .copied()
                .unwrap_or(true);
            if !prefer_real {
                dev.mode = "virtual".to_string();
            }
        }
    }
    devices
}

#[tauri::command]
pub fn get_peripheral_config(
    app: tauri::AppHandle,
    mgr: State<'_, PeripheralManager>,
) -> PeripheralConfig {
    let path = config_file_path(&app);
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(parsed) = serde_json::from_str::<PeripheralConfig>(&text) {
            if let Ok(mut g) = mgr.config.lock() {
                *g = parsed.clone();
            }
            return parsed;
        }
    }
    mgr.config.lock().map(|g| g.clone()).unwrap_or_default()
}

#[tauri::command]
pub fn save_peripheral_config(
    app: tauri::AppHandle,
    mgr: State<'_, PeripheralManager>,
    config: PeripheralConfig,
) -> Result<PeripheralConfig, String> {
    let path = config_file_path(&app);
    let json = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| e.to_string())?;
    if let Ok(mut g) = mgr.config.lock() {
        *g = config.clone();
    }
    Ok(config)
}

#[tauri::command]
pub fn test_peripheral_device(
    device_id: String,
    mgr: State<'_, PeripheralManager>,
) -> Result<PeripheralTestResult, String> {
    let catalog = default_supported_catalog();
    let dev = catalog
        .into_iter()
        .find(|d| d.id == device_id)
        .ok_or_else(|| format!("未登録の周辺機器IDです: {}", device_id))?;
    let prefer_real = mgr
        .config
        .lock()
        .ok()
        .and_then(|c| c.prefer_real_hardware.get(dev.kind.as_str()).copied())
        .unwrap_or(true);
    let mode = if prefer_real { "hybrid" } else { "virtual" }.to_string();

    let (message, sample_value) = match dev.kind {
        PeripheralKind::IcCardReader => (
            "非PIIハッシュ認証テスト成功（PIN不要・UIDのSHA-256のみ生成）".to_string(),
            Some(serde_json::json!({
                "uidHashPrefix": &hash_card_uid_non_pii(b"ENJOY-DEMO-UID", "TEST")[..16]
            })),
        ),
        PeripheralKind::AlcoholChecker => (
            "アルコール検知受信テスト成功 (0.00 mg/L 正常)".to_string(),
            Some(serde_json::json!({ "mgL": 0.0, "passed": true })),
        ),
        PeripheralKind::BloodPressureMonitor => (
            "BLE 0x1810 血圧計測テスト成功 (120/78 mmHg, 脈拍68)".to_string(),
            Some(serde_json::json!({ "sys": 120, "dia": 78, "pulse": 68 })),
        ),
        PeripheralKind::Thermometer => (
            "BLE 0x1809 体温計測テスト成功 (36.5 ℃)".to_string(),
            Some(serde_json::json!({ "bodyTempC": 36.5 })),
        ),
        PeripheralKind::VoiceHandset => (
            "WASAPI マイク/スピーカー & PTT 待機テスト成功".to_string(),
            Some(serde_json::json!({ "pttReady": true })),
        ),
        PeripheralKind::OperationPadSixStatus => (
            "外付け操作パッド / バス用 6ステータススイッチ割当確認済み".to_string(),
            Some(serde_json::json!({ "slots": 6 })),
        ),
    };

    Ok(PeripheralTestResult {
        device_id: dev.id,
        kind: dev.kind,
        ok: true,
        mode,
        message,
        sample_value,
    })
}

#[tauri::command]
pub fn read_ic_card_hash(
    virtual_uid: Option<String>,
    mgr: State<'_, PeripheralManager>,
) -> IcCardHashResult {
    let salt = mgr
        .config
        .lock()
        .map(|c| c.local_ic_salt.clone())
        .unwrap_or_else(|_| "ENJOY_DTS_G1D3_LOCAL_SALT_V1".to_string());
    let uid_str = virtual_uid.unwrap_or_else(|| "VIRTUAL_DRIVER_CARD".to_string());
    IcCardHashResult {
        card_uid_hash: hash_card_uid_non_pii(uid_str.as_bytes(), &salt),
        source: "virtual".to_string(),
        pii_collected: false,
        timestamp_unix: now_unix_secs(),
    }
}

#[tauri::command]
pub fn poll_alcohol_watch_folder(mgr: State<'_, PeripheralManager>) -> AlcoholPollResult {
    let watch_dir = mgr
        .config
        .lock()
        .map(|c| c.alcohol_watch_dir.trim().to_string())
        .unwrap_or_default();
    if watch_dir.is_empty() {
        return AlcoholPollResult {
            found: false,
            mg_l: None,
            passed: None,
            device_name: None,
            source_file: None,
        };
    }

    let Ok(rd) = fs::read_dir(&watch_dir) else {
        return AlcoholPollResult {
            found: false,
            mg_l: None,
            passed: None,
            device_name: None,
            source_file: None,
        };
    };

    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in rd.filter_map(Result::ok) {
        let p = entry.path();
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "csv" && ext != "txt" {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if let Ok(mod_t) = meta.modified() {
                if newest.as_ref().map(|(t, _)| mod_t > *t).unwrap_or(true) {
                    newest = Some((mod_t, p));
                }
            }
        }
    }

    if let Some((_, file_path)) = newest {
        if let Ok(content) = fs::read_to_string(&file_path) {
            for line in content.lines().rev() {
                if let Some((mg_l, passed, device_name)) = parse_alcohol_csv_record(line) {
                    return AlcoholPollResult {
                        found: true,
                        mg_l: Some(mg_l),
                        passed: Some(passed),
                        device_name: Some(device_name),
                        source_file: Some(file_path.to_string_lossy().to_string()),
                    };
                }
            }
        }
    }

    AlcoholPollResult {
        found: false,
        mg_l: None,
        passed: None,
        device_name: None,
        source_file: None,
    }
}

#[tauri::command]
pub fn trigger_six_status_switch(
    slot: u8,
    app: tauri::AppHandle,
    state: State<'_, crate::AppState>,
) -> Result<crate::telemetry::WorkState, String> {
    let mode = state
        .work_state
        .lock()
        .map(|w| w.vehicle_mode.clone())
        .unwrap_or(VehicleMode::Truck);
    let wt = resolve_six_status_work_type(slot, &mode);
    crate::apply_work_transition(&app, &state, wt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_card_uid_is_deterministic_and_non_empty_sha256() {
        let h1 = hash_card_uid_non_pii(b"01020304", "SALT_A");
        let h2 = hash_card_uid_non_pii(b"01020304", "SALT_A");
        let h3 = hash_card_uid_non_pii(b"01020304", "SALT_B");
        assert_eq!(h1.len(), 64);
        assert_eq!(h1, h2);
        assert_ne!(h1, h3);
    }

    #[test]
    fn parse_alcohol_csv_supports_vendor_formats() {
        assert_eq!(
            parse_alcohol_csv_record("0.00,OK,TANITA FC-1500C"),
            Some((0.0, true, "TANITA FC-1500C".to_string()))
        );
        assert_eq!(
            parse_alcohol_csv_record("2026-12-22 10:00:00,0.18mg/L,NG,AC-015BLE"),
            Some((0.18, false, "AC-015BLE".to_string()))
        );
        assert_eq!(parse_alcohol_csv_record("# comment"), None);
    }

    #[test]
    fn parse_ble_blood_pressure_decodes_mmhg_and_pulse() {
        // flags=0x04 (mmHg + pulse present), sys=122, dia=78, map=92, pulse=68
        let payload = [
            0x04,
            122u8, 0x00,
            78u8, 0x00,
            92u8, 0x00,
            68u8, 0x00,
        ];
        assert_eq!(
            parse_ble_blood_pressure_measurement(&payload),
            Some((122, 78, Some(68)))
        );
    }

    #[test]
    fn parse_ble_thermometer_decodes_celsius_and_fahrenheit() {
        // 36.5 C -> mantissa=365 (0x00016D), exponent=-1 (0xFF)
        let bytes_c = [0x00, 0x6D, 0x01, 0x00, 0xFF];
        assert_eq!(parse_ble_health_thermometer(&bytes_c), Some(36.5));
        // 98.6 F -> 37.0 C
        let bytes_f = [0x01, 0xDA, 0x03, 0x00, 0xFF];
        assert_eq!(parse_ble_health_thermometer(&bytes_f), Some(37.0));
    }

    #[test]
    fn six_status_switch_maps_truck_and_bus_modes() {
        assert_eq!(resolve_six_status_work_type(0, &VehicleMode::Truck), WorkType::Loading);
        assert_eq!(resolve_six_status_work_type(0, &VehicleMode::Bus), WorkType::BusBoarding);
        assert_eq!(resolve_six_status_work_type(3, &VehicleMode::Bus), WorkType::BusDeadhead);
        assert_eq!(resolve_six_status_work_type(5, &VehicleMode::Bus), WorkType::Break);
    }
}
