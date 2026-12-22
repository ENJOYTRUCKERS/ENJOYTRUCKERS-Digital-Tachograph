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
    pub reserved: [u32; 8],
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
    pub nav_embed_enabled: bool,
    pub detected_rt_count: u32,
    pub active_rt_index: i32,
    pub active_rt_width: u32,
    pub active_rt_height: u32,
    pub desired_rt_index: i32,
    pub extra_visible: bool,
    pub placement_mode: bool,
    pub touch_mode: bool,
}

impl Default for InGameRenderStatus {
    fn default() -> Self {
        Self {
            dx11_hook_active: false,
            nav_embed_enabled: true,
            detected_rt_count: 0,
            active_rt_index: -1,
            active_rt_width: 0,
            active_rt_height: 0,
            desired_rt_index: -1,
            extra_visible: false,
            placement_mode: false,
            touch_mode: false,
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
    pub nav_embed_enabled: bool,
    pub powered_off: bool,
    pub night_dimmer: bool,
    pub nav_cycle_seq: u32,
    pub extra_reset_seq: u32,
}

impl Default for InGameRenderOptions {
    fn default() -> Self {
        Self {
            nav_embed_enabled: true,
            powered_off: false,
            night_dimmer: true,
            nav_cycle_seq: 0,
            extra_reset_seq: 0,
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
) -> Result<InGameRenderStatus, String> {
    {
        let mut opts = mgr.options.lock().map_err(|e| e.to_string())?;
        opts.nav_embed_enabled = nav_embed_enabled;
        opts.powered_off = powered_off;
        opts.night_dimmer = night_dimmer;
    }
    let mut st = mgr.status.lock().map_err(|e| e.to_string())?;
    st.nav_embed_enabled = nav_embed_enabled;
    Ok(st.clone())
}

#[tauri::command]
pub fn cycle_in_game_nav_target(
    mgr: State<'_, InGameBridgeManager>,
) -> Result<InGameRenderStatus, String> {
    {
        let mut opts = mgr.options.lock().map_err(|e| e.to_string())?;
        opts.nav_cycle_seq = opts.nav_cycle_seq.wrapping_add(1);
    }
    mgr.status
        .lock()
        .map(|g| g.clone())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reset_in_game_extra_screen(
    mgr: State<'_, InGameBridgeManager>,
) -> Result<InGameRenderStatus, String> {
    {
        let mut opts = mgr.options.lock().map_err(|e| e.to_string())?;
        opts.extra_reset_seq = opts.extra_reset_seq.wrapping_add(1);
    }
    mgr.status
        .lock()
        .map(|g| g.clone())
        .map_err(|e| e.to_string())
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
            fn GetTickCount64() -> u64;
        }

        #[link(name = "user32")]
        extern "system" {
            fn GetClientRect(hWnd: *mut c_void, lpRect: *mut Rect) -> i32;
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
        const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
        const SRCCOPY: u32 = 0x00CC_0020;
        const HALFTONE: i32 = 4;

        std::thread::spawn(move || {
            let frame_total_size = size_of::<SharedFrameHeader>() + FRAME_BYTES * 2;
            let frame_name: Vec<u16> = "Local\\ENJOY_DTS_FRAME_V1\0".encode_utf16().collect();
            let input_name: Vec<u16> = "Local\\ENJOY_DTS_INPUT_V1\0".encode_utf16().collect();

            let frame_map = unsafe {
                CreateFileMappingW(
                    INVALID_HANDLE_VALUE as *mut c_void,
                    null_mut(),
                    PAGE_READWRITE,
                    0,
                    frame_total_size as u32,
                    frame_name.as_ptr(),
                )
            };
            if frame_map.is_null() {
                return;
            }
            let frame_ptr = unsafe {
                MapViewOfFile(frame_map, FILE_MAP_ALL_ACCESS, 0, 0, frame_total_size)
            } as *mut u8;
            if frame_ptr.is_null() {
                return;
            }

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

            let input_map = unsafe {
                CreateFileMappingW(
                    INVALID_HANDLE_VALUE as *mut c_void,
                    null_mut(),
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

            let mut last_input_seq: u32 = 0;
            let mut local_frame_seq: u32 = 0;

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
                let (nav_on, powered_off, dimmer, nav_cycle_seq, extra_reset_seq) = options_arc
                    .lock()
                    .map(|o| {
                        (
                            o.nav_embed_enabled,
                            o.powered_off,
                            o.night_dimmer,
                            o.nav_cycle_seq,
                            o.extra_reset_seq,
                        )
                    })
                    .unwrap_or((true, false, true, 0, 0));

                let (hook_active, detected_rt_count, active_rt_index, active_rt_width, active_rt_height, desired_rt_index, extra_visible, placement_mode, touch_mode) = unsafe {
                    (*hdr).flags = build_render_flags(nav_on, powered_off, dimmer);
                    (*hdr).nav_cycle_seq = nav_cycle_seq;
                    (*hdr).extra_reset_seq = extra_reset_seq;
                    let now_ms = GetTickCount64();
                    let hb = (*hdr).game_heartbeat_ms;
                    let alive = (*hdr).dx11_hook_active != 0 && hb > 0 && now_ms.saturating_sub(hb) <= 3000;
                    (
                        alive,
                        (*hdr).detected_rt_count,
                        (*hdr).active_rt_index,
                        (*hdr).active_rt_width,
                        (*hdr).active_rt_height,
                        (*hdr).desired_rt_index,
                        (*hdr).extra_visible != 0,
                        (*hdr).placement_mode != 0,
                        (*hdr).touch_mode != 0,
                    )
                };

                if let Ok(mut st) = status_arc.lock() {
                    st.dx11_hook_active = hook_active;
                    st.nav_embed_enabled = nav_on;
                    st.detected_rt_count = detected_rt_count;
                    st.active_rt_index = active_rt_index;
                    st.active_rt_width = active_rt_width;
                    st.active_rt_height = active_rt_height;
                    st.desired_rt_index = desired_rt_index;
                    st.extra_visible = extra_visible;
                    st.placement_mode = placement_mode;
                    st.touch_mode = touch_mode;
                }

                // Forward game-side touch pointer events when active
                if hook_active && !input_ptr.is_null() {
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

                if !hook_active {
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                }

                // Capture main window at ~25 FPS while ETS2/ATS DX11 hook is active
                if let Some(window) = app.get_webview_window("main") {
                    if let Ok(hwnd_raw) = window.hwnd() {
                        let hwnd = hwnd_raw.0 as *mut c_void;
                        unsafe {
                            let mut rc = Rect {
                                left: 0,
                                top: 0,
                                right: 0,
                                bottom: 0,
                            };
                            if GetClientRect(hwnd, &mut rc) != 0 && rc.right > 0 && rc.bottom > 0 {
                                let src_w = rc.right - rc.left;
                                let src_h = rc.bottom - rc.top;
                                let wnd_dc = GetDC(hwnd);
                                if !wnd_dc.is_null() {
                                    let src_dc = CreateCompatibleDC(wnd_dc);
                                    let src_bmp = CreateCompatibleBitmap(wnd_dc, src_w, src_h);
                                    let dst_dc = CreateCompatibleDC(wnd_dc);
                                    let mut dib_bits: *mut c_void = null_mut();
                                    let dst_bmp = CreateDIBSection(
                                        wnd_dc,
                                        &bmi,
                                        0,
                                        &mut dib_bits,
                                        null_mut(),
                                        0,
                                    );
                                    if !src_dc.is_null()
                                        && !src_bmp.is_null()
                                        && !dst_dc.is_null()
                                        && !dst_bmp.is_null()
                                        && !dib_bits.is_null()
                                    {
                                        let old_src = SelectObject(src_dc, src_bmp);
                                        let old_dst = SelectObject(dst_dc, dst_bmp);
                                        if PrintWindow(hwnd, src_dc, PW_RENDERFULLCONTENT) != 0 {
                                            SetStretchBltMode(dst_dc, HALFTONE);
                                            StretchBlt(
                                                dst_dc,
                                                0,
                                                0,
                                                FRAME_WIDTH as i32,
                                                FRAME_HEIGHT as i32,
                                                src_dc,
                                                0,
                                                0,
                                                src_w,
                                                src_h,
                                                SRCCOPY,
                                            );
                                            let next_slot = ((*hdr).active_slot ^ 1) & 1;
                                            let pixels_base = frame_ptr
                                                .add(size_of::<SharedFrameHeader>() + (next_slot as usize) * FRAME_BYTES);
                                            std::ptr::copy_nonoverlapping(
                                                dib_bits as *const u8,
                                                pixels_base,
                                                FRAME_BYTES,
                                            );
                                            std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
                                            (*hdr).active_slot = next_slot;
                                            local_frame_seq = local_frame_seq.wrapping_add(1);
                                            (*hdr).frame_seq = local_frame_seq;
                                        }
                                        SelectObject(dst_dc, old_dst);
                                        SelectObject(src_dc, old_src);
                                    }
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
                                    ReleaseDC(hwnd, wnd_dc);
                                }
                            }
                        }
                    }
                }

                std::thread::sleep(Duration::from_millis(40));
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
}
