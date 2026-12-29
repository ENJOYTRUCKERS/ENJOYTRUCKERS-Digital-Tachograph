use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use enjoy_earth_core::lan_sync::{
    export_local_dir as export_staging_to_local_dir, sync_to_lan_ingest, LanSyncConfig,
};
use enjoy_earth_core::{extract_dataset, scan_sources, verify_manifest, ExtractConfig};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::city_extractor::read_build_id;
use crate::plugin_manager::{collect_steamapps_dirs, find_installed_game_dirs};
use crate::telemetry::{now_unix_secs, PORTAL_BASE_URL};

const EXTRACTABLE_DATASETS: [&str; 7] = [
    "ets2",
    "ats",
    "ets2_tmp",
    "ats_tmp",
    "ets2_promods",
    "ats_promods",
    "sakurajimap",
];
const TRUSTED_PORTAL_HOSTS: [&str; 2] = ["portal.truckers.jp", "test.truckers.jp"];
const LAN_SYNC_CONCURRENCY: usize = 8;
pub const GRANT_REFRESH_LEEWAY_SECS: u64 = 300;

static EARTH_SYNC_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

pub fn is_earth_sync_in_flight() -> bool {
    EARTH_SYNC_IN_FLIGHT.load(Ordering::SeqCst)
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FounderGrantResponse {
    pub grant_token: String,
    pub expires_at: u64,
    pub ingest_lan_url: String,
    pub datasets_allowed: Vec<String>,
}

impl fmt::Debug for FounderGrantResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FounderGrantResponse")
            .field("grant_token", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .field("ingest_lan_url", &self.ingest_lan_url)
            .field("datasets_allowed", &self.datasets_allowed)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedEarthSource {
    pub dataset: String,
    pub game_dir: String,
    pub build_id: Option<String>,
    pub scs_files: Vec<String>,
    pub dlc_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EarthExtractProgressEvent {
    pub phase: String,
    pub current: usize,
    pub total: usize,
    pub percent: f64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EarthSyncProgressEvent {
    pub phase: String,
    pub uploaded_files: usize,
    pub total_files: usize,
    pub reused_files: usize,
    pub uploaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_mbps: f64,
    pub eta_seconds: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EarthSyncReport {
    pub dataset: String,
    pub build_id: String,
    pub extracted_sectors: usize,
    pub total_files: usize,
    pub uploaded_files: usize,
    pub reused_files: usize,
    pub transferred_bytes: u64,
    pub speed_mbps: f64,
    pub version_path: Option<String>,
    pub exported_local_dir: Option<String>,
}

/// Redacts any secret tokens from error or status strings so tokens never leak into logs,
/// UI error banners, or Tauri event payloads.
pub fn sanitize_error_message(msg: &str, secrets: &[&str]) -> String {
    let mut sanitized = msg.to_string();
    for secret in secrets {
        let trimmed = secret.trim();
        if !trimmed.is_empty() {
            sanitized = sanitized.replace(trimmed, "[REDACTED]");
        }
        if !secret.is_empty() && *secret != trimmed {
            sanitized = sanitized.replace(secret, "[REDACTED]");
        }
    }
    sanitized
}

/// Strictly validates and normalizes the Portal base URL.
///
/// - Rejects embedded credentials, queries, fragments, and non-root paths.
/// - When `allow_dev_loopback` is `false` (production builds), ONLY `https://portal.truckers.jp`
///   and `https://test.truckers.jp` (standard HTTPS port 443) are accepted.
/// - When `allow_dev_loopback` is `true` (debug builds / unit tests), loopback origins
///   (`127.0.0.1`, `localhost`, `[::1]`) over `http`/`https` are also accepted.
pub fn resolve_portal_base_url_strict(
    portal_url: Option<&str>,
    allow_dev_loopback: bool,
) -> Result<String, String> {
    let candidate = portal_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(PORTAL_BASE_URL);

    if candidate.chars().any(char::is_whitespace) {
        return Err("ポータルURLの形式が不正です。".to_string());
    }

    let url = reqwest::Url::parse(candidate)
        .map_err(|_| "ポータルURLの解析に失敗しました。".to_string())?;

    if url.cannot_be_a_base()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || (url.path() != "" && url.path() != "/")
    {
        return Err("ポータルURLに許可されていない要素が含まれています。".to_string());
    }

    let host_raw = url
        .host_str()
        .ok_or_else(|| "ポータルURLにホストが含まれていません。".to_string())?;
    let host_lower = host_raw.to_ascii_lowercase();

    if TRUSTED_PORTAL_HOSTS.contains(&host_lower.as_str()) {
        if url.scheme() != "https" {
            return Err("ポータルURLは https:// である必要があります。".to_string());
        }
        if !matches!(url.port(), None | Some(443)) {
            return Err("ポータルURLに不正なポートが指定されています。".to_string());
        }
        return Ok(format!("https://{host_lower}"));
    }

    let is_loopback_host =
        host_lower == "localhost" || host_lower == "127.0.0.1" || host_lower == "[::1]";
    if allow_dev_loopback && is_loopback_host {
        if url.scheme() != "http" && url.scheme() != "https" {
            return Err("ポータルURLは http:// または https:// である必要があります。".to_string());
        }
        if url.port() == Some(0) {
            return Err("ポータルURLに不正なポートが指定されています。".to_string());
        }
        let port_suffix = match url.port() {
            Some(p) => format!(":{p}"),
            None => String::new(),
        };
        return Ok(format!("{}://{}{}", url.scheme(), host_lower, port_suffix));
    }

    Err("信頼されていないポータルURLが指定されたため拒否しました。".to_string())
}

/// Returns `true` when the Founder grant token is already expired or within 5 minutes of expiry
/// and should be refreshed before starting a LAN upload.
pub fn should_refresh_grant(expires_at: u64, now_secs: u64) -> bool {
    expires_at <= now_secs.saturating_add(GRANT_REFRESH_LEEWAY_SECS)
}

/// Process-wide RAII guard guaranteeing only one extraction/sync runs at a time and
/// always releasing the lock on return, error, or panic.
pub(crate) struct EarthSyncGuard;

impl EarthSyncGuard {
    pub(crate) fn try_acquire() -> Result<Self, String> {
        EARTH_SYNC_IN_FLIGHT
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self)
            .map_err(|_| {
                "ENJOY Earth の抽出または同期が既に実行中です。完了までお待ちください。"
                    .to_string()
            })
    }
}

impl Drop for EarthSyncGuard {
    fn drop(&mut self) {
        EARTH_SYNC_IN_FLIGHT.store(false, Ordering::Release);
    }
}

/// Safely clears any stale extraction staging directory (refusing symlinks on both the
/// staging parent and target directory) and creates a clean empty directory for the run.
pub fn prepare_clean_staging_dir(
    base_dir: &Path,
    dataset: &str,
    build_id: &str,
) -> Result<PathBuf, String> {
    let staging_root = base_dir.join("earth-staging");
    // 今回の呼び出しで staging_root を新規作成したかどうか（失敗時の巻き戻し判定に使用）。
    let mut created_root = false;
    match fs::symlink_metadata(&staging_root) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(
                    "ステージング親フォルダにシンボリックリンクが検出されたため中止しました。"
                        .to_string(),
                );
            }
            if !meta.is_dir() {
                return Err("ステージング親パスがディレクトリではありません。".to_string());
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            fs::create_dir_all(&staging_root).map_err(|err| {
                format!("ステージング親フォルダの作成に失敗しました: {err}")
            })?;
            created_root = true;
        }
        Err(e) => {
            return Err(format!("ステージング親フォルダの確認に失敗しました: {e}"));
        }
    }

    let staging_dir = staging_root.join(format!(
        "{}-{}",
        sanitize_path_segment(dataset),
        sanitize_path_segment(build_id)
    ));

    match fs::symlink_metadata(&staging_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(
                    "ステージングフォルダにシンボリックリンクが検出されたため中止しました。"
                        .to_string(),
                );
            }
            if meta.is_dir() {
                fs::remove_dir_all(&staging_dir).map_err(|err| {
                    format!("既存ステージングフォルダのクリーンアップに失敗しました: {err}")
                })?;
            } else {
                fs::remove_file(&staging_dir).map_err(|err| {
                    format!("既存ステージングファイルの削除に失敗しました: {err}")
                })?;
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => {
            cleanup_failed_staging(&staging_root, None, created_root);
            return Err(format!("ステージングフォルダの確認に失敗しました: {e}"));
        }
    }

    if let Err(err) = fs::create_dir_all(&staging_dir) {
        cleanup_failed_staging(&staging_root, Some(&staging_dir), created_root);
        return Err(format!("ステージングフォルダの作成に失敗しました: {err}"));
    }

    let created_meta = match fs::symlink_metadata(&staging_dir) {
        Ok(meta) => meta,
        Err(err) => {
            cleanup_failed_staging(&staging_root, Some(&staging_dir), created_root);
            return Err(format!("作成後ステージングフォルダの検証に失敗しました: {err}"));
        }
    };
    if created_meta.file_type().is_symlink() || !created_meta.is_dir() {
        cleanup_failed_staging(&staging_root, Some(&staging_dir), created_root);
        return Err(
            "ステージングフォルダの安全性検証に失敗しました（シンボリックリンク不可）。"
                .to_string(),
        );
    }

    Ok(staging_dir)
}

/// `prepare_clean_staging_dir` の失敗時に、この呼び出しで作成した中途半端な成果物を巻き戻す
/// ベストエフォートのクリーンアップ。
///
/// - `staging_dir` が部分作成されている場合のみ削除する（シンボリックリンクは追跡せずリンク自体のみ削除）。
/// - `staging_root` は他データセット／ビルドのステージングを保持し得る共有親フォルダのため、
///   `remove_dir_all` は使わない。今回新規作成した場合に限り、空であれば `remove_dir` で削除する
///   （非空なら `remove_dir` が失敗するだけで、既存データは保護される）。
fn cleanup_failed_staging(staging_root: &Path, staging_dir: Option<&Path>, created_root: bool) {
    if let Some(dir) = staging_dir {
        match fs::symlink_metadata(dir) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let _ = fs::remove_file(dir);
            }
            Ok(meta) if meta.is_dir() => {
                let _ = fs::remove_dir_all(dir);
            }
            Ok(_) => {
                let _ = fs::remove_file(dir);
            }
            Err(_) => {}
        }
    }
    if created_root {
        let _ = fs::remove_dir(staging_root);
    }
}

