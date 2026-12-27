use serde::Serialize;
use tauri::{AppHandle, State};

use crate::academy_exam::AcademyVideoFinalizeResult;

#[derive(Clone, Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Ets2WindowProbe {
    pub found: bool,
    pub pid: Option<u32>,
    pub process_name: Option<String>,
    pub title: Option<String>,
    pub width: u32,
    pub height: u32,
    pub native_supported: bool,
    pub hdr_enabled: bool,
    pub sdr_white_nits: u32,
}

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NativeRecordingInfo {
    pub exam_id: String,
    pub pid: u32,
    pub process_name: String,
    pub window_title: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub mime_type: String,
    pub ext: String,
    pub has_audio: bool,
    pub output_path: String,
    pub hdr_enabled: bool,
    pub sdr_white_nits: u32,
}

#[cfg(target_os = "windows")]
mod win_impl {
    use super::{Ets2WindowProbe, NativeRecordingInfo};
    use crate::academy_exam::{
        academy_video_temp_dir, sanitize_exam_id_str, AcademyVideoFinalizeResult,
    };
    use crate::game_audio;
    use base64::{engine::general_purpose::STANDARD as b64, Engine as _};
    use std::collections::VecDeque;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::Duration;
    use tauri::{AppHandle, Emitter};
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
        DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SOURCE_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
    };
    use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
    use windows_capture::encoder::{
        AudioSettingsBuilder, AudioSettingsSubType, ContainerSettingsBuilder, ImageEncoder,
        ImageEncoderPixelFormat, ImageFormat, VideoEncoder, VideoSettingsBuilder,
        VideoSettingsSubType,
    };
    use windows_capture::frame::Frame;
    use windows_capture::graphics_capture_api::InternalCaptureControl;
    use windows_capture::settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
        MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
    };
    use windows_capture::window::Window;

    const AUDIO_SAMPLE_RATE: u64 = 48_000;
    const AUDIO_BLOCK_ALIGN: usize = 4; // 2ch * 16-bit PCM
    const SNAP_W: u32 = 640;
    const SNAP_H: u32 = 360;

    /// IEEE 754 binary16 (half float) -> f32 デコード
    #[inline]
    fn f16_to_f32(bits: u16) -> f32 {
        let sign = ((bits & 0x8000) as u32) << 16;
        let exp = ((bits >> 10) & 0x1F) as i32;
        let mant = (bits & 0x03FF) as u32;
        if exp == 0 {
            if mant == 0 {
                return f32::from_bits(sign);
            }
            let mut m = mant;
            let mut e = -14i32;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            let new_exp = ((e + 127) as u32) << 23;
            let new_mant = (m & 0x03FF) << 13;
            return f32::from_bits(sign | new_exp | new_mant);
        }
        if exp == 31 {
            return f32::from_bits(sign | 0x7F80_0000 | (mant << 13));
        }
        let new_exp = ((exp - 15 + 127) as u32) << 23;
        let new_mant = mant << 13;
        f32::from_bits(sign | new_exp | new_mant)
    }

    /// Windows HDR scRGB (Rgba16F) -> SDR sRGB (u8) の 64KB 高速トーンマッピング LUT を構築する
    pub(crate) fn build_hdr_to_sdr_lut(sdr_white_scale: f32) -> Vec<u8> {
        let scale = sdr_white_scale.max(0.5);
        let mut lut = vec![0u8; 65536];
        for i in 0..65536u32 {
            let lin = f16_to_f32(i as u16);
            if !lin.is_finite() || lin <= 0.0 {
                lut[i as usize] = 0;
                continue;
            }
            // scRGB 1.0 (=80 nits) を Windows の SDR コンテンツ輝度倍率で正規化
            let x = lin / scale;
            // 0..=0.85 は 1:1 で色味を忠実保持し、0.85超のHDRハイライトは白飛びせず滑らかに圧縮
            let mapped = if x <= 0.85 {
                x
            } else {
                let over = x - 0.85;
                (0.85 + 0.15 * (over / (over + 0.15))).min(1.0)
            };
            let srgb = if mapped <= 0.0031308 {
                12.92 * mapped
            } else {
                1.055 * mapped.powf(1.0 / 2.4) - 0.055
            };
            lut[i as usize] = (srgb.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        lut
    }

    /// 対象モニター（未一致時は先頭モニター）の Windows HDR 有効状態と SDR White Level 倍率を取得する
    pub(crate) fn detect_monitor_hdr_info(device_name: Option<&str>) -> (bool, f32) {
        let mut number_of_paths = 0u32;
        let mut number_of_modes = 0u32;
        if unsafe {
            GetDisplayConfigBufferSizes(
                QDC_ONLY_ACTIVE_PATHS,
                &mut number_of_paths,
                &mut number_of_modes,
            )
        }
        .is_err()
            || number_of_paths == 0
        {
            return (false, 1.0);
        }

        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); number_of_paths as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); number_of_modes as usize];
        if unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut number_of_paths,
                paths.as_mut_ptr(),
                &mut number_of_modes,
                modes.as_mut_ptr(),
                None,
            )
        }
        .is_err()
        {
            return (false, 1.0);
        }

        let mut fallback_result: Option<(bool, f32)> = None;

        for path in &paths {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;

            let view_name = if unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } == 0 {
                let slice = &source.viewGdiDeviceName;
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                String::from_utf16_lossy(&slice[..end])
            } else {
                String::new()
            };

            let mut color_info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
            color_info.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
            color_info.header.size =
                std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
            color_info.header.adapterId = path.targetInfo.adapterId;
            color_info.header.id = path.targetInfo.id;

            if unsafe { DisplayConfigGetDeviceInfo(&mut color_info.header) } != 0 {
                continue;
            }

            // bit 1 = advancedColorEnabled (HDR/WCG active)
            let hdr_enabled = unsafe { (color_info.Anonymous.value & 0x2) != 0 };
            let mut sdr_scale = if hdr_enabled { 2.5f32 } else { 1.0f32 };

            if hdr_enabled {
                let mut white_level = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
                white_level.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL;
                white_level.header.size =
                    std::mem::size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32;
                white_level.header.adapterId = path.targetInfo.adapterId;
                white_level.header.id = path.targetInfo.id;

                if unsafe { DisplayConfigGetDeviceInfo(&mut white_level.header) } == 0
                    && white_level.SDRWhiteLevel > 0
                {
                    sdr_scale = (white_level.SDRWhiteLevel as f32 / 1000.0).clamp(1.0, 6.0);
                }
            }

            if let Some(target_dev) = device_name {
                if !view_name.is_empty() && view_name.eq_ignore_ascii_case(target_dev) {
                    return (hdr_enabled, sdr_scale);
                }
            }
            if fallback_result.is_none() {
                fallback_result = Some((hdr_enabled, sdr_scale));
            }
        }

        fallback_result.unwrap_or((false, 1.0))
    }

    pub struct NativeCaptureFlags {
        output_path: PathBuf,
        target_fps: u32,
        video_bitrate_bps: u32,
        hdr_enabled: bool,
        hdr_lut: Vec<u8>,
        pcm_queue: Arc<Mutex<VecDeque<u8>>>,
        audio_running: Arc<AtomicBool>,
        encoder: Arc<Mutex<Option<VideoEncoder>>>,
        first_frame_tx: Arc<Mutex<Option<mpsc::Sender<Result<(u32, u32), String>>>>>,
        snapshot_requested: Arc<AtomicBool>,
        latest_snapshot_b64: Arc<Mutex<Option<String>>>,
        app: AppHandle,
    }

    pub struct NativeExamCaptureHandler {
        flags: NativeCaptureFlags,
        first_ts_ticks: Option<i64>,
        last_encoded_ticks: Option<i64>,
        emitted_audio_samples: u64,
        initialized_encoder: bool,
        enc_w: u32,
        enc_h: u32,
        scratch_raw: Vec<u8>,
        hdr_bgra_bottom_up: Vec<u8>,
        scaled_bgra: Vec<u8>,
    }

    impl NativeExamCaptureHandler {
        fn notify_first_frame(&self, res: Result<(u32, u32), String>) {
            if let Ok(mut guard) = self.flags.first_frame_tx.lock() {
                if let Some(tx) = guard.take() {
                    let _ = tx.send(res);
                }
            }
        }

        fn encode_bgra_snapshot_slice(
            src: &[u8],
            src_w: u32,
            src_h: u32,
            bottom_up: bool,
            scaled_bgra: &mut Vec<u8>,
        ) -> Result<String, String> {
            if src_w == 0 || src_h == 0 {
                return Err("Empty frame buffer".to_string());
            }
            let dst_len = (SNAP_W * SNAP_H * 4) as usize;
            if scaled_bgra.len() != dst_len {
                scaled_bgra.resize(dst_len, 0);
            }
            for y in 0..SNAP_H {
                let sy_top = ((y as u64 * src_h as u64) / SNAP_H as u64) as usize;
                let sy = if bottom_up {
                    (src_h as usize).saturating_sub(1).saturating_sub(sy_top)
                } else {
                    sy_top
                };
                let row_off = sy * (src_w as usize) * 4;
                let dst_row = (y as usize) * (SNAP_W as usize) * 4;
                for x in 0..SNAP_W {
                    let sx = ((x as u64 * src_w as u64) / SNAP_W as u64) as usize;
                    let si = row_off + sx * 4;
                    let di = dst_row + (x as usize) * 4;
                    if si + 4 <= src.len() && di + 4 <= scaled_bgra.len() {
                        scaled_bgra[di..di + 4].copy_from_slice(&src[si..si + 4]);
                    }
                }
            }
            let jpg = ImageEncoder::new(ImageFormat::Jpeg, ImageEncoderPixelFormat::Bgra8)
                .map_err(|e| format!("{:?}", e))?
                .encode(scaled_bgra, SNAP_W, SNAP_H)
                .map_err(|e| format!("{:?}", e))?;
            Ok(b64.encode(&jpg))
        }

        fn convert_rgba16f_to_bottom_up_bgra(&mut self, frame: &mut Frame) -> Result<(), String> {
            let buf = frame.buffer().map_err(|e| e.to_string())?;
            let src_w = buf.width();
            let src_h = buf.height();
            let src = buf.as_nopadding_buffer(&mut self.scratch_raw);

            let dst_len = (self.enc_w as usize) * (self.enc_h as usize) * 4;
            if self.hdr_bgra_bottom_up.len() != dst_len {
                self.hdr_bgra_bottom_up.resize(dst_len, 0);
            }

            let copy_w = (src_w.min(self.enc_w)) as usize;
            let copy_h = (src_h.min(self.enc_h)) as usize;
            let enc_w_us = self.enc_w as usize;
            let enc_h_us = self.enc_h as usize;
            let src_w_us = src_w as usize;
            let lut = &self.flags.hdr_lut;

            for y in 0..copy_h {
                let src_row = y * src_w_us * 8;
                let dst_row = (enc_h_us - 1 - y) * enc_w_us * 4;
                for x in 0..copy_w {
                    let si = src_row + x * 8;
                    let di = dst_row + x * 4;
                    if si + 8 <= src.len() && di + 4 <= self.hdr_bgra_bottom_up.len() {
                        let r16 = u16::from_le_bytes([src[si], src[si + 1]]) as usize;
                        let g16 = u16::from_le_bytes([src[si + 2], src[si + 3]]) as usize;
                        let b16 = u16::from_le_bytes([src[si + 4], src[si + 5]]) as usize;
                        self.hdr_bgra_bottom_up[di] = lut[b16];
                        self.hdr_bgra_bottom_up[di + 1] = lut[g16];
                        self.hdr_bgra_bottom_up[di + 2] = lut[r16];
                        self.hdr_bgra_bottom_up[di + 3] = 255;
                    }
                }
            }
            Ok(())
        }
    }

    impl GraphicsCaptureApiHandler for NativeExamCaptureHandler {
        type Flags = NativeCaptureFlags;
        type Error = String;

        fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
            Ok(Self {
                flags: ctx.flags,
                first_ts_ticks: None,
                last_encoded_ticks: None,
                emitted_audio_samples: 0,
                initialized_encoder: false,
                enc_w: 0,
                enc_h: 0,
                scratch_raw: Vec::new(),
                hdr_bgra_bottom_up: Vec::new(),
                scaled_bgra: vec![0u8; (SNAP_W * SNAP_H * 4) as usize],
            })
        }

        fn on_frame_arrived(
            &mut self,
            frame: &mut Frame,
            capture_control: InternalCaptureControl,
        ) -> Result<(), Self::Error> {
            let ts_ticks = frame.timestamp().map(|t| t.Duration).unwrap_or(0);

            if !self.initialized_encoder {
                let raw_w = frame.width().max(320);
                let raw_h = frame.height().max(240);
                let enc_w = (raw_w + 1) & !1;
                let enc_h = (raw_h + 1) & !1;
                self.enc_w = enc_w;
                self.enc_h = enc_h;

                let enc_res = VideoEncoder::new(
                    VideoSettingsBuilder::new(enc_w, enc_h)
                        .sub_type(VideoSettingsSubType::H264)
                        .bitrate(self.flags.video_bitrate_bps)
                        .frame_rate(self.flags.target_fps),
                    AudioSettingsBuilder::new()
                        .bitrate(96_000)
                        .channel_count(2)
                        .sample_rate(AUDIO_SAMPLE_RATE as u32)
                        .bit_per_sample(16)
                        .sub_type(AudioSettingsSubType::AAC)
                        .disabled(false),
                    ContainerSettingsBuilder::new(),
                    &self.flags.output_path,
                );

                match enc_res {
                    Ok(enc) => {
                        if let Ok(mut guard) = self.flags.encoder.lock() {
                            *guard = Some(enc);
                        }
                        self.initialized_encoder = true;
                        self.first_ts_ticks = Some(ts_ticks);
                        self.notify_first_frame(Ok((enc_w, enc_h)));
                    }
                    Err(e) => {
                        if let Ok(mut guard) = self.flags.encoder.lock() {
                            *guard = None;
                        }
                        let msg = format!("MP4 エンコーダ初期化に失敗しました: {:?}", e);
                        self.notify_first_frame(Err(msg.clone()));
                        capture_control.stop();
                        return Err(msg);
                    }
                }
            }

            if let Some(prev_ticks) = self.last_encoded_ticks {
                let min_interval_ticks =
                    ((10_000_000i64 / self.flags.target_fps.max(1) as i64) * 85) / 100;
                if ts_ticks - prev_ticks < min_interval_ticks {
                    if self.flags.snapshot_requested.swap(false, Ordering::AcqRel) {
                        let snap_res = if self.flags.hdr_enabled {
                            if self.convert_rgba16f_to_bottom_up_bgra(frame).is_ok() {
                                Self::encode_bgra_snapshot_slice(
                                    &self.hdr_bgra_bottom_up,
                                    self.enc_w,
                                    self.enc_h,
                                    true,
                                    &mut self.scaled_bgra,
                                )
                            } else {
                                Err("HDR snapshot conversion failed".to_string())
                            }
                        } else {
                            match frame.buffer() {
                                Ok(buf) => {
                                    let sw = buf.width();
                                    let sh = buf.height();
                                    let src = buf.as_nopadding_buffer(&mut self.scratch_raw);
                                    Self::encode_bgra_snapshot_slice(
                                        src,
                                        sw,
                                        sh,
                                        false,
                                        &mut self.scaled_bgra,
                                    )
                                }
                                Err(e) => Err(e.to_string()),
                            }
                        };
                        if let Ok(encoded) = snap_res {
                            if let Ok(mut g) = self.flags.latest_snapshot_b64.lock() {
                                *g = Some(encoded);
                            }
                        }
                    }
                    return Ok(());
                }
            }
            self.last_encoded_ticks = Some(ts_ticks);



            let snapshot_needed = self.flags.snapshot_requested.swap(false, Ordering::AcqRel);
            let should_snap = snapshot_needed || self.emitted_audio_samples == 0;

            if self.flags.hdr_enabled {
                self.convert_rgba16f_to_bottom_up_bgra(frame)?;
                if should_snap {
                    if let Ok(encoded) = Self::encode_bgra_snapshot_slice(
                        &self.hdr_bgra_bottom_up,
                        self.enc_w,
                        self.enc_h,
                        true,
                        &mut self.scaled_bgra,
                    ) {
                        if let Ok(mut g) = self.flags.latest_snapshot_b64.lock() {
                            *g = Some(encoded);
                        }
                    }
                }
            } else if should_snap {
                if let Ok(buf) = frame.buffer() {
                    let sw = buf.width();
                    let sh = buf.height();
                    let src = buf.as_nopadding_buffer(&mut self.scratch_raw);
                    if let Ok(encoded) = Self::encode_bgra_snapshot_slice(
                        src,
                        sw,
                        sh,
                        false,
                        &mut self.scaled_bgra,
                    ) {
                        if let Ok(mut g) = self.flags.latest_snapshot_b64.lock() {
                            *g = Some(encoded);
                        }
                    }
                }
            }

            let first_ticks = self.first_ts_ticks.unwrap_or(ts_ticks);
            let rel_ticks = ts_ticks.saturating_sub(first_ticks).max(0) as u128;
            let target_samples = ((rel_ticks * AUDIO_SAMPLE_RATE as u128) / 10_000_000u128) as u64;
            let default_samples = (AUDIO_SAMPLE_RATE / self.flags.target_fps.max(1) as u64).max(480);
            let delta_samples = if self.emitted_audio_samples == 0 && target_samples == 0 {
                default_samples as usize
            } else {
                target_samples
                    .saturating_sub(self.emitted_audio_samples)
                    .max(480)
                    .min(AUDIO_SAMPLE_RATE) as usize
            };
            let needed_bytes = delta_samples * AUDIO_BLOCK_ALIGN;
            let mut audio_chunk = Vec::with_capacity(needed_bytes);
            if let Ok(mut q) = self.flags.pcm_queue.lock() {
                let aligned_avail = (q.len() / AUDIO_BLOCK_ALIGN) * AUDIO_BLOCK_ALIGN;
                let take_len = aligned_avail.min(needed_bytes);
                if take_len > 0 {
                    audio_chunk.extend(q.drain(..take_len));
                }
            }
            if audio_chunk.len() < needed_bytes {
                audio_chunk.resize(needed_bytes, 0);
            }
            self.emitted_audio_samples =
                self.emitted_audio_samples.saturating_add(delta_samples as u64);

            if let Ok(mut guard) = self.flags.encoder.lock() {
                if let Some(encoder) = guard.as_mut() {
                    if self.flags.hdr_enabled {
                        if let Err(e) = encoder.send_frame_buffer(&self.hdr_bgra_bottom_up, ts_ticks)
                        {
                            return Err(format!("HDR 映像エンコード送信エラー: {:?}", e));
                        }
                        if let Err(e) = encoder.send_audio_buffer(&audio_chunk, 0) {
                            return Err(format!("音声エンコード送信エラー: {:?}", e));
                        }
                    } else if let Err(e) = encoder.send_frame_with_audio(frame, &audio_chunk) {
                        return Err(format!("映像エンコード送信エラー: {:?}", e));
                    }
                }
            }

            Ok(())
        }

        fn on_closed(&mut self) -> Result<(), Self::Error> {
            self.flags.audio_running.store(false, Ordering::SeqCst);
            if let Ok(mut guard) = self.flags.encoder.lock() {
                if let Some(enc) = guard.take() {
                    let _ = enc.finish();
                }
            }
            self.hdr_bgra_bottom_up.clear();
            self.hdr_bgra_bottom_up.shrink_to_fit();
            self.scratch_raw.clear();
            self.scratch_raw.shrink_to_fit();
            self.scaled_bgra.clear();
            self.scaled_bgra.shrink_to_fit();
            let _ = self.flags.app.emit("academy_native_capture_closed", ());
            Ok(())
        }
    }

    pub struct ActiveNativeSession {
        pub exam_id: String,
        pub output_path: PathBuf,
        pub control: Option<CaptureControl<NativeExamCaptureHandler, String>>,
        pub encoder: Arc<Mutex<Option<VideoEncoder>>>,
        pub audio_running: Arc<AtomicBool>,
        pub snapshot_requested: Arc<AtomicBool>,
        pub latest_snapshot_b64: Arc<Mutex<Option<String>>>,
    }

    #[derive(Default)]
    pub struct NativeCaptureManager {
        pub active: Mutex<Option<ActiveNativeSession>>,
    }

    impl NativeCaptureManager {
        pub fn is_recording_active(&self) -> bool {
            self.active.lock().map(|g| g.is_some()).unwrap_or(true)
        }
    }

    pub(crate) fn find_ets2_window() -> Option<(Window, u32, String, String, u32, u32)> {
        let (pid, proc_name) = game_audio::find_ets2_process()?;
        let windows = Window::enumerate().ok()?;

        let mut pid_best: Option<(u64, Window, String, u32, u32)> = None;
        let mut title_best: Option<(u64, Window, String, u32, u32)> = None;

        for w in windows {
            if !w.is_valid() {
                continue;
            }
            let w_px = w.width().unwrap_or(0);
            let h_px = w.height().unwrap_or(0);
            if w_px < 320 || h_px < 240 {
                continue;
            }
            let area = (w_px as u64) * (h_px as u64);
            let title = w.title().unwrap_or_default();

            if w.process_id().ok() == Some(pid) {
                let replace = pid_best.as_ref().map(|b| area > b.0).unwrap_or(true);
                if replace {
                    pid_best = Some((area, w, title, w_px as u32, h_px as u32));
                }
            } else {
                let lower = title.to_ascii_lowercase();
                if lower.contains("euro truck simulator 2")
                    || lower.contains("american truck simulator")
                {
                    let replace = title_best.as_ref().map(|b| area > b.0).unwrap_or(true);
                    if replace {
                        title_best = Some((area, w, title, w_px as u32, h_px as u32));
                    }
                }
            }
        }

        let chosen = pid_best.or(title_best)?;
        Some((chosen.1, pid, proc_name, chosen.2, chosen.3, chosen.4))
    }

    pub fn probe_ets2_window_impl() -> Ets2WindowProbe {
        match find_ets2_window() {
            Some((w, pid, proc_name, title, width, height)) => {
                let dev_name = w.monitor().and_then(|m| m.device_name().ok());
                let (hdr_enabled, sdr_scale) = detect_monitor_hdr_info(dev_name.as_deref());
                let sdr_white_nits = (sdr_scale * 80.0).round() as u32;
                Ets2WindowProbe {
                    found: true,
                    pid: Some(pid),
                    process_name: Some(proc_name),
                    title: Some(if title.is_empty() {
                        "Euro Truck Simulator 2".to_string()
                    } else {
                        title
                    }),
                    width,
                    height,
                    native_supported: true,
                    hdr_enabled,
                    sdr_white_nits,
                }
            }
            None => {
                let proc_only = game_audio::find_ets2_process();
                let (hdr_enabled, sdr_scale) = detect_monitor_hdr_info(None);
                Ets2WindowProbe {
                    found: false,
                    pid: proc_only.as_ref().map(|p| p.0),
                    process_name: proc_only.map(|p| p.1),
                    title: None,
                    width: 0,
                    height: 0,
                    native_supported: true,
                    hdr_enabled,
                    sdr_white_nits: (sdr_scale * 80.0).round() as u32,
                }
            }
        }
    }

    fn shutdown_session(mut session: ActiveNativeSession) -> Result<(), String> {
        session.audio_running.store(false, Ordering::SeqCst);
        if let Some(ctrl) = session.control.take() {
            let _ = ctrl.stop();
        }
        if let Ok(mut guard) = session.encoder.lock() {
            if let Some(enc) = guard.take() {
                enc.finish()
                    .map_err(|e| format!("MP4 エンコード終了処理に失敗しました: {:?}", e))?;
            }
        }
        Ok(())
    }

    pub fn start_native_academy_recording_impl(
        app: &AppHandle,
        mgr: &NativeCaptureManager,
        exam_id: String,
        fps: u32,
        video_bitrate_bps: u32,
    ) -> Result<NativeRecordingInfo, String> {
        if let Ok(mut g) = mgr.active.lock() {
            if let Some(prev) = g.take() {
                drop(g);
                let _ = shutdown_session(prev);
            }
        }

        let safe_id = sanitize_exam_id_str(&exam_id)?;
        let dir = academy_video_temp_dir(app);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for old_ext in ["webm", "mp4"] {
            let p = dir.join(format!("{}.{}", safe_id, old_ext));
            if p.exists() {
                let _ = fs::remove_file(&p);
            }
        }
        let output_path = dir.join(format!("{}.mp4", safe_id));

        let Some((window, pid, proc_name, window_title, _w, _h)) = find_ets2_window() else {
            return Err(
                "ETS2 ウィンドウが見つかりません（最小化中の場合は復元し、ウィンドウ／ボーダーレス表示でお試しください）。"
                    .to_string(),
            );
        };

        let dev_name = window.monitor().and_then(|m| m.device_name().ok());
        let (hdr_enabled, sdr_scale) = detect_monitor_hdr_info(dev_name.as_deref());
        let sdr_white_nits = (sdr_scale * 80.0).round() as u32;
        let hdr_lut = if hdr_enabled {
            build_hdr_to_sdr_lut(sdr_scale)
        } else {
            Vec::new()
        };

        let safe_fps = fps.clamp(24, 60);
        let safe_bitrate = video_bitrate_bps.clamp(1_000_000, 12_000_000);

        let pcm_queue = Arc::new(Mutex::new(VecDeque::with_capacity(
            AUDIO_SAMPLE_RATE as usize * AUDIO_BLOCK_ALIGN * 2,
        )));
        let audio_running = Arc::new(AtomicBool::new(true));
        game_audio::win_impl::spawn_process_loopback_to_buffer(
            Arc::clone(&audio_running),
            Arc::clone(&pcm_queue),
            pid,
        )?;

        let encoder = Arc::new(Mutex::new(None));
        let (first_tx, first_rx) = mpsc::channel::<Result<(u32, u32), String>>();
        let first_frame_tx = Arc::new(Mutex::new(Some(first_tx)));
        let snapshot_requested = Arc::new(AtomicBool::new(false));
        let latest_snapshot_b64 = Arc::new(Mutex::new(None));

        let flags = NativeCaptureFlags {
            output_path: output_path.clone(),
            target_fps: safe_fps,
            video_bitrate_bps: safe_bitrate,
            hdr_enabled,
            hdr_lut,
            pcm_queue,
            audio_running: Arc::clone(&audio_running),
            encoder: Arc::clone(&encoder),
            first_frame_tx,
            snapshot_requested: Arc::clone(&snapshot_requested),
            latest_snapshot_b64: Arc::clone(&latest_snapshot_b64),
            app: app.clone(),
        };

        let color_format = if hdr_enabled {
            ColorFormat::Rgba16F
        } else {
            ColorFormat::Bgra8
        };

        let settings = Settings::new(
            window,
            CursorCaptureSettings::WithCursor,
            DrawBorderSettings::Default,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Custom(Duration::from_micros(
                1_000_000 / safe_fps as u64,
            )),
            DirtyRegionSettings::Default,
            color_format,
            flags,
        );

        let ctrl = NativeExamCaptureHandler::start_free_threaded(settings).map_err(|e| {
            audio_running.store(false, Ordering::SeqCst);
            format!("Windows ウィンドウ自動録画の開始に失敗しました: {}", e)
        })?;

        let (enc_w, enc_h) = match first_rx.recv_timeout(Duration::from_secs(4)) {
            Ok(Ok(dims)) => dims,
            Ok(Err(e)) => {
                audio_running.store(false, Ordering::SeqCst);
                let _ = ctrl.stop();
                let _ = fs::remove_file(&output_path);
                return Err(e);
            }
            Err(_) => {
                audio_running.store(false, Ordering::SeqCst);
                let _ = ctrl.stop();
                let _ = fs::remove_file(&output_path);
                return Err(
                    "ETS2 ウィンドウから映像フレームを取得できませんでした（排他フルスクリーンの場合は手動選択またはボーダーレス設定をご利用ください）。"
                        .to_string(),
                );
            }
        };

        let session = ActiveNativeSession {
            exam_id: safe_id.clone(),
            output_path: output_path.clone(),
            control: Some(ctrl),
            encoder,
            audio_running,
            snapshot_requested,
            latest_snapshot_b64,
        };

        if let Ok(mut g) = mgr.active.lock() {
            *g = Some(session);
        }

        Ok(NativeRecordingInfo {
            exam_id: safe_id,
            pid,
            process_name: proc_name,
            window_title,
            width: enc_w,
            height: enc_h,
            fps: safe_fps,
            mime_type: "video/mp4".to_string(),
            ext: "mp4".to_string(),
            has_audio: true,
            output_path: output_path.to_string_lossy().to_string(),
            hdr_enabled,
            sdr_white_nits,
        })
    }

    pub fn capture_native_academy_frame_impl(
        mgr: &NativeCaptureManager,
    ) -> Result<String, String> {
        let (snap_flag, cache_arc) = {
            let g = mgr.active.lock().map_err(|e| e.to_string())?;
            let sess = g
                .as_ref()
                .ok_or_else(|| "ネイティブ録画セッションが稼働していません。".to_string())?;
            (
                Arc::clone(&sess.snapshot_requested),
                Arc::clone(&sess.latest_snapshot_b64),
            )
        };

        snap_flag.store(true, Ordering::Release);
        for _ in 0..40 {
            if !snap_flag.load(Ordering::Acquire) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        let b64_opt = cache_arc.lock().map_err(|e| e.to_string())?.clone();
        b64_opt.ok_or_else(|| "スナップショットがまだ生成されていません。".to_string())
    }

    pub fn stop_native_academy_recording_impl(
        app: &AppHandle,
        mgr: &NativeCaptureManager,
        exam_id: String,
    ) -> Result<AcademyVideoFinalizeResult, String> {
        let safe_id = sanitize_exam_id_str(&exam_id)?;
        let session_opt = {
            let mut g = mgr.active.lock().map_err(|e| e.to_string())?;
            g.take()
        };

        if let Some(session) = session_opt {
            let out_path = session.output_path.clone();
            shutdown_session(session)?;
            let size_bytes = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
            if size_bytes == 0 {
                return Err("録画 MP4 ファイルが空 (0 bytes) です。".to_string());
            }
            return Ok(AcademyVideoFinalizeResult {
                path: out_path.to_string_lossy().to_string(),
                size_bytes,
            });
        }

        let fallback_path = academy_video_temp_dir(app).join(format!("{}.mp4", safe_id));
        if fallback_path.is_file() {
            let size_bytes = fs::metadata(&fallback_path).map(|m| m.len()).unwrap_or(0);
            if size_bytes > 0 {
                return Ok(AcademyVideoFinalizeResult {
                    path: fallback_path.to_string_lossy().to_string(),
                    size_bytes,
                });
            }
        }
        Err("アクティブなネイティブ録画セッションが見つかりませんでした。".to_string())
    }
}

