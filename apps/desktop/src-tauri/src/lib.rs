pub mod academy_exam;
pub mod auto_updater;
pub mod error_reporter;
pub mod city_extractor;
pub mod companion_server;
pub mod dashcam;
pub mod earth_sync;
pub mod env_detector;
pub mod game_audio;
pub mod geofence;
pub mod hardware_peripherals;
pub mod in_game_bridge;
pub mod local_3d_cache;
pub mod mp4_concat;
pub mod native_capture;
pub mod overlay;
pub mod plugin_manager;
pub mod recorder;
pub mod safety_analyzer;
pub mod telemetry;
pub mod window_mode;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State};

use academy_exam::AcademyExamRecorder;
use plugin_manager::{fix_plugin_config, update_plugin_token};
use recorder::{SessionRecorder, TachographEventEntry};
use safety_analyzer::{DetectedGEvent, DetectedSafetyAlert, SafetyAnalyzer};
use telemetry::{
    detect_vehicle_mode_from_telemetry, now_unix_secs, read_app_config, unix_secs_to_iso8601,
    write_app_config, AppConfig, RoadType, TelemetryData, VehicleMode, WorkState, WorkStatus,
    WorkType, PORTAL_BASE_URL,
};

pub const DEFAULT_TELEMETRY_PORT: u16 = 3001;
pub const TELEMETRY_FALLBACK_START: u16 = 39101;
pub const TELEMETRY_FALLBACK_END: u16 = 39120;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryPortStatus {
    pub active_port: u16,
    pub preferred_port: u16,
    pub fallback_active: bool,
    pub running: bool,
    pub bind_error: Option<String>,
}

