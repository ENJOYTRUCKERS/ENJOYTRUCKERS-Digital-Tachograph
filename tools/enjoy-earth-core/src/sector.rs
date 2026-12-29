use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::ppd::{align_ppd_ordered, PpdCache};
use crate::sii::{SiiDefs, SignKind};

pub const ROAD_FLAG_BRIDGE: u8 = 1 << 0;
pub const ROAD_FLAG_TUNNEL: u8 = 1 << 1;
pub const ROAD_FLAG_ONEWAY: u8 = 1 << 2;
pub const ROAD_FLAG_SHOULDER_PAVED: u8 = 1 << 3;
pub const ROAD_FLAG_TOLL: u8 = 1 << 4;

const TOKEN_CHARS: [u8; 38] = *b"\x000123456789abcdefghijklmnopqrstuvwxyz_";

#[derive(Debug)]
pub enum SectorError {
    TooShort,
    NodeTableNotFound,
    Malformed(String),
}

impl fmt::Display for SectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SectorError::TooShort => write!(f, "sector binary too short"),
            SectorError::NodeTableNotFound => write!(f, "could not locate SCS node table"),
            SectorError::Malformed(s) => write!(f, "malformed sector: {s}"),
        }
    }
}

impl std::error::Error for SectorError {}

#[derive(Debug, Clone)]
pub struct ParsedRoad {
    pub uid: u64,
    pub start_uid: u64,
    pub end_uid: u64,
    pub look_token: String,
    pub road_class: u8,
    pub lanes_fwd: u8,
    pub lanes_bwd: u8,
    pub flags: u8,
    pub width_m: f32,
    pub speed_limit_kph: u8,
    pub points: Vec<[f32; 3]>,
}

#[derive(Debug, Clone)]
pub struct ParsedPrefab {
    pub uid: u64,
    pub token: String,
    pub kind: u8,
    pub flags: u8,
    pub node_uids: Vec<u64>,
    pub nodes: Vec<[f32; 3]>,
    pub curves: Vec<Vec<[f32; 3]>>,
}

#[derive(Debug, Clone)]
pub struct ParsedBuilding {
    pub cx: f32,
    pub cy: f32,
    pub cz: f32,
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    pub yaw_rad: f32,
    pub category: u8,
    pub roof_style: u8,
}

#[derive(Debug, Clone)]
pub struct ParsedProp {
    pub kind: u8,
    pub scale: f32,
    pub pos: [f32; 3],
    pub yaw_rad: f32,
}

#[derive(Debug, Clone)]
pub struct ParsedArea {
    pub kind: u8,
    pub elev: f32,
    pub points: Vec<[f32; 2]>,
}