#[cfg(not(target_os = "windows"))]
mod stub_impl {
    use super::{Ets2WindowProbe, NativeRecordingInfo};
    use crate::academy_exam::AcademyVideoFinalizeResult;
    use tauri::AppHandle;

    #[derive(Default)]
    pub struct NativeCaptureManager;

    impl NativeCaptureManager {
        pub fn is_recording_active(&self) -> bool {
            false
        }
    }

    pub fn probe_ets2_window_impl() -> Ets2WindowProbe {
        Ets2WindowProbe {
            found: false,
            pid: None,
            process_name: None,
            title: None,
            width: 0,
            height: 0,
            native_supported: false,
            hdr_enabled: false,
            sdr_white_nits: 80,
        }
    }

    pub fn start_native_academy_recording_impl(
        _app: &AppHandle,
        _mgr: &NativeCaptureManager,
        _exam_id: String,
        _fps: u32,
        _video_bitrate_bps: u32,
    ) -> Result<NativeRecordingInfo, String> {
        Err("ETS2ウィンドウ自動捕捉は Windows 版デジタコでのみ利用できます。".to_string())
    }

    pub fn capture_native_academy_frame_impl(
        _mgr: &NativeCaptureManager,
    ) -> Result<String, String> {
        Err("Windows 環境でのみ利用できます。".to_string())
    }

