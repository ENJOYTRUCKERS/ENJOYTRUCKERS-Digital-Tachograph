use std::collections::HashMap;

use crate::sector::{
    ParsedPoi, ParsedSector, ROAD_FLAG_BRIDGE, ROAD_FLAG_ONEWAY, ROAD_FLAG_TOLL, ROAD_FLAG_TUNNEL,
};
use crate::CoreError;

pub const NODE_FLAG_INTERSECTION: u32 = 1 << 0;
pub const NODE_FLAG_SIGNAL: u32 = 1 << 1;
pub const NODE_FLAG_ROUNDABOUT: u32 = 1 << 2;
pub const NODE_FLAG_TOLL: u32 = 1 << 3;
pub const NODE_FLAG_FERRY_PORT: u32 = 1 << 4;
pub const NODE_FLAG_IC_JCT: u32 = 1 << 5;
pub const NODE_FLAG_STOP: u32 = 1 << 6;
pub const NODE_FLAG_YIELD: u32 = 1 << 7;
pub const NODE_FLAG_RAILWAY: u32 = 1 << 8;
pub const NODE_FLAG_SPEED_CAMERA: u32 = 1 << 9;
pub const NODE_FLAG_NO_TRUCKS: u32 = 1 << 10;
pub const NODE_FLAG_NO_OVERTAKING: u32 = 1 << 11;

pub const EDGE_FLAG_HIGHWAY: u8 = 1 << 0;
pub const EDGE_FLAG_FERRY: u8 = 1 << 1;
pub const EDGE_FLAG_TOLL: u8 = 1 << 2;
pub const EDGE_FLAG_BRIDGE: u8 = 1 << 3;
pub const EDGE_FLAG_TUNNEL: u8 = 1 << 4;
pub const EDGE_FLAG_ONEWAY: u8 = 1 << 5;

#[derive(Debug, Clone)]
pub struct NavNode {
    pub x: f32,
    pub y_alt: f32,
    pub z: f32,
    pub flags: u32,
}

#[derive(Debug, Clone)]
pub struct NavEdge {
    pub from_node: u32,
    pub to_node: u32,
    pub length_m: f32,
    pub max_grade_permille: i16,
    pub net_elev_dm: i16,
    pub road_class: u8,
    pub lanes: u8,
    pub speed_limit_kph: u8,
    pub flags: u8,
    pub bearing_start_deg: u16,
    pub bearing_end_deg: u16,
    pub elev_samples_dm: Vec<i16>,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct NavGraph {
    pub version: u16,
    pub driving_side: u8,
    pub flags: u8,
    pub nodes: Vec<NavNode>,
    pub edges: Vec<NavEdge>,
}

/// Clockwise bearing in degrees `[0..359]` from North (`-Z` in SCS coordinates).
fn bearing_deg_xz(dx: f32, dz: f32) -> u16 {
    if dx.abs() < 1e-5 && dz.abs() < 1e-5 {
        return 0;
    }
    let deg = dx.atan2(-dz).to_degrees().rem_euclid(360.0);
    (deg.round() as u16) % 360
}

fn compute_edge_profile(points: &[[f32; 3]]) -> (f32, i16, i16, Vec<i16>, u16, u16) {
    if points.len() < 2 {
        return (0.0, 0, 0, vec![0, 0], 0, 0);
    }

    let mut total_len = 0.0f32;
    let mut cum_horiz: Vec<f32> = Vec::with_capacity(points.len());
    cum_horiz.push(0.0);

    let mut max_grade_f = f32::NEG_INFINITY;
    for w in points.windows(2) {
        let dx = w[1][0] - w[0][0];
        let dy = w[1][1] - w[0][1];
        let dz = w[1][2] - w[0][2];
        let dh = (dx * dx + dz * dz).sqrt();
        let ds = (dx * dx + dy * dy + dz * dz).sqrt();
        total_len += ds;
        let prev_h = *cum_horiz.last().unwrap();
        cum_horiz.push(prev_h + dh);
        if dh >= 1.0 {
            let grade_pm = (dy / dh) * 1000.0;
            if grade_pm > max_grade_f {
                max_grade_f = grade_pm;
            }
        }
    }

    let y_start = points.first().unwrap()[1];
    let y_end = points.last().unwrap()[1];
    let total_h = *cum_horiz.last().unwrap();
    if !max_grade_f.is_finite() {
        max_grade_f = if total_h >= 1.0 {
            ((y_end - y_start) / total_h) * 1000.0
        } else {
            0.0
        };
    }

    let max_grade_permille = max_grade_f.round().clamp(-500.0, 500.0) as i16;
    let net_elev_dm = ((y_end - y_start) * 10.0)
        .round()
        .clamp(i16::MIN as f32, i16::MAX as f32) as i16;

    // Sample elevation approximately every 50m (minimum 2 samples: start & end)
    let target_samples = ((total_len / 50.0).ceil() as usize + 1).clamp(2, 64);
    let mut elev_samples_dm = Vec::with_capacity(target_samples);
    for s in 0..target_samples {
        let target_h = if target_samples <= 1 {
            0.0
        } else {
            (s as f32 / (target_samples - 1) as f32) * total_h
        };
        let mut y_interp = y_start;
        for i in 0..cum_horiz.len() - 1 {
            let h0 = cum_horiz[i];
            let h1 = cum_horiz[i + 1];
            if target_h <= h1 || i + 2 == cum_horiz.len() {
                let span = (h1 - h0).max(1e-5);
                let t = ((target_h - h0) / span).clamp(0.0, 1.0);
                y_interp = points[i][1] + (points[i + 1][1] - points[i][1]) * t;
                break;
            }
        }
        let q = (y_interp * 10.0)
            .round()
            .clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        elev_samples_dm.push(q);
    }

    let b_start = bearing_deg_xz(points[1][0] - points[0][0], points[1][2] - points[0][2]);
    let n = points.len();
    let b_end = bearing_deg_xz(
        points[n - 1][0] - points[n - 2][0],
        points[n - 1][2] - points[n - 2][2],
    );

    (
        total_len.max(0.1),
        max_grade_permille,
        net_elev_dm,
        elev_samples_dm,
        b_start,
        b_end,
    )
}

struct NodeIndex {
    nodes: Vec<NavNode>,
    by_uid: HashMap<u64, u32>,
    /// 3D spatial bucket `(qx_1.5m, qy_2.5m, qz_1.5m)` — vertical quantization guarantees
    /// overpasses separated by > 2.5m NEVER collapse into a false intersection!
    by_cell3d: HashMap<(i32, i32, i32), Vec<u32>>,
}

impl NodeIndex {
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            by_uid: HashMap::new(),
            by_cell3d: HashMap::new(),
        }
    }

    fn get_or_insert(&mut self, uid: u64, pos: [f32; 3], flags: u32) -> u32 {
        if uid != 0 {
            if let Some(&id) = self.by_uid.get(&uid) {
                self.nodes[id as usize].flags |= flags;
                return id;
            }
        }

        let cx = (pos[0] / 1.5).round() as i32;
        let cy = (pos[1] / 2.5).round() as i32;
        let cz = (pos[2] / 1.5).round() as i32;

        // Check immediate 3D neighborhood (including adjacent Y buckets so nodes near a
        // 2.5m bucket boundary like 1.24m vs 1.26m merge cleanly while overpasses stay separate!)
        for dy_cell in -1..=1 {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    if let Some(cands) =
                        self.by_cell3d.get(&(cx + dx, cy + dy_cell, cz + dz))
                    {
                        for &id in cands {
                            let n = &self.nodes[id as usize];
                            let d2_xz = (n.x - pos[0]).powi(2) + (n.z - pos[2]).powi(2);
                            let dy = (n.y_alt - pos[1]).abs();
                            if d2_xz <= 2.25 && dy <= 2.5 {
                                self.nodes[id as usize].flags |= flags;
                                if uid != 0 {
                                    self.by_uid.insert(uid, id);
                                }
                                return id;
                            }
                        }
                    }
                }
            }
        }

        let id = self.nodes.len() as u32;
        self.nodes.push(NavNode {
            x: pos[0],
            y_alt: pos[1],
            z: pos[2],
            flags,
        });
        if uid != 0 {
            self.by_uid.insert(uid, id);
        }
        self.by_cell3d.entry((cx, cy, cz)).or_default().push(id);
        id
    }
}

