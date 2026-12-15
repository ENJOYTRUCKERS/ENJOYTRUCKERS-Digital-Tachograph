use std::collections::HashMap;

use crate::sector::{ParsedSector, ROAD_FLAG_BRIDGE, ROAD_FLAG_TUNNEL};

pub const SECTOR_SIZE_M: f32 = 4000.0;

#[derive(Debug, Clone)]
pub struct LandMask {
    pub width: u32,
    pub height: u32,
    pub min_x: f32,
    pub min_z: f32,
    pub max_x: f32,
    pub max_z: f32,
    /// `1` = land, `0` = ocean (row-major `y * width + x`)
    pub land_bits: Vec<u8>,
}

impl LandMask {
    pub fn is_ocean(&self, wx: f32, wz: f32) -> bool {
        self.ocean_fraction_3x3(wx, wz) >= 0.5
    }

    /// Samples a 3x3 pixel kernel around `(wx, wz)` returning ocean fraction in `0.0..=1.0`
    /// so coastlines transition smoothly without jagged stair-stepping.
    pub fn ocean_fraction_3x3(&self, wx: f32, wz: f32) -> f32 {
        if self.width == 0 || self.height == 0 || self.land_bits.is_empty() {
            return 0.0;
        }
        let u = (wx - self.min_x) / (self.max_x - self.min_x);
        let v = (wz - self.min_z) / (self.max_z - self.min_z);
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return 0.0;
        }
        let px = ((u * self.width as f32).floor() as i32).clamp(0, self.width as i32 - 1);
        let py = ((v * self.height as f32).floor() as i32).clamp(0, self.height as i32 - 1);
        let mut ocean = 0u32;
        let mut total = 0u32;
        for dy in -1..=1 {
            let yy = (py + dy).clamp(0, self.height as i32 - 1) as usize;
            for dx in -1..=1 {
                let xx = (px + dx).clamp(0, self.width as i32 - 1) as usize;
                let bit = self
                    .land_bits
                    .get(yy * self.width as usize + xx)
                    .copied()
                    .unwrap_or(1);
                if bit == 0 {
                    ocean += 1;
                }
                total += 1;
            }
        }
        ocean as f32 / total.max(1) as f32
    }
}

pub trait DemSampler: Send + Sync {
    fn sample_elev_m(&self, wx: f32, wz: f32) -> Option<f32>;
}

#[derive(Debug, Clone)]
pub struct TerrainGrid {
    pub grid_size: u16,
    pub dem_blend_weight: u8,
    pub heights: Vec<f32>,
    pub biomes: Vec<u8>,
}

struct SpatialSamples {
    cell_size: f32,
    buckets: HashMap<(i32, i32), Vec<[f32; 3]>>,
    all: Vec<[f32; 3]>,
}

impl SpatialSamples {
    fn new(cell_size: f32, points: Vec<[f32; 3]>) -> Self {
        let mut buckets: HashMap<(i32, i32), Vec<[f32; 3]>> = HashMap::new();
        for &p in &points {
            let cx = (p[0] / cell_size).floor() as i32;
            let cz = (p[2] / cell_size).floor() as i32;
            buckets.entry((cx, cz)).or_default().push(p);
        }
        Self {
            cell_size,
            buckets,
            all: points,
        }
    }

    fn nearest_k(&self, wx: f32, wz: f32, k: usize, max_ring: i32) -> Vec<(f32, f32)> {
        if self.all.is_empty() {
            return Vec::new();
        }
        let cx = (wx / self.cell_size).floor() as i32;
        let cz = (wz / self.cell_size).floor() as i32;
        let mut cands: Vec<(f32, f32)> = Vec::with_capacity(k * 4);

        for ring in 0..=max_ring {
            for dz in -ring..=ring {
                for dx in -ring..=ring {
                    if ring > 0 && dx.abs() != ring && dz.abs() != ring {
                        continue;
                    }
                    if let Some(list) = self.buckets.get(&(cx + dx, cz + dz)) {
                        for p in list {
                            let d2 = (wx - p[0]).powi(2) + (wz - p[2]).powi(2);
                            cands.push((d2, p[1]));
                        }
                    }
                }
            }
            if cands.len() >= k && ring >= 1 {
                break;
            }
        }

        if cands.is_empty() {
            // Coarse fallback for sparse sectors
            let step = (self.all.len() / 256).max(1);
            for p in self.all.iter().step_by(step) {
                let d2 = (wx - p[0]).powi(2) + (wz - p[2]).powi(2);
                cands.push((d2, p[1]));
            }
        }

        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        cands.truncate(k);
        cands
    }

