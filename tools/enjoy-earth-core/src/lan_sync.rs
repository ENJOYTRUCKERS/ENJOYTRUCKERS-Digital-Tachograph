use std::collections::HashMap;
use std::env;
use std::fmt;
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{
    reject_if_symlink_chain, validate_rel_path, verify_manifest, BuildManifest, CoreError,
};

#[derive(Clone)]
pub struct LanSyncConfig {
    pub staging_dir: PathBuf,
    pub dataset: String,
    pub build_id: String,
    pub lan_url: String,
    pub grant_token: String,
    pub concurrency: usize,
}

impl fmt::Debug for LanSyncConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LanSyncConfig")
            .field("staging_dir", &self.staging_dir)
            .field("dataset", &self.dataset)
            .field("build_id", &self.build_id)
            .field("lan_url", &self.lan_url)
            .field("grant_token", &"[REDACTED]")
            .field("concurrency", &self.concurrency)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProgress {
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
pub struct LanSyncReport {
    pub session_id: String,
    pub dataset: String,
    pub build_id: String,
    pub version_path: String,
    pub manifest_version: u64,
    pub total_files: usize,
    pub uploaded_files: usize,
    pub reused_files: usize,
    pub uploaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_mbps: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    pub copied_files: usize,
    pub total_bytes: u64,
    pub dest_dir: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateSessionResp {
    session_id: String,
    missing_hashes: Vec<String>,
    reused_count: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitResp {
    build_id: String,
    dataset: String,
    version_path: String,
    manifest_version: u64,
}

fn make_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(60))
        .build()
}

fn format_ureq_err(op: &str, err: ureq::Error) -> CoreError {
    match err {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            if body.is_empty() {
                CoreError::Sync(format!("{op} failed (HTTP {code})"))
            } else {
                CoreError::Sync(format!("{op} failed (HTTP {code}): {body}"))
            }
        }
        ureq::Error::Transport(e) => CoreError::Sync(format!("{op} transport error: {e}")),
    }
}

fn is_valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn is_lowercase_hex_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn commit_session_with_retry(
    agent: &ureq::Agent,
    url: &str,
    auth_header: &str,
) -> Result<CommitResp, CoreError> {
    let mut last_err: Option<CoreError> = None;
    for attempt in 0..3u32 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(150 * (1u64 << attempt)));
        }
        let res = agent
            .post(url)
            .set("Authorization", auth_header)
            .send_json(serde_json::json!({}));
        match res {
            Ok(resp) => {
                return resp
                    .into_json()
                    .map_err(|e| CoreError::Sync(format!("invalid commit response: {e}")));
            }
            Err(ureq::Error::Status(code, resp)) => {
                let body = resp.into_string().unwrap_or_default();
                let err = if body.is_empty() {
                    CoreError::Sync(format!("commit session failed (HTTP {code})"))
                } else {
                    CoreError::Sync(format!("commit session failed (HTTP {code}): {body}"))
                };
                if code >= 500 && attempt < 2 {
                    last_err = Some(err);
                    continue;
                }
                return Err(err);
            }
            Err(ureq::Error::Transport(e)) => {
                last_err = Some(CoreError::Sync(format!(
                    "commit session transport error: {e}"
                )));
                if attempt < 2 {
                    continue;
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| CoreError::Sync("commit session failed after retries".into())))
}

fn upload_blob_with_retry(
    agent: &ureq::Agent,
    url: &str,
    auth_header: &str,
    file_path: &Path,
    expected_size: u64,
) -> Result<(), CoreError> {
    let mut last_err: Option<String> = None;
    for attempt in 0..3u32 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(150 * (1u64 << attempt)));
        }
        let file = match File::open(file_path) {
            Ok(f) => f,
            Err(e) => {
                let err_msg = format!("failed to open file {}: {e}", file_path.display());
                if attempt < 2 {
                    last_err = Some(err_msg);
                    continue;
                }
                return Err(CoreError::Sync(err_msg));
            }
        };
        let res = agent
            .put(url)
            .set("Authorization", auth_header)
            .set("Content-Type", "application/octet-stream")
            .set("Content-Length", &expected_size.to_string())
            .send(file);

        match res {
            Ok(_) => return Ok(()),
            Err(ureq::Error::Status(code, resp)) => {
                let body = resp.into_string().unwrap_or_default();
                if code >= 500 && attempt < 2 {
                    last_err = Some(format!("HTTP {code}: {body}"));
                    continue;
                }
                return Err(CoreError::Sync(format!(
                    "blob upload failed (HTTP {code}) for {}: {body}",
                    file_path.display()
                )));
            }
            Err(ureq::Error::Transport(e)) => {
                last_err = Some(format!("transport error: {e}"));
                if attempt < 2 {
                    continue;
                }
            }
        }
    }
    Err(CoreError::Sync(format!(
        "blob upload failed after retries for {}: {}",
        file_path.display(),
        last_err.unwrap_or_else(|| "unknown error".into())
    )))
}

