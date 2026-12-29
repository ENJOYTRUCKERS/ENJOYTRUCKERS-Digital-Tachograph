//! Desktop-only Local `.scs` Direct-Read 3D World & Vehicle Cache Server.
//! STRICT COPYRIGHT BOUNDARY: Reads ONLY the user's own Steam `.scs` files locally,
//! caches extracted `.emg`/`.ejc`/`.webp` under app_local_data_dir (default 2GB LRU),
//! and serves strictly on `127.0.0.1` with a per-launch random 32-byte session token.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::SystemTime;

use enjoy_earth_core::ejc_writer::encode_ejc;
use enjoy_earth_core::hashfs::VirtualFs;
use enjoy_earth_core::ppd::PpdCache;
use enjoy_earth_core::sector::parse_sector_files_with_ppd;
use enjoy_earth_core::sii::SiiDefs;
use enjoy_earth_core::terrain::build_terrain_grid_with_mask;
use enjoy_earth_core::vehicle_mesh::{extract_vehicle_emg, sanitize_vehicle_key};
use rand::TryRng;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tiny_http::{Header, Method, Response, Server, StatusCode};

use crate::city_extractor::read_build_id;
use crate::plugin_manager::find_installed_game_dirs;
use crate::telemetry::{read_app_config, write_app_config};

fn default_true() -> bool {
    true
}
fn default_max_cache_mb() -> u64 {
    2048
}
fn default_quality() -> String {
    "medium".to_string()
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Local3dConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_max_cache_mb")]
    pub max_cache_mb: u64,
    #[serde(default = "default_quality")]
    pub quality: String,
    pub custom_ets2_dir: Option<String>,
    pub custom_ats_dir: Option<String>,
}

impl Default for Local3dConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_cache_mb: 2048,
            quality: "medium".to_string(),
            custom_ets2_dir: None,
            custom_ats_dir: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Local3dStatus {
    pub available: bool,
    pub enabled: bool,
    pub base_url: Option<String>,
    pub token: String,
    pub quality: String,
    pub games: Vec<String>,
    pub detected_paths: HashMap<String, String>,
    pub cache_bytes: u64,
    pub max_cache_bytes: u64,
    pub cache_dir: String,
}

struct MountedGame {
    vfs: VirtualFs,
    defs: SiiDefs,
    ppd_cache: PpdCache,
    build_id: String,
    map_prefix: String,
}

struct Local3dInner {
    config: Local3dConfig,
    cache_root: PathBuf,
    port: Option<u16>,
    token: String,
    detected_paths: HashMap<String, String>,
    mounted: HashMap<String, Arc<MountedGame>>,
}

pub struct Local3dManager {
    inner: Arc<Mutex<Local3dInner>>,
}

fn generate_session_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().try_fill_bytes(&mut bytes).ok();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn is_allowed_origin(origin: &str) -> bool {
    let o = origin.trim().to_lowercase();
    o == "https://portal.truckers.jp"
        || o == "https://test.truckers.jp"
        || o.starts_with("http://localhost:")
        || o.starts_with("http://127.0.0.1:")
        || o == "tauri://localhost"
        || o == "http://tauri.localhost"
}

fn dir_size_bytes(root: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(rd) = fs::read_dir(root) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            } else if let Ok(md) = ent.metadata() {
                total = total.saturating_add(md.len());
            }
        }
    }
    total
}

fn collect_cache_files(root: &Path, out: &mut Vec<(PathBuf, u64, SystemTime)>) {
    if let Ok(rd) = fs::read_dir(root) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                collect_cache_files(&p, out);
            } else if let Ok(md) = ent.metadata() {
                let mtime = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                out.push((p, md.len(), mtime));
            }
        }
    }
}

pub fn enforce_lru_cache_limit(root: &Path, max_bytes: u64) -> u64 {
    let mut files = Vec::new();
    collect_cache_files(root, &mut files);
    let mut total: u64 = files.iter().map(|(_, sz, _)| *sz).sum();
    if total <= max_bytes {
        return total;
    }
    files.sort_by_key(|(_, _, mt)| *mt);
    for (p, sz, _) in files {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(sz);
        }
    }
    total
}

