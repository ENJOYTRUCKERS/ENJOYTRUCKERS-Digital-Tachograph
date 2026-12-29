use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DetectedEnvironment {
    /// "standard" | "truckersmp" | "promods" | "sakurajimap"
    pub map_environment: String,
    pub is_truckersmp: bool,
    pub is_convoy: bool,
    pub convoy_session_id: Option<String>,
    pub connected_server_id: Option<u32>,
    pub connected_server_name: Option<String>,
    pub connected_server_ip: Option<String>,
    pub connected_server_port: Option<u16>,
    /// "server" | "local" | "convoy" | "unknown"
    pub weather_sync: String,
    pub mounted_mods: Vec<String>,
    pub map_dlcs: Vec<String>,
    pub local_no_collision_zone: bool,
    /// "sdk" | "log" | "none"
    pub detection_source: String,
    pub sdk_ping_ms: Option<u32>,
    pub updated_at: u64,
}

impl DetectedEnvironment {
    pub fn unknown() -> Self {
        Self {
            map_environment: "standard".to_string(),
            weather_sync: "unknown".to_string(),
            detection_source: "none".to_string(),
            ..Self::default()
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SdkNearbyPlayer {
    pub player_id: u32,
    pub account_id: u32,
    #[serde(default)]
    pub steam_id: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub tag_text: String,
    #[serde(default)]
    pub tag_color: String,
    #[serde(default)]
    pub is_patron: bool,
    #[serde(default)]
    pub is_game_moderator: bool,
    #[serde(default)]
    pub is_team_member: bool,
    #[serde(default)]
    pub is_manager: bool,
    #[serde(default)]
    pub latency_ms: u32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    #[serde(default)]
    pub qw: f64,
    #[serde(default)]
    pub qx: f64,
    #[serde(default)]
    pub qy: f64,
    #[serde(default)]
    pub qz: f64,
    #[serde(default)]
    pub vx: f64,
    #[serde(default)]
    pub vy: f64,
    #[serde(default)]
    pub vz: f64,
    #[serde(default)]
    pub bbox_w: f64,
    #[serde(default)]
    pub bbox_h: f64,
    #[serde(default)]
    pub bbox_l: f64,
    #[serde(default)]
    pub has_trailer: bool,
    #[serde(default)]
    pub trailer_x: f64,
    #[serde(default)]
    pub trailer_y: f64,
    #[serde(default)]
    pub trailer_z: f64,
    #[serde(default)]
    pub trailer_qw: f64,
    #[serde(default)]
    pub trailer_qx: f64,
    #[serde(default)]
    pub trailer_qy: f64,
    #[serde(default)]
    pub trailer_qz: f64,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TmpSdkPacket {
    #[serde(default)]
    pub game_id: String,
    #[serde(default)]
    pub client_version: String,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub server_id: u32,
    #[serde(default)]
    pub last_ping_ms: u32,
    #[serde(default)]
    pub mounted_packages: Vec<String>,
    #[serde(default)]
    pub local_no_collision_zone: bool,
    #[serde(default)]
    pub players: Vec<SdkNearbyPlayer>,
    #[serde(default)]
    pub timestamp: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TmpTelemetryLogState {
    pub connected_server_name: Option<String>,
    pub environment_sync: Option<bool>,
    pub mounted_mods: Vec<String>,
    pub map_dlcs: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TmpClientLogState {
    pub connected: bool,
    pub server_ip: Option<String>,
    pub server_port: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameLogState {
    pub mounted_mods: Vec<String>,
    pub active_map_mbd: Option<String>,
    pub is_convoy: bool,
    pub convoy_session_id: Option<String>,
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Parses TruckersMP `config.txt` (leading `//` comment header + JSON) and extracts `general.weather_sync`.
pub fn parse_tmp_config_weather_sync(content: &str) -> Option<bool> {
    let cleaned: String = content
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let v: serde_json::Value = serde_json::from_str(&cleaned).ok()?;
    v.get("general")
        .and_then(|g| g.get("weather_sync"))
        .and_then(|b| b.as_bool())
}

/// Parses TruckersMP `logs/telemetry_YYYY.MM.DD.jsonl` to extract server join/leave, mods, map DLCs, and weather sync.
pub fn parse_tmp_telemetry_jsonl(content: &str) -> TmpTelemetryLogState {
    let mut state = TmpTelemetryLogState::default();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        let name = v.get("Name").and_then(|n| n.as_str()).unwrap_or("");
        let props = v.get("Props");
        match name {
            "Session.Start" => {
                state.connected_server_name = None;
                state.mounted_mods.clear();
                state.map_dlcs.clear();
            }
            "Server.Joined" => {
                if let Some(sname) = props
                    .and_then(|p| p.get("Name"))
                    .and_then(|s| s.as_str())
                {
                    let sname = sname.trim();
                    if !sname.is_empty() {
                        state.connected_server_name = Some(sname.to_string());
                    }
                }
            }
            "Server.Left" => {
                state.connected_server_name = None;
            }
            "Mods.Mount" => {
                if let Some(mname) = props
                    .and_then(|p| p.get("Name"))
                    .and_then(|s| s.as_str())
                {
                    let mname = mname.trim().to_string();
                    if !mname.is_empty() && !state.mounted_mods.contains(&mname) {
                        state.mounted_mods.push(mname);
                    }
                }
            }
            "DLC.1" => {
                let features = props
                    .and_then(|p| p.get("Features"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("");
                let owned = props
                    .and_then(|p| p.get("Owned"))
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false);
                if owned && features.contains("map") {
                    if let Some(id_val) = props.and_then(|p| p.get("ID")) {
                        let id_str = id_val.to_string().trim_matches('"').to_string();
                        if !id_str.is_empty() && !state.map_dlcs.contains(&id_str) {
                            state.map_dlcs.push(id_str);
                        }
                    }
                }
            }
            "Settings.1" => {
                if let Some(env_sync) = props
                    .and_then(|p| p.get("Game.EnvironmentSync"))
                    .and_then(|b| b.as_bool())
                {
                    state.environment_sync = Some(env_sync);
                }
            }
            _ => {}
        }
    }
    state
}

/// Parses TruckersMP `logs/client_YYYY_MM_DD_log.txt` for active server IP:port and connection status.
pub fn parse_tmp_client_log(content: &str) -> TmpClientLogState {
    let mut state = TmpClientLogState::default();
    for line in content.lines() {
        if let Some(idx) = line.find("[net] Connecting to ") {
            let rest = &line[idx + "[net] Connecting to ".len()..];
            let addr = rest.trim().trim_end_matches('.');
            if let Some((ip, port_str)) = addr.rsplit_once(':') {
                if let Ok(port) = port_str.parse::<u16>() {
                    state.server_ip = Some(ip.to_string());
                    state.server_port = Some(port);
                    state.connected = false;
                }
            }
        } else if line.contains("[net] Connection successfully established!") {
            state.connected = true;
        } else if line.contains("[net] Disconnecting the client")
            || line.contains("[net] Shutdown successfully")
            || line.contains("[net] Banned from the TruckersMP network")
            || line.contains("[net] Connection closed")
        {
            state.connected = false;
        }
    }
    state
}

/// Parses SCS `game.log.txt` from the latest session (`log created on`) onward.
pub fn parse_game_log(content: &str) -> GameLogState {
    let start_idx = content.rfind("log created on").unwrap_or(0);
    let session = &content[start_idx..];
    let mut state = GameLogState::default();

    for line in session.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("[mod_package_manager] mod \"") && lower.contains("has been mounted") {
            if let Some(q1) = line.find("Mod \"") {
                let rest = &line[q1 + 5..];
                if let Some(q2) = rest.find('"') {
                    let mod_name = rest[..q2].trim().to_string();
                    if !mod_name.is_empty() && !state.mounted_mods.contains(&mod_name) {
                        state.mounted_mods.push(mod_name);
                    }
                }
            }
        }
        if let Some(pkg_idx) = line.find("package_name:") {
            let rest = &line[pkg_idx + "package_name:".len()..];
            let pkg = rest
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .trim_end_matches(')');
            if !pkg.is_empty() && !state.mounted_mods.contains(&pkg.to_string()) {
                state.mounted_mods.push(pkg.to_string());
            }
        }
        if let Some(mbd_idx) = lower.find("map/") {
            let rest = &lower[mbd_idx..];
            if let Some(end) = rest.find(".mbd") {
                let mbd = rest[..end + 4].to_string();
                if mbd.starts_with("map/") && mbd.len() < 48 {
                    state.active_map_mbd = Some(mbd);
                }
            }
        }
        if lower.contains("[MP] Session started")
            || lower.contains("convoy") && (lower.contains("session joined") || lower.contains("session created"))
            || lower.contains("mp] connected to session")
        {
            state.is_convoy = true;
            if let Some(id_pos) = line.find("session") {
                let snippet = line[id_pos..].trim();
                if !snippet.is_empty() && snippet.len() < 96 {
                    state.convoy_session_id = Some(snippet.to_string());
                }
            }
        }
        if lower.contains("[mp] session left")
            || lower.contains("convoy") && lower.contains("session closed")
        {
            state.is_convoy = false;
            state.convoy_session_id = None;
        }
    }

    state
}

fn contains_any_case_insensitive(items: &[String], needles: &[&str]) -> bool {
    items.iter().any(|item| {
        let lower = item.to_ascii_lowercase();
        needles.iter().any(|n| lower.contains(n))
    })
}

/// Resolves the canonical `DetectedEnvironment` following the strict priority:
/// `sakurajimap > promods > truckersmp > standard` (convoy tracked as a separate flag).
pub fn resolve_environment(
    tmp_dll_loaded: bool,
    multiplayer_time_offset: i64,
    game_log: &GameLogState,
    tmp_tel: &TmpTelemetryLogState,
    tmp_client: &TmpClientLogState,
    config_weather_sync: Option<bool>,
    sdk_packet: Option<&TmpSdkPacket>,
    now_secs: u64,
) -> DetectedEnvironment {
    let mut mods = game_log.mounted_mods.clone();
    for m in &tmp_tel.mounted_mods {
        if !mods.contains(m) {
            mods.push(m.clone());
        }
    }
    let sdk_fresh = sdk_packet
        .map(|p| p.timestamp == 0 || now_secs.saturating_sub(p.timestamp) <= 10)
        .unwrap_or(false);
    if sdk_fresh {
        if let Some(p) = sdk_packet {
            for pkg in &p.mounted_packages {
                if !mods.contains(pkg) {
                    mods.push(pkg.clone());
                }
            }
        }
    }

    let is_tmp = (sdk_fresh && sdk_packet.map(|p| p.connected).unwrap_or(false))
        || tmp_dll_loaded
        || tmp_client.connected
        || tmp_tel.connected_server_name.is_some();

    let server_name = tmp_tel.connected_server_name.clone();
    let server_name_is_promods = server_name
        .as_deref()
        .map(|s| s.to_ascii_lowercase().contains("promods"))
        .unwrap_or(false);
    let mbd_is_japan = game_log
        .active_map_mbd
        .as_deref()
        .map(|m| m.contains("japan") || m.contains("sakura"))
        .unwrap_or(false);

    let has_sakura = mbd_is_japan || contains_any_case_insensitive(&mods, &["sakuraji", "sakurajimap"]);
    let has_promods = server_name_is_promods
        || contains_any_case_insensitive(&mods, &["promods", "pm_eu", "pm_can"]);

    let map_environment = if has_sakura {
        "sakurajimap"
    } else if has_promods {
        "promods"
    } else if is_tmp {
        "truckersmp"
    } else {
        "standard"
    }
    .to_string();

    let is_convoy = !is_tmp && (game_log.is_convoy || multiplayer_time_offset != 0);

    let weather_sync = if is_convoy {
        "convoy".to_string()
    } else if is_tmp {
        match tmp_tel.environment_sync.or(config_weather_sync) {
            Some(true) => "server".to_string(),
            Some(false) => "local".to_string(),
            None => "unknown".to_string(),
        }
    } else {
        "local".to_string()
    };

    let connected_server_id = if sdk_fresh {
        sdk_packet.filter(|p| p.connected && p.server_id > 0).map(|p| p.server_id)
    } else {
        None
    };

    let detection_source = if sdk_fresh {
        "sdk"
    } else if is_tmp || is_convoy || !mods.is_empty() || game_log.active_map_mbd.is_some() {
        "log"
    } else {
        "none"
    }
    .to_string();

    DetectedEnvironment {
        map_environment,
        is_truckersmp: is_tmp,
        is_convoy,
        convoy_session_id: if is_convoy {
            game_log.convoy_session_id.clone()
        } else {
            None
        },
        connected_server_id,
        connected_server_name: if is_tmp { server_name } else { None },
        connected_server_ip: if is_tmp {
            tmp_client.server_ip.clone()
        } else {
            None
        },
        connected_server_port: if is_tmp { tmp_client.server_port } else { None },
        weather_sync,
        mounted_mods: mods,
        map_dlcs: tmp_tel.map_dlcs.clone(),
        local_no_collision_zone: if sdk_fresh {
            sdk_packet.map(|p| p.local_no_collision_zone).unwrap_or(false)
        } else {
            false
        },
        detection_source,
        sdk_ping_ms: if sdk_fresh {
            sdk_packet.map(|p| p.last_ping_ms)
        } else {
            None
        },
        updated_at: now_secs,
    }
}

fn find_newest_matching_file(dir: &Path, prefix: &str, suffix: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !fname.starts_with(prefix) || !fname.ends_with(suffix) {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(UNIX_EPOCH);
        if best
            .as_ref()
            .map(|(bt, _)| modified > *bt)
            .unwrap_or(true)
        {
            best = Some((modified, path));
        }
    }
    best.map(|(_, p)| p)
}

fn read_tail_string(path: &Path, max_bytes: usize) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len() as usize;
    let start = len.saturating_sub(max_bytes);
    f.seek(SeekFrom::Start(start as u64)).ok()?;
    let mut buf = Vec::with_capacity(len - start);
    f.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn get_documents_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let p = PathBuf::from(profile).join("Documents");
            if p.exists() {
                return Some(p);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            let p = PathBuf::from(home).join("Documents");
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn is_truckersmp_dll_loaded() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, Process32FirstW, Process32NextW,
        MODULEENTRY32W, PROCESSENTRY32W, TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32,
        TH32CS_SNAPPROCESS,
    };

    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut pe = PROCESSENTRY32W::default();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut target_pid: Option<u32> = None;

        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let end = pe
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(pe.szExeFile.len());
                let exe = String::from_utf16_lossy(&pe.szExeFile[..end]).to_ascii_lowercase();
                if exe == "eurotrucks2.exe" || exe == "amtrucks.exe" {
                    target_pid = Some(pe.th32ProcessID);
                    break;
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);

        let Some(pid) = target_pid else {
            return false;
        };

        let Ok(mod_snap) =
            CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid)
        else {
            return false;
        };
        let mut me = MODULEENTRY32W::default();
        me.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
        let mut found = false;

        if Module32FirstW(mod_snap, &mut me).is_ok() {
            loop {
                let end = me
                    .szModule
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(me.szModule.len());
                let mname = String::from_utf16_lossy(&me.szModule[..end]).to_ascii_lowercase();
                if mname == "core_ets2mp.dll" || mname == "core_atsmp.dll" {
                    found = true;
                    break;
                }
                if Module32NextW(mod_snap, &mut me).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(mod_snap);
        found
    }
}

#[cfg(not(target_os = "windows"))]
fn is_truckersmp_dll_loaded() -> bool {
    false
}

/// Detects the current game environment from DLL injection, local SCS/TMP logs, and optional native SDK packet.
pub fn detect_local_environment(
    game_hint: &str,
    multiplayer_time_offset: i64,
    sdk_packet: Option<&TmpSdkPacket>,
) -> DetectedEnvironment {
    let now = now_unix_secs();
    let is_ats = game_hint.to_ascii_lowercase().contains("ats")
        || game_hint.to_ascii_lowercase().contains("american");
    let docs = get_documents_dir();

    let (game_log_state, tmp_tel_state, tmp_client_state, cfg_weather_sync) =
        if let Some(docs_dir) = docs {
            let game_folder = if is_ats {
                "American Truck Simulator"
            } else {
                "Euro Truck Simulator 2"
            };
            let mp_folder = if is_ats { "ATSMP" } else { "ETS2MP" };

            let gl = docs_dir
                .join(game_folder)
                .join("game.log.txt");
            let gl_state = read_tail_string(&gl, 256 * 1024)
                .map(|c| parse_game_log(&c))
                .unwrap_or_default();

            let mp_dir = docs_dir.join(mp_folder);
            let cfg_ws = fs::read_to_string(mp_dir.join("config.txt"))
                .ok()
                .and_then(|c| parse_tmp_config_weather_sync(&c));

            let logs_dir = mp_dir.join("logs");
            let tel_state = find_newest_matching_file(&logs_dir, "telemetry_", ".jsonl")
                .and_then(|p| read_tail_string(&p, 512 * 1024))
                .map(|c| parse_tmp_telemetry_jsonl(&c))
                .unwrap_or_default();

            let cli_state = find_newest_matching_file(&logs_dir, "client_", "_log.txt")
                .and_then(|p| read_tail_string(&p, 256 * 1024))
                .map(|c| parse_tmp_client_log(&c))
                .unwrap_or_default();

            (gl_state, tel_state, cli_state, cfg_ws)
        } else {
            (
                GameLogState::default(),
                TmpTelemetryLogState::default(),
                TmpClientLogState::default(),
                None,
            )
        };

    let tmp_dll = is_truckersmp_dll_loaded();
    resolve_environment(
        tmp_dll,
        multiplayer_time_offset,
        &game_log_state,
        &tmp_tel_state,
        &tmp_client_state,
        cfg_weather_sync,
        sdk_packet,
        now,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_tmp_config_weather_sync() {
        let raw = r#"// This file has been generated by ETS2MP client core.
// Do not edit it if you are not sure about that what you are doing.
// Generate time: 13.12.2026 23:00:04
{
   "general" : {
      "weather_sync" : false
   }
}"#;
        assert_eq!(parse_tmp_config_weather_sync(raw), Some(false));
        let raw_true = "// header\n{\"general\":{\"weather_sync\":true}}";
        assert_eq!(parse_tmp_config_weather_sync(raw_true), Some(true));
    }

    #[test]
    fn parses_real_tmp_telemetry_jsonl_events() {
        let jsonl = r#"
{"Name":"Session.Start","Props":{"Env":"Production","GameID":"227300"},"Timestamp":1797161084849}
{"Name":"Mods.Mount","Props":{"Name":"frosty_v10_9_ets2.scs"},"Timestamp":1797161093611}
{"Name":"DLC.1","Props":{"Features":"map,cargo","Game":"eut2","ID":925580,"Owned":true},"Timestamp":1797161100877}
{"Name":"Server.Joined","Props":{"Name":"Arcade"},"Timestamp":1797161226491}
{"Name":"Settings.1","Props":{"Game.EnvironmentSync":false},"Timestamp":1797161550720}
"#;
        let st = parse_tmp_telemetry_jsonl(jsonl);
        assert_eq!(st.connected_server_name.as_deref(), Some("Arcade"));
        assert_eq!(st.environment_sync, Some(false));
        assert_eq!(st.mounted_mods, vec!["frosty_v10_9_ets2.scs"]);
        assert_eq!(st.map_dlcs, vec!["925580"]);
    }

    #[test]
    fn parses_real_tmp_client_log_connection_lifecycle() {
        let log_connected = r#"
[20:26:55] <info> [net] Connecting to 51.210.228.154:41703.
[20:27:06] <info> [net] Connection successfully established!
"#;
        let st = parse_tmp_client_log(log_connected);
        assert!(st.connected);
        assert_eq!(st.server_ip.as_deref(), Some("51.210.228.154"));
        assert_eq!(st.server_port, Some(41703));

        let log_left = r#"
[21:03:00] <info> [net] Connecting to 51.210.222.226:32651.
[21:03:08] <info> [net] Connection successfully established!
[22:59:37] <info> [net] Disconnecting the client...
"#;
        let st2 = parse_tmp_client_log(log_left);
        assert!(!st2.connected);
        assert_eq!(st2.server_ip.as_deref(), Some("51.210.222.226"));
        assert_eq!(st2.server_port, Some(32651));
    }

    #[test]
    fn priority_resolves_sakurajimap_over_promods_over_tmp_over_standard() {
        let gl_jp = GameLogState {
            mounted_mods: vec!["SAKURAJIMAP_v1.scs".into()],
            active_map_mbd: Some("map/japan.mbd".into()),
            ..Default::default()
        };
        let env_jp = resolve_environment(
            true,
            0,
            &gl_jp,
            &TmpTelemetryLogState::default(),
            &TmpClientLogState::default(),
            None,
            None,
            100,
        );
        assert_eq!(env_jp.map_environment, "sakurajimap");

        let tel_pm = TmpTelemetryLogState {
            connected_server_name: Some("ProMods".into()),
            environment_sync: Some(true),
            ..Default::default()
        };
        let env_pm = resolve_environment(
            true,
            0,
            &GameLogState::default(),
            &tel_pm,
            &TmpClientLogState::default(),
            Some(false),
            None,
            100,
        );
        assert_eq!(env_pm.map_environment, "promods");
        assert_eq!(env_pm.weather_sync, "server");

        let env_convoy = resolve_environment(
            false,
            120,
            &GameLogState::default(),
            &TmpTelemetryLogState::default(),
            &TmpClientLogState::default(),
            None,
            None,
            100,
        );
        assert_eq!(env_convoy.map_environment, "standard");
        assert!(env_convoy.is_convoy);
        assert_eq!(env_convoy.weather_sync, "convoy");
    }

    #[test]
    fn sdk_packet_takes_precedence_for_server_and_mounted_packages() {
        let sdk = TmpSdkPacket {
            game_id: "ets2".into(),
            client_version: "1.53".into(),
            connected: true,
            server_id: 2,
            last_ping_ms: 42,
            mounted_packages: vec!["hq_final.mp".into(), "cd_changes.mp".into()],
            local_no_collision_zone: true,
            players: vec![],
            timestamp: 99,
        };
        let env = resolve_environment(
            false,
            0,
            &GameLogState::default(),
            &TmpTelemetryLogState::default(),
            &TmpClientLogState::default(),
            Some(true),
            Some(&sdk),
            100,
        );
        assert_eq!(env.map_environment, "truckersmp");
        assert_eq!(env.detection_source, "sdk");
        assert_eq!(env.connected_server_id, Some(2));
        assert_eq!(env.sdk_ping_ms, Some(42));
        assert!(env.local_no_collision_zone);
        assert!(env.mounted_mods.contains(&"hq_final.mp".to_string()));
    }
}
