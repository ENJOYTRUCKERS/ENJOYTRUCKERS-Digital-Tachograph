use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::net::UdpSocket;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tiny_http::{Header, Method, Response, Server};

use crate::telemetry::{read_app_config, TelemetryData, WorkState, WorkType};

pub const DEFAULT_COMPANION_PORT: u16 = 3002;
pub const COMPANION_FALLBACK_START: u16 = 39202;
pub const COMPANION_FALLBACK_END: u16 = 39220;
pub const MAX_SSE_CLIENTS: usize = 8;

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CompanionInfo {
    pub running: bool,
    pub port: u16,
    pub preferred_port: u16,
    pub fallback_active: bool,
    pub url: Option<String>,
    pub lan_ip: Option<String>,
    pub connected_clients: usize,
    pub pin_enabled: bool,
    pub pin_code: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct CompanionUiState {
    pub current_view: String,
    pub driving_pattern: String,
    pub driver_display_name: String,
    pub is_online: bool,
    pub power_state: String,
    pub shutdown_countdown_sec: Option<u32>,
    pub alarm_minutes_remaining: Option<u32>,
    pub feature_flags: serde_json::Value,
    pub dispatch_orders: serde_json::Value,
    pub office_messages: serde_json::Value,
    pub version: u64,
}

pub struct CompanionServerManager {
    pub running: Arc<AtomicBool>,
    pub active_port: Arc<AtomicU16>,
    pub preferred_port: Arc<AtomicU16>,
    pub fallback_active: Arc<AtomicBool>,
    pub active_sse_clients: Arc<AtomicUsize>,
    pub pin_enabled: Arc<AtomicBool>,
    pub pin_code: Arc<Mutex<String>>,
    pub valid_sessions: Arc<Mutex<HashSet<String>>>,
    pub telemetry: Arc<Mutex<TelemetryData>>,
    pub work_state: Arc<Mutex<WorkState>>,
    pub ui_state: Arc<Mutex<CompanionUiState>>,
}

impl CompanionServerManager {
    pub fn new(
        telemetry: Arc<Mutex<TelemetryData>>,
        work_state: Arc<Mutex<WorkState>>,
    ) -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            active_port: Arc::new(AtomicU16::new(DEFAULT_COMPANION_PORT)),
            preferred_port: Arc::new(AtomicU16::new(DEFAULT_COMPANION_PORT)),
            fallback_active: Arc::new(AtomicBool::new(false)),
            active_sse_clients: Arc::new(AtomicUsize::new(0)),
            pin_enabled: Arc::new(AtomicBool::new(false)),
            pin_code: Arc::new(Mutex::new(String::new())),
            valid_sessions: Arc::new(Mutex::new(HashSet::new())),
            telemetry,
            work_state,
            ui_state: Arc::new(Mutex::new(CompanionUiState {
                current_view: "pre_departure".to_string(),
                driving_pattern: "A".to_string(),
                power_state: "on".to_string(),
                ..Default::default()
            })),
        }
    }
}

pub fn detect_lan_ip() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let addr = socket.local_addr().ok()?;
    let ip = addr.ip().to_string();
    if ip == "0.0.0.0" || ip == "127.0.0.1" {
        None
    } else {
        Some(ip)
    }
}

pub fn bind_companion_server(preferred: u16) -> Result<(Server, u16, bool), String> {
    let primary = if preferred >= 1024 {
        preferred
    } else {
        DEFAULT_COMPANION_PORT
    };
    if let Ok(srv) = Server::http(format!("0.0.0.0:{}", primary)) {
        return Ok((srv, primary, false));
    }
    let mut last_err = String::new();
    for port in COMPANION_FALLBACK_START..=COMPANION_FALLBACK_END {
        if port == primary {
            continue;
        }
        match Server::http(format!("0.0.0.0:{}", port)) {
            Ok(srv) => return Ok((srv, port, true)),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(format!(
        "LANコンパニオンポート ({} および {}..={}) の確保に失敗しました: {}",
        primary, COMPANION_FALLBACK_START, COMPANION_FALLBACK_END, last_err
    ))
}

pub fn is_allowed_companion_action(action: &str) -> bool {
    matches!(
        action,
        "set_detailed_work_type"
            | "set_road_type"
            | "set_loaded_state"
            | "set_smart_auto_mode"
            | "trigger_sos"
            | "send_scs_input_command"
            | "capture_dashcam"
            | "set_ui_view"
            | "set_driving_pattern"
            | "set_alarm_minutes"
            | "set_manual_power_override"
    )
}

pub fn sanitize_static_asset_path(raw_url: &str) -> Option<String> {
    let path_part = raw_url.split('?').next().unwrap_or("/");
    let lower = path_part.to_ascii_lowercase();
    if lower.contains("%2e") || lower.contains("%5c") || lower.contains('\\') || lower.contains('\0') {
        return None;
    }
    let trimmed = path_part.trim_start_matches('/');
    if trimmed.is_empty() {
        return Some("index.html".to_string());
    }
    let mut clean_segments = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return None;
        }
        clean_segments.push(seg);
    }
    if clean_segments.is_empty() {
        Some("index.html".to_string())
    } else {
        Some(clean_segments.join("/"))
    }
}