fn detect_game_dirs(cfg: &Local3dConfig) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Some(ref p) = cfg.custom_ets2_dir {
        if !p.trim().is_empty() && Path::new(p).is_dir() {
            out.insert("ets2".to_string(), p.clone());
        }
    }
    if let Some(ref p) = cfg.custom_ats_dir {
        if !p.trim().is_empty() && Path::new(p).is_dir() {
            out.insert("ats".to_string(), p.clone());
        }
    }
    for path in find_installed_game_dirs() {
        let lower = path.to_string_lossy().to_lowercase();
        let norm = if lower.contains("american truck simulator") || lower.ends_with("/ats") || lower.ends_with("\\ats") {
            "ats"
        } else if lower.contains("euro truck simulator 2") || lower.ends_with("/ets2") || lower.ends_with("\\ets2") {
            "ets2"
        } else {
            continue;
        };
        out.entry(norm.to_string())
            .or_insert_with(|| path.to_string_lossy().into_owned());
    }
    out
}

fn mount_game(game: &str, game_dir: &Path) -> Result<MountedGame, String> {
    let mut vfs = VirtualFs::new();
    let _warnings = vfs
        .mount_game_root(game_dir)
        .map_err(|e| format!("mount vfs failed: {e}"))?;
    let defs = SiiDefs::load_from_vfs(&vfs);
    let ppd_cache = PpdCache::load_for_defs(&vfs, &defs);
    let app_id = if game == "ats" { "270880" } else { "227300" };
    let build_id = read_build_id(app_id).unwrap_or_else(|| "local".to_string());
    let map_prefix = if game == "ats" { "map/usa".to_string() } else { "map/europe".to_string() };
    Ok(MountedGame {
        vfs,
        defs,
        ppd_cache,
        build_id,
        map_prefix,
    })
}

impl Local3dManager {
    pub fn start(app_handle: &AppHandle) -> Self {
        let cfg = read_app_config(app_handle).local_3d;
        let cache_root = app_handle
            .path()
            .app_local_data_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("local3d");
        let _ = fs::create_dir_all(&cache_root);
        let detected = detect_game_dirs(&cfg);
        let token = generate_session_token();

        let inner = Arc::new(Mutex::new(Local3dInner {
            config: cfg,
            cache_root,
            port: None,
            token,
            detected_paths: detected,
            mounted: HashMap::new(),
        }));

        // Bind strictly to loopback ephemeral port
        if let Ok(server) = Server::http("127.0.0.1:0") {
            let port = server.server_addr().to_ip().map(|a| a.port());
            if let Some(p) = port {
                inner.lock().unwrap().port = Some(p);
                let inner_bg = Arc::clone(&inner);
                thread::spawn(move || run_local3d_http_loop(server, inner_bg));
            }
        }

        Self { inner }
    }

    pub fn status(&self) -> Local3dStatus {
        let g = self.inner.lock().unwrap();
        let games: Vec<String> = g.detected_paths.keys().cloned().collect();
        let cache_bytes = dir_size_bytes(&g.cache_root);
        let max_cache_bytes = g.config.max_cache_mb.max(256) * 1024 * 1024;
        let base_url = g.port.map(|p| format!("http://127.0.0.1:{p}"));
        Local3dStatus {
            available: !games.is_empty() && g.port.is_some(),
            enabled: g.config.enabled && !games.is_empty(),
            base_url,
            token: g.token.clone(),
            quality: g.config.quality.clone(),
            games,
            detected_paths: g.detected_paths.clone(),
            cache_bytes,
            max_cache_bytes,
            cache_dir: g.cache_root.to_string_lossy().into_owned(),
        }
    }