    fn min_elev_within(&self, wx: f32, wz: f32, radius: f32) -> Option<f32> {
        if self.all.is_empty() {
            return None;
        }
        let r2 = radius * radius;
        let ring = (radius / self.cell_size).ceil() as i32;
        let cx = (wx / self.cell_size).floor() as i32;
        let cz = (wz / self.cell_size).floor() as i32;
        let mut best: Option<f32> = None;

        for dz in -ring..=ring {
            for dx in -ring..=ring {
                if let Some(list) = self.buckets.get(&(cx + dx, cz + dz)) {
                    for p in list {
                        let d2 = (wx - p[0]).powi(2) + (wz - p[2]).powi(2);
                        if d2 <= r2 {
                            best = Some(match best {
                                Some(prev) => prev.min(p[1]),
                                None => p[1],
                            });
                        }
                    }
                }
            }
        }
        best
    }

    fn min_dist_within(&self, wx: f32, wz: f32, radius: f32) -> Option<f32> {
        if self.all.is_empty() {
            return None;
        }
        let r2 = radius * radius;
        let ring = (radius / self.cell_size).ceil() as i32;
        let cx = (wx / self.cell_size).floor() as i32;
        let cz = (wz / self.cell_size).floor() as i32;
        let mut best_d2: Option<f32> = None;

        for dz in -ring..=ring {
            for dx in -ring..=ring {
                if let Some(list) = self.buckets.get(&(cx + dx, cz + dz)) {
                    for p in list {
                        let d2 = (wx - p[0]).powi(2) + (wz - p[2]).powi(2);
                        if d2 <= r2 {
                            best_d2 = Some(match best_d2 {
                                Some(prev) => prev.min(d2),
                                None => d2,
                            });
                        }
                    }
                }
            }
        }
        best_d2.map(f32::sqrt)
    }
}

/// Smooth deterministic procedural distant hills in world coordinates (continuous across sector borders!).
fn procedural_hill_offset(wx: f32, wz: f32) -> f32 {
    let a = (wx * 0.0011 + wz * 0.0007).sin() * (wz * 0.0013 - wx * 0.0005).cos();
    let b = (wx * 0.0027 - wz * 0.0021).sin() * 0.4;
    (a + b) * 18.0
}

fn normalize_biome_rgba8(grass: f32, forest: f32, rock: f32, urban: f32) -> [u8; 4] {
    let w = [
        grass.max(0.0),
        forest.max(0.0),
        rock.max(0.0),
        urban.max(0.0),
    ];
    let sum: f32 = w.iter().sum();
    if sum <= 1e-6 {
        return [255, 0, 0, 0];
    }
    let scaled: [f32; 4] = [
        w[0] / sum * 255.0,
        w[1] / sum * 255.0,
        w[2] / sum * 255.0,
        w[3] / sum * 255.0,
    ];
    let mut out = [
        scaled[0].floor() as u8,
        scaled[1].floor() as u8,
        scaled[2].floor() as u8,
        scaled[3].floor() as u8,
    ];
    let mut rem = 255i32 - (out[0] as i32 + out[1] as i32 + out[2] as i32 + out[3] as i32);
    // Distribute rounding remainder to largest fractional parts
    let mut order = [0usize, 1, 2, 3];
    order.sort_by(|&a, &b| {
        let fa = scaled[a] - out[a] as f32;
        let fb = scaled[b] - out[b] as f32;
        fb.total_cmp(&fa)
    });
    let mut i = 0;
    while rem > 0 {
        let idx = order[i % 4];
        out[idx] = out[idx].saturating_add(1);
        rem -= 1;
        i += 1;
    }
    out
}

/// Builds a carved terrain heightfield and 4-channel biome splat grid for a sector.
/// - `grid_size`: 129 (LOD0), 65 (LOD1), 33 (LOD2), 17 (LOD3)
/// - `neighbor_samples`: boundary elevation samples from neighboring sectors for seamless inter-sector edges
/// - `dem` + `dem_blend_weight`: reserved hook for future Copernicus 30m DEM blending
pub fn build_terrain_grid(
    sector: &ParsedSector,
    neighbor_samples: &[[f32; 3]],
    grid_size: u16,
    dem: Option<&dyn DemSampler>,
    dem_blend_weight: u8,
) -> TerrainGrid {
    build_terrain_grid_with_mask(sector, neighbor_samples, grid_size, dem, dem_blend_weight, None)
}