fn is_loopback_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    matches!(
        parsed.host_str().map(str::to_ascii_lowercase).as_deref(),
        Some("localhost") | Some("127.0.0.1") | Some("[::1]")
    )
}

/// Performs mandatory live pre-flight Founder grant verification against
/// `POST {portal_base_url}/api/desktop/earth/grant`.
pub fn request_founder_grant(
    portal_base_url: &str,
    telemetry_token: &str,
) -> Result<FounderGrantResponse, String> {
    let trimmed_token = telemetry_token.trim();
    if trimmed_token.is_empty() {
        return Err("認証トークンが未設定です。ポータル連携ログインを完了してください。".to_string());
    }

    let base = resolve_portal_base_url_strict(
        Some(portal_base_url),
        cfg!(any(test, debug_assertions)),
    )?;
    let endpoint = format!("{base}/api/desktop/earth/grant");

    let mut client_builder = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none());
    if is_loopback_url(&base) {
        client_builder = client_builder.no_proxy();
    }
    let client = client_builder.build().map_err(|e| {
        sanitize_error_message(
            &format!("HTTPクライアントの初期化に失敗しました: {}", e.without_url()),
            &[trimmed_token],
        )
    })?;

    let payload = serde_json::json!({
        "telemetryToken": trimmed_token,
    });

    let response = client
        .post(&endpoint)
        .json(&payload)
        .send()
        .map_err(|e| {
            sanitize_error_message(
                &format!("Founder認可サーバーへの接続に失敗しました: {}", e.without_url()),
                &[trimmed_token],
            )
        })?;

    let status = response.status();
    if status.is_redirection() {
        return Err(format!(
            "Founder認可サーバーがリダイレクトを返したため拒否しました (HTTP {})。",
            status.as_u16()
        ));
    }
    if status.as_u16() == 403 {
        return Err(
            "Founder権限が必要です（ENJOY Earth マップ抽出・LAN同期はFounderアカウント限定です）。"
                .to_string(),
        );
    }
    if status.as_u16() == 401 {
        return Err(
            "認証トークンが無効です。ポータル連携ログインをやり直してください。".to_string(),
        );
    }
    if status.as_u16() == 400 {
        return Err("認証トークンが未指定または不正です。".to_string());
    }
    if status.as_u16() == 503 {
        return Err(
            "インジェスト設定が未構成です（ポータル側の EARTH_INGEST_HMAC_SECRET が設定されていません）。"
                .to_string(),
        );
    }
    if !status.is_success() {
        return Err(format!(
            "Founder認可の取得に失敗しました (HTTP {})。",
            status.as_u16()
        ));
    }

    // レスポンス本文（grantToken を含み得る）が serde のエラー文言に混入しないよう、
    // 詳細は一切含めない固定メッセージを返す。
    let grant: FounderGrantResponse = response
        .json()
        .map_err(|_| "Founder認可レスポンスの解析に失敗しました。".to_string())?;

    if grant.grant_token.trim().is_empty() || grant.ingest_lan_url.trim().is_empty() {
        return Err("Founder認可レスポンスに必要な情報が含まれていません。".to_string());
    }

    Ok(grant)
}

