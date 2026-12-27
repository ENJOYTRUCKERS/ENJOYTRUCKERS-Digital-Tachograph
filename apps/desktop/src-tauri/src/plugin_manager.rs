use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::Manager;

use crate::recorder::count_pending_queue_files;
use crate::telemetry::{read_app_config, PORTAL_BASE_URL};

#[cfg(target_os = "windows")]
pub fn is_msix_packaged() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentPackageFullName(
            package_full_name_length: *mut u32,
            package_full_name: *mut u16,
        ) -> i32;
    }
    let mut len: u32 = 0;
    let rc = unsafe { GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) };
    // ERROR_SUCCESS (0) or ERROR_INSUFFICIENT_BUFFER (122) indicates MSIX/AppX package identity
    rc == 0 || rc == 122
}

#[cfg(not(target_os = "windows"))]
pub fn is_msix_packaged() -> bool {
    false
}

pub fn is_store_distribution() -> bool {
    cfg!(feature = "store") || is_msix_packaged()
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect()
}

pub fn resolve_bundled_plugin_dll(app: &tauri::AppHandle) -> Option<PathBuf> {
    let candidates = [
        app.path()
            .resource_dir()
            .ok()
            .map(|d| d.join("resources").join("enjoy_telemetry.dll")),
        app.path()
            .resource_dir()
            .ok()
            .map(|d| d.join("enjoy_telemetry.dll")),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("resources").join("enjoy_telemetry.dll"))),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("enjoy_telemetry.dll"))),
    ];

    candidates.into_iter().flatten().find(|p| p.is_file())
}