/// Content-addressed parallel delta sync against `enjoy-earth-ingest` (`POST /ingest/sessions` ->
/// parallel `PUT /blobs/<sha256>` -> `POST /commit`).
pub fn sync_to_lan_ingest<F>(cfg: &LanSyncConfig, progress_cb: F) -> Result<LanSyncReport, CoreError>
where
    F: Fn(SyncProgress) + Send + Sync,
{
    let progress_cb = Arc::new(Mutex::new(progress_cb));
    let manifest_path = cfg.staging_dir.join("build-manifest.json");
    let manifest_meta = fs::symlink_metadata(&manifest_path).map_err(|e| {
        CoreError::Sync(format!(
            "failed to stat {}: {e}",
            manifest_path.display()
        ))
    })?;
    if manifest_meta.file_type().is_symlink() || !manifest_meta.is_file() {
        return Err(CoreError::Sync(format!(
            "build-manifest.json must be a regular non-symlink file: {}",
            manifest_path.display()
        )));
    }
    let raw_manifest = fs::read(&manifest_path).map_err(|e| {
        CoreError::Sync(format!(
            "failed to read {}: {e}",
            manifest_path.display()
        ))
    })?;
    let manifest: BuildManifest = serde_json::from_slice(&raw_manifest)
        .map_err(|e| CoreError::Sync(format!("invalid build-manifest.json: {e}")))?;

    // Validate every manifest path, hash format, and symlink chain locally BEFORE any network I/O
    let mut hash_to_file: HashMap<String, (PathBuf, u64)> = HashMap::new();
    for f in &manifest.files {
        validate_rel_path(&f.path)?;
        if !is_lowercase_hex_sha256(&f.sha256) {
            return Err(CoreError::Sync(format!(
                "invalid sha256 digest in build-manifest.json for {}",
                f.path
            )));
        }
        reject_if_symlink_chain(&cfg.staging_dir, &f.path)?;
        hash_to_file
            .entry(f.sha256.clone())
            .or_insert_with(|| (cfg.staging_dir.join(&f.path), f.size));
    }

    let base_url = cfg.lan_url.trim_end_matches('/').to_string();
    let auth_header = format!("Bearer {}", cfg.grant_token);
    let agent = make_agent();

    let total_files = manifest.files.len();
    let total_bytes: u64 = manifest.files.iter().map(|f| f.size).sum();

    {
        let cb = progress_cb.lock().unwrap_or_else(|e| e.into_inner());
        cb(SyncProgress {
            phase: "create_session".to_string(),
            uploaded_files: 0,
            total_files,
            reused_files: 0,
            uploaded_bytes: 0,
            total_bytes,
            speed_mbps: 0.0,
            eta_seconds: 0.0,
        });
    }

    // 1. POST /ingest/sessions
    let create_payload = serde_json::json!({
        "dataset": cfg.dataset,
        "buildId": cfg.build_id,
        "files": manifest.files,
    });
    let session_resp: CreateSessionResp = agent
        .post(&format!("{base_url}/ingest/sessions"))
        .set("Authorization", &auth_header)
        .send_json(create_payload)
        .map_err(|e| format_ureq_err("create session", e))?
        .into_json()
        .map_err(|e| CoreError::Sync(format!("invalid create session response: {e}")))?;

    if !is_valid_session_id(&session_resp.session_id) {
        return Err(CoreError::Sync(format!(
            "server returned invalid sessionId: {:?}",
            session_resp.session_id
        )));
    }

    let reused_files = session_resp.reused_count;
    let missing_hashes = session_resp.missing_hashes;
    let to_upload_bytes: u64 = missing_hashes
        .iter()
        .filter_map(|h| hash_to_file.get(h).map(|(_, sz)| *sz))
        .sum();

    // 2. Parallel PUT missing blobs
    let start_ts = Instant::now();
    let uploaded_files = Arc::new(AtomicUsize::new(0));
    let uploaded_bytes = Arc::new(AtomicU64::new(0));
    let next_idx = Arc::new(AtomicUsize::new(0));
    let first_error: Arc<Mutex<Option<CoreError>>> = Arc::new(Mutex::new(None));

    if !missing_hashes.is_empty() {
        let worker_count = cfg.concurrency.clamp(1, 8).min(missing_hashes.len());
        let missing_ref = &missing_hashes;
        let hash_map_ref = &hash_to_file;
        let session_id_ref = &session_resp.session_id;
        let base_url_ref = &base_url;
        let auth_ref = &auth_header;
        let cb_ref = &progress_cb;

        thread::scope(|s| {
            for _ in 0..worker_count {
                let ufiles = Arc::clone(&uploaded_files);
                let ubytes = Arc::clone(&uploaded_bytes);
                let idx_ctr = Arc::clone(&next_idx);
                let err_slot = Arc::clone(&first_error);
                s.spawn(move || {
                    let worker_agent = make_agent();
                    loop {
                        if err_slot
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .is_some()
                        {
                            break;
                        }
                        let idx = idx_ctr.fetch_add(1, Ordering::Relaxed);
                        if idx >= missing_ref.len() {
                            break;
                        }
                        let sha = &missing_ref[idx];
                        let Some((fpath, fsize)) = hash_map_ref.get(sha) else {
                            let mut guard = err_slot.lock().unwrap_or_else(|e| e.into_inner());
                            if guard.is_none() {
                                *guard = Some(CoreError::Sync(format!(
                                    "server requested unknown hash {sha}"
                                )));
                            }
                            break;
                        };
                        let url = format!("{base_url_ref}/ingest/sessions/{session_id_ref}/blobs/{sha}");
                        if let Err(err) =
                            upload_blob_with_retry(&worker_agent, &url, auth_ref, fpath, *fsize)
                        {
                            let mut guard = err_slot.lock().unwrap_or_else(|e| e.into_inner());
                            if guard.is_none() {
                                *guard = Some(err);
                            }
                            break;
                        }

                        let done_files = ufiles.fetch_add(1, Ordering::Relaxed) + 1;
                        let done_bytes = ubytes.fetch_add(*fsize, Ordering::Relaxed) + *fsize;
                        let elapsed = start_ts.elapsed().as_secs_f64().max(0.001);
                        let speed_mbps = (done_bytes as f64 * 8.0) / (elapsed * 1_000_000.0);
                        let rem_bytes = to_upload_bytes.saturating_sub(done_bytes);
                        let bytes_per_sec = (done_bytes as f64 / elapsed).max(1.0);
                        let eta_seconds = rem_bytes as f64 / bytes_per_sec;

                        let cb = cb_ref.lock().unwrap_or_else(|e| e.into_inner());
                        cb(SyncProgress {
                            phase: "uploading".to_string(),
                            uploaded_files: done_files,
                            total_files,
                            reused_files,
                            uploaded_bytes: done_bytes,
                            total_bytes: to_upload_bytes,
                            speed_mbps,
                            eta_seconds,
                        });
                    }
                });
            }
        });
    }

    if let Some(err) = first_error
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        return Err(err);
    }

    let final_uploaded_files = uploaded_files.load(Ordering::Relaxed);
    let final_uploaded_bytes = uploaded_bytes.load(Ordering::Relaxed);
    let elapsed = start_ts.elapsed().as_secs_f64().max(0.001);
    let speed_mbps = (final_uploaded_bytes as f64 * 8.0) / (elapsed * 1_000_000.0);

    // 3. POST /ingest/sessions/<id>/commit (with bounded retries on transient 5xx/transport errors)
    {
        let cb = progress_cb.lock().unwrap_or_else(|e| e.into_inner());
        cb(SyncProgress {
            phase: "commit".to_string(),
            uploaded_files: final_uploaded_files,
            total_files,
            reused_files,
            uploaded_bytes: final_uploaded_bytes,
            total_bytes: to_upload_bytes,
            speed_mbps,
            eta_seconds: 0.0,
        });
    }

    let commit_url = format!("{base_url}/ingest/sessions/{}/commit", session_resp.session_id);
    let commit_resp = commit_session_with_retry(&agent, &commit_url, &auth_header)?;

    {
        let cb = progress_cb.lock().unwrap_or_else(|e| e.into_inner());
        cb(SyncProgress {
            phase: "done".to_string(),
            uploaded_files: final_uploaded_files,
            total_files,
            reused_files,
            uploaded_bytes: final_uploaded_bytes,
            total_bytes: to_upload_bytes,
            speed_mbps,
            eta_seconds: 0.0,
        });
    }

    Ok(LanSyncReport {
        session_id: session_resp.session_id,
        dataset: commit_resp.dataset,
        build_id: commit_resp.build_id,
        version_path: commit_resp.version_path,
        manifest_version: commit_resp.manifest_version,
        total_files,
        uploaded_files: final_uploaded_files,
        reused_files,
        uploaded_bytes: final_uploaded_bytes,
        total_bytes,
        speed_mbps,
    })
}

