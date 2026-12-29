use std::collections::{HashMap, HashSet};

use rayon::prelude::*;

use crate::hashfs::VirtualFs;
use crate::sii::SiiDefs;

#[derive(Debug, Clone)]
pub struct PpdNode {
    pub pos: [f32; 3],
    pub dir: [f32; 3],
}

#[derive(Debug, Clone)]
pub struct PpdNavCurve {
    pub start_pos: [f32; 3],
    pub end_pos: [f32; 3],
    pub start_rot: [f32; 4], // [w, x, y, z]
    pub end_rot: [f32; 4],
    pub length: f32,
}

#[derive(Debug, Clone)]
pub struct PpdSpawnPoint {
    pub pos: [f32; 3],
    pub spawn_type: u32,
}

#[derive(Debug, Clone)]
pub struct PpdMapPoint {
    pub map_flags: u32,
    pub visual_flags: u32,
    pub pos: [f32; 3],
    pub neighbours: [i32; 6],
    pub neighbour_count: usize,
}

#[derive(Debug, Clone)]
pub struct PpdSign {
    pub sign_token_raw: u64,
    pub pos: [f32; 3],
    pub rot: [f32; 4], // [w, x, y, z]
}

#[derive(Debug, Clone)]
pub struct PpdSemaphore {
    pub pos: [f32; 3],
    pub rot: [f32; 4], // [w, x, y, z]
    pub sem_type: u32,
    pub sem_id: u32,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedPpd {
    pub nodes: Vec<PpdNode>,
    pub nav_curves: Vec<PpdNavCurve>,
    pub signs: Vec<PpdSign>,
    pub semaphores: Vec<PpdSemaphore>,
    pub spawn_points: Vec<PpdSpawnPoint>,
    pub map_points: Vec<PpdMapPoint>,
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
fn r_f32(b: &[u8], off: usize) -> Option<f32> {
    let s = b.get(off..off + 4)?;
    Some(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Parses an ETS2/ATS `.ppd` prefab descriptor binary (v21..v25).
pub fn parse_ppd(data: &[u8]) -> Option<ParsedPpd> {
    if data.len() < 96 {
        return None;
    }
    let ver = r_u32(data, 0)?;
    if !(21..=26).contains(&ver) {
        return None;
    }

    let node_cnt = r_u32(data, 4)? as usize;
    let curve_cnt = r_u32(data, 8)? as usize;
    let sign_cnt = r_u32(data, 12)? as usize;
    let sem_cnt = r_u32(data, 16)? as usize;
    let spawn_cnt = r_u32(data, 20)? as usize;
    let mp_cnt = r_u32(data, 32)? as usize;

    let node_off = r_u32(data, 48)? as usize;
    let curve_off = r_u32(data, 52)? as usize;
    let sign_off = r_u32(data, 56)? as usize;
    let sem_off = r_u32(data, 60)? as usize;
    let spawn_off = r_u32(data, 64)? as usize;
    let terrain_pos_off = r_u32(data, 68)? as usize;
    let mp_off = r_u32(data, 80)? as usize;
    let trig_off = r_u32(data, 84)? as usize;

    let mut out = ParsedPpd::default();

    // Nodes (stride 104B in v21..v25)
    if node_cnt > 0 && node_off < curve_off && curve_off <= data.len() {
        let stride = (curve_off - node_off) / node_cnt;
        if stride >= 40 {
            for i in 0..node_cnt {
                let o = node_off + i * stride;
                if o + 40 > data.len() {
                    break;
                }
                let pos = [
                    r_f32(data, o + 16).unwrap_or(0.0),
                    r_f32(data, o + 20).unwrap_or(0.0),
                    r_f32(data, o + 24).unwrap_or(0.0),
                ];
                let dir = [
                    r_f32(data, o + 28).unwrap_or(0.0),
                    r_f32(data, o + 32).unwrap_or(0.0),
                    r_f32(data, o + 36).unwrap_or(-1.0),
                ];
                if pos.iter().all(|v| v.is_finite()) && dir.iter().all(|v| v.is_finite()) {
                    out.nodes.push(PpdNode { pos, dir });
                }
            }
        }
    }

    // NavCurves (stride 132B in v25, >= 120B in v21+)
    if curve_cnt > 0 && curve_off < sign_off && sign_off <= data.len() {
        let stride = (sign_off - curve_off) / curve_cnt;
        if stride >= 76 {
            for i in 0..curve_cnt {
                let o = curve_off + i * stride;
                if o + 76 > data.len() {
                    break;
                }
                let sp = [
                    r_f32(data, o + 16).unwrap_or(0.0),
                    r_f32(data, o + 20).unwrap_or(0.0),
                    r_f32(data, o + 24).unwrap_or(0.0),
                ];
                let ep = [
                    r_f32(data, o + 28).unwrap_or(0.0),
                    r_f32(data, o + 32).unwrap_or(0.0),
                    r_f32(data, o + 36).unwrap_or(0.0),
                ];
                let sr = [
                    r_f32(data, o + 40).unwrap_or(1.0),
                    r_f32(data, o + 44).unwrap_or(0.0),
                    r_f32(data, o + 48).unwrap_or(0.0),
                    r_f32(data, o + 52).unwrap_or(0.0),
                ];
                let er = [
                    r_f32(data, o + 56).unwrap_or(1.0),
                    r_f32(data, o + 60).unwrap_or(0.0),
                    r_f32(data, o + 64).unwrap_or(0.0),
                    r_f32(data, o + 68).unwrap_or(0.0),
                ];
                let length = r_f32(data, o + 72).unwrap_or(0.0);
                if sp.iter().all(|v| v.is_finite() && v.abs() < 5000.0)
                    && ep.iter().all(|v| v.is_finite() && v.abs() < 5000.0)
                {
                    out.nav_curves.push(PpdNavCurve {
                        start_pos: sp,
                        end_pos: ep,
                        start_rot: sr,
                        end_rot: er,
                        length,
                    });
                }
            }
        }
    }

    // Signs (v21..v26: token(8), pos(12), rot(16), model(8) => stride >= 44B)
    if sign_cnt > 0 && sign_off < sem_off && sem_off <= data.len() {
        let stride = (sem_off - sign_off) / sign_cnt;
        if stride >= 36 {
            for i in 0..sign_cnt {
                let o = sign_off + i * stride;
                if o + 36 > data.len() {
                    break;
                }
                let sign_token_raw = u64::from_le_bytes([
                    data[o], data[o + 1], data[o + 2], data[o + 3],
                    data[o + 4], data[o + 5], data[o + 6], data[o + 7],
                ]);
                let pos = [
                    r_f32(data, o + 8).unwrap_or(0.0),
                    r_f32(data, o + 12).unwrap_or(0.0),
                    r_f32(data, o + 16).unwrap_or(0.0),
                ];
                let rot = [
                    r_f32(data, o + 20).unwrap_or(1.0),
                    r_f32(data, o + 24).unwrap_or(0.0),
                    r_f32(data, o + 28).unwrap_or(0.0),
                    r_f32(data, o + 32).unwrap_or(0.0),
                ];
                if pos.iter().all(|v| v.is_finite() && v.abs() < 5000.0) {
                    out.signs.push(PpdSign { sign_token_raw, pos, rot });
                }
            }
        }
    }

    // Semaphores (v21..v26: pos(12), rot(16), type(4), id(4) => stride >= 36B)
    if sem_cnt > 0 && sem_off < spawn_off && spawn_off <= data.len() {
        let stride = (spawn_off - sem_off) / sem_cnt;
        if stride >= 32 {
            for i in 0..sem_cnt {
                let o = sem_off + i * stride;
                if o + 32 > data.len() {
                    break;
                }
                let pos = [
                    r_f32(data, o).unwrap_or(0.0),
                    r_f32(data, o + 4).unwrap_or(0.0),
                    r_f32(data, o + 8).unwrap_or(0.0),
                ];
                let rot = [
                    r_f32(data, o + 12).unwrap_or(1.0),
                    r_f32(data, o + 16).unwrap_or(0.0),
                    r_f32(data, o + 20).unwrap_or(0.0),
                    r_f32(data, o + 24).unwrap_or(0.0),
                ];
                let sem_type = r_u32(data, o + 28).unwrap_or(0);
                let sem_id = if stride >= 36 && o + 36 <= data.len() {
                    r_u32(data, o + 32).unwrap_or(0)
                } else {
                    0
                };
                if pos.iter().all(|v| v.is_finite() && v.abs() < 5000.0) {
                    out.semaphores.push(PpdSemaphore { pos, rot, sem_type, sem_id });
                }
            }
        }
    }

    // SpawnPoints (stride 36B)
    if spawn_cnt > 0 && spawn_off < terrain_pos_off && terrain_pos_off <= data.len() {
        let stride = (terrain_pos_off - spawn_off) / spawn_cnt;
        if stride >= 32 {
            for i in 0..spawn_cnt {
                let o = spawn_off + i * stride;
                if o + 32 > data.len() {
                    break;
                }
                let pos = [
                    r_f32(data, o).unwrap_or(0.0),
                    r_f32(data, o + 4).unwrap_or(0.0),
                    r_f32(data, o + 8).unwrap_or(0.0),
                ];
                let spawn_type = r_u32(data, o + 28).unwrap_or(0);
                if pos.iter().all(|v| v.is_finite() && v.abs() < 5000.0) {
                    out.spawn_points.push(PpdSpawnPoint { pos, spawn_type });
                }
            }
        }
    }

    // MapPoints (stride 48B: mf(4), vf(4), pos(12), neighbours[6](24), neighbour_count(4))
    if mp_cnt > 0 && mp_off < trig_off && trig_off <= data.len() {
        let stride = (trig_off - mp_off) / mp_cnt;
        if stride >= 44 {
            for i in 0..mp_cnt {
                let o = mp_off + i * stride;
                if o + 44 > data.len() {
                    break;
                }
                let map_flags = r_u32(data, o).unwrap_or(0);
                let visual_flags = r_u32(data, o + 4).unwrap_or(0);
                let pos = [
                    r_f32(data, o + 8).unwrap_or(0.0),
                    r_f32(data, o + 12).unwrap_or(0.0),
                    r_f32(data, o + 16).unwrap_or(0.0),
                ];
                let neighbours = [
                    r_i32(data, o + 20).unwrap_or(-1),
                    r_i32(data, o + 24).unwrap_or(-1),
                    r_i32(data, o + 28).unwrap_or(-1),
                    r_i32(data, o + 32).unwrap_or(-1),
                    r_i32(data, o + 36).unwrap_or(-1),
                    r_i32(data, o + 40).unwrap_or(-1),
                ];
                let raw_ncnt = if stride >= 48 && o + 48 <= data.len() {
                    r_u32(data, o + 44).unwrap_or(6) as usize
                } else {
                    6usize
                };
                let neighbour_count = raw_ncnt.min(6);
                if pos.iter().all(|v| v.is_finite() && v.abs() < 5000.0) {
                    out.map_points.push(PpdMapPoint {
                        map_flags,
                        visual_flags,
                        pos,
                        neighbours,
                        neighbour_count,
                    });
                }
            }
        }
    }

    Some(out)
}

#[derive(Default)]
pub struct PpdCache {
    by_path: HashMap<String, ParsedPpd>,
}

impl PpdCache {
    pub fn load_for_defs(vfs: &VirtualFs, defs: &SiiDefs) -> Self {
        let unique_paths: Vec<String> = defs
            .prefab_ppd_paths
            .values()
            .cloned()
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let loaded: Vec<(String, ParsedPpd)> = unique_paths
            .par_iter()
            .filter_map(|p| {
                let bytes = vfs.read_file(p).ok()?;
                let ppd = parse_ppd(&bytes)?;
                Some((p.clone(), ppd))
            })
            .collect();

        Self {
            by_path: loaded.into_iter().collect(),
        }
    }

    pub fn get(&self, path: &str) -> Option<&ParsedPpd> {
        self.by_path.get(path)
    }
}

fn quat_fwd_wxyz(q: [f32; 4]) -> [f32; 3] {
    let [qw, qx, qy, qz] = q;
    let fx = -2.0 * (qx * qz + qw * qy);
    let fy = -2.0 * (qy * qz - qw * qx);
    let fz = -(1.0 - 2.0 * (qx * qx + qy * qy));
    let n = (fx * fx + fy * fy + fz * fz).sqrt();
    if n > 1e-6 {
        [fx / n, fy / n, fz / n]
    } else {
        [0.0, 0.0, -1.0]
    }
}

fn rot_y(p: [f32; 3], cos_a: f32, sin_a: f32) -> [f32; 3] {
    // Right-handed +Y CCW rotation matching atan2(-x, -z) and Three.js Quaternion(0,1,0,yaw)
    [
        p[0] * cos_a + p[2] * sin_a,
        p[1],
        -p[0] * sin_a + p[2] * cos_a,
    ]
}

#[derive(Debug, Clone)]
pub struct PpdAlignResult {
    pub curves: Vec<Vec<[f32; 3]>>,
    pub spawn_pois: Vec<([f32; 3], u8, &'static str, &'static str, &'static str)>,
    /// `(kind, avg_y, world_xz_ring)` where `kind`: `1=park/grass, 2=building_zone, 3=urban_yard, 4=farmland`.
    pub map_polys: Vec<(u8, f32, Vec<[f32; 2]>)>,
    /// `(world_pos, bearing_deg, sem_type)`
    pub semaphores: Vec<([f32; 3], f32, u32)>,
    /// `(world_pos, bearing_deg, sign_token_raw)`
    pub signs: Vec<([f32; 3], f32, u64)>,
    pub world_model_origin: [f32; 3],
    pub world_model_yaw_rad: f32,
    pub max_port_err_m: f32,
}

fn solve_rigid_2d_for_origin(
    ppd: &ParsedPpd,
    world_nodes: &[([f32; 3], [f32; 3])],
    origin_idx: usize,
) -> (f32, f32, f32) {
    let nc = ppd.nodes.len();
    let local_orig = &ppd.nodes[origin_idx];
    let (w0_pos, w0_fwd) = world_nodes[0];

    if world_nodes.len() == nc && nc >= 2 {
        let mut c_sum = 0.0f64;
        let mut s_sum = 0.0f64;
        for k in 1..nc {
            let pk = (k + origin_idx) % nc;
            let dp_x = (ppd.nodes[pk].pos[0] - local_orig.pos[0]) as f64;
            let dp_z = (ppd.nodes[pk].pos[2] - local_orig.pos[2]) as f64;
            let dw_x = (world_nodes[k].0[0] - w0_pos[0]) as f64;
            let dw_z = (world_nodes[k].0[2] - w0_pos[2]) as f64;
            c_sum += dp_x * dw_x + dp_z * dw_z;
            s_sum += dp_z * dw_x - dp_x * dw_z;
        }
        let norm = c_sum.hypot(s_sum);
        if norm > 1e-4 {
            let cos_a = (c_sum / norm) as f32;
            let sin_a = (s_sum / norm) as f32;
            let mut max_err = 0.0f32;
            for k in 1..nc {
                let pk = (k + origin_idx) % nc;
                let rel = [
                    ppd.nodes[pk].pos[0] - local_orig.pos[0],
                    0.0,
                    ppd.nodes[pk].pos[2] - local_orig.pos[2],
                ];
                let r = rot_y(rel, cos_a, sin_a);
                let ex = (w0_pos[0] + r[0]) - world_nodes[k].0[0];
                let ez = (w0_pos[2] + r[2]) - world_nodes[k].0[2];
                max_err = max_err.max(ex.hypot(ez));
            }
            return (cos_a, sin_a, max_err);
        }
    }

    let world_yaw = (-w0_fwd[0]).atan2(-w0_fwd[2]);
    let local_yaw = (-local_orig.dir[0]).atan2(-local_orig.dir[2]);
    let d_yaw = world_yaw - local_yaw;
    (d_yaw.cos(), d_yaw.sin(), 0.0)
}

fn convex_hull_xz(pts: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut sorted: Vec<[f32; 2]> = pts.to_vec();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    sorted.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3);
    if sorted.len() < 3 {
        return Vec::new();
    }
    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| -> f32 {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut lower: Vec<[f32; 2]> = Vec::new();
    for &p in &sorted {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<[f32; 2]> = Vec::new();
    for &p in sorted.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn extract_map_point_polygons<F>(
    ppd: &ParsedPpd,
    to_world: &F,
) -> Vec<(u8, f32, Vec<[f32; 2]>)>
where
    F: Fn([f32; 3]) -> [f32; 3],
{
    let n = ppd.map_points.len();
    if n < 3 {
        return Vec::new();
    }

    let poly_kind = |mp: &PpdMapPoint| -> Option<u8> {
        // Road centerlines carry road bits in visual_flags (0x0100/0x0200/0x0300);
        // filled yard / building / grass zones have visual_flags == 0 or zone nibble 0xD in map_flags.
        let is_zone = mp.visual_flags == 0 || ((mp.map_flags & 0x0F00) == 0x0D00);
        if !is_zone {
            return None;
        }
        let color_byte = ((mp.map_flags >> 16) & 0xFF) as u8;
        match color_byte {
            0x05 | 0x15 | 0x10..=0x14 => Some(2), // building footprint
            0x01 | 0x03 => Some(1),               // grass / park
            0x04 => Some(4),                      // farmland / terrain patch
            _ => Some(3),                         // driveable yard / urban plaza
        }
    };

    // Build undirected adjacency only among vertices sharing the same polygon kind
    let kinds: Vec<Option<u8>> = ppd.map_points.iter().map(poly_kind).collect();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, mp) in ppd.map_points.iter().enumerate() {
        let Some(ki) = kinds[i] else { continue };
        for &nb in mp.neighbours[..mp.neighbour_count].iter() {
            if nb >= 0 && (nb as usize) < n && nb as usize != i {
                let j = nb as usize;
                if kinds[j] == Some(ki) {
                    if !adj[i].contains(&j) {
                        adj[i].push(j);
                    }
                    if !adj[j].contains(&i) {
                        adj[j].push(i);
                    }
                }
            }
        }
    }

    let mut visited = vec![false; n];
    let mut polys = Vec::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        let Some(kind) = kinds[start] else {
            visited[start] = true;
            continue;
        };
        if adj[start].is_empty() {
            visited[start] = true;
            continue;
        }

        // BFS connected component
        let mut comp = Vec::new();
        let mut stack = vec![start];
        visited[start] = true;
        while let Some(cur) = stack.pop() {
            comp.push(cur);
            for &nb in &adj[cur] {
                if !visited[nb] {
                    visited[nb] = true;
                    stack.push(nb);
                }
            }
        }
        if comp.len() < 3 {
            continue;
        }

        // Require closed/polygonal connectivity (every vertex degree >= 2), rejecting tree-like centerlines
        if !comp.iter().all(|&u| adj[u].len() >= 2) {
            continue;
        }

        let ordered_idx: Vec<usize> = if comp.iter().all(|&u| adj[u].len() == 2) && comp.len() <= 32 {
            // Exact 2-regular cycle trace preserves concave shapes
            let mut ring = Vec::with_capacity(comp.len());
            let mut prev = usize::MAX;
            let mut cur = comp[0];
            for _ in 0..comp.len() {
                ring.push(cur);
                let next = adj[cur].iter().copied().find(|&x| x != prev);
                match next {
                    Some(nx) => {
                        prev = cur;
                        cur = nx;
                    }
                    None => break,
                }
            }
            if ring.len() == comp.len() && adj[cur].contains(&ring[0]) {
                ring
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let mut world_pts3 = Vec::with_capacity(comp.len());
        if !ordered_idx.is_empty() {
            for idx in ordered_idx {
                world_pts3.push(to_world(ppd.map_points[idx].pos));
            }
            let avg_y = world_pts3.iter().map(|p| p[1]).sum::<f32>() / world_pts3.len() as f32;
            let ring_xz: Vec<[f32; 2]> = world_pts3.iter().map(|p| [p[0], p[2]]).collect();
            polys.push((kind, avg_y, ring_xz));
        } else {
            for &idx in &comp {
                world_pts3.push(to_world(ppd.map_points[idx].pos));
            }
            let avg_y = world_pts3.iter().map(|p| p[1]).sum::<f32>() / world_pts3.len() as f32;
            let raw_xz: Vec<[f32; 2]> = world_pts3.iter().map(|p| [p[0], p[2]]).collect();
            let hull = convex_hull_xz(&raw_xz);
            if hull.len() >= 3 {
                polys.push((kind, avg_y, hull));
            }
        }
    }

    polys
}

/// Aligns `ppd` onto ordered `.base` prefab `world_nodes` using optional `origin_hint` and 2D Procrustes.
pub fn align_ppd_ordered(
    ppd: &ParsedPpd,
    world_nodes: &[([f32; 3], [f32; 3])],
    origin_hint: Option<usize>,
) -> PpdAlignResult {
    if ppd.nodes.is_empty() || world_nodes.is_empty() {
        return PpdAlignResult {
            curves: Vec::new(),
            spawn_pois: Vec::new(),
            map_polys: Vec::new(),
            semaphores: Vec::new(),
            signs: Vec::new(),
            world_model_origin: world_nodes.first().map(|w| w.0).unwrap_or([0.0, 0.0, 0.0]),
            world_model_yaw_rad: 0.0,
            max_port_err_m: 0.0,
        };
    }

    let nc = ppd.nodes.len();
    let mut best_origin = origin_hint.filter(|&o| o < nc).unwrap_or(0);
    let (mut best_cos, mut best_sin, mut best_err) =
        solve_rigid_2d_for_origin(ppd, world_nodes, best_origin);

    if world_nodes.len() == nc && nc >= 2 && best_err > 0.25 {
        for cand in 0..nc {
            if cand == best_origin {
                continue;
            }
            let (ca, sa, err) = solve_rigid_2d_for_origin(ppd, world_nodes, cand);
            if err < best_err {
                best_err = err;
                best_origin = cand;
                best_cos = ca;
                best_sin = sa;
            }
        }
    }

    transform_ppd_with_rot(ppd, best_origin, world_nodes[0].0, best_cos, best_sin, best_err)
}

/// Aligns `ppd` to world port nodes `[(pos, fwd)]` (compatibility helper).
pub fn align_ppd_to_world_nodes(
    ppd: &ParsedPpd,
    world_nodes: &[([f32; 3], [f32; 3])],
) -> (
    Vec<Vec<[f32; 3]>>,
    Vec<([f32; 3], u8, &'static str, &'static str, &'static str)>,
) {
    let res = align_ppd_ordered(ppd, world_nodes, None);
    (res.curves, res.spawn_pois)
}

/// Transforms a `.ppd` prefab into world coordinates aligned to `world_origin_pos` / `world_origin_fwd`.
pub fn transform_ppd_to_world(
    ppd: &ParsedPpd,
    origin_idx: usize,
    world_origin_pos: [f32; 3],
    world_origin_fwd: [f32; 3],
) -> (
    Vec<Vec<[f32; 3]>>,
    Vec<([f32; 3], u8, &'static str, &'static str, &'static str)>,
) {
    let local_node = ppd
        .nodes
        .get(origin_idx)
        .or_else(|| ppd.nodes.first())
        .cloned()
        .unwrap_or(PpdNode {
            pos: [0.0, 0.0, 0.0],
            dir: [0.0, 0.0, -1.0],
        });
    let world_yaw = (-world_origin_fwd[0]).atan2(-world_origin_fwd[2]);
    let local_yaw = (-local_node.dir[0]).atan2(-local_node.dir[2]);
    let d_yaw = world_yaw - local_yaw;
    let res = transform_ppd_with_rot(
        ppd,
        origin_idx,
        world_origin_pos,
        d_yaw.cos(),
        d_yaw.sin(),
        0.0,
    );
    (res.curves, res.spawn_pois)
}

fn transform_ppd_with_rot(
    ppd: &ParsedPpd,
    origin_idx: usize,
    world_origin_pos: [f32; 3],
    cos_a: f32,
    sin_a: f32,
    max_port_err_m: f32,
) -> PpdAlignResult {
    let local_node = ppd
        .nodes
        .get(origin_idx)
        .or_else(|| ppd.nodes.first())
        .cloned()
        .unwrap_or(PpdNode {
            pos: [0.0, 0.0, 0.0],
            dir: [0.0, 0.0, -1.0],
        });

    let to_world = |lp: [f32; 3]| -> [f32; 3] {
        let rel = [
            lp[0] - local_node.pos[0],
            lp[1] - local_node.pos[1],
            lp[2] - local_node.pos[2],
        ];
        let r = rot_y(rel, cos_a, sin_a);
        [
            world_origin_pos[0] + r[0],
            world_origin_pos[1] + r[1],
            world_origin_pos[2] + r[2],
        ]
    };
    let world_model_origin = to_world([0.0, 0.0, 0.0]);
    let world_model_yaw_rad = sin_a.atan2(cos_a);

    let mut curves: Vec<Vec<[f32; 3]>> = Vec::new();
    let mut seen_endpoints: HashSet<(i32, i32, i32, i32)> = HashSet::new();

    for c in &ppd.nav_curves {
        let p0 = to_world(c.start_pos);
        let p1 = to_world(c.end_pos);
        let k = (
            (p0[0] / 3.5).round() as i32,
            (p0[2] / 3.5).round() as i32,
            (p1[0] / 3.5).round() as i32,
            (p1[2] / 3.5).round() as i32,
        );
        if !seen_endpoints.insert(k) {
            continue;
        }
        let ab = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let chord = (ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2]).sqrt();
        if chord < 0.5 {
            continue;
        }
        let f0 = rot_y(quat_fwd_wxyz(c.start_rot), cos_a, sin_a);
        let f1 = rot_y(quat_fwd_wxyz(c.end_rot), cos_a, sin_a);
        let tan_len = if c.length.is_finite() && c.length > 0.5 && c.length < chord * 3.0 + 30.0 {
            c.length
        } else {
            chord
        };
        let steps = ((tan_len / 6.0) as usize + 1).clamp(3, 14);
        let mut pts = Vec::with_capacity(steps + 1);
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;
            pts.push([
                h00 * p0[0] + h10 * f0[0] * tan_len + h01 * p1[0] + h11 * f1[0] * tan_len,
                h00 * p0[1] + h10 * f0[1] * tan_len + h01 * p1[1] + h11 * f1[1] * tan_len,
                h00 * p0[2] + h10 * f0[2] * tan_len + h01 * p1[2] + h11 * f1[2] * tan_len,
            ]);
        }
        curves.push(pts);
    }

    if curves.is_empty() && !ppd.map_points.is_empty() {
        for (i, mp) in ppd.map_points.iter().enumerate() {
            if (mp.map_flags & 0x100) != 0 && mp.neighbour_count == 0 {
                continue;
            }
            for &ni in mp.neighbours[..mp.neighbour_count].iter() {
                if ni > i as i32 {
                    if let Some(other) = ppd.map_points.get(ni as usize) {
                        curves.push(vec![to_world(mp.pos), to_world(other.pos)]);
                    }
                }
            }
        }
    }

    let map_polys = extract_map_point_polygons(ppd, &to_world);

    let mut spawn_pois = Vec::new();
    let mut seen_spawn_kinds: HashSet<u8> = HashSet::new();
    for sp in &ppd.spawn_points {
        // Verified SCS SpawnPointType enum from real ETS2/ATS .ppd archives:
        // 3=gas, 4=service, 6=weigh_station, 7=dealer, 10|22=rest/parking,
        // 14|15=garage, 16=recruitment, 18=bus_station.
        // (1 & 2 are depot/company points, 24 overlaps dealer & garage.)
        let info = match sp.spawn_type {
            3 => Some((3u8, "map/gas_ico", "Fuel Station", "ガソリンスタンド")),
            4 => Some((4u8, "map/service_ico", "Service Shop", "修理工場")),
            6 => Some((10u8, "map/weigh_station_ico", "Weigh Station", "計量所")),
            7 => Some((5u8, "map/dealer_ico", "Truck Dealer", "ディーラー")),
            10 | 22 => Some((2u8, "map/parking_ico", "Rest Area", "休憩所")),
            14 | 15 => Some((6u8, "map/garage_large_ico", "Garage", "ガレージ")),
            16 => Some((8u8, "map/recruitment_ico", "Recruitment Agency", "人材紹介所")),
            18 => Some((11u8, "map/bus_stop_ico", "Bus Station", "バスステーション")),
            _ => None,
        };
        if let Some((pk, icon_key, en, ja)) = info {
            if seen_spawn_kinds.insert(pk) {
                spawn_pois.push((to_world(sp.pos), pk, icon_key, en, ja));
            }
        }
    }

    let semaphores: Vec<([f32; 3], f32, u32)> = ppd
        .semaphores
        .iter()
        .map(|s| {
            let wp = to_world(s.pos);
            let wf = rot_y(quat_fwd_wxyz(s.rot), cos_a, sin_a);
            let bearing = wf[0].atan2(-wf[2]).to_degrees().rem_euclid(360.0);
            (wp, bearing, s.sem_type)
        })
        .collect();

    let signs: Vec<([f32; 3], f32, u64)> = ppd
        .signs
        .iter()
        .map(|s| {
            let wp = to_world(s.pos);
            let wf = rot_y(quat_fwd_wxyz(s.rot), cos_a, sin_a);
            let bearing = wf[0].atan2(-wf[2]).to_degrees().rem_euclid(360.0);
            (wp, bearing, s.sign_token_raw)
        })
        .collect();

    PpdAlignResult {
        curves,
        spawn_pois,
        map_polys,
        semaphores,
        signs,
        world_model_origin,
        world_model_yaw_rad,
        max_port_err_m,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procrustes_align_matches_all_ports_within_centimeter_with_origin_2() {
        // Recreates Calais Prefab[0] (fr_r1_x_r1_t_narrow_tmpl) rotated/translated in world space
        let ppd = ParsedPpd {
            nodes: vec![
                PpdNode { pos: [-18.0, 0.0, 0.0], dir: [1.0, 0.0, 0.0] },
                PpdNode { pos: [0.0, 0.0, -18.0], dir: [0.0, 0.0, 1.0] },
                PpdNode { pos: [0.0, 0.0, 18.0], dir: [0.0, 0.0, -1.0] },
            ],
            nav_curves: vec![],
            signs: vec![],
            semaphores: vec![],
            spawn_points: vec![],
            map_points: vec![
                PpdMapPoint {
                    map_flags: 0x0002_0DFF,
                    visual_flags: 0,
                    pos: [-10.0, 0.0, -10.0],
                    neighbours: [1, 3, -1, -1, -1, -1],
                    neighbour_count: 2,
                },
                PpdMapPoint {
                    map_flags: 0x0002_0DFF,
                    visual_flags: 0,
                    pos: [10.0, 0.0, -10.0],
                    neighbours: [0, 2, -1, -1, -1, -1],
                    neighbour_count: 2,
                },
                PpdMapPoint {
                    map_flags: 0x0002_0DFF,
                    visual_flags: 0,
                    pos: [10.0, 0.0, 10.0],
                    neighbours: [1, 3, -1, -1, -1, -1],
                    neighbour_count: 2,
                },
                PpdMapPoint {
                    map_flags: 0x0002_0DFF,
                    visual_flags: 0,
                    pos: [-10.0, 0.0, 10.0],
                    neighbours: [2, 0, -1, -1, -1, -1],
                    neighbour_count: 2,
                },
            ],
        };
        let world_nodes = [
            ([-30191.86, 11.29, -4805.27], [-1.0, 0.0, 0.0]),
            ([-30209.86, 11.29, -4787.27], [0.0, 0.0, 1.0]),
            ([-30227.86, 11.29, -4805.27], [-1.0, 0.0, 0.0]),
        ];
        let res = align_ppd_ordered(&ppd, &world_nodes, Some(2));
        assert!(res.max_port_err_m < 0.05, "port error {}", res.max_port_err_m);
        // World model origin should sit at the intersection center (-30209.86, 11.29, -4805.27)
        assert!((res.world_model_origin[0] - (-30209.86)).abs() < 0.05);
        assert!((res.world_model_origin[2] - (-4805.27)).abs() < 0.05);
        assert_eq!(res.map_polys.len(), 1);
        assert_eq!(res.map_polys[0].0, 3);
        assert_eq!(res.map_polys[0].2.len(), 4);
    }
}
