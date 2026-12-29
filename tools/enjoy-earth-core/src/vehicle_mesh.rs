//! On-demand local 3D vehicle extractor (trucks & trailers from user-owned Steam `.scs` archives).
//! STRICT COPYRIGHT BOUNDARY: Intended ONLY for local desktop caching (`127.0.0.1` loopback),
//! never for CDN/server redistribution.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::hashfs::VirtualFs;
use crate::pmg_mesh::{
    encode_emg, parse_mat, parse_pmd_materials, parse_pmd_variant0_hidden_parts,
    parse_pmg_pieces_with_hidden, EmgModel, EmgPiece, ParsedMat, NO_TEXTURE_ID,
};
use crate::CoreError;

pub const MAX_TRUCK_TRIANGLES: usize = 6_000;
pub const MAX_TRAILER_TRIANGLES: usize = 4_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VehicleMeshMeta {
    pub category: String,
    pub key: String,
    pub pmd_path: String,
    pub width_m: f32,
    pub height_m: f32,
    pub length_m: f32,
    pub kingpin_z: f32,
    pub wheelbase_m: f32,
    pub triangle_count: usize,
}

#[derive(Debug, Clone)]
pub struct ExtractedVehicleAsset {
    pub meta: VehicleMeshMeta,
    pub emg_bytes: Vec<u8>,
}

pub fn sanitize_vehicle_key(raw: &str) -> Option<String> {
    let clean = raw.trim().to_lowercase();
    if clean.is_empty() || clean.len() > 80 {
        return None;
    }
    if !clean
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.' || b == b'-')
    {
        return None;
    }
    if clean.contains("..") {
        return None;
    }
    Some(clean)
}

fn find_first_quoted_path(text: &str, key_prefix: &str, suffix: &str) -> Option<String> {
    for raw in text.lines() {
        let t = raw.trim();
        if t.starts_with('#') || t.starts_with("//") {
            continue;
        }
        if t.starts_with(key_prefix) {
            let a = t.find('"')?;
            let rest = &t[a + 1..];
            let b = rest.find('"')?;
            let p = rest[..b].trim_start_matches('/').to_string();
            if p.to_lowercase().ends_with(suffix) {
                return Some(p);
            }
        }
    }
    None
}

/// Resolves the primary `.pmd` model path for a truck (`brand.model`) or trailer (`body_type`)
/// from the mounted Steam VFS.
pub fn resolve_vehicle_pmd_path(vfs: &VirtualFs, category: &str, key: &str) -> Option<String> {
    let clean_key = sanitize_vehicle_key(key)?;
    match category {
        "truck" => {
            for subdir in ["cabin", "chassis"] {
                let dir = format!("def/vehicle/truck/{clean_key}/{subdir}");
                if let Ok(entries) = vfs.list_dir(&dir) {
                    for e in entries {
                        if !e.is_dir && e.name.ends_with(".sii") {
                            let p = format!("{dir}/{}", e.name);
                            if let Ok(bytes) = vfs.read_file(&p) {
                                let txt = String::from_utf8_lossy(&bytes);
                                if let Some(pmd) = find_first_quoted_path(&txt, "detail_model:", ".pmd")
                                    .or_else(|| find_first_quoted_path(&txt, "model:", ".pmd"))
                                {
                                    return Some(pmd);
                                }
                            }
                        }
                    }
                }
            }
            None
        }
        "trailer" => {
            for dir in [
                format!("def/vehicle/trailer_owned/scs.{clean_key}/body"),
                format!("def/vehicle/trailer/{clean_key}"),
            ] {
                if let Ok(entries) = vfs.list_dir(&dir) {
                    for e in entries {
                        if !e.is_dir && e.name.ends_with(".sii") {
                            let p = format!("{dir}/{}", e.name);
                            if let Ok(bytes) = vfs.read_file(&p) {
                                let txt = String::from_utf8_lossy(&bytes);
                                if let Some(pmd) = find_first_quoted_path(&txt, "detail_model:", ".pmd")
                                    .or_else(|| find_first_quoted_path(&txt, "model:", ".pmd"))
                                {
                                    return Some(pmd);
                                }
                            }
                        }
                    }
                }
            }
            let direct = format!("def/vehicle/trailer/{clean_key}.sui");
            if let Ok(bytes) = vfs.read_file(&direct) {
                let txt = String::from_utf8_lossy(&bytes);
                if let Some(pmd) = find_first_quoted_path(&txt, "detail_model:", ".pmd")
                    .or_else(|| find_first_quoted_path(&txt, "model:", ".pmd"))
                {
                    return Some(pmd);
                }
            }
            None
        }
        _ => None,
    }
}

