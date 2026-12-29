//! Pure-Rust MVT v2 (.pbf) + PMTiles v3 builder from extracted ENJOY Earth datasets.
//! Converts `chunks2d/z4/*.e2d` (falling back to z3/z2), `assets/map-pois.json`,
//! and optional `boundaries.e2d` into a single self-hosted `map.pmtiles` archive.

use std::collections::{BTreeMap, HashMap};
use std::f64::consts::PI;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::write::GzEncoder;
use flate2::Compression;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ejc_writer::{decode_e2d, decode_ejc};
use crate::{base_game_of, game_to_lng_lat, lng_lat_to_game, CoreError};
use image::{ImageBuffer, Rgb};

const MVT_EXTENT: i32 = 4096;
const MVT_BUFFER: i32 = 64;
const PMTILES_HEADER_SIZE: usize = 127;
const MAX_ROOT_DIR_GZ_BYTES: usize = 15_000;

#[derive(Debug, Clone)]
pub struct PmtilesBuildConfig {
    pub dataset: String,
    pub dataset_dir: PathBuf,
    pub boundaries_e2d: Option<PathBuf>,
    pub out_path: PathBuf,
    pub min_zoom: u8,
    pub max_zoom: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PmtilesBuildSummary {
    pub dataset: String,
    pub out_path: PathBuf,
    pub min_zoom: u8,
    pub max_zoom: u8,
    pub tiles_written: usize,
    pub unique_tiles: usize,
    pub bytes: u64,
    pub roads_loaded: usize,
    pub polys_loaded: usize,
    pub pois_loaded: usize,
    pub boundaries_loaded: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawFerryConnection {
    #[serde(default)]
    is_train: bool,
    points: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMapPoi {
    x: f64,
    #[serde(default)]
    y_alt: f64,
    z: f64,
    kind: u8,
    #[serde(default)]
    name_en: String,
    #[serde(default)]
    name_ja: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    icon_key: Option<String>,
}

#[derive(Debug, Clone)]
struct GeoRoad {
    road_class: u8,
    flags: u8,
    width_dm: u16,
    pts: Vec<[f32; 2]>, // [lng, lat]
    bbox: [f32; 4],     // [min_lng, min_lat, max_lng, max_lat]
}

#[derive(Debug, Clone)]
struct GeoPoly {
    kind: u8,
    pts: Vec<[f32; 2]>,
    bbox: [f32; 4],
}

#[derive(Debug, Clone)]
struct GeoBoundary {
    is_poly: bool,
    kind: &'static str, // "coast" | "country"
    pts: Vec<[f32; 2]>,
    bbox: [f32; 4],
}

#[derive(Debug, Clone)]
struct GeoPoi {
    kind: u8,
    lng: f32,
    lat: f32,
    scs_x: f32,
    scs_y: f32,
    scs_z: f32,
    name_ja: String,
    name_en: String,
    country: String,
    icon: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTrafficControl {
    pos: [f32; 3],
    #[serde(default)]
    bearing_deg: f32,
    kind: String,
    #[serde(default)]
    value: u16,
    #[serde(default)]
    is_fake: bool,
    #[serde(default)]
    icon_key: Option<String>,
}

#[derive(Debug, Clone)]
struct GeoTrafficControl {
    lng: f32,
    lat: f32,
    bearing_deg: f32,
    kind: String,
    value: u16,
    is_fake: bool,
    icon: String,
}

// ---------------------------------------------------------------------------
// Mercator & Hilbert TileID helpers (PMTiles v3 spec)
// ---------------------------------------------------------------------------

#[inline]
fn lng_to_world_x(lng: f64, n: f64) -> f64 {
    (lng + 180.0) / 360.0 * n
}

#[inline]
fn lat_to_world_y(lat: f64, n: f64) -> f64 {
    let clamped = lat.clamp(-85.05112878, 85.05112878);
    let rad = clamped * PI / 180.0;
    (1.0 - (rad.tan() + 1.0 / rad.cos()).ln() / PI) * 0.5 * n
}

#[inline]
fn world_x_to_lng(wx: f64, n: f64) -> f64 {
    wx / n * 360.0 - 180.0
}

#[inline]
fn world_y_to_lat(wy: f64, n: f64) -> f64 {
    let a = PI * (1.0 - 2.0 * wy / n);
    a.sinh().atan() * 180.0 / PI
}

fn rotate_hilbert(n: u32, x: &mut u32, y: &mut u32, rx: u32, ry: u32) {
    if ry == 0 {
        if rx == 1 {
            *x = n.wrapping_sub(1).wrapping_sub(*x);
            *y = n.wrapping_sub(1).wrapping_sub(*y);
        }
        std::mem::swap(x, y);
    }
}

pub fn zxy_to_tile_id(z: u8, mut x: u32, mut y: u32) -> u64 {
    if z == 0 {
        return 0;
    }
    let mut acc = 0u64;
    for k in 0..z {
        let side = 1u64 << k;
        acc += side * side;
    }
    let n = 1u32 << z;
    let mut d = 0u64;
    let mut s = n >> 1;
    while s > 0 {
        let rx = u32::from((x & s) != 0);
        let ry = u32::from((y & s) != 0);
        d += (s as u64) * (s as u64) * ((3 * rx) ^ ry) as u64;
        rotate_hilbert(s, &mut x, &mut y, rx, ry);
        s >>= 1;
    }
    acc + d
}

// ---------------------------------------------------------------------------
// Minimal Protobuf Writer
// ---------------------------------------------------------------------------

#[derive(Default)]
struct PbBuf {
    data: Vec<u8>,
}

impl PbBuf {
    fn varint(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.data.push(((v as u8) & 0x7f) | 0x80);
            v >>= 7;
        }
        self.data.push(v as u8);
    }

    fn tag(&mut self, field: u32, wire_type: u32) {
        self.varint(((field << 3) | wire_type) as u64);
    }

    fn uint32(&mut self, field: u32, v: u32) {
        self.tag(field, 0);
        self.varint(v as u64);
    }

    fn int64(&mut self, field: u32, v: i64) {
        self.tag(field, 0);
        self.varint(v as u64);
    }

    fn bytes(&mut self, field: u32, b: &[u8]) {
        self.tag(field, 2);
        self.varint(b.len() as u64);
        self.data.extend_from_slice(b);
    }

    fn string(&mut self, field: u32, s: &str) {
        self.bytes(field, s.as_bytes());
    }

    fn packed_u32(&mut self, field: u32, vals: &[u32]) {
        if vals.is_empty() {
            return;
        }
        let mut inner = PbBuf::default();
        for &v in vals {
            inner.varint(v as u64);
        }
        self.bytes(field, &inner.data);
    }
}

#[inline]
fn zigzag(n: i32) -> u32 {
    ((n << 1) ^ (n >> 31)) as u32
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum PropVal {
    Str(String),
    Int(i64),
    Uint(u64),
}

struct MvtLayerBuilder {
    name: String,
    keys: Vec<String>,
    key_map: HashMap<String, u32>,
    values: Vec<PropVal>,
    val_map: HashMap<PropVal, u32>,
    features: Vec<(Vec<u32>, u32, Vec<u32>)>, // (tags, geom_type, geometry)
}

impl MvtLayerBuilder {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            keys: Vec::new(),
            key_map: HashMap::new(),
            values: Vec::new(),
            val_map: HashMap::new(),
            features: Vec::new(),
        }
    }

    fn intern_key(&mut self, k: &str) -> u32 {
        if let Some(&idx) = self.key_map.get(k) {
            return idx;
        }
        let idx = self.keys.len() as u32;
        self.keys.push(k.to_string());
        self.key_map.insert(k.to_string(), idx);
        idx
    }

    fn intern_val(&mut self, v: PropVal) -> u32 {
        if let Some(&idx) = self.val_map.get(&v) {
            return idx;
        }
        let idx = self.values.len() as u32;
        self.values.push(v.clone());
        self.val_map.insert(v, idx);
        idx
    }

    fn add_point(&mut self, x: i32, y: i32, props: Vec<(&str, PropVal)>) {
        if x < -MVT_BUFFER || x > MVT_EXTENT + MVT_BUFFER || y < -MVT_BUFFER || y > MVT_EXTENT + MVT_BUFFER {
            return;
        }
        let mut tags = Vec::with_capacity(props.len() * 2);
        for (k, v) in props {
            tags.push(self.intern_key(k));
            tags.push(self.intern_val(v));
        }
        let geom = vec![(1 << 3) | 1, zigzag(x), zigzag(y)];
        self.features.push((tags, 1, geom));
    }

    fn add_linestring(&mut self, pts: &[(i32, i32)], props: Vec<(&str, PropVal)>) {
        if pts.len() < 2 {
            return;
        }
        // Dedup consecutive identical tile coords
        let mut clean: Vec<(i32, i32)> = Vec::with_capacity(pts.len());
        for &p in pts {
            if clean.last().copied() != Some(p) {
                clean.push(p);
            }
        }
        if clean.len() < 2 {
            return;
        }
        let mut geom = Vec::with_capacity(clean.len() * 2 + 2);
        geom.push((1 << 3) | 1); // MoveTo(1)
        geom.push(zigzag(clean[0].0));
        geom.push(zigzag(clean[0].1));
        geom.push(((clean.len() as u32 - 1) << 3) | 2); // LineTo(n-1)
        let mut cx = clean[0].0;
        let mut cy = clean[0].1;
        for &(nx, ny) in &clean[1..] {
            geom.push(zigzag(nx - cx));
            geom.push(zigzag(ny - cy));
            cx = nx;
            cy = ny;
        }
        let mut tags = Vec::with_capacity(props.len() * 2);
        for (k, v) in props {
            tags.push(self.intern_key(k));
            tags.push(self.intern_val(v));
        }
        self.features.push((tags, 2, geom));
    }

    fn add_polygon(&mut self, pts: &[(i32, i32)], props: Vec<(&str, PropVal)>) {
        if pts.len() < 3 {
            return;
        }
        let mut clean: Vec<(i32, i32)> = Vec::with_capacity(pts.len());
        for &p in pts {
            if clean.last().copied() != Some(p) {
                clean.push(p);
            }
        }
        if clean.len() >= 2 && clean.first() == clean.last() {
            clean.pop();
        }
        if clean.len() < 3 {
            return;
        }
        // Shoelace signed area in y-down coords: exterior ring must be CW (area > 0)
        let mut area2: i64 = 0;
        for i in 0..clean.len() {
            let (x1, y1) = clean[i];
            let (x2, y2) = clean[(i + 1) % clean.len()];
            area2 += (x1 as i64) * (y2 as i64) - (x2 as i64) * (y1 as i64);
        }
        if area2 == 0 {
            return;
        }
        if area2 < 0 {
            clean.reverse();
        }

        let mut geom = Vec::with_capacity(clean.len() * 2 + 3);
        geom.push((1 << 3) | 1); // MoveTo(1)
        geom.push(zigzag(clean[0].0));
        geom.push(zigzag(clean[0].1));
        geom.push(((clean.len() as u32 - 1) << 3) | 2); // LineTo(n-1)
        let mut cx = clean[0].0;
        let mut cy = clean[0].1;
        for &(nx, ny) in &clean[1..] {
            geom.push(zigzag(nx - cx));
            geom.push(zigzag(ny - cy));
            cx = nx;
            cy = ny;
        }
        geom.push((1 << 3) | 7); // ClosePath

        let mut tags = Vec::with_capacity(props.len() * 2);
        for (k, v) in props {
            tags.push(self.intern_key(k));
            tags.push(self.intern_val(v));
        }
        self.features.push((tags, 3, geom));
    }

    fn encode(self, out: &mut PbBuf) {
        if self.features.is_empty() {
            return;
        }
        let mut layer = PbBuf::default();
        layer.uint32(15, 2); // MVT version = 2
        layer.string(1, &self.name);
        for (id_idx, (tags, gtype, geom)) in self.features.into_iter().enumerate() {
            let mut feat = PbBuf::default();
            feat.uint32(1, (id_idx + 1) as u32);
            feat.packed_u32(2, &tags);
            feat.uint32(3, gtype);
            feat.packed_u32(4, &geom);
            layer.bytes(2, &feat.data);
        }
        for k in &self.keys {
            layer.string(3, k);
        }
        for v in &self.values {
            let mut vb = PbBuf::default();
            match v {
                PropVal::Str(s) => vb.string(1, s),
                PropVal::Int(i) => vb.int64(4, *i),
                PropVal::Uint(u) => {
                    vb.tag(5, 0);
                    vb.varint(*u);
                }
            }
            layer.bytes(4, &vb.data);
        }
        layer.uint32(5, MVT_EXTENT as u32);
        out.bytes(3, &layer.data);
    }
}

// ---------------------------------------------------------------------------
// Fast Cohen-Sutherland polyline clipping in tile space
// ---------------------------------------------------------------------------

fn clip_polyline_to_rect(
    pts: &[(f64, f64)],
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
) -> Vec<Vec<(i32, i32)>> {
    let code = |x: f64, y: f64| -> u8 {
        let mut c = 0u8;
        if x < min_x {
            c |= 1;
        } else if x > max_x {
            c |= 2;
        }
        if y < min_y {
            c |= 4;
        } else if y > max_y {
            c |= 8;
        }
        c
    };

    let clip_seg = |mut x0: f64, mut y0: f64, mut x1: f64, mut y1: f64| -> Option<((f64, f64), (f64, f64))> {
        let mut c0 = code(x0, y0);
        let mut c1 = code(x1, y1);
        loop {
            if (c0 | c1) == 0 {
                return Some(((x0, y0), (x1, y1)));
            }
            if (c0 & c1) != 0 {
                return None;
            }
            let out_c = if c0 != 0 { c0 } else { c1 };
            let (x, y) = if (out_c & 8) != 0 {
                (x0 + (x1 - x0) * (max_y - y0) / (y1 - y0), max_y)
            } else if (out_c & 4) != 0 {
                (x0 + (x1 - x0) * (min_y - y0) / (y1 - y0), min_y)
            } else if (out_c & 2) != 0 {
                (max_x, y0 + (y1 - y0) * (max_x - x0) / (x1 - x0))
            } else {
                (min_x, y0 + (y1 - y0) * (min_x - x0) / (x1 - x0))
            };
            if out_c == c0 {
                x0 = x;
                y0 = y;
                c0 = code(x0, y0);
            } else {
                x1 = x;
                y1 = y;
                c1 = code(x1, y1);
            }
        }
    };

    let mut chains: Vec<Vec<(i32, i32)>> = Vec::new();
    let mut cur: Vec<(i32, i32)> = Vec::new();
    let mut last_end: Option<(i32, i32)> = None;

    for w in pts.windows(2) {
        if let Some(((ax, ay), (bx, by))) = clip_seg(w[0].0, w[0].1, w[1].0, w[1].1) {
            let pa = (ax.round() as i32, ay.round() as i32);
            let pb = (bx.round() as i32, by.round() as i32);
            if pa == pb {
                continue;
            }
            if last_end == Some(pa) {
                cur.push(pb);
            } else {
                if cur.len() >= 2 {
                    chains.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
                cur.push(pa);
                cur.push(pb);
            }
            last_end = Some(pb);
        } else {
            if cur.len() >= 2 {
                chains.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
            last_end = None;
        }
    }
    if cur.len() >= 2 {
        chains.push(cur);
    }
    chains
}

/// Sutherland-Hodgman polygon clip against an axis-aligned rectangle.
fn clip_polygon_to_rect(
    pts: &[(f64, f64)],
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
) -> Vec<(i32, i32)> {
    let clip_edge = |input: Vec<(f64, f64)>, edge: u8| -> Vec<(f64, f64)> {
        if input.is_empty() {
            return input;
        }
        let inside = |p: (f64, f64)| -> bool {
            match edge {
                0 => p.0 >= min_x,
                1 => p.0 <= max_x,
                2 => p.1 >= min_y,
                _ => p.1 <= max_y,
            }
        };
        let intersect = |a: (f64, f64), b: (f64, f64)| -> (f64, f64) {
            let dx = b.0 - a.0;
            let dy = b.1 - a.1;
            match edge {
                0 => {
                    let t = if dx.abs() > 1e-12 { (min_x - a.0) / dx } else { 0.0 };
                    (min_x, a.1 + dy * t)
                }
                1 => {
                    let t = if dx.abs() > 1e-12 { (max_x - a.0) / dx } else { 0.0 };
                    (max_x, a.1 + dy * t)
                }
                2 => {
                    let t = if dy.abs() > 1e-12 { (min_y - a.1) / dy } else { 0.0 };
                    (a.0 + dx * t, min_y)
                }
                _ => {
                    let t = if dy.abs() > 1e-12 { (max_y - a.1) / dy } else { 0.0 };
                    (a.0 + dx * t, max_y)
                }
            }
        };

        let mut out = Vec::with_capacity(input.len() + 2);
        let mut s = *input.last().unwrap();
        for &e in &input {
            if inside(e) {
                if !inside(s) {
                    out.push(intersect(s, e));
                }
                out.push(e);
            } else if inside(s) {
                out.push(intersect(s, e));
            }
            s = e;
        }
        out
    };

    let mut poly = pts.to_vec();
    for edge in 0..4 {
        poly = clip_edge(poly, edge);
        if poly.is_empty() {
            return Vec::new();
        }
    }
    poly.into_iter()
        .map(|(x, y)| (x.round() as i32, y.round() as i32))
        .collect()
}

fn rdp_tile_pts(pts: &[(f64, f64)], eps: f64) -> Vec<(f64, f64)> {
    if pts.len() <= 2 || eps <= 0.0 {
        return pts.to_vec();
    }
    let a = pts[0];
    let b = pts[pts.len() - 1];
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = dx.hypot(dy);
    let mut max_d = -1.0f64;
    let mut idx = 0usize;
    for (i, &p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let d = if len < 1e-9 {
            (p.0 - a.0).hypot(p.1 - a.1)
        } else {
            (dx * (a.1 - p.1) - (a.0 - p.0) * dy).abs() / len
        };
        if d > max_d {
            max_d = d;
            idx = i;
        }
    }
    if max_d > eps {
        let mut left = rdp_tile_pts(&pts[..=idx], eps);
        let right = rdp_tile_pts(&pts[idx..], eps);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![a, b]
    }
}

fn bbox_of(pts: &[[f32; 2]]) -> [f32; 4] {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in pts {
        if p[0] < min_x {
            min_x = p[0];
        }
        if p[1] < min_y {
            min_y = p[1];
        }
        if p[0] > max_x {
            max_x = p[0];
        }
        if p[1] > max_y {
            max_y = p[1];
        }
    }
    [min_x, min_y, max_x, max_y]
}

#[inline]
fn bbox_intersects(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

// ---------------------------------------------------------------------------
// Data Loading from Extracted Dataset Directory
// ---------------------------------------------------------------------------

fn find_best_e2d_dir(dataset_dir: &Path) -> Option<PathBuf> {
    let chunks2d = dataset_dir.join("chunks2d");
    for z in ["z4", "z3", "z2"] {
        let dir = chunks2d.join(z);
        if dir.is_dir() {
            return Some(dir);
        }
    }
    None
}

fn load_dataset_vectors(
    cfg: &PmtilesBuildConfig,
) -> Result<(Vec<GeoRoad>, Vec<GeoPoly>, Vec<GeoPoi>, Vec<GeoTrafficControl>, Vec<GeoBoundary>, [f64; 4]), CoreError> {
    let e2d_dir = find_best_e2d_dir(&cfg.dataset_dir).ok_or_else(|| {
        CoreError::InvalidInput(format!(
            "no chunks2d/z{{4,3,2}} directory in {}",
            cfg.dataset_dir.display()
        ))
    })?;

    let mut e2d_files: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(&e2d_dir)? {
        let p = entry?.path();
        if p.extension().and_then(|s| s.to_str()) == Some("e2d") {
            e2d_files.push(p);
        }
    }
    e2d_files.sort();

    let ds = base_game_of(&cfg.dataset);
    let parsed_tiles: Vec<(Vec<GeoRoad>, Vec<GeoPoly>)> = e2d_files
        .par_iter()
        .filter_map(|path| {
            let bytes = fs::read(path).ok()?;
            let tile = decode_e2d(&bytes).ok()?;
            let mut roads = Vec::with_capacity(tile.roads.len());
            for r in tile.roads {
                if r.points.len() < 2 {
                    continue;
                }
                let pts: Vec<[f32; 2]> = r
                    .points
                    .iter()
                    .map(|p| {
                        let (lng, lat) = game_to_lng_lat(p[0] as f64, p[1] as f64, ds);
                        [lng as f32, lat as f32]
                    })
                    .collect();
                let bbox = bbox_of(&pts);
                roads.push(GeoRoad {
                    road_class: r.road_class,
                    flags: r.flags,
                    width_dm: r.width_dm,
                    pts,
                    bbox,
                });
            }
            let mut polys = Vec::with_capacity(tile.polys.len());
            for pl in tile.polys {
                if pl.points.len() < 3 {
                    continue;
                }
                let pts: Vec<[f32; 2]> = pl
                    .points
                    .iter()
                    .map(|p| {
                        let (lng, lat) = game_to_lng_lat(p[0] as f64, p[1] as f64, ds);
                        [lng as f32, lat as f32]
                    })
                    .collect();
                let bbox = bbox_of(&pts);
                polys.push(GeoPoly {
                    kind: pl.kind,
                    pts,
                    bbox,
                });
            }
            Some((roads, polys))
        })
        .collect();

    let mut roads = Vec::new();
    let mut polys = Vec::new();
    let mut min_lng = f64::INFINITY;
    let mut min_lat = f64::INFINITY;
    let mut max_lng = f64::NEG_INFINITY;
    let mut max_lat = f64::NEG_INFINITY;

    for (rs, ps) in parsed_tiles {
        for r in rs {
            min_lng = min_lng.min(r.bbox[0] as f64);
            min_lat = min_lat.min(r.bbox[1] as f64);
            max_lng = max_lng.max(r.bbox[2] as f64);
            max_lat = max_lat.max(r.bbox[3] as f64);
            roads.push(r);
        }
        polys.extend(ps);
    }

    // Load real ferry / train shuttle routes directly in WGS84 (avoids E2D tile clamping)
    let ferry_path = cfg.dataset_dir.join("assets").join("ferry-connections.json");
    if ferry_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&ferry_path) {
            if let Ok(conns) = serde_json::from_str::<Vec<RawFerryConnection>>(&raw) {
                for fc in conns {
                    if fc.points.len() < 2 {
                        continue;
                    }
                    let pts: Vec<[f32; 2]> = fc
                        .points
                        .iter()
                        .map(|p| {
                            let (lng, lat) = game_to_lng_lat(p[0], p[1], ds);
                            [lng as f32, lat as f32]
                        })
                        .filter(|p| p[0].is_finite() && p[1].is_finite())
                        .collect();
                    if pts.len() >= 2 {
                        let bbox = bbox_of(&pts);
                        roads.push(GeoRoad {
                            road_class: 7, // ferry / train shuttle
                            flags: u8::from(fc.is_train),
                            width_dm: 20,
                            pts,
                            bbox,
                        });
                    }
                }
            }
        }
    }

    // Load POIs (prefer assets/map-pois.json for iconKey, fallback to nav/places.json)
    let mut pois = Vec::new();
    let pois_path = {
        let p1 = cfg.dataset_dir.join("assets").join("map-pois.json");
        let p2 = cfg.dataset_dir.join("nav").join("places.json");
        if p1.is_file() {
            Some(p1)
        } else if p2.is_file() {
            Some(p2)
        } else {
            None
        }
    };
    if let Some(p) = pois_path {
        let raw = fs::read_to_string(&p)?;
        let items: Vec<RawMapPoi> = serde_json::from_str(&raw)
            .map_err(|e| CoreError::Protocol(format!("invalid pois json {}: {e}", p.display())))?;
        pois.reserve(items.len());
        for it in items {
            let (lng, lat) = game_to_lng_lat(it.x, it.z, ds);
            if !lng.is_finite() || !lat.is_finite() {
                continue;
            }
            min_lng = min_lng.min(lng);
            min_lat = min_lat.min(lat);
            max_lng = max_lng.max(lng);
            max_lat = max_lat.max(lat);
            pois.push(GeoPoi {
                kind: it.kind,
                lng: lng as f32,
                lat: lat as f32,
                scs_x: it.x as f32,
                scs_y: it.y_alt as f32,
                scs_z: it.z as f32,
                name_ja: it.name_ja,
                name_en: it.name_en,
                country: it.country,
                icon: it.icon_key.unwrap_or_default(),
            });
        }
    }

    // Load extracted real traffic controls (signals, speed cameras, STOP, yield, railway, speed limits)
    let mut traffic_controls = Vec::new();
    let tc_path = cfg.dataset_dir.join("assets").join("traffic-controls.json");
    if tc_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&tc_path) {
            if let Ok(items) = serde_json::from_str::<Vec<RawTrafficControl>>(&raw) {
                traffic_controls.reserve(items.len());
                for it in items {
                    let (lng, lat) = game_to_lng_lat(it.pos[0] as f64, it.pos[2] as f64, ds);
                    if !lng.is_finite() || !lat.is_finite() {
                        continue;
                    }
                    traffic_controls.push(GeoTrafficControl {
                        lng: lng as f32,
                        lat: lat as f32,
                        bearing_deg: it.bearing_deg,
                        kind: it.kind,
                        value: it.value,
                        is_fake: it.is_fake,
                        icon: it.icon_key.unwrap_or_default(),
                    });
                }
            }
        }
    }

    // Load optional WGS84 boundaries.e2d (Natural Earth landmass + borders)
    let mut boundaries = Vec::new();
    if let Some(bp) = &cfg.boundaries_e2d {
        if bp.is_file() {
            let bytes = fs::read(bp)?;
            let tile = decode_e2d(&bytes)?;
            for pl in tile.polys {
                if pl.points.len() < 3 {
                    continue;
                }
                let bbox = bbox_of(&pl.points);
                boundaries.push(GeoBoundary {
                    is_poly: true,
                    kind: "coast",
                    pts: pl.points,
                    bbox,
                });
            }
            for rd in tile.roads {
                if rd.points.len() < 2 {
                    continue;
                }
                let bbox = bbox_of(&rd.points);
                boundaries.push(GeoBoundary {
                    is_poly: false,
                    kind: "country",
                    pts: rd.points,
                    bbox,
                });
            }
        }
    }

    if !min_lng.is_finite() {
        min_lng = -10.0;
        min_lat = 35.0;
        max_lng = 30.0;
        max_lat = 65.0;
    }
    let bounds = [
        min_lng.clamp(-180.0, 180.0),
        min_lat.clamp(-85.0, 85.0),
        max_lng.clamp(-180.0, 180.0),
        max_lat.clamp(-85.0, 85.0),
    ];

    Ok((roads, polys, pois, traffic_controls, boundaries, bounds))
}

// ---------------------------------------------------------------------------
// PMTiles v3 Directory & Archive Writer
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct DirEntry {
    tile_id: u64,
    offset: u64,
    length: u32,
    run_length: u32,
}

fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn gzip_bytes(input: &[u8], level: Compression) -> Result<Vec<u8>, CoreError> {
    let mut enc = GzEncoder::new(Vec::new(), level);
    enc.write_all(input)?;
    Ok(enc.finish()?)
}

fn serialize_directory(entries: &[DirEntry]) -> Vec<u8> {
    let mut out = Vec::with_capacity(entries.len() * 6 + 8);
    write_varint(&mut out, entries.len() as u64);

    let mut last_id = 0u64;
    for e in entries {
        write_varint(&mut out, e.tile_id - last_id);
        last_id = e.tile_id;
    }
    for e in entries {
        write_varint(&mut out, e.run_length as u64);
    }
    for e in entries {
        write_varint(&mut out, e.length as u64);
    }
    for i in 0..entries.len() {
        if i > 0 && entries[i].offset == entries[i - 1].offset + entries[i - 1].length as u64 {
            write_varint(&mut out, 0);
        } else {
            write_varint(&mut out, entries[i].offset + 1);
        }
    }
    out
}

fn build_directories(entries: &[DirEntry]) -> Result<(Vec<u8>, Vec<u8>), CoreError> {
    let root_raw = serialize_directory(entries);
    let root_gz = gzip_bytes(&root_raw, Compression::default())?;
    if root_gz.len() <= MAX_ROOT_DIR_GZ_BYTES || entries.len() < 16 {
        return Ok((root_gz, Vec::new()));
    }

    // Split into leaf directories so root dir stays < 16KB
    let mut leaf_size = (entries.len() / 64).max(512);
    loop {
        let mut leaf_bytes = Vec::new();
        let mut root_entries = Vec::new();
        for chunk in entries.chunks(leaf_size) {
            let enc = gzip_bytes(&serialize_directory(chunk), Compression::default())?;
            root_entries.push(DirEntry {
                tile_id: chunk[0].tile_id,
                offset: leaf_bytes.len() as u64,
                length: enc.len() as u32,
                run_length: 0,
            });
            leaf_bytes.extend_from_slice(&enc);
        }
        let candidate_root = gzip_bytes(&serialize_directory(&root_entries), Compression::default())?;
        if candidate_root.len() <= MAX_ROOT_DIR_GZ_BYTES || leaf_size >= entries.len() {
            return Ok((candidate_root, leaf_bytes));
        }
        leaf_size = (leaf_size * 3) / 2;
    }
}

fn encode_tile_mvt(
    z: u8,
    tx: u32,
    ty: u32,
    roads: &[&GeoRoad],
    polys: &[&GeoPoly],
    pois: &[&GeoPoi],
    tcs: &[&GeoTrafficControl],
    boundaries: &[&GeoBoundary],
) -> Option<Vec<u8>> {
    let n = (1u32 << z) as f64;
    let ext = MVT_EXTENT as f64;
    let buf = MVT_BUFFER as f64;

    let to_tile = |lng: f64, lat: f64| -> (f64, f64) {
        let wx = lng_to_world_x(lng, n);
        let wy = lat_to_world_y(lat, n);
        ((wx - tx as f64) * ext, (wy - ty as f64) * ext)
    };

    let simplify_eps = if z <= 4 {
        2.0
    } else if z <= 6 {
        1.2
    } else if z <= 8 {
        0.7
    } else {
        0.35
    };

    let mut b_layer = MvtLayerBuilder::new("boundaries");
    for b in boundaries {
        let raw: Vec<(f64, f64)> = b.pts.iter().map(|p| to_tile(p[0] as f64, p[1] as f64)).collect();
        if b.is_poly {
            let simp = rdp_tile_pts(&raw, simplify_eps);
            let clipped = clip_polygon_to_rect(&simp, -buf, -buf, ext + buf, ext + buf);
            if clipped.len() >= 3 {
                b_layer.add_polygon(&clipped, vec![("kind", PropVal::Str(b.kind.to_string()))]);
            }
        } else {
            let simp = rdp_tile_pts(&raw, simplify_eps);
            for chain in clip_polyline_to_rect(&simp, -buf, -buf, ext + buf, ext + buf) {
                b_layer.add_linestring(&chain, vec![("kind", PropVal::Str(b.kind.to_string()))]);
            }
        }
    }

    let mut a_layer = MvtLayerBuilder::new("areas");
    if z >= 5 {
        for pl in polys {
            if z < 8 && pl.kind == 2 {
                continue; // skip building footprints below z8
            }
            let raw: Vec<(f64, f64)> = pl.pts.iter().map(|p| to_tile(p[0] as f64, p[1] as f64)).collect();
            let simp = rdp_tile_pts(&raw, simplify_eps);
            let clipped = clip_polygon_to_rect(&simp, -buf, -buf, ext + buf, ext + buf);
            if clipped.len() >= 3 {
                a_layer.add_polygon(&clipped, vec![("kind", PropVal::Uint(pl.kind as u64))]);
            }
        }
    }

    let mut r_layer = MvtLayerBuilder::new("roads");
    for rd in roads {
        let keep = if z <= 4 {
            rd.road_class <= 1 || rd.road_class == 6 || rd.road_class == 7
        } else if z <= 7 {
            rd.road_class <= 2 || rd.road_class == 6 || rd.road_class == 7
        } else {
            true
        };
        if !keep {
            continue;
        }
        let raw: Vec<(f64, f64)> = rd.pts.iter().map(|p| to_tile(p[0] as f64, p[1] as f64)).collect();
        let simp = rdp_tile_pts(&raw, simplify_eps);
        for chain in clip_polyline_to_rect(&simp, -buf, -buf, ext + buf, ext + buf) {
            r_layer.add_linestring(
                &chain,
                vec![
                    ("cls", PropVal::Uint(rd.road_class as u64)),
                    ("flags", PropVal::Uint(rd.flags as u64)),
                    ("width", PropVal::Uint(rd.width_dm as u64)),
                ],
            );
        }
    }

    let mut p_layer = MvtLayerBuilder::new("pois");
    let mut seen_low_zoom_shields: std::collections::HashSet<(String, i32, i32)> =
        std::collections::HashSet::new();
    for poi in pois {
        let keep = if z <= 4 {
            poi.kind == 0
        } else if z <= 6 {
            matches!(poi.kind, 0 | 7 | 9 | 13)
        } else if z == 7 {
            matches!(poi.kind, 0 | 7 | 9 | 13 | 14 | 15)
        } else {
            true
        };
        if !keep {
            continue;
        }
        if z <= 6 && poi.kind == 9 && !poi.icon.is_empty() {
            let cell = ((poi.scs_x / 20_000.0).floor() as i32, (poi.scs_z / 20_000.0).floor() as i32);
            if !seen_low_zoom_shields.insert((poi.icon.clone(), cell.0, cell.1)) {
                continue;
            }
        }
        let (fx, fy) = to_tile(poi.lng as f64, poi.lat as f64);
        let mut props = vec![
            ("kind", PropVal::Uint(poi.kind as u64)),
            ("name_ja", PropVal::Str(poi.name_ja.clone())),
            ("name_en", PropVal::Str(poi.name_en.clone())),
            ("scs_x", PropVal::Int(poi.scs_x.round() as i64)),
            ("scs_y", PropVal::Int(poi.scs_y.round() as i64)),
            ("scs_z", PropVal::Int(poi.scs_z.round() as i64)),
        ];
        if !poi.country.is_empty() {
            props.push(("country", PropVal::Str(poi.country.clone())));
        }
        if !poi.icon.is_empty() {
            props.push(("icon", PropVal::Str(poi.icon.clone())));
        }
        p_layer.add_point(fx.round() as i32, fy.round() as i32, props);
    }

    let mut tc_layer = MvtLayerBuilder::new("traffic_controls");
    if z >= 9 {
        for tc in tcs {
            let (fx, fy) = to_tile(tc.lng as f64, tc.lat as f64);
            let mut props = vec![
                ("kind", PropVal::Str(tc.kind.clone())),
                ("value", PropVal::Uint(tc.value as u64)),
                ("bearing", PropVal::Uint((tc.bearing_deg.rem_euclid(360.0)).round() as u64)),
                ("is_fake", PropVal::Uint(u64::from(tc.is_fake))),
            ];
            if !tc.icon.is_empty() {
                props.push(("icon", PropVal::Str(tc.icon.clone())));
            }
            tc_layer.add_point(fx.round() as i32, fy.round() as i32, props);
        }
    }

    if b_layer.features.is_empty()
        && a_layer.features.is_empty()
        && r_layer.features.is_empty()
        && p_layer.features.is_empty()
        && tc_layer.features.is_empty()
    {
        return None;
    }

    let mut tile_pb = PbBuf::default();
    b_layer.encode(&mut tile_pb);
    a_layer.encode(&mut tile_pb);
    r_layer.encode(&mut tile_pb);
    p_layer.encode(&mut tile_pb);
    tc_layer.encode(&mut tile_pb);
    if tile_pb.data.is_empty() {
        None
    } else {
        Some(tile_pb.data)
    }
}

pub fn build_pmtiles(cfg: &PmtilesBuildConfig) -> Result<PmtilesBuildSummary, CoreError> {
    let (roads, polys, pois, traffic_controls, boundaries, bounds) = load_dataset_vectors(cfg)?;
    let min_z = cfg.min_zoom.min(cfg.max_zoom);
    let max_z = cfg.max_zoom.max(min_z);

    // Collect candidate (z, tx, ty) tile indices with spatial bucketing per zoom
    let mut built_tiles: Vec<(u64, Vec<u8>)> = Vec::new();
    for z in min_z..=max_z {
        let n = 1u32 << z;
        let nf = n as f64;
        let margin_tiles = (MVT_BUFFER as f64 / MVT_EXTENT as f64) + 0.01;

        let mut road_bins: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
        for (idx, r) in roads.iter().enumerate() {
            let keep = if z <= 4 {
                r.road_class <= 1 || r.road_class == 6 || r.road_class == 7
            } else if z <= 7 {
                r.road_class <= 2 || r.road_class == 6 || r.road_class == 7
            } else {
                true
            };
            if !keep {
                continue;
            }
            let x0 = (lng_to_world_x(r.bbox[0] as f64, nf) - margin_tiles).floor().max(0.0) as u32;
            let x1 = (lng_to_world_x(r.bbox[2] as f64, nf) + margin_tiles).floor().min(nf - 1.0) as u32;
            let y0 = (lat_to_world_y(r.bbox[3] as f64, nf) - margin_tiles).floor().max(0.0) as u32;
            let y1 = (lat_to_world_y(r.bbox[1] as f64, nf) + margin_tiles).floor().min(nf - 1.0) as u32;
            for ty in y0..=y1 {
                for tx in x0..=x1 {
                    road_bins.entry((tx, ty)).or_default().push(idx);
                }
            }
        }

        let mut poly_bins: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
        if z >= 5 {
            for (idx, pl) in polys.iter().enumerate() {
                if z < 8 && pl.kind == 2 {
                    continue;
                }
                let x0 = (lng_to_world_x(pl.bbox[0] as f64, nf) - margin_tiles).floor().max(0.0) as u32;
                let x1 = (lng_to_world_x(pl.bbox[2] as f64, nf) + margin_tiles).floor().min(nf - 1.0) as u32;
                let y0 = (lat_to_world_y(pl.bbox[3] as f64, nf) - margin_tiles).floor().max(0.0) as u32;
                let y1 = (lat_to_world_y(pl.bbox[1] as f64, nf) + margin_tiles).floor().min(nf - 1.0) as u32;
                // Guard against malformed continent-sized polygon blowing up tile count
                if (x1 - x0 + 1) * (y1 - y0 + 1) > 400 {
                    continue;
                }
                for ty in y0..=y1 {
                    for tx in x0..=x1 {
                        poly_bins.entry((tx, ty)).or_default().push(idx);
                    }
                }
            }
        }

        let mut poi_bins: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
        for (idx, poi) in pois.iter().enumerate() {
            let keep = if z <= 4 {
                poi.kind == 0
            } else if z <= 6 {
                matches!(poi.kind, 0 | 7 | 9 | 13)
            } else if z == 7 {
                matches!(poi.kind, 0 | 7 | 9 | 13 | 14 | 15)
            } else {
                true
            };
            if !keep {
                continue;
            }
            let wx = lng_to_world_x(poi.lng as f64, nf);
            let wy = lat_to_world_y(poi.lat as f64, nf);
            if wx < 0.0 || wy < 0.0 || wx >= nf || wy >= nf {
                continue;
            }
            poi_bins.entry((wx.floor() as u32, wy.floor() as u32)).or_default().push(idx);
        }

        let mut tc_bins: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
        if z >= 9 {
            for (idx, tc) in traffic_controls.iter().enumerate() {
                let wx = lng_to_world_x(tc.lng as f64, nf);
                let wy = lat_to_world_y(tc.lat as f64, nf);
                if wx < 0.0 || wy < 0.0 || wx >= nf || wy >= nf {
                    continue;
                }
                tc_bins.entry((wx.floor() as u32, wy.floor() as u32)).or_default().push(idx);
            }
        }

        // Only emit tiles covering the dataset bounds (+ small padding)
        let b_x0 = (lng_to_world_x(bounds[0], nf) - 1.0).floor().max(0.0) as u32;
        let b_x1 = (lng_to_world_x(bounds[2], nf) + 1.0).floor().min(nf - 1.0) as u32;
        let b_y0 = (lat_to_world_y(bounds[3], nf) - 1.0).floor().max(0.0) as u32;
        let b_y1 = (lat_to_world_y(bounds[1], nf) + 1.0).floor().min(nf - 1.0) as u32;

        let mut coords: std::collections::BTreeSet<(u32, u32)> = std::collections::BTreeSet::new();
        for &k in road_bins.keys() {
            coords.insert(k);
        }
        for &k in poly_bins.keys() {
            coords.insert(k);
        }
        for &k in poi_bins.keys() {
            coords.insert(k);
        }
        for &k in tc_bins.keys() {
            coords.insert(k);
        }
        if !boundaries.is_empty() {
            // Include boundary tiles inside dataset viewport at lower zooms
            if z <= 7 {
                for ty in b_y0..=b_y1 {
                    for tx in b_x0..=b_x1 {
                        coords.insert((tx, ty));
                    }
                }
            }
        }

        let coord_vec: Vec<(u32, u32)> = coords.into_iter().collect();
        let zoom_tiles: Vec<(u64, Vec<u8>)> = coord_vec
            .par_iter()
            .filter_map(|&(tx, ty)| {
                let wx0 = tx as f64 - margin_tiles;
                let wx1 = tx as f64 + 1.0 + margin_tiles;
                let wy0 = ty as f64 - margin_tiles;
                let wy1 = ty as f64 + 1.0 + margin_tiles;
                let tile_bbox = [
                    world_x_to_lng(wx0.max(0.0), nf) as f32,
                    world_y_to_lat(wy1.min(nf), nf) as f32,
                    world_x_to_lng(wx1.min(nf), nf) as f32,
                    world_y_to_lat(wy0.max(0.0), nf) as f32,
                ];

                let r_refs: Vec<&GeoRoad> = road_bins
                    .get(&(tx, ty))
                    .map(|v| v.iter().map(|&i| &roads[i]).collect())
                    .unwrap_or_default();
                let pl_refs: Vec<&GeoPoly> = poly_bins
                    .get(&(tx, ty))
                    .map(|v| v.iter().map(|&i| &polys[i]).collect())
                    .unwrap_or_default();
                let p_refs: Vec<&GeoPoi> = poi_bins
                    .get(&(tx, ty))
                    .map(|v| v.iter().map(|&i| &pois[i]).collect())
                    .unwrap_or_default();
                let tc_refs: Vec<&GeoTrafficControl> = tc_bins
                    .get(&(tx, ty))
                    .map(|v| v.iter().map(|&i| &traffic_controls[i]).collect())
                    .unwrap_or_default();
                let bd_refs: Vec<&GeoBoundary> = boundaries
                    .iter()
                    .filter(|b| bbox_intersects(b.bbox, tile_bbox))
                    .collect();

                let raw = encode_tile_mvt(z, tx, ty, &r_refs, &pl_refs, &p_refs, &tc_refs, &bd_refs)?;
                let gz = gzip_bytes(&raw, Compression::fast()).ok()?;
                Some((zxy_to_tile_id(z, tx, ty), gz))
            })
            .collect();

        built_tiles.extend(zoom_tiles);
    }

    built_tiles.sort_by_key(|(id, _)| *id);

    // Deduplicate identical tile payloads by SHA-256
    let mut tile_data = Vec::<u8>::new();
    let mut hash_to_span: HashMap<[u8; 32], (u64, u32)> = HashMap::new();
    let mut entries: Vec<DirEntry> = Vec::with_capacity(built_tiles.len());

    for (tile_id, gz) in &built_tiles {
        let mut h = Sha256::new();
        h.update(gz);
        let digest: [u8; 32] = h.finalize().into();

        let (offset, length) = if let Some(&span) = hash_to_span.get(&digest) {
            span
        } else {
            let off = tile_data.len() as u64;
            let len = gz.len() as u32;
            tile_data.extend_from_slice(gz);
            hash_to_span.insert(digest, (off, len));
            (off, len)
        };

        if let Some(last) = entries.last_mut() {
            if last.offset == offset && last.length == length && last.tile_id + last.run_length as u64 == *tile_id {
                last.run_length += 1;
                continue;
            }
        }
        entries.push(DirEntry {
            tile_id: *tile_id,
            offset,
            length,
            run_length: 1,
        });
    }

    let (root_gz, leaf_bytes) = build_directories(&entries)?;
    let metadata_json = serde_json::json!({
        "name": format!("ENJOY Map {}", cfg.dataset.to_uppercase()),
        "format": "pbf",
        "type": "baselayer",
        "version": "1",
        "vector_layers": [
            { "id": "boundaries", "fields": { "kind": "String" } },
            { "id": "areas", "fields": { "kind": "Number" } },
            { "id": "roads", "fields": { "cls": "Number", "flags": "Number", "width": "Number" } },
            { "id": "pois", "fields": { "kind": "Number", "name_ja": "String", "name_en": "String", "country": "String", "icon": "String", "scs_x": "Number", "scs_y": "Number", "scs_z": "Number" } }
        ]
    });
    let metadata_gz = gzip_bytes(metadata_json.to_string().as_bytes(), Compression::default())?;

    let root_off = PMTILES_HEADER_SIZE as u64;
    let root_len = root_gz.len() as u64;
    let meta_off = root_off + root_len;
    let meta_len = metadata_gz.len() as u64;
    let leaf_off = meta_off + meta_len;
    let leaf_len = leaf_bytes.len() as u64;
    let data_off = leaf_off + leaf_len;
    let data_len = tile_data.len() as u64;

    let mut header = [0u8; PMTILES_HEADER_SIZE];
    header[0..7].copy_from_slice(b"PMTiles");
    header[7] = 3; // spec version 3
    header[8..16].copy_from_slice(&root_off.to_le_bytes());
    header[16..24].copy_from_slice(&root_len.to_le_bytes());
    header[24..32].copy_from_slice(&meta_off.to_le_bytes());
    header[32..40].copy_from_slice(&meta_len.to_le_bytes());
    header[40..48].copy_from_slice(&leaf_off.to_le_bytes());
    header[48..56].copy_from_slice(&leaf_len.to_le_bytes());
    header[56..64].copy_from_slice(&data_off.to_le_bytes());
    header[64..72].copy_from_slice(&data_len.to_le_bytes());
    header[72..80].copy_from_slice(&(built_tiles.len() as u64).to_le_bytes());
    header[80..88].copy_from_slice(&(entries.len() as u64).to_le_bytes());
    header[88..96].copy_from_slice(&(hash_to_span.len() as u64).to_le_bytes());
    header[96] = 1; // clustered
    header[97] = 2; // internal_compression = gzip
    header[98] = 2; // tile_compression = gzip
    header[99] = 1; // tile_type = MVT
    header[100] = min_z;
    header[101] = max_z;
    let min_lon_e7 = (bounds[0] * 1e7).round() as i32;
    let min_lat_e7 = (bounds[1] * 1e7).round() as i32;
    let max_lon_e7 = (bounds[2] * 1e7).round() as i32;
    let max_lat_e7 = (bounds[3] * 1e7).round() as i32;
    let center_lon_e7 = (((bounds[0] + bounds[2]) * 0.5) * 1e7).round() as i32;
    let center_lat_e7 = (((bounds[1] + bounds[3]) * 0.5) * 1e7).round() as i32;
    header[102..106].copy_from_slice(&min_lon_e7.to_le_bytes());
    header[106..110].copy_from_slice(&min_lat_e7.to_le_bytes());
    header[110..114].copy_from_slice(&max_lon_e7.to_le_bytes());
    header[114..118].copy_from_slice(&max_lat_e7.to_le_bytes());
    header[118] = ((min_z + max_z) / 2).clamp(min_z, max_z);
    header[119..123].copy_from_slice(&center_lon_e7.to_le_bytes());
    header[123..127].copy_from_slice(&center_lat_e7.to_le_bytes());

    if let Some(parent) = cfg.out_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = cfg.out_path.with_extension("pmtiles.tmp");
    {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(&header)?;
        f.write_all(&root_gz)?;
        f.write_all(&metadata_gz)?;
        if !leaf_bytes.is_empty() {
            f.write_all(&leaf_bytes)?;
        }
        f.write_all(&tile_data)?;
        f.flush()?;
    }
    fs::rename(&tmp_path, &cfg.out_path)?;

    let total_bytes = header.len() as u64 + root_len + meta_len + leaf_len + data_len;
    Ok(PmtilesBuildSummary {
        dataset: cfg.dataset.clone(),
        out_path: cfg.out_path.clone(),
        min_zoom: min_z,
        max_zoom: max_z,
        tiles_written: built_tiles.len(),
        unique_tiles: hash_to_span.len(),
        bytes: total_bytes,
        roads_loaded: roads.len(),
        polys_loaded: polys.len(),
        pois_loaded: pois.len(),
        boundaries_loaded: boundaries.len(),
    })
}

#[derive(Debug, Clone)]
pub struct DemPmtilesBuildConfig {
    pub dataset: String,
    pub dataset_dir: PathBuf,
    pub out_path: PathBuf,
    pub min_zoom: u8,
    pub max_zoom: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DemPmtilesBuildSummary {
    pub dataset: String,
    pub out_path: PathBuf,
    pub min_zoom: u8,
    pub max_zoom: u8,
    pub sectors_loaded: usize,
    pub tiles_written: usize,
    pub unique_tiles: usize,
    pub bytes: u64,
}

struct DemSectorGrid {
    sx: i32,
    sz: i32,
    grid_size: usize,
    heights: Vec<f32>,
}

fn write_pmtiles_archive(
    out_path: &Path,
    built_tiles: &mut Vec<(u64, Vec<u8>)>,
    bounds: [f64; 4],
    min_z: u8,
    max_z: u8,
    tile_compression: u8, // 1 = none, 2 = gzip
    tile_type: u8,        // 1 = MVT, 2 = PNG
    metadata_json: serde_json::Value,
) -> Result<(usize, u64), CoreError> {
    built_tiles.sort_by_key(|(id, _)| *id);

    let mut tile_data = Vec::<u8>::new();
    let mut hash_to_span: HashMap<[u8; 32], (u64, u32)> = HashMap::new();
    let mut entries: Vec<DirEntry> = Vec::with_capacity(built_tiles.len());

    for (tile_id, payload) in built_tiles.iter() {
        let mut h = Sha256::new();
        h.update(payload);
        let digest: [u8; 32] = h.finalize().into();

        let (offset, length) = if let Some(&span) = hash_to_span.get(&digest) {
            span
        } else {
            let off = tile_data.len() as u64;
            let len = payload.len() as u32;
            tile_data.extend_from_slice(payload);
            hash_to_span.insert(digest, (off, len));
            (off, len)
        };

        if let Some(last) = entries.last_mut() {
            if last.offset == offset
                && last.length == length
                && last.tile_id + last.run_length as u64 == *tile_id
            {
                last.run_length += 1;
                continue;
            }
        }
        entries.push(DirEntry {
            tile_id: *tile_id,
            offset,
            length,
            run_length: 1,
        });
    }

    let (root_gz, leaf_bytes) = build_directories(&entries)?;
    let metadata_gz = gzip_bytes(metadata_json.to_string().as_bytes(), Compression::default())?;

    let root_off = PMTILES_HEADER_SIZE as u64;
    let root_len = root_gz.len() as u64;
    let meta_off = root_off + root_len;
    let meta_len = metadata_gz.len() as u64;
    let leaf_off = meta_off + meta_len;
    let leaf_len = leaf_bytes.len() as u64;
    let data_off = leaf_off + leaf_len;
    let data_len = tile_data.len() as u64;

    let mut header = [0u8; PMTILES_HEADER_SIZE];
    header[0..7].copy_from_slice(b"PMTiles");
    header[7] = 3;
    header[8..16].copy_from_slice(&root_off.to_le_bytes());
    header[16..24].copy_from_slice(&root_len.to_le_bytes());
    header[24..32].copy_from_slice(&meta_off.to_le_bytes());
    header[32..40].copy_from_slice(&meta_len.to_le_bytes());
    header[40..48].copy_from_slice(&leaf_off.to_le_bytes());
    header[48..56].copy_from_slice(&leaf_len.to_le_bytes());
    header[56..64].copy_from_slice(&data_off.to_le_bytes());
    header[64..72].copy_from_slice(&data_len.to_le_bytes());
    header[72..80].copy_from_slice(&(built_tiles.len() as u64).to_le_bytes());
    header[80..88].copy_from_slice(&(entries.len() as u64).to_le_bytes());
    header[88..96].copy_from_slice(&(hash_to_span.len() as u64).to_le_bytes());
    header[96] = 1;
    header[97] = 2;
    header[98] = tile_compression;
    header[99] = tile_type;
    header[100] = min_z;
    header[101] = max_z;
    header[102..106].copy_from_slice(&((bounds[0] * 1e7).round() as i32).to_le_bytes());
    header[106..110].copy_from_slice(&((bounds[1] * 1e7).round() as i32).to_le_bytes());
    header[110..114].copy_from_slice(&((bounds[2] * 1e7).round() as i32).to_le_bytes());
    header[114..118].copy_from_slice(&((bounds[3] * 1e7).round() as i32).to_le_bytes());
    header[118] = ((min_z + max_z) / 2).clamp(min_z, max_z);
    header[119..123]
        .copy_from_slice(&((((bounds[0] + bounds[2]) * 0.5) * 1e7).round() as i32).to_le_bytes());
    header[123..127]
        .copy_from_slice(&((((bounds[1] + bounds[3]) * 0.5) * 1e7).round() as i32).to_le_bytes());

    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = out_path.with_extension("pmtiles.tmp");
    {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(&header)?;
        f.write_all(&root_gz)?;
        f.write_all(&metadata_gz)?;
        if !leaf_bytes.is_empty() {
            f.write_all(&leaf_bytes)?;
        }
        f.write_all(&tile_data)?;
        f.flush()?;
    }
    fs::rename(&tmp_path, out_path)?;
    let total_bytes = header.len() as u64 + root_len + meta_len + leaf_len + data_len;
    Ok((hash_to_span.len(), total_bytes))
}

#[inline]
fn encode_terrarium_rgb(elev_m: f32) -> [u8; 3] {
    let clamped = elev_m.clamp(-32768.0, 32767.0) + 32768.0;
    let r = (clamped / 256.0).floor().clamp(0.0, 255.0) as u8;
    let g = (clamped.floor() % 256.0).clamp(0.0, 255.0) as u8;
    let b = ((clamped - clamped.floor()) * 256.0).floor().clamp(0.0, 255.0) as u8;
    [r, g, b]
}

/// Generates Terrarium RGB `raster-dem` PMTiles v3 from real `chunks/lod0/sec_*.ejc` 129x129 height grids.
pub fn build_dem_pmtiles(cfg: &DemPmtilesBuildConfig) -> Result<DemPmtilesBuildSummary, CoreError> {
    let lod0_dir = cfg.dataset_dir.join("chunks").join("lod0");
    if !lod0_dir.is_dir() {
        return Err(CoreError::InvalidInput(format!(
            "missing chunks/lod0 directory in {}",
            cfg.dataset_dir.display()
        )));
    }
    let mut ejc_paths = Vec::new();
    for entry in fs::read_dir(&lod0_dir)? {
        let p = entry?.path();
        if p.extension().and_then(|s| s.to_str()) == Some("ejc") {
            ejc_paths.push(p);
        }
    }
    ejc_paths.sort();

    let sectors: Vec<DemSectorGrid> = ejc_paths
        .par_iter()
        .filter_map(|p| {
            let bytes = fs::read(p).ok()?;
            let chunk = decode_ejc(&bytes).ok()?;
            let gs = chunk.terrain.grid_size as usize;
            if gs < 2 || chunk.terrain.heights.len() < gs * gs {
                return None;
            }
            Some(DemSectorGrid {
                sx: chunk.sector_x,
                sz: chunk.sector_z,
                grid_size: gs,
                heights: chunk.terrain.heights,
            })
        })
        .collect();

    if sectors.is_empty() {
        return Err(CoreError::InvalidInput(
            "no valid LOD0 .ejc elevation grids found".into(),
        ));
    }

    let base_ds = base_game_of(&cfg.dataset);
    let mut sector_map: HashMap<(i32, i32), usize> = HashMap::with_capacity(sectors.len());
    let mut min_lng = f64::INFINITY;
    let mut min_lat = f64::INFINITY;
    let mut max_lng = f64::NEG_INFINITY;
    let mut max_lat = f64::NEG_INFINITY;
    for (i, sec) in sectors.iter().enumerate() {
        sector_map.insert((sec.sx, sec.sz), i);
        let x0 = sec.sx as f64 * 4000.0;
        let x1 = (sec.sx + 1) as f64 * 4000.0;
        let z0 = sec.sz as f64 * 4000.0;
        let z1 = (sec.sz + 1) as f64 * 4000.0;
        for (gx, gz) in [(x0, z0), (x1, z0), (x1, z1), (x0, z1)] {
            let (lng, lat) = game_to_lng_lat(gx, gz, base_ds);
            if lng.is_finite() && lat.is_finite() {
                min_lng = min_lng.min(lng);
                max_lng = max_lng.max(lng);
                min_lat = min_lat.min(lat);
                max_lat = max_lat.max(lat);
            }
        }
    }
    let bounds = [
        min_lng.clamp(-180.0, 180.0),
        min_lat.clamp(-85.0, 85.0),
        max_lng.clamp(-180.0, 180.0),
        max_lat.clamp(-85.0, 85.0),
    ];

    let sample_elev = |gx: f64, gz: f64| -> Option<f32> {
        let sx = (gx / 4000.0).floor() as i32;
        let sz = (gz / 4000.0).floor() as i32;
        let &idx = sector_map.get(&(sx, sz))?;
        let sec = &sectors[idx];
        let u = ((gx - sx as f64 * 4000.0) / 4000.0).clamp(0.0, 1.0);
        let v = ((gz - sz as f64 * 4000.0) / 4000.0).clamp(0.0, 1.0);
        let max_i = (sec.grid_size - 1) as f64;
        let fx = u * max_i;
        let fz = v * max_i;
        let ix = fx.floor() as usize;
        let iz = fz.floor() as usize;
        let ix1 = (ix + 1).min(sec.grid_size - 1);
        let iz1 = (iz + 1).min(sec.grid_size - 1);
        let tx = (fx - ix as f64) as f32;
        let tz = (fz - iz as f64) as f32;
        let gs = sec.grid_size;
        let h00 = sec.heights[iz * gs + ix];
        let h10 = sec.heights[iz * gs + ix1];
        let h01 = sec.heights[iz1 * gs + ix];
        let h11 = sec.heights[iz1 * gs + ix1];
        let h0 = h00 + (h10 - h00) * tx;
        let h1 = h01 + (h11 - h01) * tx;
        let h = h0 + (h1 - h0) * tz;
        if h.is_finite() { Some(h) } else { None }
    };

    let min_z = cfg.min_zoom.min(cfg.max_zoom);
    let max_z = cfg.max_zoom.max(min_z);
    let tile_px = 256u32;
    let mut built_tiles: Vec<(u64, Vec<u8>)> = Vec::new();

    for z in min_z..=max_z {
        let nf = (1u32 << z) as f64;
        let mut active_tiles: std::collections::BTreeSet<(u32, u32)> =
            std::collections::BTreeSet::new();
        for sec in &sectors {
            let x0 = sec.sx as f64 * 4000.0;
            let x1 = (sec.sx + 1) as f64 * 4000.0;
            let z0 = sec.sz as f64 * 4000.0;
            let z1 = (sec.sz + 1) as f64 * 4000.0;
            let mut s_min_lng = f64::INFINITY;
            let mut s_min_lat = f64::INFINITY;
            let mut s_max_lng = f64::NEG_INFINITY;
            let mut s_max_lat = f64::NEG_INFINITY;
            for (gx, gz) in [(x0, z0), (x1, z0), (x1, z1), (x0, z1)] {
                let (lng, lat) = game_to_lng_lat(gx, gz, base_ds);
                s_min_lng = s_min_lng.min(lng);
                s_max_lng = s_max_lng.max(lng);
                s_min_lat = s_min_lat.min(lat);
                s_max_lat = s_max_lat.max(lat);
            }
            let tx0 = lng_to_world_x(s_min_lng, nf).floor().clamp(0.0, nf - 1.0) as u32;
            let tx1 = lng_to_world_x(s_max_lng, nf).floor().clamp(0.0, nf - 1.0) as u32;
            let ty0 = lat_to_world_y(s_max_lat, nf).floor().clamp(0.0, nf - 1.0) as u32;
            let ty1 = lat_to_world_y(s_min_lat, nf).floor().clamp(0.0, nf - 1.0) as u32;
            for ty in ty0..=ty1 {
                for tx in tx0..=tx1 {
                    active_tiles.insert((tx, ty));
                }
            }
        }
        let coords: Vec<(u32, u32)> = active_tiles.into_iter().collect();
        let zoom_tiles: Vec<(u64, Vec<u8>)> = coords
            .par_iter()
            .filter_map(|&(tx, ty)| {
                let mut img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::new(tile_px, tile_px);
                let mut has_any = false;
                for py in 0..tile_px {
                    let wy = ty as f64 + (py as f64 + 0.5) / tile_px as f64;
                    let lat = world_y_to_lat(wy, nf);
                    for px in 0..tile_px {
                        let wx = tx as f64 + (px as f64 + 0.5) / tile_px as f64;
                        let lng = world_x_to_lng(wx, nf);
                        let (gx, gz) = lng_lat_to_game(lng, lat, base_ds);
                        if let Some(h) = sample_elev(gx, gz) {
                            has_any = true;
                            img.put_pixel(px, py, Rgb(encode_terrarium_rgb(h)));
                        } else {
                            // 0m sea level (128, 0, 0) in Terrarium RGB
                            img.put_pixel(px, py, Rgb([128, 0, 0]));
                        }
                    }
                }
                if !has_any {
                    return None;
                }
                let mut png_bytes = Vec::with_capacity(32 * 1024);
                let mut cursor = std::io::Cursor::new(&mut png_bytes);
                img.write_to(&mut cursor, image::ImageFormat::Png).ok()?;
                Some((zxy_to_tile_id(z, tx, ty), png_bytes))
            })
            .collect();
        built_tiles.extend(zoom_tiles);
    }

    let meta = serde_json::json!({
        "name": format!("ENJOY DEM {}", cfg.dataset.to_uppercase()),
        "format": "png",
        "type": "raster-dem",
        "encoding": "terrarium",
        "version": "1",
    });
    let (unique_tiles, bytes) =
        write_pmtiles_archive(&cfg.out_path, &mut built_tiles, bounds, min_z, max_z, 1, 2, meta)?;

    Ok(DemPmtilesBuildSummary {
        dataset: cfg.dataset.clone(),
        out_path: cfg.out_path.clone(),
        min_zoom: min_z,
        max_zoom: max_z,
        sectors_loaded: sectors.len(),
        tiles_written: built_tiles.len(),
        unique_tiles,
        bytes,
    })
}

#[derive(Debug, Clone)]
pub struct BoundariesPmtilesBuildConfig {
    pub geojson_path: PathBuf,
    pub out_path: PathBuf,
    pub min_zoom: u8,
    pub max_zoom: u8,
}

/// Builds a standalone global `boundaries.pmtiles` directly from Natural Earth 1:10m GeoJSON
/// with `_enjoy_kind` (`"land" | "lake" | "country"`).
pub fn build_boundaries_pmtiles(
    cfg: &BoundariesPmtilesBuildConfig,
) -> Result<(usize, u64), CoreError> {
    let raw = fs::read(&cfg.geojson_path)?;
    let val: serde_json::Value = serde_json::from_slice(&raw)
        .map_err(|e| CoreError::InvalidInput(format!("invalid geojson: {e}")))?;
    let mut items: Vec<GeoBoundary> = Vec::new();
    let push_poly = |ring: &serde_json::Value, kind: &'static str, out: &mut Vec<GeoBoundary>| {
        let Some(arr) = ring.as_array() else { return };
        let pts: Vec<[f32; 2]> = arr
            .iter()
            .filter_map(|p| {
                let c = p.as_array()?;
                let lng = c.first()?.as_f64()? as f32;
                let lat = c.get(1)?.as_f64()? as f32;
                if lng.is_finite() && lat.is_finite() { Some([lng, lat]) } else { None }
            })
            .collect();
        if pts.len() >= 3 {
            let bbox = bbox_of(&pts);
            out.push(GeoBoundary { is_poly: true, kind, pts, bbox });
        }
    };
    let push_line = |seq: &serde_json::Value, kind: &'static str, out: &mut Vec<GeoBoundary>| {
        let Some(arr) = seq.as_array() else { return };
        let pts: Vec<[f32; 2]> = arr
            .iter()
            .filter_map(|p| {
                let c = p.as_array()?;
                let lng = c.first()?.as_f64()? as f32;
                let lat = c.get(1)?.as_f64()? as f32;
                if lng.is_finite() && lat.is_finite() { Some([lng, lat]) } else { None }
            })
            .collect();
        if pts.len() >= 2 {
            let bbox = bbox_of(&pts);
            out.push(GeoBoundary { is_poly: false, kind, pts, bbox });
        }
    };
    if let Some(feats) = val.get("features").and_then(|v| v.as_array()) {
        for f in feats {
            let kind_str = f
                .get("properties")
                .and_then(|p| p.get("_enjoy_kind"))
                .and_then(|v| v.as_str())
                .unwrap_or("land");
            let kind: &'static str = match kind_str {
                "lake" => "lake",
                "country" => "country",
                _ => "land",
            };
            let Some(geom) = f.get("geometry") else { continue };
            let gt = geom.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let Some(coords) = geom.get("coordinates").and_then(|v| v.as_array()) else { continue };
            match gt {
                "Polygon" => {
                    if let Some(outer) = coords.first() {
                        push_poly(outer, kind, &mut items);
                    }
                }
                "MultiPolygon" => {
                    for poly in coords {
                        if let Some(outer) = poly.as_array().and_then(|a| a.first()) {
                            push_poly(outer, kind, &mut items);
                        }
                    }
                }
                "LineString" => push_line(&geom["coordinates"], kind, &mut items),
                "MultiLineString" => {
                    for line in coords {
                        push_line(line, kind, &mut items);
                    }
                }
                _ => {}
            }
        }
    }
    if items.is_empty() {
        return Err(CoreError::InvalidInput("no boundary geometries loaded".into()));
    }

    let min_z = cfg.min_zoom.min(cfg.max_zoom);
    let max_z = cfg.max_zoom.max(min_z);
    let mut built_tiles: Vec<(u64, Vec<u8>)> = Vec::new();
    let ext = MVT_EXTENT as f64;
    let buf = MVT_BUFFER as f64;

    for z in min_z..=max_z {
        let n = 1u32 << z;
        let nf = n as f64;
        let simp_eps = if z <= 2 { 3.0 } else if z <= 4 { 1.5 } else { 0.8 };
        let coords: Vec<(u32, u32)> = (0..n).flat_map(|y| (0..n).map(move |x| (x, y))).collect();
        let zoom_tiles: Vec<(u64, Vec<u8>)> = coords
            .par_iter()
            .filter_map(|&(tx, ty)| {
                let margin = (MVT_BUFFER as f64 / ext) + 0.01;
                let tbbox = [
                    world_x_to_lng((tx as f64 - margin).max(0.0), nf) as f32,
                    world_y_to_lat((ty as f64 + 1.0 + margin).min(nf), nf) as f32,
                    world_x_to_lng((tx as f64 + 1.0 + margin).min(nf), nf) as f32,
                    world_y_to_lat((ty as f64 - margin).max(0.0), nf) as f32,
                ];
                let mut land_layer = MvtLayerBuilder::new("land");
                let mut lake_layer = MvtLayerBuilder::new("lakes");
                let mut border_layer = MvtLayerBuilder::new("countries");
                let to_tile = |lng: f64, lat: f64| -> (f64, f64) {
                    (
                        (lng_to_world_x(lng, nf) - tx as f64) * ext,
                        (lat_to_world_y(lat, nf) - ty as f64) * ext,
                    )
                };
                for b in &items {
                    if !bbox_intersects(b.bbox, tbbox) {
                        continue;
                    }
                    let raw: Vec<(f64, f64)> = b.pts.iter().map(|p| to_tile(p[0] as f64, p[1] as f64)).collect();
                    let simp = rdp_tile_pts(&raw, simp_eps);
                    if b.is_poly {
                        let clipped = clip_polygon_to_rect(&simp, -buf, -buf, ext + buf, ext + buf);
                        if clipped.len() >= 3 {
                            if b.kind == "lake" {
                                lake_layer.add_polygon(&clipped, vec![]);
                            } else {
                                land_layer.add_polygon(&clipped, vec![]);
                            }
                        }
                    } else {
                        for chain in clip_polyline_to_rect(&simp, -buf, -buf, ext + buf, ext + buf) {
                            border_layer.add_linestring(&chain, vec![]);
                        }
                    }
                }
                if land_layer.features.is_empty()
                    && lake_layer.features.is_empty()
                    && border_layer.features.is_empty()
                {
                    return None;
                }
                let mut pb = PbBuf::default();
                land_layer.encode(&mut pb);
                lake_layer.encode(&mut pb);
                border_layer.encode(&mut pb);
                let gz = gzip_bytes(&pb.data, Compression::fast()).ok()?;
                Some((zxy_to_tile_id(z, tx, ty), gz))
            })
            .collect();
        built_tiles.extend(zoom_tiles);
    }

    let meta = serde_json::json!({
        "name": "Natural Earth 1:10m World Boundaries",
        "format": "pbf",
        "type": "baselayer",
        "version": "1",
        "vector_layers": [
            { "id": "land", "fields": {} },
            { "id": "lakes", "fields": {} },
            { "id": "countries", "fields": {} }
        ]
    });
    write_pmtiles_archive(
        &cfg.out_path,
        &mut built_tiles,
        [-180.0, -85.0, 180.0, 85.0],
        min_z,
        max_z,
        2,
        1,
        meta,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hilbert_tile_ids_are_bijective_for_z1_to_z4() {
        for z in 1..=4u8 {
            let n = 1u32 << z;
            let mut ids = Vec::with_capacity((n * n) as usize);
            let mut by_id = BTreeMap::new();
            for y in 0..n {
                for x in 0..n {
                    let id = zxy_to_tile_id(z, x, y);
                    ids.push(id);
                    assert!(by_id.insert(id, (x, y)).is_none(), "duplicate tile id at z={z} ({x},{y})");
                }
            }
            // Consecutive Hilbert tile IDs must be orthogonally adjacent (Manhattan dist = 1)
            let mut prev: Option<(u32, u32)> = None;
            for (_, (x, y)) in by_id {
                if let Some((px, py)) = prev {
                    let dist = px.abs_diff(x) + py.abs_diff(y);
                    assert_eq!(dist, 1, "Hilbert discontinuity at z={z}: ({px},{py}) -> ({x},{y})");
                }
                prev = Some((x, y));
            }
        }
    }

    #[test]
    fn mvt_and_pmtiles_header_round_trip() {
        let road = GeoRoad {
            road_class: 0,
            flags: 0,
            width_dm: 120,
            pts: vec![[10.0, 50.0], [11.0, 51.0]],
            bbox: [10.0, 50.0, 11.0, 51.0],
        };
        let poi = GeoPoi {
            kind: 0,
            lng: 10.5,
            lat: 50.5,
            scs_x: 0.0,
            scs_y: 10.0,
            scs_z: 0.0,
            name_ja: "テスト市".into(),
            name_en: "Test City".into(),
            country: "germany".into(),
            icon: String::new(),
        };
        let tile = encode_tile_mvt(5, 16, 10, &[&road], &[], &[&poi], &[], &[]).expect("tile encoded");
        assert!(tile.len() > 20);
        // Quick sanity check: contains UTF-8 city name bytes
        assert!(tile.windows("Test City".len()).any(|w| w == b"Test City"));

        let entries = vec![
            DirEntry { tile_id: 1, offset: 0, length: 100, run_length: 1 },
            DirEntry { tile_id: 2, offset: 100, length: 200, run_length: 1 },
        ];
        let dir = serialize_directory(&entries);
        assert!(dir.len() > 4);
    }
}
