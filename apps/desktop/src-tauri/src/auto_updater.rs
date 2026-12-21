use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::earth_sync;
use crate::game_audio;
use crate::native_capture;
use crate::telemetry::{now_unix_secs, WorkStatus};
use crate::AppState;

pub const INITIAL_CHECK_DELAY_SECS: u64 = 20;
pub const CHECK_INTERVAL_SECS: u64 = 15 * 60;
pub const IDLE_POLL_INTERVAL_SECS: u64 = 15;
pub const REQUIRED_OS_IDLE_SECS: u64 = 5 * 60;
pub const REQUIRED_APP_IDLE_SECS: u64 = 5 * 60;
pub const TELEMETRY_ACTIVE_GRACE_SECS: u64 = 60;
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
    pub os_idle_secs: Option<u64>,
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
    OsIdleUnavailable,
    OsIdleTooShort { elapsed: u64, required: u64 },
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
            IdleBlockReason::FullscreenOrBusy => "フルスクリーンまたは応答不可のため待機",
            IdleBlockReason::OsIdleUnavailable => "PC無操作時間を取得できないため待機",
            IdleBlockReason::OsIdleTooShort { .. } => "PC操作中のため待機",
            IdleBlockReason::AppIdleTooShort { .. } => "アプリ操作中のため待機",
        }
    }
}