/// Builds the directed 3D navigation graph from parsed sectors (preserving overpass vertical separation).
pub fn build_nav_graph(sectors: &[ParsedSector], driving_side: u8) -> NavGraph {
    let mut index = NodeIndex::new();
    let mut edges: Vec<NavEdge> = Vec::new();
    let mut out_degree: HashMap<u32, usize> = HashMap::new();
    let mut ferry_nodes: Vec<u32> = Vec::new();

    for sec in sectors {
        for r in &sec.roads {
            if r.points.len() < 2 {
                continue;
            }
            let p_start = *r.points.first().unwrap();
            let p_end = *r.points.last().unwrap();
            let from_id = index.get_or_insert(r.start_uid, p_start, 0);
            let to_id = index.get_or_insert(r.end_uid, p_end, 0);
            if from_id == to_id {
                continue;
            }

            let mut eflags = 0u8;
            if r.road_class == 0 || r.road_class == 1 {
                eflags |= EDGE_FLAG_HIGHWAY;
            }
            if (r.flags & ROAD_FLAG_TOLL) != 0 {
                eflags |= EDGE_FLAG_TOLL;
            }
            if (r.flags & ROAD_FLAG_BRIDGE) != 0 {
                eflags |= EDGE_FLAG_BRIDGE;
            }
            if (r.flags & ROAD_FLAG_TUNNEL) != 0 {
                eflags |= EDGE_FLAG_TUNNEL;
            }
            let oneway = (r.flags & ROAD_FLAG_ONEWAY) != 0 || r.lanes_bwd == 0;
            if oneway {
                eflags |= EDGE_FLAG_ONEWAY;
            }

            let (len_m, max_grade, net_elev, samples, b_start, b_end) =
                compute_edge_profile(&r.points);
            edges.push(NavEdge {
                from_node: from_id,
                to_node: to_id,
                length_m: len_m,
                max_grade_permille: max_grade,
                net_elev_dm: net_elev,
                road_class: r.road_class,
                lanes: r.lanes_fwd.max(1),
                speed_limit_kph: r.speed_limit_kph.max(30),
                flags: eflags,
                bearing_start_deg: b_start,
                bearing_end_deg: b_end,
                elev_samples_dm: samples,
                name: r.look_token.clone(),
            });
            *out_degree.entry(from_id).or_insert(0) += 1;

            if !oneway {
                let mut rev_pts = r.points.clone();
                rev_pts.reverse();
                let (rlen, rgrade, rnet, rsamples, rb_start, rb_end) =
                    compute_edge_profile(&rev_pts);
                edges.push(NavEdge {
                    from_node: to_id,
                    to_node: from_id,
                    length_m: rlen,
                    max_grade_permille: rgrade,
                    net_elev_dm: rnet,
                    road_class: r.road_class,
                    lanes: r.lanes_bwd.max(1),
                    speed_limit_kph: r.speed_limit_kph.max(30),
                    flags: eflags,
                    bearing_start_deg: rb_start,
                    bearing_end_deg: rb_end,
                    elev_samples_dm: rsamples,
                    name: r.look_token.clone(),
                });
                *out_degree.entry(to_id).or_insert(0) += 1;
            }
        }

        for pf in &sec.prefabs {
            if pf.nodes.len() < 2 {
                continue;
            }
            let nflag = match pf.kind {
                1 => NODE_FLAG_INTERSECTION | NODE_FLAG_ROUNDABOUT,
                2 => NODE_FLAG_TOLL,
                6 => NODE_FLAG_FERRY_PORT,
                _ => NODE_FLAG_INTERSECTION,
            };
            let mut ids = Vec::with_capacity(pf.nodes.len());
            for (i, &pos) in pf.nodes.iter().enumerate() {
                let uid = pf.node_uids.get(i).copied().unwrap_or(0);
                let nid = index.get_or_insert(uid, pos, nflag);
                ids.push(nid);
            }
            if pf.kind == 6 {
                if let Some(&first_id) = ids.first() {
                    ferry_nodes.push(first_id);
                }
            }
            let max_ports = ids.len().min(32);
            for a in 0..max_ports {
                for b in (a + 1)..max_ports {
                    if ids[a] == ids[b] {
                        continue;
                    }
                    let pa = pf.nodes[a];
                    let pb = pf.nodes[b];
                    let pts_ab = [pa, pb];
                    let (len_m, max_grade, net_elev, samples, b_start, b_end) =
                        compute_edge_profile(&pts_ab);
                    let mut eflags = 0u8;
                    if pf.kind == 2 {
                        eflags |= EDGE_FLAG_TOLL;
                    }
                    edges.push(NavEdge {
                        from_node: ids[a],
                        to_node: ids[b],
                        length_m: len_m,
                        max_grade_permille: max_grade,
                        net_elev_dm: net_elev,
                        road_class: 4,
                        lanes: 1,
                        speed_limit_kph: 40,
                        flags: eflags,
                        bearing_start_deg: b_start,
                        bearing_end_deg: b_end,
                        elev_samples_dm: samples,
                        name: pf.token.clone(),
                    });

                    let pts_ba = [pb, pa];
                    let (rlen, rgrade, rnet, rsamples, rb_start, rb_end) =
                        compute_edge_profile(&pts_ba);
                    edges.push(NavEdge {
                        from_node: ids[b],
                        to_node: ids[a],
                        length_m: rlen,
                        max_grade_permille: rgrade,
                        net_elev_dm: rnet,
                        road_class: 4,
                        lanes: 1,
                        speed_limit_kph: 40,
                        flags: eflags,
                        bearing_start_deg: rb_start,
                        bearing_end_deg: rb_end,
                        elev_samples_dm: rsamples,
                        name: pf.token.clone(),
                    });
                }
            }
        }
    }

    // Attach real traffic control flags (signals, speed cameras, STOP, yield, railway, no_trucks)
    // to nearest 3D nav nodes within horizontal <= 25m and vertical <= 4m.
    for sec in sectors {
        for tc in &sec.traffic_controls {
            let nflag = match tc.kind.as_str() {
                "signal" => NODE_FLAG_SIGNAL,
                "speed_camera" => NODE_FLAG_SPEED_CAMERA,
                "stop" => NODE_FLAG_STOP,
                "yield" => NODE_FLAG_YIELD,
                "railway" => NODE_FLAG_RAILWAY,
                "no_trucks" => NODE_FLAG_NO_TRUCKS,
                "no_overtake" => NODE_FLAG_NO_OVERTAKING,
                _ => 0,
            };
            if nflag == 0 {
                continue;
            }
            let cx = (tc.pos[0] / 1.5).round() as i32;
            let cy = (tc.pos[1] / 2.5).round() as i32;
            let cz = (tc.pos[2] / 1.5).round() as i32;
            let mut best_id: Option<u32> = None;
            let mut best_d2 = 25.0f32 * 25.0f32;
            for dy_c in -2..=2 {
                for dz_c in -16..=16 {
                    for dx_c in -16..=16 {
                        if let Some(cands) = index.by_cell3d.get(&(cx + dx_c, cy + dy_c, cz + dz_c)) {
                            for &nid in cands {
                                let node = &index.nodes[nid as usize];
                                if (node.y_alt - tc.pos[1]).abs() > 4.0 {
                                    continue;
                                }
                                let d2 = (node.x - tc.pos[0]).powi(2) + (node.z - tc.pos[2]).powi(2);
                                if d2 < best_d2 {
                                    best_d2 = d2;
                                    best_id = Some(nid);
                                }
                            }
                        }
                    }
                }
            }
            if let Some(nid) = best_id {
                index.nodes[nid as usize].flags |= nflag;
            }
        }
    }

    // Mark multi-branch nodes as intersections
    for (nid, deg) in out_degree {
        if deg >= 3 {
            index.nodes[nid as usize].flags |= NODE_FLAG_INTERSECTION;
        }
    }

    // Connect distinct ferry ports within plausible ferry distance if multiple ferry ports exist
    if ferry_nodes.len() >= 2 {
        for i in 0..ferry_nodes.len() {
            for j in (i + 1)..ferry_nodes.len() {
                let a = ferry_nodes[i];
                let b = ferry_nodes[j];
                if a == b {
                    continue;
                }
                let na = &index.nodes[a as usize];
                let nb = &index.nodes[b as usize];
                let dist = ((nb.x - na.x).powi(2) + (nb.z - na.z).powi(2)).sqrt();
                if (500.0..=50_000.0).contains(&dist) {
                    let b_ab = bearing_deg_xz(nb.x - na.x, nb.z - na.z);
                    let b_ba = bearing_deg_xz(na.x - nb.x, na.z - nb.z);
                    edges.push(NavEdge {
                        from_node: a,
                        to_node: b,
                        length_m: dist,
                        max_grade_permille: 0,
                        net_elev_dm: 0,
                        road_class: 2,
                        lanes: 1,
                        speed_limit_kph: 35,
                        flags: EDGE_FLAG_FERRY,
                        bearing_start_deg: b_ab,
                        bearing_end_deg: b_ab,
                        elev_samples_dm: vec![0, 0],
                        name: "ferry".to_string(),
                    });
                    edges.push(NavEdge {
                        from_node: b,
                        to_node: a,
                        length_m: dist,
                        max_grade_permille: 0,
                        net_elev_dm: 0,
                        road_class: 2,
                        lanes: 1,
                        speed_limit_kph: 35,
                        flags: EDGE_FLAG_FERRY,
                        bearing_start_deg: b_ba,
                        bearing_end_deg: b_ba,
                        elev_samples_dm: vec![0, 0],
                        name: "ferry".to_string(),
                    });
                }
            }
        }
    }

    NavGraph {
        version: 1,
        driving_side,
        flags: 0,
        nodes: index.nodes,
        edges,
    }
}