fn guess_content_type(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if lower.ends_with(".js") || lower.ends_with(".mjs") {
        "application/javascript; charset=utf-8"
    } else if lower.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if lower.ends_with(".json") {
        "application/json; charset=utf-8"
    } else if lower.ends_with(".svg") {
        "image/svg+xml"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".ico") {
        "image/x-icon"
    } else if lower.ends_with(".mp3") {
        "audio/mpeg"
    } else if lower.ends_with(".wav") {
        "audio/wav"
    } else if lower.ends_with(".woff2") {
        "font/woff2"
    } else if lower.ends_with(".woff") {
        "font/woff"
    } else {
        "application/octet-stream"
    }
}

fn resolve_asset_bytes(app: &AppHandle, rel_path: &str) -> Option<(Vec<u8>, &'static str)> {
    let lookup = rel_path.trim_start_matches('/');
    if let Some(asset) = app.asset_resolver().get(lookup.to_string()) {
        return Some((asset.bytes.to_vec(), guess_content_type(lookup)));
    }
    // Development fallback when running via `tauri dev`
    let dev_candidates = [
        PathBuf::from("apps/desktop/dist").join(lookup),
        PathBuf::from("../dist").join(lookup),
        PathBuf::from("dist").join(lookup),
    ];
    for candidate in dev_candidates {
        if candidate.is_file() {
            if let Ok(bytes) = fs::read(&candidate) {
                return Some((bytes, guess_content_type(lookup)));
            }
        }
    }
    None
}

pub fn sanitize_telemetry_for_companion(tel: &TelemetryData) -> serde_json::Value {
    let mut val = serde_json::to_value(tel).unwrap_or_else(|_| serde_json::json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.remove("token");
    }
    val
}

pub fn build_bootstrap_payload(
    tel: &TelemetryData,
    ws: &WorkState,
    ui: &CompanionUiState,
    connected_clients: usize,
) -> serde_json::Value {
    serde_json::json!({
        "telemetry": sanitize_telemetry_for_companion(tel),
        "workState": ws,
        "uiState": ui,
        "connectedClients": connected_clients,
    })
}

fn json_header() -> Header {
    Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap()
}

fn extract_cookie_session(req: &tiny_http::Request) -> Option<String> {
    for h in req.headers() {
        if h.field.as_str().as_str().eq_ignore_ascii_case("cookie") {
            for part in h.value.as_str().split(';') {
                let mut kv = part.trim().splitn(2, '=');
                if let (Some(k), Some(v)) = (kv.next(), kv.next()) {
                    if k.trim() == "ejts_comp_sid" && !v.trim().is_empty() {
                        return Some(v.trim().to_string());
                    }
                }
            }
        }
    }
    None
}

fn is_request_authorized(
    req: &tiny_http::Request,
    pin_enabled: &AtomicBool,
    valid_sessions: &Mutex<HashSet<String>>,
) -> bool {
    if !pin_enabled.load(Ordering::Relaxed) {
        return true;
    }
    let Some(sid) = extract_cookie_session(req) else {
        return false;
    };
    valid_sessions
        .lock()
        .map(|s| s.contains(&sid))
        .unwrap_or(false)
}

fn generate_random_session_id() -> String {
    use rand::RngExt;
    let mut bytes = [0u8; 16];
    rand::rng().fill(&mut bytes);
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn generate_random_pin() -> String {
    use rand::RngExt;
    let val: u32 = rand::rng().random_range(0..10_000);
    format!("{:04}", val)
}

struct SseClientGuard {
    counter: Arc<AtomicUsize>,
}

impl Drop for SseClientGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::Relaxed);
    }
}

