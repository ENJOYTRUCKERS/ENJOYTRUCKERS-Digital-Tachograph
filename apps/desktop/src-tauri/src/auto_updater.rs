use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::earth_sync;
use crate::game_audio;
use crate::native_capture;
use crate::recorder;
use crate::telemetry::{
    normalize_auto_update_mode, normalize_update_channel, now_unix_secs, read_app_config,
    write_app_config, WorkStatus, PORTAL_BASE_URL,
};
use crate::AppState;

pub fn build_updater_endpoint(channel: &str) -> String {
    let ch = normalize_update_channel(channel);
    format!("{}/api/desktop/updater?channel={}", PORTAL_BASE_URL, ch)
}

pub fn is_prerelease_version(version: &str) -> bool {
    version.contains("-dev.") || version.contains('-')
}

pub fn should_allow_channel_switch_install(current_version: &str, target_channel: &str) -> bool {
    let ch = normalize_update_channel(target_channel);
    let current_is_dev = is_prerelease_version(current_version);
    (ch == "dev" && !current_is_dev) || (ch == "public" && current_is_dev)
}

/// 起動直後に即時アップデート確認を行う（遅延なし）
pub const INITIAL_CHECK_DELAY_SECS: u64 = 0;
/// 稼働中の定期チェック間隔（15分）
pub const CHECK_INTERVAL_SECS: u64 = 15 * 60;
/// 待機中の安全状態再評価間隔（10秒）
pub const IDLE_POLL_INTERVAL_SECS: u64 = 10;
/// 通常稼働中にウィンドウ表示中のアプリ操作直後を避ける短い猶予（15秒）
/// ※ 起動時チェック時およびウィンドウ非表示（トレイ格納中）は 0 秒で即適用
pub const APP_INTERACTION_GRACE_SECS: u64 = 15;
/// テレメトリ受信直後の保護猶予（60秒）
pub const TELEMETRY_ACTIVE_GRACE_SECS: u64 = 60;
/// 同一バージョンの更新失敗後の再試行クールダウン（60分）
pub const FAILED_VERSION_RETRY_COOLDOWN_SECS: u64 = 60 * 60;

const RESTORE_HIDDEN_MARKER_FILE: &str = "restore_hidden_after_update.flag";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdleSafetySnapshot {
    pub work_is_idle: bool,
    pub session_recorder_active: bool,
    pub pending_queue_count: usize,
    pub academy_exam_active: bool,
    pub native_capture_active: bool,
    pub game_audio_active: bool,
    pub earth_sync_active: bool,
    pub game_process_running: bool,
    pub seconds_since_last_telemetry: Option<u64>,
    pub fullscreen_or_busy: bool,
    pub window_visible: bool,
    pub app_idle_secs: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdleBlockReason {
    WorkActive,
    SessionRecording,
    PendingQueueNotEmpty,
    AcademyExamActive,
    NativeCaptureActive,
    GameAudioActive,
    EarthSyncActive,
    GameProcessRunning,
    TelemetryRecent,
    FullscreenOrBusy,
    AppIdleTooShort { elapsed: u64, required: u64 },
}

impl IdleBlockReason {
    pub fn as_ja_label(&self) -> &'static str {
        match self {
            IdleBlockReason::WorkActive => "業務中のため待機",
            IdleBlockReason::SessionRecording => "運行記録中のため待機",
            IdleBlockReason::PendingQueueNotEmpty => "未送信データがあるため待機",
            IdleBlockReason::AcademyExamActive => "技能試験中のため待機",
            IdleBlockReason::NativeCaptureActive => "録画中のため待機",
            IdleBlockReason::GameAudioActive => "ゲーム音声取得中のため待機",
            IdleBlockReason::EarthSyncActive => "マップ同期中のため待機",
            IdleBlockReason::GameProcessRunning => "ゲーム起動中のため待機",
            IdleBlockReason::TelemetryRecent => "テレメトリ受信直後のため待機",
            IdleBlockReason::FullscreenOrBusy => "フルスクリーン実行中のため待機",
            IdleBlockReason::AppIdleTooShort { .. } => "アプリ操作直後のため待機",
        }
    }
}

/// 自動アップデート適用可否を判定する。
/// PC全体の無操作チェックは行わず、業務・走行・ゲーム・録画・未送信データ・
/// フルスクリーンゲーム/プレゼン中のみを確実にブロックする。
/// ウィンドウ表示中かつ `required_app_idle_secs > 0` のときだけ、クリック直後の割り込みを防ぐ短い猶予を適用する。
pub fn evaluate_idle_for_update(
    snap: &IdleSafetySnapshot,
    required_app_idle_secs: u64,
) -> Result<(), IdleBlockReason> {
    if !snap.work_is_idle {
        return Err(IdleBlockReason::WorkActive);
    }
    if snap.session_recorder_active {
        return Err(IdleBlockReason::SessionRecording);
    }
    if snap.pending_queue_count > 0 {
        return Err(IdleBlockReason::PendingQueueNotEmpty);
    }
    if snap.academy_exam_active {
        return Err(IdleBlockReason::AcademyExamActive);
    }
    if snap.native_capture_active {
        return Err(IdleBlockReason::NativeCaptureActive);
    }
    if snap.game_audio_active {
        return Err(IdleBlockReason::GameAudioActive);
    }
    if snap.earth_sync_active {
        return Err(IdleBlockReason::EarthSyncActive);
    }
    if snap.game_process_running {
        return Err(IdleBlockReason::GameProcessRunning);
    }
    if snap
        .seconds_since_last_telemetry
        .is_some_and(|s| s < TELEMETRY_ACTIVE_GRACE_SECS)
    {
        return Err(IdleBlockReason::TelemetryRecent);
    }
    if snap.fullscreen_or_busy {
        return Err(IdleBlockReason::FullscreenOrBusy);
    }
    if required_app_idle_secs > 0
        && snap.window_visible
        && snap.app_idle_secs < required_app_idle_secs
    {
        return Err(IdleBlockReason::AppIdleTooShort {
            elapsed: snap.app_idle_secs,
            required: required_app_idle_secs,
        });
    }
    Ok(())
}