struct UnionFind {
    parent: Vec<usize>,
    size: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
            size: vec![1; n],
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) -> bool {
        let mut ra = self.find(a);
        let mut rb = self.find(b);
        if ra == rb {
            return false;
        }
        if self.size[ra] < self.size[rb] {
            std::mem::swap(&mut ra, &mut rb);
        }
        self.parent[rb] = ra;
        self.size[ra] += self.size[rb];
        true
    }
}

/// Repairs minor spatial gaps across sector/prefab boundaries (never merging vertical overpasses)
/// and returns a boolean mask indicating nodes that belong to the giant strongly-connected core.
pub fn repair_and_analyze_graph(graph: &mut NavGraph) -> Vec<bool> {
    let n = graph.nodes.len();
    if n == 0 {
        return Vec::new();
    }

    // 1. Weakly connected components before stitching
    let mut uf = UnionFind::new(n);
    for e in &graph.edges {
        let u = e.from_node as usize;
        let v = e.to_node as usize;
        if u < n && v < n {
            uf.union(u, v);
        }
    }

    // 2. Spatial grid stitch (20m cells; horizontal <= 15m, vertical |dy| <= 3m)
    const CELL_M: f32 = 20.0;
    const MAX_DIST_SQ: f32 = 15.0 * 15.0;
    const MAX_DY: f32 = 3.0;

    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::with_capacity(n / 2 + 1);
    for (i, node) in graph.nodes.iter().enumerate() {
        let cx = (node.x / CELL_M).floor() as i32;
        let cz = (node.z / CELL_M).floor() as i32;
        grid.entry((cx, cz)).or_default().push(i);
    }

    // Collect candidate cross-component stitches sorted by distance so we connect the tightest gaps first
    let mut candidates: Vec<(f32, usize, usize)> = Vec::new();
    for u in 0..n {
        let nu = &graph.nodes[u];
        let ru = uf.find(u);
        let cx = (nu.x / CELL_M).floor() as i32;
        let cz = (nu.z / CELL_M).floor() as i32;

        let mut best_d2 = MAX_DIST_SQ + 0.001;
        let mut best_v: Option<usize> = None;

        for dz in -1..=1 {
            for dx in -1..=1 {
                if let Some(bucket) = grid.get(&(cx + dx, cz + dz)) {
                    for &v in bucket {
                        if v == u || uf.find(v) == ru {
                            continue;
                        }
                        let nv = &graph.nodes[v];
                        let dy = (nv.y_alt - nu.y_alt).abs();
                        if dy > MAX_DY {
                            continue;
                        }
                        let ddx = nv.x - nu.x;
                        let ddz = nv.z - nu.z;
                        let d2 = ddx * ddx + ddz * ddz;
                        if d2 <= MAX_DIST_SQ && d2 < best_d2 {
                            best_d2 = d2;
                            best_v = Some(v);
                        }
                    }
                }
            }
        }

        if let Some(v) = best_v {
            let (a, b) = if u < v { (u, v) } else { (v, u) };
            candidates.push((best_d2, a, b));
        }
    }

    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut stitched_edges: Vec<NavEdge> = Vec::new();
    for (_, a, b) in candidates {
        if uf.union(a, b) {
            let pa = [graph.nodes[a].x, graph.nodes[a].y_alt, graph.nodes[a].z];
            let pb = [graph.nodes[b].x, graph.nodes[b].y_alt, graph.nodes[b].z];
            let (len_m, max_grade, net_elev, samples, b_ab, b_ba) =
                compute_edge_profile(&[pa, pb]);
            let (_, rgrade, rnet, rsamples, _, _) = compute_edge_profile(&[pb, pa]);
            stitched_edges.push(NavEdge {
                from_node: a as u32,
                to_node: b as u32,
                length_m: len_m.max(1.0),
                max_grade_permille: max_grade,
                net_elev_dm: net_elev,
                road_class: 4,
                lanes: 1,
                speed_limit_kph: 40,
                flags: 0,
                bearing_start_deg: b_ab,
                bearing_end_deg: b_ab,
                elev_samples_dm: samples,
                name: String::new(),
            });
            stitched_edges.push(NavEdge {
                from_node: b as u32,
                to_node: a as u32,
                length_m: len_m.max(1.0),
                max_grade_permille: rgrade,
                net_elev_dm: rnet,
                road_class: 4,
                lanes: 1,
                speed_limit_kph: 40,
                flags: 0,
                bearing_start_deg: b_ba,
                bearing_end_deg: b_ba,
                elev_samples_dm: rsamples,
                name: String::new(),
            });
        }
    }
    graph.edges.extend(stitched_edges);

    // 3. Identify largest weakly-connected component and compute its giant strongly-connected core
    let mut comp_counts: HashMap<usize, usize> = HashMap::new();
    for i in 0..n {
        *comp_counts.entry(uf.find(i)).or_insert(0) += 1;
    }
    let Some((&main_root, &main_size)) = comp_counts.iter().max_by_key(|(_, &sz)| sz) else {
        return vec![false; n];
    };

    let mut fwd: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut rev: Vec<Vec<usize>> = vec![Vec::new(); n];
    for e in &graph.edges {
        let u = e.from_node as usize;
        let v = e.to_node as usize;
        if u < n && v < n && uf.find(u) == main_root && uf.find(v) == main_root {
            fwd[u].push(v);
            rev[v].push(u);
        }
    }

    // Pick top-degree hubs in the main component so we find the giant SCC without recursion
    let mut hubs: Vec<(usize, usize)> = (0..n)
        .filter(|&i| uf.find(i) == main_root && !fwd[i].is_empty() && !rev[i].is_empty())
        .map(|i| (fwd[i].len() + rev[i].len(), i))
        .collect();
    hubs.sort_unstable_by(|a, b| b.0.cmp(&a.0));

    let mut best_routable = vec![false; n];
    let mut best_count = 0usize;

    use std::collections::VecDeque;
    for &(_, hub) in hubs.iter().take(5) {
        let mut f_vis = vec![false; n];
        let mut q = VecDeque::new();
        f_vis[hub] = true;
        q.push_back(hub);
        while let Some(u) = q.pop_front() {
            for &v in &fwd[u] {
                if !f_vis[v] {
                    f_vis[v] = true;
                    q.push_back(v);
                }
            }
        }

        let mut r_vis = vec![false; n];
        r_vis[hub] = true;
        q.push_back(hub);
        while let Some(u) = q.pop_front() {
            for &v in &rev[u] {
                if !r_vis[v] {
                    r_vis[v] = true;
                    q.push_back(v);
                }
            }
        }

        let mut cnt = 0usize;
        for i in 0..n {
            if f_vis[i] && r_vis[i] {
                cnt += 1;
            }
        }
        if cnt > best_count {
            best_count = cnt;
            for i in 0..n {
                best_routable[i] = f_vis[i] && r_vis[i];
            }
        }
        if best_count * 2 >= main_size {
            break;
        }
    }

    best_routable
}