fn resolve_export_path(path: &Path) -> Result<PathBuf, CoreError> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()?.join(path)
    };
    let mut normalized = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }

    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = normalized.as_path();
    loop {
        if cur.exists() {
            let mut base = fs::canonicalize(cur)?;
            for seg in tail.into_iter().rev() {
                base.push(seg);
            }
            return Ok(base);
        }
        let Some(name) = cur.file_name() else {
            return Ok(normalized);
        };
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            return Ok(normalized);
        };
        cur = parent;
    }
}

/// Offline fallback: verifies the staged dataset manifest (rejecting symlinks, traversal, and
/// any copyrighted `.dds`/`.pmg` files) and exports ONLY the manifest-verified files plus
/// `build-manifest.json` into a local target directory for USB/rsync transport.
pub fn export_local_dir(staging_dir: &Path, dest_dir: &Path) -> Result<ExportReport, CoreError> {
    let canon_staging = fs::canonicalize(staging_dir).map_err(|e| {
        CoreError::InvalidInput(format!(
            "cannot resolve staging dir {}: {e}",
            staging_dir.display()
        ))
    })?;
    let resolved_dest = resolve_export_path(dest_dir)?;
    if resolved_dest.starts_with(&canon_staging) {
        return Err(CoreError::InvalidInput(format!(
            "export destination {} cannot be equal to or inside staging dir {}",
            dest_dir.display(),
            staging_dir.display()
        )));
    }

    // Full manifest + symlink + copyright boundary verification before copying anything
    verify_manifest(staging_dir)?;

    let manifest_path = staging_dir.join("build-manifest.json");
    let raw_manifest = fs::read(&manifest_path)?;
    let manifest: BuildManifest = serde_json::from_slice(&raw_manifest)
        .map_err(|e| CoreError::Verify(format!("invalid build-manifest.json: {e}")))?;

    fs::create_dir_all(dest_dir)?;
    let mut copied_files = 0usize;
    let mut total_bytes = 0u64;

    for entry in &manifest.files {
        validate_rel_path(&entry.path)?;
        reject_if_symlink_chain(staging_dir, &entry.path)?;
        let src_path = staging_dir.join(&entry.path);
        let dst_path = dest_dir.join(&entry.path);
        if let Some(parent) = dst_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let copied = fs::copy(&src_path, &dst_path)?;
        copied_files += 1;
        total_bytes += copied;
    }

    // Copy build-manifest.json itself last
    let manifest_copied = fs::copy(&manifest_path, dest_dir.join("build-manifest.json"))?;
    copied_files += 1;
    total_bytes += manifest_copied;

    Ok(ExportReport {
        copied_files,
        total_bytes,
        dest_dir: dest_dir.to_path_buf(),
    })
}