pub fn is_safe_to_download(snap: &IdleSafetySnapshot) -> bool {
    !(snap.academy_exam_active
        || snap.native_capture_active
        || snap.game_audio_active
        || snap.earth_sync_active
        || snap.game_process_running
        || snap.fullscreen_or_busy
        || snap
            .seconds_since_last_telemetry
            .is_some_and(|s| s < TELEMETRY_ACTIVE_GRACE_SECS))
}

/// Windows `QUERY_USER_NOTIFICATION_STATE` の値を判定する。
/// 排他D3Dフルスクリーンゲーム (3 = QUNS_RUNNING_D3D_FULL_SCREEN) と
/// プレゼンモード (4 = QUNS_PRESENTATION_MODE) のみ busy として扱う。
/// UWP/Storeアプリ前面 (7 = QUNS_APP) や汎用ビジー (2 = QUNS_BUSY) は誤ブロックの原因になるため許可する。
pub fn is_quns_state_busy(state: i32) -> bool {
    matches!(state, 3 | 4)
}

pub fn should_skip_failed_version(
    last_failed: Option<&(String, u64)>,
    version: &str,
    now_secs: u64,
    cooldown_secs: u64,
) -> bool {
    if let Some((failed_ver, failed_at)) = last_failed {
        if failed_ver == version && now_secs.saturating_sub(*failed_at) < cooldown_secs {
            return true;
        }
    }
    false
}

