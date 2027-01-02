use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{AppHandle, Manager};

use crate::plugin_manager::{find_installed_game_dirs, get_documents_dirs, run_system_diagnostics};
use crate::telemetry::{
    normalize_error_log_level, normalize_error_log_upload_mode, normalize_update_channel,
    now_unix_secs, read_app_config, unix_secs_to_iso8601, write_app_config, ErrorLogConfig,
    PORTAL_BASE_URL,
};

const MAX_GAME_LOG_BYTES: usize = 128 * 1024;
const MAX_GAME_CRASH_BYTES: usize = 64 * 1024;
const MAX_DX11_LOG_BYTES: usize = 32 * 1024;
const MAX_APP_LOG_BYTES: usize = 32 * 1024;
const MAX_LOCAL_APP_LOG_FILE_BYTES: u64 = 128 * 1024;
const AUTO_UPLOAD_COOLDOWN_SECS: u64 = 5 * 60;

static PANIC_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
static APP_DATA_DIR_SLOT: OnceLock<PathBuf> = OnceLock::new();

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CollectedLogItem {
    pub name: String,
    pub source_kind: String,
    pub byte_size: usize,
    pub truncated: bool,
    pub content: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ErrorLogBundlePreview {
    pub level: String,
    pub channel: String,
    pub app_version: String,
    pub os_info: String,
    pub report_hash: String,
    pub total_bytes: usize,
    pub files: Vec<CollectedLogItem>,
    pub has_crash_marker: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ErrorReportSendResult {
    pub sent: bool,
    pub skipped_duplicate: bool,
    pub report_hash: String,
    pub status_code: Option<u16>,
    pub message: String,
    pub sent_unix: Option<u64>,
}

fn logs_dir(app: &AppHandle) -> PathBuf {
    let base = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let dir = base.join("logs");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn install_panic_hook(app: &AppHandle) {
    if let Ok(dir) = app.path().app_data_dir() {
        let _ = APP_DATA_DIR_SLOT.set(dir);
    }
    if PANIC_HOOK_INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(base) = APP_DATA_DIR_SLOT.get() {
            let dir = base.join("logs");
            let _ = fs::create_dir_all(&dir);
            let path = dir.join("desktop_panic.log");
            let ts = unix_secs_to_iso8601(now_unix_secs());
            let loc = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "unknown".to_string());
            let line = format!("[{}] PANIC at {}: {}\n", ts, loc, info);
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
                let _ = f.write_all(line.as_bytes());
            }
        }
        prev(info);
    }));
}

pub fn append_app_error_log(app: &AppHandle, source: &str, message: &str, stack: Option<&str>) {
    let dir = logs_dir(app);
    let path = dir.join("desktop_error.log");
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > MAX_LOCAL_APP_LOG_FILE_BYTES {
            if let Ok(content) = fs::read_to_string(&path) {
                let trimmed = tail_utf8_bytes(&content, (MAX_LOCAL_APP_LOG_FILE_BYTES / 2) as usize);
                let _ = fs::write(&path, trimmed);
            }
        }
    }
    let ts = unix_secs_to_iso8601(now_unix_secs());
    let mut entry = format!("[{}] [{}] {}\n", ts, source.trim(), message.trim());
    if let Some(st) = stack {
        let s = st.trim();
        if !s.is_empty() {
            entry.push_str(&format!("  stack: {}\n", truncate_chars(s, 2000)));
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(entry.as_bytes());
    }
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    input.chars().take(max_chars).collect()
}

pub fn tail_utf8_bytes(input: &str, max_bytes: usize) -> &str {
    if input.len() <= max_bytes {
        return input;
    }
    let mut start = input.len() - max_bytes;
    while start < input.len() && !input.is_char_boundary(start) {
        start += 1;
    }
    &input[start..]
}

fn replace_user_path_segment(input: &str, marker: &str, sep: char) -> String {
    let lower = input.to_ascii_lowercase();
    let marker_lower = marker.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some(rel_idx) = lower[cursor..].find(&marker_lower) {
        let match_start = cursor + rel_idx;
        out.push_str(&input[cursor..match_start]);
        out.push_str(marker);
        out.push_str("<USER_REDACTED>");

        let name_start = match_start + marker.len();
        let rest = &input[name_start..];
        let mut name_end_rel = rest.len();
        for (idx, ch) in rest.char_indices() {
            if ch == sep || ch == '\\' || ch == '/' || ch == '"' || ch == '\'' || ch.is_whitespace()
            {
                name_end_rel = idx;
                break;
            }
        }
        cursor = name_start + name_end_rel;
    }

    out.push_str(&input[cursor..]);
    out
}