#[derive(Debug, Clone)]
pub struct ParsedPoi {
    pub pos: [f32; 3],
    pub kind: u8,
    pub flags: u8,
    pub name_en: String,
    pub name_ja: String,
    pub country: String,
    pub icon_key: Option<String>,
    pub company_token: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PlacedModel {
    pub pmd_path: String,
    pub pos: [f32; 3],
    pub yaw_rad: f32,
    pub scale: f32,
    pub is_prefab: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedTrafficControl {
    pub pos: [f32; 3],
    pub bearing_deg: f32,
    pub kind: String,
    pub value: u16,
    pub is_fake: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_key: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedSector {
    pub sx: i32,
    pub sz: i32,
    pub roads: Vec<ParsedRoad>,
    pub prefabs: Vec<ParsedPrefab>,
    pub buildings: Vec<ParsedBuilding>,
    pub placed_models: Vec<PlacedModel>,
    pub props: Vec<ParsedProp>,
    pub areas: Vec<ParsedArea>,
    pub terrain_samples: Vec<[f32; 3]>,
    pub pois: Vec<ParsedPoi>,
    pub traffic_controls: Vec<ParsedTrafficControl>,
    pub ferry_ports: Vec<(String, [f32; 3])>,
}

fn sign_kind_to_traffic_control(
    kind: &SignKind,
    pos: [f32; 3],
    bearing_deg: f32,
) -> Option<ParsedTrafficControl> {
    match *kind {
        SignKind::SpeedLimit(kph) => Some(ParsedTrafficControl {
            pos,
            bearing_deg,
            kind: "speed_limit".to_string(),
            value: kph as u16,
            is_fake: false,
            icon_key: Some(format!("tc/speed_{}", ((kph + 5) / 10 * 10).clamp(30, 130))),
        }),
        SignKind::SpeedCamera { is_fake } => Some(ParsedTrafficControl {
            pos,
            bearing_deg,
            kind: if is_fake {
                "speed_camera_fake".to_string()
            } else {
                "speed_camera".to_string()
            },
            value: 0,
            is_fake,
            icon_key: Some(if is_fake {
                "tc/speed_camera_fake".to_string()
            } else {
                "tc/speed_camera".to_string()
            }),
        }),
        SignKind::Stop => Some(ParsedTrafficControl {
            pos,
            bearing_deg,
            kind: "stop".to_string(),
            value: 0,
            is_fake: false,
            icon_key: Some("tc/stop".to_string()),
        }),
        SignKind::Yield => Some(ParsedTrafficControl {
            pos,
            bearing_deg,
            kind: "yield".to_string(),
            value: 0,
            is_fake: false,
            icon_key: Some("tc/yield".to_string()),
        }),
        SignKind::NoOvertaking => Some(ParsedTrafficControl {
            pos,
            bearing_deg,
            kind: "no_overtake".to_string(),
            value: 0,
            is_fake: false,
            icon_key: Some("tc/no_overtake".to_string()),
        }),
        SignKind::RailwayCrossing => Some(ParsedTrafficControl {
            pos,
            bearing_deg,
            kind: "railway".to_string(),
            value: 0,
            is_fake: false,
            icon_key: Some("tc/railway".to_string()),
        }),
        SignKind::NoTrucks => Some(ParsedTrafficControl {
            pos,
            bearing_deg,
            kind: "no_trucks".to_string(),
            value: 0,
            is_fake: false,
            icon_key: Some("tc/no_trucks".to_string()),
        }),
        SignKind::HeightLimit(cm) => Some(ParsedTrafficControl {
            pos,
            bearing_deg,
            kind: "height_limit".to_string(),
            value: cm,
            is_fake: false,
            icon_key: None,
        }),
        SignKind::WeightLimit(kg) => Some(ParsedTrafficControl {
            pos,
            bearing_deg,
            kind: "weight_limit".to_string(),
            value: kg,
            is_fake: false,
            icon_key: None,
        }),
        SignKind::Other => None,
    }
}

#[derive(Debug, Clone, Copy)]
struct RawNode {
    uid: u64,
    x: f32,
    y: f32,
    z: f32,
    qw: f32,
    qx: f32,
    qy: f32,
    qz: f32,
    bw: u64,
    fw: u64,
}

/// Decodes a 64-bit SCS 38-char token into its lowercase string representation.
pub fn decode_token(mut t: u64) -> String {
    const MAX_TOKEN: u64 = 38u64.pow(12);
    if t == 0 || t >= MAX_TOKEN {
        return String::new();
    }
    let mut out = String::with_capacity(12);
    while t > 0 {
        let idx = (t % 38) as usize;
        let ch = TOKEN_CHARS[idx];
        if ch != 0 {
            out.push(ch as char);
        }
        t /= 38;
    }
    out
}

/// Encodes up to 12 characters into a 64-bit SCS 38-char token.
pub fn encode_token(s: &str) -> u64 {
    let mut acc: u64 = 0;
    let mut mul: u64 = 1;
    for ch in s.bytes().take(12) {
        let lc = ch.to_ascii_lowercase();
        let idx = match lc {
            b'0'..=b'9' => (lc - b'0' + 1) as u64,
            b'a'..=b'z' => (lc - b'a' + 11) as u64,
            b'_' => 37,
            _ => 0,
        };
        acc = acc.saturating_add(idx.saturating_mul(mul));
        mul = mul.saturating_mul(38);
    }
    acc
}

#[inline]
fn read_u32_le(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn read_i32_le(b: &[u8], off: usize) -> Option<i32> {
    let s = b.get(off..off + 4)?;
    Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn read_u64_le(b: &[u8], off: usize) -> Option<u64> {
    let s = b.get(off..off + 8)?;
    Some(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

#[inline]
fn read_f32_le(b: &[u8], off: usize) -> Option<f32> {
    let s = b.get(off..off + 4)?;
    Some(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_raw_node(data: &[u8], off: usize) -> Option<RawNode> {
    if off + 56 > data.len() {
        return None;
    }
    let uid = read_u64_le(data, off)?;
    let ix = read_i32_le(data, off + 8)?;
    let iy = read_i32_le(data, off + 12)?;
    let iz = read_i32_le(data, off + 16)?;
    let qw = read_f32_le(data, off + 20)?;
    let qx = read_f32_le(data, off + 24)?;
    let qy = read_f32_le(data, off + 28)?;
    let qz = read_f32_le(data, off + 32)?;
    let bw = read_u64_le(data, off + 36)?;
    let fw = read_u64_le(data, off + 44)?;
    Some(RawNode {
        uid,
        x: ix as f32 / 256.0,
        y: iy as f32 / 256.0,
        z: iz as f32 / 256.0,
        qw,
        qx,
        qy,
        qz,
        bw,
        fw,
    })
}

fn is_valid_node(n: &RawNode) -> bool {
    if ![n.x, n.y, n.z, n.qw, n.qx, n.qy, n.qz]
        .iter()
        .all(|v| v.is_finite())
    {
        return false;
    }
    let ql = n.qw * n.qw + n.qx * n.qx + n.qy * n.qy + n.qz * n.qz;
    (0.95..=1.05).contains(&ql)
        && n.x.abs() <= 500_000.0
        && n.z.abs() <= 500_000.0
        && n.y.abs() <= 20_000.0
}

fn validate_node_slice(data: &[u8], start: usize, cnt: usize) -> bool {
    let Some(end) = cnt.checked_mul(56).and_then(|n| start.checked_add(n)) else {
        return false;
    };
    if end > data.len() || cnt == 0 {
        return false;
    }
    // Check corners and evenly spaced samples
    let indices = [0, cnt - 1, cnt / 2, cnt / 4, (3 * cnt) / 4, 1.min(cnt - 1)];
    for idx in indices {
        match read_raw_node(data, start + idx * 56) {
            Some(n) if is_valid_node(&n) => {}
            _ => return false,
        }
    }
    let step = (cnt / 24).max(1);
    let mut k = 0;
    while k < cnt {
        match read_raw_node(data, start + k * 56) {
            Some(n) if is_valid_node(&n) => {}
            _ => return false,
        }
        k += step;
    }
    true
}

/// Locates the 56-byte tail node table in an ETS2/ATS `.base` or `.aux` sector file.
/// First checks the exact ETS2 1.53+ VisArea tail signature (`rem == 0` or `rem == 4 + vis_cnt * 8`),
/// then falls back to quaternion-validated scanning. Never panics on corrupted input.
fn find_tail_nodes(data: &[u8]) -> Result<(usize, usize), SectorError> {
    if data.len() < 20 + 4 + 56 {
        return Err(SectorError::TooShort);
    }

    // Pass 1: exact structural signature (node_count + cnt*56 + optional vis_area_list)
    let search_lo = 16usize;
    let search_hi = data.len().saturating_sub(60);
    let mut best_exact: Option<(usize, usize)> = None;

    for off in (search_lo..=search_hi).rev() {
        let Some(cnt_u32) = read_u32_le(data, off) else {
            continue;
        };
        let cnt = cnt_u32 as usize;
        if cnt == 0 || cnt > 250_000 {
            continue;
        }
        let Some(end) = cnt.checked_mul(56).and_then(|n| (off + 4).checked_add(n)) else {
            continue;
        };
        if end > data.len() {
            continue;
        }
        let rem = data.len() - end;
        let vis_tail_ok = rem == 0
            || (rem >= 4
                && (rem - 4).is_multiple_of(8)
                && read_u32_le(data, end).map(|v| v as usize) == Some((rem - 4) / 8));
        if !vis_tail_ok {
            continue;
        }
        if let Some((_, best_cnt)) = best_exact {
            if cnt <= best_cnt {
                continue;
            }
        }
        if validate_node_slice(data, off + 4, cnt) {
            best_exact = Some((off + 4, cnt));
            // Any valid outer table with exact vis tail and >= 10 nodes (or covering the tail) is definitive;
            // keep scanning only if cnt < 4 in case a small false match occurred right at the tail.
            if cnt >= 4 {
                break;
            }
        }
    }

    if let Some(found) = best_exact {
        return Ok(found);
    }

    // Pass 2: fallback scan for non-standard tails (e.g. older versions or .sbd files)
    let fallback_lo = data.len().saturating_sub(4_000_000).max(16);
    let mut best_fb: Option<(usize, usize)> = None;
    for off in (fallback_lo..=search_hi).rev() {
        let Some(cnt_u32) = read_u32_le(data, off) else {
            continue;
        };
        let cnt = cnt_u32 as usize;
        if !(2..=250_000).contains(&cnt) {
            continue;
        }
        let Some(end) = cnt.checked_mul(56).and_then(|n| (off + 4).checked_add(n)) else {
            continue;
        };
        if end > data.len() || (data.len() - end) > 262_144 {
            continue;
        }
        if let Some((_, best_cnt)) = best_fb {
            if cnt <= best_cnt {
                continue;
            }
        }
        if validate_node_slice(data, off + 4, cnt) {
            best_fb = Some((off + 4, cnt));
        }
    }

    best_fb.ok_or(SectorError::NodeTableNotFound)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeLinkRole {
    Bw,
    Fw,
}

fn quat_fwd(n: &RawNode) -> [f32; 3] {
    let fx = -2.0 * (n.qx * n.qz + n.qw * n.qy);
    let fy = -2.0 * (n.qy * n.qz - n.qw * n.qx);
    let fz = -(1.0 - 2.0 * (n.qx * n.qx + n.qy * n.qy));
    let norm = (fx * fx + fy * fy + fz * fz).sqrt();
    if norm > 1e-6 {
        [fx / norm, fy / norm, fz / norm]
    } else {
        [0.0, 0.0, -1.0]
    }
}

fn quat_yaw(n: &RawNode) -> f32 {
    let f = quat_fwd(n);
    (-f[0]).atan2(-f[2])
}

fn sample_hermite(
    n0: &RawNode,
    n1: &RawNode,
    length: f32,
    align_to_chord: bool,
    max_steps: usize,
    step_meters: f32,
) -> Vec<[f32; 3]> {
    let p0 = [n0.x, n0.y, n0.z];
    let p1 = [n1.x, n1.y, n1.z];
    let ab = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let chord = (ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2]).sqrt();
    let tan_len = if length.is_finite() && length > 0.5 && length < chord * 3.0 + 50.0 {
        length
    } else {
        chord
    };

    let mut f0 = quat_fwd(n0);
    let mut f1 = quat_fwd(n1);
    if align_to_chord {
        if f0[0] * ab[0] + f0[2] * ab[2] < 0.0 {
            f0 = [-f0[0], -f0[1], -f0[2]];
        }
        if f1[0] * ab[0] + f1[2] * ab[2] < 0.0 {
            f1 = [-f1[0], -f1[1], -f1[2]];
        }
    }

    let m0 = [f0[0] * tan_len, f0[1] * tan_len, f0[2] * tan_len];
    let m1 = [f1[0] * tan_len, f1[1] * tan_len, f1[2] * tan_len];

    let steps = ((tan_len.max(chord) / step_meters) as usize + 1).clamp(2, max_steps);
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        let vx = h00 * p0[0] + h10 * m0[0] + h01 * p1[0] + h11 * m1[0];
        let vy = h00 * p0[1] + h10 * m0[1] + h01 * p1[1] + h11 * m1[1];
        let vz = h00 * p0[2] + h10 * m0[2] + h01 * p1[2] + h11 * m1[2];
        pts.push([vx, vy, vz]);
    }
    pts
}

type RawItemEntry = (usize, u32, u64, Vec<(u64, NodeLinkRole)>);

/// Linear O(N) item scanner matching all `(itype: u32 in 1..=60, uid: u64 in item_to_nodes)`.
fn scan_items_linear(
    region: &[u8],
    base_offset: usize,
    item_to_nodes: &HashMap<u64, Vec<(u64, NodeLinkRole)>>,
) -> Vec<RawItemEntry> {
    if region.len() < 12 || item_to_nodes.is_empty() {
        return Vec::new();
    }
    let mut found_uids: HashSet<u64> = HashSet::with_capacity(item_to_nodes.len());
    let mut items = Vec::with_capacity(item_to_nodes.len());
    let limit = region.len() - 12;

    let mut pos = 0usize;
    while pos <= limit {
        // Fast check: little-endian u32 in 1..=60 has high 3 bytes == 0
        let b0 = region[pos];
        if (1..=60).contains(&b0)
            && region[pos + 1] == 0
            && region[pos + 2] == 0
            && region[pos + 3] == 0
        {
            if let Some(uid) = read_u64_le(region, pos + 4) {
                if let Some(nlist) = item_to_nodes.get(&uid) {
                    if found_uids.insert(uid) {
                        items.push((base_offset + pos, b0 as u32, uid, nlist.clone()));
                        pos += 12;
                        continue;
                    }
                }
            }
        }
        pos += 1;
    }

    items.sort_by_key(|x| x.0);
    items
}

type SectorItemSpan = (usize, usize, u32, u64, Vec<(u64, NodeLinkRole)>);

struct ParsedBinary {
    nodes: HashMap<u64, RawNode>,
    items: Vec<SectorItemSpan>,
}

/// Zero-clone hierarchical node lookup for nested SCS compound items (`itype 40`).
/// Innermost compound node tables shadow outer tables without copying `aux.nodes`.
struct NodeLookup<'a> {
    layers: Vec<&'a HashMap<u64, RawNode>>,
}

impl<'a> NodeLookup<'a> {
    fn single(nodes: &'a HashMap<u64, RawNode>) -> Self {
        Self {
            layers: vec![nodes],
        }
    }

    fn get(&self, uid: &u64) -> Option<&'a RawNode> {
        for layer in self.layers.iter().rev() {
            if let Some(n) = layer.get(uid) {
                return Some(n);
            }
        }
        None
    }
}

fn parse_binary_sector(data: &[u8]) -> Result<ParsedBinary, SectorError> {
    let (nodes_start, node_cnt) = find_tail_nodes(data)?;
    let mut nodes: HashMap<u64, RawNode> = HashMap::with_capacity(node_cnt);
    let mut item_to_nodes: HashMap<u64, Vec<(u64, NodeLinkRole)>> = HashMap::new();

    for k in 0..node_cnt {
        if let Some(n) = read_raw_node(data, nodes_start + k * 56) {
            if n.bw != 0 {
                item_to_nodes
                    .entry(n.bw)
                    .or_default()
                    .push((n.uid, NodeLinkRole::Bw));
            }
            if n.fw != 0 {
                item_to_nodes
                    .entry(n.fw)
                    .or_default()
                    .push((n.uid, NodeLinkRole::Fw));
            }
            nodes.insert(n.uid, n);
        }
    }

    let items_start = 20usize.min(nodes_start);
    let region_end = nodes_start.saturating_sub(4).max(items_start);
    let raw_items = scan_items_linear(&data[items_start..region_end], items_start, &item_to_nodes);

    let mut spans = Vec::with_capacity(raw_items.len());
    for i in 0..raw_items.len() {
        let (off, it, uid, ref nlist) = raw_items[i];
        let end = if i + 1 < raw_items.len() {
            raw_items[i + 1].0
        } else {
            region_end
        };
        if end > off && end <= data.len() {
            spans.push((off, end, it, uid, nlist.clone()));
        }
    }

    Ok(ParsedBinary {
        nodes,
        items: spans,
    })
}

fn visit_compound_items<F>(
    chunk: &[u8],
    outer_layers: &[&HashMap<u64, RawNode>],
    depth: u8,
    visit: &mut F,
) where
    F: FnMut(&[u8], u32, &[(u64, NodeLinkRole)], &NodeLookup<'_>),
{
    if depth >= 3 || chunk.len() < 73 {
        return;
    }
    let max_cnt = (chunk.len() - 73) / 56;
    let mut emb_start = chunk.len();
    let mut emb_nodes: HashMap<u64, RawNode> = HashMap::new();

    for cnt in (1..=max_cnt).rev() {
        let cand = chunk.len() - cnt * 56;
        if cand >= 73
            && read_u32_le(chunk, cand - 4) == Some(cnt as u32)
            && validate_node_slice(chunk, cand, cnt)
        {
            emb_start = cand - 4;
            for k in 0..cnt {
                if let Some(n) = read_raw_node(chunk, cand + k * 56) {
                    emb_nodes.insert(n.uid, n);
                }
            }
            break;
        }
    }

    if emb_nodes.is_empty() || emb_start <= 69 + 12 {
        return;
    }

    let mut sub_item_to_nodes: HashMap<u64, Vec<(u64, NodeLinkRole)>> = HashMap::new();
    for n in emb_nodes.values() {
        if n.bw != 0 {
            sub_item_to_nodes
                .entry(n.bw)
                .or_default()
                .push((n.uid, NodeLinkRole::Bw));
        }
        if n.fw != 0 {
            sub_item_to_nodes
                .entry(n.fw)
                .or_default()
                .push((n.uid, NodeLinkRole::Fw));
        }
    }

    let mut next_layers = Vec::with_capacity(outer_layers.len() + 1);
    next_layers.extend_from_slice(outer_layers);
    next_layers.push(&emb_nodes);
    let lookup = NodeLookup {
        layers: next_layers.clone(),
    };

    let sub_region = &chunk[69..emb_start];
    let raw_subs = scan_items_linear(sub_region, 0, &sub_item_to_nodes);
    for i in 0..raw_subs.len() {
        let (off, sit, _suid, ref snlist) = raw_subs[i];
        let end = if i + 1 < raw_subs.len() {
            raw_subs[i + 1].0
        } else {
            sub_region.len()
        };
        if end > off && end <= sub_region.len() {
            let sub_chunk = &sub_region[off..end];
            if sit == 40 {
                visit_compound_items(sub_chunk, &next_layers, depth + 1, visit);
            } else {
                visit(sub_chunk, sit, snlist, &lookup);
            }
        }
    }
}

fn classify_prefab_kind(token: &str, desc: &str) -> u8 {
    let s = format!("{token} {desc}").to_lowercase();
    if s.contains("roundabout") || s.contains("rabout") {
        1
    } else if s.contains("toll") {
        2
    } else if s.contains("gas") || s.contains("fuel") || s.contains("petrol") {
        3
    } else if s.contains("rest") || s.contains("hotel") || s.contains("motel") || s.contains("parking") {
        4
    } else if s.contains("ferry") || s.contains("port") || s.contains("harbor") || s.contains("train") {
        6
    } else if s.contains("garage") {
        7
    } else if s.contains("dealer") || s.contains("truck_dealer") {
        8
    } else if s.contains("service") || s.contains("repair") || s.contains("workshop") {
        9
    } else if s.contains("company") || s.contains("depot") || s.contains("factory") || s.contains("warehouse") || s.contains("quarry") || s.contains("farm") || s.contains("logistic") {
        5
    } else {
        0
    }
}

fn classify_building(desc: &str, token: &str) -> Option<(u8, u8)> {
    const BUILDING_KW: &[&str] = &[
        "/building/",
        "/landmark/",
        "warehouse",
        "factory",
        "hall",
        "office",
        "house",
        "apartment",
        "hotel",
        "station",
        "shop",
        "market",
        "garage",
        "depot",
        "farm",
        "barn",
        "silo",
        "tower",
        "church",
        "castle",
        "roof",
        "gatehouse",
        "admin_",
        "firestation",
        "inspection",
        "dealer",
        "truck_park",
        "terminal",
        "school",
        "hospital",
    ];
    const EXCLUDE: &[&str] = &[
        "tree", "fir", "pine", "spruce", "maple", "birch", "oak", "shrub", "bush", "grass",
        "decal", "dirt", "reed", "rock", "stone", "sediment", "sign", "lamp", "light", "pole",
        "tunnel", "bridge", "arch", "car", "truck", "trailer", "vehicle", "cone", "barrier",
    ];
    let s = format!("{token} {desc}").to_lowercase();
    if EXCLUDE.iter().any(|ex| s.contains(ex)) {
        return None;
    }
    if !BUILDING_KW.iter().any(|kw| s.contains(kw)) {
        return None;
    }
    let (cat, roof) = if s.contains("warehouse") || s.contains("hall") || s.contains("depot") || s.contains("factory") {
        (1, 3) // warehouse, sawtooth
    } else if s.contains("office") || s.contains("hotel") || s.contains("hospital") {
        (2, 0) // office, flat
    } else if s.contains("house") || s.contains("apartment") {
        (3, 1) // house, gable
    } else if s.contains("station") || s.contains("terminal") {
        (4, 0) // station, flat
    } else if s.contains("roof") {
        (5, 0) // roof, flat
    } else if s.contains("gatehouse") {
        (6, 0) // gatehouse
    } else if s.contains("tower") || s.contains("church") || s.contains("silo") {
        (7, 2) // tower, hip
    } else if s.contains("farm") || s.contains("barn") {
        (8, 1) // farm, gable
    } else {
        (0, 1) // generic, gable
    };
    Some((cat, roof))
}

fn classify_prop_model(desc: &str, token: &str) -> Option<u8> {
    let s = format!("{token} {desc}").to_lowercase();
    if s.contains("decal") || s.contains("stump") || s.contains("fallen") || s.contains("far") {
        return None;
    }
    if s.contains("pine") || s.contains("fir") || s.contains("spruce") || s.contains("conifer") {
        return Some(0); // tree_conifer
    }
    if s.contains("tree") || s.contains("maple") || s.contains("birch") || s.contains("oak") || s.contains("poplar") || s.contains("beech") {
        return Some(1); // tree_broadleaf
    }
    if s.contains("lamp") || s.contains("street_light") || s.contains("streetlight") {
        return Some(2); // lamp
    }
    if s.contains("sign") || s.contains("gantry") {
        return Some(4); // sign
    }
    if s.contains("barrier") || s.contains("cone") {
        return Some(5); // barrier
    }
    if s.contains("hedge") {
        return Some(6); // hedge
    }
    None
}

fn resolve_curve_pair<'a>(
    chunk: &[u8],
    nlist: &[(u64, NodeLinkRole)],
    nodes: &NodeLookup<'a>,
    offsets: (usize, usize),
) -> Option<(&'a RawNode, &'a RawNode)> {
    if chunk.len() >= offsets.1 + 8 {
        if let (Some(u0), Some(u1)) = (read_u64_le(chunk, offsets.0), read_u64_le(chunk, offsets.1))
        {
            if let (Some(n0), Some(n1)) = (nodes.get(&u0), nodes.get(&u1)) {
                return Some((n0, n1));
            }
        }
    }
    let fw = nlist
        .iter()
        .find(|(_, r)| *r == NodeLinkRole::Fw)
        .and_then(|(u, _)| nodes.get(u));
    let bw = nlist
        .iter()
        .find(|(_, r)| *r == NodeLinkRole::Bw)
        .and_then(|(u, _)| nodes.get(u));
    if let (Some(a), Some(b)) = (fw, bw) {
        return Some((a, b));
    }
    if nlist.len() >= 2 {
        if let (Some(a), Some(b)) = (nodes.get(&nlist[0].0), nodes.get(&nlist[1].0)) {
            return Some((a, b));
        }
    }
    None
}

fn offset_polyline_xz(pts: &[[f32; 3]], lateral_shift: f32) -> Vec<[f32; 3]> {
    let n = pts.len();
    if n < 2 || lateral_shift.abs() < 0.01 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = pts[i.saturating_sub(1)];
        let next = pts[(i + 1).min(n - 1)];
        let tx = next[0] - prev[0];
        let tz = next[2] - prev[2];
        let tlen = tx.hypot(tz).max(1e-4);
        let rx = -tz / tlen;
        let rz = tx / tlen;
        out.push([
            pts[i][0] + rx * lateral_shift,
            pts[i][1],
            pts[i][2] + rz * lateral_shift,
        ]);
    }
    out
}

fn is_real_3d_model(desc: &str, tok: &str) -> bool {
    if classify_building(desc, tok).is_some() {
        return true;
    }
    let s = format!("{tok} {desc}").to_lowercase();
    const EXCLUDE: &[&str] = &[
        "tree", "fir", "pine", "spruce", "maple", "birch", "oak", "shrub", "bush", "grass",
        "decal", "dirt", "reed", "rock", "stone", "sediment", "parked_car", "traffic",
    ];
    if EXCLUDE.iter().any(|ex| s.contains(ex)) {
        return false;
    }
    const STRUCTURE_KW: &[&str] = &[
        "bridge", "viaduct", "overpass", "tunnel", "arch", "crane", "ship", "ferry", "port",
        "toll", "gantry", "stadium", "monument", "silo", "harbor", "dock", "warehouse",
        "industrial", "building", "landmark", "terminal", "hangar", "church", "cathedral",
    ];
    STRUCTURE_KW.iter().any(|kw| s.contains(kw))
}

fn infer_road_fallback(look: &str) -> (u8, u8, u8, f32, u8, u8) {
    let lc = look.to_lowercase();
    let oneway = lc.contains("ow") || lc.contains("ramp") || lc.contains("oneway");
    let mut flags = 0u8;
    if oneway {
        flags |= ROAD_FLAG_ONEWAY;
    }
    if lc.contains("bridge") || lc.contains("viaduct") || lc.contains("overpass") {
        flags |= ROAD_FLAG_BRIDGE;
    }
    if lc.contains("tunnel") {
        flags |= ROAD_FLAG_TUNNEL;
    }
    if lc.contains("toll") {
        flags |= ROAD_FLAG_TOLL;
    }
    if lc.contains("hw") || lc.contains("motorway") || lc.contains("autobahn") || lc.contains("freeway") {
        flags |= ROAD_FLAG_SHOULDER_PAVED;
        return (0, 2, if oneway { 0 } else { 2 }, 15.0, 90, flags);
    }
    if lc.contains("ramp") || lc.contains("exit") {
        return (6, 1, 0, 7.0, 60, flags | ROAD_FLAG_ONEWAY);
    }
    if lc.contains("dirt") || lc.contains("gravel") || lc.ends_with("md") {
        return (5, 1, 1, 6.0, 40, flags);
    }
    if lc.contains("2") {
        return (1, 2, if oneway { 0 } else { 2 }, 12.0, 80, flags);
    }
    (3, 1, if oneway { 0 } else { 1 }, 8.5, 60, flags)
}

fn format_road_shield_label(tok: &str) -> String {
    let raw = tok.strip_prefix("road_").unwrap_or(tok);
    // Match US/CA Interstate/US/State highway tokens: is5, is405, us101, az77, ca99
    if let Some(rest) = raw.strip_prefix("is") {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            return format!("I-{rest}");
        }
    }
    if let Some(rest) = raw.strip_prefix("us") {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            return format!("US-{rest}");
        }
    }
    // Check underscore-separated European shields: b_e40 -> E40, de_a1 -> A1, uk_a20 -> A20, ca_r1 -> CA-1
    if let Some((prefix, suffix)) = raw.split_once('_') {
        if prefix.len() <= 3 && !suffix.is_empty() {
            if let Some(rnum) = suffix.strip_prefix('r') {
                if !rnum.is_empty() && rnum.chars().all(|c| c.is_ascii_digit()) {
                    return format!("{}-{rnum}", prefix.to_uppercase());
                }
            }
            return suffix.to_uppercase();
        }
    }
    // Generic US state route like az77 -> AZ-77
    let split_pos = raw.find(|c: char| c.is_ascii_digit());
    if let Some(pos) = split_pos {
        if pos == 2 && raw[pos..].chars().all(|c| c.is_ascii_digit()) {
            return format!("{}-{}", raw[..pos].to_uppercase(), &raw[pos..]);
        }
    }
    raw.replace('_', " ").to_uppercase()
}

fn extract_localized_key_from_cutscene(chunk: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(chunk);
    let start = s.find("@@")?;
    let rest = &s[start + 2..];
    let end = rest.find("@@")?;
    let key = rest[..end].trim();
    if !key.is_empty() && key.len() <= 64 {
        Some(key.to_lowercase())
    } else {
        None
    }
}

fn humanize_token(tok: &str) -> String {
    tok.split('_')
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut cs = part.chars();
            match cs.next() {
                None => String::new(),
                Some(c) => c.to_uppercase().collect::<String>() + cs.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_clean_token(tok: &str) -> bool {
    (2..=12).contains(&tok.len())
        && tok
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Parses `.base` and optional `.aux` binary SCS sector files into copyright-clean 3D sector geometry.
pub fn parse_sector_files(
    sx: i32,
    sz: i32,
    base_bytes: &[u8],
    aux_bytes: Option<&[u8]>,
    defs: &SiiDefs,
) -> Result<ParsedSector, SectorError> {
    parse_sector_files_with_ppd(sx, sz, base_bytes, aux_bytes, defs, None)
}

/// Parses `.base` and `.aux` with optional `.ppd` prefab geometry & spawn-point cache.
pub fn parse_sector_files_with_ppd(
    sx: i32,
    sz: i32,
    base_bytes: &[u8],
    aux_bytes: Option<&[u8]>,
    defs: &SiiDefs,
    ppd_cache: Option<&PpdCache>,
) -> Result<ParsedSector, SectorError> {
    let base = parse_binary_sector(base_bytes)?;

    let mut out = ParsedSector {
        sx,
        sz,
        ..Default::default()
    };

    let mut seen_cities: HashSet<String> = HashSet::new();

    // 1. Process .base items
    for (off, end, it, uid, nlist) in &base.items {
        let chunk = &base_bytes[*off..*end];
        match *it {
            1 => {
                // Terrain
                for (u, _) in nlist {
                    if let Some(n) = base.nodes.get(u) {
                        out.terrain_samples.push([n.x, n.y, n.z]);
                    }
                }
            }
            3 => {
                // Road — NOTE: chunk[52..56] is MapItem.Flags where byte 53 is DlcGuard (NOT bridge/tunnel/toll flags!).
                // Always classify road flags cleanly from SII road_look definitions + look token semantics.
                let look = if chunk.len() >= 69 {
                    read_u64_le(chunk, 61).map(decode_token).unwrap_or_default()
                } else {
                    String::new()
                };
                let base_lookup = NodeLookup::single(&base.nodes);

                let (n0, n1, rlen) = if chunk.len() >= 269 {
                    let sn = read_u64_le(chunk, 249).unwrap_or(0);
                    let en = read_u64_le(chunk, 257).unwrap_or(0);
                    let rl = read_f32_le(chunk, 265).unwrap_or(0.0);
                    if let (Some(a), Some(b)) = (base.nodes.get(&sn), base.nodes.get(&en)) {
                        (a, b, rl)
                    } else if let Some((a, b)) = resolve_curve_pair(chunk, nlist, &base_lookup, (249, 257)) {
                        (a, b, 0.0)
                    } else {
                        continue;
                    }
                } else if let Some((a, b)) = resolve_curve_pair(chunk, nlist, &base_lookup, (65, 73)) {
                    (a, b, 0.0)
                } else {
                    continue;
                };

                let pts = sample_hermite(n0, n1, rlen, false, 16, 12.0);
                if pts.len() < 2 {
                    continue;
                }

                if let Some(rdef) = defs.road_looks.get(&look) {
                    let mut fl = 0u8;
                    if rdef.oneway {
                        fl |= ROAD_FLAG_ONEWAY;
                    }
                    if rdef.shoulder_paved {
                        fl |= ROAD_FLAG_SHOULDER_PAVED;
                    }
                    if rdef.is_bridge {
                        fl |= ROAD_FLAG_BRIDGE;
                    }
                    if rdef.is_tunnel {
                        fl |= ROAD_FLAG_TUNNEL;
                    }
                    if rdef.is_toll {
                        fl |= ROAD_FLAG_TOLL;
                    }
                    if rdef.road_offset > 0.1 && rdef.lanes_fwd > 0 && rdef.lanes_bwd > 0 {
                        let right_w = rdef.size_right.max(4.0);
                        let left_w = rdef.size_left.max(4.0);
                        let right_pts =
                            offset_polyline_xz(&pts, rdef.road_offset + right_w * 0.5);
                        let left_pts =
                            offset_polyline_xz(&pts, -(rdef.road_offset + left_w * 0.5));
                        out.roads.push(ParsedRoad {
                            uid: *uid,
                            start_uid: n0.uid,
                            end_uid: n1.uid,
                            look_token: look.clone(),
                            road_class: rdef.road_class,
                            lanes_fwd: rdef.lanes_fwd,
                            lanes_bwd: 0,
                            flags: fl | ROAD_FLAG_ONEWAY,
                            width_m: right_w,
                            speed_limit_kph: rdef.speed_limit_kph,
                            points: right_pts,
                        });
                        out.roads.push(ParsedRoad {
                            uid: uid.wrapping_add(0x4000_0000),
                            start_uid: n1.uid,
                            end_uid: n0.uid,
                            look_token: look,
                            road_class: rdef.road_class,
                            lanes_fwd: rdef.lanes_bwd,
                            lanes_bwd: 0,
                            flags: fl | ROAD_FLAG_ONEWAY,
                            width_m: left_w,
                            speed_limit_kph: rdef.speed_limit_kph,
                            points: left_pts,
                        });
                    } else {
                        out.roads.push(ParsedRoad {
                            uid: *uid,
                            start_uid: n0.uid,
                            end_uid: n1.uid,
                            look_token: look,
                            road_class: rdef.road_class,
                            lanes_fwd: rdef.lanes_fwd,
                            lanes_bwd: rdef.lanes_bwd,
                            flags: fl,
                            width_m: rdef.width_m,
                            speed_limit_kph: rdef.speed_limit_kph,
                            points: pts,
                        });
                    }
                } else {
                    let (road_class, lanes_fwd, lanes_bwd, width_m, speed_limit_kph, flags) =
                        infer_road_fallback(&look);
                    out.roads.push(ParsedRoad {
                        uid: *uid,
                        start_uid: n0.uid,
                        end_uid: n1.uid,
                        look_token: look,
                        road_class,
                        lanes_fwd,
                        lanes_bwd,
                        flags,
                        width_m,
                        speed_limit_kph,
                        points: pts,
                    });
                }
            }
            4 => {
                // Prefab — read exact ordered node_uids & origin index from .base chunk
                let mut p_nodes: Vec<&RawNode> = Vec::new();
                let mut origin_hint: Option<usize> = None;
                if chunk.len() >= 81 {
                    let add_cnt = read_u32_le(chunk, 73).unwrap_or(0) as usize;
                    if add_cnt <= 64 {
                        let nc_off = 77 + add_cnt * 8;
                        if nc_off + 4 <= chunk.len() {
                            let nc = read_u32_le(chunk, nc_off).unwrap_or(0) as usize;
                            let uids_off = nc_off + 4;
                            if (1..=32).contains(&nc) && uids_off + nc * 8 <= chunk.len() {
                                let mut ordered = Vec::with_capacity(nc);
                                for k in 0..nc {
                                    if let Some(u) = read_u64_le(chunk, uids_off + k * 8) {
                                        if let Some(n) = base.nodes.get(&u) {
                                            ordered.push(n);
                                        }
                                    }
                                }
                                if ordered.len() == nc {
                                    p_nodes = ordered;
                                    origin_hint = chunk
                                        .get(uids_off + nc * 8 + 12)
                                        .map(|&b| b as usize);
                                }
                            }
                        }
                    }
                }
                if p_nodes.is_empty() {
                    p_nodes = nlist
                        .iter()
                        .filter_map(|(u, _)| base.nodes.get(u))
                        .collect();
                }
                if p_nodes.is_empty() {
                    continue;
                }
                let tok = if chunk.len() >= 65 {
                    read_u64_le(chunk, 57).map(decode_token).unwrap_or_default()
                } else {
                    String::new()
                };
                let desc = defs.prefab_descs.get(&tok).map(|s| s.as_str()).unwrap_or("");
                let ppd_path = defs.prefab_ppd_paths.get(&tok);
                let kind = classify_prefab_kind(&tok, desc);

                let mut used_real_ppd = false;
                let mut curves = Vec::new();
                if let (Some(cache), Some(ppd_rel)) = (ppd_cache, ppd_path) {
                    if let Some(ppd) = cache.get(ppd_rel) {
                        let world_ports: Vec<([f32; 3], [f32; 3])> = p_nodes
                            .iter()
                            .map(|n| ([n.x, n.y, n.z], quat_fwd(n)))
                            .collect();
                        let aligned = align_ppd_ordered(ppd, &world_ports, origin_hint);
                        if !aligned.curves.is_empty() {
                            curves = aligned.curves;
                            used_real_ppd = true;
                        }
                        for (poly_kind, poly_y, poly_pts) in aligned.map_polys {
                            out.areas.push(ParsedArea {
                                kind: poly_kind,
                                elev: poly_y,
                                points: poly_pts,
                            });
                        }
                        if let Some(pmd_path) = defs.prefab_pmd_paths.get(&tok) {
                            out.placed_models.push(PlacedModel {
                                pmd_path: pmd_path.clone(),
                                pos: aligned.world_model_origin,
                                yaw_rad: aligned.world_model_yaw_rad,
                                scale: 1.0,
                                is_prefab: true,
                            });
                        }
                        for (sp_pos, sp_kind, sp_icon, sp_en, sp_ja) in aligned.spawn_pois {
                            out.pois.push(ParsedPoi {
                                pos: sp_pos,
                                kind: sp_kind,
                                flags: 0,
                                name_en: sp_en.to_string(),
                                name_ja: sp_ja.to_string(),
                                country: String::new(),
                                icon_key: Some(sp_icon.to_string()),
                                company_token: None,
                            });
                        }
                        for (sem_pos, sem_bearing, sem_type) in aligned.semaphores {
                            out.traffic_controls.push(ParsedTrafficControl {
                                pos: sem_pos,
                                bearing_deg: sem_bearing,
                                kind: "signal".to_string(),
                                value: sem_type.min(u16::MAX as u32) as u16,
                                is_fake: false,
                                icon_key: Some("tc/signal".to_string()),
                            });
                        }
                        for (sg_pos, sg_bearing, sg_tok_raw) in aligned.signs {
                            let sg_tok = decode_token(sg_tok_raw);
                            if let Some(sdef) = defs.sign_defs.get(&sg_tok) {
                                if let Some(tc) =
                                    sign_kind_to_traffic_control(&sdef.kind, sg_pos, sg_bearing)
                                {
                                    out.traffic_controls.push(tc);
                                }
                            }
                        }
                    }
                }

                if !used_real_ppd {
                    let max_ports = p_nodes.len().min(8);
                    for a_i in 0..max_ports {
                        for b_i in (a_i + 1)..max_ports {
                            let c_pts = sample_hermite(p_nodes[a_i], p_nodes[b_i], 0.0, true, 6, 10.0);
                            curves.push(c_pts);
                        }
                    }
                }

                let node_uids: Vec<u64> = p_nodes.iter().map(|n| n.uid).collect();
                let node_coords: Vec<[f32; 3]> = p_nodes.iter().map(|n| [n.x, n.y, n.z]).collect();

                // Fallback POI if no spawn_points came from .ppd (or toll/border_crossing prefab)
                // NOTE: Real ferries/trains come exclusively from it=19 Ferry items & it=18 MapOverlay items
                // (never from freight depot/rail prefabs whose names contain "port" or "train").
                let pf_lc = format!("{tok} {desc}").to_lowercase();
                let is_real_border_prefab = pf_lc.contains("/border_crossing/")
                    || pf_lc.contains("/border_gate/")
                    || pf_lc.contains("/customs/")
                    || pf_lc.contains("border_crossing");
                if !used_real_ppd || kind == 2 || is_real_border_prefab {
                    let poi_spec = if kind == 2 {
                        Some((12u8, "road/road_toll_ico", "Toll Gate", "料金所"))
                    } else if is_real_border_prefab {
                        Some((13u8, "road/road_border_ico", "Border Crossing", "国境検問所"))
                    } else {
                        match kind {
                            3 if !used_real_ppd => Some((3u8, "map/gas_ico", "Fuel Station", "ガソリンスタンド")),
                            4 if !used_real_ppd => Some((2u8, "map/parking_ico", "Rest Area", "休憩所")),
                            7 if !used_real_ppd => Some((6u8, "map/garage_large_ico", "Garage", "ガレージ")),
                            8 if !used_real_ppd => Some((5u8, "map/dealer_ico", "Truck Dealer", "ディーラー")),
                            9 if !used_real_ppd => Some((4u8, "map/service_ico", "Service Shop", "修理工場")),
                            _ => None,
                        }
                    };
                    if let Some((pk, icon_key, en, ja)) = poi_spec {
                        let count_f = node_coords.len() as f32;
                        let avg = [
                            node_coords.iter().map(|p| p[0]).sum::<f32>() / count_f,
                            node_coords.iter().map(|p| p[1]).sum::<f32>() / count_f,
                            node_coords.iter().map(|p| p[2]).sum::<f32>() / count_f,
                        ];
                        out.pois.push(ParsedPoi {
                            pos: avg,
                            kind: pk,
                            flags: 0,
                            name_en: en.to_string(),
                            name_ja: ja.to_string(),
                            country: String::new(),
                            icon_key: Some(icon_key.to_string()),
                            company_token: None,
                        });
                    }
                }

                out.prefabs.push(ParsedPrefab {
                    uid: *uid,
                    token: tok,
                    kind,
                    flags: 0,
                    node_uids,
                    nodes: node_coords,
                    curves,
                });
            }
            19 if chunk.len() >= 65 => {
                // Real SCS Ferry / Train Shuttle item (verified in ETS2/ATS .base archives)
                let Some(tok_raw) = read_u64_le(chunk, 57) else {
                    continue;
                };
                let tok = decode_token(tok_raw);
                let Some(fdef) = defs.ferries.get(&tok) else {
                    continue;
                };
                let node = if chunk.len() >= 81 {
                    read_u64_le(chunk, 73)
                        .and_then(|u| base.nodes.get(&u))
                        .or_else(|| nlist.first().and_then(|(u, _)| base.nodes.get(u)))
                } else {
                    nlist.first().and_then(|(u, _)| base.nodes.get(u))
                };
                if let Some(n) = node {
                    let pos = [n.x, n.y, n.z];
                    out.ferry_ports.push((tok.clone(), pos));
                    let icon_key = if fdef.is_train {
                        "road/road_train_ico"
                    } else {
                        "road/road_port_overlay"
                    };
                    out.pois.push(ParsedPoi {
                        pos,
                        kind: 7,
                        flags: u8::from(fdef.is_train),
                        name_en: fdef.name_en.clone(),
                        name_ja: if fdef.name_ja.is_empty() {
                            fdef.name_en.clone()
                        } else {
                            fdef.name_ja.clone()
                        },
                        country: String::new(),
                        icon_key: Some(icon_key.to_string()),
                        company_token: None,
                    });
                }
            }
            12 => {
                // City item: filter against loaded SII cities when available to eliminate non-city hashes
                if chunk.len() >= 65 {
                    if let Some(tok_raw) = read_u64_le(chunk, 57) {
                        let tok = decode_token(tok_raw);
                        if tok.is_empty() || (!defs.cities.is_empty() && !defs.cities.contains_key(&tok)) {
                            continue;
                        }
                        if seen_cities.insert(tok.clone()) {
                            if let Some((u, _)) = nlist.first() {
                                if let Some(n) = base.nodes.get(u) {
                                    let (name_en, name_ja, country) =
                                        if let Some(cdef) = defs.cities.get(&tok) {
                                            (
                                                cdef.name_en.clone(),
                                                cdef.name_ja.clone(),
                                                cdef.country.clone(),
                                            )
                                        } else {
                                            let mut chars = tok.chars();
                                            let cap = match chars.next() {
                                                None => String::new(),
                                                Some(c) => {
                                                    c.to_uppercase().collect::<String>()
                                                        + chars.as_str()
                                                }
                                            };
                                            let ja = defs
                                                .locale_ja
                                                .get(&tok)
                                                .cloned()
                                                .unwrap_or_else(|| cap.clone());
                                            (cap, ja, String::new())
                                        };
                                    out.pois.push(ParsedPoi {
                                        pos: [n.x, n.y, n.z],
                                        kind: 0, // city
                                        flags: 0,
                                        name_en,
                                        name_ja,
                                        country,
                                        icon_key: None,
                                        company_token: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            18 if chunk.len() >= 65 => {
                // Real SCS MapOverlay item (road number shields, special overlays, photo trophies)
                let fl_lo = read_u32_le(chunk, 52).unwrap_or(0) & 0xFF;
                let Some(tok_raw) = read_u64_le(chunk, 57) else {
                    continue;
                };
                let tok = decode_token(tok_raw);
                if tok.is_empty() || !is_clean_token(&tok) {
                    continue;
                }
                let Some(n) = nlist.first().and_then(|(u, _)| base.nodes.get(u)) else {
                    continue;
                };
                let pos = [n.x, n.y, n.z];
                let special = match tok.as_str() {
                    "port_overlay" | "road_port_overlay" => {
                        Some((7u8, "road/road_port_overlay", "Ferry Port", "フェリー港"))
                    }
                    "train_ico" | "road_train_ico" => {
                        Some((7u8, "road/road_train_ico", "Train Shuttle", "列車シャトル"))
                    }
                    "toll_ico" | "road_toll_ico" => {
                        Some((12u8, "road/road_toll_ico", "Toll Gate", "料金所"))
                    }
                    "border_ico" | "road_border_ico" => {
                        Some((13u8, "road/road_border_ico", "Border Crossing", "国境検問所"))
                    }
                    "agri_check" | "road_agri_check" => {
                        Some((13u8, "road/road_agri_check", "Inspection Station", "検疫所"))
                    }
                    "weigh_ico" | "road_weigh_ico" => {
                        Some((10u8, "road/road_weigh_ico", "Weigh Station", "計量所"))
                    }
                    _ => None,
                };
                if let Some((pk, icon_key, en, ja)) = special {
                    out.pois.push(ParsedPoi {
                        pos,
                        kind: pk,
                        flags: 0,
                        name_en: en.to_string(),
                        name_ja: ja.to_string(),
                        country: String::new(),
                        icon_key: Some(icon_key.to_string()),
                        company_token: None,
                    });
                } else if fl_lo == 0 {
                    let with_prefix = if tok.starts_with("road_") {
                        tok.clone()
                    } else {
                        format!("road_{tok}")
                    };
                    if defs.overlay_road_shields.contains(&tok)
                        || defs.overlay_road_shields.contains(&with_prefix)
                    {
                        let shield_label = format_road_shield_label(&tok);
                        out.pois.push(ParsedPoi {
                            pos,
                            kind: 9, // road number shield
                            flags: 0,
                            name_en: shield_label.clone(),
                            name_ja: shield_label,
                            country: String::new(),
                            icon_key: Some(format!("road/{with_prefix}")),
                            company_token: None,
                        });
                    }
                } else if fl_lo == 0x04 {
                    let en = defs
                        .locale_ja
                        .get(&tok)
                        .cloned()
                        .unwrap_or_else(|| humanize_token(&tok));
                    let ja = defs
                        .locale_ja
                        .get(&tok)
                        .cloned()
                        .unwrap_or_else(|| en.clone());
                    out.pois.push(ParsedPoi {
                        pos,
                        kind: 15, // photo trophy / sight
                        flags: 0,
                        name_en: en,
                        name_ja: ja,
                        country: String::new(),
                        icon_key: Some("map/photo_sight_not_captured".to_string()),
                        company_token: None,
                    });
                }
            }
            34 if chunk.len() >= 73 => {
                // Real SCS Trigger item (parking, weigh station, toll gate, border/inspection)
                let pts: Vec<[f32; 3]> = nlist
                    .iter()
                    .filter_map(|(u, _)| base.nodes.get(u))
                    .map(|n| [n.x, n.y, n.z])
                    .collect();
                if pts.is_empty() {
                    continue;
                }
                let cnt = pts.len() as f32;
                let avg = [
                    pts.iter().map(|p| p[0]).sum::<f32>() / cnt,
                    pts.iter().map(|p| p[1]).sum::<f32>() / cnt,
                    pts.iter().map(|p| p[2]).sum::<f32>() / cnt,
                ];
                let mut seen_kinds: HashSet<u8> = HashSet::new();
                let limit = chunk.len().saturating_sub(8);
                let mut off = 57usize;
                while off <= limit {
                    if let Some(tok_raw) = read_u64_le(chunk, off) {
                        let tok = decode_token(tok_raw);
                        let spec = if tok == "hud_parking" {
                            Some((2u8, "map/parking_ico", "Rest Area", "休憩所"))
                        } else if tok == "weigh" || tok == "weight_check" {
                            Some((10u8, "map/weigh_station_ico", "Weigh Station", "計量所"))
                        } else if tok == "toll_start"
                            || tok == "toll_end"
                            || tok == "toll_onetime"
                            || tok.starts_with("toll_")
                        {
                            Some((12u8, "road/road_toll_ico", "Toll Gate", "料金所"))
                        } else if tok == "agri_check" {
                            Some((13u8, "road/road_agri_check", "Inspection Station", "検疫所"))
                        } else if tok == "border" || tok == "customs" {
                            Some((13u8, "road/road_border_ico", "Border Crossing", "国境検問所"))
                        } else {
                            None
                        };
                        if let Some((pk, icon_key, en, ja)) = spec {
                            if seen_kinds.insert(pk) {
                                out.pois.push(ParsedPoi {
                                    pos: avg,
                                    kind: pk,
                                    flags: 0,
                                    name_en: en.to_string(),
                                    name_ja: ja.to_string(),
                                    country: String::new(),
                                    icon_key: Some(icon_key.to_string()),
                                    company_token: None,
                                });
                            }
                        }
                    }
                    off += 4;
                }
            }
            46 if chunk.len() >= 65 => {
                // Real SCS Cutscene item: keep ONLY viewpoints (`viewpoint_cutscene.sii`)
                const VP_SIG: &[u8] = b"viewpoint_cutscene";
                if chunk.windows(VP_SIG.len()).any(|w| w == VP_SIG) {
                    if let Some(n) = nlist.first().and_then(|(u, _)| base.nodes.get(u)) {
                        let loc_key = extract_localized_key_from_cutscene(chunk);
                        let (name_en, name_ja) = if let Some(ref k) = loc_key {
                            let ja = defs
                                .locale_ja
                                .get(k)
                                .cloned()
                                .unwrap_or_else(|| humanize_token(k));
                            (humanize_token(k), ja)
                        } else {
                            ("Viewpoint".to_string(), "展望台".to_string())
                        };
                        out.pois.push(ParsedPoi {
                            pos: [n.x, n.y, n.z],
                            kind: 14, // viewpoint
                            flags: 0,
                            name_en,
                            name_ja,
                            country: String::new(),
                            icon_key: Some("map/viewpoint".to_string()),
                            company_token: None,
                        });
                    }
                }
            }
            36 if chunk.len() >= 65 => {
                // Real SCS Sign item (speed limit, speed camera, STOP, yield, railway, no overtake, no trucks)
                let Some(tok_raw) = read_u64_le(chunk, 57) else {
                    continue;
                };
                let tok = decode_token(tok_raw);
                let node = if chunk.len() >= 73 {
                    read_u64_le(chunk, 65)
                        .and_then(|u| base.nodes.get(&u))
                        .or_else(|| nlist.first().and_then(|(u, _)| base.nodes.get(u)))
                } else {
                    nlist.first().and_then(|(u, _)| base.nodes.get(u))
                };
                let Some(n) = node else {
                    continue;
                };
                let bearing = quat_yaw(n).to_degrees().rem_euclid(360.0);
                if let Some(sdef) = defs.sign_defs.get(&tok) {
                    if let Some(tc) = sign_kind_to_traffic_control(&sdef.kind, [n.x, n.y, n.z], bearing)
                    {
                        out.traffic_controls.push(tc);
                    }
                } else {
                    let lc = tok.to_lowercase();
                    if lc.contains("speedcam") || lc.contains("radar_cam") {
                        let is_fake = lc.contains("fake") || lc.contains("dummy");
                        out.traffic_controls.push(ParsedTrafficControl {
                            pos: [n.x, n.y, n.z],
                            bearing_deg: bearing,
                            kind: if is_fake {
                                "speed_camera_fake".to_string()
                            } else {
                                "speed_camera".to_string()
                            },
                            value: 0,
                            is_fake,
                            icon_key: Some(if is_fake {
                                "tc/speed_camera_fake".to_string()
                            } else {
                                "tc/speed_camera".to_string()
                            }),
                        });
                    }
                }
            }
            42 if chunk.len() >= 65 => {
                // MapArea polygon
                let ncnt = read_u32_le(chunk, 57).unwrap_or(0) as usize;
                if (3..=64).contains(&ncnt) && 61 + ncnt * 8 <= chunk.len() {
                    let color_idx = if chunk.len() >= 65 + ncnt * 8 {
                        read_u32_le(chunk, 61 + ncnt * 8).unwrap_or(0)
                    } else {
                        0
                    };
                    let mut pts = Vec::with_capacity(ncnt);
                    let mut elev_sum = 0.0f32;
                    for k in 0..ncnt {
                        if let Some(u) = read_u64_le(chunk, 61 + k * 8) {
                            if let Some(n) = base.nodes.get(&u) {
                                pts.push([n.x, n.z]);
                                elev_sum += n.y;
                            }
                        }
                    }
                    if pts.len() >= 3 {
                        let avg_y = elev_sum / pts.len() as f32;
                        let kind = match color_idx {
                            1 => 0, // water
                            2 => 2, // industrial/building zone
                            3 => 1, // park_forest
                            0 => 3, // urban_plaza
                            _ => 4, // farmland
                        };
                        out.areas.push(ParsedArea {
                            kind,
                            elev: avg_y,
                            points: pts,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    // 1b. Scan `.base` for Company items (itype == 6) which often point TO node UIDs rather than being linked via node.bw/fw
    if !defs.companies.is_empty() && !defs.cities.is_empty() {
        let mut seen_company_uids: HashSet<u64> = HashSet::new();
        let mut pos = 20usize;
        let scan_limit = base_bytes.len().saturating_sub(89);
        while pos <= scan_limit {
            if base_bytes[pos] == 6
                && base_bytes[pos + 1] == 0
                && base_bytes[pos + 2] == 0
                && base_bytes[pos + 3] == 0
            {
                if let (Some(item_uid), Some(city_tok_raw), Some(comp_tok_raw), Some(node_uid)) = (
                    read_u64_le(base_bytes, pos + 4),
                    read_u64_le(base_bytes, pos + 57),
                    read_u64_le(base_bytes, pos + 73),
                    read_u64_le(base_bytes, pos + 81),
                ) {
                    if let Some(n) = base.nodes.get(&node_uid) {
                        let city_tok = decode_token(city_tok_raw);
                        let comp_tok = decode_token(comp_tok_raw);
                        if defs.cities.contains_key(&city_tok) {
                            if let Some(cdef) = defs.companies.get(&comp_tok) {
                                if seen_company_uids.insert(item_uid) {
                                    out.pois.push(ParsedPoi {
                                        pos: [n.x, n.y, n.z],
                                        kind: 1, // company depot
                                        flags: 0,
                                        name_en: cdef.name.clone(),
                                        name_ja: cdef.name.clone(),
                                        country: String::new(),
                                        icon_key: Some(format!("company/{comp_tok}")),
                                        company_token: Some(comp_tok),
                                    });
                                    pos += 89;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
            pos += 1;
        }
    }

    // 2. Process .aux items (terrain, buildings, props, compounds) with zero-clone compound lookup
    if let Some(aux_data) = aux_bytes {
        if let Ok(aux) = parse_binary_sector(aux_data) {
            let mut process_aux_item =
                |chunk: &[u8], it: u32, nlist: &[(u64, NodeLinkRole)], nodes: &NodeLookup<'_>| {
                    match it {
                        1 => {
                            for (u, _) in nlist {
                                if let Some(n) = nodes.get(u) {
                                    out.terrain_samples.push([n.x, n.y, n.z]);
                                }
                            }
                        }
                        5 if chunk.len() >= 65 => {
                            let Some(tok_raw) = read_u64_le(chunk, 57) else {
                                return;
                            };
                            let tok = decode_token(tok_raw);
                            let desc = defs.model_descs.get(&tok).map(|s| s.as_str()).unwrap_or(&tok);
                            let kmin = [
                                read_f32_le(chunk, 12).unwrap_or(0.0),
                                read_f32_le(chunk, 16).unwrap_or(0.0),
                                read_f32_le(chunk, 20).unwrap_or(0.0),
                            ];
                            let kmax = [
                                read_f32_le(chunk, 32).unwrap_or(0.0),
                                read_f32_le(chunk, 36).unwrap_or(0.0),
                                read_f32_le(chunk, 40).unwrap_or(0.0),
                            ];
                            if !kmin.iter().chain(kmax.iter()).all(|v| v.is_finite()) {
                                return;
                            }
                            let sx = (kmax[0] - kmin[0]).abs();
                            let sy = (kmax[1] - kmin[1]).abs();
                            let sz = (kmax[2] - kmin[2]).abs();
                            let Some(node) = nlist.first().and_then(|(u, _)| nodes.get(u)) else {
                                return;
                            };
                            let yaw = quat_yaw(node);
                            let (cx, cy, cz) = if sx > 0.1 && sz > 0.1 && sx < 500.0 && sz < 500.0 {
                                ((kmin[0] + kmax[0]) * 0.5, kmin[1], (kmin[2] + kmax[2]) * 0.5)
                            } else {
                                (node.x, node.y, node.z)
                            };

                            if is_real_3d_model(desc, &tok) {
                                if let Some(pmd_path) = defs.model_pmd_paths.get(&tok) {
                                    out.placed_models.push(PlacedModel {
                                        pmd_path: pmd_path.clone(),
                                        pos: [node.x, node.y, node.z],
                                        yaw_rad: yaw,
                                        scale: 1.0,
                                        is_prefab: false,
                                    });
                                }
                            }
                            let model_lc = format!("{tok} {desc}").to_lowercase();
                            if model_lc.contains("speedcamera")
                                || model_lc.contains("speed_camera")
                                || model_lc.contains("radar_camera")
                            {
                                let is_fake = model_lc.contains("fake") || model_lc.contains("dummy");
                                out.traffic_controls.push(ParsedTrafficControl {
                                    pos: [node.x, node.y, node.z],
                                    bearing_deg: yaw.to_degrees().rem_euclid(360.0),
                                    kind: if is_fake {
                                        "speed_camera_fake".to_string()
                                    } else {
                                        "speed_camera".to_string()
                                    },
                                    value: 0,
                                    is_fake,
                                    icon_key: Some(if is_fake {
                                        "tc/speed_camera_fake".to_string()
                                    } else {
                                        "tc/speed_camera".to_string()
                                    }),
                                });
                            }
                            if let Some(prop_kind) = classify_prop_model(desc, &tok) {
                                let height_m = defs
                                    .model_bboxes
                                    .get(&tok)
                                    .map(|b| b.height)
                                    .unwrap_or(sy.clamp(2.0, 25.0));
                                let scale = (height_m / 10.0).clamp(0.4, 2.5);
                                out.props.push(ParsedProp {
                                    kind: prop_kind,
                                    scale,
                                    pos: [cx, cy, cz],
                                    yaw_rad: yaw,
                                });
                            } else if let Some((cat, roof)) = classify_building(desc, &tok) {
                                let (bw, bh, bd) = if let Some(bb) = defs.model_bboxes.get(&tok) {
                                    (bb.width, bb.height, bb.depth)
                                } else {
                                    let c = yaw.cos().abs();
                                    let s = yaw.sin().abs();
                                    let det = c * c - s * s;
                                    let (w, d) = if det.abs() > 0.25 && sx > 1.0 && sz > 1.0 {
                                        (
                                            ((sx * c - sz * s) / det).clamp(2.5, 120.0),
                                            ((sz * c - sx * s) / det).clamp(2.5, 120.0),
                                        )
                                    } else {
                                        ((sx * 0.75).clamp(2.5, 120.0), (sz * 0.75).clamp(2.5, 120.0))
                                    };
                                    (w, sy.clamp(2.6, 80.0), d)
                                };
                                out.buildings.push(ParsedBuilding {
                                    cx,
                                    cy,
                                    cz,
                                    width: bw,
                                    height: bh,
                                    depth: bd,
                                    yaw_rad: yaw,
                                    category: cat,
                                    roof_style: roof,
                                });
                            }
                        }
                        44 | 2 if chunk.len() >= 81 => {
                            let offsets = if it == 44 { (65, 73) } else { (73, 81) };
                            let Some((n0, n1)) = resolve_curve_pair(chunk, nlist, nodes, offsets)
                            else {
                                return;
                            };
                            let tok = read_u64_le(chunk, 57)
                                .map(decode_token)
                                .unwrap_or_default();
                            let desc = defs
                                .building_schemes
                                .get(&tok)
                                .map(|s| s.as_str())
                                .unwrap_or(&tok);
                            let s = format!("{tok} {desc}").to_lowercase();
                            let prop_kind = if s.contains("hedge") || s.contains("bush") {
                                Some(6u8)
                            } else if s.contains("tree") || s.contains("forest") || tok == "2d003" {
                                Some(0u8)
                            } else if s.contains("guard") || s.contains("rail") || s.contains("fence") || s.contains("barrier") {
                                Some(3u8)
                            } else {
                                None
                            };
                            if let Some(pk) = prop_kind {
                                let pts = sample_hermite(n0, n1, 0.0, false, 6, 18.0);
                                let yaw = quat_yaw(n0);
                                for p in pts.iter().step_by(2) {
                                    out.props.push(ParsedProp {
                                        kind: pk,
                                        scale: 1.0,
                                        pos: *p,
                                        yaw_rad: yaw,
                                    });
                                }
                            }
                        }
                        _ => {}
                    }
                };

            let aux_lookup = NodeLookup::single(&aux.nodes);
            for (off, end, it, _uid, nlist) in &aux.items {
                let chunk = &aux_data[*off..*end];
                if *it == 40 {
                    visit_compound_items(chunk, &[&aux.nodes], 0, &mut process_aux_item);
                } else {
                    process_aux_item(chunk, *it, nlist, &aux_lookup);
                }
            }
        }
    }

    Ok(out)
}

/// Synthetic `.base` and `.aux` binary sector builders for deterministic unit and integration tests.
pub mod synthetic {
    use super::encode_token;

    #[derive(Debug, Clone)]
    pub struct SyntheticNode {
        pub uid: u64,
        pub x: f32,
        pub y: f32,
        pub z: f32,
        pub yaw_rad: f32,
        pub bw: u64,
        pub fw: u64,
    }

    #[derive(Debug, Clone)]
    pub struct SyntheticRoad {
        pub uid: u64,
        pub look: String,
        pub start_uid: u64,
        pub end_uid: u64,
        pub length: f32,
        /// Authentic ETS2 MapItem.Flags byte 53 (`DlcGuard`, e.g., `0x0F` = West Balkans, `0x10` = Baltic Sea).
        pub dlc_guard: u8,
    }

    #[derive(Debug, Clone)]
    pub struct SyntheticModel {
        pub uid: u64,
        pub token: String,
        pub node_uid: u64,
        pub kmin: [f32; 3],
        pub kmax: [f32; 3],
    }

    #[derive(Debug, Clone)]
    pub struct SyntheticArea {
        pub uid: u64,
        pub color_idx: u32,
        pub node_uids: Vec<u64>,
    }

    #[derive(Debug, Clone)]
    pub struct SyntheticCity {
        pub uid: u64,
        pub token: String,
        pub node_uid: u64,
    }

    fn write_header(buf: &mut Vec<u8>, item_count: u32) {
        buf.extend_from_slice(&907u32.to_le_bytes()); // sector version (ETS2 1.53+)
        buf.extend_from_slice(&7668833u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&3u32.to_le_bytes());
        buf.extend_from_slice(&item_count.to_le_bytes());
    }

    fn write_nodes_tail(buf: &mut Vec<u8>, nodes: &[SyntheticNode]) {
        buf.extend_from_slice(&(nodes.len() as u32).to_le_bytes());
        for n in nodes {
            let half = n.yaw_rad * 0.5;
            let qw = half.cos();
            let qx = 0.0f32;
            let qy = half.sin();
            let qz = 0.0f32;
            buf.extend_from_slice(&n.uid.to_le_bytes());
            buf.extend_from_slice(&((n.x * 256.0).round() as i32).to_le_bytes());
            buf.extend_from_slice(&((n.y * 256.0).round() as i32).to_le_bytes());
            buf.extend_from_slice(&((n.z * 256.0).round() as i32).to_le_bytes());
            buf.extend_from_slice(&qw.to_le_bytes());
            buf.extend_from_slice(&qx.to_le_bytes());
            buf.extend_from_slice(&qy.to_le_bytes());
            buf.extend_from_slice(&qz.to_le_bytes());
            buf.extend_from_slice(&n.bw.to_le_bytes());
            buf.extend_from_slice(&n.fw.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes()); // flags
        }
        // Empty VisArea tail (vis_cnt = 0 -> rem = 4)
        buf.extend_from_slice(&0u32.to_le_bytes());
    }

    pub fn build_base_sector(
        roads: &[SyntheticRoad],
        areas: &[SyntheticArea],
        cities: &[SyntheticCity],
        nodes: &[SyntheticNode],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let total_items = (roads.len() + areas.len() + cities.len()) as u32;
        write_header(&mut out, total_items);

        for r in roads {
            let mut chunk = vec![0u8; 272];
            chunk[0..4].copy_from_slice(&3u32.to_le_bytes());
            chunk[4..12].copy_from_slice(&r.uid.to_le_bytes());
            // Authentic ETS2 MapItem.Flags [52..56]: byte 53 is DlcGuard
            chunk[53] = r.dlc_guard;
            chunk[61..69].copy_from_slice(&encode_token(&r.look).to_le_bytes());
            chunk[249..257].copy_from_slice(&r.start_uid.to_le_bytes());
            chunk[257..265].copy_from_slice(&r.end_uid.to_le_bytes());
            chunk[265..269].copy_from_slice(&r.length.to_le_bytes());
            out.extend_from_slice(&chunk);
        }

        for a in areas {
            let len = 65 + a.node_uids.len() * 8;
            let mut chunk = vec![0u8; len];
            chunk[0..4].copy_from_slice(&42u32.to_le_bytes());
            chunk[4..12].copy_from_slice(&a.uid.to_le_bytes());
            chunk[57..61].copy_from_slice(&(a.node_uids.len() as u32).to_le_bytes());
            for (k, u) in a.node_uids.iter().enumerate() {
                let off = 61 + k * 8;
                chunk[off..off + 8].copy_from_slice(&u.to_le_bytes());
            }
            let c_off = 61 + a.node_uids.len() * 8;
            chunk[c_off..c_off + 4].copy_from_slice(&a.color_idx.to_le_bytes());
            out.extend_from_slice(&chunk);
        }

        for c in cities {
            let mut chunk = vec![0u8; 81];
            chunk[0..4].copy_from_slice(&12u32.to_le_bytes());
            chunk[4..12].copy_from_slice(&c.uid.to_le_bytes());
            chunk[57..65].copy_from_slice(&encode_token(&c.token).to_le_bytes());
            chunk[65..73].copy_from_slice(&c.node_uid.to_le_bytes());
            out.extend_from_slice(&chunk);
        }

        write_nodes_tail(&mut out, nodes);
        out
    }

    pub fn build_aux_sector(
        models: &[SyntheticModel],
        terrain_item_node_pairs: &[(u64, u64)],
        nodes: &[SyntheticNode],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let mut seen_terrain: Vec<u64> = Vec::new();
        for &(iuid, _) in terrain_item_node_pairs {
            if !seen_terrain.contains(&iuid) {
                seen_terrain.push(iuid);
            }
        }
        let total_items = (models.len() + seen_terrain.len()) as u32;
        write_header(&mut out, total_items);

        for m in models {
            let mut chunk = vec![0u8; 80];
            chunk[0..4].copy_from_slice(&5u32.to_le_bytes());
            chunk[4..12].copy_from_slice(&m.uid.to_le_bytes());
            for i in 0..3 {
                chunk[12 + i * 4..16 + i * 4].copy_from_slice(&m.kmin[i].to_le_bytes());
                chunk[32 + i * 4..36 + i * 4].copy_from_slice(&m.kmax[i].to_le_bytes());
            }
            chunk[57..65].copy_from_slice(&encode_token(&m.token).to_le_bytes());
            chunk[65..73].copy_from_slice(&m.node_uid.to_le_bytes());
            out.extend_from_slice(&chunk);
        }

        for iuid in seen_terrain {
            let mut chunk = vec![0u8; 64];
            chunk[0..4].copy_from_slice(&1u32.to_le_bytes());
            chunk[4..12].copy_from_slice(&iuid.to_le_bytes());
            out.extend_from_slice(&chunk);
        }

        write_nodes_tail(&mut out, nodes);
        out
    }
}