#[cfg(target_os = "windows")]
pub fn is_os_fullscreen_or_busy() -> bool {
    use windows::Win32::UI::Shell::SHQueryUserNotificationState;

    match unsafe { SHQueryUserNotificationState() } {
        Ok(state) => is_quns_state_busy(state.0),
        Err(_) => false,
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_os_fullscreen_or_busy() -> bool {
    false
}

fn restore_hidden_marker_path(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_data_dir().ok()?;
    Some(dir.join(RESTORE_HIDDEN_MARKER_FILE))
}

fn write_marker_at(path: &Path) -> bool {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(path, b"hidden").is_ok()
}

fn clear_marker_at(path: &Path) {
    let _ = fs::remove_file(path);
}

fn consume_marker_at(path: &Path) -> bool {
    if path.exists() {
        let _ = fs::remove_file(path);
        true
    } else {
        false
    }
}

pub fn mark_restore_hidden_if_needed(app: &AppHandle) -> bool {
    let is_hidden = app
        .get_webview_window("main")
        .and_then(|w| w.is_visible().ok())
        == Some(false);
    if !is_hidden {
        return false;
    }
    if let Some(path) = restore_hidden_marker_path(app) {
        write_marker_at(&path)
    } else {
        false
    }
}

pub fn clear_restore_hidden_marker(app: &AppHandle) {
    if let Some(path) = restore_hidden_marker_path(app) {
        clear_marker_at(&path);
    }
}

pub fn consume_restore_hidden_marker(app: &AppHandle) -> bool {
    if let Some(path) = restore_hidden_marker_path(app) {
        consume_marker_at(&path)
    } else {
        false
    }
}

#[derive(Clone, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdaterStatus {
    pub enabled: bool,
    pub channel: String,
    pub auto_update_mode: String,
    pub update_ready_for_manual_install: bool,
    pub phase: String,
    pub current_version: String,
    pub available_version: Option<String>,
    pub last_checked_unix: Option<u64>,
    pub blocked_reason: Option<String>,
    pub last_error: Option<String>,
}

pub struct AutoUpdaterManager {
    last_app_activity_unix: AtomicU64,
    #[allow(dead_code)]
    loop_started: AtomicBool,
    manual_check_requested: AtomicBool,
    manual_install_requested: AtomicBool,
    allow_downgrade_once: AtomicBool,
    wake_signal: (Mutex<bool>, Condvar),
    status: Mutex<AutoUpdaterStatus>,
}

impl AutoUpdaterManager {
    pub fn new(current_version: String, enabled: bool) -> Self {
        Self::new_with_prefs(current_version, enabled, "public".to_string(), "auto".to_string())
    }

    pub fn new_with_prefs(
        current_version: String,
        enabled: bool,
        channel: String,
        auto_update_mode: String,
    ) -> Self {
        let norm_channel = normalize_update_channel(&channel);
        let norm_mode = normalize_auto_update_mode(&auto_update_mode);
        let initial_phase = if !enabled || norm_mode == "off" {
            "disabled".to_string()
        } else {
            "idle".to_string()
        };
        Self {
            // 0 = 未操作。起動直後の自動表示だけで操作中扱いにならないようにする
            last_app_activity_unix: AtomicU64::new(0),
            loop_started: AtomicBool::new(false),
            manual_check_requested: AtomicBool::new(false),
            manual_install_requested: AtomicBool::new(false),
            allow_downgrade_once: AtomicBool::new(false),
            wake_signal: (Mutex::new(false), Condvar::new()),
            status: Mutex::new(AutoUpdaterStatus {
                enabled,
                channel: norm_channel,
                auto_update_mode: norm_mode,
                update_ready_for_manual_install: false,
                phase: initial_phase,
                current_version,
                available_version: None,
                last_checked_unix: None,
                blocked_reason: None,
                last_error: None,
            }),
        }
    }

    pub fn record_user_activity(&self) {
        self.last_app_activity_unix
            .store(now_unix_secs(), Ordering::SeqCst);
    }

    pub fn app_idle_secs(&self, now_secs: u64) -> u64 {
        let last = self.last_app_activity_unix.load(Ordering::SeqCst);
        if last == 0 {
            u64::MAX
        } else {
            now_secs.saturating_sub(last)
        }
    }

    pub fn request_immediate_check(&self) {
        self.manual_check_requested.store(true, Ordering::SeqCst);
        let (lock, cvar) = &self.wake_signal;
        if let Ok(mut requested) = lock.lock() {
            *requested = true;
            cvar.notify_all();
        }
    }

    pub fn request_manual_install(&self, allow_downgrade: bool) {
        self.allow_downgrade_once
            .store(allow_downgrade, Ordering::SeqCst);
        self.manual_install_requested.store(true, Ordering::SeqCst);
        self.manual_check_requested.store(true, Ordering::SeqCst);
        let (lock, cvar) = &self.wake_signal;
        if let Ok(mut requested) = lock.lock() {
            *requested = true;
            cvar.notify_all();
        }
    }

    pub fn take_manual_check_flag(&self) -> bool {
        self.manual_check_requested.swap(false, Ordering::SeqCst)
    }

    pub fn take_manual_install_request(&self) -> Option<bool> {
        if self.manual_install_requested.swap(false, Ordering::SeqCst) {
            Some(self.allow_downgrade_once.swap(false, Ordering::SeqCst))
        } else {
            None
        }
    }

    #[allow(dead_code)]
    pub fn wait_or_wake(&self, timeout: Duration) -> bool {
        let (lock, cvar) = &self.wake_signal;
        let Ok(mut requested) = lock.lock() else {
            std::thread::sleep(timeout);
            return false;
        };
        if *requested {
            *requested = false;
            return true;
        }
        match cvar.wait_timeout(requested, timeout) {
            Ok((mut guard, _)) => {
                if *guard {
                    *guard = false;
                    true
                } else {
                    false
                }
            }
            Err(_) => false,
        }
    }

    pub fn snapshot_status(&self) -> AutoUpdaterStatus {
        match self.status.lock() {
            Ok(s) => s.clone(),
            Err(_) => AutoUpdaterStatus {
                enabled: false,
                channel: "public".to_string(),
                auto_update_mode: "auto".to_string(),
                update_ready_for_manual_install: false,
                phase: "error".to_string(),
                current_version: env!("CARGO_PKG_VERSION").to_string(),
                available_version: None,
                last_checked_unix: None,
                blocked_reason: None,
                last_error: Some("updater status lock poisoned".to_string()),
            },
        }
    }

    #[allow(dead_code)]
    pub fn update_status<F>(&self, app: &AppHandle, f: F)
    where
        F: FnOnce(&mut AutoUpdaterStatus),
    {
        let emit_snapshot = {
            if let Ok(mut guard) = self.status.lock() {
                let prev = guard.clone();
                f(&mut guard);
                if *guard != prev {
                    Some(guard.clone())
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(snapshot) = emit_snapshot {
            let _ = app.emit("auto_updater_status", snapshot);
        }
    }
}

#[tauri::command]
pub fn get_auto_updater_status(state: State<'_, AutoUpdaterManager>) -> AutoUpdaterStatus {
    state.snapshot_status()
}

#[tauri::command]
pub fn notify_user_activity(state: State<'_, AutoUpdaterManager>) {
    state.record_user_activity();
}

#[tauri::command]
pub fn trigger_update_check(state: State<'_, AutoUpdaterManager>) -> AutoUpdaterStatus {
    state.request_immediate_check();
    state.snapshot_status()
}

#[tauri::command]
pub fn set_updater_preferences(
    app: AppHandle,
    state: State<'_, AutoUpdaterManager>,
    channel: String,
    auto_update_mode: String,
) -> Result<AutoUpdaterStatus, String> {
    let norm_channel = normalize_update_channel(&channel);
    let norm_mode = normalize_auto_update_mode(&auto_update_mode);

    let mut cfg = read_app_config(&app);
    let channel_changed = cfg.update_channel != norm_channel;
    cfg.update_channel = norm_channel.clone();
    cfg.auto_update_mode = norm_mode.clone();
    write_app_config(&app, &cfg)?;

    state.update_status(&app, |st| {
        st.channel = norm_channel.clone();
        st.auto_update_mode = norm_mode.clone();
        if norm_mode == "off" {
            st.phase = "disabled".to_string();
            st.blocked_reason = None;
            st.update_ready_for_manual_install = st.available_version.is_some();
        } else if st.phase == "disabled" {
            st.phase = "idle".to_string();
        }
        if channel_changed {
            st.available_version = None;
            st.update_ready_for_manual_install = false;
            st.last_error = None;
        }
    });

    if channel_changed || norm_mode != "off" {
        state.request_immediate_check();
    }

    Ok(state.snapshot_status())
}

#[tauri::command]
pub fn install_available_update(
    app: AppHandle,
    state: State<'_, AutoUpdaterManager>,
    allow_downgrade: Option<bool>,
) -> AutoUpdaterStatus {
    let allow = allow_downgrade.unwrap_or(false);
    state.update_status(&app, |st| {
        st.phase = "checking".to_string();
        st.blocked_reason = None;
        st.last_error = None;
    });
    state.request_manual_install(allow);
    state.snapshot_status()
}

/// 各ミューテックスを個別に取得し、即座に解放してから次を取得する（デッドロック防止）。
/// ロックが poison されている場合は安全側でアクティブ扱いとする。
#[allow(dead_code)]
fn collect_idle_safety_snapshot(app: &AppHandle, now_secs: u64) -> IdleSafetySnapshot {
    let app_state = app.state::<AppState>();

    let telemetry_ts = app_state
        .telemetry
        .lock()
        .map(|t| t.timestamp)
        .unwrap_or(now_secs);
    let seconds_since_last_telemetry = if telemetry_ts > 0 {
        Some(now_secs.saturating_sub(telemetry_ts))
    } else {
        None
    };

    let (work_is_idle, state_pending_queue) = app_state
        .work_state
        .lock()
        .map(|ws| (ws.status == WorkStatus::Idle, ws.pending_queue_count))
        .unwrap_or((false, usize::MAX));

    let disk_pending_queue = recorder::count_pending_queue_files(app);
    let pending_queue_count = state_pending_queue.max(disk_pending_queue);

    let session_recorder_active = app_state
        .recorder
        .lock()
        .map(|rec| rec.active)
        .unwrap_or(true);

    let academy_exam_active = app_state
        .academy_recorder
        .lock()
        .map(|rec| rec.active)
        .unwrap_or(true);

    let native_capture_active = app
        .state::<native_capture::NativeCaptureManager>()
        .is_recording_active();

    let game_audio_active = app
        .state::<game_audio::GameAudioManager>()
        .running
        .load(Ordering::SeqCst);

    let earth_sync_active = earth_sync::is_earth_sync_in_flight();
    let game_process_running = game_audio::find_ets2_process().is_some();
    let fullscreen_or_busy = is_os_fullscreen_or_busy();
    let window_visible = app
        .get_webview_window("main")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(true);
    let app_idle_secs = app.state::<AutoUpdaterManager>().app_idle_secs(now_secs);

    IdleSafetySnapshot {
        work_is_idle,
        session_recorder_active,
        pending_queue_count,
        academy_exam_active,
        native_capture_active,
        game_audio_active,
        earth_sync_active,
        game_process_running,
        seconds_since_last_telemetry,
        fullscreen_or_busy,
        window_visible,
        app_idle_secs,
    }
}

#[cfg(not(feature = "store"))]
pub fn spawn_auto_updater_loop(app: AppHandle) {
    use std::thread;
    use std::time::Instant;
    use tauri_plugin_updater::{Update, UpdaterExt};

    struct StagedUpdate {
        version: String,
        update: Update,
        bytes: Vec<u8>,
    }

    let manager = app.state::<AutoUpdaterManager>();
    if manager.loop_started.swap(true, Ordering::SeqCst) {
        return;
    }

    thread::spawn(move || {
        if INITIAL_CHECK_DELAY_SECS > 0 {
            thread::sleep(Duration::from_secs(INITIAL_CHECK_DELAY_SECS));
        }

        let mut last_check_instant: Option<Instant> = None;
        let mut pending_update: Option<(String, Update)> = None;
        let mut staged_update: Option<StagedUpdate> = None;
        let mut last_failed: Option<(String, u64)> = None;
        let mut last_channel = normalize_update_channel(&read_app_config(&app).update_channel);
        let mut force_check = true;
        let mut is_startup_pass = true;

        loop {
            let manager = app.state::<AutoUpdaterManager>();
            let cfg = read_app_config(&app);
            let channel = normalize_update_channel(&cfg.update_channel);
            let mode = normalize_auto_update_mode(&cfg.auto_update_mode);

            if channel != last_channel {
                last_channel = channel.clone();
                pending_update = None;
                staged_update = None;
                last_failed = None;
                force_check = true;
            }

            let manual_install_req = manager.take_manual_install_request();
            let manual_check = manager.take_manual_check_flag() || manual_install_req.is_some();

            manager.update_status(&app, |st| {
                st.channel = channel.clone();
                st.auto_update_mode = mode.clone();
            });

            if mode == "off" && !manual_check {
                pending_update = None;
                staged_update = None;
                manager.update_status(&app, |st| {
                    if st.phase != "disabled" && st.phase != "update_available" {
                        st.phase = "disabled".to_string();
                        st.blocked_reason = None;
                    }
                });
                if manager.wait_or_wake(Duration::from_secs(IDLE_POLL_INTERVAL_SECS)) {
                    force_check = true;
                }
                continue;
            }

            let should_check = force_check
                || manual_check
                || (mode != "off"
                    && last_check_instant
                        .map(|t| t.elapsed() >= Duration::from_secs(CHECK_INTERVAL_SECS))
                        .unwrap_or(true));

            if should_check {
                force_check = false;
                last_check_instant = Some(Instant::now());

                if staged_update.is_none() {
                    manager.update_status(&app, |st| {
                        st.phase = "checking".to_string();
                        st.blocked_reason = None;
                    });
                }

                let endpoint_str = build_updater_endpoint(&channel);
                let allow_channel_switch =
                    should_allow_channel_switch_install(env!("CARGO_PKG_VERSION"), &channel)
                        || manual_install_req.unwrap_or(false);
                let check_res = tauri::async_runtime::block_on(async {
                    let parsed_url = tauri::Url::parse(&endpoint_str)?;
                    let mut builder = app.updater_builder().endpoints(vec![parsed_url])?;
                    if allow_channel_switch {
                        builder = builder.version_comparator(|current, remote| remote.version != current);
                    }
                    let updater = builder.build()?;
                    updater.check().await
                });

                let checked_at = now_unix_secs();
                match check_res {
                    Ok(Some(update)) => {
                        let new_ver = update.version.clone();
                        let same_as_staged = staged_update
                            .as_ref()
                            .is_some_and(|s| s.version == new_ver);
                        let same_as_pending = pending_update
                            .as_ref()
                            .is_some_and(|(v, _)| v == &new_ver);

                        if !same_as_staged && !same_as_pending {
                            staged_update = None;
                            pending_update = Some((new_ver.clone(), update));
                        }

                        manager.update_status(&app, |st| {
                            st.last_checked_unix = Some(checked_at);
                            st.available_version = Some(new_ver);
                            st.last_error = None;
                            st.update_ready_for_manual_install = true;
                            if mode == "notify_only" || mode == "off" {
                                st.phase = "update_available".to_string();
                                st.blocked_reason = None;
                            } else if allow_channel_switch && manual_install_req.is_none() {
                                st.phase = "channel_switch_available".to_string();
                                st.blocked_reason = Some("チャネル切替のため手動確認待ち".to_string());
                            } else if st.phase == "idle"
                                || st.phase == "checking"
                                || st.phase == "error"
                                || st.phase == "disabled"
                            {
                                st.phase = "waiting_for_idle".to_string();
                            }
                        });
                    }
                    Ok(None) => {
                        pending_update = None;
                        staged_update = None;
                        manager.update_status(&app, |st| {
                            st.last_checked_unix = Some(checked_at);
                            st.available_version = None;
                            st.update_ready_for_manual_install = false;
                            st.blocked_reason = None;
                            st.last_error = None;
                            st.phase = if mode == "off" {
                                "disabled".to_string()
                            } else {
                                "idle".to_string()
                            };
                        });
                    }
                    Err(e) => {
                        let err_msg = e.to_string();
                        manager.update_status(&app, |st| {
                            st.last_checked_unix = Some(checked_at);
                            st.last_error = Some(err_msg);
                            if pending_update.is_none() && staged_update.is_none() {
                                st.phase = "error".to_string();
                            }
                        });
                    }
                }
            }

            // Explicit user-triggered install works in any mode (notify_only, off, channel switch)
            if manual_install_req.is_some() {
                if let Some((dl_ver, dl_update)) = pending_update.take() {
                    manager.update_status(&app, |st| {
                        st.phase = "downloading".to_string();
                        st.available_version = Some(dl_ver.clone());
                        st.blocked_reason = None;
                        st.last_error = None;
                    });
                    match tauri::async_runtime::block_on(dl_update.download(|_, _| {}, || {})) {
                        Ok(bytes) => {
                            let wrote_marker = mark_restore_hidden_if_needed(&app);
                            manager.update_status(&app, |st| {
                                st.phase = "installing".to_string();
                                st.available_version = Some(dl_ver.clone());
                                st.blocked_reason = None;
                                st.last_error = None;
                            });
                            match dl_update.install(&bytes) {
                                Ok(()) => {
                                    #[cfg(not(target_os = "windows"))]
                                    app.restart();
                                }
                                Err(e) => {
                                    if wrote_marker {
                                        clear_restore_hidden_marker(&app);
                                    }
                                    manager.update_status(&app, |st| {
                                        st.phase = "error".to_string();
                                        st.last_error = Some(e.to_string());
                                    });
                                }
                            }
                        }
                        Err(e) => {
                            manager.update_status(&app, |st| {
                                st.phase = "error".to_string();
                                st.last_error = Some(e.to_string());
                            });
                        }
                    }
                }
                is_startup_pass = false;
                if manager.wait_or_wake(Duration::from_secs(IDLE_POLL_INTERVAL_SECS)) {
                    force_check = true;
                }
                continue;
            }

            // In notify_only or off mode, never auto-download or auto-install
            if mode != "auto" {
                is_startup_pass = false;
                if manager.wait_or_wake(Duration::from_secs(IDLE_POLL_INTERVAL_SECS)) {
                    force_check = true;
                }
                continue;
            }

            // Wait for explicit user confirmation when switching between Public and Developer channels
            if should_allow_channel_switch_install(env!("CARGO_PKG_VERSION"), &channel) {
                is_startup_pass = false;
                if manager.wait_or_wake(Duration::from_secs(IDLE_POLL_INTERVAL_SECS)) {
                    force_check = true;
                }
                continue;
            }

            let snap = collect_idle_safety_snapshot(&app, now_unix_secs());

            // Download pending update silently when safe (no game/exam/capture/sync active)
            if staged_update.is_none() {
                if let Some((ver, _)) = pending_update.as_ref() {
                    let dl_now = now_unix_secs();
                    if !should_skip_failed_version(
                        last_failed.as_ref(),
                        ver,
                        dl_now,
                        FAILED_VERSION_RETRY_COOLDOWN_SECS,
                    ) && is_safe_to_download(&snap)
                    {
                        if let Some((dl_ver, dl_update)) = pending_update.take() {
                            manager.update_status(&app, |st| {
                                st.phase = "downloading".to_string();
                                st.available_version = Some(dl_ver.clone());
                                st.blocked_reason = None;
                                st.last_error = None;
                            });

                            let dl_res = tauri::async_runtime::block_on(
                                dl_update.download(|_, _| {}, || {}),
                            );

                            match dl_res {
                                Ok(bytes) => {
                                    staged_update = Some(StagedUpdate {
                                        version: dl_ver.clone(),
                                        update: dl_update,
                                        bytes,
                                    });
                                    manager.update_status(&app, |st| {
                                        st.phase = "waiting_for_idle".to_string();
                                        st.available_version = Some(dl_ver);
                                        st.last_error = None;
                                    });
                                }
                                Err(e) => {
                                    let err_msg = e.to_string();
                                    last_failed = Some((dl_ver.clone(), now_unix_secs()));
                                    manager.update_status(&app, |st| {
                                        st.phase = "error".to_string();
                                        st.blocked_reason = None;
                                        st.last_error = Some(err_msg);
                                    });
                                }
                            }
                        }
                    } else if should_skip_failed_version(
                        last_failed.as_ref(),
                        ver,
                        dl_now,
                        FAILED_VERSION_RETRY_COOLDOWN_SECS,
                    ) {
                        manager.update_status(&app, |st| {
                            st.phase = "error".to_string();
                            st.blocked_reason = Some("更新失敗後の再試行待機中".to_string());
                        });
                    } else if let Err(reason) = evaluate_idle_for_update(&snap, 0) {
                        manager.update_status(&app, |st| {
                            st.phase = "waiting_for_idle".to_string();
                            st.available_version = Some(ver.clone());
                            st.blocked_reason = Some(reason.as_ja_label().to_string());
                        });
                    }
                }
            }

            // Apply staged update immediately when safety conditions pass
            if let Some(ref staged) = staged_update {
                let check_now = now_unix_secs();
                let required_app_grace = if is_startup_pass {
                    0
                } else {
                    APP_INTERACTION_GRACE_SECS
                };

                if should_skip_failed_version(
                    last_failed.as_ref(),
                    &staged.version,
                    check_now,
                    FAILED_VERSION_RETRY_COOLDOWN_SECS,
                ) {
                    manager.update_status(&app, |st| {
                        st.phase = "error".to_string();
                        st.blocked_reason = Some("更新失敗後の再試行待機中".to_string());
                    });
                } else {
                    let apply_snap = collect_idle_safety_snapshot(&app, check_now);
                    match evaluate_idle_for_update(&apply_snap, required_app_grace) {
                        Err(reason) => {
                            manager.update_status(&app, |st| {
                                st.phase = "waiting_for_idle".to_string();
                                st.available_version = Some(staged.version.clone());
                                st.blocked_reason = Some(reason.as_ja_label().to_string());
                            });
                        }
                        Ok(()) => {
                            // Defense-in-depth re-check right before triggering silent install
                            let recheck_snap =
                                collect_idle_safety_snapshot(&app, now_unix_secs());
                            match evaluate_idle_for_update(&recheck_snap, required_app_grace) {
                                Err(reason) => {
                                    manager.update_status(&app, |st| {
                                        st.phase = "waiting_for_idle".to_string();
                                        st.available_version = Some(staged.version.clone());
                                        st.blocked_reason = Some(reason.as_ja_label().to_string());
                                    });
                                }
                                Ok(()) => {
                                    let Some(staged) = staged_update.take() else {
                                        return;
                                    };
                                    let wrote_marker = mark_restore_hidden_if_needed(&app);
                                    manager.update_status(&app, |st| {
                                        st.phase = "installing".to_string();
                                        st.available_version = Some(staged.version.clone());
                                        st.blocked_reason = None;
                                        st.last_error = None;
                                    });

                                    match staged.update.install(&staged.bytes) {
                                        Ok(()) => {
                                            #[cfg(not(target_os = "windows"))]
                                            app.restart();
                                        }
                                        Err(e) => {
                                            if wrote_marker {
                                                clear_restore_hidden_marker(&app);
                                            }
                                            let err_msg = e.to_string();
                                            last_failed =
                                                Some((staged.version.clone(), now_unix_secs()));
                                            manager.update_status(&app, |st| {
                                                st.phase = "error".to_string();
                                                st.blocked_reason = None;
                                                st.last_error = Some(err_msg);
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            is_startup_pass = false;

            if manager.wait_or_wake(Duration::from_secs(IDLE_POLL_INTERVAL_SECS)) {
                force_check = true;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle_happy_snapshot() -> IdleSafetySnapshot {
        IdleSafetySnapshot {
            work_is_idle: true,
            session_recorder_active: false,
            pending_queue_count: 0,
            academy_exam_active: false,
            native_capture_active: false,
            game_audio_active: false,
            earth_sync_active: false,
            game_process_running: false,
            seconds_since_last_telemetry: None,
            fullscreen_or_busy: false,
            window_visible: true,
            app_idle_secs: APP_INTERACTION_GRACE_SECS,
        }
    }

    #[test]
    fn startup_check_has_no_delay_and_allows_immediate_update() {
        assert_eq!(INITIAL_CHECK_DELAY_SECS, 0);

        let mut snap = idle_happy_snapshot();
        snap.app_idle_secs = 0;
        // On startup pass (required_app_idle_secs == 0), update applies immediately
        assert_eq!(evaluate_idle_for_update(&snap, 0), Ok(()));
    }

    #[test]
    fn evaluate_idle_allows_when_all_guards_clear_without_os_idle_wait() {
        let snap = idle_happy_snapshot();
        assert_eq!(
            evaluate_idle_for_update(&snap, APP_INTERACTION_GRACE_SECS),
            Ok(())
        );

        let mut snap_old_tel = idle_happy_snapshot();
        snap_old_tel.seconds_since_last_telemetry = Some(TELEMETRY_ACTIVE_GRACE_SECS);
        assert_eq!(
            evaluate_idle_for_update(&snap_old_tel, APP_INTERACTION_GRACE_SECS),
            Ok(())
        );

        // Hidden window (tray minimized) bypasses app interaction grace
        let mut snap_hidden = idle_happy_snapshot();
        snap_hidden.window_visible = false;
        snap_hidden.app_idle_secs = 0;
        assert_eq!(
            evaluate_idle_for_update(&snap_hidden, APP_INTERACTION_GRACE_SECS),
            Ok(())
        );
    }

    #[test]
    fn evaluate_idle_blocks_every_safety_reason_and_boundaries() {
        let mut s = idle_happy_snapshot();
        s.work_is_idle = false;
        assert_eq!(
            evaluate_idle_for_update(&s, APP_INTERACTION_GRACE_SECS),
            Err(IdleBlockReason::WorkActive)
        );

        let mut s = idle_happy_snapshot();
        s.session_recorder_active = true;
        assert_eq!(
            evaluate_idle_for_update(&s, APP_INTERACTION_GRACE_SECS),
            Err(IdleBlockReason::SessionRecording)
        );

        let mut s = idle_happy_snapshot();
        s.pending_queue_count = 1;
        assert_eq!(
            evaluate_idle_for_update(&s, APP_INTERACTION_GRACE_SECS),
            Err(IdleBlockReason::PendingQueueNotEmpty)
        );

        let mut s = idle_happy_snapshot();
        s.academy_exam_active = true;
        assert_eq!(
            evaluate_idle_for_update(&s, APP_INTERACTION_GRACE_SECS),
            Err(IdleBlockReason::AcademyExamActive)
        );

        let mut s = idle_happy_snapshot();
        s.native_capture_active = true;
        assert_eq!(
            evaluate_idle_for_update(&s, APP_INTERACTION_GRACE_SECS),
            Err(IdleBlockReason::NativeCaptureActive)
        );

        let mut s = idle_happy_snapshot();
        s.game_audio_active = true;
        assert_eq!(
            evaluate_idle_for_update(&s, APP_INTERACTION_GRACE_SECS),
            Err(IdleBlockReason::GameAudioActive)
        );

        let mut s = idle_happy_snapshot();
        s.earth_sync_active = true;
        assert_eq!(
            evaluate_idle_for_update(&s, APP_INTERACTION_GRACE_SECS),
            Err(IdleBlockReason::EarthSyncActive)
        );

        let mut s = idle_happy_snapshot();
        s.game_process_running = true;
        assert_eq!(
            evaluate_idle_for_update(&s, APP_INTERACTION_GRACE_SECS),
            Err(IdleBlockReason::GameProcessRunning)
        );

        let mut s = idle_happy_snapshot();
        s.seconds_since_last_telemetry = Some(59);
        assert_eq!(
            evaluate_idle_for_update(&s, APP_INTERACTION_GRACE_SECS),
            Err(IdleBlockReason::TelemetryRecent)
        );

        let mut s = idle_happy_snapshot();
        s.fullscreen_or_busy = true;
        assert_eq!(
            evaluate_idle_for_update(&s, APP_INTERACTION_GRACE_SECS),
            Err(IdleBlockReason::FullscreenOrBusy)
        );

        let mut s = idle_happy_snapshot();
        s.window_visible = true;
        s.app_idle_secs = APP_INTERACTION_GRACE_SECS - 1;
        assert_eq!(
            evaluate_idle_for_update(&s, APP_INTERACTION_GRACE_SECS),
            Err(IdleBlockReason::AppIdleTooShort {
                elapsed: APP_INTERACTION_GRACE_SECS - 1,
                required: APP_INTERACTION_GRACE_SECS
            })
        );
    }

    #[test]
    fn new_manager_starts_without_artificial_activity_block() {
        let mgr = AutoUpdaterManager::new("0.1.51".to_string(), true);
        let now = now_unix_secs();
        assert_eq!(mgr.app_idle_secs(now), u64::MAX);

        mgr.record_user_activity();
        assert!(mgr.app_idle_secs(now_unix_secs()) <= 2);
    }

    #[test]
    fn wake_signal_wakes_immediately_when_requested() {
        let mgr = AutoUpdaterManager::new("0.1.51".to_string(), true);
        mgr.request_immediate_check();
        assert!(mgr.wait_or_wake(Duration::from_secs(5)));
        assert!(!mgr.wait_or_wake(Duration::from_millis(10)));
    }

    #[test]
    fn is_safe_to_download_checks_active_workloads() {
        assert!(is_safe_to_download(&idle_happy_snapshot()));

        // WorkActive or recent app click should NOT block silent download
        let mut s = idle_happy_snapshot();
        s.work_is_idle = false;
        s.app_idle_secs = 0;
        assert!(is_safe_to_download(&s));

        let mut s = idle_happy_snapshot();
        s.seconds_since_last_telemetry = Some(60);
        assert!(is_safe_to_download(&s));

        let mut s = idle_happy_snapshot();
        s.academy_exam_active = true;
        assert!(!is_safe_to_download(&s));

        let mut s = idle_happy_snapshot();
        s.native_capture_active = true;
        assert!(!is_safe_to_download(&s));

        let mut s = idle_happy_snapshot();
        s.game_audio_active = true;
        assert!(!is_safe_to_download(&s));

        let mut s = idle_happy_snapshot();
        s.earth_sync_active = true;
        assert!(!is_safe_to_download(&s));

        let mut s = idle_happy_snapshot();
        s.game_process_running = true;
        assert!(!is_safe_to_download(&s));

        let mut s = idle_happy_snapshot();
        s.fullscreen_or_busy = true;
        assert!(!is_safe_to_download(&s));

        let mut s = idle_happy_snapshot();
        s.seconds_since_last_telemetry = Some(59);
        assert!(!is_safe_to_download(&s));
    }

    #[test]
    fn quns_state_busy_classification_only_blocks_fullscreen_and_presentation() {
        // Allowed
        assert!(!is_quns_state_busy(1)); // QUNS_NOT_PRESENT
        assert!(!is_quns_state_busy(2)); // QUNS_BUSY (avoid false positives)
        assert!(!is_quns_state_busy(5)); // QUNS_ACCEPTS_NOTIFICATIONS
        assert!(!is_quns_state_busy(6)); // QUNS_QUIET_TIME
        assert!(!is_quns_state_busy(7)); // QUNS_APP (UWP app foreground)
        assert!(!is_quns_state_busy(0));
        assert!(!is_quns_state_busy(99));

        // Blocked
        assert!(is_quns_state_busy(3)); // QUNS_RUNNING_D3D_FULL_SCREEN
        assert!(is_quns_state_busy(4)); // QUNS_PRESENTATION_MODE
    }

    #[test]
    fn failed_version_cooldown_behavior() {
        let failed = ("0.1.48".to_string(), 1000);
        assert!(should_skip_failed_version(Some(&failed), "0.1.48", 1000, 3600));
        assert!(should_skip_failed_version(Some(&failed), "0.1.48", 4599, 3600));
        assert!(!should_skip_failed_version(Some(&failed), "0.1.48", 4600, 3600));
        assert!(!should_skip_failed_version(Some(&failed), "0.1.49", 1000, 3600));
        assert!(!should_skip_failed_version(None, "0.1.48", 1000, 3600));
    }

    #[test]
    fn restore_hidden_marker_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "enjoy_auto_updater_test_{}_{}",
            std::process::id(),
            now_unix_secs()
        ));
        let marker = dir.join(RESTORE_HIDDEN_MARKER_FILE);

        assert!(!consume_marker_at(&marker));
        assert!(write_marker_at(&marker));
        assert!(marker.exists());
        assert!(consume_marker_at(&marker));
        assert!(!marker.exists());
        assert!(!consume_marker_at(&marker));

        assert!(write_marker_at(&marker));
        clear_marker_at(&marker);
        assert!(!marker.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn channel_endpoints_and_switch_detection() {
        assert_eq!(
            build_updater_endpoint("public"),
            "https://portal.truckers.jp/api/desktop/updater?channel=public"
        );
        assert_eq!(
            build_updater_endpoint("dev"),
            "https://portal.truckers.jp/api/desktop/updater?channel=dev"
        );
        assert_eq!(
            build_updater_endpoint("unknown"),
            "https://portal.truckers.jp/api/desktop/updater?channel=public"
        );
        assert!(should_allow_channel_switch_install("0.1.73", "dev"));
        assert!(should_allow_channel_switch_install("0.1.74-dev.2", "public"));
        assert!(!should_allow_channel_switch_install("0.1.73", "public"));
        assert!(!should_allow_channel_switch_install("0.1.74-dev.2", "dev"));
    }
}
