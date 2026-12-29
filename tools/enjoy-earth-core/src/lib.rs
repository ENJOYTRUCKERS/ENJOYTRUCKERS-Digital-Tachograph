pub mod dds;
pub mod earth_macro;
pub mod ejc_writer;
pub mod game_assets;
pub mod hashfs;
pub mod lan_sync;
pub mod nav_graph;
pub mod pmtiles_builder;
pub mod pmg_bbox;
pub mod pmg_mesh;
pub mod ppd;
pub mod sector;
pub mod sii;
pub mod terrain;
pub mod vehicle_mesh;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::f64::consts::PI;
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ejc_writer::{
    build_e2d_tiles, build_ejc_chunk_for_lod_with_models, decode_e2d, decode_ejc, encode_e2d,
    encode_ejc,
};
use crate::game_assets::{extract_post_assets, extract_pre_assets};
use crate::hashfs::VirtualFs;
use crate::nav_graph::{
    build_nav_graph, decode_nav_graph, decode_pois, encode_nav_graph, encode_pois,
};
use crate::pmg_mesh::{decode_emg, extract_model_library};
use crate::ppd::PpdCache;
use crate::sector::{parse_sector_files_with_ppd, ParsedPoi, ParsedSector, ROAD_FLAG_BRIDGE, ROAD_FLAG_TUNNEL};
use crate::sii::SiiDefs;
use crate::terrain::{build_terrain_grid_with_mask, SECTOR_SIZE_M};

