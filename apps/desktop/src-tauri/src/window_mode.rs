use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Position, Size};

use crate::overlay::OverlayManager;
use crate::telemetry::{
    now_unix_ms, read_app_config, write_app_config, WindowBounds, WindowDisplayConfig,
    WindowLayoutPreset,
};

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MonitorInfo {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
    pub is_primary: bool,
}

pub struct WindowModeManager {
    pub config: Arc<Mutex<WindowDisplayConfig>>,
    pub restoring: Arc<AtomicBool>,
}

impl Default for WindowModeManager {
    fn default() -> Self {
        Self {
            config: Arc::new(Mutex::new(WindowDisplayConfig::default())),
            restoring: Arc::new(AtomicBool::new(false)),
        }
    }
}

pub fn clamp_bounds_to_monitor(
    bounds: &WindowBounds,
    mon_x: i32,
    mon_y: i32,
    mon_w: u32,
    mon_h: u32,
) -> WindowBounds {
    let w = bounds.width.clamp(320, mon_w.max(320));
    let h = bounds.height.clamp(200, mon_h.max(200));
    let max_x = mon_x + (mon_w as i32 - w as i32).max(0);
    let max_y = mon_y + (mon_h as i32 - h as i32).max(0);
    let x = bounds.x.clamp(mon_x, max_x);
    let y = bounds.y.clamp(mon_y, max_y);
    WindowBounds {
        x,
        y,
        width: w,
        height: h,
    }
}

pub fn list_monitors_from_app(app: &AppHandle) -> Vec<MonitorInfo> {
    let Some(window) = app.get_webview_window("main") else {
        return Vec::new();
    };
    let primary = window.primary_monitor().ok().flatten();
    let primary_pos = primary.as_ref().map(|m| (*m.position(), *m.size()));

    window
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(idx, m)| {
            let pos = *m.position();
            let size = *m.size();
            let is_primary = primary_pos
                .map(|(p, s)| p == pos && s == size)
                .unwrap_or(idx == 0);
            let name = m
                .name()
                .cloned()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| format!("Monitor {}", idx + 1));
            MonitorInfo {
                name,
                x: pos.x,
                y: pos.y,
                width: size.width,
                height: size.height,
                scale_factor: m.scale_factor(),
                is_primary,
            }
        })
        .collect()
}

pub fn apply_window_display_config(
    app: &AppHandle,
    cfg: &WindowDisplayConfig,
) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;

    let wmgr = app.state::<WindowModeManager>();
    wmgr.restoring.store(true, Ordering::SeqCst);

    let ov_state = app
        .state::<OverlayManager>()
        .state
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();

    let monitors = list_monitors_from_app(app);
    let target_mon = cfg
        .target_monitor_name
        .as_ref()
        .and_then(|name| monitors.iter().find(|m| &m.name == name))
        .or_else(|| monitors.iter().find(|m| m.is_primary))
        .or_else(|| monitors.first());

    let result = (|| -> Result<(), String> {
        let want_decorations = !cfg.borderless_fixed && !ov_state.enabled;
        let _ = window.set_decorations(want_decorations);
        if want_decorations {
            crate::overlay::restore_windows_decorations(&window);
            let _ = window.set_shadow(true);
        } else {
            let _ = window.set_shadow(false);
        }

        if cfg.always_fullscreen {
            if let Some(mon) = target_mon {
                let _ = window.set_fullscreen(false);
                let _ = window.set_position(Position::Physical(PhysicalPosition::new(mon.x, mon.y)));
            }
            window
                .set_always_on_top(cfg.always_on_top || ov_state.always_on_top)
                .map_err(|e| format!("Failed to set always_on_top: {}", e))?;
            window
                .set_fullscreen(true)
                .map_err(|e| format!("Failed to enter fullscreen: {}", e))?;
        } else {
            let _ = window.set_fullscreen(false);

            if let Some(mon) = target_mon {
                let target_bounds = if let Some(ref b) = cfg.saved_bounds {
                    clamp_bounds_to_monitor(b, mon.x, mon.y, mon.width, mon.height)
                } else {
                    let cur = window.inner_size().unwrap_or(PhysicalSize::new(800, 480));
                    let w = cur.width.clamp(640, mon.width.max(640));
                    let h = cur.height.clamp(384, mon.height.max(384));
                    WindowBounds {
                        x: mon.x + ((mon.width as i32 - w as i32) / 2).max(0),
                        y: mon.y + ((mon.height as i32 - h as i32) / 2).max(0),
                        width: w,
                        height: h,
                    }
                };
                let _ = window.set_size(Size::Physical(PhysicalSize::new(
                    target_bounds.width,
                    target_bounds.height,
                )));
                let _ = window.set_position(Position::Physical(PhysicalPosition::new(
                    target_bounds.x,
                    target_bounds.y,
                )));
            }

            let _ = window.set_resizable(!cfg.window_locked);
            window
                .set_always_on_top(cfg.always_on_top || ov_state.always_on_top)
                .map_err(|e| format!("Failed to set always_on_top: {}", e))?;
        }
        Ok(())
    })();

    wmgr.restoring.store(false, Ordering::SeqCst);
    let _ = app.emit("window_display_changed", cfg);
    result
}