    pub fn update_config(&self, app_handle: &AppHandle, next: Local3dConfig) -> Result<Local3dStatus, String> {
        let mut app_cfg = read_app_config(app_handle);
        app_cfg.local_3d = next.clone();
        write_app_config(app_handle, &app_cfg).map_err(|e| e.to_string())?;
        {
            let mut g = self.inner.lock().unwrap();
            g.config = next;
            g.detected_paths = detect_game_dirs(&g.config);
            g.mounted.clear();
        }
        Ok(self.status())
    }

    pub fn clear_cache(&self) -> u64 {
        let g = self.inner.lock().unwrap();
        let _ = fs::remove_dir_all(&g.cache_root);
        let _ = fs::create_dir_all(&g.cache_root);
        0
    }
}

fn ensure_game_mounted(inner: &Arc<Mutex<Local3dInner>>, game: &str) -> Result<Arc<MountedGame>, String> {
    let key = if game == "ats" { "ats" } else { "ets2" };
    let path = {
        let g = inner.lock().unwrap();
        if let Some(m) = g.mounted.get(key) {
            return Ok(Arc::clone(m));
        }
        g.detected_paths
            .get(key)
            .cloned()
            .ok_or_else(|| format!("game {key} not detected locally"))?
    };
    let mounted = Arc::new(mount_game(key, Path::new(&path))?);
    let mut g = inner.lock().unwrap();
    g.mounted.insert(key.to_string(), Arc::clone(&mounted));
    Ok(mounted)
}

fn cors_headers(origin_opt: Option<&str>) -> Vec<Header> {
    let mut hdrs = Vec::new();
    if let Some(orig) = origin_opt {
        if is_allowed_origin(orig) {
            if let Ok(h) = Header::from_bytes("Access-Control-Allow-Origin", orig) {
                hdrs.push(h);
            }
            if let Ok(h) = Header::from_bytes("Access-Control-Allow-Headers", "X-Enjoy-Local3d-Token, Content-Type") {
                hdrs.push(h);
            }
            if let Ok(h) = Header::from_bytes("Access-Control-Allow-Methods", "GET, OPTIONS") {
                hdrs.push(h);
            }
        }
    }
    hdrs
}

fn parse_url_and_token(raw_url: &str) -> (&str, Option<&str>) {
    let (path, qs) = match raw_url.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (raw_url, None),
    };
    let tok = qs.and_then(|q| {
        q.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            (k == "token").then_some(v)
        })
    });
    (path, tok)
}

fn respond_bytes(req: tiny_http::Request, status: u16, content_type: &str, body: Vec<u8>, origin: Option<&str>) {
    let mut resp = Response::from_data(body).with_status_code(StatusCode(status));
    if let Ok(h) = Header::from_bytes("Content-Type", content_type) {
        resp = resp.with_header(h);
    }
    for h in cors_headers(origin) {
        resp = resp.with_header(h);
    }
    let _ = req.respond(resp);
}

