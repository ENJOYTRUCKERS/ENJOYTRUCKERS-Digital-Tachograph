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
    pub interaction_mode: bool,
    pub interaction_pinned: bool,
    pub game_detected: bool,
    pub game_foreground: bool,
    pub game_rect_x: i32,
    pub game_rect_y: i32,
    pub game_rect_width: u32,
    pub game_rect_height: u32,
    pub dx11_nav_displaying: bool,
}

impl Default for InCabRuntimeState {
    fn default() -> Self {
        Self {
            visible: true,
            placement_mode: false,
            interaction_mode: false,
            interaction_pinned: false,
            game_detected: false,
            game_foreground: false,
            game_rect_x: 0,
            game_rect_y: 0,
            game_rect_width: 0,
            game_rect_height: 0,
            dx11_nav_displaying: false,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GameDisplayModeInfo {
    pub game: String,
    pub config_path: String,
    pub fullscreen_exclusive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameWindowInfo {
    pub hwnd: isize,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub is_foreground: bool,
}

pub struct OverlayManager {
    pub state: Arc<Mutex<OverlayState>>,
    pub in_cab_config: Arc<Mutex<InCabConfig>>,
    pub in_cab_runtime: Arc<Mutex<InCabRuntimeState>>,
    pub pre_in_cab_bounds: Arc<Mutex<Option<WindowBounds>>>,
    pub last_game_hwnd: Arc<Mutex<isize>>,
}

impl Default for OverlayManager {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(OverlayState::default())),
            in_cab_config: Arc::new(Mutex::new(InCabConfig::default())),
            in_cab_runtime: Arc::new(Mutex::new(InCabRuntimeState::default())),
            pre_in_cab_bounds: Arc::new(Mutex::new(None)),
            last_game_hwnd: Arc::new(Mutex::new(0)),
        }
    }
}

pub fn compute_in_cab_click_through(
    visible: bool,
    placement_mode: bool,
    interaction_mode: bool,
) -> bool {
    !visible || (!placement_mode && !interaction_mode)
}

pub fn should_hide_native_overlay_for_dx11(
    dx11_nav_displaying: bool,
    hide_when_dx11: bool,
    interaction_mode: bool,
    placement_mode: bool,
) -> bool {
    dx11_nav_displaying && hide_when_dx11 && !interaction_mode && !placement_mode
}

pub fn parse_scs_fullscreen_exclusive(content: &str) -> Option<bool> {
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if let Some(rest) = trimmed.strip_prefix("uset r_fullscreen") {
            let val = rest.trim().trim_matches('"').trim();
            return match val {
                "1" => Some(true),
                "0" => Some(false),
                _ => None,
            };
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn find_running_game_window() -> Option<GameWindowInfo> {
    use std::ffi::c_void;

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(
            lp_enum_func: extern "system" fn(isize, isize) -> i32,
            l_param: isize,
        ) -> i32;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn IsIconic(hwnd: isize) -> i32;
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(hwnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn GetClientRect(hwnd: isize, lp_rect: *mut Rect) -> i32;
        fn ClientToScreen(hwnd: isize, lp_point: *mut Point) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut c_void;
        fn QueryFullProcessImageNameW(
            h_process: *mut c_void,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    struct SearchState {
        fg_hwnd: isize,
        found: Option<GameWindowInfo>,
    }

    extern "system" fn enum_cb(hwnd: isize, l_param: isize) -> i32 {
        unsafe {
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return 1;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == std::process::id() {
                return 1;
            }
            const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return 1;
            }
            let mut buf = [0u16; 1024];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
            CloseHandle(handle);
            if ok == 0 || size == 0 {
                return 1;
            }
            let path = String::from_utf16_lossy(&buf[..size as usize]);
            let exe = path.rsplit(['\\', '/']).next().unwrap_or("");
            if !is_allowed_hotkey_process_name(exe) {
                return 1;
            }
            let mut rc = Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetClientRect(hwnd, &mut rc) == 0 {
                return 1;
            }
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;
            if w < 640 || h < 360 {
                return 1;
            }
            let mut pt = Point { x: 0, y: 0 };
            ClientToScreen(hwnd, &mut pt);
            let st = &mut *(l_param as *mut SearchState);
            st.found = Some(GameWindowInfo {
                hwnd,
                x: pt.x,
                y: pt.y,
                width: w as u32,
                height: h as u32,
                is_foreground: hwnd == st.fg_hwnd,
            });
            0
        }
    }

    let mut search = SearchState {
        fg_hwnd: unsafe { GetForegroundWindow() },
        found: None,
    };
    unsafe {
        EnumWindows(enum_cb, (&mut search as *mut SearchState) as isize);
    }
    search.found
}

#[cfg(not(target_os = "windows"))]
fn find_running_game_window() -> Option<GameWindowInfo> {
    None
}

#[cfg(target_os = "windows")]
fn focus_window_reliably(target_hwnd: isize) {
    if target_hwnd == 0 {
        return;
    }
    #[link(name = "user32")]
    extern "system" {
        fn IsWindow(hwnd: isize) -> i32;
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(hwnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn SetFocus(hwnd: isize) -> isize;
        fn BringWindowToTop(hwnd: isize) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
    }
    unsafe {
        if IsWindow(target_hwnd) == 0 {
            return;
        }
        if SetForegroundWindow(target_hwnd) != 0 && GetForegroundWindow() == target_hwnd {
            let _ = SetFocus(target_hwnd);
            return;
        }
        let fg = GetForegroundWindow();
        let fg_tid = if fg != 0 {
            GetWindowThreadProcessId(fg, std::ptr::null_mut())
        } else {
            0
        };
        let cur_tid = GetCurrentThreadId();
        let mut attached = false;
        if fg_tid != 0 && fg_tid != cur_tid {
            attached = AttachThreadInput(cur_tid, fg_tid, 1) != 0;
        }
        let _ = BringWindowToTop(target_hwnd);
        let _ = SetForegroundWindow(target_hwnd);
        let _ = SetFocus(target_hwnd);
        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, 0);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn focus_window_reliably(_target_hwnd: isize) {}

#[cfg(target_os = "windows")]
fn move_window_behind_game(window: &WebviewWindow) {
    #[link(name = "user32")]
    extern "system" {
        fn SetWindowPos(
            hwnd: isize,
            h_wnd_insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
    }
    const HWND_BOTTOM: isize = 1;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOACTIVATE: u32 = 0x0010;
    if let Ok(hwnd_raw) = window.hwnd() {
        let hwnd = hwnd_raw.0 as isize;
        unsafe {
            SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn move_window_behind_game(_window: &WebviewWindow) {}

#[cfg(target_os = "windows")]
fn move_cursor_to(x: i32, y: i32) {
    #[link(name = "user32")]
    extern "system" {
        fn SetCursorPos(x: i32, y: i32) -> i32;
    }
    unsafe {
        let _ = SetCursorPos(x, y);
    }
}

#[cfg(not(target_os = "windows"))]
fn move_cursor_to(_x: i32, _y: i32) {}

fn position_window_to_game_or_monitor(app: &AppHandle, game: Option<GameWindowInfo>) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let wmgr = app.state::<crate::window_mode::WindowModeManager>();
    wmgr.restoring.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = window.set_fullscreen(false);
    let _ = window.set_decorations(false);
    let _ = window.set_shadow(false);
    if let Some(g) = game {
        let _ = window.set_position(Position::Physical(PhysicalPosition::new(g.x, g.y)));
        let _ = window.set_size(Size::Physical(PhysicalSize::new(g.width, g.height)));
    } else {
        let target_name = wmgr
            .config
            .lock()
            .ok()
            .and_then(|g| g.target_monitor_name.clone());
        let monitors = window.available_monitors().unwrap_or_default();
        let target_mon = target_name
            .as_ref()
            .and_then(|name| {
                monitors
                    .iter()
                    .find(|m| m.name().map(|n| n == name).unwrap_or(false))
                    .cloned()
            })
            .or_else(|| window.current_monitor().ok().flatten())
            .or_else(|| window.primary_monitor().ok().flatten())
            .or_else(|| monitors.into_iter().next());
        if let Some(mon) = target_mon {
            let mp = *mon.position();
            let ms = *mon.size();
            let _ = window.set_position(Position::Physical(PhysicalPosition::new(mp.x, mp.y)));
            let _ = window.set_size(Size::Physical(PhysicalSize::new(ms.width, ms.height)));
        }
    }
    let _ = window.show();
    wmgr.restoring.store(false, std::sync::atomic::Ordering::SeqCst);
}

fn park_window_for_dx11_capture(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let bridge = app.state::<crate::in_game_bridge::InGameBridgeManager>();
    if let Ok(mut opts) = bridge.options.lock() {
        opts.crop_rect = None;
    }
    let wmgr = app.state::<crate::window_mode::WindowModeManager>();
    wmgr.restoring.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = window.set_ignore_cursor_events(true);
    set_windows_no_activate(&window, true);
    let _ = window.set_always_on_top(false);
    let _ = window.set_decorations(false);
    let _ = window.set_shadow(false);
    let _ = window.set_size(Size::Physical(PhysicalSize::new(800, 480)));
    let _ = window.show();
    move_window_behind_game(&window);
    wmgr.restoring.store(false, std::sync::atomic::Ordering::SeqCst);
}

pub fn enter_in_game_interaction_internal(
    app: &AppHandle,
    cursor_center: Option<(i32, i32)>,
) -> Result<InCabRuntimeState, String> {
    let ov_mgr = app.state::<OverlayManager>();
    let game = find_running_game_window();
    if let Some(g) = game {
        if let Ok(mut gh) = ov_mgr.last_game_hwnd.lock() {
            *gh = g.hwnd;
        }
    }

    let next_rt = {
        let mut rt = ov_mgr.in_cab_runtime.lock().map_err(|e| e.to_string())?;
        rt.visible = true;
        rt.placement_mode = false;
        rt.interaction_mode = true;
        if let Some(g) = game {
            rt.game_detected = true;
            rt.game_foreground = g.is_foreground;
            rt.game_rect_x = g.x;
            rt.game_rect_y = g.y;
            rt.game_rect_width = g.width;
            rt.game_rect_height = g.height;
        }
        rt.clone()
    };

    let next_ov = {
        let mut ov = ov_mgr.state.lock().map_err(|e| e.to_string())?;
        ov.enabled = true;
        ov.always_on_top = true;
        ov.click_through = false;
        ov.clone()
    };

    position_window_to_game_or_monitor(app, game);
    apply_overlay_to_window(app, &next_ov)?;

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        #[cfg(target_os = "windows")]
        if let Ok(hwnd_raw) = window.hwnd() {
            focus_window_reliably(hwnd_raw.0 as isize);
        }
        #[cfg(not(target_os = "windows"))]
        let _ = window.set_focus();
    }

    if let Some((cx, cy)) = cursor_center {
        move_cursor_to(cx, cy);
    }

    let _ = app.emit("in_cab_runtime_changed", &next_rt);
    Ok(next_rt)
}

pub fn exit_in_game_interaction_internal(app: &AppHandle) -> Result<InCabRuntimeState, String> {
    let ov_mgr = app.state::<OverlayManager>();
    let in_cab_cfg = ov_mgr
        .in_cab_config
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let dx11_nav_displaying = app
        .state::<crate::in_game_bridge::InGameBridgeManager>()
        .status
        .lock()
        .map(|s| s.dx11_hook_active && s.nav_embed_enabled && s.nav_draw_count > 0)
        .unwrap_or(false);

    let next_rt = {
        let mut rt = ov_mgr.in_cab_runtime.lock().map_err(|e| e.to_string())?;
        rt.interaction_mode = false;
        rt.interaction_pinned = false;
        rt.placement_mode = false;
        rt.dx11_nav_displaying = dx11_nav_displaying;
        rt.clone()
    };

    let hide_for_dx11 = should_hide_native_overlay_for_dx11(
        dx11_nav_displaying,
        in_cab_cfg.hide_overlay_when_dx11_nav_active,
        false,
        false,
    );

    if hide_for_dx11 {
        let next_ov = {
            let mut ov = ov_mgr.state.lock().map_err(|e| e.to_string())?;
            ov.enabled = true;
            ov.always_on_top = false;
            ov.click_through = true;
            ov.clone()
        };
        park_window_for_dx11_capture(app);
        let _ = app.emit("overlay_state_changed", &next_ov);
    } else {
        let next_ov = {
            let mut ov = ov_mgr.state.lock().map_err(|e| e.to_string())?;
            ov.enabled = true;
            ov.always_on_top = true;
            ov.click_through = compute_in_cab_click_through(next_rt.visible, false, false);
            ov.clone()
        };
        let _ = apply_overlay_to_window(app, &next_ov);
    }

    let game_hwnd = find_running_game_window()
        .map(|g| g.hwnd)
        .or_else(|| ov_mgr.last_game_hwnd.lock().ok().map(|h| *h))
        .unwrap_or(0);
    if game_hwnd != 0 {
        focus_window_reliably(game_hwnd);
    }

    let _ = app.emit("in_cab_runtime_changed", &next_rt);
    Ok(next_rt)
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
            rt.interaction_mode = false;
            rt.interaction_pinned = false;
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
        guard.interaction_mode = false;
        guard.interaction_pinned = false;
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

            let _target_mon = {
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
                guard.interaction_mode = false;
                guard.interaction_pinned = false;
                guard.clone()
            };

            let game = find_running_game_window();
            position_window_to_game_or_monitor(&app, game);
            let _ = apply_overlay_to_window(&app, &next_ov);
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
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
                guard.interaction_mode = false;
                guard.interaction_pinned = false;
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
pub fn enter_in_game_interaction(
    app: AppHandle,
    cursor_x: Option<i32>,
    cursor_y: Option<i32>,
) -> Result<InCabRuntimeState, String> {
    let center = match (cursor_x, cursor_y) {
        (Some(cx), Some(cy)) => Some((cx, cy)),
        _ => None,
    };
    enter_in_game_interaction_internal(&app, center)
}

#[tauri::command]
pub fn exit_in_game_interaction(app: AppHandle) -> Result<InCabRuntimeState, String> {
    exit_in_game_interaction_internal(&app)
}

#[tauri::command]
pub fn set_in_game_interaction_pinned(
    app: AppHandle,
    mgr: tauri::State<OverlayManager>,
    pinned: bool,
) -> Result<InCabRuntimeState, String> {
    let next = {
        let mut guard = mgr.in_cab_runtime.lock().map_err(|e| e.to_string())?;
        guard.interaction_pinned = pinned;
        guard.clone()
    };
    let _ = app.emit("in_cab_runtime_changed", &next);
    Ok(next)
}

#[tauri::command]
pub fn check_game_display_mode() -> Vec<GameDisplayModeInfo> {
    let mut results = Vec::new();
    for doc_dir in crate::plugin_manager::get_documents_dirs() {
        for (folder, label) in [
            ("Euro Truck Simulator 2", "ETS2"),
            ("American Truck Simulator", "ATS"),
        ] {
            let cfg_path = doc_dir.join(folder).join("config.cfg");
            if let Ok(content) = std::fs::read_to_string(&cfg_path) {
                if let Some(fullscreen) = parse_scs_fullscreen_exclusive(&content) {
                    results.push(GameDisplayModeInfo {
                        game: label.to_string(),
                        config_path: cfg_path.to_string_lossy().to_string(),
                        fullscreen_exclusive: fullscreen,
                    });
                }
            }
        }
    }
    results
}

#[tauri::command]
pub fn set_in_cab_runtime_state(
    app: AppHandle,
    mgr: tauri::State<OverlayManager>,
    visible: bool,
    placement_mode: bool,
) -> Result<InCabRuntimeState, String> {
    let (was_placement, next) = {
        let mut guard = mgr.in_cab_runtime.lock().map_err(|e| e.to_string())?;
        let was_p = guard.placement_mode;
        guard.visible = visible;
        guard.placement_mode = placement_mode;
        if placement_mode {
            guard.interaction_mode = false;
            guard.interaction_pinned = false;
        }
        (was_p, guard.clone())
    };
    let in_cab_enabled = mgr
        .in_cab_config
        .lock()
        .map(|g| g.enabled)
        .unwrap_or(false);
    if in_cab_enabled || placement_mode {
        if placement_mode {
            let game = find_running_game_window();
            if let Some(g) = game {
                if let Ok(mut gh) = mgr.last_game_hwnd.lock() {
                    *gh = g.hwnd;
                }
            }
            position_window_to_game_or_monitor(&app, game);
        }
        let click_through =
            compute_in_cab_click_through(visible, placement_mode, next.interaction_mode);
        let next_ov = {
            let mut guard = mgr.state.lock().map_err(|e| e.to_string())?;
            guard.enabled = true;
            guard.always_on_top = true;
            guard.click_through = click_through;
            guard.clone()
        };
        let _ = apply_overlay_to_window(&app, &next_ov);
        if placement_mode {
            if let Some(window) = app.get_webview_window("main") {
                #[cfg(target_os = "windows")]
                if let Ok(hwnd_raw) = window.hwnd() {
                    focus_window_reliably(hwnd_raw.0 as isize);
                }
                #[cfg(not(target_os = "windows"))]
                let _ = window.set_focus();
            }
        } else if was_placement {
            let game_hwnd = find_running_game_window()
                .map(|g| g.hwnd)
                .or_else(|| mgr.last_game_hwnd.lock().ok().map(|h| *h))
                .unwrap_or(0);
            if game_hwnd != 0 {
                focus_window_reliably(game_hwnd);
            }
        }
    }
    let _ = app.emit("in_cab_runtime_changed", &next);
    Ok(next)
}

#[cfg(any(target_os = "windows", test))]
fn bump_nav_cycle_seq(options: &Mutex<crate::in_game_bridge::InGameRenderOptions>) {
    if let Ok(mut opts) = options.lock() {
        opts.nav_cycle_seq = opts.nav_cycle_seq.wrapping_add(1);
    }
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
            let mut prev_cycle_nav = false;
            let mut prev_unlock = false;
            let mut topmost_tick: u32 = 0;
            let mut prev_game_rect: Option<(i32, i32, u32, u32)> = None;
            let mut prev_game_fg = false;
            let mut prev_dx11_nav = false;
            let mut prev_game_detected = false;

            loop {
                std::thread::sleep(std::time::Duration::from_millis(40));
                topmost_tick = topmost_tick.wrapping_add(1);

                let in_cab_cfg = in_cab_cfg_arc
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();

                // Poll game window rect & foreground state every ~200ms
                let mut game_opt: Option<GameWindowInfo> = None;
                let check_game = topmost_tick % 5 == 0;
                if check_game {
                    game_opt = find_running_game_window();
                    let dx11_nav = app
                        .state::<crate::in_game_bridge::InGameBridgeManager>()
                        .status
                        .lock()
                        .map(|s| s.dx11_hook_active && s.nav_embed_enabled && s.nav_draw_count > 0)
                        .unwrap_or(false);

                    let ov_mgr = app.state::<OverlayManager>();
                    if let Some(g) = game_opt {
                        if let Ok(mut gh) = ov_mgr.last_game_hwnd.lock() {
                            *gh = g.hwnd;
                        }
                    }

                    let (rt_snap, rt_changed, game_just_exited) = {
                        let mut rt = in_cab_rt_arc.lock().unwrap();
                        let was_detected = prev_game_detected;
                        let detected = game_opt.is_some();
                        let fg = game_opt.map(|g| g.is_foreground).unwrap_or(false);
                        let (gx, gy, gw, gh) = game_opt
                            .map(|g| (g.x, g.y, g.width, g.height))
                            .unwrap_or((rt.game_rect_x, rt.game_rect_y, rt.game_rect_width, rt.game_rect_height));
                        let changed = detected != prev_game_detected
                            || fg != prev_game_fg
                            || dx11_nav != prev_dx11_nav
                            || (detected && prev_game_rect != Some((gx, gy, gw, gh)));
                        rt.game_detected = detected;
                        rt.game_foreground = fg;
                        rt.game_rect_x = gx;
                        rt.game_rect_y = gy;
                        rt.game_rect_width = gw;
                        rt.game_rect_height = gh;
                        rt.dx11_nav_displaying = dx11_nav;
                        prev_game_detected = detected;
                        prev_game_fg = fg;
                        prev_dx11_nav = dx11_nav;
                        if detected {
                            prev_game_rect = Some((gx, gy, gw, gh));
                        }
                        (rt.clone(), changed, was_detected && !detected)
                    };

                    if rt_changed {
                        let _ = app.emit("in_cab_runtime_changed", &rt_snap);
                    }

                    // Restore normal 800x480 interactive desktop window when the game exits
                    // while in-cab mode is enabled, so the window is never stranded click-through.
                    if in_cab_cfg.enabled && game_just_exited {
                        let next_ov = {
                            let mut guard = state_arc.lock().unwrap();
                            guard.enabled = false;
                            guard.click_through = false;
                            guard.always_on_top = false;
                            guard.clone()
                        };
                        let wmgr = app.state::<crate::window_mode::WindowModeManager>();
                        wmgr.restoring.store(true, std::sync::atomic::Ordering::SeqCst);
                        let _ = apply_overlay_to_window(&app, &next_ov);
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.set_ignore_cursor_events(false);
                            set_windows_no_activate(&win, false);
                            let _ = win.set_resizable(true);
                            let _ = win.set_decorations(true);
                            restore_windows_decorations(&win);
                            let _ = win.set_shadow(true);
                            let _ = win.set_size(Size::Physical(PhysicalSize::new(800, 480)));
                            if let Ok(Some(primary)) = win.primary_monitor() {
                                let mp = *primary.position();
                                let ms = *primary.size();
                                let cx = mp.x + ((ms.width as i32 - 800) / 2).max(0);
                                let cy = mp.y + ((ms.height as i32 - 480) / 2).max(0);
                                let _ = win.set_position(Position::Physical(PhysicalPosition::new(cx, cy)));
                            }
                            let _ = win.show();
                        }
                        wmgr.restoring.store(false, std::sync::atomic::Ordering::SeqCst);
                    } else if in_cab_cfg.enabled && in_cab_cfg.auto_show_with_game && !rt_snap.interaction_mode && !rt_snap.placement_mode {
                        let hide_for_dx11 = should_hide_native_overlay_for_dx11(
                            dx11_nav,
                            in_cab_cfg.hide_overlay_when_dx11_nav_active,
                            false,
                            false,
                        );
                        if rt_changed {
                            if hide_for_dx11 {
                                park_window_for_dx11_capture(&app);
                            } else if let Some(g) = game_opt {
                                if g.is_foreground && rt_snap.visible {
                                    position_window_to_game_or_monitor(&app, Some(g));
                                    let next_ov = {
                                        let mut guard = state_arc.lock().unwrap();
                                        guard.enabled = true;
                                        guard.always_on_top = true;
                                        guard.click_through = true;
                                        guard.clone()
                                    };
                                    let _ = apply_overlay_to_window(&app, &next_ov);
                                } else if !g.is_foreground {
                                    if let Some(win) = app.get_webview_window("main") {
                                        let _ = win.set_always_on_top(false);
                                        move_window_behind_game(&win);
                                    }
                                }
                            }
                        }
                    }
                }

                // Re-assert HWND_TOPMOST about once per second while native overlay is actively visible
                if topmost_tick % 25 == 0 && in_cab_cfg.enabled {
                    let rt_snap = in_cab_rt_arc.lock().map(|g| g.clone()).unwrap_or_default();
                    let hide_for_dx11 = should_hide_native_overlay_for_dx11(
                        rt_snap.dx11_nav_displaying,
                        in_cab_cfg.hide_overlay_when_dx11_nav_active,
                        rt_snap.interaction_mode,
                        rt_snap.placement_mode,
                    );
                    if rt_snap.visible
                        && !hide_for_dx11
                        && (rt_snap.game_foreground || rt_snap.interaction_mode || rt_snap.placement_mode)
                    {
                        if let Some(win) = app.get_webview_window("main") {
                            enforce_windows_topmost(&win);
                        }
                    }
                }

                let context_active = is_hotkey_context_active();

                // Configurable interaction mode hotkey (default Alt+T)
                let interact_now = parse_hotkey(&in_cab_cfg.interact_hotkey)
                    .map(|hk| is_pressed(&hk))
                    .unwrap_or(false);
                if should_trigger_overlay_hotkey(context_active, interact_now, prev_interact) {
                    let ov_enabled = state_arc.lock().map(|g| g.enabled).unwrap_or(false);
                    if in_cab_cfg.enabled {
                        let currently_interacting =
                            in_cab_rt_arc.lock().map(|g| g.interaction_mode).unwrap_or(false);
                        if currently_interacting {
                            let _ = exit_in_game_interaction_internal(&app);
                        } else {
                            let _ = enter_in_game_interaction_internal(&app, None);
                        }
                    } else if ov_enabled {
                        let _ = toggle_click_through_internal(&app);
                    }
                }
                prev_interact = interact_now;

                // Configurable visibility toggle hotkey (default Alt+H)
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
                            guard.interaction_mode = false;
                            guard.interaction_pinned = false;
                        }
                        guard.clone()
                    };
                    let next_ov = {
                        let mut guard = state_arc.lock().unwrap();
                        guard.enabled = true;
                        guard.always_on_top = next_rt.visible;
                        guard.click_through = compute_in_cab_click_through(
                            next_rt.visible,
                            next_rt.placement_mode,
                            next_rt.interaction_mode,
                        );
                        guard.clone()
                    };
                    let _ = apply_overlay_to_window(&app, &next_ov);
                    let _ = app.emit("in_cab_runtime_changed", &next_rt);
                }
                prev_toggle_vis = vis_now;

                // Configurable placement mode hotkey (default Alt+P)
                let place_now = parse_hotkey(&in_cab_cfg.placement_mode_hotkey)
                    .map(|hk| is_pressed(&hk))
                    .unwrap_or(false);
                if should_trigger_overlay_hotkey(context_active, place_now, prev_placement)
                    && in_cab_cfg.enabled
                {
                    let entering = {
                        let mut guard = in_cab_rt_arc.lock().unwrap();
                        guard.placement_mode = !guard.placement_mode;
                        if guard.placement_mode {
                            guard.visible = true;
                            guard.interaction_mode = false;
                            guard.interaction_pinned = false;
                        }
                        guard.placement_mode
                    };
                    let next_rt = in_cab_rt_arc.lock().unwrap().clone();
                    if entering {
                        let g = game_opt.or_else(find_running_game_window);
                        position_window_to_game_or_monitor(&app, g);
                    }
                    let next_ov = {
                        let mut guard = state_arc.lock().unwrap();
                        guard.enabled = true;
                        guard.always_on_top = true;
                        guard.click_through = compute_in_cab_click_through(
                            next_rt.visible,
                            next_rt.placement_mode,
                            next_rt.interaction_mode,
                        );
                        guard.clone()
                    };
                    let _ = apply_overlay_to_window(&app, &next_ov);
                    if entering {
                        if let Some(win) = app.get_webview_window("main") {
                            if let Ok(hwnd_raw) = win.hwnd() {
                                focus_window_reliably(hwnd_raw.0 as isize);
                            }
                        }
                    } else {
                        let ov_mgr = app.state::<OverlayManager>();
                        let gh = find_running_game_window()
                            .map(|g| g.hwnd)
                            .or_else(|| ov_mgr.last_game_hwnd.lock().ok().map(|h| *h))
                            .unwrap_or(0);
                        if gh != 0 {
                            focus_window_reliably(gh);
                        }
                    }
                    let _ = app.emit("in_cab_runtime_changed", &next_rt);
                }
                prev_placement = place_now;

                // Configurable DX11 nav RT target cycle hotkey (default Alt+N)
                let cycle_now = parse_hotkey(&in_cab_cfg.cycle_nav_target_hotkey)
                    .map(|hk| is_pressed(&hk))
                    .unwrap_or(false);
                if should_trigger_overlay_hotkey(context_active, cycle_now, prev_cycle_nav) {
                    let bridge = app.state::<crate::in_game_bridge::InGameBridgeManager>();
                    bump_nav_cycle_seq(&bridge.options);
                }
                prev_cycle_nav = cycle_now;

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
        assert!(!compute_in_cab_click_through(true, true, false));
        assert!(!compute_in_cab_click_through(true, false, true));
        assert!(!compute_in_cab_click_through(true, true, true));
        assert!(compute_in_cab_click_through(true, false, false));
        assert!(compute_in_cab_click_through(false, false, false));
        assert!(compute_in_cab_click_through(false, true, false));
        assert!(compute_in_cab_click_through(false, false, true));
    }

    #[test]
    fn should_hide_native_overlay_for_dx11_respects_interaction_and_placement() {
        assert!(should_hide_native_overlay_for_dx11(true, true, false, false));
        assert!(!should_hide_native_overlay_for_dx11(true, true, true, false));
        assert!(!should_hide_native_overlay_for_dx11(true, true, false, true));
        assert!(!should_hide_native_overlay_for_dx11(true, false, false, false));
        assert!(!should_hide_native_overlay_for_dx11(false, true, false, false));
    }

    #[test]
    fn parse_scs_fullscreen_exclusive_parses_config_cfg() {
        assert_eq!(parse_scs_fullscreen_exclusive("uset r_fullscreen \"1\"\n"), Some(true));
        assert_eq!(parse_scs_fullscreen_exclusive("uset r_fullscreen \"0\"\n"), Some(false));
        assert_eq!(parse_scs_fullscreen_exclusive("uset r_mode_width \"1920\"\n"), None);
    }

    #[test]
    fn migrate_legacy_in_cab_hotkeys_updates_default_trio_only() {
        let mut legacy = InCabConfig {
            toggle_visible_hotkey: "F8".to_string(),
            placement_mode_hotkey: "F9".to_string(),
            interact_hotkey: "Ctrl+1".to_string(),
            hotkey_schema_version: 0,
            ..InCabConfig::default()
        };
        assert!(crate::telemetry::migrate_legacy_in_cab_hotkeys(&mut legacy));
        assert_eq!(legacy.toggle_visible_hotkey, "Alt+H");
        assert_eq!(legacy.placement_mode_hotkey, "Alt+P");
        assert_eq!(legacy.interact_hotkey, "Alt+T");
        assert_eq!(legacy.hotkey_schema_version, 2);
        assert!(!crate::telemetry::migrate_legacy_in_cab_hotkeys(&mut legacy));

        let mut custom = InCabConfig {
            toggle_visible_hotkey: "F10".to_string(),
            placement_mode_hotkey: "F9".to_string(),
            interact_hotkey: "Ctrl+1".to_string(),
            hotkey_schema_version: 0,
            ..InCabConfig::default()
        };
        assert!(crate::telemetry::migrate_legacy_in_cab_hotkeys(&mut custom));
        assert_eq!(custom.toggle_visible_hotkey, "F10");
        assert_eq!(custom.placement_mode_hotkey, "F9");
        assert_eq!(custom.interact_hotkey, "Ctrl+1");
        assert_eq!(custom.hotkey_schema_version, 2);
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

    #[test]
    fn bump_nav_cycle_seq_increments_and_wraps() {
        let options = Mutex::new(crate::in_game_bridge::InGameRenderOptions::default());
        assert_eq!(options.lock().unwrap().nav_cycle_seq, 0);

        bump_nav_cycle_seq(&options);
        assert_eq!(options.lock().unwrap().nav_cycle_seq, 1);

        options.lock().unwrap().nav_cycle_seq = u32::MAX;
        bump_nav_cycle_seq(&options);
        assert_eq!(options.lock().unwrap().nav_cycle_seq, 0);
    }
}