pub fn capture_current_bounds(app: &AppHandle) -> Option<WindowBounds> {
    let window = app.get_webview_window("main")?;
    let pos = window.outer_position().ok().unwrap_or(PhysicalPosition::new(0, 0));;
    let size = window.inner_size().ok().unwrap_or(PhysicalSize::new(800, 480));;
    Some(WindowBounds {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
    })
}

pub fn snap_back_if_locked(app: &AppHandle) {
    let wmgr = app.state::<WindowModeManager>();
    if wmgr.restoring.load(Ordering::SeqCst) {
        return;
    }
    let cfg = match wmgr.config.lock() {
        Ok(g) => g.clone(),
        Err(_) => return,
    };
    if !cfg.window_locked || cfg.always_fullscreen {
        return;
    }
    let Some(bounds) = cfg.saved_bounds else {
        return;
    };
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    wmgr.restoring.store(true, Ordering::SeqCst);
    let _ = window.set_size(Size::Physical(PhysicalSize::new(bounds.width, bounds.height)));
    let _ = window.set_position(Position::Physical(PhysicalPosition::new(bounds.x, bounds.y)));
    wmgr.restoring.store(false, Ordering::SeqCst);
}

fn persist_window_display(app: &AppHandle, next: &WindowDisplayConfig) -> Result<(), String> {
    let mut app_cfg = read_app_config(app);
    app_cfg.window_display = next.clone();
    write_app_config(app, &app_cfg)
}

#[tauri::command]
pub fn list_monitors(app: AppHandle) -> Vec<MonitorInfo> {
    list_monitors_from_app(&app)
}

#[tauri::command]
pub fn get_window_display_config(mgr: tauri::State<WindowModeManager>) -> WindowDisplayConfig {
    mgr.config.lock().map(|g| g.clone()).unwrap_or_default()
}

#[tauri::command]
pub fn set_window_display_config(
    app: AppHandle,
    mgr: tauri::State<WindowModeManager>,
    config: WindowDisplayConfig,
) -> Result<WindowDisplayConfig, String> {
    let mut next = config;
    if next.window_locked && next.saved_bounds.is_none() {
        next.saved_bounds = capture_current_bounds(&app);
    }
    {
        let mut guard = mgr.config.lock().map_err(|e| e.to_string())?;
        *guard = next.clone();
    }
    persist_window_display(&app, &next)?;
    apply_window_display_config(&app, &next)?;
    Ok(next)
}

#[tauri::command]
pub fn save_window_layout_preset(
    app: AppHandle,
    mgr: tauri::State<WindowModeManager>,
    name: String,
) -> Result<WindowDisplayConfig, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("プリセット名を入力してください。".to_string());
    }
    let bounds = capture_current_bounds(&app);
    let next = {
        let mut guard = mgr.config.lock().map_err(|e| e.to_string())?;
        let preset = WindowLayoutPreset {
            id: format!("preset_{}", now_unix_ms()),
            name: trimmed.to_string(),
            target_monitor_name: guard.target_monitor_name.clone(),
            always_fullscreen: guard.always_fullscreen,
            window_locked: guard.window_locked,
            borderless_fixed: guard.borderless_fixed,
            always_on_top: guard.always_on_top,
            bounds: bounds.or_else(|| guard.saved_bounds.clone()),
        };
        guard.layout_presets.push(preset);
        guard.clone()
    };
    persist_window_display(&app, &next)?;
    let _ = app.emit("window_display_changed", &next);
    Ok(next)
}