pub fn bind_telemetry_server(preferred: u16) -> Result<(tiny_http::Server, u16, bool), String> {
    let primary = if preferred >= 1024 {
        preferred
    } else {
        DEFAULT_TELEMETRY_PORT
    };
    if let Ok(srv) = tiny_http::Server::http(format!("127.0.0.1:{}", primary)) {
        return Ok((srv, primary, false));
    }
    let mut last_err = String::new();
    for port in TELEMETRY_FALLBACK_START..=TELEMETRY_FALLBACK_END {
        if port == primary {
            continue;
        }
        match tiny_http::Server::http(format!("127.0.0.1:{}", port)) {
            Ok(srv) => return Ok((srv, port, true)),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(format!(
        "ローカルテレメトリポート ({} および {}..={}) の確保に失敗しました: {}",
        primary, TELEMETRY_FALLBACK_START, TELEMETRY_FALLBACK_END, last_err
    ))
}

/// # ロック取得順序 (デッドロック防止)
///
/// 複数のミューテックスを同時に保持する場合は、必ず次の順序で取得すること:
///
/// `telemetry` -> `work_state` -> `safety` -> `recorder`
///
/// - `telemetry` は短期間のスナップショット取得専用。ガードは即座に解放し、
///   他のロックを保持したまま取得しない。
/// - 逆順（例: `recorder` を保持したまま `work_state` を取得）は禁止。
/// - `academy_recorder` / `last_tick` / `prev_*` / `last_*` は他のロックと
///   ネストして保持しない。
pub struct AppState {
    pub telemetry: Arc<Mutex<TelemetryData>>,
    pub work_state: Arc<Mutex<WorkState>>,
    pub safety: Arc<Mutex<SafetyAnalyzer>>,
    pub recorder: Arc<Mutex<SessionRecorder>>,
    pub academy_recorder: Arc<Mutex<AcademyExamRecorder>>,
    pub last_tick: Mutex<Instant>,
    pub prev_paused: Mutex<bool>,
    pub prev_sim_time: Mutex<f64>,
    pub prev_cargo_loaded: Mutex<Option<bool>>,
    pub last_gameplay_seq: Mutex<u64>,
    pub last_smart_proposal: Mutex<(Option<String>, u64)>,
    pub active_telemetry_port: Arc<AtomicU16>,
    pub preferred_telemetry_port: Arc<AtomicU16>,
    pub telemetry_port_fallback: Arc<AtomicBool>,
    pub telemetry_listener_running: Arc<AtomicBool>,
    pub telemetry_bind_error: Arc<Mutex<Option<String>>>,
    pub telemetry_listener_stop: Mutex<Arc<AtomicBool>>,
    pub pending_scs_inputs: Arc<Mutex<VecDeque<String>>>,
    pub detected_env: Arc<Mutex<env_detector::DetectedEnvironment>>,
    pub tmp_sdk_packet: Arc<Mutex<Option<env_detector::TmpSdkPacket>>>,
}

#[derive(serde::Serialize, Clone)]
pub struct SmartWorkProposal {
    pub suggested_work_type: String,
    pub reason: String,
    pub auto_applied: bool,
}

#[derive(serde::Serialize, Clone)]
pub struct SessionUploadSummary {
    pub session_id: String,
    pub flushed: usize,
    pub remaining: usize,
}

pub fn detect_cargo_loaded_rising_edge(
    prev_cargo_loaded: &mut bool,
    current_cargo_loaded: bool,
) -> bool {
    let rising = current_cargo_loaded && !*prev_cargo_loaded;
    *prev_cargo_loaded = current_cargo_loaded;
    rising
}

pub fn evaluate_cargo_loaded_transition(
    prev_cargo_loaded: &mut Option<bool>,
    current_cargo_loaded: bool,
) -> (bool, bool) {
    match *prev_cargo_loaded {
        None => {
            *prev_cargo_loaded = Some(current_cargo_loaded);
            (current_cargo_loaded, false)
        }
        Some(prev) => {
            *prev_cargo_loaded = Some(current_cargo_loaded);
            let rising = current_cargo_loaded && !prev;
            (rising, rising)
        }
    }
}

pub fn should_emit_smart_proposal(
    last: &mut (Option<String>, u64),
    work_type: &str,
    now_secs: u64,
) -> bool {
    if last.0.as_deref() == Some(work_type) && now_secs.saturating_sub(last.1) < 10 {
        return false;
    }
    *last = (Some(work_type.to_string()), now_secs);
    true
}

fn work_type_to_status(wt: &WorkType) -> WorkStatus {
    match wt {
        WorkType::Idle => WorkStatus::Idle,
        WorkType::Rest | WorkType::Break | WorkType::Ferry | WorkType::Train => WorkStatus::Resting,
        _ => WorkStatus::Working,
    }
}

fn sync_work_state_from_safety(ws: &mut WorkState, safety: &SafetyAnalyzer, current_odometer: f64) {
    let dist_km = if ws.start_odometer > 0.0 && current_odometer >= ws.start_odometer {
        ((current_odometer - ws.start_odometer) * 100.0).round() / 100.0
    } else {
        ws.distance_driven_km
    };
    ws.distance_driven_km = dist_km;
    ws.continuous_driving_seconds = safety.continuous_driving_sec;
    ws.total_driving_seconds = safety.total_driving_sec;
    ws.current_break_seconds = safety.current_non_driving_streak_sec;
    ws.total_break_seconds = safety.total_valid_break_sec;
    ws.break_bank_seconds = safety.break_bank_sec;
    ws.max_continuous_driving_sec = safety.max_continuous_driving_sec;
    ws.is_430_warning = safety.is_430_warning;
    ws.is_430_violation = safety.is_430_violation;
    ws.violation_430_count = safety.violation_430_count;
    ws.live_g_lat = safety.smoothed_g_lat;
    ws.live_g_vert = safety.smoothed_g_vert;
    ws.live_g_long = safety.smoothed_g_long;
    ws.max_forward_g = safety.max_forward_g;
    ws.max_brake_g = safety.max_brake_g;
    ws.max_lateral_g = safety.max_lateral_g;
    ws.max_vertical_g = safety.max_vertical_g;
    ws.harsh_accel_count = safety.harsh_accel_count;
    ws.harsh_brake_count = safety.harsh_brake_count;
    ws.harsh_corner_count = safety.harsh_corner_count;
    ws.high_jerk_count = safety.high_jerk_count;
    ws.impact_count = safety.impact_count;
    ws.g_score = safety.g_score(dist_km);
    ws.g_rank = safety.g_rank(dist_km).to_string();
}

fn apply_work_transition(
    app: &AppHandle,
    state: &AppState,
    new_work_type: WorkType,
) -> Result<WorkState, String> {
    // ロック順序: telemetry -> work_state -> safety -> recorder (AppState 参照)
    // 1) telemetry はスナップショットのみ取得し、ガードを即座に解放する
    //    (以降のロックをネストして保持しない)。
    let tel_snapshot = {
        let tel = state.telemetry.lock();
        tel.map(|t| t.clone()).unwrap_or_default()
    };
    let cfg = read_app_config(app);
    let new_status = work_type_to_status(&new_work_type);
    let mut session_to_flush: Option<String> = None;

    {
        // 2) work_state -> safety -> recorder の順で取得する。
        let mut ws = state.work_state.lock().map_err(|e| e.to_string())?;
        let mut safety = state.safety.lock().map_err(|e| e.to_string())?;
        let mut rec = state.recorder.lock().map_err(|e| e.to_string())?;

        if new_status == WorkStatus::Idle {
            if rec.active {
                let prev_sid = rec.session_id.clone();
                let dist_km = (tel_snapshot.odometer - ws.start_odometer).max(0.0);
                let summary_json = safety.to_summary_json(dist_km);
                if rec
                    .finalize_payload(app, &cfg.telemetry_token, &tel_snapshot, summary_json)
                    .is_ok()
                {
                    session_to_flush = Some(prev_sid);
                }
            }
            safety.reset();
            let keep_smart = ws.is_smart_auto_mode;
            let keep_road = ws.road_type.clone();
            let keep_mode = ws.vehicle_mode.clone();
            let keep_mode_auto = ws.vehicle_mode_auto;
            *ws = WorkState::default();
            ws.is_smart_auto_mode = keep_smart;
            ws.road_type = keep_road;
            ws.vehicle_mode = keep_mode;
            ws.vehicle_mode_auto = keep_mode_auto;
            ws.pending_queue_count = recorder::count_pending_queue_files(app);
        } else {
            if !rec.active {
                ws.start_odometer = tel_snapshot.odometer;
                ws.max_speed = 0.0;
                ws.work_seconds = 0;
                ws.rest_seconds = 0;
                ws.active_work_elapsed_seconds = 0;
                rec.two_man_mode = ws.two_man_mode;
                rec.co_driver_id = ws.co_driver_id.clone();
                rec.co_driver_name = ws.co_driver_name.clone();
                rec.daily_inspection_done = ws.daily_inspection_done;
                let sid = rec.begin_session(
                    app,
                    &tel_snapshot,
                    new_work_type.clone(),
                    ws.road_type.clone(),
                    ws.is_loaded,
                    ws.is_smart_auto_mode,
                    ws.vehicle_mode.clone(),
                );
                ws.active_session_id = sid;
            } else if ws.work_type != new_work_type {
                ws.active_work_elapsed_seconds = 0;
                rec.switch_work_log(
                    app,
                    &tel_snapshot,
                    new_work_type.clone(),
                    ws.is_loaded,
                    ws.road_type.clone(),
                );
            }
            ws.status = new_status;
            ws.work_status_label = new_work_type.ja_label().to_string();
            ws.work_type = new_work_type;
            sync_work_state_from_safety(&mut ws, &safety, tel_snapshot.odometer);
            ws.pending_queue_count = recorder::count_pending_queue_files(app);
        }
    }

    if let Ok(mut last_tick) = state.last_tick.lock() {
        *last_tick = Instant::now();
    }

    let snapshot = state
        .work_state
        .lock()
        .map(|w| w.clone())
        .map_err(|e| e.to_string())?;

    let _ = app.emit("work_state_update", &snapshot);

    if let Some(sid) = session_to_flush {
        let app_clone = app.clone();
        thread::spawn(move || {
            let (flushed, remaining) = recorder::flush_pending_uploads(&app_clone);
            let st = app_clone.state::<AppState>();
            if let Ok(mut ws) = st.work_state.lock() {
                ws.pending_queue_count = remaining;
                let snap = ws.clone();
                drop(ws);
                let _ = app_clone.emit("work_state_update", &snap);
            }
            let _ = app_clone.emit(
                "tachograph_session_uploaded",
                SessionUploadSummary {
                    session_id: sid,
                    flushed,
                    remaining,
                },
            );
        });
    }

    Ok(snapshot)
}

#[tauri::command]
fn get_telemetry(state: State<'_, AppState>) -> TelemetryData {
    state
        .telemetry
        .lock()
        .map(|d| d.clone())
        .unwrap_or_default()
}

#[tauri::command]
fn get_detected_environment(state: State<'_, AppState>) -> env_detector::DetectedEnvironment {
    state
        .detected_env
        .lock()
        .map(|d| d.clone())
        .unwrap_or_else(|_| env_detector::DetectedEnvironment::unknown())
}

#[tauri::command]
fn get_nearby_tmp_players(state: State<'_, AppState>) -> Vec<env_detector::SdkNearbyPlayer> {
    let now = now_unix_secs();
    state
        .tmp_sdk_packet
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .filter(|p| p.connected && now.saturating_sub(p.timestamp) <= 5)
        .map(|p| p.players)
        .unwrap_or_default()
}

#[tauri::command]
fn get_work_state(state: State<'_, AppState>) -> WorkState {
    state
        .work_state
        .lock()
        .map(|w| w.clone())
        .unwrap_or_default()
}

#[tauri::command]
fn set_work_status(
    status: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let new_type = match status.trim().to_ascii_uppercase().as_str() {
        "WORKING" => WorkType::Driving,
        "RESTING" => WorkType::Rest,
        "IDLE" => WorkType::Idle,
        other => WorkType::from_str_lossy(other),
    };
    apply_work_transition(&app, &state, new_type)?;
    Ok(())
}

#[tauri::command]
fn set_detailed_work_type(
    work_type: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkState, String> {
    let parsed = WorkType::from_str_lossy(&work_type);
    apply_work_transition(&app, &state, parsed)
}

#[tauri::command]
fn set_road_type(
    road_type: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkState, String> {
    let parsed = RoadType::from_str_lossy(&road_type);
    let tel_snapshot = state
        .telemetry
        .lock()
        .map(|t| t.clone())
        .unwrap_or_default();

    let snapshot = {
        let mut ws = state.work_state.lock().map_err(|e| e.to_string())?;
        if ws.road_type != parsed {
            ws.road_type = parsed;
            if let Ok(mut rec) = state.recorder.lock() {
                if rec.active {
                    rec.switch_work_log(
                        &app,
                        &tel_snapshot,
                        ws.work_type.clone(),
                        ws.is_loaded,
                        ws.road_type.clone(),
                    );
                }
            }
        }
        ws.clone()
    };

    let _ = app.emit("work_state_update", &snapshot);
    Ok(snapshot)
}

#[tauri::command]
fn set_loaded_state(
    is_loaded: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkState, String> {
    let tel_snapshot = state
        .telemetry
        .lock()
        .map(|t| t.clone())
        .unwrap_or_default();

    let snapshot = {
        let mut ws = state.work_state.lock().map_err(|e| e.to_string())?;
        if ws.is_loaded != is_loaded {
            ws.is_loaded = is_loaded;
            if let Ok(mut rec) = state.recorder.lock() {
                if rec.active {
                    rec.switch_work_log(
                        &app,
                        &tel_snapshot,
                        ws.work_type.clone(),
                        ws.is_loaded,
                        ws.road_type.clone(),
                    );
                }
            }
        }
        ws.clone()
    };

    let _ = app.emit("work_state_update", &snapshot);
    Ok(snapshot)
}

#[tauri::command]
fn set_smart_auto_mode(
    enabled: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkState, String> {
    let mut cfg = read_app_config(&app);
    cfg.smart_auto_mode = enabled;
    write_app_config(&app, &cfg)?;

    let snapshot = {
        let mut ws = state.work_state.lock().map_err(|e| e.to_string())?;
        ws.is_smart_auto_mode = enabled;
        ws.clone()
    };
    let _ = app.emit("work_state_update", &snapshot);
    Ok(snapshot)
}

#[tauri::command]
fn trigger_sos(
    active: bool,
    reason: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkState, String> {
    let tel_snapshot = state
        .telemetry
        .lock()
        .map(|t| t.clone())
        .unwrap_or_default();
    let reason_text = reason.unwrap_or_else(|| {
        if active {
            "DTS-G1D3 緊急SOS発信".to_string()
        } else {
            String::new()
        }
    });

    let snapshot = {
        let mut ws = state.work_state.lock().map_err(|e| e.to_string())?;
        ws.is_sos = active;
        ws.sos_message = reason_text.clone();
        ws.clone()
    };
    let _ = app.emit("work_state_update", &snapshot);

    let cfg = read_app_config(&app);
    let token = cfg.telemetry_token.trim().to_string();
    if !token.is_empty() {
        thread::spawn(move || {
            if let Ok(client) = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(8))
                .build()
            {
                let payload = serde_json::json!({
                    "active": active,
                    "reason": reason_text,
                    "x": tel_snapshot.x,
                    "y": tel_snapshot.y,
                    "z": tel_snapshot.z,
                    "speed": tel_snapshot.speed.abs(),
                    "truckName": format!("{} {}", tel_snapshot.truck_brand, tel_snapshot.truck_name).trim(),
                });
                let _ = client
                    .post(format!("{}/api/desktop/sos", PORTAL_BASE_URL))
                    .header("Authorization", format!("Bearer {}", token))
                    .json(&payload)
                    .send();
            }
        });
    }

    Ok(snapshot)
}

#[tauri::command]
fn get_config(app: AppHandle) -> AppConfig {
    read_app_config(&app)
}

fn build_telemetry_port_status(state: &AppState) -> TelemetryPortStatus {
    TelemetryPortStatus {
        active_port: state.active_telemetry_port.load(Ordering::Relaxed),
        preferred_port: state.preferred_telemetry_port.load(Ordering::Relaxed),
        fallback_active: state.telemetry_port_fallback.load(Ordering::Relaxed),
        running: state.telemetry_listener_running.load(Ordering::Relaxed),
        bind_error: state
            .telemetry_bind_error
            .lock()
            .ok()
            .and_then(|g| g.clone()),
    }
}

#[tauri::command]
fn get_telemetry_port_status(state: State<'_, AppState>) -> TelemetryPortStatus {
    build_telemetry_port_status(&state)
}

#[tauri::command]
fn rebind_telemetry_port(
    port: u16,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<TelemetryPortStatus, String> {
    if port < 1024 {
        return Err("ポート番号は 1024〜65535 の範囲で指定してください。".to_string());
    }

    // Stop the previous listener cleanly before binding the new port
    if let Ok(stop_guard) = state.telemetry_listener_stop.lock() {
        stop_guard.store(true, Ordering::SeqCst);
    }
    let deadline = Instant::now() + Duration::from_millis(600);
    while state.telemetry_listener_running.load(Ordering::SeqCst) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }

    let (server, bound_port, fallback_used) = match bind_telemetry_server(port) {
        Ok(v) => v,
        Err(e) => {
            state.telemetry_listener_running.store(false, Ordering::SeqCst);
            if let Ok(mut g) = state.telemetry_bind_error.lock() {
                *g = Some(e.clone());
            }
            let status = build_telemetry_port_status(&state);
            let _ = app.emit("telemetry_port_status", &status);
            return Err(e);
        }
    };

    let mut cfg = read_app_config(&app);
    cfg.preferred_telemetry_port = port;
    write_app_config(&app, &cfg)?;

    state.preferred_telemetry_port.store(port, Ordering::Relaxed);
    state.active_telemetry_port.store(bound_port, Ordering::Relaxed);
    state.telemetry_port_fallback.store(fallback_used, Ordering::Relaxed);
    state.telemetry_listener_running.store(true, Ordering::SeqCst);
    if let Ok(mut g) = state.telemetry_bind_error.lock() {
        *g = None;
    }

    let next_stop = Arc::new(AtomicBool::new(false));
    if let Ok(mut stop_guard) = state.telemetry_listener_stop.lock() {
        *stop_guard = Arc::clone(&next_stop);
    }

    let status = build_telemetry_port_status(&state);
    spawn_telemetry_listener(
        app.clone(),
        server,
        Arc::clone(&state.telemetry),
        Arc::clone(&state.work_state),
        Arc::clone(&state.safety),
        Arc::clone(&state.recorder),
        Arc::clone(&state.academy_recorder),
        Arc::clone(&state.pending_scs_inputs),
        Arc::clone(&state.active_telemetry_port),
        Arc::clone(&state.telemetry_listener_running),
        next_stop,
    );

    let tok = cfg.telemetry_token.clone();
    let app_clone = app.clone();
    thread::spawn(move || {
        let _ = fix_plugin_config(&app_clone, &tok, bound_port);
    });

    let _ = app.emit("telemetry_port_status", &status);
    Ok(status)
}

#[tauri::command]
fn set_window_power_visibility(app: AppHandle, visible: bool) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;
    if visible {
        let wcfg = app
            .state::<window_mode::WindowModeManager>()
            .config
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let _ = window.show();
        let _ = window_mode::apply_window_display_config(&app, &wcfg);
        let _ = app.emit("window_shown", ());
    } else {
        let _ = window.hide();
    }
    Ok(())
}

#[tauri::command]
fn set_config(token: String, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let mut config = read_app_config(&app);
    config.telemetry_token = token.clone();
    write_app_config(&app, &config)?;

    let port = state.active_telemetry_port.load(Ordering::Relaxed);
    thread::spawn(move || {
        update_plugin_token(&token, port);
    });

    Ok(())
}

#[tauri::command]
fn save_app_preferences(
    preferences: AppConfig,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AppConfig, String> {
    let existing = read_app_config(&app);
    let mut merged = preferences;
    if merged.telemetry_token.trim().is_empty() && !existing.telemetry_token.trim().is_empty() {
        merged.telemetry_token = existing.telemetry_token;
    }
    // Preserve server-tracked error report dedupe state unless explicitly updated via error_reporter
    if merged.error_log.last_sent_hash.is_none() {
        merged.error_log.last_sent_hash = existing.error_log.last_sent_hash;
    }
    if merged.error_log.last_sent_unix.is_none() {
        merged.error_log.last_sent_unix = existing.error_log.last_sent_unix;
    }
    merged.update_channel = telemetry::normalize_update_channel(&merged.update_channel);
    merged.auto_update_mode = telemetry::normalize_auto_update_mode(&merged.auto_update_mode);
    merged.map_player_visibility =
        telemetry::normalize_map_player_visibility(&merged.map_player_visibility);
    merged.error_log.level = telemetry::normalize_error_log_level(&merged.error_log.level);
    merged.error_log.upload_mode =
        telemetry::normalize_error_log_upload_mode(&merged.error_log.upload_mode);
    write_app_config(&app, &merged)?;

    if let Ok(mut ws) = state.work_state.lock() {
        ws.is_smart_auto_mode = merged.smart_auto_mode;
        let snapshot = ws.clone();
        drop(ws);
        let _ = app.emit("work_state_update", &snapshot);
    }

    Ok(merged)
}

#[tauri::command]
fn flush_offline_queue(app: AppHandle, state: State<'_, AppState>) -> Result<usize, String> {
    let (_flushed, remaining) = recorder::flush_pending_uploads(&app);
    if let Ok(mut ws) = state.work_state.lock() {
        ws.pending_queue_count = remaining;
        let snapshot = ws.clone();
        drop(ws);
        let _ = app.emit("work_state_update", &snapshot);
    }
    Ok(remaining)
}

#[tauri::command]
fn send_scs_input_command(
    command: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let normalized = command.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "hazard_warning" | "beacon" | "parking_brake" | "engine_toggle" | "horn" | "wipers"
        | "lights" | "high_beam" | "door_toggle" => {
            if let Ok(mut q) = state.pending_scs_inputs.lock() {
                if q.len() >= 16 {
                    q.pop_front();
                }
                q.push_back(normalized.clone());
            }
            Ok(format!("input_queued:{}", normalized))
        }
        _ => Err(format!("未対応の入力コマンドです: {}", command)),
    }
}

#[tauri::command]
fn record_fuel_entry(
    station_type: String,
    liters: f64,
    oil_checked: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let tel_snapshot = state
        .telemetry
        .lock()
        .map(|t| t.clone())
        .unwrap_or_default();
    let mut rec = state.recorder.lock().map_err(|e| e.to_string())?;
    rec.record_fuel_entry(&app, &tel_snapshot, &station_type, liters, oil_checked);
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn record_cargo_detail(
    cargo_code: String,
    cargo_name: String,
    quantity: Option<f64>,
    weight_tons: Option<f64>,
    shipper_code: Option<String>,
    order_no: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let tel_snapshot = state
        .telemetry
        .lock()
        .map(|t| t.clone())
        .unwrap_or_default();
    let mut rec = state.recorder.lock().map_err(|e| e.to_string())?;
    rec.record_cargo_detail(
        &app,
        &tel_snapshot,
        &cargo_code,
        &cargo_name,
        quantity,
        weight_tons,
        shipper_code.as_deref(),
        order_no.as_deref(),
    );
    Ok(())
}

#[tauri::command]
fn record_daily_inspection(
    items: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkState, String> {
    let tel_snapshot = state
        .telemetry
        .lock()
        .map(|t| t.clone())
        .unwrap_or_default();
    let snapshot = {
        let mut ws = state.work_state.lock().map_err(|e| e.to_string())?;
        ws.daily_inspection_done = true;
        if let Ok(mut rec) = state.recorder.lock() {
            rec.record_daily_inspection(&app, &tel_snapshot, &items);
        }
        ws.clone()
    };
    let _ = app.emit("work_state_update", &snapshot);
    Ok(snapshot)
}

#[tauri::command]
fn set_co_driver(
    enabled: bool,
    co_driver_id: String,
    co_driver_name: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkState, String> {
    let snapshot = {
        let mut ws = state.work_state.lock().map_err(|e| e.to_string())?;
        ws.two_man_mode = enabled;
        ws.co_driver_id = if enabled {
            co_driver_id.trim().to_string()
        } else {
            String::new()
        };
        ws.co_driver_name = if enabled {
            co_driver_name.trim().to_string()
        } else {
            String::new()
        };
        if let Ok(mut rec) = state.recorder.lock() {
            rec.two_man_mode = ws.two_man_mode;
            rec.co_driver_id = ws.co_driver_id.clone();
            rec.co_driver_name = ws.co_driver_name.clone();
        }
        ws.clone()
    };
    let _ = app.emit("work_state_update", &snapshot);
    Ok(snapshot)
}

#[tauri::command]
fn record_alcohol_check(
    timing: String,
    mg_l: f64,
    passed: bool,
    device_name: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkState, String> {
    let tel_snapshot = state
        .telemetry
        .lock()
        .map(|t| t.clone())
        .unwrap_or_default();
    let norm_timing = timing.trim().to_ascii_lowercase();
    let snapshot = {
        let mut ws = state.work_state.lock().map_err(|e| e.to_string())?;
        ws.last_alcohol_mg_l = Some((mg_l * 1000.0).round() / 1000.0);
        if norm_timing == "pre" || norm_timing == "pre_departure" {
            ws.alcohol_pre_checked = passed;
        } else if norm_timing == "post" || norm_timing == "post_return" {
            ws.alcohol_post_checked = passed;
        }
        if let Ok(mut rec) = state.recorder.lock() {
            rec.record_alcohol_check(
                &app,
                &tel_snapshot,
                &norm_timing,
                mg_l,
                passed,
                device_name.as_deref(),
            );
        }
        ws.clone()
    };
    let _ = app.emit("work_state_update", &snapshot);
    Ok(snapshot)
}

#[tauri::command]
fn set_vehicle_mode(
    mode: String,
    auto_detect: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkState, String> {
    let parsed = VehicleMode::from_str_lossy(&mode);
    let mut cfg = read_app_config(&app);
    cfg.vehicle_mode = parsed.clone();
    cfg.vehicle_mode_auto = auto_detect;
    write_app_config(&app, &cfg)?;

    let snapshot = {
        let mut ws = state.work_state.lock().map_err(|e| e.to_string())?;
        ws.vehicle_mode = parsed.clone();
        ws.vehicle_mode_auto = auto_detect;
        if let Ok(mut rec) = state.recorder.lock() {
            if rec.active {
                rec.vehicle_mode = parsed;
            }
        }
        ws.clone()
    };
    let _ = app.emit("work_state_update", &snapshot);
    Ok(snapshot)
}

/// DTS-G1D/G1D3 Video 11: Soft-reset unit preserving active session, WAL, and work state.
#[tauri::command]
fn soft_reset_unit(app: AppHandle, state: State<'_, AppState>) -> Result<WorkState, String> {
    if let Ok(mut q) = state.pending_scs_inputs.lock() {
        q.clear();
    }
    let snapshot = {
        let mut ws = state.work_state.lock().map_err(|e| e.to_string())?;
        ws.pending_queue_count = recorder::count_pending_queue_files(&app);
        ws.clone()
    };
    let _ = app.emit("unit_soft_reset", &snapshot);
    let _ = app.emit("work_state_update", &snapshot);
    Ok(snapshot)
}

fn g_event_to_recorder_entry(ev: &DetectedGEvent, data: &TelemetryData) -> TachographEventEntry {
    TachographEventEntry {
        timestamp: unix_secs_to_iso8601(now_unix_secs()),
        game_time: Some(data.game_time),
        event_type: ev.kind.as_event_type().to_string(),
        severity: ev.kind.severity().to_string(),
        x: Some(ev.x),
        y: Some(ev.y),
        speed_kmh: Some(ev.speed_kmh),
        speed_limit_kmh: if ev.speed_limit_kmh > 0.0 {
            Some(ev.speed_limit_kmh)
        } else {
            None
        },
        g_force: Some(ev.g_force),
        fine_offence: None,
        fine_amount: None,
        details: Some(serde_json::json!({
            "g_long": data.g_longitudinal,
            "g_lat": data.g_lateral,
            "g_vert": data.g_vertical,
            "g_jerk": data.g_jerk,
            "cargo": data.cargo_name,
        })),
    }
}

fn spawn_telemetry_listener(
    app_handle: AppHandle,
    server: tiny_http::Server,
    server_telemetry: Arc<Mutex<TelemetryData>>,
    server_work_state: Arc<Mutex<WorkState>>,
    server_safety: Arc<Mutex<SafetyAnalyzer>>,
    server_recorder: Arc<Mutex<SessionRecorder>>,
    server_academy_recorder: Arc<Mutex<AcademyExamRecorder>>,
    pending_inputs_arc: Arc<Mutex<VecDeque<String>>>,
    active_port_arc: Arc<AtomicU16>,
    running_arc: Arc<AtomicBool>,
    stop_arc: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        running_arc.store(true, Ordering::SeqCst);
        loop {
            if stop_arc.load(Ordering::SeqCst) {
                break;
            }
            let mut request = match server.recv_timeout(Duration::from_millis(250)) {
                Ok(Some(req)) => req,
                Ok(None) => continue,
                Err(e) => {
                    eprintln!("Telemetry listener error: {}", e);
                    if stop_arc.load(Ordering::SeqCst) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                    continue;
                }
            };

            let url = request.url().to_string();

            if url.starts_with("/auth/callback") {
                let mut found_token: Option<String> = None;
                if let Some(query) = url.split('?').nth(1) {
                    for pair in query.split('&') {
                        let mut kv = pair.split('=');
                        if let (Some(k), Some(v)) = (kv.next(), kv.next()) {
                            if k == "token" && !v.is_empty() {
                                found_token = Some(v.to_string());
                            }
                        }
                    }
                }

                if let Some(token) = found_token {
                    let mut cfg = read_app_config(&app_handle);
                    cfg.telemetry_token = token.clone();
                    let _ = write_app_config(&app_handle, &cfg);

                    let token_clone = token.clone();
                    let bound_port = active_port_arc.load(Ordering::Relaxed);
                    thread::spawn(move || {
                        update_plugin_token(&token_clone, bound_port);
                    });

                    let _ = app_handle.emit("auth_success", token);

                    if let Some(window) = app_handle.get_webview_window("main") {
                        let _ = window.show();
                        let _ = window.set_focus();
                    }

                    let html = "<html><head><meta charset='utf-8'><title>認証完了</title></head><body style='background:#09090b;color:#fff;font-family:sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0;'><div style='text-align:center;'><h2 style='color:#10b981;'>ENJOYTRUCKERS デジタコ連携が完了しました</h2><p style='color:#a1a1aa;'>このタブを閉じてアプリにお戻りください。</p><script>setTimeout(()=>window.close(), 1500);</script></div></body></html>";
                    let header = tiny_http::Header::from_bytes(
                        &b"Content-Type"[..],
                        &b"text/html; charset=utf-8"[..],
                    )
                    .unwrap();
                    let response = tiny_http::Response::from_string(html).with_header(header);
                    let _ = request.respond(response);
                    continue;
                }
            }

            let mut content = String::new();
            if request.as_reader().read_to_string(&mut content).is_ok() {
                // Phase 2.5: TruckersMP GameClientSDK native plugin endpoint (10-20 Hz)
                if url.starts_with("/tmp-sdk") {
                    if let Ok(mut pkt) = serde_json::from_str::<env_detector::TmpSdkPacket>(&content) {
                        pkt.timestamp = now_unix_secs();
                        let state = app_handle.state::<AppState>();
                        if let Ok(mut slot) = state.tmp_sdk_packet.lock() {
                            *slot = Some(pkt.clone());
                        }
                        let _ = app_handle.emit("tmp_sdk_players", &pkt.players);
                        let response = tiny_http::Response::from_string("OK");
                        let _ = request.respond(response);
                    } else {
                        let response = tiny_http::Response::from_string("BAD_JSON")
                            .with_status_code(400);
                        let _ = request.respond(response);
                    }
                    continue;
                }

                if let Ok(mut parsed) = serde_json::from_str::<TelemetryData>(&content) {
                    let now_secs = now_unix_secs();
                    parsed.timestamp = now_secs;

                    let state = app_handle.state::<AppState>();
                    if let Ok(env_guard) = state.detected_env.lock() {
                        parsed.map_environment = env_guard.map_environment.clone();
                        parsed.is_truckersmp = env_guard.is_truckersmp;
                        parsed.is_convoy = env_guard.is_convoy;
                        parsed.convoy_session_id = env_guard.convoy_session_id.clone();
                        parsed.connected_server_id = env_guard.connected_server_id;
                        parsed.connected_server_name = env_guard.connected_server_name.clone();
                        parsed.connected_server_ip = env_guard.connected_server_ip.clone();
                        parsed.weather_sync = env_guard.weather_sync.clone();
                        parsed.mounted_mods = env_guard.mounted_mods.clone();
                        parsed.env_detection_source = env_guard.detection_source.clone();
                    }

                    let (jump_or_pause, new_gameplay_events) = {
                        let mut prev_paused = state
                            .prev_paused
                            .lock()
                            .map(|g| *g)
                            .unwrap_or(false);
                        let mut prev_sim = state
                            .prev_sim_time
                            .lock()
                            .map(|g| *g)
                            .unwrap_or(0.0);
                        let mut last_seq = state
                            .last_gameplay_seq
                            .lock()
                            .map(|g| *g)
                            .unwrap_or(0);

                        let sim_jump =
                            prev_sim > 0.0 && (parsed.simulation_time - prev_sim).abs() > 3.5;
                        let pause_transition = parsed.paused != prev_paused;
                        let has_ferry_or_load_ev = parsed.events.iter().any(|ev| {
                            ev.seq > last_seq
                                && (ev.id.contains("ferry")
                                    || ev.id.contains("train")
                                    || ev.id.contains("job"))
                        });

                        let mut fresh_events = Vec::new();
                        for ev in &parsed.events {
                            if ev.seq > last_seq {
                                fresh_events.push(ev.clone());
                                if ev.seq > last_seq {
                                    last_seq = ev.seq;
                                }
                            }
                        }

                        prev_paused = parsed.paused;
                        prev_sim = parsed.simulation_time;

                        if let Ok(mut g) = state.prev_paused.lock() {
                            *g = prev_paused;
                        }
                        if let Ok(mut g) = state.prev_sim_time.lock() {
                            *g = prev_sim;
                        }
                        if let Ok(mut g) = state.last_gameplay_seq.lock() {
                            *g = last_seq;
                        }

                        (
                            sim_jump || pause_transition || has_ferry_or_load_ev,
                            fresh_events,
                        )
                    };

                    if let Ok(mut lock) = server_telemetry.lock() {
                        *lock = parsed.clone();
                    }

                    if let Ok(mut ac_rec) = server_academy_recorder.lock() {
                        if ac_rec.active {
                            ac_rec.on_telemetry_sample(&parsed);
                        }
                    }

                    let mut detected_g_events: Vec<DetectedGEvent> = Vec::new();
                    let mut recorder_g_entries: Vec<TachographEventEntry> = Vec::new();
                    let mut ws_updated: Option<WorkState> = None;
                    let mut smart_proposals: Vec<SmartWorkProposal> = Vec::new();
                    let mut fine_emits: Vec<serde_json::Value> = Vec::new();

                    {
                        let mut ws = match server_work_state.lock() {
                            Ok(g) => g,
                            Err(_) => continue,
                        };

                        if ws.vehicle_mode_auto {
                            if let Some(detected_mode) = detect_vehicle_mode_from_telemetry(&parsed) {
                                if ws.vehicle_mode != detected_mode {
                                    ws.vehicle_mode = detected_mode.clone();
                                    if let Ok(mut rec) = server_recorder.lock() {
                                        if rec.active {
                                            rec.vehicle_mode = detected_mode;
                                        }
                                    }
                                    ws_updated = Some(ws.clone());
                                }
                            }
                        }

                        let (should_mark_loaded, should_propose_loading) = {
                            if let Ok(mut prev_loaded) = state.prev_cargo_loaded.lock() {
                                evaluate_cargo_loaded_transition(
                                    &mut prev_loaded,
                                    parsed.cargo_loaded,
                                )
                            } else {
                                (false, false)
                            }
                        };
                        if should_mark_loaded && !ws.is_loaded {
                            ws.is_loaded = true;
                            ws_updated = Some(ws.clone());
                        }
                        if should_propose_loading
                            && ws.status != WorkStatus::Idle
                            && ws.work_type != WorkType::Loading
                            && ws.work_type != WorkType::BusBoarding
                        {
                            let is_bus = ws.vehicle_mode == VehicleMode::Bus;
                            smart_proposals.push(SmartWorkProposal {
                                suggested_work_type: if is_bus {
                                    "bus_boarding".to_string()
                                } else {
                                    "loading".to_string()
                                },
                                reason: if is_bus {
                                    "運行開始（乗客乗車）を検知しました".to_string()
                                } else {
                                    "積荷の積込（荷積）を検知しました".to_string()
                                },
                                auto_applied: ws.is_smart_auto_mode,
                            });
                        }

                        if ws.status != WorkStatus::Idle {
                            if ws.start_odometer == 0.0 && parsed.odometer > 0.0 {
                                ws.start_odometer = parsed.odometer;
                            }
                            if parsed.speed > ws.max_speed {
                                ws.max_speed = parsed.speed;
                            }

                            if let Ok(mut safety) = server_safety.lock() {
                                if jump_or_pause {
                                    safety.notify_teleported_or_paused(parsed.simulation_time);
                                }
                                let gevs = safety.on_20hz_sample(
                                    parsed.simulation_time,
                                    parsed.paused,
                                    parsed.speed,
                                    parsed.speed_limit,
                                    parsed.x,
                                    parsed.z,
                                    parsed.g_lateral,
                                    parsed.g_vertical,
                                    parsed.g_longitudinal,
                                    ws.is_loaded,
                                );
                                for gev in gevs {
                                    recorder_g_entries
                                        .push(g_event_to_recorder_entry(&gev, &parsed));
                                    detected_g_events.push(gev);
                                }
                                sync_work_state_from_safety(&mut ws, &safety, parsed.odometer);
                            }

                            if !recorder_g_entries.is_empty() {
                                if let Ok(mut rec) = server_recorder.lock() {
                                    if rec.active {
                                        for entry in &recorder_g_entries {
                                            rec.push_event(&app_handle, entry.clone());
                                        }
                                    }
                                }
                            }
                            ws_updated = Some(ws.clone());
                        }

                        for gev in &new_gameplay_events {
                            if gev.id.contains("player.fined") {
                                let offence = gev
                                    .attributes
                                    .get("fine.offence")
                                    .or_else(|| gev.attributes.get("offence"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("traffic_offence");
                                let amount = gev
                                    .attributes
                                    .get("fine.amount")
                                    .or_else(|| gev.attributes.get("amount"))
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.0);
                                if let Ok(mut rec) = server_recorder.lock() {
                                    if rec.active {
                                        rec.record_fine(&app_handle, &parsed, offence, amount);
                                    }
                                }
                                fine_emits.push(serde_json::json!({
                                    "offence": offence,
                                    "amount": amount,
                                    "x": parsed.x,
                                    "y": parsed.z,
                                    "speedKmh": parsed.speed.abs(),
                                }));
                            } else if gev.id.contains("player.tollgate.paid") {
                                let amount = gev
                                    .attributes
                                    .get("pay.amount")
                                    .or_else(|| gev.attributes.get("amount"))
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.0);
                                if let Ok(mut rec) = server_recorder.lock() {
                                    if rec.active {
                                        rec.record_toll(&app_handle, &parsed, amount);
                                    }
                                }
                            } else if gev.id.contains("ferry") {
                                let amount = gev
                                    .attributes
                                    .get("pay.amount")
                                    .or_else(|| gev.attributes.get("amount"))
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.0);
                                if amount > 0.0 {
                                    if let Ok(mut rec) = server_recorder.lock() {
                                        if rec.active {
                                            rec.record_ferry_cost(&app_handle, &parsed, amount);
                                        }
                                    }
                                }
                                if ws.status != WorkStatus::Idle {
                                    smart_proposals.push(SmartWorkProposal {
                                        suggested_work_type: "ferry".to_string(),
                                        reason: "フェリー乗船を検知しました".to_string(),
                                        auto_applied: ws.is_smart_auto_mode,
                                    });
                                }
                            } else if gev.id.contains("train") {
                                let amount = gev
                                    .attributes
                                    .get("pay.amount")
                                    .or_else(|| gev.attributes.get("amount"))
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.0);
                                if amount > 0.0 {
                                    if let Ok(mut rec) = server_recorder.lock() {
                                        if rec.active {
                                            rec.record_ferry_cost(&app_handle, &parsed, amount);
                                        }
                                    }
                                }
                                if ws.status != WorkStatus::Idle {
                                    smart_proposals.push(SmartWorkProposal {
                                        suggested_work_type: "train".to_string(),
                                        reason: "ユーロトンネル・鉄道乗車を検知しました".to_string(),
                                        auto_applied: ws.is_smart_auto_mode,
                                    });
                                }
                            } else if gev.id.contains("job.delivered") {
                                if ws.status != WorkStatus::Idle {
                                    smart_proposals.push(SmartWorkProposal {
                                        suggested_work_type: "unloading".to_string(),
                                        reason: if ws.vehicle_mode == VehicleMode::Bus {
                                            "到着・降車完了を検知しました".to_string()
                                        } else {
                                            "配送完了（荷卸）を検知しました".to_string()
                                        },
                                        auto_applied: ws.is_smart_auto_mode,
                                    });
                                }
                            } else if gev.id.contains("job.started") {
                                if ws.status != WorkStatus::Idle {
                                    let is_bus = ws.vehicle_mode == VehicleMode::Bus;
                                    smart_proposals.push(SmartWorkProposal {
                                        suggested_work_type: if is_bus {
                                            "bus_boarding".to_string()
                                        } else {
                                            "loading".to_string()
                                        },
                                        reason: if is_bus {
                                            "運行開始（乗客乗車）を検知しました".to_string()
                                        } else {
                                            "ジョブ開始（荷積）を検知しました".to_string()
                                        },
                                        auto_applied: ws.is_smart_auto_mode,
                                    });
                                }
                            }
                        }
                    }

                    if !smart_proposals.is_empty() {
                        for prop in &smart_proposals {
                            let should_emit = {
                                if let Ok(mut last_p) = state.last_smart_proposal.lock() {
                                    should_emit_smart_proposal(
                                        &mut last_p,
                                        &prop.suggested_work_type,
                                        now_secs,
                                    )
                                } else {
                                    false
                                }
                            };
                            if should_emit {
                                if prop.auto_applied {
                                    let wt = WorkType::from_str_lossy(&prop.suggested_work_type);
                                    let _ = apply_work_transition(&app_handle, &state, wt);
                                }
                                let _ = app_handle.emit("smart_work_proposal", prop);
                            }
                        }
                    }

                    for fine in &fine_emits {
                        let _ = app_handle.emit("tachograph_fine", fine);
                    }
                    app_handle
                        .state::<dashcam::DashcamRingManager>()
                        .push_telemetry_sample(&parsed);
                    let _ = app_handle.emit("telemetry_update", &parsed);
                    for gev in &detected_g_events {
                        let _ = app_handle.emit("tachograph_g_event", gev);
                    }
                    if let Some(ref ws_snap) = ws_updated {
                        let _ = app_handle.emit("work_state_update", ws_snap);
                    }
                }
            }

            let mut resp_body = String::from("OK");
            if let Ok(mut q) = pending_inputs_arc.lock() {
                while let Some(cmd) = q.pop_front() {
                    resp_body.push_str("\nCMD:");
                    resp_body.push_str(&cmd);
                }
            }
            let response = tiny_http::Response::from_string(resp_body);
            let _ = request.respond(response);
        }
        running_arc.store(false, Ordering::SeqCst);
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let telemetry_data = Arc::new(Mutex::new(TelemetryData::default()));
    let work_state_data = Arc::new(Mutex::new(WorkState::default()));
    let safety_analyzer = Arc::new(Mutex::new(SafetyAnalyzer::new()));
    let session_recorder = Arc::new(Mutex::new(SessionRecorder::new()));
    let academy_exam_recorder = Arc::new(Mutex::new(AcademyExamRecorder::new()));

    let server_telemetry = Arc::clone(&telemetry_data);
    let server_work_state = Arc::clone(&work_state_data);
    let server_safety = Arc::clone(&safety_analyzer);
    let server_recorder = Arc::clone(&session_recorder);
    let server_academy_recorder = Arc::clone(&academy_exam_recorder);

    let ticker_telemetry = Arc::clone(&telemetry_data);
    let ticker_work_state = Arc::clone(&work_state_data);
    let ticker_safety = Arc::clone(&safety_analyzer);
    let ticker_recorder = Arc::clone(&session_recorder);

    let companion_manager = companion_server::CompanionServerManager::new(
        Arc::clone(&telemetry_data),
        Arc::clone(&work_state_data),
    );
    let overlay_manager = overlay::OverlayManager::default();
    let window_mode_manager = window_mode::WindowModeManager::default();
    let hotkey_overlay_state = Arc::clone(&overlay_manager.state);
    let hotkey_in_cab_cfg = Arc::clone(&overlay_manager.in_cab_config);
    let hotkey_in_cab_rt = Arc::clone(&overlay_manager.in_cab_runtime);

    let active_tel_port = Arc::new(AtomicU16::new(DEFAULT_TELEMETRY_PORT));
    let preferred_tel_port = Arc::new(AtomicU16::new(DEFAULT_TELEMETRY_PORT));
    let tel_port_fallback = Arc::new(AtomicBool::new(false));
    let tel_listener_running = Arc::new(AtomicBool::new(false));
    let tel_bind_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let tel_listener_stop = Arc::new(AtomicBool::new(false));
    let pending_scs_inputs: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
    let detected_env: Arc<Mutex<env_detector::DetectedEnvironment>> = Arc::new(Mutex::new(
        env_detector::DetectedEnvironment::unknown(),
    ));
    let tmp_sdk_packet: Arc<Mutex<Option<env_detector::TmpSdkPacket>>> =
        Arc::new(Mutex::new(None));
    let poller_env = Arc::clone(&detected_env);
    let poller_sdk = Arc::clone(&tmp_sdk_packet);
    let poller_tel = Arc::clone(&telemetry_data);

    let setup_active_port = Arc::clone(&active_tel_port);
    let setup_preferred_port = Arc::clone(&preferred_tel_port);
    let setup_fallback = Arc::clone(&tel_port_fallback);
    let setup_running = Arc::clone(&tel_listener_running);
    let setup_bind_err = Arc::clone(&tel_bind_error);
    let setup_stop = Arc::clone(&tel_listener_stop);
    let setup_pending_inputs = Arc::clone(&pending_scs_inputs);

    let in_game_bridge_mgr = in_game_bridge::InGameBridgeManager::default();
    let bridge_options = Arc::clone(&in_game_bridge_mgr.options);
    let bridge_status = Arc::clone(&in_game_bridge_mgr.status);

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            app.state::<auto_updater::AutoUpdaterManager>()
                .record_user_activity();
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
                let _ = app.emit("window_shown", ());
            }
        }))
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init());

    let self_updater_enabled =
        !cfg!(feature = "store") && !plugin_manager::is_store_distribution();
    #[cfg(not(feature = "store"))]
    if !plugin_manager::is_store_distribution() {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }

    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .manage(AppState {
            telemetry: telemetry_data,
            work_state: work_state_data,
            safety: safety_analyzer,
            recorder: session_recorder,
            academy_recorder: academy_exam_recorder,
            last_tick: Mutex::new(Instant::now()),
            prev_paused: Mutex::new(false),
            prev_sim_time: Mutex::new(0.0),
            prev_cargo_loaded: Mutex::new(None),
            last_gameplay_seq: Mutex::new(0),
            last_smart_proposal: Mutex::new((None, 0)),
            active_telemetry_port: active_tel_port,
            preferred_telemetry_port: preferred_tel_port,
            telemetry_port_fallback: tel_port_fallback,
            telemetry_listener_running: tel_listener_running,
            telemetry_bind_error: tel_bind_error,
            telemetry_listener_stop: Mutex::new(tel_listener_stop),
            pending_scs_inputs,
            detected_env,
            tmp_sdk_packet,
        })
        .manage(overlay_manager)
        .manage(in_game_bridge_mgr)
        .manage(window_mode_manager)
        .manage(companion_manager)
        .manage(hardware_peripherals::PeripheralManager::default())
        .manage(dashcam::DashcamRingManager::default())
        .manage(geofence::GeofenceManager::default())
        .manage(game_audio::GameAudioManager::default())
        .manage(native_capture::NativeCaptureManager::default())
        .manage(auto_updater::AutoUpdaterManager::new(
            env!("CARGO_PKG_VERSION").to_string(),
            self_updater_enabled,
        ))
        .setup(move |app| {
            error_reporter::install_panic_hook(&app.handle());
            app.manage(local_3d_cache::Local3dManager::start(app.handle()));
            let args: Vec<String> = std::env::args().collect();
            let start_minimized = args.contains(&"--minimized".to_string())
                || auto_updater::consume_restore_hidden_marker(&app.handle());
            if start_minimized {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }

            let show_i = MenuItem::with_id(app, "show", "デジタコを表示", true, None::<&str>)?;
            let manual_power_i = MenuItem::with_id(
                app,
                "manual_power_on",
                "手動電源ON（設定を開く）",
                true,
                None::<&str>,
            )?;
            let overlay_mode_i = MenuItem::with_id(
                app,
                "toggle_overlay_mode",
                "透過オーバーレイ切替",
                true,
                None::<&str>,
            )?;
            let overlay_ct_i = MenuItem::with_id(
                app,
                "toggle_click_through",
                "クリック透過切替 (Ctrl+1)",
                true,
                None::<&str>,
            )?;
            let reset_win_i = MenuItem::with_id(
                app,
                "reset_window_normal",
                "通常ウィンドウに戻す（緊急復帰）",
                true,
                None::<&str>,
            )?;
            let quit_i = MenuItem::with_id(app, "quit", "終了", true, None::<&str>)?;
            let menu = Menu::with_items(
                app,
                &[
                    &show_i,
                    &manual_power_i,
                    &overlay_mode_i,
                    &overlay_ct_i,
                    &reset_win_i,
                    &quit_i,
                ],
            )?;

            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "quit" => {
                        app.exit(0);
                    }
                    "show" => {
                        app.state::<auto_updater::AutoUpdaterManager>()
                            .record_user_activity();
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                            let _ = app.emit("window_shown", ());
                        }
                    }
                    "manual_power_on" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                        let _ = app.emit("manual_power_override", true);
                    }
                    "toggle_overlay_mode" => {
                        let _ = overlay::toggle_overlay_mode_internal(app);
                    }
                    "toggle_click_through" => {
                        let _ = overlay::toggle_click_through_internal(app);
                    }
                    "reset_window_normal" => {
                        let _ = overlay::reset_window_to_normal_internal(app);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        app.state::<auto_updater::AutoUpdaterManager>()
                            .record_user_activity();
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                            let _ = app.emit("window_shown", ());
                        }
                    }
                })
                .build(app)?;

            let mut init_cfg = read_app_config(&app.handle());
            if telemetry::migrate_legacy_in_cab_hotkeys(&mut init_cfg.in_cab) {
                let _ = write_app_config(&app.handle(), &init_cfg);
            }
            let init_token = init_cfg.telemetry_token.clone();

            // Load persisted overlay / in-cab / window display settings
            // Keep the startup window in normal 800x480 interactive mode until a game is detected.
            {
                let ov_mgr = app.state::<overlay::OverlayManager>();
                if let Ok(mut g) = ov_mgr.state.lock() {
                    g.opacity = init_cfg.overlay_opacity.clamp(0.25, 1.0);
                }
                if let Ok(mut g) = ov_mgr.in_cab_config.lock() {
                    *g = init_cfg.in_cab.clone();
                }

                let wmgr = app.state::<window_mode::WindowModeManager>();
                if let Ok(mut g) = wmgr.config.lock() {
                    *g = init_cfg.window_display.clone();
                }
                app.state::<dashcam::DashcamRingManager>()
                    .load_config_and_index(&app.handle(), init_cfg.dashcam.clone());
                if init_cfg.window_display.always_fullscreen
                    || init_cfg.window_display.window_locked
                    || init_cfg.window_display.borderless_fixed
                    || init_cfg.window_display.target_monitor_name.is_some()
                    || init_cfg.window_display.always_on_top
                {
                    let _ = window_mode::apply_window_display_config(
                        &app.handle(),
                        &init_cfg.window_display,
                    );
                }
            }

            {
                let app_state = app.state::<AppState>();
                if let Ok(mut rec) = app_state.recorder.lock() {
                    rec.recover_wal_on_startup(&app.handle());
                }
                if let Ok(mut ws) = app_state.work_state.lock() {
                    ws.is_smart_auto_mode = init_cfg.smart_auto_mode;
                    ws.vehicle_mode = init_cfg.vehicle_mode.clone();
                    ws.vehicle_mode_auto = init_cfg.vehicle_mode_auto;
                    ws.pending_queue_count = recorder::count_pending_queue_files(&app.handle());
                    if let Ok(rec) = app_state.recorder.lock() {
                        ws.active_session_id = rec.session_id.clone();
                        if rec.active {
                            ws.vehicle_mode = rec.vehicle_mode.clone();
                            if let Some(ref cur) = rec.current_work {
                                ws.work_type = cur.work_type.clone();
                                ws.road_type = cur.road_type.clone();
                                ws.is_loaded = cur.is_loaded;
                                ws.status = work_type_to_status(&cur.work_type);
                                ws.work_status_label = cur.work_type.ja_label().to_string();
                            } else {
                                ws.status = WorkStatus::Working;
                                ws.work_type = WorkType::Driving;
                                ws.work_status_label = WorkType::Driving.ja_label().to_string();
                            }
                            ws.start_odometer = rec.start_odometer;
                        }
                    };
                };
            }

            if init_cfg.lan_companion_enabled {
                let comp = app.state::<companion_server::CompanionServerManager>();
                comp.preferred_port
                    .store(init_cfg.preferred_companion_port, Ordering::Relaxed);
                comp.pin_enabled
                    .store(init_cfg.companion_pin_enabled, Ordering::Relaxed);
                if let Ok(mut g) = comp.pin_code.lock() {
                    *g = init_cfg.companion_pin_code.clone();
                }
                let _ = companion_server::start_companion_loop(
                    app.handle().clone(),
                    Arc::clone(&comp.running),
                    Arc::clone(&comp.active_port),
                    Arc::clone(&comp.preferred_port),
                    Arc::clone(&comp.fallback_active),
                    Arc::clone(&comp.active_sse_clients),
                    Arc::clone(&comp.pin_enabled),
                    Arc::clone(&comp.pin_code),
                    Arc::clone(&comp.valid_sessions),
                    Arc::clone(&comp.telemetry),
                    Arc::clone(&comp.work_state),
                    Arc::clone(&comp.ui_state),
                );
            }

            overlay::spawn_alt_d_hotkey_listener(
                app.handle().clone(),
                hotkey_overlay_state,
                hotkey_in_cab_cfg,
                hotkey_in_cab_rt,
            );

            let initial_dx11_enabled = plugin_manager::get_plugin_dx11_enabled().unwrap_or(true);
            if let Ok(mut opts) = bridge_options.lock() {
                opts.dx11_plugin_enabled = initial_dx11_enabled;
            }
            if let Ok(mut st) = bridge_status.lock() {
                st.dx11_plugin_enabled = initial_dx11_enabled;
            }
            in_game_bridge::spawn_in_game_bridge_loop(
                app.handle().clone(),
                bridge_options,
                bridge_status,
            );

            #[cfg(not(feature = "store"))]
            if !plugin_manager::is_store_distribution() {
                app.state::<auto_updater::AutoUpdaterManager>().update_status(
                    &app.handle(),
                    |st| {
                        st.channel = telemetry::normalize_update_channel(&init_cfg.update_channel);
                        st.auto_update_mode =
                            telemetry::normalize_auto_update_mode(&init_cfg.auto_update_mode);
                        if st.auto_update_mode == "off" {
                            st.phase = "disabled".to_string();
                        }
                    },
                );
                auto_updater::spawn_auto_updater_loop(app.handle().clone());
            }

            error_reporter::maybe_auto_upload_on_startup(app.handle().clone());

            // Bind local telemetry HTTP receiver with automatic port fallback
            let pref_port = init_cfg.preferred_telemetry_port;
            setup_preferred_port.store(pref_port, Ordering::Relaxed);
            let bound_port_for_startup = match bind_telemetry_server(pref_port) {
                Ok((server, bound_port, fallback_used)) => {
                    setup_active_port.store(bound_port, Ordering::Relaxed);
                    setup_fallback.store(fallback_used, Ordering::Relaxed);
                    setup_running.store(true, Ordering::SeqCst);
                    if let Ok(mut g) = setup_bind_err.lock() {
                        *g = None;
                    }
                    let status = TelemetryPortStatus {
                        active_port: bound_port,
                        preferred_port: pref_port,
                        fallback_active: fallback_used,
                        running: true,
                        bind_error: None,
                    };
                    let _ = app.handle().emit("telemetry_port_status", &status);
                    spawn_telemetry_listener(
                        app.handle().clone(),
                        server,
                        server_telemetry,
                        server_work_state,
                        server_safety,
                        server_recorder,
                        server_academy_recorder,
                        Arc::clone(&setup_pending_inputs),
                        Arc::clone(&setup_active_port),
                        Arc::clone(&setup_running),
                        Arc::clone(&setup_stop),
                    );
                    bound_port
                }
                Err(e) => {
                    eprintln!("Failed to bind local telemetry listener: {}", e);
                    setup_running.store(false, Ordering::SeqCst);
                    if let Ok(mut g) = setup_bind_err.lock() {
                        *g = Some(e.clone());
                    }
                    let status = TelemetryPortStatus {
                        active_port: pref_port,
                        preferred_port: pref_port,
                        fallback_active: false,
                        running: false,
                        bind_error: Some(e),
                    };
                    let _ = app.handle().emit("telemetry_port_status", &status);
                    pref_port
                }
            };

            let startup_handle = app.handle().clone();
            thread::spawn(move || {
                let _ = fix_plugin_config(&startup_handle, &init_token, bound_port_for_startup);
                let (_flushed, remaining) = recorder::flush_pending_uploads(&startup_handle);
                let state = startup_handle.state::<AppState>();
                if let Ok(mut ws) = state.work_state.lock() {
                    ws.pending_queue_count = remaining;
                };
            });

            // 3s local environment detector poller (DLL + game.log + TMP logs + SDK packet)
            let env_handle = app.handle().clone();
            thread::spawn(move || loop {
                let (game_hint, mp_offset) = poller_tel
                    .lock()
                    .map(|t| (t.game.clone(), t.multiplayer_time_offset))
                    .unwrap_or_default();
                let sdk_snap = poller_sdk.lock().ok().and_then(|g| g.clone());
                let detected =
                    env_detector::detect_local_environment(&game_hint, mp_offset, sdk_snap.as_ref());
                let changed = if let Ok(mut cur) = poller_env.lock() {
                    let diff = cur.map_environment != detected.map_environment
                        || cur.is_truckersmp != detected.is_truckersmp
                        || cur.is_convoy != detected.is_convoy
                        || cur.connected_server_id != detected.connected_server_id
                        || cur.connected_server_name != detected.connected_server_name
                        || cur.weather_sync != detected.weather_sync
                        || cur.detection_source != detected.detection_source;
                    *cur = detected.clone();
                    diff
                } else {
                    false
                };
                if changed {
                    let _ = env_handle.emit("environment_detected", &detected);
                }
                thread::sleep(Duration::from_secs(3));
            });

            // 1Hz Tick Engine (430 rule, continuous drive, adaptive trace, periodic queue flush)
            let ticker_handle = app.handle().clone();
            thread::spawn(move || {
                let mut flush_tick_counter: u64 = 0;
                loop {
                    thread::sleep(Duration::from_secs(1));
                    flush_tick_counter = flush_tick_counter.wrapping_add(1);

                    let state = ticker_handle.state::<AppState>();
                    let elapsed = {
                        let mut last_tick = match state.last_tick.lock() {
                            Ok(g) => g,
                            Err(_) => continue,
                        };
                        let now = Instant::now();
                        let secs = now.duration_since(*last_tick).as_secs();
                        if secs >= 1 {
                            *last_tick += Duration::from_secs(secs);
                            secs
                        } else {
                            0
                        }
                    };

                    if elapsed == 0 {
                        continue;
                    }

                    let tel_snapshot = ticker_telemetry
                        .lock()
                        .map(|t| t.clone())
                        .unwrap_or_default();

                    let mut new_430_violation: Option<TachographEventEntry> = None;
                    let mut new_safety_alerts: Vec<DetectedSafetyAlert> = Vec::new();
                    let mut ws_emit_snapshot: Option<WorkState> = None;

                    {
                        let mut ws = match ticker_work_state.lock() {
                            Ok(g) => g,
                            Err(_) => continue,
                        };

                        if ws.status != WorkStatus::Idle {
                            match ws.status {
                                WorkStatus::Working => ws.work_seconds += elapsed,
                                WorkStatus::Resting => ws.rest_seconds += elapsed,
                                WorkStatus::Idle => {}
                            }
                            if !(tel_snapshot.paused && ws.work_type.is_driving_work()) {
                                ws.active_work_elapsed_seconds += elapsed;
                            }

                            let mut g_lat = tel_snapshot.g_lateral;
                            let mut g_vert = tel_snapshot.g_vertical;
                            let mut g_long = tel_snapshot.g_longitudinal;

                            if let Ok(mut safety) = ticker_safety.lock() {
                                let was_violation = safety.is_430_violation;
                                let is_working = ws.status != WorkStatus::Idle;
                                let is_driving_work = ws.work_type.is_driving_work();
                                new_safety_alerts = safety.on_1hz_tick(
                                    is_working,
                                    tel_snapshot.paused,
                                    is_driving_work,
                                    tel_snapshot.speed,
                                    tel_snapshot.speed_limit,
                                    tel_snapshot.engine_rpm,
                                    tel_snapshot.rpm_limit,
                                    tel_snapshot.engine_enabled,
                                    tel_snapshot.wheel_offroad,
                                    elapsed,
                                );
                                g_lat = safety.smoothed_g_lat;
                                g_vert = safety.smoothed_g_vert;
                                g_long = safety.smoothed_g_long;
                                sync_work_state_from_safety(&mut ws, &safety, tel_snapshot.odometer);

                                if safety.is_430_violation && !was_violation {
                                    new_430_violation = Some(TachographEventEntry {
                                        timestamp: unix_secs_to_iso8601(now_unix_secs()),
                                        game_time: Some(tel_snapshot.game_time),
                                        event_type: "violation_430".to_string(),
                                        severity: "critical".to_string(),
                                        x: Some(tel_snapshot.x),
                                        y: Some(tel_snapshot.z),
                                        speed_kmh: Some(tel_snapshot.speed.abs()),
                                        speed_limit_kmh: if tel_snapshot.speed_limit > 0.0 {
                                            Some(tel_snapshot.speed_limit)
                                        } else {
                                            None
                                        },
                                        g_force: None,
                                        fine_offence: None,
                                        fine_amount: None,
                                        details: Some(serde_json::json!({
                                            "continuous_driving_sec": safety.continuous_driving_sec,
                                            "break_bank_sec": safety.break_bank_sec,
                                            "violation_430_count": safety.violation_430_count,
                                        })),
                                    });
                                }
                            }

                            if let Ok(mut rec) = ticker_recorder.lock() {
                                if rec.active {
                                    rec.update_metadata_from_telemetry(&tel_snapshot);
                                    rec.maybe_record_trace_sample(
                                        &tel_snapshot,
                                        &ws.work_type,
                                        g_lat,
                                        g_vert,
                                        g_long,
                                    );
                                    rec.flush_trace_batch_if_needed(&ticker_handle);
                                    if let Some(ref ev) = new_430_violation {
                                        rec.push_event(&ticker_handle, ev.clone());
                                    }
                                    for alert in &new_safety_alerts {
                                        rec.push_event(
                                            &ticker_handle,
                                            TachographEventEntry {
                                                timestamp: unix_secs_to_iso8601(now_unix_secs()),
                                                game_time: Some(tel_snapshot.game_time),
                                                event_type: alert.kind.as_event_type().to_string(),
                                                severity: alert.severity.clone(),
                                                x: Some(tel_snapshot.x),
                                                y: Some(tel_snapshot.z),
                                                speed_kmh: Some(alert.speed_kmh),
                                                speed_limit_kmh: if alert.speed_limit_kmh > 0.0 {
                                                    Some(alert.speed_limit_kmh)
                                                } else {
                                                    None
                                                },
                                                g_force: None,
                                                fine_offence: None,
                                                fine_amount: None,
                                                details: Some(serde_json::json!({
                                                    "message": alert.message,
                                                    "value": alert.value,
                                                    "threshold": alert.threshold,
                                                })),
                                            },
                                        );
                                    }
                                }
                            }

                            ws_emit_snapshot = Some(ws.clone());
                        }
                    }

                    if let Some(ref ev) = new_430_violation {
                        let _ = ticker_handle.emit("tachograph_430_violation", ev);
                    }
                    for alert in &new_safety_alerts {
                        let _ = ticker_handle.emit("tachograph_safety_alert", alert);
                    }
                    if let Some(snapshot) = ws_emit_snapshot {
                        let _ = ticker_handle.emit("work_state_update", snapshot);
                    }

                    if flush_tick_counter % 60 == 0 {
                        let pending = recorder::count_pending_queue_files(&ticker_handle);
                        if pending > 0 {
                            let (_flushed, remaining) =
                                recorder::flush_pending_uploads(&ticker_handle);
                            if let Ok(mut ws) = ticker_work_state.lock() {
                                ws.pending_queue_count = remaining;
                            }
                        }
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                let _ = window.app_handle().emit("reset_view", ());
                let _ = window.hide();
                api.prevent_close();
            }
            tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                window_mode::snap_back_if_locked(window.app_handle());
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_telemetry,
            get_detected_environment,
            get_nearby_tmp_players,
            get_work_state,
            auto_updater::get_auto_updater_status,
            auto_updater::notify_user_activity,
            auto_updater::trigger_update_check,
            auto_updater::set_updater_preferences,
            auto_updater::install_available_update,
            error_reporter::get_error_log_config,
            error_reporter::save_error_log_config,
            error_reporter::preview_error_log_bundle,
            error_reporter::send_error_log_report,
            error_reporter::report_frontend_error,
            set_work_status,
            set_detailed_work_type,
            set_road_type,
            set_loaded_state,
            set_smart_auto_mode,
            trigger_sos,
            get_config,
            set_config,
            save_app_preferences,
            flush_offline_queue,
            send_scs_input_command,
            record_fuel_entry,
            record_cargo_detail,
            record_daily_inspection,
            set_co_driver,
            record_alcohol_check,
            set_vehicle_mode,
            soft_reset_unit,
            get_telemetry_port_status,
            rebind_telemetry_port,
            set_window_power_visibility,
            plugin_manager::detect_installed_dlcs,
            plugin_manager::get_distribution_info,
            plugin_manager::run_system_diagnostics,
            plugin_manager::repair_plugin_installation,
            plugin_manager::install_plugin_to_directory,
            plugin_manager::get_plugin_dx11_enabled,
            plugin_manager::set_plugin_dx11_enabled,
            overlay::get_overlay_state,
            overlay::set_overlay_mode,
            overlay::set_overlay_opacity,
            overlay::toggle_overlay_mode,
            overlay::toggle_overlay_click_through,
            overlay::reset_window_to_normal,
            overlay::get_in_cab_config,
            overlay::set_in_cab_config,
            overlay::save_in_cab_profile,
            overlay::set_in_cab_runtime_state,
            overlay::enter_in_game_interaction,
            overlay::exit_in_game_interaction,
            overlay::set_in_game_interaction_pinned,
            overlay::check_game_display_mode,
            in_game_bridge::get_in_game_render_status,
            in_game_bridge::set_in_game_render_options,
            in_game_bridge::cycle_in_game_nav_target,
            in_game_bridge::reset_in_game_extra_screen,
            in_game_bridge::select_in_game_nav_target,
            in_game_bridge::set_in_game_capture_crop,
            window_mode::list_monitors,
            window_mode::get_window_display_config,
            window_mode::set_window_display_config,
            window_mode::save_window_layout_preset,
            window_mode::apply_window_layout_preset,
            window_mode::delete_window_layout_preset,
            window_mode::toggle_fullscreen,
            window_mode::toggle_window_lock,
            city_extractor::sync_official_cities,
            earth_sync::earth_scan_sources,
            earth_sync::earth_extract_and_lan_sync,
            companion_server::get_companion_info,
            companion_server::set_lan_companion_enabled,
            companion_server::set_companion_pin_config,
            companion_server::sync_companion_ui_state,
            hardware_peripherals::scan_hardware_peripherals,
            hardware_peripherals::get_peripheral_config,
            hardware_peripherals::save_peripheral_config,
            hardware_peripherals::test_peripheral_device,
            hardware_peripherals::read_ic_card_hash,
            hardware_peripherals::poll_alcohol_watch_folder,
            hardware_peripherals::trigger_six_status_switch,
            dashcam::capture_dashcam_screenshot,
            dashcam::get_dashcam_config,
            dashcam::save_dashcam_config,
            dashcam::save_dashcam_mirror_roi,
            dashcam::start_dashcam_ring,
            dashcam::stop_dashcam_ring,
            dashcam::get_dashcam_runtime_metrics,
            dashcam::trigger_dashcam_clip,
            dashcam::extract_dashcam_clip_for_time,
            dashcam::upload_dashcam_clip_to_portal,
            dashcam::poll_and_fulfill_dashcam_fetch_requests,
            dashcam::list_local_dashcam_clips,
            geofence::set_geofence_zones,
            geofence::get_geofence_zones,
            academy_exam::inspect_academy_environment,
            academy_exam::start_academy_exam_telemetry,
            academy_exam::stop_academy_exam_telemetry,
            academy_exam::get_academy_exam_live_stats,
            academy_exam::academy_video_begin,
            academy_exam::academy_video_append_chunk,
            academy_exam::academy_video_finalize,
            academy_exam::academy_upload_submission,
            academy_exam::academy_cleanup_local_video,
            academy_exam::detect_recording_profile,
            game_audio::start_game_audio_capture,
            game_audio::stop_game_audio_capture,
            native_capture::probe_ets2_window,
            native_capture::start_native_academy_recording,
            native_capture::capture_native_academy_frame,
            native_capture::stop_native_academy_recording,
            local_3d_cache::get_local_3d_status,
            local_3d_cache::set_local_3d_settings,
            local_3d_cache::clear_local_3d_cache,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn bind_telemetry_server_falls_back_when_preferred_port_is_occupied() {
        let blocker = TcpListener::bind("127.0.0.1:0").expect("bind blocker");
        let blocked_port = blocker.local_addr().expect("local_addr").port();

        let (server, bound_port, fallback_used) =
            bind_telemetry_server(blocked_port).expect("fallback bind must succeed");
        assert!(fallback_used);
        assert_ne!(bound_port, blocked_port);
        assert!((TELEMETRY_FALLBACK_START..=TELEMETRY_FALLBACK_END).contains(&bound_port));
        drop(server);
        drop(blocker);
    }

    #[test]
    fn detect_cargo_loaded_rising_edge_allows_manual_empty_override() {
        let mut prev = false;
        assert!(!detect_cargo_loaded_rising_edge(&mut prev, false));
        // Transition false -> true triggers auto loaded once
        assert!(detect_cargo_loaded_rising_edge(&mut prev, true));
        // While cargo_loaded stays true, manual empty toggle must NOT be overwritten
        assert!(!detect_cargo_loaded_rising_edge(&mut prev, true));
        assert!(!detect_cargo_loaded_rising_edge(&mut prev, true));
        // Unload then load again triggers rising edge for the next job
        assert!(!detect_cargo_loaded_rising_edge(&mut prev, false));
        assert!(detect_cargo_loaded_rising_edge(&mut prev, true));
    }

    #[test]
    fn evaluate_cargo_loaded_transition_syncs_silently_on_first_packet_and_proposes_on_new_load() {
        let mut prev: Option<bool> = None;
        // First packet already loaded -> mark loaded silently, do NOT emit loading proposal
        assert_eq!(evaluate_cargo_loaded_transition(&mut prev, true), (true, false));
        assert_eq!(prev, Some(true));
        // Repeated loaded packets -> keep manual empty override intact, no proposal
        assert_eq!(evaluate_cargo_loaded_transition(&mut prev, true), (false, false));
        // Unload -> false
        assert_eq!(evaluate_cargo_loaded_transition(&mut prev, false), (false, false));
        // Subsequent load false -> true -> mark loaded AND propose loading
        assert_eq!(evaluate_cargo_loaded_transition(&mut prev, true), (true, true));
    }

    #[test]
    fn should_emit_smart_proposal_throttles_same_type_only() {
        let mut last: (Option<String>, u64) = (None, 0);
        assert!(should_emit_smart_proposal(&mut last, "unloading", 100));
        // Same work type within 10s -> throttled
        assert!(!should_emit_smart_proposal(&mut last, "unloading", 105));
        // Different work type within 10s (unloading -> loading) -> allowed immediately
        assert!(should_emit_smart_proposal(&mut last, "loading", 106));
        // Same work type after 10s -> allowed
        assert!(should_emit_smart_proposal(&mut last, "loading", 116));
    }
}
