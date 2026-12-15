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
    pub neighbours: [i32; 4],
}

#[derive(Debug, Clone, Default)]
pub struct ParsedPpd {
    pub nodes: Vec<PpdNode>,
    pub nav_curves: Vec<PpdNavCurve>,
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
    let spawn_cnt = r_u32(data, 20)? as usize;
    let mp_cnt = r_u32(data, 32)? as usize;

    let node_off = r_u32(data, 48)? as usize;
    let curve_off = r_u32(data, 52)? as usize;
    let sign_off = r_u32(data, 56)? as usize;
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

    // MapPoints (stride 48B)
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
                    r_i32(data, o + 24).unwrap_or(-1),
                    r_i32(data, o + 28).unwrap_or(-1),
                    r_i32(data, o + 32).unwrap_or(-1),
                    r_i32(data, o + 36).unwrap_or(-1),
                ];
                if pos.iter().all(|v| v.is_finite() && v.abs() < 5000.0) {
                    out.map_points.push(PpdMapPoint {
                        map_flags,
                        visual_flags,
                        pos,
                        neighbours,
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
    [
        p[0] * cos_a - p[2] * sin_a,
        p[1],
        p[0] * sin_a + p[2] * cos_a,
    ]
}

/// Aligns `ppd` to world port nodes `[(pos, fwd)]` using geometric distance matching across ports
/// (falling back to node 0 when `< 2` world nodes match), returning `(curves, spawn_pois)`.
pub fn align_ppd_to_world_nodes(
    ppd: &ParsedPpd,
    world_nodes: &[([f32; 3], [f32; 3])],
) -> (
    Vec<Vec<[f32; 3]>>,
    Vec<([f32; 3], u8, &'static str, &'static str, &'static str)>,
) {
    let mut best_origin_idx = 0usize;
    if world_nodes.len() >= 2 && ppd.nodes.len() >= 2 {
        let mut best_err = f32::INFINITY;
        let w0 = world_nodes[0].0;
        for i in 0..ppd.nodes.len() {
            let mut sum_err = 0.0f32;
            let mut matched = 0usize;
            for &(wp, _) in world_nodes.iter().skip(1).take(4) {
                let wd = ((wp[0] - w0[0]).powi(2) + (wp[2] - w0[2]).powi(2)).sqrt();
                let mut min_d = f32::INFINITY;
                for (j, pn) in ppd.nodes.iter().enumerate() {
                    if j == i {
                        continue;
                    }
                    let pd = ((pn.pos[0] - ppd.nodes[i].pos[0]).powi(2)
                        + (pn.pos[2] - ppd.nodes[i].pos[2]).powi(2))
                    .sqrt();
                    min_d = min_d.min((wd - pd).abs());
                }
                sum_err += min_d;
                matched += 1;
            }
            if matched > 0 && sum_err < best_err {
                best_err = sum_err;
                best_origin_idx = i;
            }
        }
    }
    let (wpos, wfwd) = world_nodes
        .first()
        .copied()
        .unwrap_or(([0.0, 0.0, 0.0], [0.0, 0.0, -1.0]));
    transform_ppd_to_world(ppd, best_origin_idx, wpos, wfwd)
}

/// Transforms a `.ppd` prefab into world coordinates aligned to `world_origin_pos` / `world_origin_fwd`.
/// Returns `(world_road_curves, world_spawn_pois)` where spawn POIs are `(world_pos, poi_kind, icon_key, en, ja)`.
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
    // In SCS prefab alignment, node0 maps onto world origin with 180-deg flip or direct heading alignment:
    // SCS stores node0 dir pointing *into* the prefab whereas world boundary node points *out* toward connector,
    // wait: verify cos_a, sin_a rotating local_dir to (-world_dir) or world_dir!
    // In dock_entrance.ppd, node[0] dir = (+1, 0, 0) pointing into prefab from left edge (-19, 0, 0).
    // Aligning local_yaw to world_yaw rotates local space cleanly into world space!
    let d_yaw = world_yaw - local_yaw;
    let cos_a = d_yaw.cos();
    let sin_a = d_yaw.sin();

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

    let mut curves: Vec<Vec<[f32; 3]>> = Vec::new();
    // Deduplicate overlapping multi-lane parallel curves (keep distinct paths cleanly)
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

    // Supplement from visible MapPoints if NavCurves were empty
    if curves.is_empty() && !ppd.map_points.is_empty() {
        for (i, mp) in ppd.map_points.iter().enumerate() {
            // Skip hidden map points (bit 0x100 in visual_flags or 0x100 in map_flags)
            if (mp.map_flags & 0x100) != 0 && mp.neighbours.iter().all(|&n| n < 0) {
                continue;
            }
            for &ni in &mp.neighbours {
                if ni > i as i32 {
                    if let Some(other) = ppd.map_points.get(ni as usize) {
                        curves.push(vec![to_world(mp.pos), to_world(other.pos)]);
                    }
                }
            }
        }
    }

    let mut spawn_pois = Vec::new();
    let mut seen_spawn_kinds: HashSet<u8> = HashSet::new();
    for sp in &ppd.spawn_points {
        let info = match sp.spawn_type {
            3 => Some((3u8, "map/gas_ico", "Fuel Station", "ガソリンスタンド")),
            4 => Some((4u8, "map/service_ico", "Service Shop", "修理工場")),
            10 => Some((2u8, "map/parking_ico", "Rest Area", "休憩所")),
            14 | 15 | 24 => Some((6u8, "map/garage_large_ico", "Garage", "ガレージ")),
            1 => Some((5u8, "map/dealer_ico", "Truck Dealer", "ディーラー")),
            2 => Some((8u8, "map/recruitment_ico", "Recruitment Agency", "人材紹介所")),
            _ => None,
        };
        if let Some((pk, icon_key, en, ja)) = info {
            if seen_spawn_kinds.insert(pk) {
                spawn_pois.push((to_world(sp.pos), pk, icon_key, en, ja));
            }
        }
    }

    (curves, spawn_pois)
}
