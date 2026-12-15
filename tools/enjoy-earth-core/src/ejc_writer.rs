use std::collections::HashMap;
use std::f32::consts::PI;

use crate::sector::{ParsedArea, ParsedBuilding, ParsedPrefab, ParsedProp, ParsedRoad, ParsedSector};
use crate::terrain::{downsample_terrain_grid, TerrainGrid, SECTOR_SIZE_M};
use crate::CoreError;

#[derive(Debug, Clone)]
pub struct EjcModelInstance {
    pub model_id: u32,
    pub pos: [f32; 3],
    pub yaw_rad: f32,
    pub scale: f32,
    pub flags: u16,
}

#[derive(Debug, Clone)]
pub struct EjcChunk {
    pub version: u16,
    pub lod: u8,
    pub flags: u8,
    pub sector_x: i32,
    pub sector_z: i32,
    pub origin_x: f32,
    pub origin_z: f32,
    pub elev_base: f32,
    pub elev_scale: f32,
    pub pos_scale: f32,
    pub terrain: TerrainGrid,
    pub roads: Vec<ParsedRoad>,
    pub prefabs: Vec<ParsedPrefab>,
    pub buildings: Vec<ParsedBuilding>,
    pub props: Vec<ParsedProp>,
    pub water: Vec<ParsedArea>,
    pub model_instances: Vec<EjcModelInstance>,
}

#[derive(Debug, Clone)]
pub struct E2dRoad {
    pub road_class: u8,
    pub flags: u8,
    pub width_dm: u16,
    pub points: Vec<[f32; 2]>,
}

#[derive(Debug, Clone)]
pub struct E2dPoly {
    pub kind: u8,
    pub points: Vec<[f32; 2]>,
}