/// Validates that the requested dataset ID is a known extractable SCS dataset AND
/// is explicitly permitted by the live Founder grant's `datasetsAllowed`.
pub fn validate_dataset_allowed(
    dataset: &str,
    datasets_allowed: &[String],
) -> Result<String, String> {
    let normalized = dataset.trim().to_ascii_lowercase();
    if !EXTRACTABLE_DATASETS.contains(&normalized.as_str()) {
        return Err(format!(
            "未対応のデータセット '{}' です（ets2 / ats / ets2_tmp / ats_tmp / ets2_promods / ats_promods / sakurajimap のみ指定可能です）。",
            dataset.trim()
        ));
    }

    let is_allowed = datasets_allowed
        .iter()
        .any(|entry| entry.trim().eq_ignore_ascii_case(&normalized));
    if !is_allowed {
        return Err(format!(
            "データセット '{}' は現在のFounder認可グラントで許可されていません。",
            normalized
        ));
    }

    Ok(normalized)
}

/// Resolves and strictly validates the target LAN ingest server URL (override or grant default).
///
/// Only `http`/`https` origins pointing directly to RFC1918 private IPv4, IPv6 ULA (`fc00::/7`),
/// or loopback (`127.0.0.0/8`, `::1`) IP literals are permitted. Arbitrary DNS hostnames, public
/// IPs, link-local metadata IPs (`169.254.0.0/16`, `fe80::/10`), `0.0.0.0`, embedded credentials,
/// queries, fragments, and non-root paths are strictly rejected.
pub fn resolve_lan_url(
    lan_url_override: Option<&str>,
    grant_lan_url: &str,
) -> Result<String, String> {
    let candidate = lan_url_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| grant_lan_url.trim());

    if candidate.is_empty() || candidate.chars().any(char::is_whitespace) {
        return Err("LAN 転送先URLの形式が不正です。".to_string());
    }

    let url = reqwest::Url::parse(candidate)
        .map_err(|_| "LAN 転送先URLの解析に失敗しました。".to_string())?;

    if url.scheme() != "http" && url.scheme() != "https" {
        return Err("LAN 転送先URLは http:// または https:// で始まる必要があります。".to_string());
    }

    if url.cannot_be_a_base()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || (url.path() != "" && url.path() != "/")
        || url.port() == Some(0)
    {
        return Err("LAN 転送先URLに許可されていない要素が含まれています。".to_string());
    }

    let host_raw = url
        .host_str()
        .ok_or_else(|| "LAN 転送先URLにホストが含まれていません。".to_string())?;
    let ip_literal = if host_raw.starts_with('[') && host_raw.ends_with(']') {
        &host_raw[1..host_raw.len() - 1]
    } else {
        host_raw
    };

    let ip: IpAddr = ip_literal.parse().map_err(|_| {
        "LAN 転送先URLにはプライベートLANまたはループバックのIPアドレスのみ指定できます。"
            .to_string()
    })?;

    let is_allowed_ip = match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    };
    if !is_allowed_ip {
        return Err(
            "LAN 転送先URLにはプライベートLAN (RFC1918 / ULA) またはループバックIPのみ指定できます。"
                .to_string(),
        );
    }

    let host_display = match ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    };
    let port_suffix = match url.port() {
        Some(p) => format!(":{p}"),
        None => String::new(),
    };

    Ok(format!("{}://{}{}", url.scheme(), host_display, port_suffix))
}

fn sanitize_path_segment(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();

    if cleaned.is_empty() || cleaned == "." || cleaned == ".." || cleaned.contains("..") {
        "local".to_string()
    } else {
        cleaned
    }
}

fn compute_extract_percent(phase: &str, current: usize, total: usize) -> f64 {
    let ratio = if total == 0 {
        0.0
    } else {
        (current as f64 / total as f64).clamp(0.0, 1.0)
    };

    let pct = match phase {
        "mount" => 2.0 + ratio * 6.0,
        "defs" => 10.0,
        "parse_sectors" => 10.0 + ratio * 35.0,
        "write_chunks" => 45.0 + ratio * 35.0,
        "write_2d" => 80.0 + ratio * 10.0,
        "write_nav" => 90.0 + ratio * 5.0,
        "manifest" => 97.0,
        "done" => 100.0,
        _ => ratio * 100.0,
    };

    (pct * 10.0).round() / 10.0
}

fn dataset_sort_rank(dataset: &str) -> u8 {
    match dataset {
        "ets2" => 0,
        "ats" => 1,
        "sakurajimap" => 2,
        _ => 3,
    }
}

fn build_id_for_dataset(dataset: &str) -> Option<String> {
    match dataset {
        "ets2" => read_build_id("227300"),
        "ats" => read_build_id("270880"),
        _ => None,
    }
}