struct StringPool {
    bytes: Vec<u8>,
    cache: HashMap<String, (u32, u16)>,
}

impl StringPool {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            cache: HashMap::new(),
        }
    }

    fn intern(&mut self, s: &str) -> (u32, u16) {
        if s.is_empty() {
            return (0, 0);
        }
        if let Some(&entry) = self.cache.get(s) {
            return entry;
        }
        let off = self.bytes.len() as u32;
        let raw = s.as_bytes();
        let len = raw.len().min(u16::MAX as usize) as u16;
        self.bytes.extend_from_slice(&raw[..len as usize]);
        let pair = (off, len);
        self.cache.insert(s.to_string(), pair);
        pair
    }
}

/// Encodes `NavGraph` to the exact Little-Endian `ENG1` wire format (`PROTOCOL.md`).
pub fn encode_nav_graph(graph: &NavGraph) -> Result<Vec<u8>, CoreError> {
    let mut out = vec![0u8; 32];

    let off_nodes = out.len() as u32;
    for n in &graph.nodes {
        out.extend_from_slice(&n.x.to_le_bytes());
        out.extend_from_slice(&n.y_alt.to_le_bytes());
        out.extend_from_slice(&n.z.to_le_bytes());
        out.extend_from_slice(&n.flags.to_le_bytes());
    }

    let mut elev_pool: Vec<i16> = Vec::new();
    let mut str_pool = StringPool::new();

    let off_edges = out.len() as u32;
    for e in &graph.edges {
        let elev_off = elev_pool.len() as u32;
        let elev_cnt = e.elev_samples_dm.len().min(u16::MAX as usize) as u16;
        elev_pool.extend_from_slice(&e.elev_samples_dm[..elev_cnt as usize]);
        let (name_off, name_len) = str_pool.intern(&e.name);

        // 36 bytes per edge (exact layout per PROTOCOL.md)
        out.extend_from_slice(&e.from_node.to_le_bytes());
        out.extend_from_slice(&e.to_node.to_le_bytes());
        out.extend_from_slice(&e.length_m.to_le_bytes());
        out.extend_from_slice(&e.max_grade_permille.to_le_bytes());
        out.extend_from_slice(&e.net_elev_dm.to_le_bytes());
        out.push(e.road_class);
        out.push(e.lanes);
        out.push(e.speed_limit_kph);
        out.push(e.flags);
        out.extend_from_slice(&e.bearing_start_deg.to_le_bytes());
        out.extend_from_slice(&e.bearing_end_deg.to_le_bytes());
        out.extend_from_slice(&elev_off.to_le_bytes());
        out.extend_from_slice(&elev_cnt.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&name_off.to_le_bytes());
    }

    let off_elev_samples = out.len() as u32;
    out.extend_from_slice(&(elev_pool.len() as u32).to_le_bytes());
    for s in &elev_pool {
        out.extend_from_slice(&s.to_le_bytes());
    }

    let off_strings = out.len() as u32;
    out.extend_from_slice(&(str_pool.bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&str_pool.bytes);

    // 32-byte header
    out[0..4].copy_from_slice(b"ENG1");
    out[4..6].copy_from_slice(&graph.version.to_le_bytes());
    out[6] = graph.driving_side;
    out[7] = graph.flags;
    out[8..12].copy_from_slice(&(graph.nodes.len() as u32).to_le_bytes());
    out[12..16].copy_from_slice(&(graph.edges.len() as u32).to_le_bytes());
    out[16..20].copy_from_slice(&off_nodes.to_le_bytes());
    out[20..24].copy_from_slice(&off_edges.to_le_bytes());
    out[24..28].copy_from_slice(&off_elev_samples.to_le_bytes());
    out[28..32].copy_from_slice(&off_strings.to_le_bytes());

    Ok(out)
}

fn checked_slice<'a>(
    bytes: &'a [u8],
    off: usize,
    len: usize,
    what: &str,
) -> Result<&'a [u8], CoreError> {
    let end = off
        .checked_add(len)
        .ok_or_else(|| CoreError::Protocol(format!("{what} offset overflow")))?;
    bytes
        .get(off..end)
        .ok_or_else(|| CoreError::Protocol(format!("{what} out of bounds")))
}