struct SseStreamReader {
    running: Arc<AtomicBool>,
    telemetry: Arc<Mutex<TelemetryData>>,
    work_state: Arc<Mutex<WorkState>>,
    ui_state: Arc<Mutex<CompanionUiState>>,
    active_clients: Arc<AtomicUsize>,
    _guard: SseClientGuard,
    pending: Vec<u8>,
    offset: usize,
    sent_initial: bool,
    last_ui_version: u64,
    last_keepalive: Instant,
}

impl Read for SseStreamReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.offset >= self.pending.len() {
            if !self.running.load(Ordering::SeqCst) {
                return Ok(0);
            }
            if !self.sent_initial {
                self.sent_initial = true;
                let tel = self
                    .telemetry
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let ws = self
                    .work_state
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let ui = self
                    .ui_state
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                self.last_ui_version = ui.version;
                let clients = self.active_clients.load(Ordering::Relaxed);
                let payload = build_bootstrap_payload(&tel, &ws, &ui, clients);
                let frame = format!("event: state\ndata: {}\n\n", payload);
                self.pending = frame.into_bytes();
                self.offset = 0;
                self.last_keepalive = Instant::now();
                break;
            }

            std::thread::sleep(Duration::from_millis(100));
            if !self.running.load(Ordering::SeqCst) {
                return Ok(0);
            }

            let tel = self
                .telemetry
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            let ws = self
                .work_state
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            let ui = self
                .ui_state
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            let ui_changed = ui.version != self.last_ui_version;
            self.last_ui_version = ui.version;

            if ui_changed || self.last_keepalive.elapsed() >= Duration::from_millis(100) {
                let clients = self.active_clients.load(Ordering::Relaxed);
                let payload = build_bootstrap_payload(&tel, &ws, &ui, clients);
                let frame = format!("event: state\ndata: {}\n\n", payload);
                self.pending = frame.into_bytes();
                self.offset = 0;
                self.last_keepalive = Instant::now();
                break;
            }
        }

        let remaining = self.pending.len() - self.offset;
        let to_copy = remaining.min(buf.len());
        buf[..to_copy].copy_from_slice(&self.pending[self.offset..self.offset + to_copy]);
        self.offset += to_copy;
        Ok(to_copy)
    }
}