#[derive(Debug)]
pub enum CoreError {
    Io(std::io::Error),
    Archive(String),
    InvalidInput(String),
    Protocol(String),
    Sync(String),
    Verify(String),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::Io(e) => write!(f, "io error: {e}"),
            CoreError::Archive(s) => write!(f, "archive error: {s}"),
            CoreError::InvalidInput(s) => write!(f, "invalid input: {s}"),
            CoreError::Protocol(s) => write!(f, "protocol error: {s}"),
            CoreError::Sync(s) => write!(f, "sync error: {s}"),
            CoreError::Verify(s) => write!(f, "verify error: {s}"),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<std::io::Error> for CoreError {
    fn from(err: std::io::Error) -> Self {
        CoreError::Io(err)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractConfig {
    pub dataset: String,
    pub source_paths: Vec<PathBuf>,
    pub def_dir: Option<PathBuf>,
    pub mod_paths: Vec<PathBuf>,
    pub out_dir: PathBuf,
    pub build_id: Option<String>,
    pub sector_filter: Option<Vec<(i32, i32)>>,
    pub max_sectors: Option<usize>,
    pub dem_blend_weight: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractProgress {
    pub phase: String,
    pub current: usize,
    pub total: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractSummary {
    pub dataset: String,
    pub build_id: String,
    pub sectors_extracted: usize,
    pub sectors_skipped: usize,
    pub warnings: Vec<String>,
    pub nav_nodes: usize,
    pub nav_edges: usize,
    pub poi_count: usize,
    pub total_files: usize,
    pub total_bytes: u64,
    pub out_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedGameSource {
    pub dataset: String,
    pub root_dir: PathBuf,
    pub build_id: Option<String>,
    pub archives: Vec<PathBuf>,
    pub dlc_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFileEntry {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BuildManifest {
    pub dataset: String,
    pub build_id: String,
    pub files: Vec<ManifestFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectorGridEntry {
    pub sx: i32,
    pub sz: i32,
    pub min_elev_m: f32,
    pub max_elev_m: f32,
    pub lods: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectorGridMetadata {
    pub size_m: u32,
    pub sectors: Vec<SectorGridEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetAssetsMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icons_manifest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub textures_manifest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map2d_bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_pois: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models_manifest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub globe_roads: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetMetadata {
    pub id: String,
    pub build_id: String,
    pub projection: String,
    pub driving_side: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    pub bounds_wgs84: [f64; 4],
    pub sector_grid: SectorGridMetadata,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<DatasetAssetsMetadata>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub dataset: String,
    pub build_id: String,
    pub verified_files: usize,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaceJsonEntry {
    x: f32,
    y_alt: f32,
    z: f32,
    kind: u8,
    flags: u8,
    name_en: String,
    name_ja: String,
    country: String,
}

// ---------------------------------------------------------------------------
// Analytical Spherical LCC Projection (1:1 port of src/lib/map/projections.ts)
// ---------------------------------------------------------------------------

const EARTH_RADIUS_M: f64 = 6_370_997.0;
const DEG_TO_RAD: f64 = PI / 180.0;
const RAD_TO_DEG: f64 = 180.0 / PI;
const BW: f64 = EARTH_RADIUS_M * DEG_TO_RAD;

const ETS2_MAP_OFFSET: (f64, f64) = (16660.0, 4150.0);
const ETS2_MAP_FACTOR: (f64, f64) = (-0.000171570875, 0.0001729241463);
const ATS_MAP_FACTOR: (f64, f64) = (-0.00017706234, 0.000176689948);
const UK_SCALE: f64 = 0.75;
const UK_OFFSET: (f64, f64) = (-31100.0, -5500.0);

struct LccProjection {
    n: f64,
    f: f64,
    rho0: f64,
    lam0: f64,
}

impl LccProjection {
    fn new(phi1_deg: f64, phi2_deg: f64, phi0_deg: f64, lam0_deg: f64) -> Self {
        let phi1 = phi1_deg * DEG_TO_RAD;
        let phi2 = phi2_deg * DEG_TO_RAD;
        let phi0 = phi0_deg * DEG_TO_RAD;
        let lam0 = lam0_deg * DEG_TO_RAD;

        let n = (phi1.cos() / phi2.cos()).ln()
            / ((PI / 4.0 + phi2 / 2.0).tan() / (PI / 4.0 + phi1 / 2.0).tan()).ln();
        let f = (phi1.cos() * (PI / 4.0 + phi1 / 2.0).tan().powf(n)) / n;
        let rho0 = EARTH_RADIUS_M * f * (PI / 4.0 + phi0 / 2.0).tan().powf(-n);

        Self { n, f, rho0, lam0 }
    }

    fn forward(&self, lng_deg: f64, lat_deg: f64) -> (f64, f64) {
        let lam = lng_deg * DEG_TO_RAD;
        let phi = lat_deg * DEG_TO_RAD;
        let theta = self.n * (lam - self.lam0);
        let rho = EARTH_RADIUS_M * self.f * (PI / 4.0 + phi / 2.0).tan().powf(-self.n);
        (rho * theta.sin(), self.rho0 - rho * theta.cos())
    }

    fn inverse(&self, x: f64, y: f64) -> (f64, f64) {
        let dy = self.rho0 - y;
        let rho_prime = x.hypot(dy);
        let theta_prime = x.atan2(dy);
        let lam = self.lam0 + theta_prime / self.n;
        let phi = 2.0 * ((EARTH_RADIUS_M * self.f / rho_prime).powf(1.0 / self.n)).atan() - PI / 2.0;
        (lam * RAD_TO_DEG, phi * RAD_TO_DEG)
    }
}

fn is_uk_sector(sec_x: i32, sec_z: i32) -> bool {
    sec_x <= -8 && sec_z <= -2 && !(sec_x == -8 && sec_z == -2) && sec_z >= -15
}

#[derive(Debug, Clone, PartialEq)]
pub struct GlobeRoadLine {
    pub road_class: u8,
    pub points_wgs84: Vec<[f32; 2]>,
}

fn rdp_simplify_wgs84(pts: &[[f32; 2]], eps_deg: f64) -> Vec<[f32; 2]> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let a = pts[0];
    let b = pts[pts.len() - 1];
    let dx = (b[0] - a[0]) as f64;
    let dy = (b[1] - a[1]) as f64;
    let len = dx.hypot(dy);
    let mut max_d = -1.0f64;
    let mut split_idx = 0usize;
    for (i, p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let d = if len < 1e-9 {
            ((p[0] - a[0]) as f64).hypot((p[1] - a[1]) as f64)
        } else {
            ((dx * (a[1] - p[1]) as f64 - (a[0] - p[0]) as f64 * dy).abs()) / len
        };
        if d > max_d {
            max_d = d;
            split_idx = i;
        }
    }
    if max_d > eps_deg {
        let mut left = rdp_simplify_wgs84(&pts[..=split_idx], eps_deg);
        let right = rdp_simplify_wgs84(&pts[split_idx..], eps_deg);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![a, b]
    }
}

/// Builds continuous continental WGS84 highway/trunk polylines (`EGR1`) by stitching adjacent road segments.
pub fn build_globe_roads(sectors: &[ParsedSector], dataset: &str) -> Vec<GlobeRoadLine> {
    use std::collections::VecDeque;

    let mut segs: Vec<(u8, Vec<[f32; 3]>)> = Vec::new();
    for sec in sectors {
        for r in &sec.roads {
            if (r.road_class <= 2 || r.road_class == 6) && r.points.len() >= 2 {
                segs.push((r.road_class, r.points.clone()));
            }
        }
    }
    if segs.is_empty() {
        return Vec::new();
    }

    let quant = |p: &[f32; 3]| -> (i32, i32) {
        ((p[0] / 6.0).round() as i32, (p[2] / 6.0).round() as i32)
    };
    let dist2 = |a: &[f32; 3], b: &[f32; 3]| -> f32 {
        let dx = a[0] - b[0];
        let dz = a[2] - b[2];
        dx * dx + dz * dz
    };

    let mut adj: HashMap<(u8, i32, i32), Vec<usize>> = HashMap::with_capacity(segs.len() * 2);
    for (idx, (rc, pts)) in segs.iter().enumerate() {
        let q0 = quant(&pts[0]);
        let q1 = quant(pts.last().unwrap());
        adj.entry((*rc, q0.0, q0.1)).or_default().push(idx);
        if q1 != q0 {
            adj.entry((*rc, q1.0, q1.1)).or_default().push(idx);
        }
    }

    let mut visited = vec![false; segs.len()];
    let mut out = Vec::new();
    const MAX_CHAIN_VERTS: usize = 512;
    const MAX_SNAP_DIST2: f32 = 36.0;

    let find_neighbor = |rc: u8,
                         pt: &[f32; 3],
                         visited: &[bool],
                         adj: &HashMap<(u8, i32, i32), Vec<usize>>|
     -> Option<(usize, bool)> {
        let q = quant(pt);
        let mut best: Option<(f32, usize, bool)> = None;
        for dx in -1..=1 {
            for dz in -1..=1 {
                if let Some(list) = adj.get(&(rc, q.0 + dx, q.1 + dz)) {
                    for &ni in list {
                        if visited[ni] {
                            continue;
                        }
                        let npts = &segs[ni].1;
                        let d_start = dist2(pt, &npts[0]);
                        let d_end = dist2(pt, npts.last().unwrap());
                        let (d, use_start) = if d_start <= d_end {
                            (d_start, true)
                        } else {
                            (d_end, false)
                        };
                        if d <= MAX_SNAP_DIST2 && best.is_none_or(|b| d < b.0) {
                            best = Some((d, ni, use_start));
                        }
                    }
                }
            }
        }
        best.map(|(_, ni, use_start)| (ni, use_start))
    };

    for start_idx in 0..segs.len() {
        if visited[start_idx] {
            continue;
        }
        visited[start_idx] = true;
        let rc = segs[start_idx].0;
        let mut chain: VecDeque<[f32; 3]> = segs[start_idx].1.iter().copied().collect();

        // Extend tail
        while chain.len() < MAX_CHAIN_VERTS {
            let tail = *chain.back().unwrap();
            let Some((ni, use_start)) = find_neighbor(rc, &tail, &visited, &adj) else {
                break;
            };
            visited[ni] = true;
            let npts = &segs[ni].1;
            if use_start {
                for &p in npts.iter().skip(1) {
                    chain.push_back(p);
                }
            } else {
                for &p in npts.iter().rev().skip(1) {
                    chain.push_back(p);
                }
            }
        }

        // Extend head
        while chain.len() < MAX_CHAIN_VERTS {
            let head = *chain.front().unwrap();
            let Some((ni, use_start)) = find_neighbor(rc, &head, &visited, &adj) else {
                break;
            };
            visited[ni] = true;
            let npts = &segs[ni].1;
            if !use_start {
                for &p in npts[..npts.len() - 1].iter().rev() {
                    chain.push_front(p);
                }
            } else {
                for &p in npts.iter().skip(1) {
                    chain.push_front(p);
                }
            }
        }

        let raw: Vec<[f32; 2]> = chain
            .iter()
            .filter_map(|p| {
                let (lng, lat) = game_to_lng_lat(p[0] as f64, p[2] as f64, dataset);
                if lng.is_finite()
                    && lat.is_finite()
                    && (-180.0..=180.0).contains(&lng)
                    && (-85.0..=85.0).contains(&lat)
                {
                    Some([lng as f32, lat as f32])
                } else {
                    None
                }
            })
            .collect();
        if raw.len() < 2 {
            continue;
        }
        let eps_deg = if rc <= 1 || rc == 6 { 0.005 } else { 0.008 };
        let pts = rdp_simplify_wgs84(&raw, eps_deg);
        if pts.len() < 2 {
            continue;
        }
        if rc == 2 {
            let len_deg: f64 = pts
                .windows(2)
                .map(|w| ((w[1][0] - w[0][0]) as f64).hypot((w[1][1] - w[0][1]) as f64))
                .sum();
            if len_deg < 0.012 {
                continue;
            }
        }
        out.push(GlobeRoadLine {
            road_class: rc,
            points_wgs84: pts,
        });
    }
    out
}

pub fn encode_globe_roads(lines: &[GlobeRoadLine]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + lines.len() * 32);
    out.extend_from_slice(b"EGR1");
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(lines.len() as u32).to_le_bytes());
    for l in lines {
        let cnt = l.points_wgs84.len().min(u16::MAX as usize) as u16;
        out.push(l.road_class);
        out.push(0u8);
        out.extend_from_slice(&cnt.to_le_bytes());
        for p in l.points_wgs84.iter().take(cnt as usize) {
            out.extend_from_slice(&p[0].to_le_bytes());
            out.extend_from_slice(&p[1].to_le_bytes());
        }
    }
    out
}

pub fn decode_globe_roads(bytes: &[u8]) -> Result<Vec<GlobeRoadLine>, CoreError> {
    if bytes.len() < 12 || &bytes[0..4] != b"EGR1" {
        return Err(CoreError::Protocol("invalid EGR1 header".into()));
    }
    let ver = u16::from_le_bytes([bytes[4], bytes[5]]);
    if ver != 1 {
        return Err(CoreError::Protocol(format!("unsupported EGR1 version {ver}")));
    }
    let count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    if count.saturating_mul(4) > bytes.len().saturating_sub(12) {
        return Err(CoreError::Protocol("EGR1 line_count exceeds buffer".into()));
    }
    let mut pos = 12usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if pos + 4 > bytes.len() {
            return Err(CoreError::Protocol("truncated EGR1 line header".into()));
        }
        let road_class = bytes[pos];
        let pt_count = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
        pos += 4;
        if pos + pt_count * 8 > bytes.len() {
            return Err(CoreError::Protocol("truncated EGR1 line points".into()));
        }
        let mut pts = Vec::with_capacity(pt_count);
        for _ in 0..pt_count {
            let lng = f32::from_le_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]);
            let lat = f32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]);
            pts.push([lng, lat]);
            pos += 8;
        }
        out.push(GlobeRoadLine {
            road_class,
            points_wgs84: pts,
        });
    }
    Ok(out)
}

/// Maps any dataset variant ID (`ets2_tmp`, `ats_promods`, etc.) to its canonical base game (`ets2` | `ats` | `sakurajimap`).
pub fn base_game_of(dataset: &str) -> &'static str {
    match dataset.trim().to_ascii_lowercase().as_str() {
        "ats" | "ats_tmp" | "ats_promods" | "atspm" => "ats",
        "sakurajimap" | "japan" => "sakurajimap",
        _ => "ets2",
    }
}

/// Returns true when `dataset` is a supported ENJOY Earth dataset ID.
pub fn is_supported_dataset(dataset: &str) -> bool {
    matches!(
        dataset.trim().to_ascii_lowercase().as_str(),
        "ets2" | "ats" | "ets2_tmp" | "ats_tmp" | "ets2_promods" | "ats_promods" | "sakurajimap"
    )
}

/// Transforms SCS game coordinates `(game_x, game_z)` into WGS84 `(lng_deg, lat_deg)`.
pub fn game_to_lng_lat(game_x: f64, game_z: f64, dataset: &str) -> (f64, f64) {
    let base = base_game_of(dataset);
    if !game_x.is_finite() || !game_z.is_finite() {
        return match base {
            "sakurajimap" => (138.0, 36.0),
            "ats" => (-103.5, 39.5),
            _ => (12.0, 51.0),
        };
    }

    match base {
        "sakurajimap" => {
            let proj = LccProjection::new(33.0, 40.0, 36.0, 138.0);
            proj.inverse(game_x, -game_z)
        }
        "ats" => {
            let proj = LccProjection::new(33.0, 45.0, 39.0, -96.0);
            let px = game_x * ATS_MAP_FACTOR.1 * BW;
            let py = game_z * ATS_MAP_FACTOR.0 * BW;
            proj.inverse(px, py)
        }
        _ => {
            let proj = LccProjection::new(37.0, 65.0, 50.0, 15.0);
            let mut r = game_x - ETS2_MAP_OFFSET.0;
            let mut s = game_z - ETS2_MAP_OFFSET.1;
            let sec_x = (game_x / 4000.0).floor() as i32;
            let sec_z = (game_z / 4000.0).floor() as i32;
            if is_uk_sector(sec_x, sec_z) {
                r = (r + UK_OFFSET.0 / 2.0) * UK_SCALE;
                s = (s + UK_OFFSET.1 / 2.0) * UK_SCALE;
            }
            let px = r * ETS2_MAP_FACTOR.1 * BW;
            let py = s * ETS2_MAP_FACTOR.0 * BW;
            proj.inverse(px, py)
        }
    }
}

/// Inverse transforms WGS84 `(lng_deg, lat_deg)` into SCS game coordinates `(game_x, game_z)`.
pub fn lng_lat_to_game(lng_deg: f64, lat_deg: f64, dataset: &str) -> (f64, f64) {
    if !lng_deg.is_finite() || !lat_deg.is_finite() {
        return (0.0, 0.0);
    }

    match base_game_of(dataset) {
        "sakurajimap" => {
            let proj = LccProjection::new(33.0, 40.0, 36.0, 138.0);
            let (px, py) = proj.forward(lng_deg, lat_deg);
            (px, -py)
        }
        "ats" => {
            let proj = LccProjection::new(33.0, 45.0, 39.0, -96.0);
            let (px, py) = proj.forward(lng_deg, lat_deg);
            (px / (ATS_MAP_FACTOR.1 * BW), py / (ATS_MAP_FACTOR.0 * BW))
        }
        _ => {
            let proj = LccProjection::new(37.0, 65.0, 50.0, 15.0);
            let (px, py) = proj.forward(lng_deg, lat_deg);
            let r = px / (ETS2_MAP_FACTOR.1 * BW);
            let s = py / (ETS2_MAP_FACTOR.0 * BW);

            let check_x = r / UK_SCALE - UK_OFFSET.0 / 2.0 + ETS2_MAP_OFFSET.0;
            let check_z = s / UK_SCALE - UK_OFFSET.1 / 2.0 + ETS2_MAP_OFFSET.1;
            let sec_x = ((check_x + 1e-6) / 4000.0).floor() as i32;
            let sec_z = ((check_z + 1e-6) / 4000.0).floor() as i32;

            let (rr, ss) = if is_uk_sector(sec_x, sec_z) {
                (r / UK_SCALE - UK_OFFSET.0 / 2.0, s / UK_SCALE - UK_OFFSET.1 / 2.0)
            } else {
                (r, s)
            };
            (rr + ETS2_MAP_OFFSET.0, ss + ETS2_MAP_OFFSET.1)
        }
    }
}

// ---------------------------------------------------------------------------
// Source Discovery (`scan_sources`)
// ---------------------------------------------------------------------------

fn read_steam_build_id(game_dir: &Path, app_id: &str) -> Option<String> {
    let manifest_name = format!("appmanifest_{app_id}.acf");
    // Typically: <steam>/steamapps/common/<Game>/ -> ancestor steamapps/appmanifest_<id>.acf
    let mut cur = Some(game_dir);
    for _ in 0..4 {
        let p = cur?;
        let candidate = p.join(&manifest_name);
        if candidate.is_file() {
            if let Ok(text) = fs::read_to_string(&candidate) {
                for line in text.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with("\"buildid\"") {
                        let parts: Vec<&str> = trimmed.split('"').collect();
                        if parts.len() >= 4 && !parts[3].is_empty() {
                            return Some(parts[3].to_string());
                        }
                    }
                }
            }
        }
        cur = p.parent();
    }
    None
}

fn inspect_candidate_dir(dir: &Path) -> Option<DetectedGameSource> {
    if !dir.is_dir() {
        return None;
    }

    let mut archives = Vec::new();
    let mut dlc_names = Vec::new();
    let mut has_base_map = false;
    let mut has_sakura_mod = false;

    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    let lc = name.to_lowercase();
                    if lc.ends_with(".scs") {
                        if lc == "base_map.scs" || lc == "base.scs" {
                            has_base_map = true;
                        }
                        if lc.contains("sakura") || lc.contains("japan") {
                            has_sakura_mod = true;
                        }
                        if lc.starts_with("dlc_") {
                            dlc_names.push(name.trim_end_matches(".scs").to_string());
                        }
                        archives.push(p);
                    }
                }
            }
        }
    }
    archives.sort();
    dlc_names.sort();

    let dir_name_lc = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();

    let has_europe = dir.join("map/europe").is_dir();
    let has_usa = dir.join("map/usa").is_dir();
    let has_japan = dir.join("map/japan").is_dir() || dir.join("map/sakurajimap").is_dir();

    let (dataset, app_id) = if has_japan || has_sakura_mod || dir_name_lc.contains("sakura") {
        ("sakurajimap".to_string(), None)
    } else if has_usa || dir_name_lc.contains("american truck") {
        ("ats".to_string(), Some("270880"))
    } else if has_europe || dir_name_lc.contains("euro truck") || has_base_map {
        ("ets2".to_string(), Some("227300"))
    } else {
        return None;
    };

    let build_id = app_id.and_then(|id| read_steam_build_id(dir, id));

    Some(DetectedGameSource {
        dataset,
        root_dir: dir.to_path_buf(),
        build_id,
        archives,
        dlc_names,
    })
}