#[tauri::command]
pub fn apply_window_layout_preset(
    app: AppHandle,
    mgr: tauri::State<WindowModeManager>,
    preset_id: String,
) -> Result<WindowDisplayConfig, String> {
    let next = {
        let mut guard = mgr.config.lock().map_err(|e| e.to_string())?;
        let Some(preset) = guard.layout_presets.iter().find(|p| p.id == preset_id).cloned() else {
            return Err("指定されたレイアウトプリセットが見つかりません。".to_string());
        };
        guard.target_monitor_name = preset.target_monitor_name;
        guard.always_fullscreen = preset.always_fullscreen;
        guard.window_locked = preset.window_locked;
        guard.borderless_fixed = preset.borderless_fixed;
        guard.always_on_top = preset.always_on_top;
        guard.saved_bounds = preset.bounds;
        guard.clone()
    };
    persist_window_display(&app, &next)?;
    apply_window_display_config(&app, &next)?;
    Ok(next)
}

#[tauri::command]
pub fn delete_window_layout_preset(
    app: AppHandle,
    mgr: tauri::State<WindowModeManager>,
    preset_id: String,
) -> Result<WindowDisplayConfig, String> {
    let next = {
        let mut guard = mgr.config.lock().map_err(|e| e.to_string())?;
        guard.layout_presets.retain(|p| p.id != preset_id);
        guard.clone()
    };
    persist_window_display(&app, &next)?;
    let _ = app.emit("window_display_changed", &next);
    Ok(next)
}

#[tauri::command]
pub fn toggle_fullscreen(
    app: AppHandle,
    mgr: tauri::State<WindowModeManager>,
) -> Result<WindowDisplayConfig, String> {
    let next = {
        let mut guard = mgr.config.lock().map_err(|e| e.to_string())?;
        guard.always_fullscreen = !guard.always_fullscreen;
        guard.clone()
    };
    persist_window_display(&app, &next)?;
    apply_window_display_config(&app, &next)?;
    Ok(next)
}

#[tauri::command]
pub fn toggle_window_lock(
    app: AppHandle,
    mgr: tauri::State<WindowModeManager>,
) -> Result<WindowDisplayConfig, String> {
    let current_bounds = capture_current_bounds(&app);
    let next = {
        let mut guard = mgr.config.lock().map_err(|e| e.to_string())?;
        guard.window_locked = !guard.window_locked;
        if guard.window_locked {
            guard.saved_bounds = current_bounds.or_else(|| guard.saved_bounds.clone());
        }
        guard.clone()
    };
    persist_window_display(&app, &next)?;
    apply_window_display_config(&app, &next)?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_bounds_keeps_window_inside_monitor() {
        let offscreen = WindowBounds {
            x: 5000,
            y: -120,
            width: 800,
            height: 480,
        };
        let clamped = clamp_bounds_to_monitor(&offscreen, 0, 0, 1920, 1080);
        assert_eq!(clamped.x, 1120);
        assert_eq!(clamped.y, 0);
        assert_eq!(clamped.width, 800);
        assert_eq!(clamped.height, 480);
    }

    #[test]
    fn clamp_bounds_shrinks_oversized_window_to_monitor() {
        let huge = WindowBounds {
            x: -50,
            y: -50,
            width: 4000,
            height: 3000,
        };
        let clamped = clamp_bounds_to_monitor(&huge, 1920, 0, 1280, 720);
        assert_eq!(clamped.x, 1920);
        assert_eq!(clamped.y, 0);
        assert_eq!(clamped.width, 1280);
        assert_eq!(clamped.height, 720);
    }
}
