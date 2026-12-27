use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, State};

pub const FRAME_MAGIC: u32 = 0x454A_5453; // "EJTS"
pub const INPUT_MAGIC: u32 = 0x454A_494E; // "EJIN"
pub const IPC_VERSION: u32 = 1;
pub const FRAME_WIDTH: u32 = 800;
pub const FRAME_HEIGHT: u32 = 480;
pub const FRAME_BYTES: usize = (FRAME_WIDTH * FRAME_HEIGHT * 4) as usize;
pub const INPUT_RING_SIZE: usize = 32;

pub const FLAG_NAV_EMBED_ENABLED: u32 = 1 << 0;
pub const FLAG_EXTRA_SCREEN_HINT: u32 = 1 << 1;
pub const FLAG_POWERED_OFF: u32 = 1 << 2;
pub const FLAG_NIGHT_DIMMER: u32 = 1 << 3;

pub const COMPAT_OVERWOLF_DETECTED: u32 = 1 << 0;
pub const COMPAT_DX11_FAULTED: u32 = 1 << 1;
pub const COMPAT_HOOK_DELAYED: u32 = 1 << 2;
pub const COMPAT_WARMUP_DONE: u32 = 1 << 3;
pub const COMPAT_THIRD_PARTY_OVERLAY: u32 = 1 << 4;

pub const OVERLAY_MASK_OVERWOLF: u32 = 1 << 0;
pub const OVERLAY_MASK_TRUCKERSMP: u32 = 1 << 1;
pub const OVERLAY_MASK_RESHADE: u32 = 1 << 2;
pub const OVERLAY_MASK_OBS: u32 = 1 << 3;
pub const OVERLAY_MASK_RTSS: u32 = 1 << 4;
pub const OVERLAY_MASK_DISCORD: u32 = 1 << 5;
pub const OVERLAY_MASK_STEAM: u32 = 1 << 6;
pub const OVERLAY_MASK_SPECIALK: u32 = 1 << 7;

pub fn decode_overlay_mask(mask: u32) -> Vec<String> {
    let entries = [
        (OVERLAY_MASK_OVERWOLF, "Overwolf"),
        (OVERLAY_MASK_TRUCKERSMP, "TruckersMP"),
        (OVERLAY_MASK_RESHADE, "ReShade"),
        (OVERLAY_MASK_OBS, "OBS"),
        (OVERLAY_MASK_RTSS, "RTSS"),
        (OVERLAY_MASK_DISCORD, "Discord"),
        (OVERLAY_MASK_STEAM, "Steam"),
        (OVERLAY_MASK_SPECIALK, "SpecialK"),
    ];
    entries
        .iter()
        .filter_map(|(bit, name)| {
            if (mask & *bit) != 0 {
                Some((*name).to_string())
            } else {
                None
            }
        })
        .collect()
}