    pub fn stop_native_academy_recording_impl(
        _app: &AppHandle,
        _mgr: &NativeCaptureManager,
        _exam_id: String,
    ) -> Result<AcademyVideoFinalizeResult, String> {
        Err("Windows 環境でのみ利用できます。".to_string())
    }
}

#[cfg(target_os = "windows")]
pub use win_impl::NativeCaptureManager;
#[cfg(target_os = "windows")]
pub(crate) use win_impl::{build_hdr_to_sdr_lut, detect_monitor_hdr_info, find_ets2_window};

#[cfg(not(target_os = "windows"))]
pub use stub_impl::NativeCaptureManager;

#[tauri::command]
pub fn probe_ets2_window() -> Ets2WindowProbe {
    #[cfg(target_os = "windows")]
    {
        win_impl::probe_ets2_window_impl()
    }
    #[cfg(not(target_os = "windows"))]
    {
        stub_impl::probe_ets2_window_impl()
    }
}

#[tauri::command]
pub fn start_native_academy_recording(
    app: AppHandle,
    mgr: State<'_, NativeCaptureManager>,
    exam_id: String,
    fps: u32,
    video_bitrate_bps: u32,
) -> Result<NativeRecordingInfo, String> {
    #[cfg(target_os = "windows")]
    {
        win_impl::start_native_academy_recording_impl(&app, &mgr, exam_id, fps, video_bitrate_bps)
    }
    #[cfg(not(target_os = "windows"))]
    {
        stub_impl::start_native_academy_recording_impl(&app, &mgr, exam_id, fps, video_bitrate_bps)
    }
}

#[tauri::command]
pub fn capture_native_academy_frame(mgr: State<'_, NativeCaptureManager>) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        win_impl::capture_native_academy_frame_impl(&mgr)
    }
    #[cfg(not(target_os = "windows"))]
    {
        stub_impl::capture_native_academy_frame_impl(&mgr)
    }
}

#[tauri::command]
pub fn stop_native_academy_recording(
    app: AppHandle,
    mgr: State<'_, NativeCaptureManager>,
    exam_id: String,
) -> Result<AcademyVideoFinalizeResult, String> {
    #[cfg(target_os = "windows")]
    {
        win_impl::stop_native_academy_recording_impl(&app, &mgr, exam_id)
    }
    #[cfg(not(target_os = "windows"))]
    {
        stub_impl::stop_native_academy_recording_impl(&app, &mgr, exam_id)
    }
}