/// Builds a carved terrain heightfield with optional coastal ocean carving via `LandMask`.
pub fn build_terrain_grid_with_mask(
    sector: &ParsedSector,
    neighbor_samples: &[[f32; 3]],
    grid_size: u16,
    dem: Option<&dyn DemSampler>,
    dem_blend_weight: u8,
    land_mask: Option<&LandMask>,
) -> TerrainGrid {
    let gs = grid_size.max(2) as usize;
    let origin_x = (sector.sx as f32 + 0.5) * SECTOR_SIZE_M;
    let origin_z = (sector.sz as f32 + 0.5) * SECTOR_SIZE_M;
    let min_x = origin_x - SECTOR_SIZE_M * 0.5;
    let min_z = origin_z - SECTOR_SIZE_M * 0.5;
    let cell_step = SECTOR_SIZE_M / (gs - 1) as f32;

    // 1. Collect elevation samples for IDW interpolation (terrain nodes + ground-level road/prefab points + neighbor border samples).
    // Bridge roads do NOT pull ground height upward!
    let mut elev_points: Vec<[f32; 3]> = Vec::new();
    elev_points.extend_from_slice(&sector.terrain_samples);
    elev_points.extend_from_slice(neighbor_samples);

    let mut carve_points: Vec<[f32; 3]> = Vec::new();
    let mut urban_points: Vec<[f32; 3]> = Vec::new();
    let mut forest_points: Vec<[f32; 3]> = Vec::new();

    for r in &sector.roads {
        let is_bridge = (r.flags & ROAD_FLAG_BRIDGE) != 0;
        let is_tunnel = (r.flags & ROAD_FLAG_TUNNEL) != 0;
        // Densify segments along road so carving has no gaps between Hermite samples
        for w in r.points.windows(2) {
            let a = w[0];
            let b = w[1];
            let dist = ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
            let sub = ((dist / 16.0).ceil() as usize).clamp(1, 24);
            for s in 0..=sub {
                let t = s as f32 / sub as f32;
                let p = [
                    a[0] + (b[0] - a[0]) * t,
                    a[1] + (b[1] - a[1]) * t,
                    a[2] + (b[2] - a[2]) * t,
                ];
                if !is_bridge && !is_tunnel {
                    carve_points.push(p);
                    elev_points.push(p);
                }
                urban_points.push(p);
            }
        }
    }

    for pf in &sector.prefabs {
        for &p in &pf.nodes {
            carve_points.push(p);
            elev_points.push(p);
            urban_points.push(p);
        }
        for curve in &pf.curves {
            for &p in curve {
                carve_points.push(p);
                urban_points.push(p);
            }
        }
    }

    for b in &sector.buildings {
        urban_points.push([b.cx, b.cy, b.cz]);
    }
    for pr in &sector.props {
        if pr.kind == 0 || pr.kind == 1 {
            forest_points.push(pr.pos);
        }
    }

    // Fallback flat baseline if sector has zero elevation samples
    let default_elev = if elev_points.is_empty() {
        0.0f32
    } else {
        elev_points.iter().map(|p| p[1]).sum::<f32>() / elev_points.len() as f32
    };

    let elev_spatial = SpatialSamples::new(160.0, elev_points);
    let carve_spatial = SpatialSamples::new(48.0, carve_points);
    let urban_spatial = SpatialSamples::new(96.0, urban_points);
    let forest_spatial = SpatialSamples::new(96.0, forest_points);

    let mut heights = vec![default_elev; gs * gs];
    let carve_radius = (cell_step * 0.85).max(26.0);

    for iz in 0..gs {
        let wz = min_z + iz as f32 * cell_step;
        for ix in 0..gs {
            let wx = min_x + ix as f32 * cell_step;
            let nearest = elev_spatial.nearest_k(wx, wz, 6, 4);
            let mut h = if nearest.is_empty() {
                default_elev + procedural_hill_offset(wx, wz)
            } else {
                let min_d2 = nearest[0].0;
                let base_h = if min_d2 < 1.0 {
                    nearest[0].1
                } else {
                    let mut num = 0.0f32;
                    let mut den = 0.0f32;
                    for (d2, ey) in &nearest {
                        let w = 1.0 / (*d2 + 16.0);
                        num += w * *ey;
                        den += w;
                    }
                    num / den
                };
                // Smoothly blend procedural distant hills beyond 180m from any road/terrain corridor
                let dist = min_d2.sqrt();
                if dist > 180.0 {
                    let t = ((dist - 180.0) / 450.0).clamp(0.0, 1.0);
                    let smooth = t * t * (3.0 - 2.0 * t);
                    base_h + procedural_hill_offset(wx, wz) * smooth
                } else {
                    base_h
                }
            };

            // Reserved DEM blend hook
            if dem_blend_weight > 0 {
                if let Some(sampler) = dem {
                    if let Some(dem_h) = sampler.sample_elev_m(wx, wz) {
                        let alpha = dem_blend_weight as f32 / 255.0;
                        h = h * (1.0 - alpha) + dem_h * alpha;
                    }
                }
            }

            // Strict road & prefab carving pass + smooth coastal ocean transition
            if let Some(min_road_y) = carve_spatial.min_elev_within(wx, wz, carve_radius) {
                h = h.min(min_road_y - 0.5);
            } else if let Some(mask) = land_mask {
                let near_dist = nearest.first().map(|n| n.0.sqrt()).unwrap_or(9999.0);
                let road_dist = carve_spatial.min_dist_within(wx, wz, 220.0).unwrap_or(220.0);
                if near_dist > 75.0 && road_dist > 90.0 {
                    let frac = mask.ocean_fraction_3x3(wx, wz);
                    if frac > 0.05 {
                        let t_road = ((road_dist - 90.0) / 130.0).clamp(0.0, 1.0);
                        let smooth_road = t_road * t_road * (3.0 - 2.0 * t_road);
                        h = h.min(-3.5 * frac * smooth_road);
                    }
                }
            }

            heights[iz * gs + ix] = h;
        }
    }

    // 2. Compute 4-channel RGBA8 biome weights (R=grass, G=forest/soil, B=rock/cliff, A=urban/sand)
    let mut biomes = Vec::with_capacity(gs * gs * 4);
    for iz in 0..gs {
        let wz = min_z + iz as f32 * cell_step;
        let iz_prev = iz.saturating_sub(1);
        let iz_next = (iz + 1).min(gs - 1);
        for ix in 0..gs {
            let wx = min_x + ix as f32 * cell_step;
            let ix_prev = ix.saturating_sub(1);
            let ix_next = (ix + 1).min(gs - 1);

            let dhdx = (heights[iz * gs + ix_next] - heights[iz * gs + ix_prev])
                / ((ix_next - ix_prev).max(1) as f32 * cell_step);
            let dhdz = (heights[iz_next * gs + ix] - heights[iz_prev * gs + ix])
                / ((iz_next - iz_prev).max(1) as f32 * cell_step);
            let slope = (dhdx * dhdx + dhdz * dhdz).sqrt();

            let rock = ((slope - 0.25) / 0.45).clamp(0.0, 1.0);
            // Tight 14m road shoulder blend (avoids ugly 85m grey halo across countryside)
            let urban = match urban_spatial.min_dist_within(wx, wz, 14.0) {
                Some(d) => (1.0 - d / 14.0).clamp(0.0, 1.0) * 0.55,
                None => 0.0,
            };
            let forest = match forest_spatial.min_dist_within(wx, wz, 110.0) {
                Some(d) => (1.0 - d / 110.0).clamp(0.0, 1.0) * 0.75,
                None => {
                    // Subtle deterministic woodland patches in distant hills
                    let patch = ((wx * 0.0031).sin() * (wz * 0.0029).cos() * 0.5 + 0.5).clamp(0.0, 1.0);
                    patch * 0.3
                }
            };
            let grass = (1.0 - rock * 0.8 - urban * 0.7 - forest * 0.5).max(0.1);

            let px = normalize_biome_rgba8(grass, forest, rock, urban);
            biomes.extend_from_slice(&px);
        }
    }

    TerrainGrid {
        grid_size: gs as u16,
        dem_blend_weight,
        heights,
        biomes,
    }
}

