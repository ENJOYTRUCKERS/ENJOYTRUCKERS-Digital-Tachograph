use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Position, Size, WebviewWindow};

use crate::telemetry::{
    read_app_config, write_app_config, InCabConfig, InCabProfile, WindowBounds, WindowDisplayConfig,
};

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OverlayState {
    pub enabled: bool,
    pub click_through: bool,
    pub always_on_top: bool,
    pub opacity: f64,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self {
            enabled: false,
            click_through: false,
            always_on_top: false,
            opacity: 0.92,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct InCabRuntimeState {
    pub visible: bool,
    pub placement_mode: bool,
}

impl Default for InCabRuntimeState {
    fn default() -> Self {
        Self {
            visible: true,
            placement_mode: false,
        }
    }
}

pub struct OverlayManager {
    pub state: Arc<Mutex<OverlayState>>,
    pub in_cab_config: Arc<Mutex<InCabConfig>>,
    pub in_cab_runtime: Arc<Mutex<InCabRuntimeState>>,
    pub pre_in_cab_bounds: Arc<Mutex<Option<WindowBounds>>>,
}

impl Default for OverlayManager {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(OverlayState::default())),
            in_cab_config: Arc::new(Mutex::new(InCabConfig::default())),
            in_cab_runtime: Arc::new(Mutex::new(InCabRuntimeState::default())),
            pre_in_cab_bounds: Arc::new(Mutex::new(None)),
        }
    }
}

pub fn compute_in_cab_click_through(visible: bool, placement_mode: bool) -> bool {
    !visible || !placement_mode
}

pub fn is_allowed_hotkey_process_name(exe_name: &str) -> bool {
    let lower = exe_name.trim().to_ascii_lowercase();
    lower == "eurotrucks2.exe" || lower == "amtrucks.exe"
}

pub fn should_trigger_overlay_hotkey(
    context_active: bool,
    pressed_now: bool,
    prev_pressed: bool,
) -> bool {
    context_active && pressed_now && !prev_pressed
}

pub fn set_windows_no_activate(window: &WebviewWindow, no_activate: bool) {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "user32")]
        extern "system" {
            fn GetWindowLongPtrW(hwnd: isize, nIndex: i32) -> isize;
            fn SetWindowLongPtrW(hwnd: isize, nIndex: i32, dwNewLong: isize) -> isize;
            fn SetWindowPos(
                hwnd: isize,
                hWndInsertAfter: isize,
                x: i32,
                y: i32,
                cx: i32,
                cy: i32,
                uFlags: u32,
            ) -> i32;
        }
        const GWL_EXSTYLE: i32 = -20;
        const WS_EX_NOACTIVATE: isize = 0x0800_0000;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOZORDER: u32 = 0x0004;
        const SWP_FRAMECHANGED: u32 = 0x0020;

        if let Ok(hwnd_raw) = window.hwnd() {
            let hwnd = hwnd_raw.0 as isize;
            unsafe {
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let next_ex = if no_activate {
                    ex | WS_EX_NOACTIVATE
                } else {
                    ex & !WS_EX_NOACTIVATE
                };
                if next_ex != ex {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex);
                    SetWindowPos(
                        hwnd,
                        0,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
                    );
                }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, no_activate);
    }
}

pub fn enforce_windows_topmost(window: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "user32")]
        extern "system" {
            fn SetWindowPos(
                hwnd: isize,
                hWndInsertAfter: isize,
                x: i32,
                y: i32,
                cx: i32,
                cy: i32,
                uFlags: u32,
            ) -> i32;
        }
        const HWND_TOPMOST: isize = -1;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOACTIVATE: u32 = 0x0010;

        if let Ok(hwnd_raw) = window.hwnd() {
            let hwnd = hwnd_raw.0 as isize;
            unsafe {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub vk: i32,
}

pub fn parse_hotkey(spec: &str) -> Option<ParsedHotkey> {
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") || trimmed == "無効" {
        return None;
    }

    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut vk: Option<i32> = None;

    for raw in trimmed.split('+') {
        let token = raw.trim().to_ascii_uppercase();
        if token.is_empty() {
            continue;
        }
        match token.as_str() {
            "CTRL" | "CONTROL" => ctrl = true,
            "ALT" | "MENU" => alt = true,
            "SHIFT" => shift = true,
            "F1" => vk = Some(0x70),
            "F2" => vk = Some(0x71),
            "F3" => vk = Some(0x72),
            "F4" => vk = Some(0x73),
            "F5" => vk = Some(0x74),
            "F6" => vk = Some(0x75),
            "F7" => vk = Some(0x76),
            "F8" => vk = Some(0x77),
            "F9" => vk = Some(0x78),
            "F10" => vk = Some(0x79),
            "F11" => vk = Some(0x7A),
            "F12" => vk = Some(0x7B),
            s if s.len() == 1 => {
                let b = s.as_bytes()[0];
                if b.is_ascii_digit() || b.is_ascii_uppercase() {
                    vk = Some(b as i32);
                } else {
                    return None;
                }
            }
            _ => return None,
        }
    }

    vk.map(|code| ParsedHotkey {
        ctrl,
        alt,
        shift,
        vk: code,
    })
}