pub fn start_companion_loop(
    app: AppHandle,
    running: Arc<AtomicBool>,
    active_port: Arc<AtomicU16>,
    preferred_port: Arc<AtomicU16>,
    fallback_active: Arc<AtomicBool>,
    active_sse_clients: Arc<AtomicUsize>,
    pin_enabled: Arc<AtomicBool>,
    pin_code: Arc<Mutex<String>>,
    valid_sessions: Arc<Mutex<HashSet<String>>>,
    telemetry: Arc<Mutex<TelemetryData>>,
    work_state: Arc<Mutex<WorkState>>,
    ui_state: Arc<Mutex<CompanionUiState>>,
) -> Result<(), String> {
    if running.swap(true, Ordering::SeqCst) {
        return Ok(());
    }

    let pref = preferred_port.load(Ordering::Relaxed);
    let (server, bound_port, is_fallback) = match bind_companion_server(pref) {
        Ok(v) => v,
        Err(e) => {
            running.store(false, Ordering::SeqCst);
            return Err(e);
        }
    };
    active_port.store(bound_port, Ordering::Relaxed);
    fallback_active.store(is_fallback, Ordering::Relaxed);

    std::thread::spawn(move || {
        let mut consecutive_errors: u32 = 0;
        while running.load(Ordering::SeqCst) {
            match server.recv_timeout(Duration::from_millis(250)) {
                Ok(Some(mut req)) => {
                    consecutive_errors = 0;
                    let url = req.url().to_string();
                    let method = req.method().clone();
                    let path_only = url.split('?').next().unwrap_or("/");

                    // PIN authentication endpoint
                    if method == Method::Post && path_only == "/api/companion/pin" {
                        let mut body = String::new();
                        let _ = req.as_reader().read_to_string(&mut body);
                        let supplied = serde_json::from_str::<serde_json::Value>(&body)
                            .ok()
                            .and_then(|v| v.get("pin").and_then(|x| x.as_str()).map(|s| s.trim().to_string()))
                            .unwrap_or_default();
                        let expected = pin_code
                            .lock()
                            .map(|g| g.trim().to_string())
                            .unwrap_or_default();
                        let is_auth_valid = !pin_enabled.load(Ordering::Relaxed)
                            || (!expected.is_empty() && !supplied.is_empty() && supplied == expected);
                        if is_auth_valid {
                            let sid = generate_random_session_id();
                            if let Ok(mut set) = valid_sessions.lock() {
                                if set.len() > 64 {
                                    set.clear();
                                }
                                set.insert(sid.clone());
                            }
                            let cookie = format!(
                                "ejts_comp_sid={}; Path=/; HttpOnly; SameSite=Lax",
                                sid
                            );
                            let resp = Response::from_string("{\"ok\":true}")
                                .with_header(json_header())
                                .with_header(
                                    Header::from_bytes(&b"Set-Cookie"[..], cookie.as_bytes())
                                        .unwrap(),
                                );
                            let _ = req.respond(resp);
                        } else {
                            let resp = Response::from_string(
                                "{\"ok\":false,\"error\":\"PINコードが一致しません\"}",
                            )
                            .with_status_code(401)
                            .with_header(json_header());
                            let _ = req.respond(resp);
                        }
                        continue;
                    }

                    // Companion bootstrap API
                    if method == Method::Get && path_only == "/api/companion/bootstrap" {
                        if !is_request_authorized(&req, &pin_enabled, &valid_sessions) {
                            let resp = Response::from_string("{\"pinRequired\":true}")
                                .with_status_code(401)
                                .with_header(json_header());
                            let _ = req.respond(resp);
                            continue;
                        }
                        let tel = telemetry.lock().map(|g| g.clone()).unwrap_or_default();
                        let ws = work_state.lock().map(|g| g.clone()).unwrap_or_default();
                        let ui = ui_state.lock().map(|g| g.clone()).unwrap_or_default();
                        let clients = active_sse_clients.load(Ordering::Relaxed);
                        let payload = build_bootstrap_payload(&tel, &ws, &ui, clients);
                        let resp = Response::from_string(payload.to_string())
                            .with_header(json_header())
                            .with_header(
                                Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..])
                                    .unwrap(),
                            );
                        let _ = req.respond(resp);
                        continue;
                    }

                    // Companion Server-Sent Events (SSE) stream
                    if method == Method::Get && path_only == "/api/companion/events" {
                        if !is_request_authorized(&req, &pin_enabled, &valid_sessions) {
                            let resp = Response::from_string("{\"pinRequired\":true}")
                                .with_status_code(401)
                                .with_header(json_header());
                            let _ = req.respond(resp);
                            continue;
                        }
                        let current = active_sse_clients.fetch_add(1, Ordering::Relaxed);
                        if current >= MAX_SSE_CLIENTS {
                            active_sse_clients.fetch_sub(1, Ordering::Relaxed);
                            let resp = Response::from_string(
                                "{\"error\":\"同時接続上限(8台)に達しています\"}",
                            )
                            .with_status_code(503)
                            .with_header(json_header());
                            let _ = req.respond(resp);
                            continue;
                        }

                        let running_c = Arc::clone(&running);
                        let tel_c = Arc::clone(&telemetry);
                        let ws_c = Arc::clone(&work_state);
                        let ui_c = Arc::clone(&ui_state);
                        let clients_c = Arc::clone(&active_sse_clients);

                        std::thread::spawn(move || {
                            let reader = SseStreamReader {
                                running: running_c,
                                telemetry: tel_c,
                                work_state: ws_c,
                                ui_state: ui_c,
                                active_clients: Arc::clone(&clients_c),
                                _guard: SseClientGuard { counter: clients_c },
                                pending: Vec::new(),
                                offset: 0,
                                sent_initial: false,
                                last_ui_version: 0,
                                last_keepalive: Instant::now(),
                            };
                            let resp = Response::new(
                                tiny_http::StatusCode(200),
                                vec![
                                    Header::from_bytes(
                                        &b"Content-Type"[..],
                                        &b"text/event-stream; charset=utf-8"[..],
                                    )
                                    .unwrap(),
                                    Header::from_bytes(
                                        &b"Cache-Control"[..],
                                        &b"no-cache, no-transform"[..],
                                    )
                                    .unwrap(),
                                    Header::from_bytes(&b"Connection"[..], &b"keep-alive"[..])
                                        .unwrap(),
                                ],
                                reader,
                                None,
                                None,
                            );
                            let _ = req.respond(resp);
                        });
                        continue;
                    }

                    // Companion whitelisted action API
                    if method == Method::Post && path_only == "/api/companion/action" {
                        if !is_request_authorized(&req, &pin_enabled, &valid_sessions) {
                            let resp = Response::from_string("{\"pinRequired\":true}")
                                .with_status_code(401)
                                .with_header(json_header());
                            let _ = req.respond(resp);
                            continue;
                        }
                        let mut body = String::new();
                        if req.as_reader().read_to_string(&mut body).is_err() {
                            let resp = Response::from_string("{\"error\":\"Failed to read body\"}")
                                .with_status_code(400)
                                .with_header(json_header());
                            let _ = req.respond(resp);
                            continue;
                        }
                        match serde_json::from_str::<serde_json::Value>(&body) {
                            Ok(v) => {
                                let action = v
                                    .get("action")
                                    .and_then(|x| x.as_str())
                                    .unwrap_or_default();
                                if !is_allowed_companion_action(action) {
                                    let resp = Response::from_string(
                                        "{\"error\":\"許可されていない操作です\"}",
                                    )
                                    .with_status_code(403)
                                    .with_header(json_header());
                                    let _ = req.respond(resp);
                                    continue;
                                }
                                let payload = v
                                    .get("payload")
                                    .cloned()
                                    .unwrap_or_else(|| serde_json::json!({}));
                                let _ = app.emit(
                                    "companion_action",
                                    serde_json::json!({
                                        "action": action,
                                        "payload": payload,
                                    }),
                                );
                                let resp = Response::from_string("{\"ok\":true}")
                                    .with_header(json_header());
                                let _ = req.respond(resp);
                            }
                            Err(_) => {
                                let resp = Response::from_string("{\"error\":\"Invalid JSON\"}")
                                    .with_status_code(400)
                                    .with_header(json_header());
                                let _ = req.respond(resp);
                            }
                        }
                        continue;
                    }

                    // Legacy lightweight endpoints (backward compatibility, zero secrets)
                    if method == Method::Get && path_only == "/api/state" {
                        if !is_request_authorized(&req, &pin_enabled, &valid_sessions) {
                            let resp = Response::from_string("{\"pinRequired\":true}")
                                .with_status_code(401)
                                .with_header(json_header());
                            let _ = req.respond(resp);
                            continue;
                        }
                        let speed = telemetry
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .speed
                            .abs();
                        let ws = work_state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone();
                        let json = serde_json::json!({
                            "speed": speed,
                            "workType": ws.work_type.as_str(),
                            "workLabel": ws.work_status_label,
                            "gScore": ws.g_score,
                            "gRank": ws.g_rank,
                            "continuousDrivingSec": ws.continuous_driving_seconds,
                            "is430Warning": ws.is_430_warning,
                            "is430Violation": ws.is_430_violation,
                            "isSos": ws.is_sos,
                            "gLong": ws.live_g_long,
                            "gLat": ws.live_g_lat,
                        });
                        let _ = req.respond(
                            Response::from_string(json.to_string()).with_header(json_header()),
                        );
                        continue;
                    }

                    if method == Method::Post && path_only == "/api/work" {
                        if !is_request_authorized(&req, &pin_enabled, &valid_sessions) {
                            let resp = Response::from_string("{\"pinRequired\":true}")
                                .with_status_code(401)
                                .with_header(json_header());
                            let _ = req.respond(resp);
                            continue;
                        }
                        let mut body = String::new();
                        if req.as_reader().read_to_string(&mut body).is_ok() {
                            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                                if let Some(wt_str) = v.get("workType").and_then(|x| x.as_str()) {
                                    let wt = WorkType::from_str_lossy(wt_str);
                                    let _ = app.emit("companion_work_command", wt.as_str());
                                }
                            }
                        }
                        let _ =
                            req.respond(Response::from_string("{\"ok\":true}").with_header(json_header()));
                        continue;
                    }

                    if method == Method::Post && path_only == "/api/sos" {
                        if !is_request_authorized(&req, &pin_enabled, &valid_sessions) {
                            let resp = Response::from_string("{\"pinRequired\":true}")
                                .with_status_code(401)
                                .with_header(json_header());
                            let _ = req.respond(resp);
                            continue;
                        }
                        let _ = app.emit("companion_sos_toggle", true);
                        let _ =
                            req.respond(Response::from_string("{\"ok\":true}").with_header(json_header()));
                        continue;
                    }

                    if path_only.starts_with("/api/") {
                        let _ = req.respond(
                            Response::from_string("{\"error\":\"Not Found\"}")
                                .with_status_code(404)
                                .with_header(json_header()),
                        );
                        continue;
                    }

                    // Static SPA delivery via Tauri v2 AssetResolver (+ dev fallback)
                    if method == Method::Get {
                        let Some(safe_path) = sanitize_static_asset_path(path_only) else {
                            let _ = req.respond(
                                Response::from_string("Forbidden").with_status_code(403),
                            );
                            continue;
                        };
                        let asset = resolve_asset_bytes(&app, &safe_path).or_else(|| {
                            if !safe_path.contains('.') {
                                resolve_asset_bytes(&app, "index.html")
                            } else {
                                None
                            }
                        });
                        if let Some((bytes, content_type)) = asset {
                            let resp = Response::from_data(bytes).with_header(
                                Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes())
                                    .unwrap(),
                            );
                            let _ = req.respond(resp);
                        } else {
                            let fallback_html = "<!DOCTYPE html><html lang='ja'><head><meta charset='utf-8'><title>EJTS Companion</title></head><body style='background:#09090b;color:#fff;font-family:sans-serif;padding:24px;'><h2>DTS-G1D3 コンパニオン資産が見つかりません</h2><p>開発環境の場合は <code>cd apps/desktop &amp;&amp; npm run build</code> を実行してください。</p></body></html>";
                            let _ = req.respond(
                                Response::from_string(fallback_html)
                                    .with_status_code(404)
                                    .with_header(
                                        Header::from_bytes(
                                            &b"Content-Type"[..],
                                            &b"text/html; charset=utf-8"[..],
                                        )
                                        .unwrap(),
                                    ),
                            );
                        }
                    } else {
                        let _ = req.respond(
                            Response::from_string("Method Not Allowed").with_status_code(405),
                        );
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("Error receiving companion request: {}", e);
                    consecutive_errors += 1;
                    if !running.load(Ordering::SeqCst) || consecutive_errors >= 20 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
        running.store(false, Ordering::SeqCst);
    });

    Ok(())
}