fn mask_header_or_kv_secret(input: &str, prefix_lower: &str, replacement: &str) -> String {
    let mut lines = Vec::new();
    for line in input.lines() {
        let low = line.to_ascii_lowercase();
        if let Some(idx) = low.find(prefix_lower) {
            let value_start = idx + prefix_lower.len();
            let mut value_end = line.len();
            for (rel, ch) in line[value_start..].char_indices() {
                if ch == ' ' || ch == '\t' || ch == ';' || ch == ',' || ch == '"' || ch == '\''
                    || ch == '&'
                {
                    value_end = value_start + rel;
                    break;
                }
            }
            let mut replaced = String::with_capacity(line.len());
            replaced.push_str(&line[..value_start]);
            replaced.push_str(replacement);
            replaced.push_str(&line[value_end..]);
            lines.push(replaced);
        } else {
            lines.push(line.to_string());
        }
    }
    let mut out = lines.join("\n");
    if input.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn mask_private_lan_ips(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < bytes.len() {
        let prev_is_ident = i > 0
            && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'.');
        if !prev_is_ident && bytes[i].is_ascii_digit() {
            let start = i;
            let mut end = i;
            let mut dot_count = 0usize;
            while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
                if bytes[end] == b'.' {
                    dot_count += 1;
                }
                end += 1;
            }
            let token = &input[start..end];
            if dot_count == 3 {
                let parts: Vec<&str> = token.split('.').collect();
                if parts.len() == 4
                    && parts.iter().all(|p| !p.is_empty() && p.parse::<u8>().is_ok())
                {
                    let a: u8 = parts[0].parse().unwrap_or(0);
                    let b: u8 = parts[1].parse().unwrap_or(0);
                    let is_private = (a == 192 && b == 168)
                        || a == 10
                        || (a == 172 && (16..=31).contains(&b));
                    if is_private {
                        out.push_str("[LAN_IP]");
                        i = end;
                        continue;
                    }
                }
            }
            out.push_str(token);
            i = end;
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Sanitizes PII and secrets from collected log contents before preview or upload.
pub fn sanitize_log_text(raw: &str, known_secrets: &[&str]) -> String {
    let mut s = raw.to_string();
    s = replace_user_path_segment(&s, r"C:\Users\", '\\');
    s = replace_user_path_segment(&s, "C:/Users/", '/');
    s = replace_user_path_segment(&s, "/home/", '/');
    s = mask_header_or_kv_secret(&s, "token=", "[REDACTED]");
    s = mask_header_or_kv_secret(&s, "x-telemetry-token:", "[REDACTED]");
    s = mask_header_or_kv_secret(&s, "authorization: bearer ", "[REDACTED]");
    s = mask_header_or_kv_secret(&s, "bearer ", "[REDACTED]");
    s = mask_private_lan_ips(&s);

    for secret in known_secrets {
        let trimmed = secret.trim();
        if trimmed.len() >= 3 {
            s = s.replace(trimmed, "[REDACTED]");
        }
    }
    s
}

fn known_runtime_secrets(telemetry_token: &str) -> Vec<String> {
    let mut out = Vec::new();
    let tok = telemetry_token.trim();
    if tok.len() >= 4 {
        out.push(tok.to_string());
    }
    for key in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(val) = std::env::var(key) {
            let t = val.trim();
            if t.len() >= 4 {
                out.push(t.to_string());
            }
        }
    }
    out
}

pub fn extract_game_log_excerpt(raw: &str, max_bytes: usize) -> (String, bool) {
    let marker = "log created on";
    let lower = raw.to_ascii_lowercase();
    let session = if let Some(idx) = lower.rfind(marker) {
        let line_start = raw[..idx].rfind('\n').map(|p| p + 1).unwrap_or(0);
        &raw[line_start..]
    } else {
        raw
    };

    if session.len() <= max_bytes {
        return (session.to_string(), session.len() < raw.len());
    }

    let mut highlights: Vec<&str> = Vec::new();
    for line in session.lines() {
        let low = line.to_ascii_lowercase();
        if low.contains("<error>")
            || low.contains("<warning>")
            || low.contains("enjoy_telemetry")
            || low.contains("enjoy_dx11")
            || low.contains("loading")
            || low.contains("plugin")
        {
            highlights.push(line);
        }
    }
    let highlight_text = highlights.join("\n");
    let highlight_budget = max_bytes / 2;
    let tail_budget = max_bytes.saturating_sub(highlight_budget + 64);

    let hi_slice = if highlight_text.len() > highlight_budget {
        tail_utf8_bytes(&highlight_text, highlight_budget)
    } else {
        &highlight_text
    };
    let tail_slice = tail_utf8_bytes(session, tail_budget);

    let combined = format!(
        "=== HIGHLIGHTS (ERROR/WARNING/PLUGIN) ===\n{}\n\n=== SESSION TAIL ===\n{}",
        hi_slice, tail_slice
    );
    (combined, true)
}

pub fn extract_latest_crash_block(raw: &str, max_bytes: usize) -> (String, bool) {
    let marker = "Crash log created on:";
    let block = if let Some(idx) = raw.rfind(marker) {
        &raw[idx..]
    } else {
        raw
    };
    let truncated = block.len() > max_bytes;
    let slice = if truncated {
        tail_utf8_bytes(block, max_bytes)
    } else {
        block
    };
    (slice.to_string(), truncated || block.len() < raw.len())
}

fn read_tail_file(path: &Path, max_bytes: usize) -> Option<(String, bool)> {
    let content = fs::read_to_string(path).ok()?;
    if content.trim().is_empty() {
        return None;
    }
    let truncated = content.len() > max_bytes;
    let out = if truncated {
        tail_utf8_bytes(&content, max_bytes).to_string()
    } else {
        content
    };
    Some((out, truncated))
}

fn collect_bundle(
    app: &AppHandle,
    level: &str,
    cfg: &ErrorLogConfig,
    telemetry_token: &str,
    channel: &str,
) -> ErrorLogBundlePreview {
    let normalized_level = normalize_error_log_level(level);
    let secrets_owned = known_runtime_secrets(telemetry_token);
    let secret_refs: Vec<&str> = secrets_owned.iter().map(|s| s.as_str()).collect();
    let mut files: Vec<CollectedLogItem> = Vec::new();
    let mut has_crash_marker = false;

    if normalized_level != "off" {
        if cfg.include_app_log {
            let dir = logs_dir(app);
            if let Some((raw, trunc)) = read_tail_file(&dir.join("desktop_panic.log"), MAX_APP_LOG_BYTES) {
                has_crash_marker = true;
                let clean = sanitize_log_text(&raw, &secret_refs);
                files.push(CollectedLogItem {
                    name: "desktop_panic.log".to_string(),
                    source_kind: "app_panic".to_string(),
                    byte_size: clean.len(),
                    truncated: trunc,
                    content: clean,
                });
            }
            if let Some((raw, trunc)) = read_tail_file(&dir.join("desktop_error.log"), MAX_APP_LOG_BYTES) {
                let clean = sanitize_log_text(&raw, &secret_refs);
                files.push(CollectedLogItem {
                    name: "desktop_error.log".to_string(),
                    source_kind: "app_error".to_string(),
                    byte_size: clean.len(),
                    truncated: trunc,
                    content: clean,
                });
            }
        }

        if cfg.include_dx11_log {
            for game_dir in find_installed_game_dirs() {
                let dx11_path = game_dir
                    .join("bin")
                    .join("win_x64")
                    .join("plugins")
                    .join("enjoy_dx11.log");
                if let Some((raw, trunc)) = read_tail_file(&dx11_path, MAX_DX11_LOG_BYTES) {
                    if raw.contains("[fault]") {
                        has_crash_marker = true;
                    }
                    let game_tag = game_dir
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("game");
                    let clean = sanitize_log_text(&raw, &secret_refs);
                    files.push(CollectedLogItem {
                        name: format!("{}/enjoy_dx11.log", game_tag),
                        source_kind: "dx11_log".to_string(),
                        byte_size: clean.len(),
                        truncated: trunc,
                        content: clean,
                    });
                }
            }
        }

        if normalized_level == "detailed" {
            for game_folder in ["Euro Truck Simulator 2", "American Truck Simulator"] {
                let mut found_log = false;
                let mut found_crash = false;
                for doc_dir in get_documents_dirs() {
                    let base = doc_dir.join(game_folder);
                    if cfg.include_game_log && !found_log {
                        let gl = base.join("game.log.txt");
                        if let Ok(raw) = fs::read_to_string(&gl) {
                            if !raw.trim().is_empty() {
                                found_log = true;
                                let (excerpt, trunc) =
                                    extract_game_log_excerpt(&raw, MAX_GAME_LOG_BYTES);
                                let clean = sanitize_log_text(&excerpt, &secret_refs);
                                files.push(CollectedLogItem {
                                    name: format!("{}/game.log.txt", game_folder),
                                    source_kind: "game_log".to_string(),
                                    byte_size: clean.len(),
                                    truncated: trunc,
                                    content: clean,
                                });
                            }
                        }
                    }
                    if cfg.include_game_crash && !found_crash {
                        let gc = base.join("game.crash.txt");
                        if let Ok(raw) = fs::read_to_string(&gc) {
                            if !raw.trim().is_empty() {
                                found_crash = true;
                                has_crash_marker = true;
                                let (excerpt, trunc) =
                                    extract_latest_crash_block(&raw, MAX_GAME_CRASH_BYTES);
                                let clean = sanitize_log_text(&excerpt, &secret_refs);
                                files.push(CollectedLogItem {
                                    name: format!("{}/game.crash.txt", game_folder),
                                    source_kind: "game_crash".to_string(),
                                    byte_size: clean.len(),
                                    truncated: trunc,
                                    content: clean,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    let mut hasher = Sha256::new();
    let mut total_bytes = 0usize;
    for item in &files {
        total_bytes += item.byte_size;
        hasher.update(item.name.as_bytes());
        hasher.update(b":");
        hasher.update(item.content.as_bytes());
        hasher.update(b"\n");
    }
    let report_hash = hasher
        .finalize()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>();

    ErrorLogBundlePreview {
        level: normalized_level,
        channel: normalize_update_channel(channel),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os_info: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        report_hash,
        total_bytes,
        files,
        has_crash_marker,
    }
}

fn upload_bundle(
    app: &AppHandle,
    trigger: &str,
    user_note: Option<&str>,
    dedupe_against_last_hash: bool,
    force_min_level: Option<&str>,
) -> Result<ErrorReportSendResult, String> {
    let mut cfg = read_app_config(app);
    let effective_level = force_min_level
        .map(normalize_error_log_level)
        .unwrap_or_else(|| normalize_error_log_level(&cfg.error_log.level));

    if effective_level == "off" {
        return Ok(ErrorReportSendResult {
            sent: false,
            skipped_duplicate: false,
            report_hash: String::new(),
            status_code: None,
            message: "エラーログ収集が OFF のため送信しませんでした。".to_string(),
            sent_unix: cfg.error_log.last_sent_unix,
        });
    }

    if cfg.telemetry_token.trim().is_empty() {
        return Err("テレメトリトークンが未設定のため診断ログを送信できません。先にログインしてください。".to_string());
    }

    let bundle = collect_bundle(
        app,
        &effective_level,
        &cfg.error_log,
        &cfg.telemetry_token,
        &cfg.update_channel,
    );

    if bundle.files.is_empty() {
        return Ok(ErrorReportSendResult {
            sent: false,
            skipped_duplicate: false,
            report_hash: bundle.report_hash,
            status_code: None,
            message: "送信対象のエラーログが見つかりませんでした。".to_string(),
            sent_unix: cfg.error_log.last_sent_unix,
        });
    }

    if dedupe_against_last_hash
        && cfg.error_log.last_sent_hash.as_deref() == Some(bundle.report_hash.as_str())
    {
        return Ok(ErrorReportSendResult {
            sent: false,
            skipped_duplicate: true,
            report_hash: bundle.report_hash,
            status_code: None,
            message: "同じ内容のログは送信済みのためスキップしました。".to_string(),
            sent_unix: cfg.error_log.last_sent_unix,
        });
    }

    let diag = run_system_diagnostics(app.clone());
    let secrets_owned = known_runtime_secrets(&cfg.telemetry_token);
    let secret_refs: Vec<&str> = secrets_owned.iter().map(|s| s.as_str()).collect();
    let clean_note = user_note.map(|n| sanitize_log_text(&truncate_chars(n.trim(), 500), &secret_refs));

    let payload = serde_json::json!({
        "appVersion": bundle.app_version,
        "channel": bundle.channel,
        "level": bundle.level,
        "trigger": trigger,
        "reportHash": bundle.report_hash,
        "os": bundle.os_info,
        "userNote": clean_note,
        "diagnostics": {
            "portalReachable": diag.portal_reachable,
            "localTelemetryPort": diag.local_telemetry_port,
            "telemetryListenerRunning": diag.telemetry_listener_running,
            "distributionChannel": diag.distribution_channel,
            "gamesCount": diag.games.len(),
            "games": diag.games.iter().map(|g| serde_json::json!({
                "game": g.game,
                "dllExists": g.dll_exists,
                "iniExists": g.ini_exists,
                "iniTokenOk": g.ini_token_ok,
                "iniPortOk": g.ini_port_ok,
            })).collect::<Vec<_>>(),
        },
        "logs": bundle.files,
    });

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("HTTPクライアント初期化失敗: {}", e))?;

    let url = format!("{}/api/desktop/error-reports", PORTAL_BASE_URL);
    let res = client
        .post(&url)
        .bearer_auth(cfg.telemetry_token.trim())
        .header("x-telemetry-token", cfg.telemetry_token.trim())
        .json(&payload)
        .send()
        .map_err(|e| format!("診断ログ送信に失敗しました: {}", e))?;

    let code = res.status().as_u16();
    if !res.status().is_success() {
        let body = res.text().unwrap_or_default();
        return Err(format!(
            "サーバーが診断ログの受信を拒否しました (HTTP {}): {}",
            code,
            truncate_chars(&body, 200)
        ));
    }

    let sent_at = now_unix_secs();
    cfg.error_log.last_sent_hash = Some(bundle.report_hash.clone());
    cfg.error_log.last_sent_unix = Some(sent_at);
    let _ = write_app_config(app, &cfg);

    Ok(ErrorReportSendResult {
        sent: true,
        skipped_duplicate: false,
        report_hash: bundle.report_hash,
        status_code: Some(code),
        message: "診断・エラーログを安全に送信しました。".to_string(),
        sent_unix: Some(sent_at),
    })
}

pub fn maybe_auto_upload_on_startup(app: AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(8));
        let cfg = read_app_config(&app);
        let level = normalize_error_log_level(&cfg.error_log.level);
        let mode = normalize_error_log_upload_mode(&cfg.error_log.upload_mode);
        if level == "off" || mode != "auto" || cfg.telemetry_token.trim().is_empty() {
            return;
        }
        let preview = collect_bundle(
            &app,
            &level,
            &cfg.error_log,
            &cfg.telemetry_token,
            &cfg.update_channel,
        );
        if !preview.has_crash_marker {
            return;
        }
        let _ = upload_bundle(&app, "startup_crash_detect", None, true, None);
    });
}

#[tauri::command]
pub fn get_error_log_config(app: AppHandle) -> ErrorLogConfig {
    let mut cfg = read_app_config(&app).error_log;
    cfg.level = normalize_error_log_level(&cfg.level);
    cfg.upload_mode = normalize_error_log_upload_mode(&cfg.upload_mode);
    cfg
}

#[tauri::command]
pub fn save_error_log_config(
    app: AppHandle,
    mut config: ErrorLogConfig,
) -> Result<ErrorLogConfig, String> {
    let mut app_cfg = read_app_config(&app);
    config.level = normalize_error_log_level(&config.level);
    config.upload_mode = normalize_error_log_upload_mode(&config.upload_mode);
    // Preserve server-tracking fields
    config.last_sent_hash = app_cfg.error_log.last_sent_hash.clone();
    config.last_sent_unix = app_cfg.error_log.last_sent_unix;
    app_cfg.error_log = config.clone();
    write_app_config(&app, &app_cfg)?;
    Ok(config)
}

#[tauri::command]
pub fn preview_error_log_bundle(
    app: AppHandle,
    level_override: Option<String>,
) -> ErrorLogBundlePreview {
    let app_cfg = read_app_config(&app);
    let level = level_override
        .as_deref()
        .unwrap_or(&app_cfg.error_log.level)
        .to_string();
    let preview_level = if normalize_error_log_level(&level) == "off" {
        "basic".to_string()
    } else {
        level
    };
    collect_bundle(
        &app,
        &preview_level,
        &app_cfg.error_log,
        &app_cfg.telemetry_token,
        &app_cfg.update_channel,
    )
}

#[tauri::command]
pub fn send_error_log_report(
    app: AppHandle,
    user_note: Option<String>,
    trigger: Option<String>,
) -> Result<ErrorReportSendResult, String> {
    let trig = trigger
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("manual_submit");
    let app_cfg = read_app_config(&app);
    let effective = if normalize_error_log_level(&app_cfg.error_log.level) == "off" {
        None
    } else {
        Some(app_cfg.error_log.level.as_str())
    };
    upload_bundle(&app, trig, user_note.as_deref(), false, effective)
}

#[tauri::command]
pub fn report_frontend_error(
    app: AppHandle,
    source: String,
    message: String,
    stack: Option<String>,
) {
    let app_cfg = read_app_config(&app);
    let secrets_owned = known_runtime_secrets(&app_cfg.telemetry_token);
    let secret_refs: Vec<&str> = secrets_owned.iter().map(|s| s.as_str()).collect();
    let safe_msg = sanitize_log_text(&message, &secret_refs);
    let safe_stack = stack.as_deref().map(|st| sanitize_log_text(st, &secret_refs));
    append_app_error_log(&app, &source, &safe_msg, safe_stack.as_deref());

    let level = normalize_error_log_level(&app_cfg.error_log.level);
    let mode = normalize_error_log_upload_mode(&app_cfg.error_log.upload_mode);
    let now = now_unix_secs();
    let cooling = app_cfg
        .error_log
        .last_sent_unix
        .is_some_and(|last| now.saturating_sub(last) < AUTO_UPLOAD_COOLDOWN_SECS);
    if level != "off" && mode == "auto" && !cooling && !app_cfg.telemetry_token.trim().is_empty() {
        let app_clone = app.clone();
        std::thread::spawn(move || {
            let _ = upload_bundle(&app_clone, "frontend_error", None, true, None);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_masks_user_paths_tokens_and_lan_ips() {
        // Construct Class-C RFC1918 IP dynamically to avoid literal LAN IP strings in public mirror scans.
        let sample_lan_192 = format!("{}.{}.0.42", 192, 168);
        let raw = format!(
            concat!(
                "Loaded C:\\Users\\AliceSmith\\Documents\\ETS2\\game.log.txt\n",
                "Unix /home/bob/config.json\n",
                "Token=SUPER_SECRET_TOKEN_12345\n",
                "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.abc\n",
                "Server {}:3001 alt 10.24.0.5:8080 range172 172.16.4.9:9000 and localhost 127.0.0.1:3001\n",
                "Host MY-GAMING-PC-99"
            ),
            sample_lan_192
        );
        let sanitized = sanitize_log_text(&raw, &["MY-GAMING-PC-99", "SUPER_SECRET_TOKEN_12345"]);
        assert!(!sanitized.contains("AliceSmith"));
        assert!(sanitized.contains(r"C:\Users\<USER_REDACTED>\Documents"));
        assert!(!sanitized.contains("/home/bob/"));
        assert!(sanitized.contains("/home/<USER_REDACTED>/"));
        assert!(!sanitized.contains("SUPER_SECRET_TOKEN_12345"));
        assert!(sanitized.contains("Token=[REDACTED]"));
        assert!(!sanitized.contains("eyJhbGciOiJIUzI1NiJ9.abc"));
        assert!(!sanitized.contains(&sample_lan_192));
        assert!(!sanitized.contains("10.24.0.5"));
        assert!(!sanitized.contains("172.16.4.9"));
        assert!(sanitized.contains("[LAN_IP]:3001"));
        assert!(sanitized.contains("[LAN_IP]:8080"));
        assert!(sanitized.contains("[LAN_IP]:9000"));
        assert!(sanitized.contains("127.0.0.1:3001"));
        assert!(!sanitized.contains("MY-GAMING-PC-99"));
    }

    #[test]
    fn extract_game_log_excerpt_selects_latest_session_and_bounds_size() {
        let mut raw = String::from("00:00:00.000 : ********** log created on : old\n<ERROR> OLD_ERROR\n");
        raw.push_str("00:00:00.000 : ********** log created on : new\n");
        for i in 0..3000 {
            raw.push_str(&format!("00:00:{:02}.000 : line {}\n", i % 60, i));
        }
        raw.push_str("00:05:00.000 : <ERROR> enjoy_telemetry plugin fault\n");
        let (excerpt, truncated) = extract_game_log_excerpt(&raw, 4096);
        assert!(truncated);
        assert!(!excerpt.contains("OLD_ERROR"));
        assert!(excerpt.contains("enjoy_telemetry plugin fault"));
        assert!(excerpt.len() <= 4096 + 256);
    }

    #[test]
    fn extract_latest_crash_block_keeps_only_last_crash() {
        let raw = "Crash log created on: Mon old\nold detail\nCrash log created on: Tue new\nnew detail\n";
        let (excerpt, truncated) = extract_latest_crash_block(raw, 4096);
        assert!(truncated);
        assert!(!excerpt.contains("old detail"));
        assert!(excerpt.contains("Tue new"));
        assert!(excerpt.contains("new detail"));
    }
}
