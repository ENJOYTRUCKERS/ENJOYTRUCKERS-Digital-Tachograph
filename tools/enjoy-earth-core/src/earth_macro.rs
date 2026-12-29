use std::f64::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, ExtendedColorType, ImageEncoder};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::ejc_writer::{encode_e2d, E2dLabel, E2dPoly, E2dRoad, E2dTile};
use crate::{
    validate_rel_path, BuildManifest, CoreError, ExtractProgress, ManifestFileEntry,
};

pub const EARTH_LAYERS: [&str; 5] = ["albedo", "night", "roughness", "elevation", "clouds"];
pub const EARTH_E2D_FLAG_WGS84_DEGREES: u8 = 0x01;
pub const EARTH_ELEV_MIN_M: f32 = -11_000.0;
pub const EARTH_ELEV_MAX_M: f32 = 8_848.0;

const SDF_W: usize = 1024;
const SDF_H: usize = 512;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EarthMacroConfig {
    pub out_dir: PathBuf,
    pub build_id: Option<String>,
    pub max_zoom: u8,
    pub tile_size: u32,
    pub albedo_src: Option<PathBuf>,
    pub night_src: Option<PathBuf>,
    pub elevation_src: Option<PathBuf>,
    pub clouds_src: Option<PathBuf>,
    pub boundaries_geojson: Option<PathBuf>,
    #[serde(default)]
    pub strict_real_data: bool,
}