fn read_u16(b: &[u8], off: usize) -> Result<u16, CoreError> {
    let s = checked_slice(b, off, 2, "u16")?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn read_i16(b: &[u8], off: usize) -> Result<i16, CoreError> {
    let s = checked_slice(b, off, 2, "i16")?;
    Ok(i16::from_le_bytes([s[0], s[1]]))
}

fn read_u32(b: &[u8], off: usize) -> Result<u32, CoreError> {
    let s = checked_slice(b, off, 4, "u32")?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_f32(b: &[u8], off: usize) -> Result<f32, CoreError> {
    let s = checked_slice(b, off, 4, "f32")?;
    Ok(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_pool_str(pool: &[u8], off: u32, len: u16) -> Result<String, CoreError> {
    if len == 0 {
        return Ok(String::new());
    }
    let slice = checked_slice(pool, off as usize, len as usize, "string pool entry")?;
    String::from_utf8(slice.to_vec())
        .map_err(|_| CoreError::Protocol("string pool not UTF-8".into()))
}

/// Decodes an `ENG1` binary buffer back into a `NavGraph`.
pub fn decode_nav_graph(bytes: &[u8]) -> Result<NavGraph, CoreError> {
    if bytes.len() < 32 {
        return Err(CoreError::Protocol("ENG1 header shorter than 32 bytes".into()));
    }
    if &bytes[0..4] != b"ENG1" {
        return Err(CoreError::Protocol("invalid ENG1 magic".into()));
    }
    let version = read_u16(bytes, 4)?;
    if version != 1 {
        return Err(CoreError::Protocol(format!("unsupported ENG1 version {version}")));
    }
    let driving_side = bytes[6];
    let flags = bytes[7];
    let node_count = read_u32(bytes, 8)? as usize;
    let edge_count = read_u32(bytes, 12)? as usize;
    let off_nodes = read_u32(bytes, 16)? as usize;
    let off_edges = read_u32(bytes, 20)? as usize;
    let off_elev = read_u32(bytes, 24)? as usize;
    let off_strings = read_u32(bytes, 28)? as usize;

    // Validate full slices BEFORE any Vec::with_capacity to prevent overflow & OOM DoS
    let elev_count = read_u32(bytes, off_elev)? as usize;
    let elev_bytes_len = elev_count
        .checked_mul(2)
        .ok_or_else(|| CoreError::Protocol("ENG1 elev_samples count overflow".into()))?;
    let elev_start = off_elev
        .checked_add(4)
        .ok_or_else(|| CoreError::Protocol("ENG1 off_elev overflow".into()))?;
    let elev_raw = checked_slice(bytes, elev_start, elev_bytes_len, "ENG1 elev_samples")?;
    let mut elev_pool = Vec::with_capacity(elev_count);
    for chunk in elev_raw.as_chunks::<2>().0 {
        elev_pool.push(i16::from_le_bytes(*chunk));
    }

    let str_len = read_u32(bytes, off_strings)? as usize;
    let str_start = off_strings
        .checked_add(4)
        .ok_or_else(|| CoreError::Protocol("ENG1 off_strings overflow".into()))?;
    let str_pool = checked_slice(bytes, str_start, str_len, "ENG1 string pool")?;

    let nodes_bytes_len = node_count
        .checked_mul(16)
        .ok_or_else(|| CoreError::Protocol("ENG1 node_count overflow".into()))?;
    let nodes_raw = checked_slice(bytes, off_nodes, nodes_bytes_len, "ENG1 nodes")?;
    let mut nodes = Vec::with_capacity(node_count);
    for rec in nodes_raw.as_chunks::<16>().0 {
        nodes.push(NavNode {
            x: read_f32(rec, 0)?,
            y_alt: read_f32(rec, 4)?,
            z: read_f32(rec, 8)?,
            flags: read_u32(rec, 12)?,
        });
    }

    let edges_bytes_len = edge_count
        .checked_mul(36)
        .ok_or_else(|| CoreError::Protocol("ENG1 edge_count overflow".into()))?;
    let edges_raw = checked_slice(bytes, off_edges, edges_bytes_len, "ENG1 edges")?;
    let mut edges = Vec::with_capacity(edge_count);
    for rec in edges_raw.as_chunks::<36>().0 {
        let from_node = read_u32(rec, 0)?;
        let to_node = read_u32(rec, 4)?;
        let length_m = read_f32(rec, 8)?;
        let max_grade_permille = read_i16(rec, 12)?;
        let net_elev_dm = read_i16(rec, 14)?;
        let road_class = rec[16];
        let lanes = rec[17];
        let speed_limit_kph = rec[18];
        let eflags = rec[19];
        let bearing_start_deg = read_u16(rec, 20)?;
        let bearing_end_deg = read_u16(rec, 22)?;
        let elev_sample_offset = read_u32(rec, 24)? as usize;
        let elev_sample_count = read_u16(rec, 28)? as usize;
        let name_str_len = read_u16(rec, 30)?;
        let name_str_offset = read_u32(rec, 32)?;

        let elev_end = elev_sample_offset
            .checked_add(elev_sample_count)
            .ok_or_else(|| CoreError::Protocol("ENG1 edge elev_samples offset overflow".into()))?;
        let elev_slice = elev_pool
            .get(elev_sample_offset..elev_end)
            .ok_or_else(|| CoreError::Protocol("ENG1 edge elev_samples out of bounds".into()))?
            .to_vec();
        let name = read_pool_str(str_pool, name_str_offset, name_str_len)?;

        edges.push(NavEdge {
            from_node,
            to_node,
            length_m,
            max_grade_permille,
            net_elev_dm,
            road_class,
            lanes,
            speed_limit_kph,
            flags: eflags,
            bearing_start_deg,
            bearing_end_deg,
            elev_samples_dm: elev_slice,
            name,
        });
    }

    Ok(NavGraph {
        version,
        driving_side,
        flags,
        nodes,
        edges,
    })
}

/// Encodes POIs to the exact Little-Endian `EPO1` wire format (`PROTOCOL.md`).
pub fn encode_pois(pois: &[ParsedPoi]) -> Result<Vec<u8>, CoreError> {
    let mut out = vec![0u8; 24];
    let mut str_pool = StringPool::new();

    let off_records = out.len() as u32;
    for p in pois {
        let (en_off, en_len) = str_pool.intern(&p.name_en);
        let (ja_off, ja_len) = str_pool.intern(&p.name_ja);
        let (ct_off, ct_len) = str_pool.intern(&p.country);

        // 32 bytes per record (exact field order from PROTOCOL.md)
        out.extend_from_slice(&p.pos[0].to_le_bytes());
        out.extend_from_slice(&p.pos[1].to_le_bytes());
        out.extend_from_slice(&p.pos[2].to_le_bytes());
        out.push(p.kind);
        out.push(p.flags);
        out.extend_from_slice(&en_len.to_le_bytes());
        out.extend_from_slice(&en_off.to_le_bytes());
        out.extend_from_slice(&ja_off.to_le_bytes());
        out.extend_from_slice(&ja_len.to_le_bytes());
        out.extend_from_slice(&ct_len.to_le_bytes());
        out.extend_from_slice(&ct_off.to_le_bytes());
    }

    let off_strings = out.len() as u32;
    out.extend_from_slice(&(str_pool.bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&str_pool.bytes);

    out[0..4].copy_from_slice(b"EPO1");
    out[4..6].copy_from_slice(&1u16.to_le_bytes());
    out[6..8].copy_from_slice(&0u16.to_le_bytes());
    out[8..12].copy_from_slice(&(pois.len() as u32).to_le_bytes());
    out[12..16].copy_from_slice(&off_records.to_le_bytes());
    out[16..20].copy_from_slice(&off_strings.to_le_bytes());
    out[20..24].copy_from_slice(&0u32.to_le_bytes());

    Ok(out)
}

/// Decodes an `EPO1` binary buffer back into `Vec<ParsedPoi>`.
pub fn decode_pois(bytes: &[u8]) -> Result<Vec<ParsedPoi>, CoreError> {
    if bytes.len() < 24 {
        return Err(CoreError::Protocol("EPO1 header shorter than 24 bytes".into()));
    }
    if &bytes[0..4] != b"EPO1" {
        return Err(CoreError::Protocol("invalid EPO1 magic".into()));
    }
    let version = read_u16(bytes, 4)?;
    if version != 1 {
        return Err(CoreError::Protocol(format!("unsupported EPO1 version {version}")));
    }
    let poi_count = read_u32(bytes, 8)? as usize;
    let off_records = read_u32(bytes, 12)? as usize;
    let off_strings = read_u32(bytes, 16)? as usize;

    let str_len = read_u32(bytes, off_strings)? as usize;
    let str_start = off_strings
        .checked_add(4)
        .ok_or_else(|| CoreError::Protocol("EPO1 off_strings overflow".into()))?;
    let str_pool = checked_slice(bytes, str_start, str_len, "EPO1 string pool")?;

    let records_bytes_len = poi_count
        .checked_mul(32)
        .ok_or_else(|| CoreError::Protocol("EPO1 poi_count overflow".into()))?;
    let records_raw = checked_slice(bytes, off_records, records_bytes_len, "EPO1 records")?;

    let mut out = Vec::with_capacity(poi_count);
    for rec in records_raw.as_chunks::<32>().0 {
        let x = read_f32(rec, 0)?;
        let y = read_f32(rec, 4)?;
        let z = read_f32(rec, 8)?;
        let kind = rec[12];
        let flags = rec[13];
        let en_len = read_u16(rec, 14)?;
        let en_off = read_u32(rec, 16)?;
        let ja_off = read_u32(rec, 20)?;
        let ja_len = read_u16(rec, 24)?;
        let ct_len = read_u16(rec, 26)?;
        let ct_off = read_u32(rec, 28)?;

        out.push(ParsedPoi {
            pos: [x, y, z],
            kind,
            flags,
            name_en: read_pool_str(str_pool, en_off, en_len)?,
            name_ja: read_pool_str(str_pool, ja_off, ja_len)?,
            country: read_pool_str(str_pool, ct_off, ct_len)?,
            icon_key: None,
            company_token: None,
        });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sector::{ParsedPrefab, ParsedSector};

    fn make_node(x: f32, y_alt: f32, z: f32) -> NavNode {
        NavNode {
            x,
            y_alt,
            z,
            flags: 0,
        }
    }

    fn add_bidir(edges: &mut Vec<NavEdge>, nodes: &[NavNode], a: usize, b: usize) {
        let pa = [nodes[a].x, nodes[a].y_alt, nodes[a].z];
        let pb = [nodes[b].x, nodes[b].y_alt, nodes[b].z];
        let (len_m, g, ne, s, bab, bba) = compute_edge_profile(&[pa, pb]);
        edges.push(NavEdge {
            from_node: a as u32,
            to_node: b as u32,
            length_m: len_m.max(1.0),
            max_grade_permille: g,
            net_elev_dm: ne,
            road_class: 1,
            lanes: 2,
            speed_limit_kph: 80,
            flags: 0,
            bearing_start_deg: bab,
            bearing_end_deg: bab,
            elev_samples_dm: s.clone(),
            name: "r".into(),
        });
        edges.push(NavEdge {
            from_node: b as u32,
            to_node: a as u32,
            length_m: len_m.max(1.0),
            max_grade_permille: -g,
            net_elev_dm: -ne,
            road_class: 1,
            lanes: 2,
            speed_limit_kph: 80,
            flags: 0,
            bearing_start_deg: bba,
            bearing_end_deg: bba,
            elev_samples_dm: s.into_iter().rev().collect(),
            name: "r".into(),
        });
    }

    #[test]
    fn prefab_connects_more_than_six_ports() {
        let mut nodes = Vec::new();
        let mut uids = Vec::new();
        for i in 0..8 {
            nodes.push([i as f32 * 25.0, 0.0, (i % 2) as f32 * 10.0]);
            uids.push(100 + i as u64);
        }
        let sec = ParsedSector {
            sx: 0,
            sz: 0,
            prefabs: vec![ParsedPrefab {
                uid: 999,
                token: "big_jct".into(),
                kind: 0,
                flags: 0,
                node_uids: uids,
                nodes,
                curves: Vec::new(),
            }],
            ..Default::default()
        };
        let g = build_nav_graph(&[sec], 0);
        // 8 ports -> 8 * 7 = 56 directed edges
        assert_eq!(g.edges.len(), 56);
    }

    #[test]
    fn repair_stitches_nearby_same_level_and_preserves_overpasses() {
        let nodes = vec![
            // Component A
            make_node(0.0, 10.0, 0.0),
            make_node(100.0, 10.0, 0.0),
            // Component B (10m east of node 1, 1m higher -> SHOULD stitch)
            make_node(110.0, 11.0, 0.0),
            make_node(210.0, 11.0, 0.0),
            // Component C (overpass: 5m away horizontally, 8m higher -> MUST NOT stitch)
            make_node(105.0, 18.0, 0.0),
            make_node(205.0, 18.0, 0.0),
        ];
        let mut edges = Vec::new();
        add_bidir(&mut edges, &nodes, 0, 1);
        add_bidir(&mut edges, &nodes, 2, 3);
        add_bidir(&mut edges, &nodes, 4, 5);

        let mut g = NavGraph {
            version: 1,
            driving_side: 0,
            flags: 0,
            nodes,
            edges,
        };
        let routable = repair_and_analyze_graph(&mut g);
        assert!(routable[0] && routable[1] && routable[2] && routable[3]);
        assert!(!routable[4] && !routable[5]);
        assert_eq!(g.edges.len(), 8); // 3 original bidir (6) + 1 stitched bidir (2)
    }
}
