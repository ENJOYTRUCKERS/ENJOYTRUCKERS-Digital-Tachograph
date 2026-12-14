use std::fmt;

/// Copyright-clean bounding box dimensions extracted ONLY from the 60-byte `.pmg` header.
/// NEVER parses, reads, or exposes vertex, index, bone, or texture buffers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PmgBBox {
    pub width: f32,
    pub depth: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PmgError {
    TooShort,
    BadMagic,
    UnsupportedVersion(u8),
    InvalidBounds,
}

impl fmt::Display for PmgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PmgError::TooShort => write!(f, "PMG header shorter than 60 bytes"),
            PmgError::BadMagic => write!(f, "invalid PMG signature (expected 'gmP')"),
            PmgError::UnsupportedVersion(v) => write!(f, "unsupported PMG version 0x{v:02x}"),
            PmgError::InvalidBounds => write!(f, "PMG bounding box floats are non-finite or zero"),
        }
    }
}

impl std::error::Error for PmgError {}

fn read_f32_le(bytes: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([
        bytes[off],
        bytes[off + 1],
        bytes[off + 2],
        bytes[off + 3],
    ])
}

/// Reads ONLY the `.pmg` header bounding box (bytes `0..60`) for SCS PMG versions `0x13`, `0x14`, `0x15`.
/// Returns `(width, depth, height)` clamped to sane positive meter bounds.
pub fn read_pmg_bbox(bytes: &[u8]) -> Result<PmgBBox, PmgError> {
    if bytes.len() < 60 {
        return Err(PmgError::TooShort);
    }
    if &bytes[1..4] != b"gmP" {
        return Err(PmgError::BadMagic);
    }
    let version = bytes[0];
    if !matches!(version, 0x13..=0x15) {
        return Err(PmgError::UnsupportedVersion(version));
    }

    // SCS PMG header layout (identical across 0x13, 0x14, 0x15):
    // [0..4]   version + "gmP"
    // [4..20]  piece_count, part_count, bone_count, weight_width (4 x i32)
    // [20..32] bb_center (3 x f32)
    // [32..36] bb_diagonal_size (f32)
    // [36..48] bb_corner1 (min_x, min_y, min_z)
    // [48..60] bb_corner2 (max_x, max_y, max_z)
    // Explicitly STOP at byte 60; NEVER inspect geometry/vertex offsets or buffers.
    let min_x = read_f32_le(bytes, 36);
    let min_y = read_f32_le(bytes, 40);
    let min_z = read_f32_le(bytes, 44);
    let max_x = read_f32_le(bytes, 48);
    let max_y = read_f32_le(bytes, 52);
    let max_z = read_f32_le(bytes, 56);

    if ![min_x, min_y, min_z, max_x, max_y, max_z]
        .iter()
        .all(|v| v.is_finite())
    {
        return Err(PmgError::InvalidBounds);
    }

    let raw_w = (max_x - min_x).abs();
    let raw_h = (max_y - min_y).abs();
    let raw_d = (max_z - min_z).abs();
    if ![raw_w, raw_h, raw_d]
        .iter()
        .all(|v| v.is_finite() && *v <= 10_000.0)
    {
        return Err(PmgError::InvalidBounds);
    }
    if raw_w < 1e-4 && raw_h < 1e-4 && raw_d < 1e-4 {
        return Err(PmgError::InvalidBounds);
    }

    Ok(PmgBBox {
        width: raw_w.clamp(0.1, 500.0),
        depth: raw_d.clamp(0.1, 500.0),
        height: raw_h.clamp(0.1, 500.0),
    })
}

/// Builds a synthetic `.pmg` binary (60-byte header + arbitrary trailing bytes) for unit testing.
pub fn build_synthetic_pmg(
    version: u8,
    min: [f32; 3],
    max: [f32; 3],
    trailing_vertex_junk: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(60 + trailing_vertex_junk.len());
    out.push(version);
    out.extend_from_slice(b"gmP");
    // piece_count, part_count, bone_count, weight_width
    out.extend_from_slice(&1i32.to_le_bytes());
    out.extend_from_slice(&1i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    // bb_center
    let cx = (min[0] + max[0]) * 0.5;
    let cy = (min[1] + max[1]) * 0.5;
    let cz = (min[2] + max[2]) * 0.5;
    out.extend_from_slice(&cx.to_le_bytes());
    out.extend_from_slice(&cy.to_le_bytes());
    out.extend_from_slice(&cz.to_le_bytes());
    // bb_diagonal_size
    let diag = ((max[0] - min[0]).powi(2)
        + (max[1] - min[1]).powi(2)
        + (max[2] - min[2]).powi(2))
    .sqrt();
    out.extend_from_slice(&diag.to_le_bytes());
    // bb_corner1 (min) & bb_corner2 (max)
    for v in min {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in max {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(trailing_vertex_junk);
    out
}