#[derive(Debug, Clone)]
pub struct E2dLabel {
    pub kind: u8,
    pub priority: u8,
    pub x: f32,
    pub z: f32,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct E2dTile {
    pub version: u16,
    pub zoom: u8,
    pub flags: u8,
    pub tile_x: i32,
    pub tile_y: i32,
    pub origin_x: f32,
    pub origin_z: f32,
    pub extent_m: f32,
    pub roads: Vec<E2dRoad>,
    pub polys: Vec<E2dPoly>,
    pub labels: Vec<E2dLabel>,
}

#[inline]
fn quantize_i16(val: f32, origin: f32, scale: f32) -> i16 {
    let q = ((val - origin) / scale).round();
    q.clamp(-32767.0, 32767.0) as i16
}

#[inline]
fn dequantize_i16(q: i16, origin: f32, scale: f32) -> f32 {
    origin + (q as f32) * scale
}

#[inline]
fn quantize_yaw_i16(yaw_rad: f32) -> i16 {
    let mut wrapped = yaw_rad % (2.0 * PI);
    if wrapped > PI {
        wrapped -= 2.0 * PI;
    } else if wrapped < -PI {
        wrapped += 2.0 * PI;
    }
    ((wrapped / PI) * 32767.0).round().clamp(-32767.0, 32767.0) as i16
}

#[inline]
fn dequantize_yaw_i16(q: i16) -> f32 {
    (q as f32 / 32767.0) * PI
}

#[inline]
fn quantize_u16_norm(val: f32, origin: f32, extent: f32) -> u16 {
    if extent <= 0.0 {
        return 0;
    }
    let t = ((val - origin) / extent).clamp(0.0, 1.0);
    (t * 65535.0).round().clamp(0.0, 65535.0) as u16
}

#[inline]
fn dequantize_u16_norm(q: u16, origin: f32, extent: f32) -> f32 {
    origin + (q as f32 / 65535.0) * extent
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    /// Validates that `count * min_record_bytes` fits inside remaining bytes without overflow,
    /// preventing OOM DoS from untrusted `u32`/`u16` counts before `Vec::with_capacity`.
    fn checked_count(&self, count: usize, min_record_bytes: usize, what: &str) -> Result<usize, CoreError> {
        let needed = count
            .checked_mul(min_record_bytes)
            .ok_or_else(|| CoreError::Protocol(format!("{what} count overflow")))?;
        if needed > self.remaining() {
            return Err(CoreError::Protocol(format!(
                "{what} count {count} exceeds remaining buffer ({} bytes)",
                self.remaining()
            )));
        }
        Ok(count)
    }

    fn read_checked_u32_count(&mut self, min_record_bytes: usize, what: &str) -> Result<usize, CoreError> {
        let count = self.read_u32()? as usize;
        self.checked_count(count, min_record_bytes, what)
    }

    fn read_checked_u16_count(&mut self, min_record_bytes: usize, what: &str) -> Result<usize, CoreError> {
        let count = self.read_u16()? as usize;
        self.checked_count(count, min_record_bytes, what)
    }

    fn seek(&mut self, pos: usize) -> Result<(), CoreError> {
        if pos > self.buf.len() {
            return Err(CoreError::Protocol("section offset out of bounds".into()));
        }
        self.pos = pos;
        Ok(())
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], CoreError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| CoreError::Protocol("buffer offset overflow".into()))?;
        if end > self.buf.len() {
            return Err(CoreError::Protocol("unexpected EOF".into()));
        }
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn read_u8(&mut self) -> Result<u8, CoreError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, CoreError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Result<i16, CoreError> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, CoreError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Result<i32, CoreError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_f32(&mut self) -> Result<f32, CoreError> {
        let b = self.read_bytes(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn decimate_polyline_3d(pts: &[[f32; 3]], step: usize) -> Vec<[f32; 3]> {
    if pts.len() <= 2 || step <= 1 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(pts.len() / step + 2);
    out.push(pts[0]);
    let mut i = step;
    while i + 1 < pts.len() {
        out.push(pts[i]);
        i += step;
    }
    out.push(*pts.last().unwrap());
    out
}

/// Builds an `EjcChunk` for the given `lod` (`0..=3`) from a parsed sector and LOD0 terrain grid.
pub fn build_ejc_chunk_for_lod(
    sector: &ParsedSector,
    lod0_terrain: &TerrainGrid,
    lod: u8,
) -> EjcChunk {
    build_ejc_chunk_for_lod_with_models(sector, lod0_terrain, lod, None)
}

/// Builds an `EjcChunk` with optional `.emg` model ID mappings for real 3D mesh instancing.
pub fn build_ejc_chunk_for_lod_with_models(
    sector: &ParsedSector,
    lod0_terrain: &TerrainGrid,
    lod: u8,
    pmd_to_id: Option<&HashMap<String, u32>>,
) -> EjcChunk {
    let target_gs = match lod {
        0 => 129u16,
        1 => 65u16,
        2 => 33u16,
        _ => 17u16,
    };
    let terrain = downsample_terrain_grid(lod0_terrain, target_gs);
    let origin_x = (sector.sx as f32 + 0.5) * SECTOR_SIZE_M;
    let origin_z = (sector.sz as f32 + 0.5) * SECTOR_SIZE_M;

    // Keep major & regional roads across LOD2/LOD3 so highways never break up at 11-25km altitude
    let roads: Vec<ParsedRoad> = sector
        .roads
        .iter()
        .filter(|r| match lod {
            0 | 1 => true,
            _ => r.road_class <= 3 || r.road_class == 6,
        })
        .map(|r| {
            let mut cloned = r.clone();
            let stride = match lod {
                0 => 1,
                1 => 2,
                _ => 4,
            };
            cloned.points = decimate_polyline_3d(&r.points, stride);
            cloned
        })
        .collect();

    let prefabs: Vec<ParsedPrefab> = match lod {
        0 => sector.prefabs.clone(),
        1 | 2 => {
            let stride = if lod == 1 { 2 } else { 3 };
            sector
                .prefabs
                .iter()
                .map(|pf| {
                    let mut c = pf.clone();
                    c.curves = pf
                        .curves
                        .iter()
                        .map(|cv| decimate_polyline_3d(cv, stride))
                        .collect();
                    c
                })
                .collect()
        }
        _ => Vec::new(),
    };

    let buildings: Vec<ParsedBuilding> = match lod {
        0 | 1 => sector.buildings.clone(),
        2 => sector
            .buildings
            .iter()
            .filter(|b| b.width * b.depth >= 64.0)
            .cloned()
            .collect(),
        _ => Vec::new(),
    };

    let props: Vec<ParsedProp> = match lod {
        0 => {
            // Cap ultra-dense sectors cleanly while keeping visual fidelity
            if sector.props.len() > 6000 {
                let stride = (sector.props.len() / 6000).max(1);
                sector.props.iter().step_by(stride).cloned().collect()
            } else {
                sector.props.clone()
            }
        }
        1 => sector
            .props
            .iter()
            .filter(|p| p.kind == 0 || p.kind == 1)
            .step_by(2)
            .cloned()
            .collect(),
        _ => Vec::new(),
    };

    let water: Vec<ParsedArea> = match lod {
        0..=2 => sector.areas.clone(),
        _ => sector
            .areas
            .iter()
            .filter(|a| a.kind == 0 || a.kind == 1)
            .cloned()
            .collect(),
    };

    let model_instances: Vec<EjcModelInstance> = match (lod, pmd_to_id) {
        (0 | 1, Some(map)) => sector
            .placed_models
            .iter()
            .filter_map(|pm| {
                let mid = *map.get(&pm.pmd_path)?;
                if lod == 1 && !pm.is_prefab {
                    // Keep prefabs + landmarks/bridges in LOD1; dense small buildings live in LOD0
                    let lc = pm.pmd_path.to_lowercase();
                    if !(lc.contains("bridge")
                        || lc.contains("viaduct")
                        || lc.contains("landmark")
                        || lc.contains("warehouse")
                        || lc.contains("factory")
                        || lc.contains("terminal")
                        || lc.contains("port")
                        || lc.contains("stadium"))
                    {
                        return None;
                    }
                }
                Some(EjcModelInstance {
                    model_id: mid,
                    pos: pm.pos,
                    yaw_rad: pm.yaw_rad,
                    scale: pm.scale,
                    flags: if pm.is_prefab { 1 } else { 0 },
                })
            })
            .collect(),
        _ => Vec::new(),
    };

    // Determine elevation range & scales
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut max_abs_xz = 2000.0f32;

    for &h in &terrain.heights {
        if h.is_finite() {
            min_y = min_y.min(h);
            max_y = max_y.max(h);
        }
    }
    for r in &roads {
        for p in &r.points {
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
            max_abs_xz = max_abs_xz
                .max((p[0] - origin_x).abs())
                .max((p[2] - origin_z).abs());
        }
    }
    for pf in &prefabs {
        for p in &pf.nodes {
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
            max_abs_xz = max_abs_xz
                .max((p[0] - origin_x).abs())
                .max((p[2] - origin_z).abs());
        }
    }
    for b in &buildings {
        min_y = min_y.min(b.cy);
        max_y = max_y.max(b.cy + b.height);
    }
    for m in &model_instances {
        min_y = min_y.min(m.pos[1]);
        max_y = max_y.max(m.pos[1]);
        max_abs_xz = max_abs_xz
            .max((m.pos[0] - origin_x).abs())
            .max((m.pos[2] - origin_z).abs());
    }

    if !min_y.is_finite() || !max_y.is_finite() {
        min_y = 0.0;
        max_y = 0.0;
    }

    let elev_base = (min_y + max_y) * 0.5;
    let half_relief = (max_y - min_y) * 0.5 + 1.0;
    let elev_scale = if half_relief > 640.0 {
        half_relief / 32000.0
    } else {
        0.02f32
    };
    let pos_scale = if max_abs_xz > 2040.0 {
        (max_abs_xz / 32000.0).max(0.0625)
    } else {
        0.0625f32
    };

    let flags = if terrain.dem_blend_weight > 0 { 0x01 } else { 0x00 };

    EjcChunk {
        version: 1,
        lod,
        flags,
        sector_x: sector.sx,
        sector_z: sector.sz,
        origin_x,
        origin_z,
        elev_base,
        elev_scale,
        pos_scale,
        terrain,
        roads,
        prefabs,
        buildings,
        props,
        water,
        model_instances,
    }
}

/// Encodes an `EjcChunk` to the exact Little-Endian `EJC1` wire format (`PROTOCOL.md`).
pub fn encode_ejc(chunk: &EjcChunk) -> Result<Vec<u8>, CoreError> {
    let gs = chunk.terrain.grid_size as usize;
    if chunk.terrain.heights.len() != gs * gs || chunk.terrain.biomes.len() != gs * gs * 4 {
        return Err(CoreError::Protocol("terrain grid dimensions mismatch".into()));
    }

    let mut out = vec![0u8; 64];

    // 1. Terrain section
    let off_terrain = out.len() as u32;
    out.extend_from_slice(&chunk.terrain.grid_size.to_le_bytes());
    out.push(chunk.terrain.dem_blend_weight);
    out.push(0u8); // pad
    for &h in &chunk.terrain.heights {
        let qy = quantize_i16(h, chunk.elev_base, chunk.elev_scale);
        out.extend_from_slice(&qy.to_le_bytes());
    }
    out.extend_from_slice(&chunk.terrain.biomes);

    // 2. Roads 3D section
    let off_roads = out.len() as u32;
    out.extend_from_slice(&(chunk.roads.len() as u32).to_le_bytes());
    for r in &chunk.roads {
        let pt_count = r.points.len().min(u16::MAX as usize) as u16;
        let width_dm = (r.width_m * 10.0).round().clamp(1.0, u16::MAX as f32) as u16;
        out.push(r.road_class);
        out.push(r.lanes_fwd);
        out.push(r.lanes_bwd);
        out.push(r.flags);
        out.extend_from_slice(&width_dm.to_le_bytes());
        out.extend_from_slice(&pt_count.to_le_bytes());
        for p in r.points.iter().take(pt_count as usize) {
            out.extend_from_slice(&quantize_i16(p[0], chunk.origin_x, chunk.pos_scale).to_le_bytes());
            out.extend_from_slice(&quantize_i16(p[1], chunk.elev_base, chunk.elev_scale).to_le_bytes());
            out.extend_from_slice(&quantize_i16(p[2], chunk.origin_z, chunk.pos_scale).to_le_bytes());
        }
    }

    // 3. Prefabs 3D section
    let off_prefabs = out.len() as u32;
    out.extend_from_slice(&(chunk.prefabs.len() as u32).to_le_bytes());
    for pf in &chunk.prefabs {
        let node_count = pf.nodes.len().min(u16::MAX as usize) as u16;
        out.push(pf.kind);
        out.push(pf.flags);
        out.extend_from_slice(&node_count.to_le_bytes());
        for p in pf.nodes.iter().take(node_count as usize) {
            out.extend_from_slice(&quantize_i16(p[0], chunk.origin_x, chunk.pos_scale).to_le_bytes());
            out.extend_from_slice(&quantize_i16(p[1], chunk.elev_base, chunk.elev_scale).to_le_bytes());
            out.extend_from_slice(&quantize_i16(p[2], chunk.origin_z, chunk.pos_scale).to_le_bytes());
        }
        let curve_count = pf.curves.len().min(u16::MAX as usize) as u16;
        out.extend_from_slice(&curve_count.to_le_bytes());
        for cv in pf.curves.iter().take(curve_count as usize) {
            let pt_count = cv.len().min(u16::MAX as usize) as u16;
            out.extend_from_slice(&pt_count.to_le_bytes());
            for p in cv.iter().take(pt_count as usize) {
                out.extend_from_slice(&quantize_i16(p[0], chunk.origin_x, chunk.pos_scale).to_le_bytes());
                out.extend_from_slice(&quantize_i16(p[1], chunk.elev_base, chunk.elev_scale).to_le_bytes());
                out.extend_from_slice(&quantize_i16(p[2], chunk.origin_z, chunk.pos_scale).to_le_bytes());
            }
        }
    }

    // 4. Buildings OBB section (16 bytes per building)
    let off_buildings = out.len() as u32;
    out.extend_from_slice(&(chunk.buildings.len() as u32).to_le_bytes());
    for b in &chunk.buildings {
        let cx = quantize_i16(b.cx, chunk.origin_x, chunk.pos_scale);
        let cy = quantize_i16(b.cy, chunk.elev_base, chunk.elev_scale);
        let cz = quantize_i16(b.cz, chunk.origin_z, chunk.pos_scale);
        let w_dm = (b.width * 10.0).round().clamp(1.0, u16::MAX as f32) as u16;
        let h_dm = (b.height * 10.0).round().clamp(1.0, u16::MAX as f32) as u16;
        let d_dm = (b.depth * 10.0).round().clamp(1.0, u16::MAX as f32) as u16;
        let yaw_i16 = quantize_yaw_i16(b.yaw_rad);
        out.extend_from_slice(&cx.to_le_bytes());
        out.extend_from_slice(&cy.to_le_bytes());
        out.extend_from_slice(&cz.to_le_bytes());
        out.extend_from_slice(&w_dm.to_le_bytes());
        out.extend_from_slice(&h_dm.to_le_bytes());
        out.extend_from_slice(&d_dm.to_le_bytes());
        out.extend_from_slice(&yaw_i16.to_le_bytes());
        out.push(b.category);
        out.push(b.roof_style);
    }

    // 5. Props Instanced section (10 bytes per prop)
    let off_props = out.len() as u32;
    out.extend_from_slice(&(chunk.props.len() as u32).to_le_bytes());
    for pr in &chunk.props {
        let scale_u8 = (pr.scale * 50.0).round().clamp(1.0, 255.0) as u8;
        let qx = quantize_i16(pr.pos[0], chunk.origin_x, chunk.pos_scale);
        let qy = quantize_i16(pr.pos[1], chunk.elev_base, chunk.elev_scale);
        let qz = quantize_i16(pr.pos[2], chunk.origin_z, chunk.pos_scale);
        let yaw_i16 = quantize_yaw_i16(pr.yaw_rad);
        out.push(pr.kind);
        out.push(scale_u8);
        out.extend_from_slice(&qx.to_le_bytes());
        out.extend_from_slice(&qy.to_le_bytes());
        out.extend_from_slice(&qz.to_le_bytes());
        out.extend_from_slice(&yaw_i16.to_le_bytes());
    }

    // 6. Water & Areas section
    let off_water = out.len() as u32;
    out.extend_from_slice(&(chunk.water.len() as u32).to_le_bytes());
    for a in &chunk.water {
        let elev_qy = quantize_i16(a.elev, chunk.elev_base, chunk.elev_scale);
        let pt_count = a.points.len().min(u16::MAX as usize) as u16;
        out.push(a.kind);
        out.push(0u8); // pad
        out.extend_from_slice(&elev_qy.to_le_bytes());
        out.extend_from_slice(&pt_count.to_le_bytes());
        for p in a.points.iter().take(pt_count as usize) {
            out.extend_from_slice(&quantize_i16(p[0], chunk.origin_x, chunk.pos_scale).to_le_bytes());
            out.extend_from_slice(&quantize_i16(p[1], chunk.origin_z, chunk.pos_scale).to_le_bytes());
        }
    }

    // 7. Real 3D Model Instances section (16 bytes per instance; optional off_models in header 60..64)
    let off_models = if chunk.model_instances.is_empty() {
        0u32
    } else {
        let off = out.len() as u32;
        out.extend_from_slice(&(chunk.model_instances.len() as u32).to_le_bytes());
        for m in &chunk.model_instances {
            let qx = quantize_i16(m.pos[0], chunk.origin_x, chunk.pos_scale);
            let qy = quantize_i16(m.pos[1], chunk.elev_base, chunk.elev_scale);
            let qz = quantize_i16(m.pos[2], chunk.origin_z, chunk.pos_scale);
            let yaw_i16 = quantize_yaw_i16(m.yaw_rad);
            let scale_u16 = (m.scale * 1000.0).round().clamp(1.0, u16::MAX as f32) as u16;
            out.extend_from_slice(&m.model_id.to_le_bytes());
            out.extend_from_slice(&qx.to_le_bytes());
            out.extend_from_slice(&qy.to_le_bytes());
            out.extend_from_slice(&qz.to_le_bytes());
            out.extend_from_slice(&yaw_i16.to_le_bytes());
            out.extend_from_slice(&scale_u16.to_le_bytes());
            out.extend_from_slice(&m.flags.to_le_bytes());
        }
        off
    };

    // Write 64-byte header
    out[0..4].copy_from_slice(b"EJC1");
    out[4..6].copy_from_slice(&chunk.version.to_le_bytes());
    out[6] = chunk.lod;
    out[7] = chunk.flags;
    out[8..12].copy_from_slice(&chunk.sector_x.to_le_bytes());
    out[12..16].copy_from_slice(&chunk.sector_z.to_le_bytes());
    out[16..20].copy_from_slice(&chunk.origin_x.to_le_bytes());
    out[20..24].copy_from_slice(&chunk.origin_z.to_le_bytes());
    out[24..28].copy_from_slice(&chunk.elev_base.to_le_bytes());
    out[28..32].copy_from_slice(&chunk.elev_scale.to_le_bytes());
    out[32..36].copy_from_slice(&chunk.pos_scale.to_le_bytes());
    out[36..40].copy_from_slice(&off_terrain.to_le_bytes());
    out[40..44].copy_from_slice(&off_roads.to_le_bytes());
    out[44..48].copy_from_slice(&off_prefabs.to_le_bytes());
    out[48..52].copy_from_slice(&off_buildings.to_le_bytes());
    out[52..56].copy_from_slice(&off_props.to_le_bytes());
    out[56..60].copy_from_slice(&off_water.to_le_bytes());
    out[60..64].copy_from_slice(&off_models.to_le_bytes());

    Ok(out)
}

/// Decodes an `EJC1` binary buffer back into an `EjcChunk`.
pub fn decode_ejc(bytes: &[u8]) -> Result<EjcChunk, CoreError> {
    if bytes.len() < 64 {
        return Err(CoreError::Protocol("EJC1 header shorter than 64 bytes".into()));
    }
    let mut cur = Cursor::new(bytes);
    if cur.read_bytes(4)? != b"EJC1" {
        return Err(CoreError::Protocol("invalid EJC1 magic".into()));
    }
    let version = cur.read_u16()?;
    if version != 1 {
        return Err(CoreError::Protocol(format!("unsupported EJC1 version {version}")));
    }
    let lod = cur.read_u8()?;
    let flags = cur.read_u8()?;
    let sector_x = cur.read_i32()?;
    let sector_z = cur.read_i32()?;
    let origin_x = cur.read_f32()?;
    let origin_z = cur.read_f32()?;
    let elev_base = cur.read_f32()?;
    let elev_scale = cur.read_f32()?;
    let pos_scale = cur.read_f32()?;
    let off_terrain = cur.read_u32()? as usize;
    let off_roads = cur.read_u32()? as usize;
    let off_prefabs = cur.read_u32()? as usize;
    let off_buildings = cur.read_u32()? as usize;
    let off_props = cur.read_u32()? as usize;
    let off_water = cur.read_u32()? as usize;
    let off_models = cur.read_u32()? as usize;

    // Terrain
    cur.seek(off_terrain)?;
    let grid_size = cur.read_u16()?;
    if !(2..=513).contains(&grid_size) {
        return Err(CoreError::Protocol(format!(
            "EJC1 terrain grid_size {grid_size} out of allowed range 2..=513"
        )));
    }
    let dem_blend_weight = cur.read_u8()?;
    let _pad = cur.read_u8()?;
    let cells = (grid_size as usize)
        .checked_mul(grid_size as usize)
        .ok_or_else(|| CoreError::Protocol("grid_size overflow".into()))?;
    let heights_bytes = cells
        .checked_mul(2)
        .ok_or_else(|| CoreError::Protocol("terrain heights size overflow".into()))?;
    let biomes_bytes = cells
        .checked_mul(4)
        .ok_or_else(|| CoreError::Protocol("terrain biomes size overflow".into()))?;
    let terrain_total = heights_bytes
        .checked_add(biomes_bytes)
        .ok_or_else(|| CoreError::Protocol("terrain payload size overflow".into()))?;
    if terrain_total > cur.remaining() {
        return Err(CoreError::Protocol(
            "EJC1 terrain payload truncated".into(),
        ));
    }
    let mut heights = Vec::with_capacity(cells);
    for _ in 0..cells {
        let qy = cur.read_i16()?;
        heights.push(dequantize_i16(qy, elev_base, elev_scale));
    }
    let biomes = cur.read_bytes(biomes_bytes)?.to_vec();
    let terrain = TerrainGrid {
        grid_size,
        dem_blend_weight,
        heights,
        biomes,
    };

    // Roads (min 8 bytes per road header)
    cur.seek(off_roads)?;
    let road_count = cur.read_checked_u32_count(8, "EJC1 roads")?;
    let mut roads = Vec::with_capacity(road_count);
    for idx in 0..road_count {
        let road_class = cur.read_u8()?;
        let lanes_fwd = cur.read_u8()?;
        let lanes_bwd = cur.read_u8()?;
        let r_flags = cur.read_u8()?;
        let width_dm = cur.read_u16()?;
        let pt_count = cur.read_checked_u16_count(6, "EJC1 road points")?;
        let mut points = Vec::with_capacity(pt_count);
        for _ in 0..pt_count {
            let qx = cur.read_i16()?;
            let qy = cur.read_i16()?;
            let qz = cur.read_i16()?;
            points.push([
                dequantize_i16(qx, origin_x, pos_scale),
                dequantize_i16(qy, elev_base, elev_scale),
                dequantize_i16(qz, origin_z, pos_scale),
            ]);
        }
        roads.push(ParsedRoad {
            uid: idx as u64,
            start_uid: 0,
            end_uid: 0,
            look_token: String::new(),
            road_class,
            lanes_fwd,
            lanes_bwd,
            flags: r_flags,
            width_m: width_dm as f32 * 0.1,
            speed_limit_kph: 60,
            points,
        });
    }

    // Prefabs (min 6 bytes per prefab header: kind + flags + node_count + curve_count)
    cur.seek(off_prefabs)?;
    let prefab_count = cur.read_checked_u32_count(6, "EJC1 prefabs")?;
    let mut prefabs = Vec::with_capacity(prefab_count);
    for idx in 0..prefab_count {
        let kind = cur.read_u8()?;
        let p_flags = cur.read_u8()?;
        let node_count = cur.read_checked_u16_count(6, "EJC1 prefab nodes")?;
        let mut nodes = Vec::with_capacity(node_count);
        for _ in 0..node_count {
            let qx = cur.read_i16()?;
            let qy = cur.read_i16()?;
            let qz = cur.read_i16()?;
            nodes.push([
                dequantize_i16(qx, origin_x, pos_scale),
                dequantize_i16(qy, elev_base, elev_scale),
                dequantize_i16(qz, origin_z, pos_scale),
            ]);
        }
        let curve_count = cur.read_checked_u16_count(2, "EJC1 prefab curves")?;
        let mut curves = Vec::with_capacity(curve_count);
        for _ in 0..curve_count {
            let pt_count = cur.read_checked_u16_count(6, "EJC1 prefab curve points")?;
            let mut pts = Vec::with_capacity(pt_count);
            for _ in 0..pt_count {
                let qx = cur.read_i16()?;
                let qy = cur.read_i16()?;
                let qz = cur.read_i16()?;
                pts.push([
                    dequantize_i16(qx, origin_x, pos_scale),
                    dequantize_i16(qy, elev_base, elev_scale),
                    dequantize_i16(qz, origin_z, pos_scale),
                ]);
            }
            curves.push(pts);
        }
        prefabs.push(ParsedPrefab {
            uid: idx as u64,
            token: String::new(),
            kind,
            flags: p_flags,
            node_uids: Vec::new(),
            nodes,
            curves,
        });
    }

    // Buildings (16 bytes each)
    cur.seek(off_buildings)?;
    let bld_count = cur.read_checked_u32_count(16, "EJC1 buildings")?;
    let mut buildings = Vec::with_capacity(bld_count);
    for _ in 0..bld_count {
        let cx = dequantize_i16(cur.read_i16()?, origin_x, pos_scale);
        let cy = dequantize_i16(cur.read_i16()?, elev_base, elev_scale);
        let cz = dequantize_i16(cur.read_i16()?, origin_z, pos_scale);
        let width = cur.read_u16()? as f32 * 0.1;
        let height = cur.read_u16()? as f32 * 0.1;
        let depth = cur.read_u16()? as f32 * 0.1;
        let yaw_rad = dequantize_yaw_i16(cur.read_i16()?);
        let category = cur.read_u8()?;
        let roof_style = cur.read_u8()?;
        buildings.push(ParsedBuilding {
            cx,
            cy,
            cz,
            width,
            height,
            depth,
            yaw_rad,
            category,
            roof_style,
        });
    }

    // Props (10 bytes each)
    cur.seek(off_props)?;
    let prop_count = cur.read_checked_u32_count(10, "EJC1 props")?;
    let mut props = Vec::with_capacity(prop_count);
    for _ in 0..prop_count {
        let kind = cur.read_u8()?;
        let scale = cur.read_u8()? as f32 / 50.0;
        let px = dequantize_i16(cur.read_i16()?, origin_x, pos_scale);
        let py = dequantize_i16(cur.read_i16()?, elev_base, elev_scale);
        let pz = dequantize_i16(cur.read_i16()?, origin_z, pos_scale);
        let yaw_rad = dequantize_yaw_i16(cur.read_i16()?);
        props.push(ParsedProp {
            kind,
            scale,
            pos: [px, py, pz],
            yaw_rad,
        });
    }

    // Water & Areas (min 6 bytes per polygon header)
    cur.seek(off_water)?;
    let area_count = cur.read_checked_u32_count(6, "EJC1 water areas")?;
    let mut water = Vec::with_capacity(area_count);
    for _ in 0..area_count {
        let kind = cur.read_u8()?;
        let _pad = cur.read_u8()?;
        let elev = dequantize_i16(cur.read_i16()?, elev_base, elev_scale);
        let pt_count = cur.read_checked_u16_count(4, "EJC1 water points")?;
        let mut points = Vec::with_capacity(pt_count);
        for _ in 0..pt_count {
            let x = dequantize_i16(cur.read_i16()?, origin_x, pos_scale);
            let z = dequantize_i16(cur.read_i16()?, origin_z, pos_scale);
            points.push([x, z]);
        }
        water.push(ParsedArea { kind, elev, points });
    }

    // Model Instances (optional section 7)
    let mut model_instances = Vec::new();
    if off_models > 0 && off_models < bytes.len() {
        cur.seek(off_models)?;
        let model_count = cur.read_checked_u32_count(16, "EJC1 models")?;
        model_instances.reserve(model_count);
        for _ in 0..model_count {
            let model_id = cur.read_u32()?;
            let px = dequantize_i16(cur.read_i16()?, origin_x, pos_scale);
            let py = dequantize_i16(cur.read_i16()?, elev_base, elev_scale);
            let pz = dequantize_i16(cur.read_i16()?, origin_z, pos_scale);
            let yaw_rad = dequantize_yaw_i16(cur.read_i16()?);
            let scale = cur.read_u16()? as f32 * 0.001;
            let m_flags = cur.read_u16()?;
            model_instances.push(EjcModelInstance {
                model_id,
                pos: [px, py, pz],
                yaw_rad,
                scale,
                flags: m_flags,
            });
        }
    }

    Ok(EjcChunk {
        version,
        lod,
        flags,
        sector_x,
        sector_z,
        origin_x,
        origin_z,
        elev_base,
        elev_scale,
        pos_scale,
        terrain,
        roads,
        prefabs,
        buildings,
        props,
        water,
        model_instances,
    })
}

/// Encodes an `E2dTile` to the exact Little-Endian `E2D1` wire format (`PROTOCOL.md`).
pub fn encode_e2d(tile: &E2dTile) -> Result<Vec<u8>, CoreError> {
    let mut out = vec![0u8; 40];

    // 1. Roads
    let off_roads = out.len() as u32;
    out.extend_from_slice(&(tile.roads.len() as u32).to_le_bytes());
    for r in &tile.roads {
        let pt_count = r.points.len().min(u16::MAX as usize) as u16;
        out.push(r.road_class);
        out.push(r.flags);
        out.extend_from_slice(&r.width_dm.to_le_bytes());
        out.extend_from_slice(&pt_count.to_le_bytes());
        for p in r.points.iter().take(pt_count as usize) {
            out.extend_from_slice(
                &quantize_u16_norm(p[0], tile.origin_x, tile.extent_m).to_le_bytes(),
            );
            out.extend_from_slice(
                &quantize_u16_norm(p[1], tile.origin_z, tile.extent_m).to_le_bytes(),
            );
        }
    }

    // 2. Polygons
    let off_polys = out.len() as u32;
    out.extend_from_slice(&(tile.polys.len() as u32).to_le_bytes());
    for poly in &tile.polys {
        let pt_count = poly.points.len().min(u16::MAX as usize) as u16;
        out.push(poly.kind);
        out.push(0u8); // pad
        out.extend_from_slice(&pt_count.to_le_bytes());
        for p in poly.points.iter().take(pt_count as usize) {
            out.extend_from_slice(
                &quantize_u16_norm(p[0], tile.origin_x, tile.extent_m).to_le_bytes(),
            );
            out.extend_from_slice(
                &quantize_u16_norm(p[1], tile.origin_z, tile.extent_m).to_le_bytes(),
            );
        }
    }

    // 3. Labels
    let off_labels = out.len() as u32;
    out.extend_from_slice(&(tile.labels.len() as u32).to_le_bytes());
    for lbl in &tile.labels {
        let utf8 = lbl.text.as_bytes();
        let text_len = utf8.len().min(u16::MAX as usize) as u16;
        out.push(lbl.kind);
        out.push(lbl.priority);
        out.extend_from_slice(
            &quantize_u16_norm(lbl.x, tile.origin_x, tile.extent_m).to_le_bytes(),
        );
        out.extend_from_slice(
            &quantize_u16_norm(lbl.z, tile.origin_z, tile.extent_m).to_le_bytes(),
        );
        out.extend_from_slice(&text_len.to_le_bytes());
        out.extend_from_slice(&utf8[..text_len as usize]);
    }

    // Write 40-byte header
    out[0..4].copy_from_slice(b"E2D1");
    out[4..6].copy_from_slice(&tile.version.to_le_bytes());
    out[6] = tile.zoom;
    out[7] = tile.flags;
    out[8..12].copy_from_slice(&tile.tile_x.to_le_bytes());
    out[12..16].copy_from_slice(&tile.tile_y.to_le_bytes());
    out[16..20].copy_from_slice(&tile.origin_x.to_le_bytes());
    out[20..24].copy_from_slice(&tile.origin_z.to_le_bytes());
    out[24..28].copy_from_slice(&tile.extent_m.to_le_bytes());
    out[28..32].copy_from_slice(&off_roads.to_le_bytes());
    out[32..36].copy_from_slice(&off_polys.to_le_bytes());
    out[36..40].copy_from_slice(&off_labels.to_le_bytes());

    Ok(out)
}

/// Decodes an `E2D1` binary buffer back into an `E2dTile`.
pub fn decode_e2d(bytes: &[u8]) -> Result<E2dTile, CoreError> {
    if bytes.len() < 40 {
        return Err(CoreError::Protocol("E2D1 header shorter than 40 bytes".into()));
    }
    let mut cur = Cursor::new(bytes);
    if cur.read_bytes(4)? != b"E2D1" {
        return Err(CoreError::Protocol("invalid E2D1 magic".into()));
    }
    let version = cur.read_u16()?;
    if version != 1 {
        return Err(CoreError::Protocol(format!("unsupported E2D1 version {version}")));
    }
    let zoom = cur.read_u8()?;
    let flags = cur.read_u8()?;
    let tile_x = cur.read_i32()?;
    let tile_y = cur.read_i32()?;
    let origin_x = cur.read_f32()?;
    let origin_z = cur.read_f32()?;
    let extent_m = cur.read_f32()?;
    let off_roads = cur.read_u32()? as usize;
    let off_polys = cur.read_u32()? as usize;
    let off_labels = cur.read_u32()? as usize;

    cur.seek(off_roads)?;
    let road_count = cur.read_checked_u32_count(6, "E2D1 roads")?;
    let mut roads = Vec::with_capacity(road_count);
    for _ in 0..road_count {
        let road_class = cur.read_u8()?;
        let r_flags = cur.read_u8()?;
        let width_dm = cur.read_u16()?;
        let pt_count = cur.read_checked_u16_count(4, "E2D1 road points")?;
        let mut points = Vec::with_capacity(pt_count);
        for _ in 0..pt_count {
            let ux = cur.read_u16()?;
            let uz = cur.read_u16()?;
            points.push([
                dequantize_u16_norm(ux, origin_x, extent_m),
                dequantize_u16_norm(uz, origin_z, extent_m),
            ]);
        }
        roads.push(E2dRoad {
            road_class,
            flags: r_flags,
            width_dm,
            points,
        });
    }

    cur.seek(off_polys)?;
    let poly_count = cur.read_checked_u32_count(4, "E2D1 polys")?;
    let mut polys = Vec::with_capacity(poly_count);
    for _ in 0..poly_count {
        let kind = cur.read_u8()?;
        let _pad = cur.read_u8()?;
        let pt_count = cur.read_checked_u16_count(4, "E2D1 poly points")?;
        let mut points = Vec::with_capacity(pt_count);
        for _ in 0..pt_count {
            let ux = cur.read_u16()?;
            let uz = cur.read_u16()?;
            points.push([
                dequantize_u16_norm(ux, origin_x, extent_m),
                dequantize_u16_norm(uz, origin_z, extent_m),
            ]);
        }
        polys.push(E2dPoly { kind, points });
    }

    cur.seek(off_labels)?;
    let label_count = cur.read_checked_u32_count(8, "E2D1 labels")?;
    let mut labels = Vec::with_capacity(label_count);
    for _ in 0..label_count {
        let kind = cur.read_u8()?;
        let priority = cur.read_u8()?;
        let ux = cur.read_u16()?;
        let uz = cur.read_u16()?;
        let text_len = cur.read_u16()? as usize;
        let utf8 = cur.read_bytes(text_len)?;
        let text = String::from_utf8(utf8.to_vec())
            .map_err(|_| CoreError::Protocol("E2D1 label not valid UTF-8".into()))?;
        labels.push(E2dLabel {
            kind,
            priority,
            x: dequantize_u16_norm(ux, origin_x, extent_m),
            z: dequantize_u16_norm(uz, origin_z, extent_m),
            text,
        });
    }

    Ok(E2dTile {
        version,
        zoom,
        flags,
        tile_x,
        tile_y,
        origin_x,
        origin_z,
        extent_m,
        roads,
        polys,
        labels,
    })
}

/// Builds 2D commercial-navi tiles (`z=2, 3, 4`) from a set of parsed sectors.
pub fn build_e2d_tiles(sectors: &[ParsedSector]) -> Vec<E2dTile> {
    use std::collections::BTreeMap;

    let mut out = Vec::new();
    for zoom in [2u8, 3u8, 4u8] {
        let sectors_per_tile: i32 = match zoom {
            4 => 1,
            3 => 2,
            _ => 4,
        };
        let extent_m = sectors_per_tile as f32 * SECTOR_SIZE_M;

        let mut grouped: BTreeMap<(i32, i32), Vec<&ParsedSector>> = BTreeMap::new();
        for sec in sectors {
            let tx = sec.sx.div_euclid(sectors_per_tile);
            let ty = sec.sz.div_euclid(sectors_per_tile);
            grouped.entry((tx, ty)).or_default().push(sec);
        }

        for ((tx, ty), group) in grouped {
            let origin_x = tx as f32 * extent_m;
            let origin_z = ty as f32 * extent_m;
            let mut roads = Vec::new();
            let mut polys = Vec::new();
            let mut labels = Vec::new();

            for sec in group {
                for r in &sec.roads {
                    if zoom == 2 && r.road_class > 3 && r.road_class != 6 {
                        continue;
                    }
                    if zoom == 3 && r.road_class > 3 && r.road_class != 6 {
                        continue;
                    }
                    let stride = match zoom {
                        4 => 1,
                        3 => 2,
                        _ => 4,
                    };
                    let pts: Vec<[f32; 2]> = decimate_polyline_3d(&r.points, stride)
                        .into_iter()
                        .map(|p| [p[0], p[2]])
                        .collect();
                    if pts.len() >= 2 {
                        roads.push(E2dRoad {
                            road_class: r.road_class,
                            flags: r.flags,
                            width_dm: (r.width_m * 10.0).round().clamp(1.0, u16::MAX as f32) as u16,
                            points: pts,
                        });
                    }
                }

                // Include all prefab curves in 2D tiles so intersections, ICs, roundabouts, and docks have ZERO gaps
                for pf in &sec.prefabs {
                    for curve in &pf.curves {
                        let stride = match zoom {
                            4 => 1,
                            3 => 1,
                            _ => 2,
                        };
                        let pts: Vec<[f32; 2]> = decimate_polyline_3d(curve, stride)
                            .into_iter()
                            .map(|p| [p[0], p[2]])
                            .collect();
                        if pts.len() >= 2 {
                            roads.push(E2dRoad {
                                road_class: if pf.kind == 1 || zoom == 4 { 2 } else { 3 },
                                flags: 0,
                                width_dm: 85,
                                points: pts,
                            });
                        }
                    }
                }

                for a in &sec.areas {
                    if zoom == 2 && a.kind != 0 && a.kind != 1 {
                        continue;
                    }
                    let poly_kind = match a.kind {
                        0 => 0, // water
                        1 => 1, // park
                        2 => 2, // building/industrial
                        3 => 3, // urban
                        _ => 1,
                    };
                    if a.points.len() >= 3 {
                        polys.push(E2dPoly {
                            kind: poly_kind,
                            points: a.points.clone(),
                        });
                    }
                }

                // Include rotated building footprints at z=4 for crisp commercial-navi city view
                if zoom == 4 {
                    for b in &sec.buildings {
                        let hw = b.width * 0.5;
                        let hd = b.depth * 0.5;
                        let c = b.yaw_rad.cos();
                        let s = b.yaw_rad.sin();
                        let corners = [[-hw, -hd], [hw, -hd], [hw, hd], [-hw, hd]];
                        let pts = corners
                            .iter()
                            .map(|[lx, lz]| [b.cx + lx * c - lz * s, b.cz + lx * s + lz * c])
                            .collect();
                        polys.push(E2dPoly {
                            kind: 2, // building
                            points: pts,
                        });
                    }
                }

                for poi in &sec.pois {
                    // Only emit clean city labels into E2D1; facilities, companies, and shields render from rich assets/map-pois.json icons
                    if poi.kind != 0 {
                        continue;
                    }
                    let text = if !poi.name_ja.is_empty() && poi.name_ja != poi.name_en {
                        format!("{} ({})", poi.name_ja, poi.name_en)
                    } else if !poi.name_en.is_empty() {
                        poi.name_en.clone()
                    } else {
                        continue;
                    };
                    labels.push(E2dLabel {
                        kind: 0,
                        priority: 100,
                        x: poi.pos[0],
                        z: poi.pos[2],
                        text,
                    });
                }
            }

            out.push(E2dTile {
                version: 1,
                zoom,
                flags: 0,
                tile_x: tx,
                tile_y: ty,
                origin_x,
                origin_z,
                extent_m,
                roads,
                polys,
                labels,
            });
        }
    }
    out
}