/// Downsamples an existing higher-resolution TerrainGrid (e.g. 129x129 -> 65x65 -> 33x33 -> 17x17)
/// cleanly in O(gs^2) while keeping exact border vertices identical across LODs!
pub fn downsample_terrain_grid(src: &TerrainGrid, target_grid_size: u16) -> TerrainGrid {
    let src_gs = src.grid_size as usize;
    let dst_gs = target_grid_size.max(2) as usize;
    if src_gs == dst_gs {
        return src.clone();
    }
    let mut heights = Vec::with_capacity(dst_gs * dst_gs);
    let mut biomes = Vec::with_capacity(dst_gs * dst_gs * 4);
    for iz in 0..dst_gs {
        let sz = (iz * (src_gs - 1) + (dst_gs - 1) / 2) / (dst_gs - 1);
        for ix in 0..dst_gs {
            let sx = (ix * (src_gs - 1) + (dst_gs - 1) / 2) / (dst_gs - 1);
            let idx = sz * src_gs + sx;
            heights.push(src.heights[idx]);
            let b_off = idx * 4;
            biomes.extend_from_slice(&src.biomes[b_off..b_off + 4]);
        }
    }
    TerrainGrid {
        grid_size: dst_gs as u16,
        dem_blend_weight: src.dem_blend_weight,
        heights,
        biomes,
    }
}