pub fn compute_toggled_overlay_mode(current: &OverlayState) -> OverlayState {
    if current.enabled {
        OverlayState {
            enabled: false,
            click_through: false,
            always_on_top: false,
            opacity: current.opacity,
        }
    } else {
        OverlayState {
            enabled: true,
            click_through: false,
            always_on_top: true,
            opacity: current.opacity.clamp(0.25, 1.0),
        }
    }
}

pub fn compute_toggled_click_through(current: &OverlayState) -> OverlayState {
    let mut next = current.clone();
    if !next.enabled {
        next.enabled = true;
        next.always_on_top = true;
        next.click_through = true;
    } else {
        next.click_through = !next.click_through;
    }
    next
}

pub fn restore_windows_decorations(window: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "user32")]
        extern "system" {
            fn GetWindowLongPtrW(hwnd: isize, nIndex: i32) -> isize;
            fn SetWindowLongPtrW(hwnd: isize, nIndex: i32, dwNewLong: isize) -> isize;
            fn SetWindowPos(
                hwnd: isize,
                hWndInsertAfter: isize,
                x: i32,
                y: i32,
                cx: i32,
                cy: i32,
                uFlags: u32,
            ) -> i32;
            fn RedrawWindow(
                hwnd: isize,
                lprcUpdate: *const std::ffi::c_void,
                hrgnUpdate: isize,
                flags: u32,
            ) -> i32;
        }

        const GWL_STYLE: i32 = -16;
        const WS_CAPTION: isize = 0x00C0_0000;
        const WS_SYSMENU: isize = 0x0008_0000;
        const WS_THICKFRAME: isize = 0x0004_0000;
        const WS_MINIMIZEBOX: isize = 0x0002_0000;
        const WS_MAXIMIZEBOX: isize = 0x0001_0000;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOZORDER: u32 = 0x0004;
        const SWP_FRAMECHANGED: u32 = 0x0020;
        const RDW_INVALIDATE: u32 = 0x0001;
        const RDW_UPDATENOW: u32 = 0x0100;
        const RDW_FRAME: u32 = 0x0400;

        if let Ok(hwnd_raw) = window.hwnd() {
            let hwnd = hwnd_raw.0 as isize;
            unsafe {
                let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                let restored = style
                    | WS_CAPTION
                    | WS_SYSMENU
                    | WS_THICKFRAME
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX;
                if restored != style {
                    SetWindowLongPtrW(hwnd, GWL_STYLE, restored);
                }
                SetWindowPos(
                    hwnd,
                    0,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
                );
                // Force DWM non-client frame repaint without mutating window size.
                // Calling window.set_size() here races with tao's async set_decorations()
                // and can progressively grow the window by frame border dimensions.
                RedrawWindow(
                    hwnd,
                    std::ptr::null(),
                    0,
                    RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW,
                );
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
    }
}

pub fn apply_overlay_to_window(app: &AppHandle, next: &OverlayState) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;

    let wcfg = app
        .state::<crate::window_mode::WindowModeManager>()
        .config
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();

    if next.enabled {
        window
            .set_decorations(false)
            .map_err(|e| format!("Failed to set decorations: {}", e))?;
        let _ = window.set_shadow(false);
        window
            .set_always_on_top(next.always_on_top || wcfg.always_on_top)
            .map_err(|e| format!("Failed to set always_on_top: {}", e))?;
        window
            .set_ignore_cursor_events(next.click_through)
            .map_err(|e| format!("Failed to set ignore_cursor_events: {}", e))?;
        set_windows_no_activate(&window, next.click_through);
        if next.always_on_top || wcfg.always_on_top {
            enforce_windows_topmost(&window);
        }
    } else {
        set_windows_no_activate(&window, false);
        window
            .set_ignore_cursor_events(false)
            .map_err(|e| format!("Failed to reset cursor events: {}", e))?;
        window
            .set_always_on_top(wcfg.always_on_top)
            .map_err(|e| format!("Failed to reset always_on_top: {}", e))?;
        let want_decorations = !wcfg.borderless_fixed && !wcfg.always_fullscreen;
        window
            .set_decorations(want_decorations)
            .map_err(|e| format!("Failed to restore decorations: {}", e))?;
        if want_decorations {
            restore_windows_decorations(&window);
            let _ = window.set_shadow(true);
        } else {
            let _ = window.set_shadow(false);
        }
    }

    let _ = app.emit("overlay_state_changed", next);
    Ok(())
}