fn scan_installed_earth_sources() -> Vec<DetectedEarthSource> {
    let mut search_roots = find_installed_game_dirs();
    search_roots.extend(collect_steamapps_dirs());

    let detected = scan_sources(&search_roots);
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut results: Vec<DetectedEarthSource> = Vec::new();

    for src in detected {
        let dir_str = src.root_dir.to_string_lossy().to_string();
        let dedup_key = (
            src.dataset.clone(),
            fs::canonicalize(&src.root_dir)
                .unwrap_or_else(|_| src.root_dir.clone())
                .to_string_lossy()
                .to_lowercase(),
        );
        if !seen.insert(dedup_key) {
            continue;
        }

        let scs_files = src
            .archives
            .iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
            .collect();

        let build_id = src
            .build_id
            .or_else(|| build_id_for_dataset(&src.dataset));

        results.push(DetectedEarthSource {
            dataset: src.dataset,
            game_dir: dir_str,
            build_id,
            scs_files,
            dlc_names: src.dlc_names,
        });
    }

    results.sort_by(|a, b| {
        dataset_sort_rank(&a.dataset)
            .cmp(&dataset_sort_rank(&b.dataset))
            .then_with(|| a.game_dir.cmp(&b.game_dir))
    });

    results
}

fn resolve_source_and_mod_paths(
    dataset: &str,
    source_dir_override: Option<&str>,
    mod_paths: &[String],
    detected_sources: &[DetectedEarthSource],
) -> Result<(Vec<PathBuf>, Vec<PathBuf>, Option<String>), String> {
    let mut cleaned_mods: Vec<PathBuf> = Vec::new();
    for raw in mod_paths {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let p = PathBuf::from(trimmed);
        if !p.exists() {
            return Err(format!(
                "指定された Mod ファイルまたはフォルダが見つかりません: {}",
                trimmed
            ));
        }
        cleaned_mods.push(p);
    }

    if let Some(override_str) = source_dir_override.map(str::trim).filter(|s| !s.is_empty()) {
        let override_path = PathBuf::from(override_str);
        if !override_path.exists() {
            return Err(format!(
                "指定されたソースフォルダが見つかりません: {}",
                override_str
            ));
        }
        let matched_build = detected_sources
            .iter()
            .find(|s| s.dataset == dataset)
            .and_then(|s| s.build_id.clone());
        return Ok((vec![override_path], cleaned_mods, matched_build));
    }

    if dataset == "sakurajimap" {
        if let Some(found_mod_dir) = detected_sources.iter().find(|s| s.dataset == "sakurajimap") {
            return Ok((
                vec![PathBuf::from(&found_mod_dir.game_dir)],
                cleaned_mods,
                found_mod_dir.build_id.clone(),
            ));
        }
        if cleaned_mods.is_empty() {
            return Err(
                "SAKURAJIMAP の Mod (.scs) ファイルを選択するか、ソースフォルダを指定してください。"
                    .to_string(),
            );
        }
        if let Some(ets2_base) = detected_sources.iter().find(|s| s.dataset == "ets2") {
            return Ok((
                vec![PathBuf::from(&ets2_base.game_dir)],
                cleaned_mods,
                ets2_base.build_id.clone(),
            ));
        }
        return Ok((cleaned_mods, Vec::new(), None));
    }

    if let Some(found) = detected_sources.iter().find(|s| s.dataset == dataset) {
        return Ok((
            vec![PathBuf::from(&found.game_dir)],
            cleaned_mods,
            found.build_id.clone(),
        ));
    }

    Err(format!(
        "{} のゲームインストールフォルダを自動検出できませんでした。Steam環境をスキャンするか、ソースフォルダを手動指定してください。",
        dataset.to_uppercase()
    ))
}