fn build_companion_info(mgr: &CompanionServerManager) -> CompanionInfo {
    let running = mgr.running.load(Ordering::Relaxed);
    let port = mgr.active_port.load(Ordering::Relaxed);
    let preferred_port = mgr.preferred_port.load(Ordering::Relaxed);
    let fallback_active = mgr.fallback_active.load(Ordering::Relaxed);
    let connected_clients = mgr.active_sse_clients.load(Ordering::Relaxed);
    let pin_enabled = mgr.pin_enabled.load(Ordering::Relaxed);
    let pin_code = if pin_enabled {
        mgr.pin_code.lock().ok().map(|g| g.clone())
    } else {
        None
    };
    let lan_ip = detect_lan_ip();
    let url = lan_ip
        .as_ref()
        .map(|ip| format!("http://{}:{}", ip, port));
    CompanionInfo {
        running,
        port,
        preferred_port,
        fallback_active,
        url,
        lan_ip,
        connected_clients,
        pin_enabled,
        pin_code,
    }
}

#[tauri::command]
pub fn get_companion_info(mgr: tauri::State<CompanionServerManager>) -> CompanionInfo {
    build_companion_info(&mgr)
}

#[tauri::command]
pub fn set_lan_companion_enabled(
    app: AppHandle,
    mgr: tauri::State<CompanionServerManager>,
    enabled: bool,
) -> Result<CompanionInfo, String> {
    if enabled {
        let cfg = read_app_config(&app);
        mgr.preferred_port
            .store(cfg.preferred_companion_port, Ordering::Relaxed);
        mgr.pin_enabled
            .store(cfg.companion_pin_enabled, Ordering::Relaxed);
        if cfg.companion_pin_enabled {
            let mut pin_g = mgr.pin_code.lock().map_err(|e| e.to_string())?;
            if pin_g.trim().is_empty() {
                *pin_g = if cfg.companion_pin_code.trim().is_empty() {
                    generate_random_pin()
                } else {
                    cfg.companion_pin_code.trim().to_string()
                };
            }
        }
        start_companion_loop(
            app,
            Arc::clone(&mgr.running),
            Arc::clone(&mgr.active_port),
            Arc::clone(&mgr.preferred_port),
            Arc::clone(&mgr.fallback_active),
            Arc::clone(&mgr.active_sse_clients),
            Arc::clone(&mgr.pin_enabled),
            Arc::clone(&mgr.pin_code),
            Arc::clone(&mgr.valid_sessions),
            Arc::clone(&mgr.telemetry),
            Arc::clone(&mgr.work_state),
            Arc::clone(&mgr.ui_state),
        )?;
    } else {
        mgr.running.store(false, Ordering::SeqCst);
        if let Ok(mut set) = mgr.valid_sessions.lock() {
            set.clear();
        }
    }
    Ok(build_companion_info(&mgr))
}