/// Scans candidate directories (Steam libraries, game folders, unpacked trees) for ETS2 / ATS / SAKURAJIMAP sources.
pub fn scan_sources(search_roots: &[PathBuf]) -> Vec<DetectedGameSource> {
    let mut candidates = Vec::new();
    for root in search_roots {
        candidates.push(root.clone());
        candidates.push(root.join("steamapps/common/Euro Truck Simulator 2"));
        candidates.push(root.join("steamapps/common/American Truck Simulator"));
        candidates.push(root.join("common/Euro Truck Simulator 2"));
        candidates.push(root.join("common/American Truck Simulator"));
        candidates.push(root.join("Euro Truck Simulator 2"));
        candidates.push(root.join("American Truck Simulator"));
    }

    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut out = Vec::new();
    for cand in candidates {
        let key = fs::canonicalize(&cand).unwrap_or_else(|_| cand.clone());
        if !seen.insert(key) {
            continue;
        }
        if let Some(det) = inspect_candidate_dir(&cand) {
            out.push(det);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Sector Filename Discovery & Extraction Pipeline (`extract_dataset`)
// ---------------------------------------------------------------------------

fn parse_sector_coords_from_filename(name: &str) -> Option<(i32, i32)> {
    let stem = name.strip_prefix("sec")?.strip_suffix(".base")?;
    if !stem.is_ascii() || stem.len() != 10 {
        return None;
    }
    let sx: i32 = stem[0..5].parse().ok()?;
    let sz: i32 = stem[5..10].parse().ok()?;
    Some((sx, sz))
}

fn find_map_sectors(vfs: &VirtualFs, dataset: &str) -> Result<Vec<(i32, i32, String, String)>, CoreError> {
    let mut candidate_dirs: Vec<String> = match base_game_of(dataset) {
        "ats" => vec!["map/usa".to_string()],
        "sakurajimap" => vec![
            "map/japan".to_string(),
            "map/sakurajimap".to_string(),
            "map/europe".to_string(),
        ],
        _ => vec!["map/europe".to_string()],
    };

    if let Ok(map_entries) = vfs.list_dir("map") {
        for e in map_entries {
            if e.is_dir {
                let p = format!("map/{}", e.name);
                if !candidate_dirs.contains(&p) {
                    candidate_dirs.push(p);
                }
            }
        }
    }

    for dir in candidate_dirs {
        let Ok(entries) = vfs.list_dir(&dir) else {
            continue;
        };
        let mut found = Vec::new();
        for e in entries {
            if e.is_dir || !e.name.ends_with(".base") {
                continue;
            }
            if let Some((sx, sz)) = parse_sector_coords_from_filename(&e.name) {
                let stem = &e.name[..e.name.len() - 5];
                let base_path = format!("{dir}/{stem}.base");
                let aux_path = format!("{dir}/{stem}.aux");
                found.push((sx, sz, base_path, aux_path));
            }
        }
        if !found.is_empty() {
            found.sort_by_key(|(sx, sz, _, _)| (*sx, *sz));
            return Ok(found);
        }
    }

    Err(CoreError::InvalidInput(
        "no SCS sector .base files found in mounted sources".into(),
    ))
}

fn collect_border_samples(sector: &ParsedSector, margin_m: f32) -> Vec<[f32; 3]> {
    let min_x = sector.sx as f32 * SECTOR_SIZE_M;
    let max_x = min_x + SECTOR_SIZE_M;
    let min_z = sector.sz as f32 * SECTOR_SIZE_M;
    let max_z = min_z + SECTOR_SIZE_M;

    let near_edge = |p: [f32; 3]| -> bool {
        (p[0] - min_x).abs() <= margin_m
            || (max_x - p[0]).abs() <= margin_m
            || (p[2] - min_z).abs() <= margin_m
            || (max_z - p[2]).abs() <= margin_m
    };

    let mut out = Vec::new();
    for &p in &sector.terrain_samples {
        if near_edge(p) {
            out.push(p);
        }
    }
    for r in &sector.roads {
        if (r.flags & (ROAD_FLAG_BRIDGE | ROAD_FLAG_TUNNEL)) != 0 {
            continue;
        }
        for &p in &r.points {
            if near_edge(p) {
                out.push(p);
            }
        }
    }
    for pf in &sector.prefabs {
        for &p in &pf.nodes {
            if near_edge(p) {
                out.push(p);
            }
        }
    }
    out
}

fn gather_neighbor_samples(
    sx: i32,
    sz: i32,
    border_map: &HashMap<(i32, i32), Vec<[f32; 3]>>,
    margin_m: f32,
) -> Vec<[f32; 3]> {
    let min_x = sx as f32 * SECTOR_SIZE_M - margin_m;
    let max_x = (sx + 1) as f32 * SECTOR_SIZE_M + margin_m;
    let min_z = sz as f32 * SECTOR_SIZE_M - margin_m;
    let max_z = (sz + 1) as f32 * SECTOR_SIZE_M + margin_m;

    let mut out = Vec::new();
    for dz in -1..=1 {
        for dx in -1..=1 {
            if dx == 0 && dz == 0 {
                continue;
            }
            if let Some(samples) = border_map.get(&(sx + dx, sz + dz)) {
                for &p in samples {
                    if p[0] >= min_x && p[0] <= max_x && p[2] >= min_z && p[2] <= max_z {
                        out.push(p);
                    }
                }
            }
        }
    }
    out
}

fn is_generic_ferry_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "" | "ferry port" | "train shuttle" | "ferry"
    )
}

fn dedup_radius_m(kind: u8) -> f32 {
    match kind {
        1 => 25.0,
        2 | 3 | 4 | 11 => 80.0,
        5 | 6 | 8 | 10 | 14 | 15 => 100.0,
        12 => 120.0,
        7 | 13 => 150.0,
        9 => 140.0,
        _ => 40.0,
    }
}

fn deduplicate_traffic_controls(sectors: &[ParsedSector]) -> Vec<crate::sector::ParsedTrafficControl> {
    let mut out: Vec<crate::sector::ParsedTrafficControl> = Vec::new();
    let mut buckets: HashMap<(String, i32, i32, i32), Vec<usize>> = HashMap::new();
    for sec in sectors {
        for tc in &sec.traffic_controls {
            let cell_m = if tc.kind == "signal" { 12.0 } else { 8.0 };
            let cx = (tc.pos[0] / cell_m).round() as i32;
            let cy = (tc.pos[1] / 6.0).round() as i32;
            let cz = (tc.pos[2] / cell_m).round() as i32;
            let mut dup = false;
            for dz in -1..=1 {
                for dx in -1..=1 {
                    if let Some(list) = buckets.get(&(tc.kind.clone(), cx + dx, cy, cz + dz)) {
                        for &idx in list {
                            let o = &out[idx];
                            let d2 = (o.pos[0] - tc.pos[0]).powi(2) + (o.pos[2] - tc.pos[2]).powi(2);
                            if d2 <= cell_m * cell_m && o.value == tc.value {
                                dup = true;
                                break;
                            }
                        }
                    }
                    if dup {
                        break;
                    }
                }
                if dup {
                    break;
                }
            }
            if !dup {
                let idx = out.len();
                out.push(tc.clone());
                buckets.entry((tc.kind.clone(), cx, cy, cz)).or_default().push(idx);
            }
        }
    }
    out
}

fn deduplicate_pois(sectors: &[ParsedSector]) -> Vec<ParsedPoi> {
    let mut seen_cities: HashSet<String> = HashSet::new();
    let mut spatial_buckets: HashMap<(u8, String, i32, i32), Vec<usize>> = HashMap::new();
    let mut out: Vec<ParsedPoi> = Vec::new();

    for sec in sectors {
        for poi in &sec.pois {
            if poi.kind == 0 {
                let key = poi.name_en.trim().to_lowercase();
                if key.is_empty() || !seen_cities.insert(key) {
                    continue;
                }
                out.push(poi.clone());
                continue;
            }

            let radius = dedup_radius_m(poi.kind);
            let r2 = radius * radius;
            let sub = match poi.kind {
                1 => poi.company_token.clone().unwrap_or_default(),
                9 => poi.icon_key.clone().unwrap_or_default(),
                _ => String::new(),
            };
            let cx = (poi.pos[0] / radius).floor() as i32;
            let cz = (poi.pos[2] / radius).floor() as i32;

            let mut matched_idx: Option<usize> = None;
            'search: for dz in -1..=1 {
                for dx in -1..=1 {
                    let bkey = (poi.kind, sub.clone(), cx + dx, cz + dz);
                    if let Some(indices) = spatial_buckets.get(&bkey) {
                        for &idx in indices {
                            let existing = &out[idx];
                            let ddx = existing.pos[0] - poi.pos[0];
                            let ddz = existing.pos[2] - poi.pos[2];
                            if ddx * ddx + ddz * ddz <= r2 {
                                matched_idx = Some(idx);
                                break 'search;
                            }
                        }
                    }
                }
            }

            if let Some(idx) = matched_idx {
                // Prefer named ferry/train entries from def/ferry over generic prefab fallback labels
                if poi.kind == 7
                    && is_generic_ferry_name(&out[idx].name_en)
                    && !is_generic_ferry_name(&poi.name_en)
                {
                    out[idx] = poi.clone();
                }
                continue;
            }

            let idx = out.len();
            out.push(poi.clone());
            spatial_buckets
                .entry((poi.kind, sub, cx, cz))
                .or_default()
                .push(idx);
        }
    }

    out.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.name_en.cmp(&b.name_en))
            .then_with(|| a.pos[0].total_cmp(&b.pos[0]))
            .then_with(|| a.pos[2].total_cmp(&b.pos[2]))
    });
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FerryConnectionJsonEntry {
    from: String,
    to: String,
    is_train: bool,
    distance_km: u32,
    time_min: u32,
    points: Vec<[f32; 2]>,
}