pub fn evaluate_idle_for_update(
    snap: &IdleSafetySnapshot,
    required_os_idle_secs: u64,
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
    let os_idle = snap
        .os_idle_secs
        .ok_or(IdleBlockReason::OsIdleUnavailable)?;
    if os_idle < required_os_idle_secs {
        return Err(IdleBlockReason::OsIdleTooShort {
            elapsed: os_idle,
            required: required_os_idle_secs,
        });
    }
    if snap.app_idle_secs < required_app_idle_secs {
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
/// 1 = QUNS_NOT_PRESENT, 5 = QUNS_ACCEPTS_NOTIFICATIONS, 6 = QUNS_QUIET_TIME のみアイドル扱い。
/// 2 (QUNS_BUSY), 3 (QUNS_RUNNING_D3D_FULL_SCREEN), 4 (QUNS_PRESENTATION_MODE), 7 (QUNS_APP)
/// および未知の値は安全側で busy とみなす。
pub fn is_quns_state_busy(state: i32) -> bool {
    !matches!(state, 1 | 5 | 6)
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
pub fn get_os_idle_secs() -> Option<u64> {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut lii = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    let ok = unsafe { GetLastInputInfo(&mut lii) };
    if ok.as_bool() {
        let now_ms = unsafe { GetTickCount() };
        let elapsed_ms = now_ms.wrapping_sub(lii.dwTime);
        Some((elapsed_ms as u64) / 1000)
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
pub fn get_os_idle_secs() -> Option<u64> {
    None
}

#[cfg(target_os = "windows")]
pub fn is_os_fullscreen_or_busy() -> bool {
    use windows::Win32::UI::Shell::SHQueryUserNotificationState;

    match unsafe { SHQueryUserNotificationState() } {
        Ok(state) => is_quns_state_busy(state.0),
        Err(_) => true,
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
    status: Mutex<AutoUpdaterStatus>,
}

impl AutoUpdaterManager {
    pub fn new(current_version: String, enabled: bool) -> Self {
        let now = now_unix_secs();
        Self {
            last_app_activity_unix: AtomicU64::new(now),
            loop_started: AtomicBool::new(false),
            status: Mutex::new(AutoUpdaterStatus {
                enabled,
                phase: if enabled {
                    "idle".to_string()
                } else {
                    "disabled".to_string()
                },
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
        now_secs.saturating_sub(last)
    }

    pub fn snapshot_status(&self) -> AutoUpdaterStatus {
        self.status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| AutoUpdaterStatus {
                enabled: false,
                phase: "error".to_string(),
                current_version: env!("CARGO_PKG_VERSION").to_string(),
                available_version: None,
                last_checked_unix: None,
                blocked_reason: None,
                last_error: Some("updater status lock poisoned".to_string()),
            })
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

    let (work_is_idle, pending_queue_count) = app_state
        .work_state
        .lock()
        .map(|ws| (ws.status == WorkStatus::Idle, ws.pending_queue_count))
        .unwrap_or((false, usize::MAX));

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
    let os_idle_secs = get_os_idle_secs();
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
        os_idle_secs,
        app_idle_secs,
    }
}

#[cfg(not(feature = "store"))]
pub fn spawn_auto_updater_loop(app: AppHandle) {
    use std::thread;
    use std::time::{Duration, Instant};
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
        thread::sleep(Duration::from_secs(INITIAL_CHECK_DELAY_SECS));

        let mut last_check_instant: Option<Instant> = None;
        let mut pending_update: Option<(String, Update)> = None;
        let mut staged_update: Option<StagedUpdate> = None;
        let mut last_failed: Option<(String, u64)> = None;

        loop {
            let now_secs = now_unix_secs();
            let manager = app.state::<AutoUpdaterManager>();

            let should_check = last_check_instant
                .map(|t| t.elapsed() >= Duration::from_secs(CHECK_INTERVAL_SECS))
                .unwrap_or(true);

            if should_check {
                last_check_instant = Some(Instant::now());
                let check_res = tauri::async_runtime::block_on(async {
                    let updater = app.updater()?;
                    updater.check().await
                });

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
                            st.last_checked_unix = Some(now_secs);
                            st.available_version = Some(new_ver);
                            st.last_error = None;
                            if st.phase == "idle" || st.phase == "error" {
                                st.phase = "waiting_for_idle".to_string();
                            }
                        });
                    }
                    Ok(None) => {
                        pending_update = None;
                        staged_update = None;
                        manager.update_status(&app, |st| {
                            st.last_checked_unix = Some(now_secs);
                            st.available_version = None;
                            st.blocked_reason = None;
                            st.last_error = None;
                            st.phase = "idle".to_string();
                        });
                    }
                    Err(e) => {
                        let err_msg = e.to_string();
                        manager.update_status(&app, |st| {
                            st.last_checked_unix = Some(now_secs);
                            st.last_error = Some(err_msg);
                            if pending_update.is_none() && staged_update.is_none() {
                                st.phase = "error".to_string();
                            }
                        });
                    }
                }
            }

            let snap = collect_idle_safety_snapshot(&app, now_secs);

            // Download pending update silently when safe (no game/exam/capture/sync active)
            if staged_update.is_none() {
                if let Some((ver, _)) = pending_update.as_ref() {
                    if !should_skip_failed_version(
                        last_failed.as_ref(),
                        ver,
                        now_secs,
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
                        now_secs,
                        FAILED_VERSION_RETRY_COOLDOWN_SECS,
                    ) {
                        manager.update_status(&app, |st| {
                            st.phase = "error".to_string();
                            st.blocked_reason = Some("更新失敗後の再試行待機中".to_string());
                        });
                    }
                }
            }

            // Apply staged update only when full OS + app idle safety conditions pass
            if let Some(ref staged) = staged_update {
                let check_now = now_unix_secs();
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
                    match evaluate_idle_for_update(
                        &snap,
                        REQUIRED_OS_IDLE_SECS,
                        REQUIRED_APP_IDLE_SECS,
                    ) {
                        Err(reason) => {
                            manager.update_status(&app, |st| {
                                st.phase = "waiting_for_idle".to_string();
                                st.available_version = Some(staged.version.clone());
                                st.blocked_reason = Some(reason.as_ja_label().to_string());
                            });
                        }
                        Ok(()) => {
                            // Defense-in-depth re-check right before triggering silent install
                            let recheck_snap = collect_idle_safety_snapshot(&app, now_unix_secs());
                            match evaluate_idle_for_update(
                                &recheck_snap,
                                REQUIRED_OS_IDLE_SECS,
                                REQUIRED_APP_IDLE_SECS,
                            ) {
                                Err(reason) => {
                                    manager.update_status(&app, |st| {
                                        st.phase = "waiting_for_idle".to_string();
                                        st.available_version = Some(staged.version.clone());
                                        st.blocked_reason = Some(reason.as_ja_label().to_string());
                                    });
                                }
                                Ok(()) => {
                                    let staged = staged_update.take().unwrap();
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

            thread::sleep(Duration::from_secs(IDLE_POLL_INTERVAL_SECS));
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
            os_idle_secs: Some(REQUIRED_OS_IDLE_SECS),
            app_idle_secs: REQUIRED_APP_IDLE_SECS,
        }
    }

    #[test]
    fn evaluate_idle_allows_when_all_guards_clear() {
        let snap = idle_happy_snapshot();
        assert_eq!(
            evaluate_idle_for_update(&snap, REQUIRED_OS_IDLE_SECS, REQUIRED_APP_IDLE_SECS),
            Ok(())
        );

        let mut snap_old_tel = idle_happy_snapshot();
        snap_old_tel.seconds_since_last_telemetry = Some(TELEMETRY_ACTIVE_GRACE_SECS);
        assert_eq!(
            evaluate_idle_for_update(
                &snap_old_tel,
                REQUIRED_OS_IDLE_SECS,
                REQUIRED_APP_IDLE_SECS
            ),
            Ok(())
        );
    }

    #[test]
    fn evaluate_idle_blocks_every_reason_and_boundaries() {
        let mut s = idle_happy_snapshot();
        s.work_is_idle = false;
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::WorkActive)
        );

        let mut s = idle_happy_snapshot();
        s.session_recorder_active = true;
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::SessionRecording)
        );

        let mut s = idle_happy_snapshot();
        s.pending_queue_count = 1;
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::PendingQueueNotEmpty)
        );

        let mut s = idle_happy_snapshot();
        s.academy_exam_active = true;
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::AcademyExamActive)
        );

        let mut s = idle_happy_snapshot();
        s.native_capture_active = true;
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::NativeCaptureActive)
        );

        let mut s = idle_happy_snapshot();
        s.game_audio_active = true;
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::GameAudioActive)
        );

        let mut s = idle_happy_snapshot();
        s.earth_sync_active = true;
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::EarthSyncActive)
        );

        let mut s = idle_happy_snapshot();
        s.game_process_running = true;
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::GameProcessRunning)
        );

        let mut s = idle_happy_snapshot();
        s.seconds_since_last_telemetry = Some(59);
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::TelemetryRecent)
        );

        let mut s = idle_happy_snapshot();
        s.fullscreen_or_busy = true;
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::FullscreenOrBusy)
        );

        let mut s = idle_happy_snapshot();
        s.os_idle_secs = None;
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::OsIdleUnavailable)
        );

        let mut s = idle_happy_snapshot();
        s.os_idle_secs = Some(299);
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::OsIdleTooShort {
                elapsed: 299,
                required: 300
            })
        );

        let mut s = idle_happy_snapshot();
        s.app_idle_secs = 299;
        assert_eq!(
            evaluate_idle_for_update(&s, 300, 300),
            Err(IdleBlockReason::AppIdleTooShort {
                elapsed: 299,
                required: 300
            })
        );
    }

    #[test]
    fn is_safe_to_download_checks_active_workloads() {
        assert!(is_safe_to_download(&idle_happy_snapshot()));

        // WorkActive or OS idle short should NOT block silent download
        let mut s = idle_happy_snapshot();
        s.work_is_idle = false;
        s.os_idle_secs = Some(0);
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
    fn quns_state_busy_classification() {
        // Allowed (idle-safe)
        assert!(!is_quns_state_busy(1)); // QUNS_NOT_PRESENT
        assert!(!is_quns_state_busy(5)); // QUNS_ACCEPTS_NOTIFICATIONS
        assert!(!is_quns_state_busy(6)); // QUNS_QUIET_TIME

        // Busy
        assert!(is_quns_state_busy(2)); // QUNS_BUSY
        assert!(is_quns_state_busy(3)); // QUNS_RUNNING_D3D_FULL_SCREEN
        assert!(is_quns_state_busy(4)); // QUNS_PRESENTATION_MODE
        assert!(is_quns_state_busy(7)); // QUNS_APP

        // Unknown -> conservatively busy
        assert!(is_quns_state_busy(0));
        assert!(is_quns_state_busy(99));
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
}