#[tauri::command]
pub fn set_companion_pin_config(
    app: AppHandle,
    mgr: tauri::State<CompanionServerManager>,
    enabled: bool,
    pin_code: Option<String>,
) -> Result<CompanionInfo, String> {
    let resolved_pin = if enabled {
        let provided = pin_code.unwrap_or_default().trim().to_string();
        if provided.len() == 4 && provided.chars().all(|c| c.is_ascii_digit()) {
            provided
        } else {
            let existing = mgr
                .pin_code
                .lock()
                .map(|g| g.trim().to_string())
                .unwrap_or_default();
            if existing.len() == 4 && existing.chars().all(|c| c.is_ascii_digit()) {
                existing
            } else {
                generate_random_pin()
            }
        }
    } else {
        String::new()
    };

    mgr.pin_enabled.store(enabled, Ordering::Relaxed);
    if let Ok(mut g) = mgr.pin_code.lock() {
        *g = resolved_pin.clone();
    }
    if let Ok(mut set) = mgr.valid_sessions.lock() {
        set.clear();
    }

    let mut cfg = read_app_config(&app);
    cfg.companion_pin_enabled = enabled;
    cfg.companion_pin_code = resolved_pin;
    crate::telemetry::write_app_config(&app, &cfg)?;

    Ok(build_companion_info(&mgr))
}