fn build_ferry_connections_json(
    sectors: &[ParsedSector],
    defs: &SiiDefs,
) -> Vec<FerryConnectionJsonEntry> {
    let mut ports: HashMap<String, [f32; 3]> = HashMap::new();
    for sec in sectors {
        for (tok, pos) in &sec.ferry_ports {
            ports.entry(tok.clone()).or_insert(*pos);
        }
    }
    if ports.is_empty() || defs.ferry_connections.is_empty() {
        return Vec::new();
    }

    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();
    let mut out = Vec::new();
    for conn in &defs.ferry_connections {
        let (Some(&p_from), Some(&p_to)) = (ports.get(&conn.from), ports.get(&conn.to)) else {
            continue;
        };
        let pair_key = if conn.from <= conn.to {
            (conn.from.clone(), conn.to.clone())
        } else {
            (conn.to.clone(), conn.from.clone())
        };
        if !seen_pairs.insert(pair_key) {
            continue;
        }
        let direct_dist = (p_to[0] - p_from[0]).hypot(p_to[2] - p_from[2]);
        let max_dev = direct_dist * 1.35 + 20_000.0;
        let mut mid: Vec<[f32; 2]> = Vec::new();
        for wp in &conn.positions {
            let wx = if wp[0].abs() > 200_000.0 || wp[2].abs() > 200_000.0 {
                wp[0] / 256.0
            } else {
                wp[0]
            };
            let wz = if wp[0].abs() > 200_000.0 || wp[2].abs() > 200_000.0 {
                wp[2] / 256.0
            } else {
                wp[2]
            };
            if wx.is_finite()
                && wz.is_finite()
                && (wx - p_from[0]).hypot(wz - p_from[2]) <= max_dev
                && (wx - p_to[0]).hypot(wz - p_to[2]) <= max_dev
            {
                mid.push([wx, wz]);
            }
        }
        if mid.len() >= 2 {
            let d_first_from = (mid[0][0] - p_from[0]).hypot(mid[0][1] - p_from[2]);
            let d_first_to = (mid[0][0] - p_to[0]).hypot(mid[0][1] - p_to[2]);
            if d_first_to < d_first_from {
                mid.reverse();
            }
        }
        let mut points = Vec::with_capacity(mid.len() + 2);
        points.push([p_from[0], p_from[2]]);
        points.extend(mid);
        points.push([p_to[0], p_to[2]]);

        let is_train = defs.ferries.get(&conn.from).is_some_and(|f| f.is_train)
            || defs.ferries.get(&conn.to).is_some_and(|f| f.is_train);
        out.push(FerryConnectionJsonEntry {
            from: conn.from.clone(),
            to: conn.to.clone(),
            is_train,
            distance_km: conn.distance_km,
            time_min: conn.time_min,
            points,
        });
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn is_forbidden_asset_path(rel_path: &str) -> bool {
    let lc = rel_path.to_lowercase();
    lc.ends_with(".dds")
        || lc.ends_with(".pmg")
        || lc.ends_with(".pmd")
        || lc.ends_with(".tobj")
        || lc.ends_with(".mat")
}

/// Validates a relative dataset manifest path using the same rules as `enjoy-earth-ingest`
/// plus strict rejection of dotfiles and copyrighted SCS asset extensions.
pub fn validate_rel_path(rel: &str) -> Result<(), CoreError> {
    if rel.is_empty() {
        return Err(CoreError::Verify("empty manifest path".into()));
    }
    if rel.contains('\0') {
        return Err(CoreError::Verify(format!(
            "manifest path contains NUL byte: {rel}"
        )));
    }
    if rel.starts_with('/') || rel.ends_with('/') {
        return Err(CoreError::Verify(format!(
            "manifest path must be relative without leading or trailing slash: {rel}"
        )));
    }
    if rel.contains('\\') {
        return Err(CoreError::Verify(format!(
            "manifest path must not contain backslashes: {rel}"
        )));
    }
    if rel.starts_with('.')
        || rel == "objects"
        || rel.starts_with("objects/")
        || rel == "releases"
        || rel.starts_with("releases/")
        || rel == "tmp"
        || rel.starts_with("tmp/")
    {
        return Err(CoreError::Verify(format!(
            "reserved prefix in manifest path: {rel}"
        )));
    }
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.starts_with('.') {
            return Err(CoreError::Verify(format!(
                "unsafe path segment in manifest: {rel}"
            )));
        }
    }
    if Path::new(rel)
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(CoreError::Verify(format!(
            "non-normal path component in manifest: {rel}"
        )));
    }
    if is_forbidden_asset_path(rel) {
        return Err(CoreError::Verify(format!(
            "forbidden copyrighted asset path emitted: {rel}"
        )));
    }
    Ok(())
}