#[tauri::command]
pub async fn earth_scan_sources(
    token: String,
    portal_url: Option<String>,
) -> Result<Vec<DetectedEarthSource>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let base_url =
            resolve_portal_base_url_strict(portal_url.as_deref(), cfg!(debug_assertions))?;
        // Strict pre-flight Founder authorization BEFORE touching any local game files
        let _grant = request_founder_grant(&base_url, &token)?;
        Ok(scan_installed_earth_sources())
    })
    .await
    .map_err(|e| format!("ソーススキャン処理が中断されました: {e}"))?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn earth_extract_and_lan_sync(
    app: AppHandle,
    token: String,
    dataset: String,
    source_dir_override: Option<String>,
    mod_paths: Vec<String>,
    lan_url_override: Option<String>,
    export_local_dir: Option<String>,
    portal_url: Option<String>,
) -> Result<EarthSyncReport, String> {
    let sync_guard = EarthSyncGuard::try_acquire()?;

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = sync_guard;
        let base_url =
            resolve_portal_base_url_strict(portal_url.as_deref(), cfg!(debug_assertions))?;

        // Layer 2 security gate: verify live Founder grant BEFORE reading any game files or touching LAN ingest
        let grant = request_founder_grant(&base_url, &token)?;
        let mut secrets: Vec<String> = vec![
            token.trim().to_string(),
            grant.grant_token.trim().to_string(),
        ];

        let run_inner = |secrets: &mut Vec<String>| -> Result<EarthSyncReport, String> {
            let normalized_dataset =
                validate_dataset_allowed(&dataset, &grant.datasets_allowed)?;

            let detected_sources = scan_installed_earth_sources();
            let (source_paths, effective_mod_paths, detected_build_id) =
                resolve_source_and_mod_paths(
                    &normalized_dataset,
                    source_dir_override.as_deref(),
                    &mod_paths,
                    &detected_sources,
                )?;

            let resolved_build_id = detected_build_id
                .or_else(|| build_id_for_dataset(&normalized_dataset))
                .unwrap_or_else(|| format!("local-{}", now_unix_secs()));

            let app_data_base = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir());
            let staging_dir =
                prepare_clean_staging_dir(&app_data_base, &normalized_dataset, &resolved_build_id)?;

            let extract_cfg = ExtractConfig {
                dataset: normalized_dataset.clone(),
                source_paths,
                def_dir: None,
                mod_paths: effective_mod_paths,
                out_dir: staging_dir.clone(),
                build_id: Some(resolved_build_id.clone()),
                sector_filter: None,
                max_sectors: None,
                dem_blend_weight: 0,
            };

            let app_for_extract = app.clone();
            let summary = extract_dataset(&extract_cfg, move |p| {
                let percent = compute_extract_percent(&p.phase, p.current, p.total);
                let _ = app_for_extract.emit(
                    "earth_extract_progress",
                    EarthExtractProgressEvent {
                        phase: p.phase,
                        current: p.current,
                        total: p.total,
                        percent,
                        message: p.message,
                    },
                );
            })
            .map_err(|e| format!("マップデータの抽出に失敗しました: {e}"))?;

            // Defense-in-depth verification: guarantee zero copyrighted SCS assets & valid digests
            verify_manifest(&staging_dir)
                .map_err(|e| format!("抽出データの整合性検証に失敗しました: {e}"))?;

            let trimmed_export_dir = export_local_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());

            if let Some(dest_str) = trimmed_export_dir {
                let _ = app.emit(
                    "earth_sync_progress",
                    EarthSyncProgressEvent {
                        phase: "export_local".to_string(),
                        uploaded_files: 0,
                        total_files: summary.total_files,
                        reused_files: 0,
                        uploaded_bytes: 0,
                        total_bytes: summary.total_bytes,
                        speed_mbps: 0.0,
                        eta_seconds: 0.0,
                    },
                );

                let export_report =
                    export_staging_to_local_dir(&staging_dir, Path::new(dest_str))
                    .map_err(|e| format!("ローカルフォルダ書き出しに失敗しました: {e}"))?;

                let _ = app.emit(
                    "earth_sync_progress",
                    EarthSyncProgressEvent {
                        phase: "done".to_string(),
                        uploaded_files: export_report.copied_files,
                        total_files: export_report.copied_files,
                        reused_files: 0,
                        uploaded_bytes: export_report.total_bytes,
                        total_bytes: export_report.total_bytes,
                        speed_mbps: 0.0,
                        eta_seconds: 0.0,
                    },
                );

                return Ok(EarthSyncReport {
                    dataset: summary.dataset,
                    build_id: summary.build_id,
                    extracted_sectors: summary.sectors_extracted,
                    total_files: export_report.copied_files,
                    uploaded_files: export_report.copied_files,
                    reused_files: 0,
                    transferred_bytes: export_report.total_bytes,
                    speed_mbps: 0.0,
                    version_path: None,
                    exported_local_dir: Some(
                        export_report.dest_dir.to_string_lossy().to_string(),
                    ),
                });
            }

            // Refresh 15-min Founder grant token if extraction consumed most of its lifetime
            let mut active_grant = grant;
            if should_refresh_grant(active_grant.expires_at, now_unix_secs()) {
                let refreshed = request_founder_grant(&base_url, &token)?;
                secrets.push(refreshed.grant_token.trim().to_string());
                validate_dataset_allowed(&normalized_dataset, &refreshed.datasets_allowed)?;
                active_grant = refreshed;
            }

            let target_lan_url =
                resolve_lan_url(lan_url_override.as_deref(), &active_grant.ingest_lan_url)?;

            let lan_cfg = LanSyncConfig {
                staging_dir: staging_dir.clone(),
                dataset: summary.dataset.clone(),
                build_id: summary.build_id.clone(),
                lan_url: target_lan_url,
                grant_token: active_grant.grant_token.clone(),
                concurrency: LAN_SYNC_CONCURRENCY,
            };

            let app_for_sync = app.clone();
            let lan_report = sync_to_lan_ingest(&lan_cfg, move |p| {
                let _ = app_for_sync.emit(
                    "earth_sync_progress",
                    EarthSyncProgressEvent {
                        phase: p.phase,
                        uploaded_files: p.uploaded_files,
                        total_files: p.total_files,
                        reused_files: p.reused_files,
                        uploaded_bytes: p.uploaded_bytes,
                        total_bytes: p.total_bytes,
                        speed_mbps: p.speed_mbps,
                        eta_seconds: p.eta_seconds,
                    },
                );
            })
            .map_err(|e| format!("LAN 差分転送に失敗しました: {e}"))?;

            Ok(EarthSyncReport {
                dataset: lan_report.dataset,
                build_id: lan_report.build_id,
                extracted_sectors: summary.sectors_extracted,
                total_files: lan_report.total_files,
                uploaded_files: lan_report.uploaded_files,
                reused_files: lan_report.reused_files,
                transferred_bytes: lan_report.uploaded_bytes,
                speed_mbps: lan_report.speed_mbps,
                version_path: Some(lan_report.version_path),
                exported_local_dir: None,
            })
        };

        run_inner(&mut secrets).map_err(|err| {
            let secret_refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
            sanitize_error_message(&err, &secret_refs)
        })
    })
    .await
    .map_err(|e| format!("マップ抽出・同期処理が中断されました: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    fn spawn_mock_portal(
        status_code: u16,
        body: &'static str,
    ) -> (String, thread::JoinHandle<Option<String>>) {
        let server = tiny_http::Server::http("127.0.0.1:0").expect("bind mock portal server");
        let addr = server.server_addr().to_ip().expect("local ip addr");
        let base_url = format!("http://127.0.0.1:{}", addr.port());

        let handle = thread::spawn(move || {
            let mut captured_body: Option<String> = None;
            if let Ok(Some(mut req)) = server.recv_timeout(Duration::from_secs(5)) {
                assert_eq!(req.method().as_str(), "POST");
                assert_eq!(req.url(), "/api/desktop/earth/grant");
                let mut content = String::new();
                let _ = req.as_reader().read_to_string(&mut content);
                captured_body = Some(content);
                let header = tiny_http::Header::from_bytes(
                    &b"Content-Type"[..],
                    &b"application/json"[..],
                )
                .unwrap();
                let response = tiny_http::Response::from_string(body)
                    .with_status_code(status_code)
                    .with_header(header);
                let _ = req.respond(response);
            }
            captured_body
        });

        (base_url, handle)
    }

    #[test]
    fn request_founder_grant_rejects_non_founder_403_without_leaking_token() {
        let secret_token = "tok_non_founder_secret_987654321";
        let (base_url, handle) = spawn_mock_portal(
            403,
            r#"{"error":"Founder role required for tok_non_founder_secret_987654321"}"#,
        );

        let err = request_founder_grant(&base_url, secret_token)
            .expect_err("403 non-founder must be rejected");
        let req_body = handle.join().expect("server thread").expect("captured body");
        assert!(req_body.contains(secret_token));
        assert!(
            err.contains("Founder権限"),
            "expected Founder権限 error, got: {err}"
        );
        assert!(
            !err.contains(secret_token),
            "telemetryToken must NEVER leak in error: {err}"
        );
    }

    #[test]
    fn request_founder_grant_rejects_invalid_token_401_without_leaking_token() {
        let secret_token = "tok_invalid_secret_123456";
        let (base_url, handle) = spawn_mock_portal(401, r#"{"error":"Invalid telemetry token"}"#);

        let err = request_founder_grant(&base_url, secret_token)
            .expect_err("401 invalid token must be rejected");
        let _ = handle.join().expect("server thread");
        assert!(
            err.contains("認証トークンが無効"),
            "expected invalid token error, got: {err}"
        );
        assert!(
            !err.contains(secret_token),
            "telemetryToken must NEVER leak in error: {err}"
        );
    }

    #[test]
    fn request_founder_grant_rejects_unconfigured_server_503() {
        let secret_token = "tok_founder_503_secret";
        let (base_url, handle) =
            spawn_mock_portal(503, r#"{"error":"Earth ingest secret is not configured"}"#);

        let err = request_founder_grant(&base_url, secret_token)
            .expect_err("503 unconfigured server must be rejected");
        let _ = handle.join().expect("server thread");
        assert!(
            err.contains("インジェスト設定が未構成"),
            "expected unconfigured ingest error, got: {err}"
        );
        assert!(
            !err.contains(secret_token),
            "telemetryToken must NEVER leak in error: {err}"
        );
    }

    #[test]
    fn request_founder_grant_accepts_valid_200_and_redacts_debug() {
        let secret_token = "tok_founder_valid_abc123";
        let (base_url, handle) = spawn_mock_portal(
            200,
            r#"{
                "success": true,
                "grantToken": "eyJyb2xlIjoiZm91bmRlciJ9.deadbeef0123456789",
                "expiresAt": 1900000900,
                "ingestLanUrl": "http://10.0.0.103:9443",
                "datasetsAllowed": ["ets2", "ats", "sakurajimap", "earth"]
            }"#,
        );

        let grant =
            request_founder_grant(&base_url, secret_token).expect("valid 200 founder grant");
        let req_body = handle.join().expect("server thread").expect("captured body");
        let parsed: serde_json::Value = serde_json::from_str(&req_body).expect("json body");
        assert_eq!(parsed["telemetryToken"], secret_token);

        assert_eq!(
            grant.grant_token,
            "eyJyb2xlIjoiZm91bmRlciJ9.deadbeef0123456789"
        );
        assert_eq!(grant.expires_at, 1900000900);
        assert_eq!(grant.ingest_lan_url, "http://10.0.0.103:9443");
        assert_eq!(
            grant.datasets_allowed,
            vec!["ets2", "ats", "sakurajimap", "earth"]
        );

        let dbg = format!("{grant:?}");
        assert!(
            !dbg.contains("deadbeef0123456789"),
            "Debug output must never leak grant_token: {dbg}"
        );
        assert!(dbg.contains("[REDACTED]"));
    }

    #[test]
    fn request_founder_grant_malformed_200_does_not_leak_tokens() {
        let secret_token = "tok_malformed_secret_555";
        let (base_url, handle) = spawn_mock_portal(
            200,
            r#"{"grantToken":"grant_leak_deadbeef","expiresAt":"grant_leak_deadbeef","ingestLanUrl":"http://10.0.0.103:9443","datasetsAllowed":[]}"#,
        );

        let err = request_founder_grant(&base_url, secret_token)
            .expect_err("malformed grant body must be rejected");
        let _ = handle.join().expect("server thread");
        assert!(!err.contains(secret_token), "token leaked: {err}");
        assert!(!err.contains("grant_leak_deadbeef"), "grant token leaked: {err}");
    }

    #[test]
    fn request_founder_grant_rejects_empty_token_before_network() {
        let err = request_founder_grant("http://127.0.0.1:1", "   ")
            .expect_err("empty token must fail immediately");
        assert!(err.contains("認証トークン"));
    }

    #[test]
    fn validate_dataset_allowed_enforces_allowlist_and_known_ids() {
        let allowed = vec![
            "ets2".to_string(),
            "ats".to_string(),
            "sakurajimap".to_string(),
            "earth".to_string(),
        ];

        assert_eq!(validate_dataset_allowed("ets2", &allowed).unwrap(), "ets2");
        assert_eq!(validate_dataset_allowed("ATS", &allowed).unwrap(), "ats");
        assert_eq!(
            validate_dataset_allowed(" sakurajimap ", &allowed).unwrap(),
            "sakurajimap"
        );

        // Disallowed by grant allowlist
        let restricted = vec!["ets2".to_string()];
        assert!(validate_dataset_allowed("ats", &restricted).is_err());

        // Unknown / path traversal / unsupported SCS extraction dataset IDs
        assert!(validate_dataset_allowed("unknown", &allowed).is_err());
        assert!(validate_dataset_allowed("../ets2", &allowed).is_err());
        assert!(validate_dataset_allowed("", &allowed).is_err());
        assert!(validate_dataset_allowed("earth", &allowed).is_err());
    }

    #[test]
    fn resolve_lan_url_uses_override_or_grant_default_and_validates_scheme() {
        assert_eq!(
            resolve_lan_url(None, "http://10.0.0.103:9443/").unwrap(),
            "http://10.0.0.103:9443"
        );
        assert_eq!(
            resolve_lan_url(
                Some("  http://10.0.0.200:9443/ "),
                "http://10.0.0.103:9443"
            )
            .unwrap(),
            "http://10.0.0.200:9443"
        );
        assert_eq!(
            resolve_lan_url(Some("   "), "http://10.0.0.103:9443").unwrap(),
            "http://10.0.0.103:9443"
        );
        assert!(
            resolve_lan_url(Some("ftp://10.0.0.103:9443"), "http://10.0.0.103:9443")
                .is_err()
        );
        assert!(resolve_lan_url(
            Some("http://10.0.0.103:9443 bad"),
            "http://10.0.0.103:9443"
        )
        .is_err());
    }

    #[test]
    fn sanitize_error_message_redacts_all_secrets() {
        let msg = "failed with tok_abc and grant_xyz on server";
        let sanitized = sanitize_error_message(msg, &["tok_abc", "grant_xyz", ""]);
        assert!(!sanitized.contains("tok_abc"));
        assert!(!sanitized.contains("grant_xyz"));
        assert!(sanitized.contains("[REDACTED]"));
    }

    #[test]
    fn compute_extract_percent_is_monotonic_and_bounded() {
        let p_mount = compute_extract_percent("mount", 1, 2);
        let p_parse_half = compute_extract_percent("parse_sectors", 5, 10);
        let p_chunks_half = compute_extract_percent("write_chunks", 5, 10);
        let p_done = compute_extract_percent("done", 10, 10);

        assert!(p_mount < p_parse_half);
        assert!(p_parse_half < p_chunks_half);
        assert_eq!(p_done, 100.0);
        assert!((0.0..=100.0).contains(&compute_extract_percent("parse_sectors", 999, 10)));
    }

    #[test]
    fn sanitize_path_segment_blocks_traversal() {
        assert_eq!(sanitize_path_segment(".."), "local");
        assert_eq!(sanitize_path_segment("../ets2"), "local");
        assert_eq!(sanitize_path_segment("1.53.2-build_9"), "1.53.2-build_9");
        assert_eq!(sanitize_path_segment("a/b\\c"), "a_b_c");
    }

    #[test]
    fn resolve_portal_base_url_strict_enforces_trusted_hosts_and_blocks_bypasses() {
        // Production mode (allow_dev_loopback = false): ONLY https://portal.truckers.jp & https://test.truckers.jp
        assert_eq!(
            resolve_portal_base_url_strict(None, false).unwrap(),
            "https://portal.truckers.jp"
        );
        assert_eq!(
            resolve_portal_base_url_strict(Some("https://portal.truckers.jp/"), false).unwrap(),
            "https://portal.truckers.jp"
        );
        assert_eq!(
            resolve_portal_base_url_strict(Some("https://test.truckers.jp"), false).unwrap(),
            "https://test.truckers.jp"
        );

        let rejected_prod = [
            "http://127.0.0.1:9999",
            "http://localhost:3000",
            "http://[::1]:3000",
            "https://evil.example.com",
            "https://portal.truckers.jp@evil.com",
            "http://portal.truckers.jp",
            "https://portal.truckers.jp/api?x=1",
            "https://portal.truckers.jp/extra",
            "https://portal.truckers.jp#frag",
            "https://portal.truckers.jp:8443",
            "https://user:pass@portal.truckers.jp",
        ];
        for bad in rejected_prod {
            assert!(
                resolve_portal_base_url_strict(Some(bad), false).is_err(),
                "prod mode MUST reject portal URL: {bad}"
            );
        }

        // Dev mode (allow_dev_loopback = true): allows loopback http/https, still blocks external & malformed
        assert_eq!(
            resolve_portal_base_url_strict(Some("http://127.0.0.1:3000/"), true).unwrap(),
            "http://127.0.0.1:3000"
        );
        assert_eq!(
            resolve_portal_base_url_strict(Some("http://localhost:3000"), true).unwrap(),
            "http://localhost:3000"
        );
        assert!(resolve_portal_base_url_strict(Some("https://evil.example.com"), true).is_err());
        assert!(
            resolve_portal_base_url_strict(Some("http://127.0.0.1:3000/path?x=1"), true).is_err()
        );
    }

    #[test]
    fn resolve_lan_url_restricts_to_private_and_loopback_ips_only() {
        let allowed = [
            ("http://172.16.10.103:9443", "http://172.16.10.103:9443"),
            ("http://10.0.0.5:9443/", "http://10.0.0.5:9443"),
            ("http://172.16.1.2:9443", "http://172.16.1.2:9443"),
            ("http://127.0.0.1:9443", "http://127.0.0.1:9443"),
            ("http://[::1]:9443", "http://[::1]:9443"),
            ("http://[fd12:3456:789a::1]:9443", "http://[fd12:3456:789a::1]:9443"),
        ];
        for (input, expected) in allowed {
            assert_eq!(
                resolve_lan_url(Some(input), "http://10.0.0.103:9443").unwrap(),
                expected,
                "expected private/loopback LAN URL to be allowed: {input}"
            );
        }

        let rejected = [
            "https://attacker.example.com:9443",
            "http://localhost:9443",
            "http://8.8.8.8:9443",
            "http://169.254.169.254",
            "http://0.0.0.0:9443",
            "http://10.0.0.103@evil.com:9443",
            "http://user:pass@10.0.0.103:9443",
            "http://10.0.0.103:9443/foo?bar=1",
            "http://10.0.0.103:9443/extra",
            "http://10.0.0.103:9443#frag",
            "http://[::ffff:8.8.8.8]:9443",
            "http://[fe80::1]:9443",
        ];
        for bad in rejected {
            assert!(
                resolve_lan_url(Some(bad), "http://10.0.0.103:9443").is_err(),
                "MUST reject non-private/malformed LAN URL: {bad}"
            );
        }
    }

    #[test]
    fn request_founder_grant_rejects_http_307_redirect_without_following() {
        let secret_token = "tok_redirect_trap_secret_777";

        // Target server that MUST NEVER be contacted
        let trap_server = tiny_http::Server::http("127.0.0.1:0").expect("bind trap server");
        let trap_addr = trap_server.server_addr().to_ip().expect("trap ip");
        let trap_url = format!("http://127.0.0.1:{}/api/desktop/earth/grant", trap_addr.port());
        let trap_handle = thread::spawn(move || {
            matches!(trap_server.recv_timeout(Duration::from_millis(400)), Ok(Some(_)))
        });

        // Redirecting server returning 307 to trap_url
        let redirect_server =
            tiny_http::Server::http("127.0.0.1:0").expect("bind redirect server");
        let redirect_addr = redirect_server.server_addr().to_ip().expect("redirect ip");
        let redirect_base = format!("http://127.0.0.1:{}", redirect_addr.port());
        let trap_location = trap_url.clone();
        let redirect_handle = thread::spawn(move || {
            if let Ok(Some(req)) = redirect_server.recv_timeout(Duration::from_secs(5)) {
                let loc = tiny_http::Header::from_bytes(&b"Location"[..], trap_location.as_bytes())
                    .unwrap();
                let resp = tiny_http::Response::from_string("")
                    .with_status_code(307)
                    .with_header(loc);
                let _ = req.respond(resp);
            }
        });

        let err = request_founder_grant(&redirect_base, secret_token)
            .expect_err("307 redirect must be rejected");
        let _ = redirect_handle.join();
        let trap_was_hit = trap_handle.join().expect("trap thread");

        assert!(
            !trap_was_hit,
            "grant HTTP client MUST NOT follow 307 redirects to external targets"
        );
        assert!(
            !err.contains(secret_token),
            "telemetryToken must NEVER leak in redirect error: {err}"
        );
    }

    #[test]
    fn prepare_clean_staging_dir_removes_stale_files_and_refuses_symlinks() {
        let unique = format!(
            "enjoy-earth-staging-test-{}-{}",
            std::process::id(),
            now_unix_secs()
        );
        let root = std::env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&root);
        let pre_staging = root.join("earth-staging").join("ets2-12345");
        fs::create_dir_all(pre_staging.join("chunks")).unwrap();
        fs::write(pre_staging.join(".DS_Store"), b"junk").unwrap();
        fs::write(pre_staging.join("stale.dds"), b"forbidden").unwrap();
        fs::write(pre_staging.join("chunks").join("old.ejc1"), b"old").unwrap();

        let cleaned = prepare_clean_staging_dir(&root, "ets2", "12345").unwrap();
        assert_eq!(cleaned, pre_staging);
        assert!(cleaned.is_dir());
        assert!(!cleaned.join(".DS_Store").exists());
        assert!(!cleaned.join("stale.dds").exists());
        assert!(!cleaned.join("chunks").exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside_target = root.join("outside-target");
            fs::create_dir_all(&outside_target).unwrap();
            fs::write(outside_target.join("keep.txt"), b"precious").unwrap();
            let symlink_staging = root.join("earth-staging").join("ats-99999");
            symlink(&outside_target, &symlink_staging).unwrap();

            let err = prepare_clean_staging_dir(&root, "ats", "99999")
                .expect_err("symlink staging dir must be refused");
            assert!(err.contains("シンボリックリンク"), "unexpected error: {err}");
            assert!(
                outside_target.join("keep.txt").exists(),
                "outside symlink target must NEVER be modified or deleted"
            );
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cleanup_failed_staging_removes_partial_dir_and_only_empty_new_root() {
        let unique = format!(
            "enjoy-earth-staging-cleanup-test-{}-{}",
            std::process::id(),
            now_unix_secs()
        );
        let base = std::env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&base);

        // 新規作成した root + 部分作成された staging_dir → どちらも削除される。
        let root_new = base.join("new").join("earth-staging");
        let partial = root_new.join("ets2-1");
        fs::create_dir_all(partial.join("chunks")).unwrap();
        fs::write(partial.join("chunks").join("a.ejc1"), b"x").unwrap();
        cleanup_failed_staging(&root_new, Some(&partial), true);
        assert!(!partial.exists());
        assert!(!root_new.exists());

        // 既存 root（created_root=false）は他ビルドのステージングごと保持される。
        let root_old = base.join("old").join("earth-staging");
        let other = root_old.join("ats-2");
        let partial2 = root_old.join("ets2-3");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("keep.bin"), b"keep").unwrap();
        fs::create_dir_all(&partial2).unwrap();
        cleanup_failed_staging(&root_old, Some(&partial2), false);
        assert!(!partial2.exists());
        assert!(other.join("keep.bin").exists());
        assert!(root_old.exists());

        // created_root=true でも非空なら root は削除されない。
        cleanup_failed_staging(&root_old, None, true);
        assert!(other.join("keep.bin").exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = base.join("outside");
            fs::create_dir_all(&outside).unwrap();
            fs::write(outside.join("precious.txt"), b"p").unwrap();
            let link = root_old.join("link-3");
            symlink(&outside, &link).unwrap();
            cleanup_failed_staging(&root_old, Some(&link), false);
            assert!(fs::symlink_metadata(&link).is_err(), "symlink itself removed");
            assert!(
                outside.join("precious.txt").exists(),
                "symlink target must NEVER be deleted"
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn earth_sync_guard_blocks_concurrent_runs_and_releases_on_drop() {
        let guard = EarthSyncGuard::try_acquire().expect("first lock acquire must succeed");
        let second = EarthSyncGuard::try_acquire();
        assert!(second.is_err(), "concurrent acquisition must fail");
        let err = second.err().unwrap();
        assert!(
            err.contains("既に実行中"),
            "expected in-flight message, got: {err}"
        );
        drop(guard);

        let reacquired =
            EarthSyncGuard::try_acquire().expect("lock must release cleanly after Drop");
        drop(reacquired);
    }

    #[test]
    fn should_refresh_grant_triggers_within_300s_leeway() {
        let now = 1_900_000_000;
        assert!(should_refresh_grant(now - 10, now));
        assert!(should_refresh_grant(now, now));
        assert!(should_refresh_grant(now + 299, now));
        assert!(should_refresh_grant(now + 300, now));
        assert!(!should_refresh_grant(now + 301, now));
        assert!(!should_refresh_grant(now + 900, now));
    }
}