pub fn toggle_overlay_mode_internal(app: &AppHandle) -> Result<OverlayState, String> {
    let ov_mgr = app.state::<OverlayManager>();
    let next = {
        let mut guard = ov_mgr.state.lock().map_err(|e| e.to_string())?;
        let toggled = compute_toggled_overlay_mode(&guard);
        *guard = toggled.clone();
        toggled
    };
    if !next.enabled {
        if let Ok(mut rt) = ov_mgr.in_cab_runtime.lock() {
            rt.placement_mode = false;
            rt.visible = true;
            let _ = app.emit("in_cab_runtime_changed", rt.clone());
        }
    }
    apply_overlay_to_window(app, &next)?;
    Ok(next)
}

pub fn toggle_click_through_internal(app: &AppHandle) -> Result<OverlayState, String> {
    let ov_mgr = app.state::<OverlayManager>();
    let next = {
        let mut guard = ov_mgr.state.lock().map_err(|e| e.to_string())?;
        let toggled = compute_toggled_click_through(&guard);
        *guard = toggled.clone();
        toggled
    };
    apply_overlay_to_window(app, &next)?;
    Ok(next)
}

pub fn reset_window_to_normal_internal(app: &AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;

    let ov_mgr = app.state::<OverlayManager>();
    let next_ov = {
        let mut guard = ov_mgr.state.lock().map_err(|e| e.to_string())?;
        guard.enabled = false;
        guard.click_through = false;
        guard.always_on_top = false;
        guard.clone()
    };

    let next_rt = {
        let mut guard = ov_mgr.in_cab_runtime.lock().map_err(|e| e.to_string())?;
        guard.visible = true;
        guard.placement_mode = false;
        guard.clone()
    };

    let mut cfg = read_app_config(app);
    cfg.in_cab.enabled = false;
    let next_in_cab = cfg.in_cab.clone();
    if let Ok(mut guard) = ov_mgr.in_cab_config.lock() {
        *guard = next_in_cab.clone();
    }

    let next_wcfg = WindowDisplayConfig {
        target_monitor_name: None,
        always_fullscreen: false,
        window_locked: false,
        borderless_fixed: false,
        always_on_top: false,
        saved_bounds: None,
        layout_presets: cfg.window_display.layout_presets.clone(),
    };
    cfg.window_display = next_wcfg.clone();
    let _ = write_app_config(app, &cfg);

    let wmgr = app.state::<crate::window_mode::WindowModeManager>();
    wmgr.restoring.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut guard) = wmgr.config.lock() {
        *guard = next_wcfg.clone();
    }

    let _ = window.set_ignore_cursor_events(false);
    let _ = window.set_fullscreen(false);
    let _ = window.set_always_on_top(false);
    let _ = window.set_resizable(true);
    let _ = window.set_decorations(true);
    restore_windows_decorations(&window);
    let _ = window.set_shadow(true);
    let _ = window.set_size(Size::Physical(PhysicalSize::new(800, 480)));

    if let Ok(Some(primary)) = window.primary_monitor() {
        let mp = *primary.position();
        let ms = *primary.size();
        let cx = mp.x + ((ms.width as i32 - 800) / 2).max(0);
        let cy = mp.y + ((ms.height as i32 - 480) / 2).max(0);
        let _ = window.set_position(Position::Physical(PhysicalPosition::new(cx, cy)));
    }
    let _ = window.show();
    let _ = window.set_focus();
    wmgr.restoring.store(false, std::sync::atomic::Ordering::SeqCst);

    let _ = app.emit("overlay_state_changed", &next_ov);
    let _ = app.emit("window_display_changed", &next_wcfg);
    let _ = app.emit("in_cab_config_changed", &next_in_cab);
    let _ = app.emit("in_cab_runtime_changed", &next_rt);
    let _ = app.emit("window_shown", ());
    Ok(())
}