/// Ensures neither `root` nor any path component along `rel` is a symbolic link,
/// and that the final target is a regular file.
pub(crate) fn reject_if_symlink_chain(root: &Path, rel: &str) -> Result<(), CoreError> {
    let root_meta = fs::symlink_metadata(root).map_err(|e| {
        CoreError::Verify(format!("cannot stat staging dir {}: {e}", root.display()))
    })?;
    if root_meta.file_type().is_symlink() {
        return Err(CoreError::Verify(format!(
            "staging dir must not be a symlink: {}",
            root.display()
        )));
    }

    let mut cur = root.to_path_buf();
    for seg in rel.split('/') {
        cur.push(seg);
        let meta = fs::symlink_metadata(&cur).map_err(|e| {
            CoreError::Verify(format!("missing or unreadable path {rel}: {e}"))
        })?;
        if meta.file_type().is_symlink() {
            return Err(CoreError::Verify(format!(
                "symlink rejected in staging tree: {rel}"
            )));
        }
    }
    let final_meta = fs::symlink_metadata(&cur).map_err(|e| {
        CoreError::Verify(format!("missing or unreadable file {rel}: {e}"))
    })?;
    if !final_meta.is_file() {
        return Err(CoreError::Verify(format!(
            "manifest entry is not a regular file: {rel}"
        )));
    }
    Ok(())
}

fn collect_relative_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), CoreError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        let ft = entry.file_type()?;
        if ft.is_symlink() {
            return Err(CoreError::Verify(format!(
                "symlink rejected in staging dir: {}",
                p.display()
            )));
        }
        if ft.is_dir() {
            collect_relative_files(root, &p, out)?;
        } else if ft.is_file() {
            let rel = p
                .strip_prefix(root)
                .map_err(|e| CoreError::Verify(format!("strip_prefix failed: {e}")))?;
            let rel_str = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push(rel_str);
        } else {
            return Err(CoreError::Verify(format!(
                "unsupported non-regular file in staging dir: {}",
                p.display()
            )));
        }
    }
    Ok(())
}