pub fn load_bundled_plugin_dll(app: &tauri::AppHandle) -> Option<(Vec<u8>, String)> {
    let path = resolve_bundled_plugin_dll(app)?;
    let bytes = fs::read(path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let hash = sha256_hex(&bytes);
    Some((bytes, hash))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DistributionInfo {
    pub channel: String,
    pub is_packaged_msix: bool,
    pub self_updater_enabled: bool,
    pub bundled_plugin_available: bool,
    pub bundled_plugin_sha256: Option<String>,
    pub app_version: String,
}

#[tauri::command]
pub fn get_distribution_info(app: tauri::AppHandle) -> DistributionInfo {
    let is_packaged_msix = is_msix_packaged();
    let is_store = is_store_distribution();
    let bundled = load_bundled_plugin_dll(&app);
    DistributionInfo {
        channel: if is_store {
            "microsoft_store".to_string()
        } else {
            "direct".to_string()
        },
        is_packaged_msix,
        self_updater_enabled: !is_store,
        bundled_plugin_available: bundled.is_some(),
        bundled_plugin_sha256: bundled.map(|(_, hash)| hash),
        app_version: app.package_info().version.to_string(),
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DetectedDlc {
    pub id: Option<String>,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DlcDetectionResult {
    pub ets2: Vec<DetectedDlc>,
    pub ats: Vec<DetectedDlc>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GameDiagnosticEntry {
    pub game: String,
    pub path: String,
    pub dll_exists: bool,
    pub ini_exists: bool,
    pub ini_token_ok: bool,
    pub ini_port_ok: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SystemDiagnosticsReport {
    pub token_configured: bool,
    pub portal_reachable: bool,
    pub pending_queue_count: usize,
    pub local_telemetry_port: u16,
    pub preferred_telemetry_port: u16,
    pub telemetry_port_fallback_active: bool,
    pub telemetry_listener_running: bool,
    pub telemetry_bind_error: Option<String>,
    pub companion_port: u16,
    pub companion_port_fallback_active: bool,
    pub distribution_channel: String,
    pub self_updater_enabled: bool,
    pub bundled_plugin_available: bool,
    pub bundled_plugin_sha256: Option<String>,
    pub last_error: Option<String>,
    pub games: Vec<GameDiagnosticEntry>,
}

#[allow(dead_code)]
fn get_registry_value(key: &str, value_name: &str) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let output = std::process::Command::new("reg")
            .args(["query", key, "/v", value_name])
            .creation_flags(0x08000000)
            .output()
            .ok()?;

        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                if line.contains(value_name) {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 3 {
                        return Some(parts[2..].join(" "));
                    }
                }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (key, value_name);
    }
    None
}

#[allow(dead_code)]
pub fn get_game_install_dir_from_registry(app_id: &str) -> Option<PathBuf> {
    let keys = [
        format!(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App {}", app_id),
        format!(r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Steam App {}", app_id),
        format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Steam App {}", app_id),
    ];

    for key in &keys {
        if let Some(path_str) = get_registry_value(key, "InstallLocation") {
            let path = PathBuf::from(path_str.trim());
            if path.exists() {
                return Some(path);
            }
        }
    }
    None
}

#[allow(dead_code)]
fn get_steam_path_from_registry() -> Option<PathBuf> {
    let keys = [
        (r"HKCU\Software\Valve\Steam", "SteamPath"),
        (r"HKLM\SOFTWARE\Valve\Steam", "InstallPath"),
        (r"HKLM\SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
    ];

    for (key, val) in &keys {
        if let Some(path_str) = get_registry_value(key, val) {
            let path = PathBuf::from(path_str.trim().replace('/', r"\"));
            if path.exists() {
                return Some(path);
            }
        }
    }
    None
}

pub fn get_documents_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(userprofile) = std::env::var("USERPROFILE") {
        let base = PathBuf::from(userprofile);
        dirs.push(base.join("Documents"));
        dirs.push(base.join("OneDrive").join("Documents"));
        dirs.push(base.join("OneDrive").join("ドキュメント"));
    }
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(home).join("Documents"));
    }
    dirs
}

pub fn find_game_dir_from_log(game_dir_name: &str) -> Option<PathBuf> {
    for doc_dir in get_documents_dirs() {
        let log_file = doc_dir.join(game_dir_name).join("game.log.txt");
        if let Ok(content) = fs::read_to_string(&log_file) {
            for line in content.lines() {
                if line.contains("Command line:") {
                    if let Some(start) = line.find('"') {
                        if let Some(end) = line[start + 1..].find('"') {
                            let exe_path = PathBuf::from(&line[start + 1..start + 1 + end]);
                            if let Some(game_root) = exe_path
                                .parent()
                                .and_then(|b| b.parent())
                                .and_then(|p| p.parent())
                            {
                                if game_root.exists() {
                                    return Some(game_root.to_path_buf());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn collect_steamapps_dirs() -> Vec<PathBuf> {
    let mut candidate_steam_dirs = vec![
        PathBuf::from(r"C:\Program Files (x86)\Steam"),
        PathBuf::from(r"C:\Program Files\Steam"),
    ];

    if let Some(steam_reg_path) = get_steam_path_from_registry() {
        candidate_steam_dirs.push(steam_reg_path);
    }

    for drive_letter in b'C'..=b'Z' {
        let dl = drive_letter as char;
        candidate_steam_dirs.push(PathBuf::from(format!(r"{}:\SteamLibrary", dl)));
        candidate_steam_dirs.push(PathBuf::from(format!(r"{}:\Steam", dl)));
        candidate_steam_dirs.push(PathBuf::from(format!(r"{}:\Games\SteamLibrary", dl)));
        candidate_steam_dirs.push(PathBuf::from(format!(r"{}:\Games\Steam", dl)));
    }

    let mut extra_dirs = Vec::new();
    for base in &candidate_steam_dirs {
        for vdf_sub in &[
            PathBuf::from("steamapps").join("libraryfolders.vdf"),
            PathBuf::from("libraryfolders.vdf"),
        ] {
            let vdf_path = base.join(vdf_sub);
            if let Ok(content) = fs::read_to_string(&vdf_path) {
                for line in content.lines() {
                    if line.contains("\"path\"") {
                        let parts: Vec<&str> = line.split('"').collect();
                        if parts.len() >= 4 {
                            let path_str = parts[3].replace(r"\\", r"\");
                            extra_dirs.push(PathBuf::from(path_str));
                        }
                    }
                }
            }
        }
    }
    candidate_steam_dirs.extend(extra_dirs);

    let mut seen = std::collections::HashSet::new();
    let mut steamapps_dirs = Vec::new();
    for steam_dir in candidate_steam_dirs {
        let steamapps = if steam_dir.join("steamapps").exists() {
            steam_dir.join("steamapps")
        } else {
            steam_dir
        };
        if steamapps.exists() {
            let key = steamapps.to_string_lossy().to_lowercase();
            if seen.insert(key) {
                steamapps_dirs.push(steamapps);
            }
        }
    }
    steamapps_dirs
}

pub fn find_installed_game_dirs() -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    let mut game_dirs = Vec::new();

    let mut push_if_game_dir = |dir: PathBuf| {
        if dir.join("bin").join("win_x64").exists() {
            let key = dir.to_string_lossy().to_lowercase();
            if seen.insert(key) {
                game_dirs.push(dir);
            }
        }
    };

    for (folder_name, app_id) in [
        ("Euro Truck Simulator 2", "227300"),
        ("American Truck Simulator", "270880"),
    ] {
        if let Some(dir) = find_game_dir_from_log(folder_name) {
            push_if_game_dir(dir);
        }
        if let Some(dir) = get_game_install_dir_from_registry(app_id) {
            push_if_game_dir(dir);
        }
    }

    for steamapps in collect_steamapps_dirs() {
        for folder_name in ["Euro Truck Simulator 2", "American Truck Simulator"] {
            let candidate = steamapps.join("common").join(folder_name);
            if candidate.exists() {
                push_if_game_dir(candidate);
            }
        }
    }

    game_dirs
}

fn get_ets2_dlc_name(app_id: &str) -> Option<&'static str> {
    match app_id {
        "227310" => Some("Going East!"),
        "304212" => Some("Scandinavia"),
        "304214" => Some("High Power Cargo Pack"),
        "388470" => Some("Cabin Accessories"),
        "388477" => Some("Schwarzmüller Trailer Pack"),
        "531130" => Some("Vive la France !"),
        "531131" => Some("Heavy Cargo Pack"),
        "558244" => Some("Italia"),
        "558245" => Some("Special Transport"),
        "925580" => Some("Beyond the Baltic Sea"),
        "933610" => Some("Krone Trailer Pack"),
        "1056760" => Some("Road to the Black Sea"),
        "1209460" => Some("Iberia"),
        "2004210" => Some("West Balkans"),
        "2604420" => Some("Greece"),
        "2780810" => Some("Nordic Horizons"),
        "3796990" => Some("Iceland"),
        "3809270" => Some("Coaches"),
        "3851260" => Some("Isle of Ireland"),
        "4400930" => Some("Soul of Anatolia"),
        _ => None,
    }
}

fn get_ats_dlc_name(app_id: &str) -> Option<&'static str> {
    match app_id {
        "463740" => Some("Arizona"),
        "620610" => Some("Heavy Cargo Pack"),
        "684630" => Some("New Mexico"),
        "800370" => Some("Oregon"),
        "962750" => Some("Special Transport"),
        "1015160" => Some("Washington"),
        "1104880" => Some("Utah"),
        "1209470" => Some("Idaho"),
        "1209471" => Some("Colorado"),
        "1415692" => Some("Wyoming"),
        "1465750" => Some("Texas"),
        "1811080" => Some("Montana"),
        "2209650" => Some("Oklahoma"),
        "2298430" => Some("Kansas"),
        "2543810" => Some("Nebraska"),
        "2585150" => Some("Arkansas"),
        "2730870" => Some("Missouri"),
        "3012580" => Some("Louisiana"),
        "3025440" => Some("Iowa"),
        "3486960" => Some("Illinois"),
        "3749870" => Some("South Dakota"),
        "4057480" => Some("British Columbia"),
        "4400790" => Some("North Dakota"),
        "4400800" => Some("Indiana"),
        _ => None,
    }
}

fn parse_acf_installed_dlcs(acf_content: &str) -> Vec<String> {
    let mut installed_app_ids = std::collections::HashSet::new();
    let mut disabled_app_ids = std::collections::HashSet::new();

    for line in acf_content.lines() {
        let trimmed = line.trim();
        if trimmed.contains("\"dlcappid\"") {
            let parts: Vec<&str> = trimmed.split('"').filter(|s| !s.trim().is_empty()).collect();
            if parts.len() >= 2 && parts[0] == "dlcappid" {
                let id = parts[1].trim();
                if id.chars().all(|c| c.is_ascii_digit()) && !id.is_empty() {
                    installed_app_ids.insert(id.to_string());
                }
            }
        }
        if trimmed.contains("\"DisabledDLC\"") {
            let parts: Vec<&str> = trimmed.split('"').filter(|s| !s.trim().is_empty()).collect();
            if parts.len() >= 2 && parts[0] == "DisabledDLC" {
                for id in parts[1].split(',') {
                    let clean = id.trim();
                    if !clean.is_empty() {
                        disabled_app_ids.insert(clean.to_string());
                    }
                }
            }
        }
    }

    installed_app_ids
        .into_iter()
        .filter(|id| !disabled_app_ids.contains(id))
        .collect()
}

#[tauri::command]
pub fn detect_installed_dlcs() -> DlcDetectionResult {
    let mut result = DlcDetectionResult::default();
    let mut ets2_ids = std::collections::HashSet::new();
    let mut ats_ids = std::collections::HashSet::new();

    for steamapps in collect_steamapps_dirs() {
        if let Ok(acf) = fs::read_to_string(steamapps.join("appmanifest_227300.acf")) {
            for id in parse_acf_installed_dlcs(&acf) {
                if ets2_ids.insert(id.clone()) {
                    let name = get_ets2_dlc_name(&id).map(|s| s.to_string()).unwrap_or_else(|| id.clone());
                    result.ets2.push(DetectedDlc { id: Some(id), name });
                }
            }
        }
        if let Ok(acf) = fs::read_to_string(steamapps.join("appmanifest_270880.acf")) {
            for id in parse_acf_installed_dlcs(&acf) {
                if ats_ids.insert(id.clone()) {
                    let name = get_ats_dlc_name(&id).map(|s| s.to_string()).unwrap_or_else(|| id.clone());
                    result.ats.push(DetectedDlc { id: Some(id), name });
                }
            }
        }
    }

    result
}

pub fn parse_plugin_dx11_enabled(content: &str) -> Option<bool> {
    let mut in_settings = false;
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_settings = trimmed.eq_ignore_ascii_case("[Settings]");
            continue;
        }
        if in_settings {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim().eq_ignore_ascii_case("InGameDx11") {
                    let val = v.trim().to_ascii_lowercase();
                    return Some(!(val == "0" || val == "false" || val == "off"));
                }
            }
        }
    }
    None
}

pub fn write_plugin_ini_checked(plugin_dir: &Path, token: &str, port: u16) -> Result<(), String> {
    let ini_path = plugin_dir.join("enjoy_telemetry.ini");
    let effective_port = if port >= 1024 { port } else { 3001 };
    let existing = fs::read_to_string(&ini_path).unwrap_or_default();
    let merged = merge_plugin_ini_content(&existing, token, effective_port);
    fs::write(&ini_path, merged)
        .map_err(|e| format!("{} の書き込みに失敗しました: {}", ini_path.display(), e))
}

fn write_plugin_ini_with_dx11(
    plugin_dir: &Path,
    token: &str,
    port: u16,
    in_game_dx11: bool,
) -> Result<(), String> {
    let ini_path = plugin_dir.join("enjoy_telemetry.ini");
    let effective_port = if port >= 1024 { port } else { 3001 };
    let existing = fs::read_to_string(&ini_path).unwrap_or_default();
    let merged = merge_plugin_ini_content_with_dx11(&existing, token, effective_port, Some(in_game_dx11));
    fs::write(&ini_path, merged)
        .map_err(|e| format!("{} の書き込みに失敗しました: {}", ini_path.display(), e))
}

fn merge_plugin_ini_content(existing: &str, token: &str, port: u16) -> String {
    merge_plugin_ini_content_with_dx11(existing, token, port, None)
}

fn merge_plugin_ini_content_with_dx11(
    existing: &str,
    token: &str,
    port: u16,
    in_game_dx11: Option<bool>,
) -> String {
    if existing.trim().is_empty() {
        let mut s = format!(
            "[Settings]\nToken={}\nServerIP=127.0.0.1\nServerPort={}\n",
            token, port
        );
        if let Some(enabled) = in_game_dx11 {
            s.push_str(&format!("InGameDx11={}\n", if enabled { 1 } else { 0 }));
        }
        return s;
    }

    let mut out: Vec<String> = Vec::new();
    let mut in_settings = false;
    let mut saw_settings = false;
    let mut wrote_token = false;
    let mut wrote_ip = false;
    let mut wrote_port = false;
    let mut wrote_dx11 = false;

    for raw_line in existing.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_settings {
                if !wrote_token {
                    out.push(format!("Token={}", token));
                    wrote_token = true;
                }
                if !wrote_ip {
                    out.push("ServerIP=127.0.0.1".to_string());
                    wrote_ip = true;
                }
                if !wrote_port {
                    out.push(format!("ServerPort={}", port));
                    wrote_port = true;
                }
                if let Some(enabled) = in_game_dx11 {
                    if !wrote_dx11 {
                        out.push(format!("InGameDx11={}", if enabled { 1 } else { 0 }));
                        wrote_dx11 = true;
                    }
                }
            }
            in_settings = trimmed.eq_ignore_ascii_case("[Settings]");
            if in_settings {
                saw_settings = true;
            }
            out.push(raw_line.to_string());
            continue;
        }

        if in_settings {
            if let Some((k, _)) = trimmed.split_once('=') {
                let key_norm = k.trim().to_ascii_lowercase();
                if key_norm == "token" {
                    out.push(format!("Token={}", token));
                    wrote_token = true;
                    continue;
                }
                if key_norm == "serverip" {
                    out.push("ServerIP=127.0.0.1".to_string());
                    wrote_ip = true;
                    continue;
                }
                if key_norm == "serverport" {
                    out.push(format!("ServerPort={}", port));
                    wrote_port = true;
                    continue;
                }
                if key_norm == "ingamedx11" {
                    if let Some(enabled) = in_game_dx11 {
                        out.push(format!("InGameDx11={}", if enabled { 1 } else { 0 }));
                        wrote_dx11 = true;
                        continue;
                    }
                }
            }
        }
        out.push(raw_line.to_string());
    }

    if in_settings {
        if !wrote_token {
            out.push(format!("Token={}", token));
        }
        if !wrote_ip {
            out.push("ServerIP=127.0.0.1".to_string());
        }
        if !wrote_port {
            out.push(format!("ServerPort={}", port));
        }
        if let Some(enabled) = in_game_dx11 {
            if !wrote_dx11 {
                out.push(format!("InGameDx11={}", if enabled { 1 } else { 0 }));
            }
        }
    } else if !saw_settings {
        out.push("[Settings]".to_string());
        out.push(format!("Token={}", token));
        out.push("ServerIP=127.0.0.1".to_string());
        out.push(format!("ServerPort={}", port));
        if let Some(enabled) = in_game_dx11 {
            out.push(format!("InGameDx11={}", if enabled { 1 } else { 0 }));
        }
    }

    let mut result = out.join("\n");
    if !result.ends_with('\n') {
        result.push('\n');
    }
    result
}

pub fn write_plugin_ini(plugin_dir: &Path, token: &str, port: u16) {
    let _ = write_plugin_ini_checked(plugin_dir, token, port);
}

pub fn update_plugin_token(token: &str, port: u16) {
    if token.trim().is_empty() {
        return;
    }
    for game_dir in find_installed_game_dirs() {
        let plugin_dir = game_dir.join("bin").join("win_x64").join("plugins");
        if !plugin_dir.exists() {
            let _ = fs::create_dir_all(&plugin_dir);
        }
        if plugin_dir.exists() {
            write_plugin_ini(&plugin_dir, token, port);
        }
    }
}

fn resolve_plugin_dll_bytes(app: &tauri::AppHandle) -> (Option<Vec<u8>>, Option<String>) {
    if let Some((bytes, _hash)) = load_bundled_plugin_dll(app) {
        return (Some(bytes), None);
    }

    if is_store_distribution() {
        return (
            None,
            Some("Store/MSIX 版には同梱プラグイン DLL が見つかりませんでした。".to_string()),
        );
    }

    let dll_url = format!("{}/downloads/enjoy_telemetry.dll", PORTAL_BASE_URL);
    let downloaded = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .ok()
        .and_then(|client| client.get(&dll_url).send().ok())
        .and_then(|res| {
            if res.status().is_success() {
                res.bytes().ok().map(|b| b.to_vec())
            } else {
                None
            }
        });

    match downloaded {
        Some(bytes) if !bytes.is_empty() => (Some(bytes), None),
        _ => (
            None,
            Some("enjoy_telemetry.dll を取得できませんでした（同梱・ポータル共に未取得）。".to_string()),
        ),
    }
}

fn resolve_effective_ini_token(plugin_dir: &Path, token: &str) -> String {
    let trimmed = token.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    let ini_path = plugin_dir.join("enjoy_telemetry.ini");
    if let Ok(content) = fs::read_to_string(&ini_path) {
        for line in content.lines() {
            if let Some(raw_tok) = line.strip_prefix("Token=") {
                let t = raw_tok.trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            }
        }
    }
    "UnknownToken".to_string()
}

fn install_plugin_into_dir(
    plugin_dir: &Path,
    token: &str,
    port: u16,
    dll_bytes: Option<&[u8]>,
) -> Result<(), String> {
    if !plugin_dir.exists() {
        fs::create_dir_all(plugin_dir).map_err(|e| {
            format!(
                "プラグインフォルダ ({}) を作成できませんでした: {}（ゲーム実行中やアクセス権不足の可能性があります）",
                plugin_dir.display(),
                e
            )
        })?;
    }

    if let Some(bytes) = dll_bytes {
        let dll_path = plugin_dir.join("enjoy_telemetry.dll");
        let new_hash = Sha256::digest(bytes);
        let should_write = match fs::read(&dll_path) {
            Ok(existing) => Sha256::digest(&existing).as_slice() != new_hash.as_slice(),
            Err(_) => true,
        };
        if should_write {
            fs::write(&dll_path, bytes).map_err(|e| {
                format!(
                    "enjoy_telemetry.dll ({}) の書き込みに失敗しました: {}（ETS2/ATS 起動中は上書きできません）",
                    dll_path.display(),
                    e
                )
            })?;
        }
    }

    let current_token = resolve_effective_ini_token(plugin_dir, token);
    write_plugin_ini_checked(plugin_dir, &current_token, port)
}

pub fn fix_plugin_config(app: &tauri::AppHandle, token: &str, port: u16) -> Option<String> {
    let (dll_bytes, fetch_err) = resolve_plugin_dll_bytes(app);
    let mut errors: Vec<String> = Vec::new();
    if let Some(err) = fetch_err {
        errors.push(err);
    }

    let game_dirs = find_installed_game_dirs();
    for game_dir in game_dirs {
        let plugin_dir = game_dir.join("bin").join("win_x64").join("plugins");
        if let Err(err) = install_plugin_into_dir(&plugin_dir, token, port, dll_bytes.as_deref()) {
            errors.push(err);
        }
    }

    if errors.is_empty() {
        None
    } else {
        Some(errors.join(" / "))
    }
}

fn resolve_manual_plugin_dir(selected: &Path) -> Result<PathBuf, String> {
    let name_lower = selected
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if name_lower == "plugins" {
        if let Some(parent) = selected.parent() {
            let parent_name = parent
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if parent_name == "win_x64" {
                return Ok(selected.to_path_buf());
            }
        }
    }

    if name_lower == "win_x64" {
        return Ok(selected.join("plugins"));
    }

    let win_x64 = selected.join("bin").join("win_x64");
    if win_x64.is_dir() {
        return Ok(win_x64.join("plugins"));
    }

    Err(format!(
        "選択されたフォルダ ({}) に bin\\win_x64 が見つかりません。ETS2 または ATS のゲームインストールフォルダを選択してください。",
        selected.display()
    ))
}

fn build_diagnostics_report(
    app: &tauri::AppHandle,
    last_error: Option<String>,
) -> SystemDiagnosticsReport {
    use std::sync::atomic::Ordering;

    let cfg = read_app_config(app);
    let token_configured = !cfg.telemetry_token.trim().is_empty();
    let pending_queue_count = count_pending_queue_files(app);
    let dist = get_distribution_info(app.clone());

    let app_state = app.state::<crate::AppState>();
    let active_tel_port = app_state.active_telemetry_port.load(Ordering::Relaxed);
    let preferred_tel_port = app_state.preferred_telemetry_port.load(Ordering::Relaxed);
    let tel_fallback = app_state.telemetry_port_fallback.load(Ordering::Relaxed);
    let tel_running = app_state.telemetry_listener_running.load(Ordering::Relaxed);
    let tel_bind_err = app_state
        .telemetry_bind_error
        .lock()
        .ok()
        .and_then(|g| g.clone());

    let comp_mgr = app.state::<crate::companion_server::CompanionServerManager>();
    let active_comp_port = comp_mgr.active_port.load(Ordering::Relaxed);
    let comp_fallback = comp_mgr.fallback_active.load(Ordering::Relaxed);

    let time_url = format!("{}/api/desktop/time", PORTAL_BASE_URL);
    let portal_reachable = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .ok()
        .and_then(|c| c.get(&time_url).send().ok())
        .map(|r| r.status().is_success())
        .unwrap_or(false);

    let expected_port_line = format!("ServerPort={}", active_tel_port);
    let mut games = Vec::new();
    for game_dir in find_installed_game_dirs() {
        let plugin_dir = game_dir.join("bin").join("win_x64").join("plugins");
        let dll_path = plugin_dir.join("enjoy_telemetry.dll");
        let ini_path = plugin_dir.join("enjoy_telemetry.ini");

        let mut ini_token_ok = false;
        let mut ini_port_ok = false;
        if let Ok(ini_text) = fs::read_to_string(&ini_path) {
            ini_port_ok = ini_text.lines().any(|l| l.trim() == expected_port_line);
            for line in ini_text.lines() {
                if let Some(tok) = line.strip_prefix("Token=") {
                    let t = tok.trim();
                    ini_token_ok = !t.is_empty() && t != "UnknownToken";
                }
            }
        }

        let dir_str = game_dir.to_string_lossy().to_string();
        let game_label = if dir_str.contains("American Truck Simulator") {
            "ATS".to_string()
        } else {
            "ETS2".to_string()
        };

        games.push(GameDiagnosticEntry {
            game: game_label,
            path: dir_str,
            dll_exists: dll_path.exists(),
            ini_exists: ini_path.exists(),
            ini_token_ok,
            ini_port_ok,
        });
    }

    SystemDiagnosticsReport {
        token_configured,
        portal_reachable,
        pending_queue_count,
        local_telemetry_port: active_tel_port,
        preferred_telemetry_port: preferred_tel_port,
        telemetry_port_fallback_active: tel_fallback,
        telemetry_listener_running: tel_running,
        telemetry_bind_error: tel_bind_err,
        companion_port: active_comp_port,
        companion_port_fallback_active: comp_fallback,
        distribution_channel: dist.channel,
        self_updater_enabled: dist.self_updater_enabled,
        bundled_plugin_available: dist.bundled_plugin_available,
        bundled_plugin_sha256: dist.bundled_plugin_sha256,
        last_error,
        games,
    }
}

#[tauri::command]
pub fn run_system_diagnostics(app: tauri::AppHandle) -> SystemDiagnosticsReport {
    build_diagnostics_report(&app, None)
}

#[tauri::command]
pub fn repair_plugin_installation(app: tauri::AppHandle) -> SystemDiagnosticsReport {
    let cfg = read_app_config(&app);
    let port = app
        .state::<crate::AppState>()
        .active_telemetry_port
        .load(std::sync::atomic::Ordering::Relaxed);
    let err = fix_plugin_config(&app, &cfg.telemetry_token, port);
    build_diagnostics_report(&app, err)
}

#[tauri::command]
pub fn get_plugin_dx11_enabled() -> Result<bool, String> {
    let mut saw_false = false;
    for game_dir in find_installed_game_dirs() {
        let ini_path = game_dir
            .join("bin")
            .join("win_x64")
            .join("plugins")
            .join("enjoy_telemetry.ini");
        if let Ok(content) = fs::read_to_string(&ini_path) {
            if let Some(false) = parse_plugin_dx11_enabled(&content) {
                saw_false = true;
            }
        }
    }
    Ok(!saw_false)
}

#[tauri::command]
pub fn set_plugin_dx11_enabled(app: tauri::AppHandle, enabled: bool) -> Result<bool, String> {
    let cfg = read_app_config(&app);
    let port = app
        .state::<crate::AppState>()
        .active_telemetry_port
        .load(std::sync::atomic::Ordering::Relaxed);

    let mut errors: Vec<String> = Vec::new();
    for game_dir in find_installed_game_dirs() {
        let plugin_dir = game_dir.join("bin").join("win_x64").join("plugins");
        if !plugin_dir.exists() {
            if let Err(e) = fs::create_dir_all(&plugin_dir) {
                errors.push(format!(
                    "プラグインフォルダ ({}) を作成できませんでした: {}",
                    plugin_dir.display(),
                    e
                ));
                continue;
            }
        }
        let current_token = resolve_effective_ini_token(&plugin_dir, &cfg.telemetry_token);
        if let Err(err) = write_plugin_ini_with_dx11(&plugin_dir, &current_token, port, enabled) {
            errors.push(err);
        }
    }

    if !errors.is_empty() {
        return Err(errors.join(" / "));
    }

    let bridge_mgr = app.state::<crate::in_game_bridge::InGameBridgeManager>();
    if let Ok(mut opts) = bridge_mgr.options.lock() {
        opts.dx11_plugin_enabled = enabled;
    }
    if let Ok(mut st) = bridge_mgr.status.lock() {
        st.dx11_plugin_enabled = enabled;
    }

    Ok(enabled)
}

#[tauri::command]
pub fn install_plugin_to_directory(
    app: tauri::AppHandle,
    dir_path: String,
) -> Result<SystemDiagnosticsReport, String> {
    let trimmed = dir_path.trim();
    if trimmed.is_empty() {
        return Err("フォルダパスが指定されていません。".to_string());
    }
    let selected = PathBuf::from(trimmed);
    let plugin_dir = resolve_manual_plugin_dir(&selected)?;
    let (dll_bytes, fetch_err) = resolve_plugin_dll_bytes(&app);
    if dll_bytes.is_none() {
        return Err(fetch_err.unwrap_or_else(|| {
            "enjoy_telemetry.dll を取得できませんでした。".to_string()
        }));
    }

    let cfg = read_app_config(&app);
    let port = app
        .state::<crate::AppState>()
        .active_telemetry_port
        .load(std::sync::atomic::Ordering::Relaxed);
    install_plugin_into_dir(&plugin_dir, &cfg.telemetry_token, port, dll_bytes.as_deref())?;
    Ok(build_diagnostics_report(&app, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_plugin_ini_preserves_existing_keys_and_sections() {
        let existing = "\
# Custom comment
[Settings]
Token=OLD_TOKEN
ServerIP=127.0.0.1
ServerPort=3001
InGameDx11=1
PortalHost=portal.truckers.jp
PortalPort=443

[Advanced]
CustomFlag=true
";
        let merged = merge_plugin_ini_content(existing, "NEW_TOKEN", 39105);
        assert!(merged.contains("# Custom comment"));
        assert!(merged.contains("Token=NEW_TOKEN"));
        assert!(merged.contains("ServerIP=127.0.0.1"));
        assert!(merged.contains("ServerPort=39105"));
        assert!(merged.contains("InGameDx11=1"));
        assert!(merged.contains("PortalHost=portal.truckers.jp"));
        assert!(merged.contains("PortalPort=443"));
        assert!(merged.contains("[Advanced]\nCustomFlag=true"));
        assert!(!merged.contains("OLD_TOKEN"));
        assert!(!merged.contains("ServerPort=3001"));
    }

    #[test]
    fn parse_plugin_dx11_enabled_handles_missing_enabled_and_disabled() {
        assert_eq!(parse_plugin_dx11_enabled("[Settings]\nToken=ABC\n"), None);
        assert_eq!(
            parse_plugin_dx11_enabled("[Settings]\nToken=ABC\nInGameDx11=1\n"),
            Some(true)
        );
        assert_eq!(
            parse_plugin_dx11_enabled("[Settings]\nToken=ABC\nInGameDx11=0\n"),
            Some(false)
        );
        assert_eq!(
            parse_plugin_dx11_enabled("[Settings]\ningamedx11 = false\n"),
            Some(false)
        );
    }

    #[test]
    fn merge_plugin_ini_with_dx11_toggles_and_preserves_other_keys() {
        let base = "[Settings]\nToken=TOK1\nServerIP=127.0.0.1\nServerPort=3001\nPortalHost=portal.truckers.jp\n";
        let disabled = merge_plugin_ini_content_with_dx11(base, "TOK1", 3001, Some(false));
        assert!(disabled.contains("InGameDx11=0"));
        assert!(disabled.contains("PortalHost=portal.truckers.jp"));
        assert_eq!(parse_plugin_dx11_enabled(&disabled), Some(false));

        let reenabled = merge_plugin_ini_content_with_dx11(&disabled, "TOK2", 39102, Some(true));
        assert!(reenabled.contains("Token=TOK2"));
        assert!(reenabled.contains("ServerPort=39102"));
        assert!(reenabled.contains("InGameDx11=1"));
        assert!(!reenabled.contains("InGameDx11=0"));
        assert_eq!(parse_plugin_dx11_enabled(&reenabled), Some(true));

        let fresh = merge_plugin_ini_content_with_dx11("", "FRESH", 3001, Some(false));
        assert!(fresh.contains("[Settings]\nToken=FRESH\nServerIP=127.0.0.1\nServerPort=3001\nInGameDx11=0\n"));
    }
}