fn run_local3d_http_loop(server: Server, inner: Arc<Mutex<Local3dInner>>) {
    for req in server.incoming_requests() {
        let origin = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("Origin"))
            .map(|h| h.value.as_str().to_string());

        if *req.method() == Method::Options {
            respond_bytes(req, 204, "text/plain", Vec::new(), origin.as_deref());
            continue;
        }

        let (path, qtok) = parse_url_and_token(req.url());
        let htok = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("X-Enjoy-Local3d-Token"))
            .map(|h| h.value.as_str());
        let supplied_tok = htok.or(qtok).unwrap_or("");
        let (expected_tok, cache_root, max_cache_bytes, quality, games, enabled) = {
            let g = inner.lock().unwrap();
            (
                g.token.clone(),
                g.cache_root.clone(),
                g.config.max_cache_mb.max(256) * 1024 * 1024,
                g.config.quality.clone(),
                g.detected_paths.keys().cloned().collect::<Vec<_>>(),
                g.config.enabled,
            )
        };

        if supplied_tok != expected_tok {
            respond_bytes(req, 401, "application/json", br#"{"error":"unauthorized"}"#.to_vec(), origin.as_deref());
            continue;
        }

        if path == "/local3d/status" {
            let body = serde_json::to_vec(&serde_json::json!({
                "ok": true,
                "enabled": enabled,
                "quality": quality,
                "games": games,
                "cacheBytes": dir_size_bytes(&cache_root),
                "maxCacheBytes": max_cache_bytes,
            }))
            .unwrap_or_default();
            respond_bytes(req, 200, "application/json", body, origin.as_deref());
            continue;
        }

        // GET /local3d/vehicles/{game}/{category}/{key}.(emg|json)
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if parts.len() == 5 && parts[0] == "local3d" && parts[1] == "vehicles" {
            let game = parts[2];
            let category = parts[3];
            let file_name = parts[4];
            let (key_raw, is_meta) = if let Some(k) = file_name.strip_suffix(".json") {
                (k, true)
            } else if let Some(k) = file_name.strip_suffix(".emg") {
                (k, false)
            } else {
                respond_bytes(req, 404, "application/json", br#"{"error":"not_found"}"#.to_vec(), origin.as_deref());
                continue;
            };
            let Some(clean_key) = sanitize_vehicle_key(key_raw) else {
                respond_bytes(req, 400, "application/json", br#"{"error":"invalid_key"}"#.to_vec(), origin.as_deref());
                continue;
            };
            match ensure_game_mounted(&inner, game) {
                Ok(mg) => {
                    let cache_dir = cache_root
                        .join(format!("{}_{}", game, mg.build_id))
                        .join("vehicles")
                        .join(category);
                    let target = cache_dir.join(if is_meta {
                        format!("{clean_key}.json")
                    } else {
                        format!("{clean_key}.emg")
                    });
                    if let Ok(cached) = fs::read(&target) {
                        let ct = if is_meta { "application/json" } else { "application/octet-stream" };
                        respond_bytes(req, 200, ct, cached, origin.as_deref());
                        continue;
                    }
                    match extract_vehicle_emg(&mg.vfs, category, &clean_key) {
                        Ok(asset) => {
                            let _ = fs::create_dir_all(&cache_dir);
                            let meta_bytes = serde_json::to_vec(&asset.meta).unwrap_or_default();
                            let _ = fs::write(cache_dir.join(format!("{clean_key}.json")), &meta_bytes);
                            let _ = fs::write(cache_dir.join(format!("{clean_key}.emg")), &asset.emg_bytes);
                            enforce_lru_cache_limit(&cache_root, max_cache_bytes);
                            if is_meta {
                                respond_bytes(req, 200, "application/json", meta_bytes, origin.as_deref());
                            } else {
                                respond_bytes(req, 200, "application/octet-stream", asset.emg_bytes, origin.as_deref());
                            }
                        }
                        Err(e) => {
                            let msg = serde_json::to_vec(&serde_json::json!({ "error": e.to_string() })).unwrap_or_default();
                            respond_bytes(req, 404, "application/json", msg, origin.as_deref());
                        }
                    }
                }
                Err(e) => {
                    let msg = serde_json::to_vec(&serde_json::json!({ "error": e })).unwrap_or_default();
                    respond_bytes(req, 503, "application/json", msg, origin.as_deref());
                }
            }
            continue;
        }

        // GET /local3d/sector/{game}/{sx}_{sz}.ejc
        if parts.len() == 4 && parts[0] == "local3d" && parts[1] == "sector" {
            let game = parts[2];
            let Some(stem) = parts[3].strip_suffix(".ejc") else {
                respond_bytes(req, 404, "application/json", br#"{"error":"not_found"}"#.to_vec(), origin.as_deref());
                continue;
            };
            let Some((sx_s, sz_s)) = stem.split_once('_') else {
                respond_bytes(req, 400, "application/json", br#"{"error":"bad_sector"}"#.to_vec(), origin.as_deref());
                continue;
            };
            let (Ok(sx), Ok(sz)) = (sx_s.parse::<i32>(), sz_s.parse::<i32>()) else {
                respond_bytes(req, 400, "application/json", br#"{"error":"bad_sector"}"#.to_vec(), origin.as_deref());
                continue;
            };
            match ensure_game_mounted(&inner, game) {
                Ok(mg) => {
                    let cache_dir = cache_root.join(format!("{}_{}", game, mg.build_id)).join("sectors");
                    let target = cache_dir.join(format!("{sx}_{sz}.ejc"));
                    if let Ok(cached) = fs::read(&target) {
                        respond_bytes(req, 200, "application/octet-stream", cached, origin.as_deref());
                        continue;
                    }
                    let base_path = format!("{}/sec{:>+05}{:>+05}.base", mg.map_prefix, sx, sz);
                    let aux_path = format!("{}/sec{:>+05}{:>+05}.aux", mg.map_prefix, sx, sz);
                    let base_bytes = match mg.vfs.read_file(&base_path) {
                        Ok(b) => b,
                        Err(_) => {
                            respond_bytes(req, 404, "application/json", br#"{"error":"sector_missing"}"#.to_vec(), origin.as_deref());
                            continue;
                        }
                    };
                    let aux_bytes = mg.vfs.read_file(&aux_path).ok();
                    match parse_sector_files_with_ppd(
                        sx,
                        sz,
                        &base_bytes,
                        aux_bytes.as_deref(),
                        &mg.defs,
                        Some(&mg.ppd_cache),
                    ) {
                        Ok(parsed) => {
                            let terrain = build_terrain_grid_with_mask(&parsed, &[], 129, None, 0, None);
                            let chunk = enjoy_earth_core::ejc_writer::build_ejc_chunk_for_lod_with_models(
                                &parsed,
                                &terrain,
                                0,
                                None,
                            );
                            if let Ok(bytes) = encode_ejc(&chunk) {
                                let _ = fs::create_dir_all(&cache_dir);
                                let _ = fs::write(&target, &bytes);
                                enforce_lru_cache_limit(&cache_root, max_cache_bytes);
                                respond_bytes(req, 200, "application/octet-stream", bytes, origin.as_deref());
                            } else {
                                respond_bytes(req, 500, "application/json", br#"{"error":"encode_failed"}"#.to_vec(), origin.as_deref());
                            }
                        }
                        Err(e) => {
                            let msg = serde_json::to_vec(&serde_json::json!({ "error": e.to_string() })).unwrap_or_default();
                            respond_bytes(req, 500, "application/json", msg, origin.as_deref());
                        }
                    }
                }
                Err(e) => {
                    let msg = serde_json::to_vec(&serde_json::json!({ "error": e })).unwrap_or_default();
                    respond_bytes(req, 503, "application/json", msg, origin.as_deref());
                }
            }
            continue;
        }

        respond_bytes(req, 404, "application/json", br#"{"error":"not_found"}"#.to_vec(), origin.as_deref());
    }
}

#[tauri::command]
pub fn get_local_3d_status(state: State<'_, Local3dManager>) -> Local3dStatus {
    state.status()
}

#[tauri::command]
pub fn set_local_3d_settings(
    app_handle: AppHandle,
    state: State<'_, Local3dManager>,
    config: Local3dConfig,
) -> Result<Local3dStatus, String> {
    state.update_config(&app_handle, config)
}

#[tauri::command]
pub fn clear_local_3d_cache(state: State<'_, Local3dManager>) -> u64 {
    state.clear_cache()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_trusted_origins() {
        assert!(is_allowed_origin("https://portal.truckers.jp"));
        assert!(is_allowed_origin("https://test.truckers.jp"));
        assert!(is_allowed_origin("http://localhost:3000"));
        assert!(is_allowed_origin("http://127.0.0.1:1420"));
        assert!(!is_allowed_origin("https://evil.example.com"));
    }

    #[test]
    fn parses_token_query_param() {
        assert_eq!(
            parse_url_and_token("/local3d/status?token=abc123"),
            ("/local3d/status", Some("abc123"))
        );
        assert_eq!(parse_url_and_token("/local3d/status"), ("/local3d/status", None));
    }
}