/// Extracts a lightweight `.emg` vehicle mesh and dimensional metadata directly from local `.scs` VFS.
pub fn extract_vehicle_emg(
    vfs: &VirtualFs,
    category: &str,
    key: &str,
) -> Result<ExtractedVehicleAsset, CoreError> {
    let clean_key = sanitize_vehicle_key(key)
        .ok_or_else(|| CoreError::InvalidInput(format!("invalid vehicle key: {key}")))?;
    let pmd_path = resolve_vehicle_pmd_path(vfs, category, &clean_key)
        .ok_or_else(|| CoreError::InvalidInput(format!("vehicle def not found: {category}/{clean_key}")))?;
    let pmg_path = pmd_path
        .strip_suffix(".pmd")
        .map(|stem| format!("{stem}.pmg"))
        .unwrap_or_else(|| format!("{pmd_path}.pmg"));

    let pmd_bytes = vfs
        .read_file(&pmd_path)
        .map_err(|e| CoreError::Archive(format!("read pmd {pmd_path}: {e}")))?;
    let mat_paths = parse_pmd_materials(&pmd_bytes).unwrap_or_default();
    let hidden_parts = parse_pmd_variant0_hidden_parts(&pmd_bytes);
    let pmg_bytes = vfs
        .read_file(&pmg_path)
        .map_err(|e| CoreError::Archive(format!("read pmg {pmg_path}: {e}")))?;
    let raw_pieces = parse_pmg_pieces_with_hidden(&pmg_bytes, hidden_parts.as_deref())
        .ok_or_else(|| CoreError::Protocol(format!("malformed pmg: {pmg_path}")))?;

    let parsed_mats: Vec<Option<ParsedMat>> = mat_paths
        .iter()
        .map(|mp| {
            if mp.is_empty() {
                return None;
            }
            let mb = vfs.read_file(mp).ok()?;
            Some(parse_mat(&String::from_utf8_lossy(&mb)))
        })
        .collect();

    let max_tris = if category == "truck" {
        MAX_TRUCK_TRIANGLES
    } else {
        MAX_TRAILER_TRIANGLES
    };

    let mut bbox_min = [f32::INFINITY; 3];
    let mut bbox_max = [f32::NEG_INFINITY; 3];
    let mut pieces = Vec::new();
    let mut tri_total = 0usize;

    for rp in raw_pieces {
        let mat = parsed_mats.get(rp.mat_idx).and_then(|m| m.as_ref());
        if let Some(m) = mat {
            if m.skip {
                continue;
            }
        }
        let rp_tris = rp.indices.len() / 3;
        if tri_total + rp_tris > max_tris && !pieces.is_empty() {
            continue;
        }
        for &p in &rp.positions {
            for k in 0..3 {
                bbox_min[k] = bbox_min[k].min(p[k]);
                bbox_max[k] = bbox_max[k].max(p[k]);
            }
        }
        tri_total += rp_tris;
        let rgba = mat.map(|m| m.rgba).unwrap_or([215, 220, 228, 255]);
        pieces.push(EmgPiece {
            tex_id: NO_TEXTURE_ID,
            rgba,
            flags: 0,
            positions: rp.positions,
            normals: rp.normals,
            uvs: rp.uvs,
            indices: rp.indices,
        });
    }

    if pieces.is_empty() || !bbox_min[0].is_finite() {
        return Err(CoreError::Protocol(format!("no drawable pieces in {pmg_path}")));
    }

    let width_m = (bbox_max[0] - bbox_min[0]).abs().max(2.0);
    let height_m = (bbox_max[1] - bbox_min[1]).abs().max(2.2);
    let length_m = (bbox_max[2] - bbox_min[2]).abs().max(4.0);
    let kingpin_z = if category == "truck" {
        bbox_min[2] * 0.4
    } else {
        bbox_min[2] + 1.4
    };
    let wheelbase_m = (length_m * 0.62).max(2.8);

    let emg_bytes = encode_emg(&EmgModel {
        bbox_min,
        bbox_max,
        pieces,
    })?;

    let meta = VehicleMeshMeta {
        category: category.to_string(),
        key: clean_key,
        pmd_path: Path::new(&pmd_path).to_string_lossy().into_owned(),
        width_m,
        height_m,
        length_m,
        kingpin_z,
        wheelbase_m,
        triangle_count: tri_total,
    };

    Ok(ExtractedVehicleAsset { meta, emg_bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_vehicle_keys_against_traversal() {
        assert_eq!(sanitize_vehicle_key("scania.s_2016"), Some("scania.s_2016".to_string()));
        assert_eq!(sanitize_vehicle_key("curtainsider"), Some("curtainsider".to_string()));
        assert_eq!(sanitize_vehicle_key("../secret"), None);
        assert_eq!(sanitize_vehicle_key("a/b"), None);
        assert_eq!(sanitize_vehicle_key(""), None);
    }

    #[test]
    fn extracts_quoted_pmd_path_from_sii() {
        let txt = r#"
SiiNunit {
accessory_cabin_data : highline.scania.s_2016.cabin {
    detail_model: "/vehicle/truck/scania_2016/cabin.pmd"
}
}
"#;
        assert_eq!(
            find_first_quoted_path(txt, "detail_model:", ".pmd").as_deref(),
            Some("vehicle/truck/scania_2016/cabin.pmd")
        );
    }
}