/// Extracts an SCS dataset (unpacked directories, HashFS v1/v2 `.scs`, and/or ZIP mod `.scs`)
/// into copyright-clean 3D `.ejc` (LOD0..3), 2D `.e2d` (`z=2..4`), 3D `nav-graph.bin`, `pois.bin`,
/// `places.json`, `dataset.json`, and `build-manifest.json`.
pub fn extract_dataset<F>(cfg: &ExtractConfig, progress_cb: F) -> Result<ExtractSummary, CoreError>
where
    F: Fn(ExtractProgress) + Send + Sync,
{
    let dataset = cfg.dataset.trim().to_lowercase();
    if !is_supported_dataset(&dataset) {
        return Err(CoreError::InvalidInput(format!(
            "unsupported dataset '{}'; expected ets2, ats, ets2_tmp, ats_tmp, ets2_promods, ats_promods, or sakurajimap",
            cfg.dataset
        )));
    }
    if cfg.source_paths.is_empty() {
        return Err(CoreError::InvalidInput(
            "at least one --source path is required".into(),
        ));
    }

    let build_id = cfg
        .build_id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "dev-local".to_string());

    let mut warnings: Vec<String> = Vec::new();

    // 1. Mount VFS layers (source_paths -> def_dir -> mod_paths, where later mounts override earlier)
    progress_cb(ExtractProgress {
        phase: "mount".to_string(),
        current: 0,
        total: cfg.source_paths.len() + cfg.mod_paths.len() + usize::from(cfg.def_dir.is_some()),
        message: "Mounting SCS archives and directories".to_string(),
    });

    let mut vfs = VirtualFs::new();
    for src in &cfg.source_paths {
        let mut w = vfs
            .mount_game_root(src)
            .map_err(|e| CoreError::Archive(format!("failed to mount {}: {e}", src.display())))?;
        warnings.append(&mut w);
    }
    if let Some(def_dir) = &cfg.def_dir {
        let mut w = vfs.mount_game_root(def_dir).map_err(|e| {
            CoreError::Archive(format!("failed to mount def dir {}: {e}", def_dir.display()))
        })?;
        warnings.append(&mut w);
    }
    for mod_path in &cfg.mod_paths {
        let mut w = vfs.mount_game_root(mod_path).map_err(|e| {
            CoreError::Archive(format!("failed to mount mod {}: {e}", mod_path.display()))
        })?;
        warnings.append(&mut w);
    }

    // 2. Load SII definitions & optional header-only PMG BBoxes
    progress_cb(ExtractProgress {
        phase: "defs".to_string(),
        current: 0,
        total: 1,
        message: "Loading road_look, prefab, model, city, and ja_jp locale definitions".to_string(),
    });
    let defs = SiiDefs::load_from_vfs(&vfs);
    let ppd_cache = PpdCache::load_for_defs(&vfs, &defs);

    // 3. Discover sectors and apply filter / limit
    let mut sector_specs = find_map_sectors(&vfs, &dataset)?;
    if let Some(filter) = &cfg.sector_filter {
        let allowed: HashSet<(i32, i32)> = filter.iter().copied().collect();
        sector_specs.retain(|(sx, sz, _, _)| allowed.contains(&(*sx, *sz)));
    }
    if let Some(max_n) = cfg.max_sectors {
        sector_specs.truncate(max_n);
    }
    if sector_specs.is_empty() {
        return Err(CoreError::InvalidInput(
            "no sectors matched the requested filter".into(),
        ));
    }

    // 4. Parse sectors in parallel (corrupt sectors skip cleanly with warnings)
    let total_specs = sector_specs.len();
    progress_cb(ExtractProgress {
        phase: "parse_sectors".to_string(),
        current: 0,
        total: total_specs,
        message: format!("Parsing {total_specs} sectors"),
    });

    let parsed_counter = AtomicUsize::new(0);
    let warn_mutex: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let skipped_counter = AtomicUsize::new(0);

    let mut parsed_sectors: Vec<ParsedSector> = sector_specs
        .par_iter()
        .filter_map(|(sx, sz, base_path, aux_path)| {
            let base_bytes = match vfs.read_file(base_path) {
                Ok(b) => b,
                Err(e) => {
                    skipped_counter.fetch_add(1, Ordering::Relaxed);
                    if let Ok(mut w) = warn_mutex.lock() {
                        w.push(format!("sector ({sx},{sz}) skipped: cannot read {base_path}: {e}"));
                    }
                    let done = parsed_counter.fetch_add(1, Ordering::Relaxed) + 1;
                    progress_cb(ExtractProgress {
                        phase: "parse_sectors".to_string(),
                        current: done,
                        total: total_specs,
                        message: format!("Skipped sector ({sx},{sz})"),
                    });
                    return None;
                }
            };
            let aux_bytes = vfs.read_file(aux_path).ok();
            let res = parse_sector_files_with_ppd(
                *sx,
                *sz,
                &base_bytes,
                aux_bytes.as_deref(),
                &defs,
                Some(&ppd_cache),
            );
            let done = parsed_counter.fetch_add(1, Ordering::Relaxed) + 1;
            match res {
                Ok(sec) => {
                    progress_cb(ExtractProgress {
                        phase: "parse_sectors".to_string(),
                        current: done,
                        total: total_specs,
                        message: format!("Parsed sector ({sx},{sz})"),
                    });
                    Some(sec)
                }
                Err(e) => {
                    skipped_counter.fetch_add(1, Ordering::Relaxed);
                    if let Ok(mut w) = warn_mutex.lock() {
                        w.push(format!("sector ({sx},{sz}) skipped: {e}"));
                    }
                    progress_cb(ExtractProgress {
                        phase: "parse_sectors".to_string(),
                        current: done,
                        total: total_specs,
                        message: format!("Skipped malformed sector ({sx},{sz})"),
                    });
                    None
                }
            }
        })
        .collect();

    if let Ok(mut parse_warns) = warn_mutex.into_inner() {
        parse_warns.sort();
        warnings.append(&mut parse_warns);
    }
    let sectors_skipped = skipped_counter.load(Ordering::Relaxed);

    if parsed_sectors.is_empty() {
        return Err(CoreError::Archive(
            "all candidate sectors failed to parse".into(),
        ));
    }
    parsed_sectors.sort_by_key(|s| (s.sx, s.sz));

    // Prepare clean staging subdirectories
    fs::create_dir_all(&cfg.out_dir)?;
    for sub in ["chunks", "chunks2d", "nav", "assets"] {
        let p = cfg.out_dir.join(sub);
        if p.exists() {
            fs::remove_dir_all(&p)?;
        }
    }
    for lod in 0..=3u8 {
        fs::create_dir_all(cfg.out_dir.join(format!("chunks/lod{lod}")))?;
    }
    for z in [2u8, 3u8, 4u8] {
        fs::create_dir_all(cfg.out_dir.join(format!("chunks2d/z{z}")))?;
    }
    fs::create_dir_all(cfg.out_dir.join("nav"))?;

    // 4b. Extract real 2D background, LandMask for ocean carving, 3D WebP textures, and real .emg 3D models
    let land_mask = extract_pre_assets(&vfs, &defs, &dataset, &cfg.out_dir, &mut warnings)?;
    progress_cb(ExtractProgress {
        phase: "models".to_string(),
        current: 0,
        total: 1,
        message: "Extracting real 3D PMG meshes & textures into EMG1".to_string(),
    });
    let (pmd_to_id, exported_models, exported_textures) =
        extract_model_library(&vfs, &parsed_sectors, &cfg.out_dir)?;
    progress_cb(ExtractProgress {
        phase: "models".to_string(),
        current: 1,
        total: 1,
        message: format!("Exported {exported_models} EMG1 models & {exported_textures} textures"),
    });

    // 5. Collect neighbor boundary elevation samples for seamless inter-sector stitching
    let border_margin = 260.0f32;
    let border_map: HashMap<(i32, i32), Vec<[f32; 3]>> = parsed_sectors
        .iter()
        .map(|s| ((s.sx, s.sz), collect_border_samples(s, border_margin)))
        .collect();

    // 6. Build & encode 3D EJC1 chunks (LOD0..3) in parallel
    let total_sectors = parsed_sectors.len();
    progress_cb(ExtractProgress {
        phase: "write_chunks".to_string(),
        current: 0,
        total: total_sectors,
        message: format!("Generating EJC1 LOD0..3 chunks for {total_sectors} sectors"),
    });
    let chunk_counter = AtomicUsize::new(0);

    let sector_grid_results: Result<Vec<SectorGridEntry>, CoreError> = parsed_sectors
        .par_iter()
        .map(|sec| {
            let neighbors = gather_neighbor_samples(sec.sx, sec.sz, &border_map, border_margin);
            let lod0_terrain = build_terrain_grid_with_mask(
                sec,
                &neighbors,
                129,
                None,
                cfg.dem_blend_weight,
                land_mask.as_ref(),
            );

            let mut min_elev = f32::INFINITY;
            let mut max_elev = f32::NEG_INFINITY;
            for &h in &lod0_terrain.heights {
                if h.is_finite() {
                    min_elev = min_elev.min(h);
                    max_elev = max_elev.max(h);
                }
            }
            for r in &sec.roads {
                for p in &r.points {
                    min_elev = min_elev.min(p[1]);
                    max_elev = max_elev.max(p[1]);
                }
            }
            if !min_elev.is_finite() || !max_elev.is_finite() {
                min_elev = 0.0;
                max_elev = 0.0;
            }

            for lod in 0..=3u8 {
                let chunk =
                    build_ejc_chunk_for_lod_with_models(sec, &lod0_terrain, lod, Some(&pmd_to_id));
                let bytes = encode_ejc(&chunk)?;
                let dst = cfg
                    .out_dir
                    .join(format!("chunks/lod{lod}/sec_{}_{}.ejc", sec.sx, sec.sz));
                fs::write(dst, bytes)?;
            }

            let done = chunk_counter.fetch_add(1, Ordering::Relaxed) + 1;
            progress_cb(ExtractProgress {
                phase: "write_chunks".to_string(),
                current: done,
                total: total_sectors,
                message: format!("Wrote EJC1 LOD0..3 for sector ({},{})", sec.sx, sec.sz),
            });

            Ok(SectorGridEntry {
                sx: sec.sx,
                sz: sec.sz,
                min_elev_m: min_elev,
                max_elev_m: max_elev,
                lods: vec![0, 1, 2, 3],
            })
        })
        .collect();
    let mut sector_grid_entries = sector_grid_results?;
    sector_grid_entries.sort_by_key(|e| (e.sx, e.sz));

    // 7. Build & write 2D E2D1 tiles (z=2, 3, 4)
    let e2d_tiles = build_e2d_tiles(&parsed_sectors);
    let total_tiles = e2d_tiles.len();
    progress_cb(ExtractProgress {
        phase: "write_2d".to_string(),
        current: 0,
        total: total_tiles,
        message: format!("Writing {total_tiles} E2D1 2D navi tiles"),
    });
    e2d_tiles
        .par_iter()
        .try_for_each(|tile| -> Result<(), CoreError> {
            let bytes = encode_e2d(tile)?;
            let dst = cfg
                .out_dir
                .join(format!("chunks2d/z{}/{}_{}.e2d", tile.zoom, tile.tile_x, tile.tile_y));
            fs::write(dst, bytes)?;
            Ok(())
        })?;
    progress_cb(ExtractProgress {
        phase: "write_2d".to_string(),
        current: total_tiles,
        total: total_tiles,
        message: format!("Wrote {total_tiles} E2D1 tiles"),
    });

    // 8. Build & write 3D nav graph (ENG1), POIs (EPO1), and places.json
    progress_cb(ExtractProgress {
        phase: "write_nav".to_string(),
        current: 0,
        total: 3,
        message: "Building 3D navigation graph and POI index".to_string(),
    });
    let driving_side_u8: u8 = if dataset == "sakurajimap" { 1 } else { 0 };
    let nav_graph = build_nav_graph(&parsed_sectors, driving_side_u8);
    let nav_bytes = encode_nav_graph(&nav_graph)?;
    fs::write(cfg.out_dir.join("nav/nav-graph.bin"), nav_bytes)?;

    let all_pois = deduplicate_pois(&parsed_sectors);
    let poi_bytes = encode_pois(&all_pois)?;
    fs::write(cfg.out_dir.join("nav/pois.bin"), poi_bytes)?;
    extract_post_assets(&vfs, &defs, &all_pois, &cfg.out_dir)?;

    let traffic_controls = deduplicate_traffic_controls(&parsed_sectors);
    fs::write(
        cfg.out_dir.join("assets/traffic-controls.json"),
        serde_json::to_vec(&traffic_controls)
            .map_err(|e| CoreError::Protocol(format!("serialize traffic-controls.json: {e}")))?,
    )?;

    let ferry_conns = build_ferry_connections_json(&parsed_sectors, &defs);
    if !ferry_conns.is_empty() {
        fs::write(
            cfg.out_dir.join("assets/ferry-connections.json"),
            serde_json::to_vec_pretty(&ferry_conns)
                .map_err(|e| CoreError::Protocol(format!("serialize ferry-connections.json: {e}")))?,
        )?;
    }

    let globe_lines = build_globe_roads(&parsed_sectors, &dataset);
    if !globe_lines.is_empty() {
        let globe_bytes = encode_globe_roads(&globe_lines);
        fs::write(cfg.out_dir.join("assets/globe-roads.bin"), globe_bytes)?;
    }

    let places_json: Vec<PlaceJsonEntry> = all_pois
        .iter()
        .map(|p| PlaceJsonEntry {
            x: p.pos[0],
            y_alt: p.pos[1],
            z: p.pos[2],
            kind: p.kind,
            flags: p.flags,
            name_en: p.name_en.clone(),
            name_ja: p.name_ja.clone(),
            country: p.country.clone(),
        })
        .collect();
    fs::write(
        cfg.out_dir.join("nav/places.json"),
        serde_json::to_vec_pretty(&places_json)
            .map_err(|e| CoreError::Protocol(format!("serialize places.json: {e}")))?,
    )?;

    // 9. Compute WGS84 bounds and write dataset.json
    let mut min_lng = f64::INFINITY;
    let mut min_lat = f64::INFINITY;
    let mut max_lng = f64::NEG_INFINITY;
    let mut max_lat = f64::NEG_INFINITY;
    for sec in &parsed_sectors {
        let x0 = sec.sx as f64 * SECTOR_SIZE_M as f64;
        let x1 = (sec.sx + 1) as f64 * SECTOR_SIZE_M as f64;
        let z0 = sec.sz as f64 * SECTOR_SIZE_M as f64;
        let z1 = (sec.sz + 1) as f64 * SECTOR_SIZE_M as f64;
        for (gx, gz) in [(x0, z0), (x1, z0), (x1, z1), (x0, z1)] {
            let (lng, lat) = game_to_lng_lat(gx, gz, &dataset);
            if lng.is_finite() && lat.is_finite() {
                min_lng = min_lng.min(lng);
                max_lng = max_lng.max(lng);
                min_lat = min_lat.min(lat);
                max_lat = max_lat.max(lat);
            }
        }
    }
    let bounds_wgs84 = if min_lng.is_finite() {
        [min_lng, min_lat, max_lng, max_lat]
    } else {
        [0.0, 0.0, 0.0, 0.0]
    };

    let projection = match base_game_of(&dataset) {
        "ats" => "ats_lcc",
        "sakurajimap" => "japan_lcc",
        _ => "ets2_lcc",
    }
    .to_string();
    let driving_side = if driving_side_u8 == 1 { "left" } else { "right" }.to_string();
    let scale = Some(match base_game_of(&dataset) {
        "sakurajimap" => 1.0_f32,
        "ats" => 19.8_f32,
        _ => 19.35_f32,
    });

    let assets_meta = DatasetAssetsMetadata {
        icons_manifest: cfg
            .out_dir
            .join("assets/icons/manifest.json")
            .exists()
            .then(|| "assets/icons/manifest.json".to_string()),
        textures_manifest: cfg
            .out_dir
            .join("assets/textures/manifest.json")
            .exists()
            .then(|| "assets/textures/manifest.json".to_string()),
        map2d_bg: cfg
            .out_dir
            .join("assets/map2d/bg.json")
            .exists()
            .then(|| "assets/map2d/bg.json".to_string()),
        map_pois: cfg
            .out_dir
            .join("assets/map-pois.json")
            .exists()
            .then(|| "assets/map-pois.json".to_string()),
        models_manifest: cfg
            .out_dir
            .join("assets/models/manifest.json")
            .exists()
            .then(|| "assets/models/manifest.json".to_string()),
        globe_roads: cfg
            .out_dir
            .join("assets/globe-roads.bin")
            .exists()
            .then(|| "assets/globe-roads.bin".to_string()),
    };
    let has_any_asset = assets_meta.icons_manifest.is_some()
        || assets_meta.textures_manifest.is_some()
        || assets_meta.map2d_bg.is_some()
        || assets_meta.map_pois.is_some()
        || assets_meta.models_manifest.is_some()
        || assets_meta.globe_roads.is_some();

    let dataset_meta = DatasetMetadata {
        id: dataset.clone(),
        build_id: build_id.clone(),
        projection,
        driving_side,
        scale,
        bounds_wgs84,
        sector_grid: SectorGridMetadata {
            size_m: SECTOR_SIZE_M as u32,
            sectors: sector_grid_entries,
        },
        assets: if has_any_asset { Some(assets_meta) } else { None },
    };
    fs::write(
        cfg.out_dir.join("dataset.json"),
        serde_json::to_vec_pretty(&dataset_meta)
            .map_err(|e| CoreError::Protocol(format!("serialize dataset.json: {e}")))?,
    )?;

    // 10. Hash all emitted dataset files and write build-manifest.json
    progress_cb(ExtractProgress {
        phase: "manifest".to_string(),
        current: 0,
        total: 1,
        message: "Computing SHA-256 build-manifest.json".to_string(),
    });
    let mut rel_files = Vec::new();
    collect_relative_files(&cfg.out_dir, &cfg.out_dir, &mut rel_files)?;
    rel_files.retain(|p| p != "build-manifest.json");
    rel_files.sort();

    let mut manifest_entries: Vec<ManifestFileEntry> = Vec::with_capacity(rel_files.len());
    let mut total_bytes = 0u64;
    for rel in rel_files {
        validate_rel_path(&rel)?;
        let raw = fs::read(cfg.out_dir.join(&rel))?;
        let size = raw.len() as u64;
        total_bytes += size;
        manifest_entries.push(ManifestFileEntry {
            path: rel,
            sha256: sha256_hex(&raw),
            size,
        });
    }

    let manifest = BuildManifest {
        dataset: dataset.clone(),
        build_id: build_id.clone(),
        files: manifest_entries,
    };
    fs::write(
        cfg.out_dir.join("build-manifest.json"),
        serde_json::to_vec_pretty(&manifest)
            .map_err(|e| CoreError::Protocol(format!("serialize build-manifest.json: {e}")))?,
    )?;

    let total_files = manifest.files.len();
    progress_cb(ExtractProgress {
        phase: "done".to_string(),
        current: total_files,
        total: total_files,
        message: format!(
            "Extracted {} sectors ({} files, {} bytes)",
            parsed_sectors.len(),
            total_files,
            total_bytes
        ),
    });

    Ok(ExtractSummary {
        dataset,
        build_id,
        sectors_extracted: parsed_sectors.len(),
        sectors_skipped,
        warnings,
        nav_nodes: nav_graph.nodes.len(),
        nav_edges: nav_graph.edges.len(),
        poi_count: all_pois.len(),
        total_files,
        total_bytes,
        out_dir: cfg.out_dir.clone(),
    })
}