#[tauri::command]
pub fn get_overlay_state(mgr: tauri::State<OverlayManager>) -> OverlayState {
    mgr.state.lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn overlay_window_props_changed(prev: &OverlayState, next: &OverlayState) -> bool {
    prev.enabled != next.enabled
        || prev.click_through != next.click_through
        || prev.always_on_top != next.always_on_top
}

pub fn apply_opacity_update(current: &mut OverlayState, opacity: f64) {
    current.opacity = opacity.clamp(0.25, 1.0);
}

#[tauri::command]
pub fn set_overlay_opacity(
    app: AppHandle,
    mgr: tauri::State<OverlayManager>,
    opacity: f64,
) -> Result<OverlayState, String> {
    let next = {
        let mut guard = mgr.state.lock().map_err(|e| e.to_string())?;
        apply_opacity_update(&mut guard, opacity);
        guard.clone()
    };
    let mut cfg = read_app_config(&app);
    cfg.overlay_opacity = next.opacity;
    let _ = write_app_config(&app, &cfg);
    let _ = app.emit("overlay_state_changed", &next);
    Ok(next)
}

#[tauri::command]
pub fn set_overlay_mode(
    app: AppHandle,
    mgr: tauri::State<OverlayManager>,
    enabled: bool,
    click_through: bool,
    always_on_top: bool,
    opacity: f64,
) -> Result<OverlayState, String> {
    let (prev, next) = {
        let mut guard = mgr.state.lock().map_err(|e| e.to_string())?;
        let prev = guard.clone();
        guard.enabled = enabled;
        guard.click_through = if enabled { click_through } else { false };
        guard.always_on_top = if enabled { always_on_top } else { false };
        guard.opacity = opacity.clamp(0.25, 1.0);
        (prev, guard.clone())
    };
    let mut cfg = read_app_config(&app);
    cfg.overlay_opacity = next.opacity;
    let _ = write_app_config(&app, &cfg);
    if overlay_window_props_changed(&prev, &next) {
        apply_overlay_to_window(&app, &next)?;
    } else {
        let _ = app.emit("overlay_state_changed", &next);
    }
    Ok(next)
}

#[tauri::command]
pub fn toggle_overlay_mode(app: AppHandle) -> Result<OverlayState, String> {
    toggle_overlay_mode_internal(&app)
}

#[tauri::command]
pub fn toggle_overlay_click_through(app: AppHandle) -> Result<OverlayState, String> {
    toggle_click_through_internal(&app)
}

#[tauri::command]
pub fn reset_window_to_normal(app: AppHandle) -> Result<(), String> {
    reset_window_to_normal_internal(&app)
}

#[tauri::command]
pub fn get_in_cab_config(mgr: tauri::State<OverlayManager>) -> InCabConfig {
    mgr.in_cab_config
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

#[tauri::command]
pub fn set_in_cab_config(
    app: AppHandle,
    mgr: tauri::State<OverlayManager>,
    config: InCabConfig,
) -> Result<InCabConfig, String> {
    {
        let mut guard = mgr.in_cab_config.lock().map_err(|e| e.to_string())?;
        *guard = config.clone();
    }
    let mut app_cfg = read_app_config(&app);
    app_cfg.in_cab = config.clone();
    write_app_config(&app, &app_cfg)?;
    let _ = app.emit("in_cab_config_changed", &config);

    if let Some(window) = app.get_webview_window("main") {
        let wmgr = app.state::<crate::window_mode::WindowModeManager>();
        if config.enabled {
            // Save pre-in-cab bounds once so disabling restores the normal window cleanly
            if let Ok(mut saved_guard) = mgr.pre_in_cab_bounds.lock() {
                if saved_guard.is_none() {
                    if let (Ok(pos), Ok(size)) = (window.outer_position(), window.inner_size()) {
                        *saved_guard = Some(WindowBounds {
                            x: pos.x,
                            y: pos.y,
                            width: size.width,
                            height: size.height,
                        });
                    }
                }
            }

            let target_mon = {
                let target_name = wmgr
                    .config
                    .lock()
                    .ok()
                    .and_then(|g| g.target_monitor_name.clone());
                let monitors = window.available_monitors().unwrap_or_default();
                target_name
                    .as_ref()
                    .and_then(|name| {
                        monitors
                            .iter()
                            .find(|m| m.name().map(|n| n == name).unwrap_or(false))
                            .cloned()
                    })
                    .or_else(|| window.current_monitor().ok().flatten())
                    .or_else(|| window.primary_monitor().ok().flatten())
                    .or_else(|| monitors.into_iter().next())
            };

            let next_ov = {
                let mut guard = mgr.state.lock().map_err(|e| e.to_string())?;
                guard.enabled = true;
                guard.always_on_top = true;
                guard.click_through = false;
                guard.clone()
            };
            let next_rt = {
                let mut guard = mgr.in_cab_runtime.lock().map_err(|e| e.to_string())?;
                guard.visible = true;
                guard.placement_mode = true;
                guard.clone()
            };

            wmgr.restoring.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = window.set_fullscreen(false);
            let _ = window.set_decorations(false);
            let _ = window.set_shadow(false);
            if let Some(mon) = target_mon {
                let mp = *mon.position();
                let ms = *mon.size();
                let _ = window.set_position(Position::Physical(PhysicalPosition::new(mp.x, mp.y)));
                let _ = window.set_size(Size::Physical(PhysicalSize::new(ms.width, ms.height)));
            }
            let _ = window.show();
            let _ = window.set_focus();
            wmgr.restoring.store(false, std::sync::atomic::Ordering::SeqCst);

            let _ = apply_overlay_to_window(&app, &next_ov);
            let _ = app.emit("in_cab_runtime_changed", &next_rt);
        } else {
            let next_ov = {
                let mut guard = mgr.state.lock().map_err(|e| e.to_string())?;
                guard.enabled = false;
                guard.click_through = false;
                guard.always_on_top = false;
                guard.clone()
            };
            let next_rt = {
                let mut guard = mgr.in_cab_runtime.lock().map_err(|e| e.to_string())?;
                guard.visible = true;
                guard.placement_mode = false;
                guard.clone()
            };
            let restore_bounds = mgr
                .pre_in_cab_bounds
                .lock()
                .ok()
                .and_then(|mut g| g.take());

            wmgr.restoring.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = apply_overlay_to_window(&app, &next_ov);
            if let Some(b) = restore_bounds {
                let _ = window.set_size(Size::Physical(PhysicalSize::new(b.width, b.height)));
                let _ = window.set_position(Position::Physical(PhysicalPosition::new(b.x, b.y)));
            } else {
                let _ = window.set_size(Size::Physical(PhysicalSize::new(800, 480)));
                if let Ok(Some(primary)) = window.primary_monitor() {
                    let mp = *primary.position();
                    let ms = *primary.size();
                    let cx = mp.x + ((ms.width as i32 - 800) / 2).max(0);
                    let cy = mp.y + ((ms.height as i32 - 480) / 2).max(0);
                    let _ = window.set_position(Position::Physical(PhysicalPosition::new(cx, cy)));
                }
            }
            let _ = window.show();
            let _ = window.set_focus();
            wmgr.restoring.store(false, std::sync::atomic::Ordering::SeqCst);

            let _ = app.emit("in_cab_runtime_changed", &next_rt);
        }
    }
    Ok(config)
}

#[tauri::command]
pub fn save_in_cab_profile(
    app: AppHandle,
    mgr: tauri::State<OverlayManager>,
    truck_id: String,
    profile: InCabProfile,
) -> Result<InCabConfig, String> {
    let key = if truck_id.trim().is_empty() {
        "default".to_string()
    } else {
        truck_id.trim().to_string()
    };
    let mut stored = profile;
    stored.truck_id = key.clone();
    let next = {
        let mut guard = mgr.in_cab_config.lock().map_err(|e| e.to_string())?;
        guard.profiles.insert(key, stored);
        guard.clone()
    };
    let mut app_cfg = read_app_config(&app);
    app_cfg.in_cab = next.clone();
    write_app_config(&app, &app_cfg)?;
    let _ = app.emit("in_cab_config_changed", &next);
    Ok(next)
}

#[tauri::command]
pub fn set_in_cab_runtime_state(
    app: AppHandle,
    mgr: tauri::State<OverlayManager>,
    visible: bool,
    placement_mode: bool,
) -> Result<InCabRuntimeState, String> {
    let next = InCabRuntimeState {
        visible,
        placement_mode,
    };
    {
        let mut guard = mgr.in_cab_runtime.lock().map_err(|e| e.to_string())?;
        *guard = next.clone();
    }
    let in_cab_enabled = mgr
        .in_cab_config
        .lock()
        .map(|g| g.enabled)
        .unwrap_or(false);
    if in_cab_enabled || placement_mode {
        let click_through = compute_in_cab_click_through(visible, placement_mode);
        let next_ov = {
            let mut guard = mgr.state.lock().map_err(|e| e.to_string())?;
            guard.enabled = true;
            guard.always_on_top = true;
            guard.click_through = click_through;
            guard.clone()
        };
        let _ = apply_overlay_to_window(&app, &next_ov);
    }
    let _ = app.emit("in_cab_runtime_changed", &next);
    Ok(next)
}

pub fn spawn_alt_d_hotkey_listener(
    app: AppHandle,
    state_arc: Arc<Mutex<OverlayState>>,
    in_cab_cfg_arc: Arc<Mutex<InCabConfig>>,
    in_cab_rt_arc: Arc<Mutex<InCabRuntimeState>>,
) {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "user32")]
        extern "system" {
            fn GetAsyncKeyState(vKey: i32) -> i16;
            fn GetForegroundWindow() -> isize;
            fn GetWindowThreadProcessId(hwnd: isize, lpdwProcessId: *mut u32) -> u32;
        }

        #[link(name = "kernel32")]
        extern "system" {
            fn OpenProcess(
                dwDesiredAccess: u32,
                bInheritHandle: i32,
                dwProcessId: u32,
            ) -> *mut std::ffi::c_void;
            fn QueryFullProcessImageNameW(
                hProcess: *mut std::ffi::c_void,
                dwFlags: u32,
                lpExeName: *mut u16,
                lpdwSize: *mut u32,
            ) -> i32;
            fn CloseHandle(hObject: *mut std::ffi::c_void) -> i32;
        }

        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const VK_CONTROL: i32 = 0x11;
        const VK_MENU: i32 = 0x12;
        const VK_SHIFT: i32 = 0x10;

        let is_hotkey_context_active = || -> bool {
            let fg = unsafe { GetForegroundWindow() };
            if fg == 0 {
                return false;
            }
            let mut pid: u32 = 0;
            unsafe {
                GetWindowThreadProcessId(fg, &mut pid);
            }
            if pid == 0 {
                return false;
            }
            if pid == std::process::id() {
                return true;
            }
            let proc_handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if proc_handle.is_null() {
                return false;
            }
            let mut buf = [0u16; 1024];
            let mut size = buf.len() as u32;
            let ok = unsafe { QueryFullProcessImageNameW(proc_handle, 0, buf.as_mut_ptr(), &mut size) };
            unsafe {
                CloseHandle(proc_handle);
            }
            if ok == 0 || size == 0 {
                return false;
            }
            let full_path = String::from_utf16_lossy(&buf[..size as usize]);
            let exe_name = full_path.rsplit(['\\', '/']).next().unwrap_or("");
            is_allowed_hotkey_process_name(exe_name)
        };

        let is_pressed = |hk: &ParsedHotkey| -> bool {
            let key_down = unsafe { (GetAsyncKeyState(hk.vk) as u16 & 0x8000) != 0 };
            if !key_down {
                return false;
            }
            let ctrl_down = unsafe { (GetAsyncKeyState(VK_CONTROL) as u16 & 0x8000) != 0 };
            let alt_down = unsafe { (GetAsyncKeyState(VK_MENU) as u16 & 0x8000) != 0 };
            let shift_down = unsafe { (GetAsyncKeyState(VK_SHIFT) as u16 & 0x8000) != 0 };
            ctrl_down == hk.ctrl && alt_down == hk.alt && shift_down == hk.shift
        };

        std::thread::spawn(move || {
            let ctrl_shift_l = parse_hotkey("Ctrl+Shift+L").unwrap();
            let mut prev_interact = false;
            let mut prev_toggle_vis = false;
            let mut prev_placement = false;
            let mut prev_unlock = false;
            let mut topmost_tick: u32 = 0;

            loop {
                std::thread::sleep(std::time::Duration::from_millis(40));
                topmost_tick = topmost_tick.wrapping_add(1);

                let in_cab_cfg = in_cab_cfg_arc
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();

                // Re-assert HWND_TOPMOST about once per second while in-cab overlay is visible
                if topmost_tick % 25 == 0 && in_cab_cfg.enabled {
                    let is_vis = in_cab_rt_arc.lock().map(|g| g.visible).unwrap_or(false);
                    if is_vis {
                        if let Some(win) = app.get_webview_window("main") {
                            enforce_windows_topmost(&win);
                        }
                    }
                }

                let context_active = is_hotkey_context_active();

                // Configurable interact hotkey (default Ctrl+1)
                let interact_now = parse_hotkey(&in_cab_cfg.interact_hotkey)
                    .map(|hk| is_pressed(&hk))
                    .unwrap_or(false);
                if should_trigger_overlay_hotkey(context_active, interact_now, prev_interact) {
                    let ov_enabled = state_arc.lock().map(|g| g.enabled).unwrap_or(false);
                    if in_cab_cfg.enabled || ov_enabled {
                        let _ = toggle_click_through_internal(&app);
                    }
                }
                prev_interact = interact_now;

                // Configurable visibility toggle hotkey (default F8)
                let vis_now = parse_hotkey(&in_cab_cfg.toggle_visible_hotkey)
                    .map(|hk| is_pressed(&hk))
                    .unwrap_or(false);
                if should_trigger_overlay_hotkey(context_active, vis_now, prev_toggle_vis)
                    && in_cab_cfg.enabled
                {
                    let next_rt = {
                        let mut guard = in_cab_rt_arc.lock().unwrap();
                        guard.visible = !guard.visible;
                        if !guard.visible {
                            guard.placement_mode = false;
                        }
                        guard.clone()
                    };
                    let next_ov = {
                        let mut guard = state_arc.lock().unwrap();
                        guard.enabled = true;
                        guard.always_on_top = true;
                        guard.click_through =
                            compute_in_cab_click_through(next_rt.visible, next_rt.placement_mode);
                        guard.clone()
                    };
                    let _ = apply_overlay_to_window(&app, &next_ov);
                    let _ = app.emit("in_cab_runtime_changed", &next_rt);
                }
                prev_toggle_vis = vis_now;

                // Configurable placement mode hotkey (default F9)
                let place_now = parse_hotkey(&in_cab_cfg.placement_mode_hotkey)
                    .map(|hk| is_pressed(&hk))
                    .unwrap_or(false);
                if should_trigger_overlay_hotkey(context_active, place_now, prev_placement)
                    && in_cab_cfg.enabled
                {
                    let next_rt = {
                        let mut guard = in_cab_rt_arc.lock().unwrap();
                        guard.placement_mode = !guard.placement_mode;
                        if guard.placement_mode {
                            guard.visible = true;
                        }
                        guard.clone()
                    };
                    let next_ov = {
                        let mut guard = state_arc.lock().unwrap();
                        guard.enabled = true;
                        guard.always_on_top = true;
                        guard.click_through =
                            compute_in_cab_click_through(next_rt.visible, next_rt.placement_mode);
                        guard.clone()
                    };
                    let _ = apply_overlay_to_window(&app, &next_ov);
                    let _ = app.emit("in_cab_runtime_changed", &next_rt);
                }
                prev_placement = place_now;

                // Emergency unlock shortcut (Ctrl+Shift+L)
                let unlock_now = is_pressed(&ctrl_shift_l);
                if unlock_now && !prev_unlock {
                    let wmgr = app.state::<crate::window_mode::WindowModeManager>();
                    let locked_now = wmgr.config.lock().map(|g| g.window_locked).unwrap_or(false);
                    if locked_now {
                        let next_w = {
                            let mut guard = wmgr.config.lock().unwrap();
                            guard.window_locked = false;
                            guard.clone()
                        };
                        let mut cfg = read_app_config(&app);
                        cfg.window_display = next_w.clone();
                        let _ = write_app_config(&app, &cfg);
                        let _ = crate::window_mode::apply_window_display_config(&app, &next_w);
                    }
                }
                prev_unlock = unlock_now;
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, state_arc, in_cab_cfg_arc, in_cab_rt_arc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_overlay_mode_roundtrip_restores_normal_state() {
        let initial = OverlayState::default();
        let on = compute_toggled_overlay_mode(&initial);
        assert!(on.enabled);
        assert!(on.always_on_top);
        assert!(!on.click_through);

        // Toggle click-through on/off while overlay is enabled
        let ct_on = compute_toggled_click_through(&on);
        assert!(ct_on.enabled);
        assert!(ct_on.click_through);

        // Exiting overlay mode MUST reset both enabled and click_through to false
        let off = compute_toggled_overlay_mode(&ct_on);
        assert!(!off.enabled);
        assert!(!off.click_through);
        assert!(!off.always_on_top);
    }

    #[test]
    fn parse_hotkey_handles_valid_and_disabled_specs() {
        assert_eq!(
            parse_hotkey("F8"),
            Some(ParsedHotkey {
                ctrl: false,
                alt: false,
                shift: false,
                vk: 0x77,
            })
        );
        assert_eq!(
            parse_hotkey("Ctrl+1"),
            Some(ParsedHotkey {
                ctrl: true,
                alt: false,
                shift: false,
                vk: b'1' as i32,
            })
        );
        assert_eq!(
            parse_hotkey("Alt+Q"),
            Some(ParsedHotkey {
                ctrl: false,
                alt: true,
                shift: false,
                vk: b'Q' as i32,
            })
        );
        assert_eq!(
            parse_hotkey("Ctrl+Shift+L"),
            Some(ParsedHotkey {
                ctrl: true,
                alt: false,
                shift: true,
                vk: b'L' as i32,
            })
        );
        assert_eq!(parse_hotkey("none"), None);
        assert_eq!(parse_hotkey(""), None);
        assert_eq!(parse_hotkey("無効"), None);
        assert_eq!(parse_hotkey("Ctrl+InvalidKey"), None);
    }

    #[test]
    fn in_cab_click_through_prevents_game_input_blocking() {
        assert!(!compute_in_cab_click_through(true, true));
        assert!(compute_in_cab_click_through(true, false));
        assert!(compute_in_cab_click_through(false, false));
        assert!(compute_in_cab_click_through(false, true));
    }

    #[test]
    fn opacity_only_change_does_not_mark_window_props_changed() {
        let prev = OverlayState {
            enabled: false,
            click_through: false,
            always_on_top: false,
            opacity: 0.92,
        };
        let opacity_only = OverlayState {
            opacity: 0.56,
            ..prev.clone()
        };
        assert!(!overlay_window_props_changed(&prev, &opacity_only));

        assert!(overlay_window_props_changed(
            &prev,
            &OverlayState {
                enabled: true,
                ..prev.clone()
            }
        ));
        assert!(overlay_window_props_changed(
            &prev,
            &OverlayState {
                click_through: true,
                ..prev.clone()
            }
        ));
        assert!(overlay_window_props_changed(
            &prev,
            &OverlayState {
                always_on_top: true,
                ..prev.clone()
            }
        ));
    }

    #[test]
    fn apply_opacity_update_preserves_window_flags_and_clamps_range() {
        let current = OverlayState {
            enabled: true,
            click_through: true,
            always_on_top: true,
            opacity: 0.92,
        };
        let mut low = current.clone();
        apply_opacity_update(&mut low, 0.05);
        assert!(low.enabled);
        assert!(low.click_through);
        assert!(low.always_on_top);
        assert!((low.opacity - 0.25).abs() < 1e-9);

        let mut mid = current.clone();
        apply_opacity_update(&mut mid, 0.56);
        assert!(!overlay_window_props_changed(&current, &mid));
        assert!((mid.opacity - 0.56).abs() < 1e-9);

        let mut high = current.clone();
        apply_opacity_update(&mut high, 1.5);
        assert!((high.opacity - 1.0).abs() < 1e-9);
    }

    #[test]
    fn hotkey_process_allowlist_matches_ets2_and_ats_only() {
        assert!(is_allowed_hotkey_process_name("eurotrucks2.exe"));
        assert!(is_allowed_hotkey_process_name("EuroTrucks2.EXE"));
        assert!(is_allowed_hotkey_process_name("amtrucks.exe"));
        assert!(is_allowed_hotkey_process_name("  AMTrucks.exe  "));
        assert!(!is_allowed_hotkey_process_name("discord.exe"));
        assert!(!is_allowed_hotkey_process_name("chrome.exe"));
        assert!(!is_allowed_hotkey_process_name(""));
    }

    #[test]
    fn should_trigger_overlay_hotkey_requires_active_context_and_rising_edge() {
        assert!(!should_trigger_overlay_hotkey(false, true, false));
        assert!(!should_trigger_overlay_hotkey(false, false, false));
        assert!(should_trigger_overlay_hotkey(true, true, false));
        assert!(!should_trigger_overlay_hotkey(true, true, true));
        assert!(!should_trigger_overlay_hotkey(true, false, true));
    }
}