pub fn compute_clamped_crop_rect(
    src_w: i32,
    src_h: i32,
    crop: Option<(i32, i32, i32, i32)>,
) -> (i32, i32, i32, i32) {
    if src_w <= 0 || src_h <= 0 {
        return (0, 0, 0, 0);
    }
    let Some((x, y, w, h)) = crop else {
        return (0, 0, src_w, src_h);
    };
    if w < 16 || h < 16 {
        return (0, 0, src_w, src_h);
    }
    let cx = x.clamp(0, src_w - 1);
    let cy = y.clamp(0, src_h - 1);
    let cw = w.clamp(1, src_w - cx);
    let ch = h.clamp(1, src_h - cy);
    (cx, cy, cw, ch)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientCropRect {
    pub win_w: i32,
    pub win_h: i32,
    pub crop_x: i32,
    pub crop_y: i32,
    pub crop_w: i32,
    pub crop_h: i32,
}

pub fn compute_client_crop_rect(
    win_left: i32,
    win_top: i32,
    win_right: i32,
    win_bottom: i32,
    client_screen_left: i32,
    client_screen_top: i32,
    client_w: i32,
    client_h: i32,
) -> Option<ClientCropRect> {
    let win_w = win_right - win_left;
    let win_h = win_bottom - win_top;
    if win_w <= 0 || win_h <= 0 || client_w <= 0 || client_h <= 0 {
        return None;
    }
    let crop_x = (client_screen_left - win_left).clamp(0, win_w - 1);
    let crop_y = (client_screen_top - win_top).clamp(0, win_h - 1);
    let crop_w = client_w.min(win_w - crop_x);
    let crop_h = client_h.min(win_h - crop_y);
    if crop_w <= 0 || crop_h <= 0 {
        return None;
    }
    Some(ClientCropRect {
        win_w,
        win_h,
        crop_x,
        crop_y,
        crop_w,
        crop_h,
    })
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SharedFrameHeader {
    pub magic: u32,
    pub version: u32,
    pub width: u32,
    pub height: u32,
    pub frame_seq: u32,
    pub active_slot: u32,
    pub flags: u32,
    pub desired_rt_index: i32,
    pub game_heartbeat_ms: u64,
    pub dx11_hook_active: u32,
    pub detected_rt_count: u32,
    pub active_rt_width: u32,
    pub active_rt_height: u32,
    pub active_rt_index: i32,
    pub extra_visible: u32,
    pub placement_mode: u32,
    pub touch_mode: u32,
    pub nav_cycle_seq: u32,
    pub extra_reset_seq: u32,
    pub om_hook_hits: u32,
    pub nav_draw_count: u32,
    pub reserved: [u32; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SharedInputEvent {
    pub seq: u32,
    pub kind: u32,
    pub x_norm: f32,
    pub y_norm: f32,
    pub wheel_delta: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SharedInputRing {
    pub magic: u32,
    pub write_seq: u32,
    pub events: [SharedInputEvent; INPUT_RING_SIZE],
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct InGameRenderStatus {
    pub dx11_hook_active: bool,
    pub dx11_plugin_enabled: bool,
    pub nav_embed_enabled: bool,
    pub detected_rt_count: u32,
    pub active_rt_index: i32,
    pub active_rt_width: u32,
    pub active_rt_height: u32,
    pub active_rt_format: u32,
    pub active_rt_score: u32,
    pub desired_rt_index: i32,
    pub extra_visible: bool,
    pub placement_mode: bool,
    pub touch_mode: bool,
    pub om_hook_hits: u32,
    pub nav_draw_count: u32,
    pub frames_sent: u32,
    pub window_minimized: bool,
    pub overwolf_detected: bool,
    pub dx11_faulted: bool,
    pub hook_delayed: bool,
    pub detected_overlay_mask: u32,
    pub detected_overlays: Vec<String>,
    pub bridge_error: Option<String>,
}

impl Default for InGameRenderStatus {
    fn default() -> Self {
        Self {
            dx11_hook_active: false,
            dx11_plugin_enabled: true,
            nav_embed_enabled: true,
            detected_rt_count: 0,
            active_rt_index: -1,
            active_rt_width: 0,
            active_rt_height: 0,
            active_rt_format: 0,
            active_rt_score: 0,
            desired_rt_index: -1,
            extra_visible: false,
            placement_mode: false,
            touch_mode: false,
            om_hook_hits: 0,
            nav_draw_count: 0,
            frames_sent: 0,
            window_minimized: false,
            overwolf_detected: false,
            dx11_faulted: false,
            hook_delayed: false,
            detected_overlay_mask: 0,
            detected_overlays: Vec::new(),
            bridge_error: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct InGamePointerEvent {
    pub seq: u32,
    pub kind: u32,
    pub x_norm: f32,
    pub y_norm: f32,
    pub wheel_delta: i32,
}

pub struct InGameRenderOptions {
    pub dx11_plugin_enabled: bool,
    pub nav_embed_enabled: bool,
    pub powered_off: bool,
    pub night_dimmer: bool,
    pub nav_cycle_seq: u32,
    pub extra_reset_seq: u32,
    pub rt_select_seq: u32,
    pub requested_rt_index: i32,
    pub crop_rect: Option<(i32, i32, i32, i32)>,
}

impl Default for InGameRenderOptions {
    fn default() -> Self {
        Self {
            dx11_plugin_enabled: true,
            nav_embed_enabled: true,
            powered_off: false,
            night_dimmer: true,
            nav_cycle_seq: 0,
            extra_reset_seq: 0,
            rt_select_seq: 0,
            requested_rt_index: -1,
            crop_rect: None,
        }
    }
}

pub struct InGameBridgeManager {
    pub options: Arc<Mutex<InGameRenderOptions>>,
    pub status: Arc<Mutex<InGameRenderStatus>>,
}

impl Default for InGameBridgeManager {
    fn default() -> Self {
        Self {
            options: Arc::new(Mutex::new(InGameRenderOptions::default())),
            status: Arc::new(Mutex::new(InGameRenderStatus::default())),
        }
    }
}

pub fn build_render_flags(nav_embed_enabled: bool, powered_off: bool, night_dimmer: bool) -> u32 {
    let mut flags = 0u32;
    if nav_embed_enabled {
        flags |= FLAG_NAV_EMBED_ENABLED;
    }
    if powered_off {
        flags |= FLAG_POWERED_OFF;
    }
    if night_dimmer {
        flags |= FLAG_NIGHT_DIMMER;
    }
    flags
}

#[tauri::command]
pub fn get_in_game_render_status(mgr: State<'_, InGameBridgeManager>) -> InGameRenderStatus {
    mgr.status.lock().map(|g| g.clone()).unwrap_or_default()
}

#[tauri::command]
pub fn set_in_game_render_options(
    mgr: State<'_, InGameBridgeManager>,
    nav_embed_enabled: bool,
    powered_off: bool,
    night_dimmer: bool,
    dx11_plugin_enabled: Option<bool>,
) -> Result<InGameRenderStatus, String> {
    let mut opts = mgr.options.lock().map_err(|e| e.to_string())?;
    opts.nav_embed_enabled = nav_embed_enabled;
    opts.powered_off = powered_off;
    opts.night_dimmer = night_dimmer;
    if let Some(enabled) = dx11_plugin_enabled {
        opts.dx11_plugin_enabled = enabled;
    }
    drop(opts);

    let mut st = mgr.status.lock().map_err(|e| e.to_string())?;
    st.nav_embed_enabled = nav_embed_enabled;
    if let Some(enabled) = dx11_plugin_enabled {
        st.dx11_plugin_enabled = enabled;
    }
    Ok(st.clone())
}

#[tauri::command]
pub fn cycle_in_game_nav_target(
    mgr: State<'_, InGameBridgeManager>,
) -> Result<InGameRenderStatus, String> {
    let mut opts = mgr.options.lock().map_err(|e| e.to_string())?;
    opts.nav_cycle_seq = opts.nav_cycle_seq.wrapping_add(1);
    drop(opts);

    mgr.status
        .lock()
        .map(|g| g.clone())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reset_in_game_extra_screen(
    mgr: State<'_, InGameBridgeManager>,
) -> Result<InGameRenderStatus, String> {
    let mut opts = mgr.options.lock().map_err(|e| e.to_string())?;
    opts.extra_reset_seq = opts.extra_reset_seq.wrapping_add(1);
    drop(opts);

    mgr.status
        .lock()
        .map(|g| g.clone())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn select_in_game_nav_target(
    mgr: State<'_, InGameBridgeManager>,
    rt_index: i32,
) -> Result<InGameRenderStatus, String> {
    let clamped = if rt_index < -2 { -1 } else { rt_index };
    let mut opts = mgr.options.lock().map_err(|e| e.to_string())?;
    opts.requested_rt_index = clamped;
    opts.rt_select_seq = opts.rt_select_seq.wrapping_add(1);
    drop(opts);

    let mut st = mgr.status.lock().map_err(|e| e.to_string())?;
    st.desired_rt_index = clamped;
    Ok(st.clone())
}

#[tauri::command]
pub fn set_in_game_capture_crop(
    mgr: State<'_, InGameBridgeManager>,
    x: Option<i32>,
    y: Option<i32>,
    width: Option<i32>,
    height: Option<i32>,
) -> Result<(), String> {
    let mut opts = mgr.options.lock().map_err(|e| e.to_string())?;
    opts.crop_rect = match (x, y, width, height) {
        (Some(cx), Some(cy), Some(cw), Some(ch)) if cw >= 16 && ch >= 16 => Some((cx, cy, cw, ch)),
        _ => None,
    };
    Ok(())
}

pub fn spawn_in_game_bridge_loop(
    app: AppHandle,
    options_arc: Arc<Mutex<InGameRenderOptions>>,
    status_arc: Arc<Mutex<InGameRenderStatus>>,
) {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::c_void;
        use std::mem::size_of;
        use std::ptr::null_mut;
        use std::time::Duration;
        use tauri::{Emitter, Manager};

        #[repr(C)]
        struct Rect {
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
        }

        #[repr(C)]
        struct BitmapInfoHeader {
            bi_size: u32,
            bi_width: i32,
            bi_height: i32,
            bi_planes: u16,
            bi_bit_count: u16,
            bi_compression: u32,
            bi_size_image: u32,
            bi_x_pels_per_meter: i32,
            bi_y_pels_per_meter: i32,
            bi_clr_used: u32,
            bi_clr_important: u32,
        }

        #[repr(C)]
        struct BitmapInfo {
            bmi_header: BitmapInfoHeader,
            bmi_colors: [u32; 1],
        }

        #[repr(C)]
        struct SecurityDescriptor([u64; 8]);

        #[repr(C)]
        struct SecurityAttributes {
            n_length: u32,
            lp_security_descriptor: *mut c_void,
            b_inherit_handle: i32,
        }

        #[link(name = "advapi32")]
        extern "system" {
            fn InitializeSecurityDescriptor(
                p_security_descriptor: *mut c_void,
                dw_revision: u32,
            ) -> i32;
            fn SetSecurityDescriptorDacl(
                p_security_descriptor: *mut c_void,
                b_dacl_present: i32,
                p_dacl: *mut c_void,
                b_dacl_defaulted: i32,
            ) -> i32;
        }

        #[link(name = "kernel32")]
        extern "system" {
            fn CreateFileMappingW(
                hFile: *mut c_void,
                lpFileMappingAttributes: *mut c_void,
                flProtect: u32,
                dwMaximumSizeHigh: u32,
                dwMaximumSizeLow: u32,
                lpName: *const u16,
            ) -> *mut c_void;
            fn MapViewOfFile(
                hFileMappingObject: *mut c_void,
                dwDesiredAccess: u32,
                dwFileOffsetHigh: u32,
                dwFileOffsetLow: u32,
                dwNumberOfBytesToMap: usize,
            ) -> *mut c_void;
            fn UnmapViewOfFile(lpBaseAddress: *const c_void) -> i32;
            fn CloseHandle(hObject: *mut c_void) -> i32;
            fn GetTickCount64() -> u64;
        }

        #[repr(C)]
        struct Point {
            x: i32,
            y: i32,
        }

        #[link(name = "user32")]
        extern "system" {
            fn GetClientRect(hWnd: *mut c_void, lpRect: *mut Rect) -> i32;
            fn GetWindowRect(hWnd: *mut c_void, lpRect: *mut Rect) -> i32;
            fn ClientToScreen(hWnd: *mut c_void, lpPoint: *mut Point) -> i32;
            fn IsIconic(hWnd: *mut c_void) -> i32;
            fn GetDC(hWnd: *mut c_void) -> *mut c_void;
            fn ReleaseDC(hWnd: *mut c_void, hDC: *mut c_void) -> i32;
            fn PrintWindow(hWnd: *mut c_void, hdcBlt: *mut c_void, nFlags: u32) -> i32;
        }

        #[link(name = "gdi32")]
        extern "system" {
            fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
            fn CreateCompatibleBitmap(hdc: *mut c_void, cx: i32, cy: i32) -> *mut c_void;
            fn CreateDIBSection(
                hdc: *mut c_void,
                pbmi: *const BitmapInfo,
                usage: u32,
                ppvBits: *mut *mut c_void,
                hSection: *mut c_void,
                offset: u32,
            ) -> *mut c_void;
            fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
            fn DeleteObject(ho: *mut c_void) -> i32;
            fn DeleteDC(hdc: *mut c_void) -> i32;
            fn SetStretchBltMode(hdc: *mut c_void, mode: i32) -> i32;
            fn StretchBlt(
                hdcDest: *mut c_void,
                xDest: i32,
                yDest: i32,
                wDest: i32,
                hDest: i32,
                hdcSrc: *mut c_void,
                xSrc: i32,
                ySrc: i32,
                wSrc: i32,
                hSrc: i32,
                rop: u32,
            ) -> i32;
        }

        const INVALID_HANDLE_VALUE: isize = -1;
        const PAGE_READWRITE: u32 = 0x04;
        const FILE_MAP_ALL_ACCESS: u32 = 0x000F_001F;
        const SECURITY_DESCRIPTOR_REVISION: u32 = 1;
        const PW_CLIENTONLY: u32 = 0x0000_0001;
        const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
        const SRCCOPY: u32 = 0x00CC_0020;
        const HALFTONE: i32 = 4;

        struct GdiCache {
            dim: Option<GdiCaptureDimensions>,
            src_dc: *mut c_void,
            src_bmp: *mut c_void,
            old_src: *mut c_void,
            dst_dc: *mut c_void,
            dst_bmp: *mut c_void,
            old_dst: *mut c_void,
            dib_bits: *mut c_void,
        }

        impl GdiCache {
            fn new() -> Self {
                Self {
                    dim: None,
                    src_dc: null_mut(),
                    src_bmp: null_mut(),
                    old_src: null_mut(),
                    dst_dc: null_mut(),
                    dst_bmp: null_mut(),
                    old_dst: null_mut(),
                    dib_bits: null_mut(),
                }
            }

            unsafe fn release(&mut self) {
                if !self.dst_dc.is_null() && !self.old_dst.is_null() {
                    SelectObject(self.dst_dc, self.old_dst);
                }
                if !self.src_dc.is_null() && !self.old_src.is_null() {
                    SelectObject(self.src_dc, self.old_src);
                }
                if !self.dst_bmp.is_null() {
                    DeleteObject(self.dst_bmp);
                }
                if !self.dst_dc.is_null() {
                    DeleteDC(self.dst_dc);
                }
                if !self.src_bmp.is_null() {
                    DeleteObject(self.src_bmp);
                }
                if !self.src_dc.is_null() {
                    DeleteDC(self.src_dc);
                }
                self.dim = None;
                self.src_dc = null_mut();
                self.src_bmp = null_mut();
                self.old_src = null_mut();
                self.dst_dc = null_mut();
                self.dst_bmp = null_mut();
                self.old_dst = null_mut();
                self.dib_bits = null_mut();
            }

            unsafe fn ensure(
                &mut self,
                hwnd: *mut c_void,
                src_w: i32,
                src_h: i32,
                bmi: &BitmapInfo,
            ) -> bool {
                if let Some(dim) = self.dim {
                    if !dim.needs_reallocate(src_w, src_h)
                        && !self.src_dc.is_null()
                        && !self.dst_dc.is_null()
                        && !self.dib_bits.is_null()
                    {
                        return true;
                    }
                }
                self.release();
                let wnd_dc = GetDC(hwnd);
                if wnd_dc.is_null() {
                    return false;
                }
                let src_dc = CreateCompatibleDC(wnd_dc);
                let src_bmp = CreateCompatibleBitmap(wnd_dc, src_w, src_h);
                let dst_dc = CreateCompatibleDC(wnd_dc);
                let mut dib_bits: *mut c_void = null_mut();
                let dst_bmp = CreateDIBSection(
                    wnd_dc,
                    bmi,
                    0,
                    &mut dib_bits,
                    null_mut(),
                    0,
                );
                ReleaseDC(hwnd, wnd_dc);

                if src_dc.is_null()
                    || src_bmp.is_null()
                    || dst_dc.is_null()
                    || dst_bmp.is_null()
                    || dib_bits.is_null()
                {
                    if !dst_bmp.is_null() {
                        DeleteObject(dst_bmp);
                    }
                    if !dst_dc.is_null() {
                        DeleteDC(dst_dc);
                    }
                    if !src_bmp.is_null() {
                        DeleteObject(src_bmp);
                    }
                    if !src_dc.is_null() {
                        DeleteDC(src_dc);
                    }
                    return false;
                }

                self.old_src = SelectObject(src_dc, src_bmp);
                self.old_dst = SelectObject(dst_dc, dst_bmp);
                SetStretchBltMode(dst_dc, HALFTONE);
                self.src_dc = src_dc;
                self.src_bmp = src_bmp;
                self.dst_dc = dst_dc;
                self.dst_bmp = dst_bmp;
                self.dib_bits = dib_bits;
                self.dim = Some(GdiCaptureDimensions { src_w, src_h });
                true
            }
        }

        impl Drop for GdiCache {
            fn drop(&mut self) {
                unsafe {
                    self.release();
                }
            }
        }

        std::thread::spawn(move || {
            let frame_total_size = size_of::<SharedFrameHeader>() + FRAME_BYTES * 2;
            let frame_name: Vec<u16> = "Local\\ENJOY_DTS_FRAME_V1\0".encode_utf16().collect();
            let input_name: Vec<u16> = "Local\\ENJOY_DTS_INPUT_V1\0".encode_utf16().collect();

            let mut retries = 0;
            let (frame_map, frame_ptr, input_map, input_ptr) = loop {
                if retries >= 10 {
                    if let Ok(mut st) = status_arc.lock() {
                        st.bridge_error = Some("共有メモリの初期化に失敗しました: 最大試行回数を超えました".to_string());
                    }
                    return;
                }
                retries += 1;
                let mut sd = SecurityDescriptor([0u64; 8]);
                let mut sa = SecurityAttributes {
                    n_length: size_of::<SecurityAttributes>() as u32,
                    lp_security_descriptor: null_mut(),
                    b_inherit_handle: 0,
                };
                // セキュリティ記述子の初期化と DACL 設定。
                // いずれかが失敗した場合は、意図しないアクセス権 (既定 DACL への
                // サイレントなフォールバック) で共有メモリを作成しないよう、
                // エラーを記録して作成をスキップし再試行する (fail-closed)。
                let sd_ptr = &mut sd as *mut SecurityDescriptor as *mut c_void;
                let sd_result: Result<(), String> = unsafe {
                    if InitializeSecurityDescriptor(sd_ptr, SECURITY_DESCRIPTOR_REVISION) == 0 {
                        Err(format!(
                            "InitializeSecurityDescriptor に失敗しました: {}",
                            std::io::Error::last_os_error()
                        ))
                    } else if SetSecurityDescriptorDacl(sd_ptr, 1, null_mut(), 0) == 0 {
                        Err(format!(
                            "SetSecurityDescriptorDacl に失敗しました: {}",
                            std::io::Error::last_os_error()
                        ))
                    } else {
                        Ok(())
                    }
                };
                if let Err(msg) = sd_result {
                    if let Ok(mut st) = status_arc.lock() {
                        st.bridge_error = Some(format!(
                            "共有メモリのセキュリティ属性の設定に失敗しました: {}",
                            msg
                        ));
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
                sa.lp_security_descriptor = sd_ptr;
                let sa_ptr = &mut sa as *mut SecurityAttributes as *mut c_void;

                let frame_map = unsafe {
                    CreateFileMappingW(
                        INVALID_HANDLE_VALUE as *mut c_void,
                        sa_ptr,
                        PAGE_READWRITE,
                        0,
                        frame_total_size as u32,
                        frame_name.as_ptr(),
                    )
                };
                if frame_map.is_null() {
                    let err = std::io::Error::last_os_error();
                    if let Ok(mut st) = status_arc.lock() {
                        st.bridge_error = Some(format!(
                            "共有メモリの作成に失敗しました: {}",
                            err
                        ));
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
                let frame_ptr = unsafe {
                    MapViewOfFile(frame_map, FILE_MAP_ALL_ACCESS, 0, 0, frame_total_size)
                } as *mut u8;
                if frame_ptr.is_null() {
                    let err = std::io::Error::last_os_error();
                    unsafe {
                        CloseHandle(frame_map);
                    }
                    if let Ok(mut st) = status_arc.lock() {
                        st.bridge_error = Some(format!(
                            "共有メモリのマッピングに失敗しました: {}",
                            err
                        ));
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }

                let input_map = unsafe {
                    CreateFileMappingW(
                        INVALID_HANDLE_VALUE as *mut c_void,
                        sa_ptr,
                        PAGE_READWRITE,
                        0,
                        size_of::<SharedInputRing>() as u32,
                        input_name.as_ptr(),
                    )
                };
                let input_ptr = if !input_map.is_null() {
                    (unsafe {
                        MapViewOfFile(
                            input_map,
                            FILE_MAP_ALL_ACCESS,
                            0,
                            0,
                            size_of::<SharedInputRing>(),
                        )
                    }) as *mut SharedInputRing
                } else {
                    null_mut()
                };

                if let Ok(mut st) = status_arc.lock() {
                    st.bridge_error = None;
                }
                break (frame_map, frame_ptr, input_map, input_ptr);
            };

            let _ = (frame_map, input_map);

            let hdr = frame_ptr as *mut SharedFrameHeader;
            unsafe {
                if (*hdr).magic != FRAME_MAGIC {
                    std::ptr::write_bytes(hdr, 0, 1);
                    (*hdr).magic = FRAME_MAGIC;
                    (*hdr).version = IPC_VERSION;
                    (*hdr).width = FRAME_WIDTH;
                    (*hdr).height = FRAME_HEIGHT;
                    (*hdr).flags = FLAG_NAV_EMBED_ENABLED | FLAG_NIGHT_DIMMER;
                    (*hdr).desired_rt_index = -1;
                    (*hdr).active_rt_index = -1;
                }
            }

            let mut last_input_seq: u32 = 0;
            let mut local_frame_seq: u32 = 0;
            let mut gdi_cache = GdiCache::new();

            let bmi = BitmapInfo {
                bmi_header: BitmapInfoHeader {
                    bi_size: size_of::<BitmapInfoHeader>() as u32,
                    bi_width: FRAME_WIDTH as i32,
                    bi_height: -(FRAME_HEIGHT as i32), // top-down BGRA
                    bi_planes: 1,
                    bi_bit_count: 32,
                    bi_compression: 0, // BI_RGB
                    bi_size_image: FRAME_BYTES as u32,
                    bi_x_pels_per_meter: 0,
                    bi_y_pels_per_meter: 0,
                    bi_clr_used: 0,
                    bi_clr_important: 0,
                },
                bmi_colors: [0],
            };

            loop {
                let (
                    dx11_plugin_enabled,
                    nav_on,
                    powered_off,
                    dimmer,
                    nav_cycle_seq,
                    extra_reset_seq,
                    rt_select_seq,
                    requested_rt_index,
                    crop_rect,
                ) = options_arc
                    .lock()
                    .map(|o| {
                        (
                            o.dx11_plugin_enabled,
                            o.nav_embed_enabled,
                            o.powered_off,
                            o.night_dimmer,
                            o.nav_cycle_seq,
                            o.extra_reset_seq,
                            o.rt_select_seq,
                            o.requested_rt_index,
                            o.crop_rect,
                        )
                    })
                    .unwrap_or((true, true, false, true, 0, 0, 0, -1, None));

                let (
                    hook_active,
                    detected_rt_count,
                    active_rt_index,
                    active_rt_width,
                    active_rt_height,
                    active_rt_format,
                    active_rt_score,
                    desired_rt_index,
                    extra_visible,
                    placement_mode,
                    touch_mode,
                    om_hook_hits,
                    nav_draw_count,
                    compat_flags,
                    overlay_mask,
                ) = unsafe {
                    (*hdr).flags = build_render_flags(nav_on, powered_off, dimmer);
                    (*hdr).nav_cycle_seq = nav_cycle_seq;
                    (*hdr).extra_reset_seq = extra_reset_seq;
                    (*hdr).reserved[4] = requested_rt_index as u32;
                    (*hdr).reserved[3] = rt_select_seq;
                    let now_ms = GetTickCount64();
                    let hb = (*hdr).game_heartbeat_ms;
                    let alive =
                        (*hdr).dx11_hook_active != 0 && hb > 0 && now_ms.saturating_sub(hb) <= 3000;
                    (
                        alive,
                        (*hdr).detected_rt_count,
                        (*hdr).active_rt_index,
                        (*hdr).active_rt_width,
                        (*hdr).active_rt_height,
                        (*hdr).reserved[1],
                        (*hdr).reserved[2],
                        (*hdr).desired_rt_index,
                        (*hdr).extra_visible != 0,
                        (*hdr).placement_mode != 0,
                        (*hdr).touch_mode != 0,
                        (*hdr).om_hook_hits,
                        (*hdr).nav_draw_count,
                        (*hdr).reserved[0],
                        (*hdr).reserved[5],
                    )
                };

                let mut minimized = false;
                let capture_active = hook_active && dx11_plugin_enabled;

                // Forward game-side touch pointer events when active
                if capture_active && !input_ptr.is_null() {
                    unsafe {
                        if (*input_ptr).magic == INPUT_MAGIC {
                            let ws = (*input_ptr).write_seq;
                            if ws > last_input_seq {
                                let start = if ws - last_input_seq > INPUT_RING_SIZE as u32 {
                                    ws - INPUT_RING_SIZE as u32 + 1
                                } else {
                                    last_input_seq + 1
                                };
                                for s in start..=ws {
                                    let ev = (*input_ptr).events[(s as usize) % INPUT_RING_SIZE];
                                    if ev.seq == s {
                                        let _ = app.emit(
                                            "in_game_pointer",
                                            InGamePointerEvent {
                                                seq: ev.seq,
                                                kind: ev.kind,
                                                x_norm: ev.x_norm,
                                                y_norm: ev.y_norm,
                                                wheel_delta: ev.wheel_delta,
                                            },
                                        );
                                    }
                                }
                                last_input_seq = ws;
                            }
                        }
                    }
                }

                if capture_active {
                    // Capture main window client area at ~25 FPS while ETS2/ATS DX11 hook is active
                    if let Some(window) = app.get_webview_window("main") {
                        if let Ok(hwnd_raw) = window.hwnd() {
                            let hwnd = hwnd_raw.0 as *mut c_void;
                            unsafe {
                                if IsIconic(hwnd) != 0 {
                                    minimized = true;
                                } else {
                                    let mut rc = Rect {
                                        left: 0,
                                        top: 0,
                                        right: 0,
                                        bottom: 0,
                                    };
                                    let mut win_rc = Rect {
                                        left: 0,
                                        top: 0,
                                        right: 0,
                                        bottom: 0,
                                    };
                                    let mut client_origin = Point { x: 0, y: 0 };
                                    if GetClientRect(hwnd, &mut rc) != 0
                                        && rc.right > rc.left
                                        && rc.bottom > rc.top
                                    {
                                        let client_w = rc.right - rc.left;
                                        let client_h = rc.bottom - rc.top;
                                        let full_crop = if GetWindowRect(hwnd, &mut win_rc) != 0
                                            && ClientToScreen(hwnd, &mut client_origin) != 0
                                        {
                                            compute_client_crop_rect(
                                                win_rc.left,
                                                win_rc.top,
                                                win_rc.right,
                                                win_rc.bottom,
                                                client_origin.x,
                                                client_origin.y,
                                                client_w,
                                                client_h,
                                            )
                                        } else {
                                            None
                                        };

                                        let mut captured_ok = false;
                                        let mut blit_origin_x = 0;
                                        let mut blit_origin_y = 0;
                                        let mut blit_w = client_w;
                                        let mut blit_h = client_h;

                                        if let Some(crop) = full_crop {
                                            if gdi_cache.ensure(hwnd, crop.win_w, crop.win_h, &bmi)
                                                && PrintWindow(
                                                    hwnd,
                                                    gdi_cache.src_dc,
                                                    PW_RENDERFULLCONTENT,
                                                ) != 0
                                            {
                                                captured_ok = true;
                                                blit_origin_x = crop.crop_x;
                                                blit_origin_y = crop.crop_y;
                                                blit_w = crop.crop_w;
                                                blit_h = crop.crop_h;
                                            }
                                        }

                                        if !captured_ok
                                            && gdi_cache.ensure(hwnd, client_w, client_h, &bmi)
                                        {
                                            captured_ok = PrintWindow(
                                                hwnd,
                                                gdi_cache.src_dc,
                                                PW_CLIENTONLY | PW_RENDERFULLCONTENT,
                                            ) != 0
                                                || PrintWindow(
                                                    hwnd,
                                                    gdi_cache.src_dc,
                                                    PW_RENDERFULLCONTENT,
                                                ) != 0;
                                            blit_origin_x = 0;
                                            blit_origin_y = 0;
                                            blit_w = client_w;
                                            blit_h = client_h;
                                        }

                                        if captured_ok {
                                            let (rel_x, rel_y, cw, ch) =
                                                compute_clamped_crop_rect(blit_w, blit_h, crop_rect);
                                            StretchBlt(
                                                gdi_cache.dst_dc,
                                                0,
                                                0,
                                                FRAME_WIDTH as i32,
                                                FRAME_HEIGHT as i32,
                                                gdi_cache.src_dc,
                                                blit_origin_x + rel_x,
                                                blit_origin_y + rel_y,
                                                cw,
                                                ch,
                                                SRCCOPY,
                                            );
                                            let next_slot = ((*hdr).active_slot ^ 1) & 1;
                                            let pixels_base = frame_ptr.add(
                                                size_of::<SharedFrameHeader>()
                                                    + (next_slot as usize) * FRAME_BYTES,
                                            );
                                            std::ptr::copy_nonoverlapping(
                                                gdi_cache.dib_bits as *const u8,
                                                pixels_base,
                                                FRAME_BYTES,
                                            );
                                            std::sync::atomic::fence(
                                                std::sync::atomic::Ordering::Release,
                                            );
                                            (*hdr).active_slot = next_slot;
                                            local_frame_seq = local_frame_seq.wrapping_add(1);
                                            (*hdr).frame_seq = local_frame_seq;
                                        }
                                    } else {
                                        minimized = true;
                                    }
                                }
                            }
                        }
                    }
                }

                if let Ok(mut st) = status_arc.lock() {
                    st.dx11_hook_active = hook_active;
                    st.dx11_plugin_enabled = dx11_plugin_enabled;
                    st.nav_embed_enabled = nav_on;
                    st.detected_rt_count = detected_rt_count;
                    st.active_rt_index = active_rt_index;
                    st.active_rt_width = active_rt_width;
                    st.active_rt_height = active_rt_height;
                    st.active_rt_format = active_rt_format;
                    st.active_rt_score = active_rt_score;
                    st.desired_rt_index = desired_rt_index;
                    st.extra_visible = extra_visible;
                    st.placement_mode = placement_mode;
                    st.touch_mode = touch_mode;
                    st.om_hook_hits = om_hook_hits;
                    st.nav_draw_count = nav_draw_count;
                    st.frames_sent = local_frame_seq;
                    st.window_minimized = minimized;
                    st.overwolf_detected = (compat_flags & COMPAT_OVERWOLF_DETECTED) != 0;
                    st.dx11_faulted = (compat_flags & COMPAT_DX11_FAULTED) != 0;
                    st.hook_delayed = (compat_flags & COMPAT_HOOK_DELAYED) != 0;
                    st.detected_overlay_mask = overlay_mask;
                    st.detected_overlays = decode_overlay_mask(overlay_mask);
                }

                if !capture_active {
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                }

                std::thread::sleep(Duration::from_millis(40));
            }

            #[allow(unreachable_code)]
            unsafe {
                if !input_ptr.is_null() {
                    UnmapViewOfFile(input_ptr as *const c_void);
                }
                if !input_map.is_null() {
                    CloseHandle(input_map);
                }
                if !frame_ptr.is_null() {
                    UnmapViewOfFile(frame_ptr as *const c_void);
                }
                if !frame_map.is_null() {
                    CloseHandle(frame_map);
                }
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, options_arc, status_arc);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GdiCaptureDimensions {
    pub src_w: i32,
    pub src_h: i32,
}

impl GdiCaptureDimensions {
    pub fn needs_reallocate(&self, next_w: i32, next_h: i32) -> bool {
        self.src_w != next_w || self.src_h != next_h
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn shared_memory_structs_match_cpp_layout_exact() {
        assert_eq!(size_of::<SharedFrameHeader>(), 112);
        assert_eq!(size_of::<SharedInputEvent>(), 20);
        assert_eq!(size_of::<SharedInputRing>(), 648);
        assert_eq!(std::mem::offset_of!(SharedFrameHeader, om_hook_hits), 80);
        assert_eq!(std::mem::offset_of!(SharedFrameHeader, nav_draw_count), 84);
        assert_eq!(std::mem::offset_of!(SharedFrameHeader, reserved), 88);
    }

    #[test]
    fn default_status_initializes_diagnostics_fields() {
        let st = InGameRenderStatus::default();
        assert!(st.dx11_plugin_enabled);
        assert_eq!(st.om_hook_hits, 0);
        assert_eq!(st.nav_draw_count, 0);
        assert_eq!(st.frames_sent, 0);
        assert!(!st.window_minimized);
        assert!(!st.overwolf_detected);
        assert!(!st.dx11_faulted);
        assert!(!st.hook_delayed);
        assert!(st.bridge_error.is_none());
    }

    #[test]
    fn render_flags_encode_expected_bits() {
        assert_eq!(build_render_flags(false, false, false), 0);
        assert_eq!(build_render_flags(true, false, false), FLAG_NAV_EMBED_ENABLED);
        assert_eq!(
            build_render_flags(true, true, true),
            FLAG_NAV_EMBED_ENABLED | FLAG_POWERED_OFF | FLAG_NIGHT_DIMMER
        );
    }

    #[test]
    fn gdi_cache_dimensions_reallocate_only_on_resize() {
        let dim = GdiCaptureDimensions { src_w: 800, src_h: 480 };
        assert!(!dim.needs_reallocate(800, 480));
        assert!(dim.needs_reallocate(1280, 720));
    }

    #[test]
    fn crop_rect_clamps_to_source_and_handles_invalid_sizes() {
        assert_eq!(compute_clamped_crop_rect(1920, 1080, None), (0, 0, 1920, 1080));
        assert_eq!(
            compute_clamped_crop_rect(1920, 1080, Some((1000, 500, 420, 252))),
            (1000, 500, 420, 252)
        );
        assert_eq!(
            compute_clamped_crop_rect(1920, 1080, Some((1800, 1000, 420, 252))),
            (1800, 1000, 120, 80)
        );
        assert_eq!(
            compute_clamped_crop_rect(1920, 1080, Some((10, 10, 8, 8))),
            (0, 0, 1920, 1080)
        );
        assert_eq!(
            compute_clamped_crop_rect(0, 0, Some((0, 0, 100, 100))),
            (0, 0, 0, 0)
        );
    }

    #[test]
    fn decode_overlay_mask_returns_expected_names() {
        let names = decode_overlay_mask(OVERLAY_MASK_OVERWOLF | OVERLAY_MASK_TRUCKERSMP | OVERLAY_MASK_RESHADE);
        assert_eq!(names, vec!["Overwolf", "TruckersMP", "ReShade"]);
        assert!(decode_overlay_mask(0).is_empty());
    }

    #[test]
    fn client_crop_rect_strips_titlebar_and_handles_borderless_and_invalid() {
        // Standard window with 8px side borders, 31px titlebar, 8px bottom border
        let decorated = compute_client_crop_rect(100, 100, 916, 619, 108, 131, 800, 480);
        assert_eq!(
            decorated,
            Some(ClientCropRect {
                win_w: 816,
                win_h: 519,
                crop_x: 8,
                crop_y: 31,
                crop_w: 800,
                crop_h: 480,
            })
        );

        // Borderless overlay window
        let borderless = compute_client_crop_rect(0, 0, 800, 480, 0, 0, 800, 480);
        assert_eq!(
            borderless,
            Some(ClientCropRect {
                win_w: 800,
                win_h: 480,
                crop_x: 0,
                crop_y: 0,
                crop_w: 800,
                crop_h: 480,
            })
        );

        // Out-of-bounds clamping
        let clamped = compute_client_crop_rect(100, 100, 500, 400, 90, 95, 450, 350);
        assert_eq!(
            clamped,
            Some(ClientCropRect {
                win_w: 400,
                win_h: 300,
                crop_x: 0,
                crop_y: 0,
                crop_w: 400,
                crop_h: 300,
            })
        );

        // Zero / negative dimensions rejected
        assert_eq!(compute_client_crop_rect(0, 0, 0, 480, 0, 0, 800, 480), None);
        assert_eq!(compute_client_crop_rect(0, 0, 800, 480, 0, 0, 0, 480), None);
    }
}