impl Default for EarthMacroConfig {
    fn default() -> Self {
        Self {
            out_dir: PathBuf::new(),
            build_id: None,
            max_zoom: 3,
            tile_size: 256,
            albedo_src: None,
            night_src: None,
            elevation_src: None,
            clouds_src: None,
            boundaries_geojson: None,
            strict_real_data: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EarthBoundariesCoordSpace {
    pub units: String,
    pub origin_lng: f32,
    pub origin_lat: f32,
    pub extent_deg: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EarthDatasetMetadata {
    pub id: String,
    pub build_id: String,
    pub projection: String,
    pub tile_size: u32,
    pub max_zoom: u8,
    pub layers: Vec<String>,
    pub boundaries: String,
    pub bounds_wgs84: [f64; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundaries_coord_space: Option<EarthBoundariesCoordSpace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevation_range_m: Option<[f32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EarthMacroSummary {
    pub dataset: String,
    pub build_id: String,
    pub max_zoom: u8,
    pub tile_size: u32,
    pub layers: Vec<String>,
    pub tiles_per_layer: usize,
    pub total_tiles: usize,
    pub boundary_polygons: usize,
    pub boundary_polylines: usize,
    pub boundary_labels: usize,
    pub total_files: usize,
    pub total_bytes: u64,
    pub out_dir: PathBuf,
}

/// Wraps any longitude in degrees periodically into `[-180.0, 180.0)`.
#[inline]
pub fn wrap_lon(lng_deg: f64) -> f64 {
    let mut x = (lng_deg + 180.0).rem_euclid(360.0) - 180.0;
    if x >= 180.0 {
        x -= 360.0;
    }
    x
}

/// Returns `(tiles_x, tiles_y)` for equirectangular WGS84 zoom `z`.
/// `z=0 -> (2, 1)`, `z=1 -> (4, 2)`, `z=2 -> (8, 4)`, `z=3 -> (16, 8)`.
#[inline]
pub fn tile_grid_dims(zoom: u8) -> (usize, usize) {
    (2usize << zoom, 1usize << zoom)
}

fn validate_build_id(build_id: &str) -> Result<(), CoreError> {
    if build_id.is_empty() || build_id.len() > 64 {
        return Err(CoreError::InvalidInput(
            "build_id must be 1..=64 characters".into(),
        ));
    }
    if build_id == "." || build_id.contains("..") {
        return Err(CoreError::InvalidInput(
            "build_id must not be '.' or contain '..'".into(),
        ));
    }
    if !build_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(CoreError::InvalidInput(format!(
            "build_id '{build_id}' contains forbidden characters"
        )));
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

// ---------------------------------------------------------------------------
// 3D Unit-Sphere Continuous Noise (zero ±180° seam, zero ±90° polar pinch)
// ---------------------------------------------------------------------------

#[inline]
fn hash3(ix: i32, iy: i32, iz: i32) -> f32 {
    let mut h = (ix as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((iy as u32).wrapping_mul(668_265_263))
        .wrapping_add((iz as u32).wrapping_mul(2_147_483_647));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    ((h & 0x00ff_ffff) as f32 / 8_388_608.0) - 1.0
}

#[inline]
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn noise3(x: f32, y: f32, z: f32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let iz = z.floor() as i32;
    let fx = fade(x - ix as f32);
    let fy = fade(y - iy as f32);
    let fz = fade(z - iz as f32);

    let c000 = hash3(ix, iy, iz);
    let c100 = hash3(ix + 1, iy, iz);
    let c010 = hash3(ix, iy + 1, iz);
    let c110 = hash3(ix + 1, iy + 1, iz);
    let c001 = hash3(ix, iy, iz + 1);
    let c101 = hash3(ix + 1, iy, iz + 1);
    let c011 = hash3(ix, iy + 1, iz + 1);
    let c111 = hash3(ix + 1, iy + 1, iz + 1);

    let x00 = lerp(c000, c100, fx);
    let x10 = lerp(c010, c110, fx);
    let x01 = lerp(c001, c101, fx);
    let x11 = lerp(c011, c111, fx);

    let y0 = lerp(x00, x10, fy);
    let y1 = lerp(x01, x11, fy);

    lerp(y0, y1, fz)
}

fn fbm3(x: f32, y: f32, z: f32, octaves: u8) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut freq = 1.0f32;
    let mut norm = 0.0f32;
    for _ in 0..octaves {
        sum += amp * noise3(x * freq, y * freq, z * freq);
        norm += amp;
        freq *= 2.05;
        amp *= 0.5;
    }
    if norm > 0.0 {
        sum / norm
    } else {
        0.0
    }
}

#[inline]
fn lng_lat_to_unit_sphere(lng_deg: f64, lat_deg: f64) -> [f32; 3] {
    let lon = wrap_lon(lng_deg) * (PI / 180.0);
    let lat = lat_deg.clamp(-90.0, 90.0) * (PI / 180.0);
    let cl = lat.cos();
    [(cl * lon.cos()) as f32, lat.sin() as f32, (cl * lon.sin()) as f32]
}

// ---------------------------------------------------------------------------
// Built-in World Geography: Continents, Islands, Borders, Mountains, Cities
// ---------------------------------------------------------------------------

fn builtin_land_polygons() -> Vec<Vec<[f32; 2]>> {
    let raw: &[&[[f32; 2]]] = &[
        // Afro-Eurasia unified outer coastline (carving Med, Black Sea, Baltic, North Sea, Red Sea, Persian Gulf)
        &[
            [-9.5, 37.0], [-9.2, 42.9], [-1.8, 43.4], [-4.8, 48.3], [-1.5, 49.6],
            [1.6, 50.9], [4.5, 52.5], [8.5, 54.0], [8.2, 57.1], [10.6, 57.7],
            [10.0, 54.4], [14.0, 54.0], [19.0, 54.6], [21.0, 56.5], [24.5, 59.4],
            [29.8, 60.0], [21.5, 61.0], [25.0, 65.5], [21.0, 64.0], [18.5, 59.5],
            [15.5, 56.0], [12.8, 55.6], [11.5, 59.0], [8.0, 58.0], [5.1, 60.5],
            [6.5, 63.2], [14.0, 67.5], [20.0, 69.8], [28.0, 71.0], [33.0, 69.2],
            [40.0, 67.0], [44.0, 66.5], [52.0, 68.5], [60.0, 69.5], [68.0, 72.5],
            [78.0, 72.0], [88.0, 73.5], [104.0, 77.2], [114.0, 73.5], [128.0, 72.5],
            [142.0, 72.5], [160.0, 70.0], [175.0, 68.5], [179.0, 66.0], [174.0, 62.5],
            [164.0, 59.5], [162.0, 56.0], [156.5, 51.0], [155.0, 57.5], [143.0, 59.5],
            [137.0, 54.0], [141.0, 52.5], [135.5, 44.0], [131.0, 42.8], [129.0, 35.1],
            [126.2, 34.5], [126.5, 37.6], [124.0, 39.8], [121.5, 38.8], [118.0, 39.0],
            [122.5, 37.2], [120.0, 35.0], [121.8, 31.0], [120.5, 27.0], [116.5, 23.0],
            [113.5, 22.2], [108.5, 21.5], [109.2, 12.5], [105.0, 8.8], [101.0, 13.3],
            [103.8, 1.3], [100.0, 5.5], [98.0, 14.0], [95.0, 16.0], [91.5, 22.2],
            [88.0, 21.8], [84.5, 19.2], [80.2, 13.0], [77.5, 8.1], [74.5, 14.0],
            [72.8, 19.0], [69.0, 22.5], [66.5, 25.0], [61.5, 25.2], [56.5, 26.8],
            [50.0, 30.0], [48.2, 29.3], [51.5, 25.2], [56.3, 25.8], [59.8, 22.5],
            [53.0, 16.5], [44.0, 12.6], [42.0, 17.0], [38.5, 22.0], [34.8, 28.0],
            [32.6, 29.8], [34.5, 25.5], [37.5, 20.0], [43.2, 12.4], [51.2, 11.8],
            [45.5, 2.0], [40.0, -4.5], [40.5, -14.5], [35.0, -20.5], [32.8, -26.5],
            [28.0, -33.0], [20.0, -34.8], [18.3, -34.0], [15.0, -26.0], [12.0, -17.0],
            [12.2, -6.0], [9.0, 3.8], [4.0, 6.4], [-4.0, 5.2], [-8.0, 4.5],
            [-13.5, 9.0], [-17.4, 14.7], [-16.0, 21.0], [-13.5, 27.5], [-9.8, 30.5],
            [-5.9, 35.8], [3.0, 36.8], [10.8, 37.0], [11.5, 33.2], [15.0, 32.5],
            [20.2, 32.5], [25.2, 31.6], [32.3, 31.2], [35.5, 33.0], [36.0, 36.7],
            [30.5, 36.6], [26.8, 38.4], [26.2, 40.1], [29.0, 41.2], [35.0, 42.0],
            [41.5, 41.6], [39.0, 44.5], [33.5, 44.6], [30.5, 46.2], [28.0, 42.0],
            [26.0, 40.6], [23.8, 37.9], [22.0, 36.5], [20.0, 39.8], [16.5, 43.2],
            [13.6, 45.6], [12.5, 44.2], [16.2, 41.8], [18.4, 40.0], [15.8, 38.0],
            [14.0, 40.8], [10.2, 43.8], [7.5, 43.8], [5.0, 43.3], [3.2, 42.3],
            [0.2, 39.2], [-2.0, 36.7], [-5.4, 36.1],
        ],
        // Great Britain
        &[
            [-5.5, 50.1], [-3.2, 50.5], [-1.0, 50.8], [1.4, 51.1], [1.7, 52.6],
            [0.2, 53.5], [-1.4, 55.0], [-2.0, 57.6], [-3.1, 58.6], [-5.1, 58.5],
            [-5.8, 56.8], [-4.8, 55.0], [-3.5, 53.4], [-5.2, 51.8], [-4.2, 51.1],
        ],
        // Ireland
        &[
            [-10.2, 51.8], [-8.0, 51.9], [-6.2, 52.3], [-6.0, 53.4], [-5.6, 54.7],
            [-6.6, 55.2], [-8.4, 55.0], [-9.9, 53.9], [-9.7, 52.6],
        ],
        // Iceland
        &[
            [-24.0, 64.0], [-20.0, 63.5], [-14.0, 64.3], [-13.8, 65.8], [-16.0, 66.4],
            [-21.5, 66.2], [-24.4, 65.5],
        ],
        // Sicily
        &[[12.5, 37.8], [15.6, 38.2], [15.1, 36.7], [13.5, 37.2]],
        // Sardinia
        &[[8.3, 39.0], [9.7, 39.2], [9.8, 41.1], [8.4, 41.0]],
        // Corsica
        &[[8.6, 41.4], [9.5, 41.5], [9.5, 42.9], [8.7, 42.6]],
        // Crete
        &[[23.6, 35.2], [26.3, 35.1], [26.2, 35.5], [23.6, 35.6]],
        // Japan: Honshu (recognizable arc with Kanto, Chubu, Kansai, Tohoku)
        &[
            [130.9, 34.0], [132.5, 34.1], [134.8, 34.6], [135.5, 33.5], [136.9, 34.4],
            [138.8, 34.7], [140.4, 35.1], [140.9, 35.8], [140.9, 37.8], [141.6, 38.6],
            [142.0, 39.8], [141.4, 41.3], [140.3, 41.2], [139.9, 39.7], [139.0, 37.9],
            [137.0, 37.3], [136.0, 35.8], [134.0, 35.5], [132.0, 35.1], [131.0, 34.4],
        ],
        // Japan: Hokkaido
        &[
            [140.0, 41.6], [141.4, 41.9], [143.2, 42.0], [145.6, 43.3], [144.8, 44.3],
            [142.8, 44.6], [141.7, 45.4], [141.3, 43.8], [140.0, 42.8],
        ],
        // Japan: Kyushu
        &[
            [129.8, 32.8], [130.6, 31.1], [131.6, 31.9], [131.8, 33.4], [130.8, 33.9],
            [129.6, 33.4],
        ],
        // Japan: Shikoku
        &[
            [132.2, 33.2], [133.2, 32.8], [134.6, 33.7], [134.5, 34.3], [133.2, 34.2],
        ],
        // Taiwan
        &[[120.2, 22.0], [121.0, 22.0], [122.0, 25.1], [121.3, 25.2], [120.1, 23.5]],
        // Sri Lanka
        &[[79.9, 6.0], [81.8, 6.5], [81.6, 8.6], [80.1, 9.7], [79.8, 7.6]],
        // Philippines: Luzon
        &[[120.0, 14.0], [122.6, 13.2], [124.0, 13.0], [122.4, 18.4], [120.5, 18.4], [119.9, 16.0]],
        // Philippines: Mindanao
        &[[122.0, 6.8], [125.5, 5.6], [126.5, 7.2], [125.8, 9.7], [123.3, 8.6]],
        // Sumatra
        &[[95.3, 5.5], [99.5, 3.5], [104.5, -1.5], [105.8, -5.8], [103.5, -5.2], [99.8, -0.5], [95.8, 3.8]],
        // Java
        &[[105.5, -6.4], [114.4, -7.8], [114.3, -8.6], [106.0, -7.2]],
        // Borneo
        &[[109.2, 1.4], [115.2, 5.2], [118.8, 5.5], [118.2, 1.0], [116.2, -3.5], [111.5, -3.2], [109.0, -1.5]],
        // Sulawesi
        &[[119.0, -5.2], [122.8, -4.5], [121.6, -1.2], [125.0, 1.5], [120.5, 0.8], [118.9, -2.5]],
        // New Guinea
        &[[131.0, -1.4], [136.0, -2.2], [141.0, -2.6], [147.8, -6.5], [150.5, -10.2], [146.5, -9.5], [141.0, -8.5], [136.5, -4.8], [132.5, -3.5]],
        // Madagascar
        &[[44.2, -25.1], [47.2, -25.0], [49.9, -15.5], [49.3, -12.0], [46.5, -15.2], [43.5, -21.5]],
        // North America (Alaska -> West Coast -> Central America -> Gulf -> East Coast -> Canada -> Arctic)
        &[
            [-166.0, 65.5], [-165.0, 60.0], [-152.0, 58.0], [-138.0, 59.5], [-130.0, 54.0],
            [-124.5, 48.2], [-124.2, 41.0], [-122.4, 37.6], [-120.5, 34.4], [-117.1, 32.5],
            [-114.5, 28.0], [-110.0, 23.0], [-112.0, 28.5], [-105.5, 20.5], [-98.0, 16.2],
            [-92.2, 14.5], [-85.5, 10.5], [-82.5, 8.2], [-77.5, 8.5], [-83.0, 10.0],
            [-83.5, 15.0], [-88.2, 16.0], [-87.0, 21.3], [-90.5, 21.0], [-91.5, 18.6],
            [-97.5, 22.0], [-97.2, 26.0], [-94.0, 29.6], [-89.0, 29.2], [-84.0, 29.8],
            [-81.2, 25.1], [-80.1, 26.5], [-81.3, 30.8], [-75.5, 35.3], [-74.0, 40.5],
            [-70.0, 41.8], [-66.0, 44.5], [-60.5, 45.8], [-64.5, 48.5], [-59.0, 51.0],
            [-55.5, 52.5], [-62.0, 58.5], [-66.0, 60.5], [-77.5, 62.5], [-79.0, 55.0],
            [-82.0, 52.0], [-94.0, 59.0], [-90.0, 64.0], [-82.0, 68.5], [-95.0, 69.5],
            [-115.0, 68.8], [-135.0, 69.5], [-156.5, 71.3], [-166.0, 68.5],
        ],
        // Cuba
        &[[-84.9, 21.9], [-80.0, 21.6], [-74.2, 20.1], [-74.8, 20.9], [-79.5, 22.8], [-83.8, 22.9]],
        // Hispaniola
        &[[-74.4, 18.2], [-68.4, 18.4], [-69.2, 19.8], [-73.5, 19.9]],
        // Newfoundland
        &[[-59.3, 47.6], [-53.0, 46.7], [-52.7, 48.5], [-55.5, 51.5], [-58.5, 49.5]],
        // Baffin Island
        &[[-85.0, 70.0], [-74.0, 64.0], [-64.0, 63.0], [-62.0, 67.0], [-74.0, 72.5], [-84.0, 73.5]],
        // Greenland
        &[
            [-44.0, 60.0], [-36.0, 65.5], [-22.0, 70.5], [-18.0, 78.0], [-28.0, 83.2],
            [-52.0, 82.0], [-68.0, 77.0], [-56.0, 72.5], [-52.0, 66.0], [-49.0, 61.5],
        ],
        // South America
        &[
            [-77.5, 8.5], [-75.5, 10.8], [-71.5, 12.0], [-62.0, 10.6], [-52.0, 4.5],
            [-48.5, -0.5], [-38.5, -3.7], [-34.8, -8.0], [-38.5, -13.0], [-41.0, -22.5],
            [-48.5, -26.5], [-53.5, -34.0], [-58.0, -38.5], [-65.0, -42.5], [-67.5, -50.0],
            [-67.0, -55.0], [-73.5, -53.5], [-75.0, -46.0], [-73.2, -37.0], [-71.5, -30.0],
            [-70.5, -18.5], [-77.5, -12.0], [-81.3, -4.7], [-79.8, 1.5], [-78.0, 6.0],
        ],
        // Australia
        &[
            [114.0, -22.0], [113.5, -28.0], [115.2, -34.2], [122.0, -34.0], [130.0, -31.8],
            [138.5, -35.5], [146.0, -38.8], [150.2, -37.5], [153.5, -28.0], [150.5, -22.0],
            [145.5, -15.5], [142.5, -10.8], [141.0, -16.5], [136.8, -12.2], [130.8, -12.4],
            [122.2, -18.0],
        ],
        // Tasmania
        &[[144.8, -40.8], [148.2, -41.0], [147.8, -43.3], [145.4, -43.0]],
        // New Zealand: North Island
        &[[172.7, -34.4], [174.8, -36.5], [178.4, -37.7], [177.2, -39.7], [175.3, -41.4], [173.8, -39.2]],
        // New Zealand: South Island
        &[[172.8, -40.6], [174.2, -41.7], [171.2, -44.6], [168.4, -46.6], [166.5, -45.7], [170.5, -42.5]],
        // Antarctica (exact symmetric match across lng = -180.0 / +180.0 for zero antimeridian seam)
        &[
            [-180.0, -74.5], [-170.0, -74.8], [-150.0, -75.0], [-120.0, -73.5], [-90.0, -72.0],
            [-66.0, -68.0], [-58.0, -63.5], [-55.0, -65.0], [-58.0, -72.0], [-40.0, -76.5],
            [-15.0, -72.0], [15.0, -70.0], [45.0, -67.5], [75.0, -69.5], [105.0, -66.5],
            [135.0, -66.5], [160.0, -71.5], [170.0, -74.8], [180.0, -74.5],
            [180.0, -90.0], [-180.0, -90.0],
        ],
    ];
    raw.iter().map(|poly| poly.to_vec()).collect()
}

fn builtin_inland_water_polygons() -> Vec<Vec<[f32; 2]>> {
    let raw: &[&[[f32; 2]]] = &[
        // Caspian Sea
        &[[49.0, 37.0], [53.8, 37.5], [53.0, 41.5], [51.0, 44.5], [53.5, 46.5], [48.5, 46.8], [47.2, 43.5], [49.8, 40.3]],
        // Great Lakes (North America)
        &[[-92.0, 46.8], [-87.5, 46.5], [-84.8, 46.5], [-85.2, 48.6], [-89.5, 48.4]],
        &[[-87.8, 42.0], [-86.0, 42.0], [-84.5, 45.8], [-82.5, 45.8], [-82.2, 43.0], [-83.5, 44.0], [-87.2, 45.5]],
        &[[-83.0, 41.6], [-79.0, 42.9], [-76.3, 43.8], [-79.5, 43.6], [-82.8, 42.3]],
        // Lake Victoria
        &[[31.8, -2.5], [34.5, -2.3], [34.2, 0.3], [31.9, 0.2]],
        // Lake Baikal
        &[[103.8, 51.6], [107.2, 52.8], [109.6, 55.6], [108.4, 55.8], [105.6, 53.0]],
    ];
    raw.iter().map(|poly| poly.to_vec()).collect()
}

fn builtin_border_polylines() -> Vec<Vec<[f32; 2]>> {
    let raw: &[&[[f32; 2]]] = &[
        // Europe international borders (ETS2 regions)
        &[[2.5, 51.1], [6.0, 49.5], [8.2, 49.0], [7.6, 47.6]], // France - Benelux/Germany
        &[[7.6, 47.6], [6.8, 46.0], [7.5, 43.8]],               // France - Switzerland/Italy
        &[[-1.8, 43.4], [0.5, 42.7], [3.2, 42.3]],              // France - Spain
        &[[-8.9, 41.9], [-6.5, 41.6], [-7.2, 37.2]],            // Portugal - Spain
        &[[7.6, 47.6], [10.0, 47.5], [13.8, 47.6]],             // Germany - Switzerland/Austria
        &[[13.8, 47.6], [12.2, 50.3], [14.8, 50.9]],            // Germany - Czechia
        &[[14.8, 50.9], [14.5, 52.6], [14.2, 53.9]],            // Germany - Poland
        &[[8.6, 54.9], [9.8, 54.8]],                            // Germany - Denmark
        &[[6.0, 49.5], [6.2, 51.8], [7.2, 53.2]],               // Benelux - Germany
        &[[14.8, 50.9], [18.8, 49.5], [22.6, 49.1]],            // Poland - Czechia/Slovakia
        &[[22.6, 49.1], [23.8, 52.2], [23.5, 54.4]],            // Poland eastern border
        &[[7.0, 46.0], [10.5, 46.6], [13.7, 46.5], [13.7, 45.6]], // Italy northern arc
        &[[11.3, 59.0], [12.3, 62.5], [15.0, 66.0], [20.5, 69.0]], // Norway - Sweden
        &[[20.5, 69.0], [23.8, 67.0], [24.2, 65.8]],            // Sweden - Finland
        &[[29.0, 69.5], [30.0, 64.0], [27.8, 60.5]],            // Finland - Russia
        &[[-7.8, 54.2], [-6.2, 54.0]],                          // UK - Ireland
        // North America borders (ATS regions)
        &[[-123.0, 49.0], [-110.0, 49.0], [-95.2, 49.0], [-89.0, 48.0], [-83.0, 42.3], [-75.0, 45.0], [-67.0, 45.0]], // US - Canada
        &[[-141.0, 60.2], [-141.0, 69.6]],                      // Alaska - Canada
        &[[-117.1, 32.5], [-111.0, 31.3], [-106.5, 31.8], [-103.0, 29.0], [-97.2, 26.0]], // US - Mexico
        // Major US western state guides (CA/NV/AZ/TX)
        &[[-124.2, 42.0], [-120.0, 42.0], [-120.0, 39.0], [-114.6, 35.0]], // California east
        &[[-106.5, 32.0], [-103.0, 32.0], [-103.0, 36.5], [-100.0, 36.5], [-100.0, 34.5], [-94.0, 33.5], [-94.0, 29.7]], // Texas outline
        // Eurasia / Asia / Africa / South America key continental borders
        &[[60.0, 68.0], [60.0, 51.0], [50.0, 46.5]],            // Europe - Asia (Urals)
        &[[73.5, 39.5], [88.0, 48.0], [118.0, 49.8], [134.8, 48.4], [131.0, 42.8]], // China northern
        &[[74.0, 35.5], [81.0, 30.2], [89.0, 27.5], [97.0, 28.0]], // India - China Himalayas
        &[[126.2, 37.9], [128.4, 38.6]],                        // Korean DMZ
        &[[34.2, 31.2], [34.8, 29.5], [32.6, 29.8]],            // Sinai / Africa - Asia
        &[[-70.0, -18.5], [-67.0, -23.0], [-70.5, -33.0], [-72.5, -45.0], [-68.5, -54.0]], // Chile - Argentina
        &[[-70.0, 1.0], [-60.0, 5.0], [-52.0, 4.0]],            // Northern Brazil
    ];
    raw.iter().map(|line| line.to_vec()).collect()
}

fn builtin_world_labels() -> Vec<E2dLabel> {
    // kind: 0=city/region, 3=country/continent, 4=water_name
    let specs: &[(u8, u8, f32, f32, &str)] = &[
        // Continents (highest priority)
        (3, 250, 14.0, 51.5, "Europe (ヨーロッパ)"),
        (3, 250, -100.0, 43.0, "North America (北アメリカ)"),
        (3, 245, -60.0, -15.0, "South America (南アメリカ)"),
        (3, 245, 92.0, 44.0, "Asia (アジア)"),
        (3, 245, 20.0, 6.0, "Africa (アフリカ)"),
        (3, 240, 134.0, -25.0, "Australia (オーストラリア)"),
        (3, 230, 0.0, -82.0, "Antarctica (南極)"),
        // Primary ENJOY Earth Countries (ETS2 / ATS / SAKURAJIMAP)
        (3, 225, 138.2, 36.2, "Japan (日本)"),
        (3, 220, 10.4, 51.1, "Germany (ドイツ)"),
        (3, 220, 2.2, 46.6, "France (フランス)"),
        (3, 220, -2.0, 54.0, "United Kingdom (イギリス)"),
        (3, 215, 12.6, 42.5, "Italy (イタリア)"),
        (3, 215, -3.7, 40.4, "Spain (スペイン)"),
        (3, 210, -8.2, 39.5, "Portugal (ポルトガル)"),
        (3, 215, 19.1, 52.1, "Poland (ポーランド)"),
        (3, 210, 5.3, 52.2, "Netherlands (オランダ)"),
        (3, 205, 4.5, 50.8, "Belgium (ベルギー)"),
        (3, 210, 8.2, 46.8, "Switzerland (スイス)"),
        (3, 210, 14.5, 47.5, "Austria (オーストリア)"),
        (3, 205, 15.5, 49.8, "Czechia (チェコ)"),
        (3, 215, 16.0, 62.0, "Sweden (スウェーデン)"),
        (3, 210, 9.0, 61.5, "Norway (ノルウェー)"),
        (3, 210, 26.0, 64.0, "Finland (フィンランド)"),
        (3, 205, 9.5, 56.0, "Denmark (デンマーク)"),
        (3, 205, 22.0, 39.2, "Greece (ギリシャ)"),
        (3, 205, 35.0, 39.0, "Turkey (トルコ)"),
        (3, 225, -98.5, 39.5, "USA (アメリカ)"),
        (3, 215, -106.0, 57.0, "Canada (カナダ)"),
        (3, 210, -102.0, 23.5, "Mexico (メキシコ)"),
        (3, 200, -52.0, -10.0, "Brazil (ブラジル)"),
        (3, 195, -65.0, -35.0, "Argentina (アルゼンチン)"),
        (3, 200, 104.0, 35.0, "China (中国)"),
        (3, 200, 79.0, 22.0, "India (インド)"),
        (3, 195, 127.8, 36.4, "South Korea (韓国)"),
        (3, 195, 172.5, -41.5, "New Zealand (ニュージーランド)"),
        (3, 195, -42.0, 72.0, "Greenland (グリーンランド)"),
        // Major ATS States & Global Cities
        (0, 165, -119.5, 37.0, "California (カリフォルニア)"),
        (0, 165, -99.5, 31.5, "Texas (テキサス)"),
        (0, 150, -116.8, 39.3, "Nevada (ネバダ)"),
        (0, 150, -111.7, 34.3, "Arizona (アリゾナ)"),
        (0, 150, -120.5, 44.0, "Oregon (オレゴン)"),
        (0, 150, -120.5, 47.4, "Washington (ワシントン)"),
        (0, 150, -105.5, 39.0, "Colorado (コロラド)"),
        (0, 175, 139.69, 35.69, "Tokyo (東京)"),
        (0, 160, 135.50, 34.69, "Osaka (大阪)"),
        (0, 150, 141.35, 43.06, "Sapporo (札幌)"),
        (0, 170, 13.40, 52.52, "Berlin (ベルリン)"),
        (0, 170, 2.35, 48.86, "Paris (パリ)"),
        (0, 170, -0.12, 51.51, "London (ロンドン)"),
        (0, 160, 12.50, 41.90, "Rome (ローマ)"),
        (0, 160, -3.70, 40.42, "Madrid (マドリード)"),
        (0, 165, -74.00, 40.71, "New York (ニューヨーク)"),
        (0, 165, -118.24, 34.05, "Los Angeles (ロサンゼルス)"),
        // Oceans & Major Seas
        (4, 210, -145.0, 10.0, "Pacific Ocean (太平洋)"),
        (4, 200, 162.0, 18.0, "Pacific Ocean (太平洋)"),
        (4, 210, -35.0, 25.0, "Atlantic Ocean (大西洋)"),
        (4, 205, 78.0, -18.0, "Indian Ocean (インド洋)"),
        (4, 195, 0.0, 82.0, "Arctic Ocean (北極海)"),
        (4, 190, 20.0, -60.0, "Southern Ocean (南極海)"),
        (4, 180, 18.0, 35.0, "Mediterranean Sea (地中海)"),
        (4, 175, 3.5, 56.0, "North Sea (北海)"),
        (4, 175, 19.5, 58.0, "Baltic Sea (バルト海)"),
        (4, 180, 135.0, 40.0, "Sea of Japan (日本海)"),
        (4, 175, -90.0, 25.0, "Gulf of Mexico (メキシコ湾)"),
    ];
    specs
        .iter()
        .map(|&(kind, priority, x, z, text)| E2dLabel {
            kind,
            priority,
            x,
            z,
            text: text.to_string(),
        })
        .collect()
}

struct MountainKernel {
    unit: [f32; 3],
    sigma_rad: f32,
    peak_m: f32,
}

fn builtin_mountains() -> Vec<MountainKernel> {
    let raw: &[(f64, f64, f32, f32)] = &[
        // (lng, lat, sigma_deg, peak_m)
        // European Alps, Pyrenees, Carpathians, Scandinavia, Scotland
        (8.5, 46.6, 3.2, 4100.0),
        (12.2, 47.0, 3.0, 3400.0),
        (0.5, 42.7, 2.2, 2600.0),
        (24.5, 46.0, 3.5, 2200.0),
        (9.5, 62.5, 4.5, 2100.0),
        (16.0, 67.5, 4.0, 1800.0),
        (-4.5, 57.0, 1.8, 1300.0),
        (13.5, 42.5, 2.5, 2100.0),
        // North America: Rockies, Sierra Nevada, Cascades, Alaska, Appalachians
        (-107.0, 39.5, 5.5, 3900.0),
        (-113.0, 47.0, 5.5, 3400.0),
        (-122.0, 56.0, 6.0, 3200.0),
        (-119.0, 37.5, 3.0, 3600.0),
        (-121.5, 44.5, 2.5, 2800.0),
        (-150.0, 63.0, 4.0, 4800.0),
        (-81.0, 37.5, 4.0, 1600.0),
        (-101.0, 21.0, 4.0, 3200.0),
        // Japan Alps, Mt. Fuji, Hokkaido
        (138.0, 36.2, 2.2, 3200.0),
        (142.8, 43.6, 1.8, 1900.0),
        // Himalayas, Tibetan Plateau, Caucasus, Urals, Altai, Zagros
        (86.0, 28.5, 5.0, 7800.0),
        (78.0, 34.0, 5.5, 6400.0),
        (90.0, 33.5, 7.5, 5200.0),
        (43.5, 43.0, 2.5, 4200.0),
        (59.5, 60.0, 4.0, 1600.0),
        (88.0, 48.0, 5.0, 3500.0),
        (49.0, 33.5, 4.5, 3100.0),
        // Andes
        (-77.5, -8.0, 4.0, 5400.0),
        (-68.5, -21.0, 4.5, 5800.0),
        (-70.0, -33.0, 4.0, 5600.0),
        (-72.0, -45.0, 3.5, 3200.0),
        // Africa: Atlas, Ethiopian Highlands, East African Rift, Drakensberg
        (-5.0, 32.0, 3.5, 3200.0),
        (39.0, 9.0, 4.5, 3600.0),
        (36.0, -2.0, 4.0, 3200.0),
        (29.0, -29.0, 3.0, 2600.0),
        // Greenland & Antarctica Ice Sheets
        (-42.0, 72.0, 9.0, 3000.0),
        (75.0, -82.0, 18.0, 3600.0),
        (15.0, -80.0, 16.0, 3200.0),
        // Great Dividing Range & NZ Southern Alps
        (148.5, -35.0, 3.5, 1900.0),
        (170.2, -43.6, 1.8, 3000.0),
    ];
    raw.iter()
        .map(|&(lng, lat, sigma_deg, peak_m)| MountainKernel {
            unit: lng_lat_to_unit_sphere(lng, lat),
            sigma_rad: (sigma_deg as f64 * PI / 180.0) as f32,
            peak_m,
        })
        .collect()
}

struct CityCluster {
    unit: [f32; 3],
    sigma_rad: f32,
    intensity: f32,
}

fn builtin_city_clusters() -> Vec<CityCluster> {
    let raw: &[(f64, f64, f32, f32)] = &[
        // Europe (ETS2 dense urban corridors)
        (-0.12, 51.51, 2.2, 1.00), // London
        (-2.24, 53.48, 1.8, 0.85), // Manchester/Midlands
        (2.35, 48.86, 2.4, 1.00),  // Paris
        (4.90, 52.37, 2.2, 1.00),  // Randstad / Benelux
        (4.35, 50.85, 2.0, 0.95),  // Brussels
        (7.00, 51.45, 2.6, 1.00),  // Ruhr
        (8.68, 50.11, 2.2, 0.90),  // Frankfurt
        (13.40, 52.52, 2.2, 0.92), // Berlin
        (11.58, 48.14, 2.0, 0.85), // Munich
        (9.19, 45.46, 2.5, 0.98),  // Milan / Po Valley
        (12.50, 41.90, 2.0, 0.88), // Rome
        (14.26, 40.85, 1.6, 0.82), // Naples
        (-3.70, 40.42, 2.1, 0.90), // Madrid
        (2.17, 41.38, 1.8, 0.85),  // Barcelona
        (-9.14, 38.72, 1.5, 0.75), // Lisbon
        (21.01, 52.23, 2.2, 0.85), // Warsaw
        (19.00, 50.25, 2.0, 0.82), // Silesia / Krakow
        (14.43, 50.08, 1.8, 0.80), // Prague
        (16.37, 48.21, 1.8, 0.82), // Vienna
        (19.04, 47.50, 1.7, 0.78), // Budapest
        (18.06, 59.33, 1.7, 0.78), // Stockholm
        (10.75, 59.91, 1.4, 0.70), // Oslo
        (12.57, 55.68, 1.6, 0.78), // Copenhagen
        (24.94, 60.17, 1.5, 0.72), // Helsinki
        (28.98, 41.01, 2.2, 0.95), // Istanbul
        (23.73, 37.98, 1.5, 0.75), // Athens
        (37.62, 55.75, 2.8, 0.98), // Moscow
        (30.33, 59.93, 2.0, 0.85), // Saint Petersburg
        (30.52, 50.45, 1.8, 0.78), // Kyiv
        // North America (ATS & Eastern US/Canada)
        (-74.00, 40.71, 3.0, 1.00), // New York / BosWash
        (-77.04, 38.90, 2.5, 0.92), // Washington DC
        (-71.06, 42.36, 2.0, 0.88), // Boston
        (-87.63, 41.88, 2.8, 0.95), // Chicago / Midwest
        (-83.05, 42.33, 2.2, 0.85), // Detroit
        (-79.38, 43.65, 2.2, 0.88), // Toronto
        (-73.57, 45.50, 1.8, 0.80), // Montreal
        (-84.39, 33.75, 2.5, 0.88), // Atlanta
        (-80.19, 25.76, 2.0, 0.88), // Miami / Florida
        (-96.80, 32.78, 2.5, 0.92), // Dallas-Fort Worth
        (-95.37, 29.76, 2.4, 0.92), // Houston
        (-104.99, 39.74, 2.0, 0.80), // Denver
        (-112.07, 33.45, 2.0, 0.85), // Phoenix
        (-115.14, 36.17, 1.6, 0.85), // Las Vegas
        (-118.24, 34.05, 2.6, 1.00), // Los Angeles
        (-122.42, 37.77, 2.2, 0.94), // San Francisco Bay
        (-122.33, 47.61, 2.0, 0.86), // Seattle / Portland
        (-123.12, 49.28, 1.6, 0.78), // Vancouver
        (-99.13, 19.43, 2.4, 0.95), // Mexico City
        // Japan & East Asia (SAKURAJIMAP)
        (139.69, 35.69, 2.4, 1.00), // Tokyo / Kanto
        (135.50, 34.69, 2.1, 0.96), // Osaka / Kansai
        (136.91, 35.18, 1.7, 0.90), // Nagoya / Chukyo
        (130.40, 33.59, 1.6, 0.84), // Fukuoka / Northern Kyushu
        (141.35, 43.06, 1.4, 0.76), // Sapporo
        (140.87, 38.27, 1.3, 0.72), // Sendai
        (126.98, 37.57, 2.3, 0.98), // Seoul
        (121.47, 31.23, 3.0, 1.00), // Shanghai / Yangtze Delta
        (116.40, 39.90, 3.0, 0.98), // Beijing / Tianjin
        (114.10, 22.40, 2.6, 1.00), // Pearl River Delta / Hong Kong
        (121.56, 25.03, 1.6, 0.90), // Taipei
        (103.82, 1.35, 1.6, 0.90),  // Singapore
        (100.50, 13.76, 2.0, 0.85), // Bangkok
        (106.85, -6.21, 2.2, 0.88), // Jakarta
        // Rest of World
        (31.24, 30.04, 2.4, 0.96),  // Cairo / Nile Delta
        (55.27, 25.20, 2.0, 0.92),  // Dubai / Gulf
        (46.68, 24.71, 2.0, 0.82),  // Riyadh
        (77.21, 28.61, 3.2, 0.98),  // Delhi / Northern India
        (72.88, 19.08, 2.6, 0.92),  // Mumbai
        (77.59, 12.97, 2.4, 0.85),  // Bengaluru
        (28.05, -26.20, 2.0, 0.82), // Johannesburg
        (3.38, 6.52, 1.8, 0.78),    // Lagos
        (-46.63, -23.55, 2.6, 0.95), // Sao Paulo
        (-43.17, -22.91, 2.0, 0.86), // Rio de Janeiro
        (-58.38, -34.60, 2.2, 0.88), // Buenos Aires
        (-70.65, -33.45, 1.6, 0.76), // Santiago
        (151.21, -33.87, 1.9, 0.86), // Sydney
        (144.96, -37.81, 1.8, 0.82), // Melbourne
        (174.76, -36.85, 1.4, 0.72), // Auckland
    ];
    raw.iter()
        .map(|&(lng, lat, sigma_deg, intensity)| CityCluster {
            unit: lng_lat_to_unit_sphere(lng, lat),
            sigma_rad: (sigma_deg as f64 * PI / 180.0) as f32,
            intensity,
        })
        .collect()
}

struct AridityRegion {
    unit: [f32; 3],
    sigma_rad: f32,
    strength: f32, // >0 desert/arid, <0 lush rainforest/temperate green
}

fn builtin_aridity_regions() -> Vec<AridityRegion> {
    let raw: &[(f64, f64, f32, f32)] = &[
        // Major deserts (+aridity)
        (10.0, 24.0, 14.0, 1.15),   // Western/Central Sahara
        (28.0, 23.0, 11.0, 1.10),   // Eastern Sahara
        (46.0, 23.0, 9.0, 1.15),    // Arabian Desert
        (60.0, 38.0, 9.0, 0.85),    // Karakum / Iranian Plateau
        (92.0, 41.0, 10.0, 0.90),   // Taklamakan / Gobi
        (132.0, -25.0, 11.0, 1.05), // Australian Outback
        (-112.0, 33.0, 7.5, 0.85),  // Mojave / Sonoran / US SW
        (-70.0, -22.0, 5.0, 0.90),  // Atacama
        (20.0, -24.0, 6.5, 0.75),   // Kalahari / Namib
        // Major lush regions (-aridity)
        (-62.0, -4.0, 13.0, -1.00), // Amazon
        (22.0, 0.0, 10.0, -0.95),   // Congo Basin
        (112.0, 0.0, 12.0, -0.95),  // Maritime SE Asia
        (10.0, 50.0, 11.0, -0.65),  // Temperate Europe
        (-84.0, 38.0, 11.0, -0.60), // Eastern North America
        (138.0, 37.0, 6.0, -0.75),  // Japan
        (116.0, 28.0, 8.0, -0.55),  // Southern China
    ];
    raw.iter()
        .map(|&(lng, lat, sigma_deg, strength)| AridityRegion {
            unit: lng_lat_to_unit_sphere(lng, lat),
            sigma_rad: (sigma_deg as f64 * PI / 180.0) as f32,
            strength,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Scanline Polygon Rasterizer & Exact Periodic-X 2D Euclidean Distance Field
// ---------------------------------------------------------------------------

fn fill_polygon_scanline(mask: &mut [bool], w: usize, h: usize, poly: &[[f32; 2]], value: bool) {
    if poly.len() < 3 {
        return;
    }
    let mut min_lat = f32::INFINITY;
    let mut max_lat = f32::NEG_INFINITY;
    for p in poly {
        min_lat = min_lat.min(p[1]);
        max_lat = max_lat.max(p[1]);
    }
    let y0 = (((90.0 - max_lat) / 180.0) * h as f32).floor().max(0.0) as usize;
    let y1 = ((((90.0 - min_lat) / 180.0) * h as f32).ceil() as usize).min(h);
    let mut xs: Vec<f32> = Vec::with_capacity(16);

    for y in y0..y1 {
        let lat = 90.0 - ((y as f32 + 0.5) / h as f32) * 180.0;
        xs.clear();
        let n = poly.len();
        for i in 0..n {
            let a = poly[i];
            let b = poly[(i + 1) % n];
            if (a[1] <= lat && b[1] > lat) || (b[1] <= lat && a[1] > lat) {
                let t = (lat - a[1]) / (b[1] - a[1]);
                xs.push(a[0] + t * (b[0] - a[0]));
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        let mut idx = 0;
        while idx + 1 < xs.len() {
            let lng_l = xs[idx].clamp(-180.0, 180.0);
            let lng_r = xs[idx + 1].clamp(-180.0, 180.0);
            let xl = (((lng_l + 180.0) / 360.0) * w as f32).floor().max(0.0) as usize;
            let xr = ((((lng_r + 180.0) / 360.0) * w as f32).ceil() as usize).min(w);
            let row_off = y * w;
            for x in xl..xr {
                mask[row_off + x] = value;
            }
            idx += 2;
        }
    }
}

/// Felzenszwalb & Huttenlocher exact O(n) 1D squared Euclidean distance transform.
fn edt_1d(f: &[f32], out: &mut [f32], v: &mut [usize], z: &mut [f32]) {
    let n = f.len();
    let mut k: usize = 0;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;

    for q in 1..n {
        let fq = f[q];
        loop {
            let vk = v[k];
            let s = ((fq + (q * q) as f32) - (f[vk] + (vk * vk) as f32))
                / (2.0 * (q as f32 - vk as f32));
            if s <= z[k] {
                if k == 0 {
                    v[0] = q;
                    z[0] = f32::NEG_INFINITY;
                    z[1] = f32::INFINITY;
                    break;
                }
                k -= 1;
            } else {
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = f32::INFINITY;
                break;
            }
        }
    }

    let mut k_scan = 0usize;
    for (q, dst) in out.iter_mut().enumerate() {
        let qf = q as f32;
        while z[k_scan + 1] < qf {
            k_scan += 1;
        }
        let dq = qf - v[k_scan] as f32;
        *dst = dq * dq + f[v[k_scan]];
    }
}

fn compute_unsigned_edt_periodic_x(is_feature: &[bool], w: usize, h: usize) -> Vec<f32> {
    const INF: f32 = 1.0e12;
    let mut vert = vec![0.0f32; w * h];

    // Pass 1: vertical (non-periodic along latitude)
    let mut col_in = vec![0.0f32; h];
    let mut col_out = vec![0.0f32; h];
    let mut v = vec![0usize; h];
    let mut z = vec![0.0f32; h + 1];
    for x in 0..w {
        for y in 0..h {
            col_in[y] = if is_feature[y * w + x] { 0.0 } else { INF };
        }
        edt_1d(&col_in, &mut col_out, &mut v, &mut z);
        for y in 0..h {
            vert[y * w + x] = col_out[y];
        }
    }

    // Pass 2: horizontal periodic wrap using 3*w tiled row (middle [w..2*w] is exact circular EDT)
    let mut dist_sq = vec![0.0f32; w * h];
    let w3 = w * 3;
    let mut row_in = vec![0.0f32; w3];
    let mut row_out = vec![0.0f32; w3];
    let mut vh = vec![0usize; w3];
    let mut zh = vec![0.0f32; w3 + 1];

    for y in 0..h {
        let row = &vert[y * w..(y + 1) * w];
        row_in[0..w].copy_from_slice(row);
        row_in[w..2 * w].copy_from_slice(row);
        row_in[2 * w..w3].copy_from_slice(row);
        edt_1d(&row_in, &mut row_out, &mut vh, &mut zh);
        dist_sq[y * w..(y + 1) * w].copy_from_slice(&row_out[w..2 * w]);
    }
    dist_sq
}

struct CoastSdf {
    w: usize,
    h: usize,
    /// Signed distance in degrees: > 0 inside land, < 0 inside ocean.
    sdf_deg: Vec<f32>,
}

impl CoastSdf {
    fn build(land_polys: &[Vec<[f32; 2]>], carve_water: bool) -> Self {
        let mut is_land = vec![false; SDF_W * SDF_H];
        for poly in land_polys {
            fill_polygon_scanline(&mut is_land, SDF_W, SDF_H, poly, true);
        }
        if carve_water {
            for lake in builtin_inland_water_polygons() {
                fill_polygon_scanline(&mut is_land, SDF_W, SDF_H, &lake, false);
            }
        }
        let is_ocean: Vec<bool> = is_land.iter().map(|&b| !b).collect();
        let d_to_ocean = compute_unsigned_edt_periodic_x(&is_ocean, SDF_W, SDF_H);
        let d_to_land = compute_unsigned_edt_periodic_x(&is_land, SDF_W, SDF_H);
        let deg_per_cell = 360.0 / SDF_W as f32;

        let mut sdf_deg = vec![0.0f32; SDF_W * SDF_H];
        for i in 0..sdf_deg.len() {
            sdf_deg[i] = if is_land[i] {
                d_to_ocean[i].sqrt() * deg_per_cell
            } else {
                -d_to_land[i].sqrt() * deg_per_cell
            };
        }

        Self {
            w: SDF_W,
            h: SDF_H,
            sdf_deg,
        }
    }

    #[inline]
    fn sample_deg(&self, lng_deg: f64, lat_deg: f64) -> f32 {
        let u = (wrap_lon(lng_deg) + 180.0) / 360.0;
        let v = (90.0 - lat_deg.clamp(-90.0, 90.0)) / 180.0;
        let fx = u * self.w as f64 - 0.5;
        let fy = v * self.h as f64 - 0.5;

        let x0i = fx.floor() as i64;
        let y0i = fy.floor() as i64;
        let tx = (fx - x0i as f64) as f32;
        let ty = (fy - y0i as f64) as f32;

        let wi = self.w as i64;
        let hi = self.h as i64;
        let x0 = x0i.rem_euclid(wi) as usize;
        let x1 = (x0i + 1).rem_euclid(wi) as usize;
        let y0 = y0i.clamp(0, hi - 1) as usize;
        let y1 = (y0i + 1).clamp(0, hi - 1) as usize;

        let s00 = self.sdf_deg[y0 * self.w + x0];
        let s10 = self.sdf_deg[y0 * self.w + x1];
        let s01 = self.sdf_deg[y1 * self.w + x0];
        let s11 = self.sdf_deg[y1 * self.w + x1];

        lerp(lerp(s00, s10, tx), lerp(s01, s11, tx), ty)
    }
}

// ---------------------------------------------------------------------------
// GeoJSON Ingestion for Natural Earth 10m / Custom Boundaries
// ---------------------------------------------------------------------------

struct BoundaryData {
    polys: Vec<E2dPoly>,
    borders: Vec<E2dRoad>,
    labels: Vec<E2dLabel>,
    used_external_polys: bool,
}

fn decimate_ring_2d(pts: &[[f32; 2]], max_pts: usize) -> Vec<[f32; 2]> {
    if pts.len() <= max_pts {
        return pts.to_vec();
    }
    let stride = pts.len().div_ceil(max_pts).max(1);
    let mut out = Vec::with_capacity(max_pts + 2);
    out.push(pts[0]);
    let mut i = stride;
    while i + 1 < pts.len() {
        out.push(pts[i]);
        i += stride;
    }
    if let Some(&last) = pts.last() {
        out.push(last);
    }
    out
}

fn parse_coord_pair(v: &Value) -> Option<[f32; 2]> {
    let arr = v.as_array()?;
    if arr.len() < 2 {
        return None;
    }
    let lng = arr[0].as_f64()?.clamp(-180.0, 180.0) as f32;
    let lat = arr[1].as_f64()?.clamp(-90.0, 90.0) as f32;
    if !lng.is_finite() || !lat.is_finite() {
        return None;
    }
    Some([lng, lat])
}

fn parse_coord_seq(v: &Value) -> Vec<[f32; 2]> {
    v.as_array()
        .map(|arr| arr.iter().filter_map(parse_coord_pair).collect())
        .unwrap_or_default()
}

fn extract_geojson_geometry(
    geom: &Value,
    props: Option<&Value>,
    polys: &mut Vec<E2dPoly>,
    borders: &mut Vec<E2dRoad>,
    labels: &mut Vec<E2dLabel>,
) {
    let Some(gtype) = geom.get("type").and_then(Value::as_str) else {
        return;
    };
    let enjoy_kind = props
        .and_then(|p| p.get("_enjoy_kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let poly_kind: u8 = if enjoy_kind == "lake" { 5 } else { 4 };
    match gtype {
        "Polygon" => {
            if let Some(rings) = geom.get("coordinates").and_then(Value::as_array) {
                if let Some(outer) = rings.first() {
                    let pts = decimate_ring_2d(&parse_coord_seq(outer), 4096);
                    if pts.len() >= 3 {
                        polys.push(E2dPoly {
                            kind: poly_kind,
                            points: pts,
                        });
                    }
                }
            }
        }
        "MultiPolygon" => {
            if let Some(mp) = geom.get("coordinates").and_then(Value::as_array) {
                for poly_val in mp {
                    if let Some(rings) = poly_val.as_array() {
                        if let Some(outer) = rings.first() {
                            let pts = decimate_ring_2d(&parse_coord_seq(outer), 4096);
                            if pts.len() >= 3 {
                                polys.push(E2dPoly {
                                    kind: poly_kind,
                                    points: pts,
                                });
                            }
                        }
                    }
                }
            }
        }
        "LineString" => {
            if let Some(coords) = geom.get("coordinates") {
                let pts = decimate_ring_2d(&parse_coord_seq(coords), 4096);
                if pts.len() >= 2 {
                    borders.push(E2dRoad {
                        road_class: 0,
                        flags: 0,
                        width_dm: 10,
                        points: pts,
                    });
                }
            }
        }
        "MultiLineString" => {
            if let Some(lines) = geom.get("coordinates").and_then(Value::as_array) {
                for line in lines {
                    let pts = decimate_ring_2d(&parse_coord_seq(line), 4096);
                    if pts.len() >= 2 {
                        borders.push(E2dRoad {
                            road_class: 0,
                            flags: 0,
                            width_dm: 10,
                            points: pts,
                        });
                    }
                }
            }
        }
        "Point" => {
            if let Some(pt) = geom.get("coordinates").and_then(parse_coord_pair) {
                if let Some(p) = props {
                    let name = p
                        .get("name")
                        .or_else(|| p.get("NAME"))
                        .or_else(|| p.get("ADMIN"))
                        .or_else(|| p.get("label"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    if let Some(name_en) = name {
                        let name_ja = p
                            .get("name_ja")
                            .or_else(|| p.get("NAME_JA"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty());
                        let text = match name_ja {
                            Some(ja) if ja != name_en => format!("{name_en} ({ja})"),
                            _ => name_en.to_string(),
                        };
                        let kind = match p
                            .get("kind")
                            .or_else(|| p.get("featurecla"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_lowercase()
                            .as_str()
                        {
                            "city" | "populated place" => 0,
                            "ocean" | "sea" | "water" | "water_name" => 4,
                            _ => 3,
                        };
                        let priority = p
                            .get("priority")
                            .and_then(Value::as_u64)
                            .map(|v| v.min(255) as u8)
                            .unwrap_or(180);
                        labels.push(E2dLabel {
                            kind,
                            priority,
                            x: pt[0],
                            z: pt[1],
                            text,
                        });
                    }
                }
            }
        }
        "GeometryCollection" => {
            if let Some(geoms) = geom.get("geometries").and_then(Value::as_array) {
                for g in geoms {
                    extract_geojson_geometry(g, props, polys, borders, labels);
                }
            }
        }
        _ => {}
    }
}

fn load_boundaries(geojson_path: Option<&Path>, strict_real_data: bool) -> Result<BoundaryData, CoreError> {
    let mut polys: Vec<E2dPoly> = Vec::new();
    let mut borders: Vec<E2dRoad> = Vec::new();
    let mut labels: Vec<E2dLabel> = Vec::new();
    let mut used_external_polys = false;

    if let Some(path) = geojson_path {
        let raw = fs::read(path).map_err(|e| {
            CoreError::InvalidInput(format!("failed to read boundaries GeoJSON {}: {e}", path.display()))
        })?;
        let val: Value = serde_json::from_slice(&raw).map_err(|e| {
            CoreError::InvalidInput(format!("invalid GeoJSON {}: {e}", path.display()))
        })?;

        match val.get("type").and_then(Value::as_str) {
            Some("FeatureCollection") => {
                if let Some(feats) = val.get("features").and_then(Value::as_array) {
                    for f in feats {
                        if let Some(geom) = f.get("geometry") {
                            extract_geojson_geometry(
                                geom,
                                f.get("properties"),
                                &mut polys,
                                &mut borders,
                                &mut labels,
                            );
                        }
                    }
                }
            }
            Some("Feature") => {
                if let Some(geom) = val.get("geometry") {
                    extract_geojson_geometry(
                        geom,
                        val.get("properties"),
                        &mut polys,
                        &mut borders,
                        &mut labels,
                    );
                }
            }
            Some(_) => {
                extract_geojson_geometry(&val, None, &mut polys, &mut borders, &mut labels);
            }
            None => {
                return Err(CoreError::InvalidInput(format!(
                    "GeoJSON {} missing 'type' field",
                    path.display()
                )));
            }
        }

        if !polys.is_empty() {
            used_external_polys = true;
        }
    }

    if polys.is_empty() {
        if strict_real_data {
            return Err(CoreError::InvalidInput(
                "strict_real_data enabled: missing real Natural Earth land polygons in boundaries GeoJSON".into(),
            ));
        }
        polys = builtin_land_polygons()
            .into_iter()
            .map(|points| E2dPoly { kind: 4, points })
            .collect();
    }
    if borders.is_empty() {
        if strict_real_data {
            return Err(CoreError::InvalidInput(
                "strict_real_data enabled: missing real Natural Earth border lines in boundaries GeoJSON".into(),
            ));
        }
        borders = builtin_border_polylines()
            .into_iter()
            .map(|points| E2dRoad {
                road_class: 0,
                flags: 0,
                width_dm: 10,
                points,
            })
            .collect();
    }
    // Always preserve built-in world labels if external GeoJSON had none (e.g., pure coastline GeoJSON)
    if labels.is_empty() {
        labels = builtin_world_labels();
    } else {
        // Ensure core world labels remain searchable even when GeoJSON supplies custom labels
        for base_lbl in builtin_world_labels() {
            if !labels.iter().any(|l| l.text == base_lbl.text) {
                labels.push(base_lbl);
            }
        }
    }

    Ok(BoundaryData {
        polys,
        borders,
        labels,
        used_external_polys,
    })
}

// ---------------------------------------------------------------------------
// External Equirectangular Raster Resampling (Periodic Horizontal Wrap!)
// ---------------------------------------------------------------------------

fn load_external_image(path: &Path, label: &str) -> Result<DynamicImage, CoreError> {
    image::open(path).map_err(|e| {
        CoreError::InvalidInput(format!("failed to load {label} raster {}: {e}", path.display()))
    })
}

fn resample_rgb_equirectangular(
    src: &image::RgbImage,
    dst_w: usize,
    dst_h: usize,
) -> Vec<u8> {
    let sw = src.width() as usize;
    let sh = src.height() as usize;
    let src_raw = src.as_raw();
    let scale_x = sw as f64 / dst_w as f64;
    let scale_y = sh as f64 / dst_h as f64;
    let downsample = scale_x > 1.5 || scale_y > 1.5;

    let mut out = vec![0u8; dst_w * dst_h * 3];
    out.par_chunks_mut(dst_w * 3)
        .enumerate()
        .for_each(|(gy, row)| {
            if downsample {
                let sy0 = ((gy as f64) * scale_y).floor().max(0.0) as usize;
                let sy1 = (((gy as f64 + 1.0) * scale_y).ceil() as usize).clamp(sy0 + 1, sh);
                for gx in 0..dst_w {
                    let sx0 = ((gx as f64) * scale_x).floor() as i64;
                    let sx1 = (((gx as f64 + 1.0) * scale_x).ceil() as i64).max(sx0 + 1);
                    let mut acc = [0u64; 3];
                    let mut cnt = 0u64;
                    for sy in sy0..sy1 {
                        let srow = sy * sw;
                        for sx in sx0..sx1 {
                            let wx = sx.rem_euclid(sw as i64) as usize;
                            let off = (srow + wx) * 3;
                            acc[0] += src_raw[off] as u64;
                            acc[1] += src_raw[off + 1] as u64;
                            acc[2] += src_raw[off + 2] as u64;
                            cnt += 1;
                        }
                    }
                    let d = gx * 3;
                    row[d] = ((acc[0] + cnt / 2) / cnt) as u8;
                    row[d + 1] = ((acc[1] + cnt / 2) / cnt) as u8;
                    row[d + 2] = ((acc[2] + cnt / 2) / cnt) as u8;
                }
            } else {
                let v = (gy as f64 + 0.5) / dst_h as f64;
                let fy = v * sh as f64 - 0.5;
                let y0i = fy.floor() as i64;
                let ty = (fy - y0i as f64) as f32;
                let y0 = y0i.clamp(0, sh as i64 - 1) as usize;
                let y1 = (y0i + 1).clamp(0, sh as i64 - 1) as usize;
                for gx in 0..dst_w {
                    let u = (gx as f64 + 0.5) / dst_w as f64;
                    let fx = u * sw as f64 - 0.5;
                    let x0i = fx.floor() as i64;
                    let tx = (fx - x0i as f64) as f32;
                    let x0 = x0i.rem_euclid(sw as i64) as usize;
                    let x1 = (x0i + 1).rem_euclid(sw as i64) as usize;

                    let o00 = (y0 * sw + x0) * 3;
                    let o10 = (y0 * sw + x1) * 3;
                    let o01 = (y1 * sw + x0) * 3;
                    let o11 = (y1 * sw + x1) * 3;
                    let d = gx * 3;
                    for c in 0..3 {
                        let top = lerp(src_raw[o00 + c] as f32, src_raw[o10 + c] as f32, tx);
                        let bot = lerp(src_raw[o01 + c] as f32, src_raw[o11 + c] as f32, tx);
                        row[d + c] = lerp(top, bot, ty).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        });
    out
}

fn resample_rgba_equirectangular(
    src: &image::RgbaImage,
    dst_w: usize,
    dst_h: usize,
) -> Vec<u8> {
    let sw = src.width() as usize;
    let sh = src.height() as usize;
    let src_raw = src.as_raw();
    let scale_x = sw as f64 / dst_w as f64;
    let scale_y = sh as f64 / dst_h as f64;
    let downsample = scale_x > 1.5 || scale_y > 1.5;

    let mut out = vec![0u8; dst_w * dst_h * 4];
    out.par_chunks_mut(dst_w * 4)
        .enumerate()
        .for_each(|(gy, row)| {
            if downsample {
                let sy0 = ((gy as f64) * scale_y).floor().max(0.0) as usize;
                let sy1 = (((gy as f64 + 1.0) * scale_y).ceil() as usize).clamp(sy0 + 1, sh);
                for gx in 0..dst_w {
                    let sx0 = ((gx as f64) * scale_x).floor() as i64;
                    let sx1 = (((gx as f64 + 1.0) * scale_x).ceil() as i64).max(sx0 + 1);
                    let mut acc = [0u64; 4];
                    let mut cnt = 0u64;
                    for sy in sy0..sy1 {
                        let srow = sy * sw;
                        for sx in sx0..sx1 {
                            let wx = sx.rem_euclid(sw as i64) as usize;
                            let off = (srow + wx) * 4;
                            for c in 0..4 {
                                acc[c] += src_raw[off + c] as u64;
                            }
                            cnt += 1;
                        }
                    }
                    let d = gx * 4;
                    for c in 0..4 {
                        row[d + c] = ((acc[c] + cnt / 2) / cnt) as u8;
                    }
                }
            } else {
                let v = (gy as f64 + 0.5) / dst_h as f64;
                let fy = v * sh as f64 - 0.5;
                let y0i = fy.floor() as i64;
                let ty = (fy - y0i as f64) as f32;
                let y0 = y0i.clamp(0, sh as i64 - 1) as usize;
                let y1 = (y0i + 1).clamp(0, sh as i64 - 1) as usize;
                for gx in 0..dst_w {
                    let u = (gx as f64 + 0.5) / dst_w as f64;
                    let fx = u * sw as f64 - 0.5;
                    let x0i = fx.floor() as i64;
                    let tx = (fx - x0i as f64) as f32;
                    let x0 = x0i.rem_euclid(sw as i64) as usize;
                    let x1 = (x0i + 1).rem_euclid(sw as i64) as usize;

                    let o00 = (y0 * sw + x0) * 4;
                    let o10 = (y0 * sw + x1) * 4;
                    let o01 = (y1 * sw + x0) * 4;
                    let o11 = (y1 * sw + x1) * 4;
                    let d = gx * 4;
                    for c in 0..4 {
                        let top = lerp(src_raw[o00 + c] as f32, src_raw[o10 + c] as f32, tx);
                        let bot = lerp(src_raw[o01 + c] as f32, src_raw[o11 + c] as f32, tx);
                        row[d + c] = lerp(top, bot, ty).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        });
    out
}

// ---------------------------------------------------------------------------
// Procedural Base Geography & Layer Generators
// ---------------------------------------------------------------------------

struct GeoBase {
    w: usize,
    h: usize,
    eff_sdf: Vec<f32>,
    elev_m: Vec<f32>,
}

fn build_geo_base(sdf: &CoastSdf, w: usize, h: usize) -> GeoBase {
    let mountains = builtin_mountains();
    let mut eff_sdf = vec![0.0f32; w * h];
    let mut elev_m = vec![0.0f32; w * h];

    eff_sdf
        .par_chunks_mut(w)
        .zip(elev_m.par_chunks_mut(w))
        .enumerate()
        .for_each(|(gy, (sdf_row, elev_row))| {
            let v = (gy as f64 + 0.5) / h as f64;
            let lat = 90.0 - v * 180.0;
            let lat_rad = lat * (PI / 180.0);
            let sin_lat = lat_rad.sin() as f32;
            let cos_lat = lat_rad.cos() as f32;

            for gx in 0..w {
                let u = (gx as f64 + 0.5) / w as f64;
                let lng = -180.0 + u * 360.0;
                let lon_rad = lng * (PI / 180.0);
                let sx = cos_lat * lon_rad.cos() as f32;
                let sy = sin_lat;
                let sz = cos_lat * lon_rad.sin() as f32;

                let raw_sdf = sdf.sample_deg(lng, lat);
                let coast_att = 1.0 / (1.0 + (raw_sdf * 0.45) * (raw_sdf * 0.45));
                let coast_jitter = fbm3(sx * 16.0, sy * 16.0, sz * 16.0, 3) * 0.42 * coast_att;
                let es = raw_sdf + coast_jitter;
                sdf_row[gx] = es;

                if es >= 0.0 {
                    let inland = (es / 7.5).clamp(0.0, 1.0);
                    let base_land = 25.0 + inland * 320.0;
                    let hills = (fbm3(sx * 9.0, sy * 9.0, sz * 9.0, 3) * 0.5 + 0.5) * 420.0 * inland;
                    let ridge_mod = 0.55 + 0.45 * (1.0 - fbm3(sx * 22.0, sy * 22.0, sz * 22.0, 2).abs());

                    let mut mtn_add = 0.0f32;
                    for m in &mountains {
                        let dot = (sx * m.unit[0] + sy * m.unit[1] + sz * m.unit[2]).clamp(-1.0, 1.0);
                        // Fast chord-distance Gaussian approximation (exact for small angles, zero acos cost!)
                        let chord_sq = (2.0 - 2.0 * dot).max(0.0);
                        let inv_2sig2 = 0.5 / (m.sigma_rad * m.sigma_rad);
                        let arg = chord_sq * inv_2sig2;
                        if arg < 9.0 {
                            mtn_add += m.peak_m * (-arg).exp();
                        }
                    }

                    let coast_fade = smoothstep(0.0, 0.9, es);
                    let e = (base_land + (hills + mtn_add * ridge_mod) * coast_fade)
                        .clamp(1.0, EARTH_ELEV_MAX_M);
                    elev_row[gx] = e;
                } else {
                    let depth_deg = -es;
                    let shelf = smoothstep(0.0, 1.6, depth_deg);
                    let slope = smoothstep(1.2, 5.5, depth_deg);
                    let ridge = fbm3(sx * 6.5, sy * 6.5, sz * 6.5, 3) * 750.0;
                    let e = (-20.0 - shelf * 240.0 - slope * 4100.0 + ridge * slope)
                        .clamp(EARTH_ELEV_MIN_M, -1.0);
                    elev_row[gx] = e;
                }
            }
        });

    GeoBase {
        w,
        h,
        eff_sdf,
        elev_m,
    }
}

fn generate_procedural_albedo(geo: &GeoBase) -> Vec<u8> {
    let aridity_regions = builtin_aridity_regions();
    let w = geo.w;
    let h = geo.h;
    let mut out = vec![0u8; w * h * 3];

    out.par_chunks_mut(w * 3)
        .enumerate()
        .for_each(|(gy, row)| {
            let v = (gy as f64 + 0.5) / h as f64;
            let lat = 90.0 - v * 180.0;
            let abs_lat = lat.abs() as f32;
            let lat_rad = lat * (PI / 180.0);
            let sin_lat = lat_rad.sin() as f32;
            let cos_lat = lat_rad.cos() as f32;

            for gx in 0..w {
                let u = (gx as f64 + 0.5) / w as f64;
                let lng = -180.0 + u * 360.0;
                let lon_rad = lng * (PI / 180.0);
                let sx = cos_lat * lon_rad.cos() as f32;
                let sy = sin_lat;
                let sz = cos_lat * lon_rad.sin() as f32;

                let idx = gy * w + gx;
                let es = geo.eff_sdf[idx];
                let elev = geo.elev_m[idx];

                let n_macro = fbm3(sx * 5.0, sy * 5.0, sz * 5.0, 3);
                let n_detail = fbm3(sx * 19.0, sy * 19.0, sz * 19.0, 2);

                // Ocean color (depth-graded sapphire to coastal turquoise)
                let ocean_depth = ((-elev) / 5000.0).clamp(0.0, 1.0);
                let shelf_t = (1.0 - smoothstep(0.0, 0.26, ocean_depth)).clamp(0.0, 1.0);
                let deep_t = smoothstep(0.08, 0.90, ocean_depth);
                let or = lerp(15.0, 7.0, deep_t) + shelf_t * 14.0 + n_macro * 2.5;
                let og = lerp(52.0, 24.0, deep_t) + shelf_t * 44.0 + n_macro * 4.0;
                let ob = lerp(96.0, 56.0, deep_t) + shelf_t * 36.0 + n_macro * 5.0;

                // Land biome color
                let mut aridity = 0.25 * (-(abs_lat - 25.0).powi(2) / 140.0).exp() + n_macro * 0.25;
                for reg in &aridity_regions {
                    let dot = (sx * reg.unit[0] + sy * reg.unit[1] + sz * reg.unit[2]).clamp(-1.0, 1.0);
                    let chord_sq = (2.0 - 2.0 * dot).max(0.0);
                    let arg = chord_sq / (2.0 * reg.sigma_rad * reg.sigma_rad);
                    if arg < 8.0 {
                        aridity += reg.strength * (-arg).exp();
                    }
                }
                let desert_t = smoothstep(0.28, 0.85, aridity);
                let tropic_t = smoothstep(26.0, 6.0, abs_lat) * (1.0 - desert_t);
                let boreal_t = smoothstep(50.0, 67.0, abs_lat);

                // Base temperate grassland / forest
                let mut lr = 52.0 + n_detail * 12.0;
                let mut lg = 96.0 + n_detail * 14.0;
                let mut lb = 48.0 + n_detail * 8.0;

                // Blend tropical rainforest
                lr = lerp(lr, 24.0 + n_detail * 6.0, tropic_t);
                lg = lerp(lg, 68.0 + n_detail * 8.0, tropic_t);
                lb = lerp(lb, 30.0 + n_detail * 5.0, tropic_t);

                // Blend desert ochre/sand
                lr = lerp(lr, 194.0 + n_detail * 14.0, desert_t);
                lg = lerp(lg, 166.0 + n_detail * 12.0, desert_t);
                lb = lerp(lb, 122.0 + n_detail * 10.0, desert_t);

                // Blend boreal / tundra
                lr = lerp(lr, 58.0 + n_detail * 10.0, boreal_t * 0.75);
                lg = lerp(lg, 78.0 + n_detail * 10.0, boreal_t * 0.75);
                lb = lerp(lb, 62.0 + n_detail * 8.0, boreal_t * 0.75);

                // Rocky alpine transition
                let rock_t = smoothstep(1400.0, 3200.0, elev);
                lr = lerp(lr, 126.0 + n_detail * 12.0, rock_t * 0.7);
                lg = lerp(lg, 120.0 + n_detail * 12.0, rock_t * 0.7);
                lb = lerp(lb, 114.0 + n_detail * 10.0, rock_t * 0.7);

                // Polar & high-altitude snow/ice caps
                let snow_line = (4600.0 - abs_lat * 64.0).max(50.0);
                let alpine_snow = smoothstep(snow_line, snow_line + 1100.0, elev);
                let polar_snow = smoothstep(66.5, 74.0, abs_lat + n_macro * 3.0);
                let snow_t = alpine_snow.max(polar_snow);
                lr = lerp(lr, 228.0 + n_detail * 6.0, snow_t);
                lg = lerp(lg, 236.0 + n_detail * 5.0, snow_t);
                lb = lerp(lb, 244.0 + n_detail * 4.0, snow_t);

                let land_alpha = smoothstep(-0.14, 0.14, es);
                let d = gx * 3;
                row[d] = lerp(or, lr, land_alpha).round().clamp(0.0, 255.0) as u8;
                row[d + 1] = lerp(og, lg, land_alpha).round().clamp(0.0, 255.0) as u8;
                row[d + 2] = lerp(ob, lb, land_alpha).round().clamp(0.0, 255.0) as u8;
            }
        });

    out
}

fn generate_procedural_night(geo: &GeoBase) -> Vec<u8> {
    let clusters = builtin_city_clusters();
    let w = geo.w;
    let h = geo.h;
    let mut out = vec![0u8; w * h * 3];

    out.par_chunks_mut(w * 3)
        .enumerate()
        .for_each(|(gy, row)| {
            let v = (gy as f64 + 0.5) / h as f64;
            let lat = 90.0 - v * 180.0;
            let lat_rad = lat * (PI / 180.0);
            let sin_lat = lat_rad.sin() as f32;
            let cos_lat = lat_rad.cos() as f32;

            for gx in 0..w {
                let idx = gy * w + gx;
                let es = geo.eff_sdf[idx];
                if es < -0.05 {
                    continue;
                }
                let land_mask = smoothstep(-0.05, 0.12, es);

                let u = (gx as f64 + 0.5) / w as f64;
                let lng = -180.0 + u * 360.0;
                let lon_rad = lng * (PI / 180.0);
                let sx = cos_lat * lon_rad.cos() as f32;
                let sy = sin_lat;
                let sz = cos_lat * lon_rad.sin() as f32;

                let mut glow = 0.0f32;
                for c in &clusters {
                    let dot = (sx * c.unit[0] + sy * c.unit[1] + sz * c.unit[2]).clamp(-1.0, 1.0);
                    let chord_sq = (2.0 - 2.0 * dot).max(0.0);
                    let arg = chord_sq / (2.0 * c.sigma_rad * c.sigma_rad);
                    if arg < 9.0 {
                        glow += c.intensity * (-arg).exp();
                    }
                }
                if glow < 0.015 {
                    continue;
                }

                // Crisp road-corridor & urban-sprawl filament modulation on unit sphere
                let web = 0.55 + 0.45 * (1.0 - fbm3(sx * 48.0, sy * 48.0, sz * 48.0, 2).abs());
                let val = (glow * web * land_mask).clamp(0.0, 1.4);
                let strength = smoothstep(0.04, 1.15, val);
                if strength <= 0.002 {
                    continue;
                }

                let core = smoothstep(0.45, 1.0, strength);
                let r = lerp(195.0, 255.0, core) * strength;
                let g = lerp(115.0, 232.0, core) * strength;
                let b = lerp(35.0, 185.0, core) * strength;

                let d = gx * 3;
                row[d] = r.round().clamp(0.0, 255.0) as u8;
                row[d + 1] = g.round().clamp(0.0, 255.0) as u8;
                row[d + 2] = b.round().clamp(0.0, 255.0) as u8;
            }
        });

    out
}

fn generate_procedural_roughness(geo: &GeoBase, ext_elev_rgb: Option<&[u8]>) -> Vec<u8> {
    let w = geo.w;
    let h = geo.h;
    let mut out = vec![0u8; w * h * 3];

    out.par_chunks_mut(w * 3)
        .enumerate()
        .for_each(|(gy, row)| {
            let v = (gy as f64 + 0.5) / h as f64;
            let lat = 90.0 - v * 180.0;
            let abs_lat = lat.abs() as f32;
            let lat_rad = lat * (PI / 180.0);
            let sin_lat = lat_rad.sin() as f32;
            let cos_lat = lat_rad.cos() as f32;

            for gx in 0..w {
                let idx = gy * w + gx;
                let u = (gx as f64 + 0.5) / w as f64;
                let lng = -180.0 + u * 360.0;
                let lon_rad = lng * (PI / 180.0);
                let sx = cos_lat * lon_rad.cos() as f32;
                let sy = sin_lat;
                let sz = cos_lat * lon_rad.sin() as f32;

                let micro = fbm3(sx * 14.0, sy * 14.0, sz * 14.0, 2) * 8.0;
                let rough = if let Some(ext) = ext_elev_rgb {
                    // Sea level in normalized elevation encoding is ~141
                    let ev = ext[idx * 3] as f32;
                    let land_t = smoothstep(138.0, 144.0, ev);
                    lerp(40.0, 224.0, land_t) + micro
                } else {
                    let es = geo.eff_sdf[idx];
                    let elev = geo.elev_m[idx];
                    let land_t = smoothstep(-0.18, 0.18, es);
                    let ice_t = smoothstep(67.0, 74.0, abs_lat).max(smoothstep(3800.0, 5000.0, elev));
                    let land_r = lerp(228.0, 168.0, ice_t);
                    let ocean_r = 38.0 + micro * 0.5;
                    lerp(ocean_r, land_r + micro, land_t)
                };

                let val = rough.round().clamp(0.0, 255.0) as u8;
                let d = gx * 3;
                row[d] = val;
                row[d + 1] = val;
                row[d + 2] = val;
            }
        });

    out
}

fn generate_procedural_elevation(geo: &GeoBase) -> Vec<u8> {
    let w = geo.w;
    let h = geo.h;
    let span = EARTH_ELEV_MAX_M - EARTH_ELEV_MIN_M;
    let mut out = vec![0u8; w * h * 3];

    out.par_chunks_mut(w * 3)
        .enumerate()
        .for_each(|(gy, row)| {
            for gx in 0..w {
                let elev = geo.elev_m[gy * w + gx];
                let norm = ((elev - EARTH_ELEV_MIN_M) / span).clamp(0.0, 1.0);
                let val = (norm * 255.0).round() as u8;
                let d = gx * 3;
                row[d] = val;
                row[d + 1] = val;
                row[d + 2] = val;
            }
        });

    out
}

fn generate_procedural_clouds(w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];

    out.par_chunks_mut(w * 4)
        .enumerate()
        .for_each(|(gy, row)| {
            let v = (gy as f64 + 0.5) / h as f64;
            let lat = 90.0 - v * 180.0;
            let abs_lat = lat.abs() as f32;
            let lat_rad = lat * (PI / 180.0);
            let sin_lat = lat_rad.sin() as f32;
            let cos_lat = lat_rad.cos() as f32;

            // Realistic meteorological cloud belts: ITCZ (~5°), mid-latitude storm tracks (~52°), drier subtropics (~25°)
            let itcz = 0.20 * (-(abs_lat - 4.0).powi(2) / 90.0).exp();
            let storm_belt = 0.24 * (-(abs_lat - 52.0).powi(2) / 180.0).exp();
            let subtrop_dry = -0.14 * (-(abs_lat - 25.0).powi(2) / 110.0).exp();
            let belt_bias = itcz + storm_belt + subtrop_dry;

            for gx in 0..w {
                let u = (gx as f64 + 0.5) / w as f64;
                let lng = -180.0 + u * 360.0;
                let lon_rad = lng * (PI / 180.0);
                let sx = cos_lat * lon_rad.cos() as f32;
                let sy = sin_lat;
                let sz = cos_lat * lon_rad.sin() as f32;

                // Domain-warped 3D unit-sphere synoptic cloud bands (strictly seamless at ±180° and poles)
                let wx = fbm3(sx * 1.8 + 3.1, sy * 1.8, sz * 1.8, 2) * 0.30;
                let wy = fbm3(sx * 1.8, sy * 1.8 + 5.7, sz * 1.8, 2) * 0.30;
                let wz = fbm3(sx * 1.8, sy * 1.8, sz * 1.8 + 9.3, 2) * 0.30;
                let base = fbm3((sx + wx) * 2.8, (sy + wy) * 2.8, (sz + wz) * 2.8, 3);

                let density = smoothstep(0.05, 0.68, base + belt_bias);
                let alpha = (density * 225.0).round().clamp(0.0, 230.0) as u8;
                let d = gx * 4;
                row[d] = alpha;
                row[d + 1] = alpha;
                row[d + 2] = alpha;
                row[d + 3] = alpha;
            }
        });

    out
}

// ---------------------------------------------------------------------------
// Pyramid Downsampling & Parallel Lossless WebP Tile Writing
// ---------------------------------------------------------------------------

fn downsample_2x(src: &[u8], src_w: usize, src_h: usize, channels: usize) -> Vec<u8> {
    let dst_w = src_w / 2;
    let dst_h = src_h / 2;
    let mut dst = vec![0u8; dst_w * dst_h * channels];

    dst.par_chunks_mut(dst_w * channels)
        .enumerate()
        .for_each(|(dy, row)| {
            let sy0 = dy * 2;
            let sy1 = sy0 + 1;
            for dx in 0..dst_w {
                let sx0 = dx * 2;
                let sx1 = sx0 + 1;
                let o00 = (sy0 * src_w + sx0) * channels;
                let o10 = (sy0 * src_w + sx1) * channels;
                let o01 = (sy1 * src_w + sx0) * channels;
                let o11 = (sy1 * src_w + sx1) * channels;
                let d = dx * channels;
                for c in 0..channels {
                    let sum = src[o00 + c] as u32
                        + src[o10 + c] as u32
                        + src[o01 + c] as u32
                        + src[o11 + c] as u32;
                    row[d + c] = ((sum + 2) / 4) as u8;
                }
            }
        });

    dst
}

fn encode_webp_tile(tile_buf: &[u8], tile_size: u32, channels: usize) -> Result<Vec<u8>, CoreError> {
    let color = if channels == 4 {
        ExtendedColorType::Rgba8
    } else {
        ExtendedColorType::Rgb8
    };
    let mut encoded = Vec::with_capacity((tile_size * tile_size) as usize);
    WebPEncoder::new_lossless(&mut encoded)
        .write_image(tile_buf, tile_size, tile_size, color)
        .map_err(|e| CoreError::Protocol(format!("WebP encode failed: {e}")))?;
    Ok(encoded)
}

fn write_layer_pyramid(
    out_dir: &Path,
    layer: &str,
    max_zoom: u8,
    tile_size: u32,
    channels: usize,
    mut current_buf: Vec<u8>,
) -> Result<usize, CoreError> {
    let ts = tile_size as usize;
    let mut tiles_written = 0usize;

    for z in (0..=max_zoom).rev() {
        let (cols, rows) = tile_grid_dims(z);
        let global_w = cols * ts;
        let global_h = rows * ts;
        let z_dir = out_dir.join(format!("{layer}/z{z}"));
        fs::create_dir_all(&z_dir)?;

        let coords: Vec<(usize, usize)> = (0..rows)
            .flat_map(|ty| (0..cols).map(move |tx| (tx, ty)))
            .collect();

        coords.par_iter().try_for_each(|&(tx, ty)| -> Result<(), CoreError> {
            let mut tile_buf = vec![0u8; ts * ts * channels];
            let x_off = tx * ts;
            let y_off = ty * ts;
            for py in 0..ts {
                let src_start = ((y_off + py) * global_w + x_off) * channels;
                let dst_start = py * ts * channels;
                let row_len = ts * channels;
                tile_buf[dst_start..dst_start + row_len]
                    .copy_from_slice(&current_buf[src_start..src_start + row_len]);
            }
            let webp = encode_webp_tile(&tile_buf, tile_size, channels)?;
            fs::write(z_dir.join(format!("{tx}_{ty}.webp")), webp)?;
            Ok(())
        })?;

        tiles_written += coords.len();

        if z > 0 {
            current_buf = downsample_2x(&current_buf, global_w, global_h, channels);
        }
    }

    Ok(tiles_written)
}

fn collect_relative_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), CoreError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        let ft = entry.file_type()?;
        if ft.is_symlink() {
            return Err(CoreError::Verify(format!(
                "symlink rejected in earth output dir: {}",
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
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Public Entry Point
// ---------------------------------------------------------------------------

/// Builds the 100% self-hosted Earth globe macro dataset (`albedo`, `night`, `roughness`,
/// `elevation`, `clouds` WebP tile pyramids for `z0..=max_zoom` + `boundaries.e2d` +
/// `dataset.json` + `build-manifest.json`).
pub fn build_earth_macro<F>(
    cfg: &EarthMacroConfig,
    progress_cb: F,
) -> Result<EarthMacroSummary, CoreError>
where
    F: Fn(ExtractProgress) + Send + Sync,
{
    if cfg.out_dir.as_os_str().is_empty() {
        return Err(CoreError::InvalidInput("out_dir must not be empty".into()));
    }
    if cfg.max_zoom > 5 {
        return Err(CoreError::InvalidInput(format!(
            "max_zoom {} exceeds supported maximum 5",
            cfg.max_zoom
        )));
    }
    if cfg.tile_size < 16 || cfg.tile_size > 1024 || !cfg.tile_size.is_multiple_of(2) {
        return Err(CoreError::InvalidInput(format!(
            "tile_size {} must be an even integer in 16..=1024",
            cfg.tile_size
        )));
    }

    let build_id = cfg
        .build_id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "earth-local".to_string());
    validate_build_id(&build_id)?;

    fs::create_dir_all(&cfg.out_dir)?;
    for layer in EARTH_LAYERS {
        let p = cfg.out_dir.join(layer);
        if p.exists() {
            fs::remove_dir_all(&p)?;
        }
    }
    let old_boundaries = cfg.out_dir.join("boundaries.e2d");
    if old_boundaries.exists() {
        fs::remove_file(&old_boundaries)?;
    }

    // 1. Load & emit boundaries.e2d (degree-space E2D1)
    progress_cb(ExtractProgress {
        phase: "boundaries".to_string(),
        current: 0,
        total: 1,
        message: "Building global coastlines, borders, and world labels (boundaries.e2d)".to_string(),
    });
    let boundary_data = load_boundaries(cfg.boundaries_geojson.as_deref(), cfg.strict_real_data)?;
    let e2d_tile = E2dTile {
        version: 1,
        zoom: 0,
        flags: EARTH_E2D_FLAG_WGS84_DEGREES,
        tile_x: 0,
        tile_y: 0,
        origin_x: -180.0,
        origin_z: -90.0,
        extent_m: 360.0,
        roads: boundary_data.borders,
        polys: boundary_data.polys,
        labels: boundary_data.labels,
    };
    let boundary_polygons = e2d_tile.polys.len();
    let boundary_polylines = e2d_tile.roads.len();
    let boundary_labels = e2d_tile.labels.len();
    let e2d_bytes = encode_e2d(&e2d_tile)?;
    fs::write(cfg.out_dir.join("boundaries.e2d"), e2d_bytes)?;

    progress_cb(ExtractProgress {
        phase: "boundaries".to_string(),
        current: 1,
        total: 1,
        message: format!(
            "Wrote boundaries.e2d ({boundary_polygons} polygons, {boundary_polylines} borders, {boundary_labels} labels)"
        ),
    });

    // 2. Build shared geographic SDF & elevation base at max_zoom resolution
    let (max_cols, max_rows) = tile_grid_dims(cfg.max_zoom);
    let global_w = max_cols * cfg.tile_size as usize;
    let global_h = max_rows * cfg.tile_size as usize;

    let need_geo_base = cfg.albedo_src.is_none()
        || cfg.night_src.is_none()
        || cfg.elevation_src.is_none();

    let geo_base = if need_geo_base {
        progress_cb(ExtractProgress {
            phase: "geography".to_string(),
            current: 0,
            total: 1,
            message: format!("Synthesizing global coastline SDF & elevation ({global_w}x{global_h})"),
        });
        let poly_points: Vec<Vec<[f32; 2]>> = e2d_tile
            .polys
            .iter()
            .filter(|p| p.kind == 4)
            .map(|p| p.points.clone())
            .collect();
        let sdf = CoastSdf::build(&poly_points, !boundary_data.used_external_polys);
        let base = build_geo_base(&sdf, global_w, global_h);
        progress_cb(ExtractProgress {
            phase: "geography".to_string(),
            current: 1,
            total: 1,
            message: "Synthesized global elevation and coastline SDF".to_string(),
        });
        Some(base)
    } else {
        None
    };

    // 3. Produce & write WebP tile pyramids for all 5 layers
    let completed_layers = AtomicUsize::new(0);
    let mut total_tiles = 0usize;

    // 3a. Albedo
    progress_cb(ExtractProgress {
        phase: "tiles".to_string(),
        current: 0,
        total: EARTH_LAYERS.len(),
        message: "Building albedo WebP pyramid".to_string(),
    });
    let albedo_buf = if let Some(src_path) = &cfg.albedo_src {
        let img = load_external_image(src_path, "albedo")?.to_rgb8();
        resample_rgb_equirectangular(&img, global_w, global_h)
    } else {
        generate_procedural_albedo(geo_base.as_ref().expect("geo_base built"))
    };
    let tiles_per_layer =
        write_layer_pyramid(&cfg.out_dir, "albedo", cfg.max_zoom, cfg.tile_size, 3, albedo_buf)?;
    total_tiles += tiles_per_layer;
    let done = completed_layers.fetch_add(1, Ordering::Relaxed) + 1;
    progress_cb(ExtractProgress {
        phase: "tiles".to_string(),
        current: done,
        total: EARTH_LAYERS.len(),
        message: format!("Wrote albedo ({tiles_per_layer} WebP tiles)"),
    });

    // 3b. Night
    let night_buf = if let Some(src_path) = &cfg.night_src {
        let img = load_external_image(src_path, "night")?.to_rgb8();
        resample_rgb_equirectangular(&img, global_w, global_h)
    } else {
        generate_procedural_night(geo_base.as_ref().expect("geo_base built"))
    };
    let n = write_layer_pyramid(&cfg.out_dir, "night", cfg.max_zoom, cfg.tile_size, 3, night_buf)?;
    total_tiles += n;
    let done = completed_layers.fetch_add(1, Ordering::Relaxed) + 1;
    progress_cb(ExtractProgress {
        phase: "tiles".to_string(),
        current: done,
        total: EARTH_LAYERS.len(),
        message: format!("Wrote night ({n} WebP tiles)"),
    });

    // 3c. Elevation (computed before roughness so external elevation can inform ocean/land roughness mask)
    let ext_elev_buf = if let Some(src_path) = &cfg.elevation_src {
        let luma = load_external_image(src_path, "elevation")?.to_luma8();
        let mut rgb = image::RgbImage::new(luma.width(), luma.height());
        for (p_in, p_out) in luma.pixels().zip(rgb.pixels_mut()) {
            let v = p_in.0[0];
            *p_out = image::Rgb([v, v, v]);
        }
        Some(resample_rgb_equirectangular(&rgb, global_w, global_h))
    } else {
        None
    };

    // 3d. Roughness
    let roughness_buf = if let Some(ref ext_elev) = ext_elev_buf {
        let dummy = GeoBase {
            w: global_w,
            h: global_h,
            eff_sdf: Vec::new(),
            elev_m: Vec::new(),
        };
        generate_procedural_roughness(geo_base.as_ref().unwrap_or(&dummy), Some(ext_elev))
    } else {
        generate_procedural_roughness(geo_base.as_ref().expect("geo_base built"), None)
    };
    let n = write_layer_pyramid(&cfg.out_dir, "roughness", cfg.max_zoom, cfg.tile_size, 3, roughness_buf)?;
    total_tiles += n;
    let done = completed_layers.fetch_add(1, Ordering::Relaxed) + 1;
    progress_cb(ExtractProgress {
        phase: "tiles".to_string(),
        current: done,
        total: EARTH_LAYERS.len(),
        message: format!("Wrote roughness ({n} WebP tiles)"),
    });

    // Write Elevation now
    let elevation_buf = match ext_elev_buf {
        Some(buf) => buf,
        None => generate_procedural_elevation(geo_base.as_ref().expect("geo_base built")),
    };
    let n = write_layer_pyramid(&cfg.out_dir, "elevation", cfg.max_zoom, cfg.tile_size, 3, elevation_buf)?;
    total_tiles += n;
    let done = completed_layers.fetch_add(1, Ordering::Relaxed) + 1;
    progress_cb(ExtractProgress {
        phase: "tiles".to_string(),
        current: done,
        total: EARTH_LAYERS.len(),
        message: format!("Wrote elevation ({n} WebP tiles)"),
    });

    // 3e. Clouds (RGBA8 where R=G=B=A=opacity for maximum M2 shader compatibility)
    let clouds_buf = if let Some(src_path) = &cfg.clouds_src {
        let mut rgba = load_external_image(src_path, "clouds")?.to_rgba8();
        let all_opaque = rgba.pixels().all(|p| p.0[3] == 255);
        if all_opaque {
            for p in rgba.pixels_mut() {
                let lum = p.0[0].max(p.0[1]).max(p.0[2]);
                p.0 = [lum, lum, lum, lum];
            }
        }
        resample_rgba_equirectangular(&rgba, global_w, global_h)
    } else {
        generate_procedural_clouds(global_w, global_h)
    };
    let n = write_layer_pyramid(&cfg.out_dir, "clouds", cfg.max_zoom, cfg.tile_size, 4, clouds_buf)?;
    total_tiles += n;
    let done = completed_layers.fetch_add(1, Ordering::Relaxed) + 1;
    progress_cb(ExtractProgress {
        phase: "tiles".to_string(),
        current: done,
        total: EARTH_LAYERS.len(),
        message: format!("Wrote clouds ({n} WebP tiles)"),
    });

    // 4. Write dataset.json
    let layers_vec: Vec<String> = EARTH_LAYERS.iter().map(|s| (*s).to_string()).collect();
    let ds_meta = EarthDatasetMetadata {
        id: "earth".to_string(),
        build_id: build_id.clone(),
        projection: "wgs84_equirectangular".to_string(),
        tile_size: cfg.tile_size,
        max_zoom: cfg.max_zoom,
        layers: layers_vec.clone(),
        boundaries: "boundaries.e2d".to_string(),
        bounds_wgs84: [-180.0, -90.0, 180.0, 90.0],
        boundaries_coord_space: Some(EarthBoundariesCoordSpace {
            units: "wgs84_degrees".to_string(),
            origin_lng: -180.0,
            origin_lat: -90.0,
            extent_deg: 360.0,
        }),
        elevation_range_m: Some([EARTH_ELEV_MIN_M, EARTH_ELEV_MAX_M]),
    };
    fs::write(
        cfg.out_dir.join("dataset.json"),
        serde_json::to_vec_pretty(&ds_meta)
            .map_err(|e| CoreError::Protocol(format!("serialize earth dataset.json: {e}")))?,
    )?;

    // 5. Hash all output files and write build-manifest.json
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
        dataset: "earth".to_string(),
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
            "Built earth macro dataset ({total_tiles} WebP tiles, {total_files} files, {total_bytes} bytes)"
        ),
    });

    Ok(EarthMacroSummary {
        dataset: "earth".to_string(),
        build_id,
        max_zoom: cfg.max_zoom,
        tile_size: cfg.tile_size,
        layers: layers_vec,
        tiles_per_layer,
        total_tiles,
        boundary_polygons,
        boundary_polylines,
        boundary_labels,
        total_files,
        total_bytes,
        out_dir: cfg.out_dir.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_lon_is_periodic_across_antimeridian() {
        assert!((wrap_lon(-180.0) - (-180.0)).abs() < 1e-9);
        assert!((wrap_lon(180.0) - (-180.0)).abs() < 1e-9);
        assert!((wrap_lon(181.5) - (-178.5)).abs() < 1e-9);
        assert!((wrap_lon(-181.5) - 178.5).abs() < 1e-9);
        assert!((wrap_lon(0.0)).abs() < 1e-9);
    }

    #[test]
    fn unit_sphere_matches_at_antimeridian() {
        let a = lng_lat_to_unit_sphere(-180.0, 42.0);
        let b = lng_lat_to_unit_sphere(180.0, 42.0);
        for i in 0..3 {
            assert!((a[i] - b[i]).abs() < 1e-6);
        }
    }
}
