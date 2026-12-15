use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;

use image::imageops::FilterType;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::dds::{decode_raw_texture, encode_rgba_to_webp};
use crate::hashfs::VirtualFs;
use crate::sector::{decode_token, ParsedSector};
use crate::CoreError;

pub const NO_TEXTURE_ID: u16 = u16::MAX;
pub const EMG_FLAG_DOUBLE_SIDED: u16 = 1 << 0;
pub const EMG_FLAG_ALPHA_TEST: u16 = 1 << 1;
pub const EMG_FLAG_HAS_UV: u16 = 1 << 2;
pub const EMG_FLAG_DECAL: u16 = 1 << 3;

const MAX_MODEL_TRIANGLES: usize = 8_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsManifest {
    pub models: BTreeMap<String, String>,
    pub textures: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct ParsedMat {
    pub skip: bool,
    pub double_sided: bool,
    pub alpha_test: bool,
    pub is_decal: bool,
    pub rgba: [u8; 4],
    pub texture_tobj: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EmgPiece {
    pub tex_id: u16,
    pub rgba: [u8; 4],
    pub flags: u16,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u16>,
}

#[derive(Debug, Clone)]
pub struct EmgModel {
    pub bbox_min: [f32; 3],
    pub bbox_max: [f32; 3],
    pub pieces: Vec<EmgPiece>,
}

#[inline]
fn r_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn r_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn r_i32(b: &[u8], off: usize) -> Option<i32> {
    let s = b.get(off..off + 4)?;
    Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn r_u64(b: &[u8], off: usize) -> Option<u64> {
    let s = b.get(off..off + 8)?;
    Some(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

#[inline]
fn r_f32(b: &[u8], off: usize) -> Option<f32> {
    let s = b.get(off..off + 4)?;
    Some(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Parses material `.mat` file paths from an SCS `.pmd` v4 descriptor (look 0).
pub fn parse_pmd_materials(data: &[u8]) -> Option<Vec<String>> {
    if data.len() < 64 {
        return None;
    }
    let ver = r_u32(data, 0)?;
    if ver != 4 {
        return None;
    }
    let mat_cnt = r_u32(data, 4)? as usize;
    let mat_off = r_u32(data, 56)? as usize;
    if mat_cnt == 0 || mat_cnt > 512 || mat_off + mat_cnt * 4 > data.len() {
        return Some(Vec::new());
    }
    let mut out = Vec::with_capacity(mat_cnt);
    for i in 0..mat_cnt {
        let str_off = r_u32(data, mat_off + i * 4)? as usize;
        if str_off >= data.len() {
            out.push(String::new());
            continue;
        }
        let end = data[str_off..]
            .iter()
            .position(|&b| b == 0)
            .map(|p| str_off + p)
            .unwrap_or(data.len());
        let s = String::from_utf8_lossy(&data[str_off..end])
            .trim_start_matches('/')
            .to_string();
        out.push(s);
    }
    Some(out)
}

/// Parses `.pmd` v4 Variant 0 attribute visibility per part.
/// Returns `Some(hidden)` where `hidden[part_idx] == true` if Variant 0 sets `visible == 0`.
/// Returns `None` if all parts would be hidden (fail-safe) or header/tables are invalid.
pub fn parse_pmd_variant0_hidden_parts(data: &[u8]) -> Option<Vec<bool>> {
    if data.len() < 64 {
        return None;
    }
    if r_u32(data, 0)? != 4 {
        return None;
    }
    let variant_cnt = r_u32(data, 16)? as usize;
    let part_cnt = r_u32(data, 20)? as usize;
    let att_cnt = r_u32(data, 24)? as usize;
    let att_val_sz = r_u32(data, 28)? as usize;
    let part_att_off = r_u32(data, 44)? as usize;
    let att_off = r_u32(data, 48)? as usize;
    let att_val_off = r_u32(data, 52)? as usize;

    if variant_cnt == 0
        || part_cnt == 0
        || part_cnt > 512
        || att_cnt > 2048
        || part_att_off.checked_add(part_cnt * 8)? > data.len()
        || att_off.checked_add(att_cnt * 16)? > data.len()
        || att_val_off.checked_add(att_val_sz)? > data.len()
    {
        return None;
    }

    let mut hidden = vec![false; part_cnt];
    for (p, slot) in hidden.iter_mut().enumerate() {
        let att_from = r_u32(data, part_att_off + p * 8)? as usize;
        let att_to = r_u32(data, part_att_off + p * 8 + 4)? as usize;
        if att_from > att_to {
            continue;
        }
        for a in att_from..att_to.min(att_cnt) {
            let ao = att_off + a * 16;
            let name_tok = r_u64(data, ao)?;
            let att_type = r_i32(data, ao + 8)?;
            let val_rel = r_i32(data, ao + 12)?;
            if att_type == 0 && decode_token(name_tok) == "visible" && val_rel >= 0 {
                let vo = att_val_off + val_rel as usize;
                if vo + 4 <= data.len() && r_u32(data, vo)? == 0 {
                    *slot = true;
                }
            }
        }
    }

    if hidden.iter().all(|&h| h) {
        return None;
    }
    Some(hidden)
}

fn extract_quoted_str(s: &str) -> Option<String> {
    let a = s.find('"')?;
    let rest = &s[a + 1..];
    let b = rest.find('"')?;
    Some(rest[..b].to_string())
}

/// Parses an SCS `.mat` material file into primary albedo `.tobj`, diffuse tint, and render flags.
pub fn parse_mat(text: &str) -> ParsedMat {
    let mut effect = String::new();
    let mut rgba = [255u8, 255u8, 255u8, 255u8];
    let mut cur_tex_slot = String::new();
    let mut textures_by_slot: Vec<(String, String)> = Vec::new();
    let mut double_sided = false;

    for raw_line in text.lines() {
        let t = raw_line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("//") {
            continue;
        }
        if t.starts_with("effect") {
            if let Some(q) = extract_quoted_str(t) {
                effect = q.to_lowercase();
            }
        } else if t.starts_with("double_sided") {
            if t.contains("1") || t.to_lowercase().contains("true") {
                double_sided = true;
            }
        } else if t.starts_with("diffuse") && t.contains('{') {
            if let (Some(oa), Some(ob)) = (t.find('{'), t.find('}')) {
                let inner = &t[oa + 1..ob];
                let nums: Vec<f32> = inner
                    .split(',')
                    .filter_map(|p| p.trim().parse::<f32>().ok())
                    .collect();
                if nums.len() >= 3 {
                    for k in 0..3 {
                        // SCS linear diffuse -> sRGB approx clamp
                        rgba[k] = (nums[k].clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                    }
                }
            }
        } else if t.starts_with("texture") && t.contains(':') {
            cur_tex_slot = extract_quoted_str(t)
                .unwrap_or_default()
                .to_lowercase();
            if let Some(src_pos) = t.find("source") {
                if let Some(q) = extract_quoted_str(&t[src_pos..]) {
                    let norm = q.trim_start_matches('/').to_string();
                    if norm.to_lowercase().ends_with(".tobj") {
                        textures_by_slot.push((cur_tex_slot.clone(), norm));
                    }
                }
            }
            if t.ends_with('}') {
                cur_tex_slot.clear();
            }
        } else if t.starts_with("source") && t.contains(':') {
            if let Some(q) = extract_quoted_str(t) {
                let norm = q.trim_start_matches('/').to_string();
                if norm.to_lowercase().ends_with(".tobj") {
                    textures_by_slot.push((cur_tex_slot.clone(), norm));
                }
            }
            if t.ends_with('}') {
                cur_tex_slot.clear();
            }
        } else if t == "}" {
            cur_tex_slot.clear();
        }
    }

    let skip = effect.contains("shadowonly")
        || effect.contains("fakeshadow")
        || effect.contains("collision")
        || effect.contains("occlusion")
        || effect == "empty";
    let is_decal = effect.contains("decal") || effect.contains(".over");
    let alpha_test = effect.contains(".a.")
        || effect.contains("alpha")
        || effect.contains("fence")
        || effect.contains("mask");
    if is_decal || alpha_test || effect.contains("glass") || effect.contains("fence") {
        double_sided = true;
    }

    let pick_tex = |slot_kw: &str| -> Option<String> {
        textures_by_slot
            .iter()
            .find(|(slot, _)| slot.contains(slot_kw))
            .map(|(_, path)| path.clone())
    };
    let texture_tobj = pick_tex("base")
        .or_else(|| pick_tex("color"))
        .or_else(|| pick_tex("diff"))
        .or_else(|| {
            textures_by_slot
                .iter()
                .find(|(slot, path)| {
                    let lc = format!("{slot} {path}").to_lowercase();
                    !lc.contains("nmap")
                        && !lc.contains("normal")
                        && !lc.contains("mask")
                        && !lc.contains("spec")
                })
                .map(|(_, path)| path.clone())
        });

    ParsedMat {
        skip,
        double_sided,
        alpha_test,
        is_decal,
        rgba,
        texture_tobj,
    }
}

fn should_skip_part_name(name: &str) -> bool {
    let lc = name.to_lowercase();
    lc.starts_with("coll")
        || lc.starts_with("shadow")
        || lc.starts_with("occl")
        || lc.starts_with("far")
        || lc.starts_with("lod")
        || lc.starts_with("proxy")
        || lc == "ai"
        || lc.starts_with("ai_")
}

#[derive(Debug, Clone)]
pub struct RawPmgPiece {
    pub mat_idx: usize,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u16>,
}

/// Parses geometry pieces from an SCS `.pmg` v0x15 binary, filtering collision/shadow parts
/// and converting SCS CW triangles into Three.js CCW front-face winding.
pub fn parse_pmg_pieces(data: &[u8]) -> Option<Vec<RawPmgPiece>> {
    parse_pmg_pieces_with_hidden(data, None)
}

/// Parses geometry pieces from an SCS `.pmg` v0x15 binary while skipping `.pmd` Variant-0 hidden parts.
pub fn parse_pmg_pieces_with_hidden(
    data: &[u8],
    hidden_parts: Option<&[bool]>,
) -> Option<Vec<RawPmgPiece>> {
    if data.len() < 112 || &data[1..4] != b"gmP" || data[0] != 0x15 {
        return None;
    }
    let piece_cnt = r_u32(data, 4)? as usize;
    let part_cnt = r_u32(data, 8)? as usize;
    let part_off = r_u32(data, 76)? as usize;
    let piece_off = r_u32(data, 84)? as usize;
    let str_off = r_u32(data, 88)? as usize;
    let v_off = r_u32(data, 96)? as usize;
    let v_sz = r_u32(data, 100)? as usize;
    let i_off = r_u32(data, 104)? as usize;
    let i_sz = r_u32(data, 108)? as usize;

    if piece_cnt == 0
        || piece_cnt > 2048
        || piece_off + piece_cnt * 100 > data.len()
        || v_off + v_sz > data.len()
        || i_off + i_sz > data.len()
    {
        return None;
    }
    if str_off >= piece_off && (str_off - piece_off) < piece_cnt * 100 {
        return None;
    }

    let mut skipped_pieces = vec![false; piece_cnt];
    if part_cnt > 0 && part_off + part_cnt * 24 <= data.len() {
        for i in 0..part_cnt {
            let po = part_off + i * 24;
            let name_tok = r_u64(data, po).unwrap_or(0);
            let p_name = decode_token(name_tok);
            let pc = r_u32(data, po + 8).unwrap_or(0) as usize;
            let pi = r_u32(data, po + 12).unwrap_or(0) as usize;
            if should_skip_part_name(&p_name)
                || hidden_parts
                    .and_then(|h| h.get(i).copied())
                    .unwrap_or(false)
            {
                for idx in pi..pi.saturating_add(pc).min(piece_cnt) {
                    skipped_pieces[idx] = true;
                }
            }
        }
    }

    let mut out = Vec::new();
    let mut total_tris = 0usize;

    for idx in 0..piece_cnt {
        if skipped_pieces[idx] {
            continue;
        }
        let o = piece_off + idx * 100;
        let edges = r_i32(data, o)? as isize;
        let verts = r_i32(data, o + 4)? as isize;
        let uv_cnt = r_i32(data, o + 12)?;
        let mat_idx = r_i32(data, o + 16)?;
        let stride = r_i32(data, o + 60)? as isize;
        let pos_off = r_i32(data, o + 64)? as isize;
        let nrm_off = r_i32(data, o + 68)? as isize;
        let uv_off = r_i32(data, o + 72)? as isize;
        let idx_off = r_i32(data, o + 96)? as isize;

        if edges < 3
            || edges % 3 != 0
            || verts < 3
            || verts > u16::MAX as isize
            || mat_idx < 0
            || stride < 12
            || pos_off < 0
            || idx_off < 0
        {
            continue;
        }
        let edges_u = edges as usize;
        let verts_u = verts as usize;
        let stride_u = stride as usize;
        let pos_u = pos_off as usize;
        let idx_u = idx_off as usize;
        let tri_cnt = edges_u / 3;
        if total_tris + tri_cnt > MAX_MODEL_TRIANGLES && !out.is_empty() {
            continue;
        }

        if pos_u + (verts_u - 1) * stride_u + 12 > data.len() || idx_u + edges_u * 2 > data.len() {
            continue;
        }
        let has_nrm = nrm_off >= 0 && (nrm_off as usize) + (verts_u - 1) * stride_u + 12 <= data.len();
        let has_uv = uv_cnt > 0
            && uv_off >= 0
            && (uv_off as usize) + (verts_u - 1) * stride_u + 8 <= data.len();

        let mut positions = Vec::with_capacity(verts_u);
        let mut normals = Vec::with_capacity(verts_u);
        let mut uvs = if has_uv {
            Vec::with_capacity(verts_u)
        } else {
            Vec::new()
        };

        let mut valid = true;
        for vi in 0..verts_u {
            let vp = pos_u + vi * stride_u;
            let p = [
                r_f32(data, vp)?,
                r_f32(data, vp + 4)?,
                r_f32(data, vp + 8)?,
            ];
            if !p.iter().all(|v| v.is_finite() && v.abs() < 10_000.0) {
                valid = false;
                break;
            }
            positions.push(p);

            if has_nrm {
                let np = (nrm_off as usize) + vi * stride_u;
                let n = [
                    r_f32(data, np).unwrap_or(0.0),
                    r_f32(data, np + 4).unwrap_or(1.0),
                    r_f32(data, np + 8).unwrap_or(0.0),
                ];
                let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                if len > 1e-4 && n.iter().all(|v| v.is_finite()) {
                    normals.push([n[0] / len, n[1] / len, n[2] / len]);
                } else {
                    normals.push([0.0, 1.0, 0.0]);
                }
            } else {
                normals.push([0.0, 1.0, 0.0]);
            }

            if has_uv {
                let up = (uv_off as usize) + vi * stride_u;
                let u = r_f32(data, up).unwrap_or(0.0);
                let v = r_f32(data, up + 4).unwrap_or(0.0);
                // Flip V from DirectX top-down into WebGL/Three.js UV convention cleanly: wait —
                // Three.js TextureLoader default flipY=true expects OpenGL bottom-up V (or 1.0 - v),
                // let's keep raw V or 1.0 - v: wait! TextureLoader flipY=true flips image vertically,
                // meaning DirectX UV (0 at top) matches WebGL ONLY if v -> 1.0 - v!
                if u.is_finite() && v.is_finite() {
                    uvs.push([u.clamp(-64.0, 64.0), (1.0 - v).clamp(-64.0, 64.0)]);
                } else {
                    uvs.push([0.0, 0.0]);
                }
            }
        }
        if !valid {
            continue;
        }

        let mut indices = Vec::with_capacity(edges_u);
        for t in 0..tri_cnt {
            let io = idx_u + t * 6;
            let i0 = r_u16(data, io)?;
            let i1 = r_u16(data, io + 2)?;
            let i2 = r_u16(data, io + 4)?;
            if (i0 as usize) >= verts_u || (i1 as usize) >= verts_u || (i2 as usize) >= verts_u {
                continue;
            }
            // Swap (i1, i2) to convert SCS DirectX CW winding into Three.js CCW front faces
            indices.push(i0);
            indices.push(i2);
            indices.push(i1);
        }
        if indices.len() < 3 {
            continue;
        }
        total_tris += indices.len() / 3;

        out.push(RawPmgPiece {
            mat_idx: mat_idx as usize,
            positions,
            normals,
            uvs,
            indices,
        });
    }

    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Encodes an `EmgModel` into compact Little-Endian `EMG1` binary format.
pub fn encode_emg(model: &EmgModel) -> Result<Vec<u8>, CoreError> {
    if model.pieces.is_empty() {
        return Err(CoreError::Protocol("EMG1 model has zero pieces".into()));
    }
    let piece_count = model.pieces.len().min(u16::MAX as usize) as u16;
    let mut out = Vec::with_capacity(32 + model.pieces.len() * 256);

    // 32-byte header
    out.extend_from_slice(b"EMG1");
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&piece_count.to_le_bytes());
    for v in model.bbox_min {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in model.bbox_max {
        out.extend_from_slice(&v.to_le_bytes());
    }

    for piece in model.pieces.iter().take(piece_count as usize) {
        let vc = piece.positions.len();
        let ic = piece.indices.len();
        let mut pmin = [f32::INFINITY; 3];
        let mut pmax = [f32::NEG_INFINITY; 3];
        for &p in &piece.positions {
            for k in 0..3 {
                pmin[k] = pmin[k].min(p[k]);
                pmax[k] = pmax[k].max(p[k]);
            }
        }
        let max_span = (pmax[0] - pmin[0])
            .max(pmax[1] - pmin[1])
            .max(pmax[2] - pmin[2])
            .max(1e-4);
        let pos_scale = max_span / 65535.0;

        let has_uv = piece.uvs.len() == vc && !piece.uvs.is_empty();
        let mut uv_min = [0.0f32; 2];
        let mut uv_scale = 1.0f32 / 65535.0;
        if has_uv {
            uv_min = [f32::INFINITY; 2];
            let mut uv_max = [f32::NEG_INFINITY; 2];
            for &uv in &piece.uvs {
                uv_min[0] = uv_min[0].min(uv[0]);
                uv_min[1] = uv_min[1].min(uv[1]);
                uv_max[0] = uv_max[0].max(uv[0]);
                uv_max[1] = uv_max[1].max(uv[1]);
            }
            let uv_span = (uv_max[0] - uv_min[0]).max(uv_max[1] - uv_min[1]).max(1e-4);
            uv_scale = uv_span / 65535.0;
        }

        let flags = if has_uv {
            piece.flags | EMG_FLAG_HAS_UV
        } else {
            piece.flags & !EMG_FLAG_HAS_UV
        };

        out.extend_from_slice(&(vc as u32).to_le_bytes());
        out.extend_from_slice(&(ic as u32).to_le_bytes());
        out.extend_from_slice(&piece.tex_id.to_le_bytes());
        out.extend_from_slice(&piece.rgba);
        out.extend_from_slice(&flags.to_le_bytes());
        for v in pmin {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&pos_scale.to_le_bytes());
        for v in uv_min {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&uv_scale.to_le_bytes());

        for &p in &piece.positions {
            for k in 0..3 {
                let q = ((p[k] - pmin[k]) / pos_scale).round().clamp(0.0, 65535.0) as u16;
                out.extend_from_slice(&q.to_le_bytes());
            }
        }
        for i in 0..vc {
            let n = piece.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
            for k in 0..3 {
                let q = (n[k] * 127.0).round().clamp(-127.0, 127.0) as i8;
                out.push(q as u8);
            }
        }
        if has_uv {
            for &uv in &piece.uvs {
                let qu = ((uv[0] - uv_min[0]) / uv_scale).round().clamp(0.0, 65535.0) as u16;
                let qv = ((uv[1] - uv_min[1]) / uv_scale).round().clamp(0.0, 65535.0) as u16;
                out.extend_from_slice(&qu.to_le_bytes());
                out.extend_from_slice(&qv.to_le_bytes());
            }
        }
        for &idx in &piece.indices {
            out.extend_from_slice(&idx.to_le_bytes());
        }
    }

    Ok(out)
}

/// Decodes an `EMG1` binary buffer back into an `EmgModel` (used by unit tests & round-trip checks).
pub fn decode_emg(bytes: &[u8]) -> Result<EmgModel, CoreError> {
    if bytes.len() < 32 || &bytes[0..4] != b"EMG1" {
        return Err(CoreError::Protocol("invalid EMG1 header".into()));
    }
    let version = r_u16(bytes, 4).unwrap_or(0);
    if version != 1 {
        return Err(CoreError::Protocol(format!("unsupported EMG1 version {version}")));
    }
    let piece_count = r_u16(bytes, 6).unwrap_or(0) as usize;
    let bbox_min = [r_f32(bytes, 8).unwrap(), r_f32(bytes, 12).unwrap(), r_f32(bytes, 16).unwrap()];
    let bbox_max = [r_f32(bytes, 20).unwrap(), r_f32(bytes, 24).unwrap(), r_f32(bytes, 28).unwrap()];

    let mut pos = 32usize;
    let mut pieces = Vec::with_capacity(piece_count);
    for _ in 0..piece_count {
        if pos + 44 > bytes.len() {
            return Err(CoreError::Protocol("truncated EMG1 piece header".into()));
        }
        let vc = r_u32(bytes, pos).unwrap() as usize;
        let ic = r_u32(bytes, pos + 4).unwrap() as usize;
        let tex_id = r_u16(bytes, pos + 8).unwrap();
        let rgba = [bytes[pos + 10], bytes[pos + 11], bytes[pos + 12], bytes[pos + 13]];
        let flags = r_u16(bytes, pos + 14).unwrap();
        let pmin = [r_f32(bytes, pos + 16).unwrap(), r_f32(bytes, pos + 20).unwrap(), r_f32(bytes, pos + 24).unwrap()];
        let pscale = r_f32(bytes, pos + 28).unwrap();
        let uv_min = [r_f32(bytes, pos + 32).unwrap(), r_f32(bytes, pos + 36).unwrap()];
        let uv_scale = r_f32(bytes, pos + 40).unwrap();
        pos += 44;

        let has_uv = (flags & EMG_FLAG_HAS_UV) != 0;
        let needed = vc * (6 + 3 + if has_uv { 4 } else { 0 }) + ic * 2;
        if pos + needed > bytes.len() {
            return Err(CoreError::Protocol("truncated EMG1 vertex/index data".into()));
        }

        let mut positions = Vec::with_capacity(vc);
        for _ in 0..vc {
            let x = pmin[0] + r_u16(bytes, pos).unwrap() as f32 * pscale;
            let y = pmin[1] + r_u16(bytes, pos + 2).unwrap() as f32 * pscale;
            let z = pmin[2] + r_u16(bytes, pos + 4).unwrap() as f32 * pscale;
            positions.push([x, y, z]);
            pos += 6;
        }
        let mut normals = Vec::with_capacity(vc);
        for _ in 0..vc {
            let nx = (bytes[pos] as i8) as f32 / 127.0;
            let ny = (bytes[pos + 1] as i8) as f32 / 127.0;
            let nz = (bytes[pos + 2] as i8) as f32 / 127.0;
            normals.push([nx, ny, nz]);
            pos += 3;
        }
        let mut uvs = Vec::new();
        if has_uv {
            uvs.reserve(vc);
            for _ in 0..vc {
                let u = uv_min[0] + r_u16(bytes, pos).unwrap() as f32 * uv_scale;
                let v = uv_min[1] + r_u16(bytes, pos + 2).unwrap() as f32 * uv_scale;
                uvs.push([u, v]);
                pos += 4;
            }
        }
        let mut indices = Vec::with_capacity(ic);
        for _ in 0..ic {
            indices.push(r_u16(bytes, pos).unwrap());
            pos += 2;
        }
        pieces.push(EmgPiece {
            tex_id,
            rgba,
            flags,
            positions,
            normals,
            uvs,
            indices,
        });
    }

    Ok(EmgModel {
        bbox_min,
        bbox_max,
        pieces,
    })
}

/// Extracts all unique `.pmd`/`.pmg`/`.mat`/`.tobj` 3D meshes referenced across `sectors`
/// into `assets/models/<id>.emg`, `assets/models/tex/<texId>.webp`, and `assets/models/manifest.json`.
/// Returns `(pmd_path -> model_id, exported_models, exported_textures)`.
pub fn extract_model_library(
    vfs: &VirtualFs,
    sectors: &[ParsedSector],
    out_dir: &Path,
) -> Result<(HashMap<String, u32>, usize, usize), CoreError> {
    let models_dir = out_dir.join("assets/models");
    let tex_dir = models_dir.join("tex");
    fs::create_dir_all(&models_dir)?;
    fs::create_dir_all(&tex_dir)?;

    let mut pmd_freq: HashMap<String, usize> = HashMap::new();
    for sec in sectors {
        for m in &sec.placed_models {
            *pmd_freq.entry(m.pmd_path.clone()).or_insert(0) += 1;
        }
    }

    let mut unique_pmds: Vec<String> = pmd_freq.keys().cloned().collect();
    unique_pmds.sort();

    if unique_pmds.is_empty() {
        let manifest = ModelsManifest {
            models: BTreeMap::new(),
            textures: BTreeMap::new(),
        };
        fs::write(
            models_dir.join("manifest.json"),
            serde_json::to_vec(&manifest)
                .map_err(|e| CoreError::Protocol(format!("serialize models manifest: {e}")))?,
        )?;
        return Ok((HashMap::new(), 0, 0));
    }

    struct IntermediateModel {
        pmd_path: String,
        bbox_min: [f32; 3],
        bbox_max: [f32; 3],
        pieces: Vec<(Option<String>, [u8; 4], u16, Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u16>)>,
    }

    // 1. Parse all unique PMDs + PMGs + MATs in parallel via Rayon
    let parsed_models: Vec<IntermediateModel> = unique_pmds
        .par_iter()
        .filter_map(|pmd_path| {
            let pmd_bytes = vfs.read_file(pmd_path).ok()?;
            let mat_paths = parse_pmd_materials(&pmd_bytes)?;
            let hidden_parts = parse_pmd_variant0_hidden_parts(&pmd_bytes);
            let pmg_path = if let Some(stem) = pmd_path.strip_suffix(".pmd") {
                format!("{stem}.pmg")
            } else {
                format!("{pmd_path}.pmg")
            };
            let pmg_bytes = vfs.read_file(&pmg_path).ok()?;
            let raw_pieces = parse_pmg_pieces_with_hidden(&pmg_bytes, hidden_parts.as_deref())?;

            let parsed_mats: Vec<Option<ParsedMat>> = mat_paths
                .iter()
                .map(|mp| {
                    if mp.is_empty() {
                        return None;
                    }
                    let mb = vfs.read_file(mp).ok()?;
                    let txt = String::from_utf8_lossy(&mb);
                    Some(parse_mat(&txt))
                })
                .collect();

            let mut bbox_min = [f32::INFINITY; 3];
            let mut bbox_max = [f32::NEG_INFINITY; 3];
            let mut out_pieces = Vec::new();

            for rp in raw_pieces {
                let mat = parsed_mats.get(rp.mat_idx).and_then(|m| m.as_ref());
                if let Some(m) = mat {
                    if m.skip {
                        continue;
                    }
                }
                for &p in &rp.positions {
                    for k in 0..3 {
                        bbox_min[k] = bbox_min[k].min(p[k]);
                        bbox_max[k] = bbox_max[k].max(p[k]);
                    }
                }
                let mut flags = 0u16;
                if let Some(m) = mat {
                    if m.double_sided {
                        flags |= EMG_FLAG_DOUBLE_SIDED;
                    }
                    if m.alpha_test {
                        flags |= EMG_FLAG_ALPHA_TEST;
                    }
                    if m.is_decal {
                        flags |= EMG_FLAG_DECAL;
                    }
                }
                let rgba = mat.map(|m| m.rgba).unwrap_or([220, 224, 230, 255]);
                let tobj = mat.and_then(|m| m.texture_tobj.clone());
                out_pieces.push((
                    tobj,
                    rgba,
                    flags,
                    rp.positions,
                    rp.normals,
                    rp.uvs,
                    rp.indices,
                ));
            }

            if out_pieces.is_empty() || !bbox_min[0].is_finite() {
                return None;
            }
            let freq = pmd_freq.get(pmd_path).copied().unwrap_or(0);
            let bbox_max_span = (bbox_max[0] - bbox_min[0])
                .max(bbox_max[1] - bbox_min[1])
                .max(bbox_max[2] - bbox_min[2]);
            if freq < 3 && bbox_max_span < 25.0 {
                return None;
            }
            Some(IntermediateModel {
                pmd_path: pmd_path.clone(),
                bbox_min,
                bbox_max,
                pieces: out_pieces,
            })
        })
        .collect();

    // 2. Collect unique .tobj paths & decode/encode WebP textures in parallel (<= 256x256)
    let mut unique_tobjs: Vec<String> = parsed_models
        .iter()
        .flat_map(|m| m.pieces.iter().filter_map(|p| p.0.clone()))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    unique_tobjs.sort();

    let encoded_texs: Vec<(String, Vec<u8>)> = unique_tobjs
        .par_iter()
        .filter_map(|tobj| {
            let raw = vfs.read_texture(tobj).ok()?;
            let img = decode_raw_texture(&raw).ok()?;
            let max_dim = 128u32;
            let resized = if img.width() > max_dim || img.height() > max_dim {
                image::imageops::resize(
                    &img,
                    max_dim.min(img.width()),
                    max_dim.min(img.height()),
                    FilterType::Triangle,
                )
            } else {
                img
            };
            let webp = encode_rgba_to_webp(&resized).ok()?;
            Some((tobj.clone(), webp))
        })
        .collect();

    let mut tex_id_by_path: HashMap<String, u16> = HashMap::with_capacity(encoded_texs.len());
    let mut tex_manifest: BTreeMap<String, String> = BTreeMap::new();
    for (idx, (tobj, webp)) in encoded_texs.iter().enumerate() {
        if idx >= u16::MAX as usize {
            break;
        }
        let tid = idx as u16;
        let rel = format!("assets/models/tex/{tid}.webp");
        fs::write(tex_dir.join(format!("{tid}.webp")), webp)?;
        tex_id_by_path.insert(tobj.clone(), tid);
        tex_manifest.insert(tid.to_string(), rel);
    }

    // 3. Encode & write .emg files in parallel
    let model_id_pairs: Vec<(u32, String, String, Vec<u8>)> = parsed_models
        .par_iter()
        .enumerate()
        .filter_map(|(idx, im)| {
            let mid = idx as u32;
            let emg_pieces: Vec<EmgPiece> = im
                .pieces
                .iter()
                .map(|(tobj, rgba, flags, pos, nrm, uvs, indices)| EmgPiece {
                    tex_id: tobj
                        .as_ref()
                        .and_then(|p| tex_id_by_path.get(p).copied())
                        .unwrap_or(NO_TEXTURE_ID),
                    rgba: *rgba,
                    flags: *flags,
                    positions: pos.clone(),
                    normals: nrm.clone(),
                    uvs: uvs.clone(),
                    indices: indices.clone(),
                })
                .collect();
            let bytes = encode_emg(&EmgModel {
                bbox_min: im.bbox_min,
                bbox_max: im.bbox_max,
                pieces: emg_pieces,
            })
            .ok()?;
            Some((mid, im.pmd_path.clone(), format!("assets/models/{mid}.emg"), bytes))
        })
        .collect();

    let mut pmd_to_id: HashMap<String, u32> = HashMap::with_capacity(model_id_pairs.len());
    let mut model_manifest: BTreeMap<String, String> = BTreeMap::new();
    for (mid, pmd_path, rel, bytes) in &model_id_pairs {
        fs::write(models_dir.join(format!("{mid}.emg")), bytes)?;
        pmd_to_id.insert(pmd_path.clone(), *mid);
        model_manifest.insert(mid.to_string(), rel.clone());
    }

    let manifest = ModelsManifest {
        models: model_manifest,
        textures: tex_manifest,
    };
    fs::write(
        models_dir.join("manifest.json"),
        serde_json::to_vec(&manifest)
            .map_err(|e| CoreError::Protocol(format!("serialize models manifest: {e}")))?,
    )?;

    let model_cnt = pmd_to_id.len();
    let tex_cnt = tex_id_by_path.len();
    Ok((pmd_to_id, model_cnt, tex_cnt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emg1_encode_decode_round_trip() {
        let model = EmgModel {
            bbox_min: [-10.0, 0.0, -5.0],
            bbox_max: [10.0, 8.0, 5.0],
            pieces: vec![EmgPiece {
                tex_id: 7,
                rgba: [240, 235, 220, 255],
                flags: EMG_FLAG_DOUBLE_SIDED,
                positions: vec![[-10.0, 0.0, -5.0], [10.0, 0.0, 5.0], [0.0, 8.0, 0.0]],
                normals: vec![[0.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                uvs: vec![[0.0, 0.0], [2.5, -1.5], [1.25, 0.75]],
                indices: vec![0, 2, 1],
            }],
        };
        let bytes = encode_emg(&model).unwrap();
        let decoded = decode_emg(&bytes).unwrap();
        assert_eq!(decoded.pieces.len(), 1);
        let p = &decoded.pieces[0];
        assert_eq!(p.tex_id, 7);
        assert_eq!(p.rgba, [240, 235, 220, 255]);
        assert_eq!(p.indices, vec![0, 2, 1]);
        assert!((p.positions[1][0] - 10.0).abs() < 0.01);
        assert!((p.uvs[1][0] - 2.5).abs() < 0.01);
        assert!((p.uvs[1][1] - (-1.5)).abs() < 0.01);
    }

    #[test]
    fn parses_mat_texture_base_and_shadow_skip() {
        let mat_txt = r#"
effect : "eut2.dif.spec.rfx" {
    diffuse : { 1.0 , 0.5 , 0.25 }
    texture : "texture_nmap" { source : "/material/nrm.tobj" }
    texture : "texture_base" { source : "/material/wall_01.tobj" }
}
"#;
        let parsed = parse_mat(mat_txt);
        assert!(!parsed.skip);
        assert_eq!(parsed.texture_tobj.as_deref(), Some("material/wall_01.tobj"));
        assert!(parsed.rgba[0] == 255 && parsed.rgba[2] < 160);

        let shad = parse_mat("effect : \"eut2.fakeshadow.rfx\" {}");
        assert!(shad.skip);
    }

    #[test]
    fn parses_pmd_variant0_hidden_parts_visible_attribute() {
        // Build minimal PMD v4 with 2 parts, 2 attributes ("visible"), variant 0: part0=1, part1=0
        fn encode_token(s: &str) -> u64 {
            const ALPHABET: &[u8] = b"\x000123456789abcdefghijklmnopqrstuvwxyz_";
            let mut v = 0u64;
            let mut pow = 1u64;
            for b in s.bytes().take(12) {
                let code = ALPHABET.iter().position(|&c| c == b).unwrap_or(0) as u64;
                v += code * pow;
                pow *= 38;
            }
            v
        }

        let mut data = vec![0u8; 64];
        data[0..4].copy_from_slice(&4u32.to_le_bytes()); // ver = 4
        data[4..8].copy_from_slice(&1u32.to_le_bytes()); // mat_cnt = 1
        data[16..20].copy_from_slice(&1u32.to_le_bytes()); // variant_cnt = 1
        data[20..24].copy_from_slice(&2u32.to_le_bytes()); // part_cnt = 2
        data[24..28].copy_from_slice(&2u32.to_le_bytes()); // att_cnt = 2
        data[28..32].copy_from_slice(&8u32.to_le_bytes()); // att_val_sz = 8

        let part_att_off = data.len() as u32;
        data[44..48].copy_from_slice(&part_att_off.to_le_bytes());
        // part 0 -> att 0..1; part 1 -> att 1..2
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&2u32.to_le_bytes());

        let att_off = data.len() as u32;
        data[48..52].copy_from_slice(&att_off.to_le_bytes());
        let vis_tok = encode_token("visible");
        // att 0: visible, type 0, val_rel 0
        data.extend_from_slice(&vis_tok.to_le_bytes());
        data.extend_from_slice(&0i32.to_le_bytes());
        data.extend_from_slice(&0i32.to_le_bytes());
        // att 1: visible, type 0, val_rel 4
        data.extend_from_slice(&vis_tok.to_le_bytes());
        data.extend_from_slice(&0i32.to_le_bytes());
        data.extend_from_slice(&4i32.to_le_bytes());

        let att_val_off = data.len() as u32;
        data[52..56].copy_from_slice(&att_val_off.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes()); // part 0 visible = 1
        data.extend_from_slice(&0u32.to_le_bytes()); // part 1 visible = 0

        let hidden = parse_pmd_variant0_hidden_parts(&data).unwrap();
        assert_eq!(hidden, vec![false, true]);
    }
}