/// Verifies `build-manifest.json` SHA-256 digests, sizes, binary protocol headers (`EJC1`, `E2D1`,
/// `ENG1`, `EPO1`), `dataset.json`, and confirms zero copyrighted `.dds`/`.pmg`/`.tobj` files exist.
pub fn verify_manifest(staging_dir: &Path) -> Result<VerifyReport, CoreError> {
    let manifest_path = staging_dir.join("build-manifest.json");
    let manifest_meta = fs::symlink_metadata(&manifest_path).map_err(|e| {
        CoreError::Verify(format!(
            "cannot stat {}: {e}",
            manifest_path.display()
        ))
    })?;
    if manifest_meta.file_type().is_symlink() || !manifest_meta.is_file() {
        return Err(CoreError::Verify(format!(
            "build-manifest.json must be a regular non-symlink file: {}",
            manifest_path.display()
        )));
    }
    let raw_manifest = fs::read(&manifest_path).map_err(|e| {
        CoreError::Verify(format!(
            "cannot read {}: {e}",
            manifest_path.display()
        ))
    })?;
    let manifest: BuildManifest = serde_json::from_slice(&raw_manifest)
        .map_err(|e| CoreError::Verify(format!("invalid build-manifest.json: {e}")))?;

    if manifest.dataset.is_empty() || manifest.build_id.is_empty() || manifest.files.is_empty() {
        return Err(CoreError::Verify(
            "build-manifest.json missing dataset, buildId, or files".into(),
        ));
    }

    // Also scan staging_dir for any symlinks or forbidden copyrighted files not in manifest
    let mut disk_files = Vec::new();
    collect_relative_files(staging_dir, staging_dir, &mut disk_files)?;
    for rel in &disk_files {
        if is_forbidden_asset_path(rel) {
            return Err(CoreError::Verify(format!(
                "forbidden copyrighted file present in staging dir: {rel}"
            )));
        }
    }

    let mut seen_paths: BTreeMap<String, ()> = BTreeMap::new();
    let mut total_bytes = 0u64;
    let mut saw_dataset_json = false;

    for entry in &manifest.files {
        validate_rel_path(&entry.path)?;
        if seen_paths.insert(entry.path.clone(), ()).is_some() {
            return Err(CoreError::Verify(format!(
                "duplicate path in manifest: {}",
                entry.path
            )));
        }
        reject_if_symlink_chain(staging_dir, &entry.path)?;

        let full = staging_dir.join(&entry.path);
        let bytes = fs::read(&full).map_err(|e| {
            CoreError::Verify(format!("missing or unreadable file {}: {e}", entry.path))
        })?;
        if bytes.len() as u64 != entry.size {
            return Err(CoreError::Verify(format!(
                "size mismatch for {}: manifest={}, disk={}",
                entry.path,
                entry.size,
                bytes.len()
            )));
        }
        let actual_sha = sha256_hex(&bytes);
        if actual_sha != entry.sha256 {
            return Err(CoreError::Verify(format!(
                "sha256 mismatch for {}: manifest={}, actual={}",
                entry.path, entry.sha256, actual_sha
            )));
        }

        // Validate binary formats & metadata schemas
        if entry.path.ends_with(".ejc") {
            decode_ejc(&bytes).map_err(|e| {
                CoreError::Verify(format!("invalid EJC1 chunk {}: {e}", entry.path))
            })?;
        } else if entry.path.ends_with(".e2d") {
            decode_e2d(&bytes).map_err(|e| {
                CoreError::Verify(format!("invalid E2D1 tile {}: {e}", entry.path))
            })?;
        } else if entry.path.ends_with(".emg") {
            decode_emg(&bytes).map_err(|e| {
                CoreError::Verify(format!("invalid EMG1 model {}: {e}", entry.path))
            })?;
        } else if entry.path == "assets/globe-roads.bin" {
            decode_globe_roads(&bytes).map_err(|e| {
                CoreError::Verify(format!("invalid EGR1 globe roads: {e}"))
            })?;
        } else if entry.path.ends_with(".webp") {
            if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
                return Err(CoreError::Verify(format!(
                    "invalid WebP header in {}",
                    entry.path
                )));
            }
        } else if entry.path == "nav/nav-graph.bin" {
            decode_nav_graph(&bytes).map_err(|e| {
                CoreError::Verify(format!("invalid ENG1 nav graph: {e}"))
            })?;
        } else if entry.path == "nav/pois.bin" {
            decode_pois(&bytes).map_err(|e| {
                CoreError::Verify(format!("invalid EPO1 pois: {e}"))
            })?;
        } else if entry.path == "dataset.json" {
            if manifest.dataset == "earth" {
                let meta: earth_macro::EarthDatasetMetadata =
                    serde_json::from_slice(&bytes).map_err(|e| {
                        CoreError::Verify(format!("invalid earth dataset.json: {e}"))
                    })?;
                if meta.id != "earth"
                    || meta.projection != "wgs84_equirectangular"
                    || meta.tile_size == 0
                    || meta.layers.is_empty()
                {
                    return Err(CoreError::Verify(
                        "earth dataset.json has invalid id, projection, tileSize, or layers".into(),
                    ));
                }
            } else {
                let _: DatasetMetadata = serde_json::from_slice(&bytes).map_err(|e| {
                    CoreError::Verify(format!("invalid dataset.json: {e}"))
                })?;
            }
            saw_dataset_json = true;
        }

        total_bytes += entry.size;
    }

    if !saw_dataset_json {
        return Err(CoreError::Verify(
            "build-manifest.json does not include dataset.json".into(),
        ));
    }

    Ok(VerifyReport {
        dataset: manifest.dataset,
        build_id: manifest.build_id,
        verified_files: manifest.files.len(),
        total_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytical_lcc_matches_known_ets2_and_japan_coordinates() {
        // ETS2 map center (16660, 4150) maps exactly to projection origin (15.0 E, 50.0 N)
        let (lng, lat) = game_to_lng_lat(16660.0, 4150.0, "ets2");
        assert!((lng - 15.0).abs() < 1e-4, "lng={lng}");
        assert!((lat - 50.0).abs() < 1e-4, "lat={lat}");

        // Japan LCC origin (0, 0) maps to (138.0 E, 36.0 N)
        let (jlng, jlat) = game_to_lng_lat(0.0, 0.0, "sakurajimap");
        assert!((jlng - 138.0).abs() < 1e-4, "jlng={jlng}");
        assert!((jlat - 36.0).abs() < 1e-4, "jlat={jlat}");
    }

    #[test]
    fn parses_sector_filenames() {
        assert_eq!(
            parse_sector_coords_from_filename("sec+0000+0000.base"),
            Some((0, 0))
        );
        assert_eq!(
            parse_sector_coords_from_filename("sec-0012+0005.base"),
            Some((-12, 5))
        );
        assert_eq!(
            parse_sector_coords_from_filename("sec+0001-0003.base"),
            Some((1, -3))
        );
        assert_eq!(parse_sector_coords_from_filename("sec+0000+0000.aux"), None);
    }

    #[test]
    fn egr1_globe_roads_encode_decode_round_trip() {
        let lines = vec![GlobeRoadLine {
            road_class: 0,
            points_wgs84: vec![[1.85, 50.95], [2.10, 50.82], [2.35, 50.70]],
        }];
        let enc = encode_globe_roads(&lines);
        let dec = decode_globe_roads(&enc).unwrap();
        assert_eq!(dec, lines);
    }

    #[test]
    fn build_globe_roads_stitches_adjacent_highway_segments() {
        use sector::ParsedRoad;
        let mut s0 = ParsedSector::default();
        s0.roads.push(ParsedRoad {
            uid: 1,
            start_uid: 10,
            end_uid: 11,
            look_token: "hw".into(),
            road_class: 0,
            lanes_fwd: 2,
            lanes_bwd: 2,
            flags: 0,
            width_m: 14.0,
            speed_limit_kph: 90,
            points: vec![[0.0, 0.0, 0.0], [5000.0, 0.0, 2000.0]],
        });
        let mut s1 = ParsedSector::default();
        s1.roads.push(ParsedRoad {
            uid: 2,
            start_uid: 11,
            end_uid: 12,
            look_token: "hw".into(),
            road_class: 0,
            lanes_fwd: 2,
            lanes_bwd: 2,
            flags: 0,
            width_m: 14.0,
            speed_limit_kph: 90,
            // Shares quantized endpoint (within <6m) with s0
            points: vec![[5002.0, 0.0, 2001.0], [10000.0, 0.0, 0.0]],
        });
        let lines = build_globe_roads(&[s0, s1], "ets2");
        assert_eq!(lines.len(), 1, "contiguous motorway segments should chain into 1 line");
        assert!(lines[0].points_wgs84.len() >= 2);
    }
}