#[tauri::command]
pub fn sync_companion_ui_state(
    mgr: tauri::State<CompanionServerManager>,
    ui_state: CompanionUiState,
) {
    if let Ok(mut g) = mgr.ui_state.lock() {
        let next_ver = g.version.wrapping_add(1);
        *g = ui_state;
        g.version = next_ver;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_whitelist_blocks_privileged_commands() {
        assert!(is_allowed_companion_action("set_detailed_work_type"));
        assert!(is_allowed_companion_action("trigger_sos"));
        assert!(is_allowed_companion_action("set_ui_view"));
        assert!(is_allowed_companion_action("set_manual_power_override"));

        assert!(!is_allowed_companion_action("save_app_preferences"));
        assert!(!is_allowed_companion_action("get_config"));
        assert!(!is_allowed_companion_action("earth_extract_and_lan_sync"));
        assert!(!is_allowed_companion_action("repair_plugin_installation"));
        assert!(!is_allowed_companion_action("reset_window_to_normal"));
    }

    #[test]
    fn sanitize_static_asset_path_blocks_traversal() {
        assert_eq!(sanitize_static_asset_path("/"), Some("index.html".to_string()));
        assert_eq!(
            sanitize_static_asset_path("/assets/index.js?v=1"),
            Some("assets/index.js".to_string())
        );
        assert_eq!(sanitize_static_asset_path("/../config.enc"), None);
        assert_eq!(sanitize_static_asset_path("/assets/../../etc/passwd"), None);
        assert_eq!(sanitize_static_asset_path("/%2e%2e/secret"), None);
        assert_eq!(sanitize_static_asset_path("/foo\\bar"), None);
    }

    #[test]
    fn bootstrap_payload_never_leaks_telemetry_token() {
        let mut tel = TelemetryData::default();
        tel.token = "SUPER_SECRET_TOKEN_12345".to_string();
        tel.speed = 80.0;
        let ws = WorkState::default();
        let ui = CompanionUiState::default();
        let payload = build_bootstrap_payload(&tel, &ws, &ui, 2).to_string();
        assert!(!payload.contains("SUPER_SECRET_TOKEN_12345"));
        assert!(!payload.contains("\"token\""));
        assert!(payload.contains("80.0"));
    }
}
