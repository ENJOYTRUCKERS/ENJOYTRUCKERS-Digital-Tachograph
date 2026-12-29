use std::collections::{HashMap, HashSet};
use rayon::prelude::*;

use crate::hashfs::VirtualFs;
use crate::pmg_bbox::PmgBBox;

#[derive(Debug, Clone)]
pub struct RoadLookDef {
    pub token: String,
    pub width_m: f32,
    pub size_left: f32,
    pub size_right: f32,
    pub road_offset: f32,
    pub lanes_fwd: u8,
    pub lanes_bwd: u8,
    pub road_class: u8,
    pub shoulder_paved: bool,
    pub oneway: bool,
    pub speed_limit_kph: u8,
    pub is_dirt: bool,
    pub is_bridge: bool,
    pub is_tunnel: bool,
    pub is_toll: bool,
    pub material_hint: Option<String>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CountrySpeedLimit {
    pub urban_kph: u8,
    pub local_kph: u8,
    pub expressway_kph: u8,
    pub motorway_kph: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignKind {
    SpeedLimit(u8),
    SpeedCamera { is_fake: bool },
    Stop,
    Yield,
    NoOvertaking,
    RailwayCrossing,
    NoTrucks,
    HeightLimit(u16),
    WeightLimit(u16),
    Other,
}

#[derive(Debug, Clone)]
pub struct SignDef {
    pub token: String,
    pub kind: SignKind,
    pub model_path: Option<String>,
    pub raw_desc: String,
}

#[derive(Debug, Clone)]
pub struct CityDef {
    pub token: String,
    pub name_en: String,
    pub name_ja: String,
    pub country: String,
}

#[derive(Debug, Clone)]
pub struct CompanyDef {
    pub token: String,
    pub name: String,
    pub trailer_look: Option<String>,
    pub sort_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FerryDef {
    pub token: String,
    pub name_en: String,
    pub name_ja: String,
    pub is_train: bool,
}

#[derive(Debug, Clone)]
pub struct FerryConnectionDef {
    pub from: String,
    pub to: String,
    pub distance_km: u32,
    pub time_min: u32,
    pub positions: Vec<[f32; 3]>,
}

#[derive(Debug, Clone, Copy)]
pub struct MapDataDef {
    pub ui_map_center: [f32; 2],
    pub ui_map_size: [f32; 2],
}

#[derive(Debug, Clone, Default)]
pub struct SiiDefs {
    pub road_looks: HashMap<String, RoadLookDef>,
    pub model_descs: HashMap<String, String>,
    pub model_pmg_paths: HashMap<String, String>,
    pub model_pmd_paths: HashMap<String, String>,
    pub model_bboxes: HashMap<String, PmgBBox>,
    pub prefab_descs: HashMap<String, String>,
    pub prefab_ppd_paths: HashMap<String, String>,
    pub prefab_pmd_paths: HashMap<String, String>,
    pub building_schemes: HashMap<String, String>,
    pub cities: HashMap<String, CityDef>,
    pub companies: HashMap<String, CompanyDef>,
    pub ferries: HashMap<String, FerryDef>,
    pub ferry_connections: Vec<FerryConnectionDef>,
    pub overlay_road_shields: HashSet<String>,
    pub map_data: Option<MapDataDef>,
    pub locale_ja: HashMap<String, String>,
    pub country_driving_left: HashMap<String, bool>,
    pub country_speed_limits: HashMap<String, CountrySpeedLimit>,
    pub sign_defs: HashMap<String, SignDef>,
    pub traffic_rules: HashMap<String, u8>,
    pub semaphore_models: HashMap<String, String>,
}

fn extract_quoted(line: &str) -> Option<String> {
    let first = line.find('"')?;
    let rest = &line[first + 1..];
    let second = rest.find('"')?;
    Some(rest[..second].to_string())
}

fn extract_after_colon(line: &str) -> Option<&str> {
    let idx = line.find(':')?;
    Some(line[idx + 1..].trim())
}

fn parse_f32_prop(line: &str) -> Option<f32> {
    extract_after_colon(line)?
        .split_whitespace()
        .next()?
        .parse::<f32>()
        .ok()
}

fn strip_comment(line: &str) -> &str {
    let trimmed = line.trim();
    if trimmed.starts_with('#') || trimmed.starts_with("//") {
        return "";
    }
    trimmed
}

fn has_kana(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, '\u{3040}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}'))
}

fn parse_unit_token(line: &str, prefix: &str) -> Option<String> {
    let idx = line.find(prefix)?;
    let rest = &line[idx + prefix.len()..];
    let tok = rest
        .split(|c: char| c.is_whitespace() || c == '{' || c == ':' || c == '}')
        .next()?
        .trim();
    if tok.is_empty() {
        None
    } else {
        Some(tok.to_lowercase())
    }
}

fn classify_road_class(
    token: &str,
    name: &str,
    lanes_fwd: u8,
    lanes_bwd: u8,
    is_dirt: bool,
    lane_types: &[String],
) -> (u8, u8) {
    let lanes_str = lane_types.join(" ").to_lowercase();
    let meta_str = format!("{token} {name}").to_lowercase();
    let combined = format!("{meta_str} {lanes_str}");

    if is_dirt || combined.contains("dirt") || combined.contains("gravel") || combined.contains("unpaved") {
        return (5, 40);
    }
    if meta_str.contains("ramp") || meta_str.contains("exit") || meta_str.contains("slip") {
        return (6, 60);
    }
    // Check lane_types first so one-way motorways (lanes_bwd == 0) always stay motorway class 0
    if lanes_str.contains("motorway") || lanes_str.contains("highway") || lanes_str.contains("freeway") {
        return (0, 90);
    }
    if lanes_str.contains("expressway") || lanes_str.contains("dual") {
        return (1, 85);
    }
    if meta_str.contains("motorway")
        || meta_str.contains("highway")
        || meta_str.contains("autobahn")
        || meta_str.contains("freeway")
        || meta_str.contains("hw")
        || (lanes_fwd >= 2 && lanes_bwd >= 2)
    {
        return (0, 90);
    }
    if combined.contains("trunk")
        || combined.contains("expressway")
        || combined.contains("dual")
        || lanes_fwd + lanes_bwd >= 3
    {
        return (1, 80);
    }
    if combined.contains("primary") || combined.contains("national") || combined.contains("main") {
        return (2, 70);
    }
    if combined.contains("local") || combined.contains("city") || combined.contains("secondary") || combined.contains("regional") {
        return (3, 60);
    }
    (4, 50)
}

impl SiiDefs {
    pub fn load_from_vfs(vfs: &VirtualFs) -> Self {
        let mut defs = Self::default();

        // 1. Japanese locale
        if let Ok(entries) = vfs.list_dir("locale/ja_jp") {
            for e in entries {
                if !e.is_dir && (e.name.ends_with(".sii") || e.name.ends_with(".sui")) {
                    let path = format!("locale/ja_jp/{}", e.name);
                    if let Ok(bytes) = vfs.read_file(&path) {
                        if let Ok(txt) = String::from_utf8(bytes) {
                            defs.parse_locale_ja(&path, &txt);
                        }
                    }
                }
            }
        }
        if let Ok(bytes) = vfs.read_file("locale/ja_jp/local.sii") {
            if let Ok(txt) = String::from_utf8(bytes) {
                defs.parse_locale_ja("locale/ja_jp/local.sii", &txt);
            }
        }

        // 2. def/world/*.sii (read in parallel via rayon)
        if let Ok(entries) = vfs.list_dir("def/world") {
            let paths: Vec<(String, String)> = entries
                .into_iter()
                .filter(|e| !e.is_dir && (e.name.ends_with(".sii") || e.name.ends_with(".sui")))
                .map(|e| (e.name.clone(), format!("def/world/{}", e.name)))
                .collect();
            let loaded: Vec<(String, String)> = paths
                .par_iter()
                .filter_map(|(name, path)| {
                    let bytes = vfs.read_file(path).ok()?;
                    Some((name.clone(), String::from_utf8_lossy(&bytes).into_owned()))
                })
                .collect();
            for (name, text) in loaded {
                if name.starts_with("road_look") {
                    defs.parse_road_looks(&text);
                } else if name.starts_with("prefab") && !name.starts_with("prefab_corner") {
                    defs.parse_prefabs(&text);
                } else if name.starts_with("model") {
                    defs.parse_models(&text);
                } else if name.starts_with("building_scheme") || name.starts_with("building_model") {
                    defs.parse_building_schemes(&text);
                } else if name.starts_with("overlay") {
                    defs.parse_overlays(&text);
                } else if name.starts_with("sign") {
                    defs.parse_signs(&text);
                } else if name.starts_with("traffic_rules") {
                    defs.parse_traffic_rules(&text);
                } else if name.starts_with("semaphore_model") {
                    defs.parse_semaphore_models(&text);
                }
            }
        }

        // 2b. def/map_data.sii + material/ui/map/road directory
        if let Ok(bytes) = vfs.read_file("def/map_data.sii") {
            let text = String::from_utf8_lossy(&bytes);
            defs.parse_map_data(&text);
        }
        if let Ok(road_icons) = vfs.list_dir("material/ui/map/road") {
            for e in road_icons {
                if !e.is_dir {
                    if let Some(stem) = e.name.strip_suffix(".tobj").or_else(|| e.name.strip_suffix(".mat")) {
                        defs.overlay_road_shields.insert(stem.to_lowercase());
                    }
                }
            }
        }

        // 3. def/city/*.sui + def/city.sii (parallel)
        if let Ok(entries) = vfs.list_dir("def/city") {
            let paths: Vec<String> = entries
                .into_iter()
                .filter(|e| !e.is_dir && (e.name.ends_with(".sui") || e.name.ends_with(".sii")))
                .map(|e| format!("def/city/{}", e.name))
                .collect();
            let texts: Vec<String> = paths
                .par_iter()
                .filter_map(|p| vfs.read_file(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned()))
                .collect();
            for text in texts {
                defs.parse_cities(&text);
            }
        }
        if let Ok(bytes) = vfs.read_file("def/city.sii") {
            let text = String::from_utf8_lossy(&bytes);
            defs.parse_cities(&text);
        }

        // 3b. def/company/*.sui + def/company.sii (parallel)
        if let Ok(entries) = vfs.list_dir("def/company") {
            let paths: Vec<String> = entries
                .into_iter()
                .filter(|e| !e.is_dir && (e.name.ends_with(".sui") || e.name.ends_with(".sii")))
                .map(|e| format!("def/company/{}", e.name))
                .collect();
            let texts: Vec<String> = paths
                .par_iter()
                .filter_map(|p| vfs.read_file(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned()))
                .collect();
            for text in texts {
                defs.parse_companies(&text);
            }
        }
        if let Ok(bytes) = vfs.read_file("def/company.sii") {
            let text = String::from_utf8_lossy(&bytes);
            defs.parse_companies(&text);
        }

        // 3c. def/ferry/*.sui + def/ferry.sii + def/ferry/connection/*.sii
        if let Ok(entries) = vfs.list_dir("def/ferry") {
            for e in entries {
                if !e.is_dir && (e.name.ends_with(".sui") || e.name.ends_with(".sii")) {
                    let path = format!("def/ferry/{}", e.name);
                    if let Ok(bytes) = vfs.read_file(&path) {
                        let text = String::from_utf8_lossy(&bytes);
                        defs.parse_ferries(&text);
                    }
                }
            }
        }
        if let Ok(bytes) = vfs.read_file("def/ferry.sii") {
            let text = String::from_utf8_lossy(&bytes);
            defs.parse_ferries(&text);
        }
        if let Ok(entries) = vfs.list_dir("def/ferry/connection") {
            for e in entries {
                if !e.is_dir && (e.name.ends_with(".sii") || e.name.ends_with(".sui")) {
                    let path = format!("def/ferry/connection/{}", e.name);
                    if let Ok(bytes) = vfs.read_file(&path) {
                        let text = String::from_utf8_lossy(&bytes);
                        defs.parse_ferry_connections(&text);
                    }
                }
            }
        }

        // 4. def/country/*.sui + def/country.sii + def/country/*/speed_limits.sii
        if let Ok(entries) = vfs.list_dir("def/country") {
            for e in entries {
                if !e.is_dir && (e.name.ends_with(".sui") || e.name.ends_with(".sii")) {
                    let path = format!("def/country/{}", e.name);
                    if let Ok(bytes) = vfs.read_file(&path) {
                        let text = String::from_utf8_lossy(&bytes);
                        defs.parse_countries(&text);
                    }
                } else if e.is_dir {
                    let country_key = e.name.to_lowercase();
                    let sl_path = format!("def/country/{}/speed_limits.sii", e.name);
                    if let Ok(bytes) = vfs.read_file(&sl_path) {
                        let text = String::from_utf8_lossy(&bytes);
                        defs.parse_country_speed_limits(&country_key, &text);
                    }
                }
            }
        }

        // Resolve Japanese city names using locale_ja
        let locale_snapshot = defs.locale_ja.clone();
        for city in defs.cities.values_mut() {
            let lookup = city.name_ja.trim_matches('@').to_lowercase();
            let tok_lc = city.token.to_lowercase();
            let en_lc = city.name_en.to_lowercase();
            if !lookup.is_empty() {
                if let Some(ja) = locale_snapshot.get(&lookup) {
                    city.name_ja = ja.clone();
                } else if city.name_ja.contains('@') {
                    city.name_ja = locale_snapshot
                        .get(&tok_lc)
                        .or_else(|| locale_snapshot.get(&en_lc))
                        .cloned()
                        .unwrap_or_else(|| city.name_en.clone());
                }
            } else if let Some(ja) = locale_snapshot.get(&tok_lc).or_else(|| locale_snapshot.get(&en_lc)) {
                city.name_ja = ja.clone();
            } else {
                city.name_ja = city.name_en.clone();
            }
        }

        // Resolve Japanese ferry names using locale_ja
        for ferry in defs.ferries.values_mut() {
            let lookup = ferry.name_ja.trim_matches('@').to_lowercase();
            let tok_lc = ferry.token.to_lowercase();
            let en_lc = ferry.name_en.to_lowercase();
            if !lookup.is_empty() {
                if let Some(ja) = locale_snapshot.get(&lookup) {
                    ferry.name_ja = ja.clone();
                } else if ferry.name_ja.contains('@') {
                    ferry.name_ja = locale_snapshot
                        .get(&tok_lc)
                        .or_else(|| locale_snapshot.get(&en_lc))
                        .cloned()
                        .unwrap_or_else(|| ferry.name_en.clone());
                }
            } else if let Some(ja) = locale_snapshot.get(&tok_lc).or_else(|| locale_snapshot.get(&en_lc)) {
                ferry.name_ja = ja.clone();
            } else {
                ferry.name_ja = ferry.name_en.clone();
            }
        }

        defs
    }

    pub fn parse_locale_ja(&mut self, src_name: &str, text: &str) {
        if !(src_name.contains("ja_jp") || has_kana(text)) {
            return;
        }
        let mut pending_key: Option<String> = None;
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.starts_with("key[") {
                pending_key = extract_quoted(t);
            } else if t.starts_with("val[") {
                if let (Some(k), Some(v)) = (pending_key.take(), extract_quoted(t)) {
                    let lc = k.to_lowercase();
                    self.locale_ja.insert(k, v.clone());
                    self.locale_ja.insert(lc, v);
                }
            }
        }
    }

    pub fn parse_road_looks(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut name = String::new();
        let mut size_left = 4.0f32;
        let mut size_right = 4.0f32;
        let mut has_size_left = false;
        let mut has_size_right = false;
        let mut road_offset = 0.0f32;
        let mut shoulder_left = 0.0f32;
        let mut shoulder_right = 0.0f32;
        let mut lanes_left: u8 = 0;
        let mut lanes_right: u8 = 0;
        let mut lane_types: Vec<String> = Vec::new();
        let mut is_dirt = false;
        let mut material_hint: Option<String> = None;

        let flush = |defs: &mut SiiDefs,
                     tok: String,
                     name: &str,
                     sl: f32,
                     sr: f32,
                     has_sl: bool,
                     has_sr: bool,
                     r_off: f32,
                     shl: f32,
                     shr: f32,
                     ll: u8,
                     lr: u8,
                     ltypes: &[String],
                     dirt: bool,
                     mat_hint: Option<String>| {
            let oneway = (ll == 0 && lr > 0) || (lr == 0 && ll > 0) || tok.contains("ow");
            let lanes_fwd = if lr > 0 { lr } else { 1 };
            let lanes_bwd = if oneway { 0 } else if ll > 0 { ll } else { 1 };
            let (road_class, speed_limit_kph) =
                classify_road_class(&tok, name, lanes_fwd, lanes_bwd, dirt, ltypes);
            let default_sh = if road_class <= 1 { 1.5 } else { 0.5 };
            let eff_shl = if shl > 0.0 { shl } else { default_sh };
            let eff_shr = if shr > 0.0 { shr } else { default_sh };
            let eff_sl = if has_sl {
                sl
            } else if ll > 0 {
                ll as f32 * 4.5 + eff_shl
            } else {
                0.0
            };
            let eff_sr = if has_sr {
                sr
            } else if lr > 0 {
                lr as f32 * 4.5 + eff_shr
            } else {
                4.5 + eff_shr
            };
            let total_w = (eff_sl + eff_sr).clamp(3.5, 45.0);
            let combined = format!("{tok} {name}").to_lowercase();
            let is_bridge = combined.contains("bridge")
                || combined.contains("viaduct")
                || combined.contains("overpass");
            let is_tunnel = combined.contains("tunnel");
            let is_toll = combined.contains("toll");
            defs.road_looks.insert(
                tok.clone(),
                RoadLookDef {
                    token: tok,
                    width_m: total_w,
                    size_left: eff_sl,
                    size_right: eff_sr,
                    road_offset: r_off.clamp(0.0, 20.0),
                    lanes_fwd,
                    lanes_bwd,
                    road_class,
                    shoulder_paved: (eff_shl + eff_shr) >= 0.8,
                    oneway,
                    speed_limit_kph,
                    is_dirt: dirt,
                    is_bridge,
                    is_tunnel,
                    is_toll,
                    material_hint: mat_hint,
                },
            );
        };

        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.starts_with("road_look") && t.contains("road.") {
                if let Some(prev) = cur_tok.take() {
                    flush(
                        self,
                        prev,
                        &name,
                        size_left,
                        size_right,
                        has_size_left,
                        has_size_right,
                        road_offset,
                        shoulder_left,
                        shoulder_right,
                        lanes_left,
                        lanes_right,
                        &lane_types,
                        is_dirt,
                        material_hint.take(),
                    );
                }
                cur_tok = parse_unit_token(t, "road.");
                name.clear();
                size_left = 4.0;
                size_right = 4.0;
                has_size_left = false;
                has_size_right = false;
                road_offset = 0.0;
                shoulder_left = 0.0;
                shoulder_right = 0.0;
                lanes_left = 0;
                lanes_right = 0;
                lane_types.clear();
                is_dirt = false;
                material_hint = None;
                continue;
            }

            if cur_tok.is_some() {
                if t.starts_with('}') {
                    if let Some(tok) = cur_tok.take() {
                        flush(
                            self,
                            tok,
                            &name,
                            size_left,
                            size_right,
                            has_size_left,
                            has_size_right,
                            road_offset,
                            shoulder_left,
                            shoulder_right,
                            lanes_left,
                            lanes_right,
                            &lane_types,
                            is_dirt,
                            material_hint.take(),
                        );
                    }
                } else if t.starts_with("name:") {
                    if let Some(v) = extract_quoted(t) {
                        if v.to_lowercase().contains("dirt") || v.to_lowercase().contains("gravel") {
                            is_dirt = true;
                        }
                        name = v;
                    }
                } else if t.starts_with("road_size_left:") {
                    if let Some(v) = parse_f32_prop(t) {
                        size_left = v.max(0.0);
                        has_size_left = true;
                    }
                } else if t.starts_with("road_size_right:") {
                    if let Some(v) = parse_f32_prop(t) {
                        size_right = v.max(0.0);
                        has_size_right = true;
                    }
                } else if t.starts_with("road_offset:") {
                    if let Some(v) = parse_f32_prop(t) {
                        road_offset = v.max(0.0);
                    }
                } else if t.starts_with("shoulder_size_left:") {
                    if let Some(v) = parse_f32_prop(t) {
                        shoulder_left = v.max(0.0);
                    }
                } else if t.starts_with("shoulder_size_right:") {
                    if let Some(v) = parse_f32_prop(t) {
                        shoulder_right = v.max(0.0);
                    }
                } else if t.starts_with("lanes_left[") {
                    lanes_left = lanes_left.saturating_add(1);
                    if let Some(val) = extract_after_colon(t) {
                        lane_types.push(val.to_string());
                    }
                } else if t.starts_with("lanes_right[") {
                    lanes_right = lanes_right.saturating_add(1);
                    if let Some(val) = extract_after_colon(t) {
                        lane_types.push(val.to_string());
                    }
                } else if t.starts_with("material:") && material_hint.is_none() {
                    if let Some(v) = extract_quoted(t) {
                        let norm = v.trim_start_matches('/').to_string();
                        if !norm.is_empty() {
                            material_hint = Some(norm);
                        }
                    }
                }
            }
        }
    }

    pub fn parse_models(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut desc_parts: Vec<String> = Vec::new();
        let mut pmg_path: Option<String> = None;
        let mut pmd_path: Option<String> = None;

        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.contains("model.") && t.contains(':') && !t.starts_with("model_desc") {
                if let Some(tok) = parse_unit_token(t, "model.") {
                    cur_tok = Some(tok);
                    desc_parts.clear();
                    pmg_path = None;
                    pmd_path = None;
                    continue;
                }
            }
            if cur_tok.is_some() {
                if t.starts_with('}') {
                    if let Some(tok) = cur_tok.take() {
                        let combined = if desc_parts.is_empty() {
                            tok.clone()
                        } else {
                            desc_parts.join(" ").to_lowercase()
                        };
                        self.model_descs.insert(tok.clone(), combined);
                        if let Some(pp) = pmg_path.take() {
                            self.model_pmg_paths.insert(tok.clone(), pp);
                        }
                        if let Some(dp) = pmd_path.take() {
                            self.model_pmd_paths.insert(tok, dp);
                        }
                    }
                } else if t.starts_with("model_desc:") {
                    if let Some(val) = extract_quoted(t) {
                        desc_parts.push(val.clone());
                        let norm = val.trim_start_matches('/');
                        let (pmg, pmd) = if let Some(stem) = norm.strip_suffix(".pmd") {
                            (format!("{stem}.pmg"), norm.to_string())
                        } else if let Some(stem) = norm.strip_suffix(".pmg") {
                            (norm.to_string(), format!("{stem}.pmd"))
                        } else {
                            (format!("{norm}.pmg"), format!("{norm}.pmd"))
                        };
                        pmg_path = Some(pmg);
                        pmd_path = Some(pmd);
                    }
                } else if t.starts_with("name:") {
                    if let Some(val) = extract_quoted(t) {
                        desc_parts.push(val);
                    }
                }
            }
        }
    }

    pub fn parse_prefabs(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut desc_parts: Vec<String> = Vec::new();
        let mut ppd_path: Option<String> = None;
        let mut pmd_path: Option<String> = None;
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.starts_with("prefab_model") && t.contains("prefab.") {
                cur_tok = parse_unit_token(t, "prefab.");
                desc_parts.clear();
                ppd_path = None;
                pmd_path = None;
                continue;
            }
            if cur_tok.is_some() {
                if t.starts_with('}') {
                    if let Some(tok) = cur_tok.take() {
                        let combined = if desc_parts.is_empty() {
                            tok.clone()
                        } else {
                            desc_parts.join(" ").to_lowercase()
                        };
                        self.prefab_descs.insert(tok.clone(), combined);
                        if let Some(ppd) = ppd_path.take() {
                            self.prefab_ppd_paths.insert(tok.clone(), ppd);
                        }
                        if let Some(pmd) = pmd_path.take() {
                            self.prefab_pmd_paths.insert(tok, pmd);
                        }
                    }
                } else if t.starts_with("prefab_desc:") {
                    if let Some(v) = extract_quoted(t) {
                        desc_parts.push(v.clone());
                        let norm = v.trim_start_matches('/').to_string();
                        if norm.ends_with(".ppd") {
                            ppd_path = Some(norm);
                        }
                    }
                } else if t.starts_with("model_desc:") {
                    if let Some(v) = extract_quoted(t) {
                        desc_parts.push(v.clone());
                        let norm = v.trim_start_matches('/');
                        let pmd = if norm.ends_with(".pmd") {
                            norm.to_string()
                        } else if let Some(stem) = norm.strip_suffix(".pmg") {
                            format!("{stem}.pmd")
                        } else {
                            format!("{norm}.pmd")
                        };
                        pmd_path = Some(pmd);
                    }
                } else if t.starts_with("name:") {
                    if let Some(v) = extract_quoted(t) {
                        desc_parts.push(v);
                    }
                }
            }
        }
    }

    pub fn parse_companies(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut comp_name = String::new();
        let mut trailer_look: Option<String> = None;
        let mut sort_name: Option<String> = None;
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.starts_with("company_permanent") && t.contains("company.permanent.") {
                cur_tok = parse_unit_token(t, "company.permanent.");
                comp_name.clear();
                trailer_look = None;
                sort_name = None;
                continue;
            }
            if cur_tok.is_some() {
                if t.starts_with('}') {
                    if let Some(tok) = cur_tok.take() {
                        if !comp_name.is_empty() {
                            self.companies.insert(
                                tok.clone(),
                                CompanyDef {
                                    token: tok,
                                    name: comp_name.clone(),
                                    trailer_look: trailer_look.take(),
                                    sort_name: sort_name.take(),
                                },
                            );
                        }
                    }
                } else if t.starts_with("name:") {
                    if let Some(v) = extract_quoted(t) {
                        comp_name = v;
                    }
                } else if t.starts_with("trailer_look:") {
                    if let Some(v) = extract_after_colon(t) {
                        let clean = v.trim_matches('"').trim().to_lowercase();
                        if !clean.is_empty() {
                            trailer_look = Some(clean);
                        }
                    }
                } else if t.starts_with("sort_name:") {
                    if let Some(v) = extract_quoted(t) {
                        let clean = v.trim().to_lowercase();
                        if !clean.is_empty() {
                            sort_name = Some(clean);
                        }
                    }
                }
            }
        }
    }

    pub fn parse_ferries(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut name_en = String::new();
        let mut name_loc = String::new();
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.starts_with("ferry_data") && t.contains("ferry.") {
                cur_tok = parse_unit_token(t, "ferry.");
                name_en.clear();
                name_loc.clear();
                continue;
            }
            if cur_tok.is_some() {
                if t.starts_with('}') {
                    if let Some(tok) = cur_tok.take() {
                        let en = if !name_en.is_empty() {
                            name_en.clone()
                        } else {
                            tok.clone()
                        };
                        let en_lc = en.to_lowercase();
                        let is_train = tok.contains("train")
                            || tok == "calais_t"
                            || tok == "folkestone"
                            || tok == "channel"
                            || en_lc.contains("train")
                            || en_lc.contains("shuttle")
                            || en_lc.contains("eurotunnel");
                        self.ferries.insert(
                            tok.clone(),
                            FerryDef {
                                token: tok,
                                name_en: en,
                                name_ja: name_loc.clone(),
                                is_train,
                            },
                        );
                    }
                } else if t.starts_with("ferry_name_localized:") {
                    if let Some(v) = extract_quoted(t) {
                        name_loc = v;
                    }
                } else if t.starts_with("ferry_name:") {
                    if let Some(v) = extract_quoted(t) {
                        name_en = v;
                    }
                }
            }
        }
    }

    pub fn parse_ferry_connections(&mut self, text: &str) {
        let mut cur_pair: Option<(String, String)> = None;
        let mut distance_km = 0u32;
        let mut time_min = 0u32;
        let mut positions: Vec<[f32; 3]> = Vec::new();
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.starts_with("ferry_connection") && t.contains("conn.") {
                if let Some(idx) = t.find("conn.") {
                    let rest = &t[idx + 5..];
                    let spec = rest
                        .split(|c: char| c.is_whitespace() || c == '{' || c == ':')
                        .next()
                        .unwrap_or("")
                        .trim();
                    let mut parts = spec.splitn(2, '.');
                    if let (Some(a), Some(b)) = (parts.next(), parts.next()) {
                        let fa = a.trim().to_lowercase();
                        let fb = b.trim().to_lowercase();
                        if !fa.is_empty() && !fb.is_empty() {
                            cur_pair = Some((fa, fb));
                            distance_km = 0;
                            time_min = 0;
                            positions.clear();
                        }
                    }
                }
                continue;
            }
            if cur_pair.is_some() {
                if t.starts_with('}') {
                    if let Some((from, to)) = cur_pair.take() {
                        self.ferry_connections.push(FerryConnectionDef {
                            from,
                            to,
                            distance_km,
                            time_min,
                            positions: std::mem::take(&mut positions),
                        });
                    }
                } else if t.starts_with("distance:") {
                    if let Some(v) = parse_f32_prop(t) {
                        distance_km = v.max(0.0).round() as u32;
                    }
                } else if t.starts_with("time:") {
                    if let Some(v) = parse_f32_prop(t) {
                        time_min = v.max(0.0).round() as u32;
                    }
                } else if t.starts_with("connection_positions[") {
                    if let (Some(open), Some(close)) = (t.find('('), t.find(')')) {
                        let inner = &t[open + 1..close];
                        let coords: Vec<f32> = inner
                            .split(',')
                            .filter_map(|p| p.trim().parse::<f32>().ok())
                            .collect();
                        if coords.len() == 3 {
                            positions.push([coords[0], coords[1], coords[2]]);
                        }
                    }
                }
            }
        }
    }

    pub fn parse_overlays(&mut self, text: &str) {
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.starts_with("road_names[") {
                if let Some(v) = extract_quoted(t) {
                    let lc = v.trim().to_lowercase();
                    if !lc.is_empty() {
                        self.overlay_road_shields.insert(lc.clone());
                        self.overlay_road_shields.insert(format!("road_{lc}"));
                    }
                }
            }
        }
    }

    pub fn parse_map_data(&mut self, text: &str) {
        let mut center: Option<[f32; 2]> = None;
        let mut size: Option<[f32; 2]> = None;
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            let parse_pair = |line: &str| -> Option<[f32; 2]> {
                let open = line.find('(')?;
                let close = line.find(')')?;
                let inner = &line[open + 1..close];
                let mut parts = inner.split(',');
                let a = parts.next()?.trim().parse::<f32>().ok()?;
                let b = parts.next()?.trim().parse::<f32>().ok()?;
                Some([a, b])
            };
            if t.starts_with("ui_map_center:") {
                center = parse_pair(t);
            } else if t.starts_with("ui_map_size:") {
                size = parse_pair(t);
            }
        }
        if let (Some(c), Some(s)) = (center, size) {
            self.map_data = Some(MapDataDef {
                ui_map_center: c,
                ui_map_size: s,
            });
        }
    }

    pub fn parse_building_schemes(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut desc_parts: Vec<String> = Vec::new();
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.contains("bld_scheme.") || t.contains("bld_model.") {
                let prefix = if t.contains("bld_scheme.") {
                    "bld_scheme."
                } else {
                    "bld_model."
                };
                cur_tok = parse_unit_token(t, prefix);
                desc_parts.clear();
                continue;
            }
            if cur_tok.is_some() {
                if t.starts_with('}') {
                    if let Some(tok) = cur_tok.take() {
                        self.building_schemes
                            .insert(tok, desc_parts.join(" ").to_lowercase());
                    }
                } else if t.starts_with("name:") || t.starts_with("model_desc:") {
                    if let Some(v) = extract_quoted(t) {
                        desc_parts.push(v);
                    }
                }
            }
        }
    }

    pub fn parse_cities(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut city_name = String::new();
        let mut city_loc = String::new();
        let mut country = String::new();

        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.starts_with("city_data") && t.contains("city.") {
                cur_tok = parse_unit_token(t, "city.");
                city_name.clear();
                city_loc.clear();
                country.clear();
                continue;
            }
            if cur_tok.is_some() {
                if t.starts_with('}') {
                    if let Some(tok) = cur_tok.take() {
                        if !city_name.is_empty() {
                            self.cities.insert(
                                tok.clone(),
                                CityDef {
                                    token: tok,
                                    name_en: city_name.clone(),
                                    name_ja: city_loc.clone(),
                                    country: country.clone(),
                                },
                            );
                        }
                    }
                } else if t.starts_with("city_name_localized:") {
                    if let Some(v) = extract_quoted(t) {
                        city_loc = v;
                    }
                } else if t.starts_with("city_name:") {
                    if let Some(v) = extract_quoted(t) {
                        city_name = v;
                    }
                } else if t.starts_with("country:") {
                    if let Some(v) = extract_after_colon(t) {
                        country = v.trim_matches('"').to_string();
                    }
                }
            }
        }
    }

    pub fn parse_countries(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut left_hand = false;
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.starts_with("country_data") && t.contains("country.data.") {
                cur_tok = parse_unit_token(t, "country.data.");
                left_hand = false;
                continue;
            }
            if cur_tok.is_some() {
                if t.starts_with('}') {
                    if let Some(tok) = cur_tok.take() {
                        self.country_driving_left.insert(tok, left_hand);
                    }
                } else if t.starts_with("leftside_traffic:") {
                    if let Some(v) = extract_after_colon(t) {
                        left_hand = v.eq_ignore_ascii_case("true");
                    }
                }
            }
        }
    }

    pub fn parse_country_speed_limits(&mut self, country_key: &str, text: &str) {
        let mut in_truck = false;
        let mut current_lane = String::new();
        let mut cur_limit: Option<u8> = None;
        let mut sl = CountrySpeedLimit::default();

        let apply_limit = |sl: &mut CountrySpeedLimit, lane: &str, kph: u8| {
            let l = lane.to_lowercase();
            if l.contains("motorway") || l.contains("highway") || l.contains("freeway") {
                if sl.motorway_kph == 0 || kph < sl.motorway_kph {
                    sl.motorway_kph = kph;
                }
            } else if l.contains("expressway") || l.contains("dual") {
                if sl.expressway_kph == 0 || kph < sl.expressway_kph {
                    sl.expressway_kph = kph;
                }
            } else if l.contains("urban") || l.contains("city") {
                if sl.urban_kph == 0 || kph < sl.urban_kph {
                    sl.urban_kph = kph;
                }
            } else if l.contains("local") || l.contains("no_urban") || l.contains("country") {
                if sl.local_kph == 0 || kph < sl.local_kph {
                    sl.local_kph = kph;
                }
            }
        };

        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.starts_with("vehicle_speed_class:") {
                let lc = t.to_lowercase();
                in_truck = lc.contains("truck");
            } else if t.starts_with("lane_speed_class[") {
                if let Some(val) = extract_after_colon(t) {
                    current_lane = val.trim_matches('"').to_string();
                }
            } else if t.starts_with("limit[") {
                if let Some(v) = parse_f32_prop(t) {
                    if (15.0..=150.0).contains(&v) {
                        cur_limit = Some(v.round() as u8);
                    }
                }
            } else if t.starts_with("urban_limit[") {
                if in_truck {
                    if let Some(v) = parse_f32_prop(t) {
                        if (15.0..=100.0).contains(&v) {
                            sl.urban_kph = v.round() as u8;
                        }
                    }
                }
            } else if t.starts_with('}') {
                if in_truck {
                    if let Some(kph) = cur_limit.take() {
                        if !current_lane.is_empty() {
                            apply_limit(&mut sl, &current_lane, kph);
                        }
                    }
                } else {
                    cur_limit = None;
                }
                current_lane.clear();
            }
        }
        if sl.motorway_kph > 0 || sl.local_kph > 0 || sl.expressway_kph > 0 || sl.urban_kph > 0 {
            self.country_speed_limits.insert(country_key.to_string(), sl);
        }
    }

    pub fn parse_traffic_rules(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut num_val: Option<u8> = None;
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.contains("traffic_rule.") && t.contains(':') {
                cur_tok = parse_unit_token(t, "traffic_rule.");
                num_val = None;
                continue;
            }
            if let Some(ref tok) = cur_tok {
                if t.starts_with('}') {
                    let tok_owned = tok.clone();
                    if let Some(kph) = num_val.take() {
                        self.traffic_rules.insert(tok_owned, kph);
                    } else if let Some(rest) = tok_owned.strip_prefix("limit_") {
                        if let Ok(n) = rest.split('_').next().unwrap_or("").parse::<u8>() {
                            if (10..=150).contains(&n) {
                                self.traffic_rules.insert(tok_owned, n);
                            }
                        }
                    }
                    cur_tok = None;
                } else if t.starts_with("num_params[") {
                    if let Some(v) = parse_f32_prop(t) {
                        if (10.0..=150.0).contains(&v) {
                            num_val = Some(v.round() as u8);
                        }
                    }
                }
            }
        }
    }

    pub fn parse_signs(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut desc = String::new();
        let mut model_path: Option<String> = None;
        let mut traffic_rule = String::new();

        let classify = |tok: &str, desc: &str, rule: &str| -> SignKind {
            let combined = format!("{tok} {desc} {rule}").to_lowercase();
            // Speed cameras (ETS2 speedcamera_* & *_fake)
            if combined.contains("speedcamera")
                || combined.contains("speed_camera")
                || combined.contains("radar_camera")
                || combined.contains("gatso")
            {
                let is_fake = combined.contains("fake") || combined.contains("dummy");
                return SignKind::SpeedCamera { is_fake };
            }
            // Stop / Yield / Railway
            if combined.contains("stop_sign")
                || combined.contains("/stop")
                || combined.contains(" stop ")
                || tok.contains("stop")
                || rule.contains("stop")
            {
                if !combined.contains("bus_stop") && !combined.contains("truck_stop") && !combined.contains("rest_stop") {
                    return SignKind::Stop;
                }
            }
            if combined.contains("give_way")
                || combined.contains("giveway")
                || combined.contains("yield")
                || rule.contains("yield")
            {
                return SignKind::Yield;
            }
            if combined.contains("railway")
                || combined.contains("rail_cross")
                || combined.contains("rr_cross")
                || combined.contains("level_crossing")
                || combined.contains("crossing_rail")
            {
                return SignKind::RailwayCrossing;
            }
            if combined.contains("no_overtak") || combined.contains("overtaking_prohibited") {
                return SignKind::NoOvertaking;
            }
            if combined.contains("no_truck")
                || combined.contains("no_hgv")
                || combined.contains("truck_prohibited")
                || combined.contains("no_heavy")
            {
                return SignKind::NoTrucks;
            }
            // Speed limit signs (extract integer 20..=140)
            if combined.contains("speed") || combined.contains("limit_") || rule.starts_with("traffic_rule.limit_") {
                for raw in combined.split(|c: char| !c.is_ascii_digit()) {
                    if raw.is_empty() {
                        continue;
                    }
                    if let Ok(n) = raw.parse::<u16>() {
                        if (20..=140).contains(&n) && n % 5 == 0 {
                            return SignKind::SpeedLimit(n as u8);
                        }
                    }
                }
            }
            SignKind::Other
        };

        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.starts_with("sign_model") && t.contains("sign.") {
                cur_tok = parse_unit_token(t, "sign.");
                desc.clear();
                model_path = None;
                traffic_rule.clear();
                continue;
            }
            if cur_tok.is_some() {
                if t.starts_with('}') {
                    if let Some(tok) = cur_tok.take() {
                        let kind = classify(&tok, &desc, &traffic_rule);
                        self.sign_defs.insert(
                            tok.clone(),
                            SignDef {
                                token: tok,
                                kind,
                                model_path: model_path.take(),
                                raw_desc: desc.clone(),
                            },
                        );
                    }
                } else if t.starts_with("sign_name:") || t.starts_with("model_desc:") {
                    if let Some(v) = extract_quoted(t) {
                        if t.starts_with("model_desc:") {
                            let norm = v.trim_start_matches('/').to_string();
                            model_path = Some(if norm.ends_with(".pmd") {
                                norm
                            } else if let Some(stem) = norm.strip_suffix(".pmg") {
                                format!("{stem}.pmd")
                            } else {
                                format!("{norm}.pmd")
                            });
                        }
                        if !desc.is_empty() {
                            desc.push(' ');
                        }
                        desc.push_str(&v);
                    }
                } else if t.starts_with("traffic_rule:") {
                    if let Some(v) = extract_after_colon(t) {
                        traffic_rule = v.trim_matches('"').to_string();
                    }
                }
            }
        }
    }

    pub fn parse_semaphore_models(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut model_path: Option<String> = None;
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.starts_with("tr_semaphore_model") && t.contains("tr_sem_mdl.") {
                cur_tok = parse_unit_token(t, "tr_sem_mdl.");
                model_path = None;
                continue;
            }
            if cur_tok.is_some() {
                if t.starts_with('}') {
                    if let Some(tok) = cur_tok.take() {
                        if let Some(p) = model_path.take() {
                            self.semaphore_models.insert(tok, p);
                        }
                    }
                } else if t.starts_with("model:") {
                    if let Some(v) = extract_quoted(t) {
                        let norm = v.trim_start_matches('/').to_string();
                        if !norm.is_empty() {
                            model_path = Some(norm);
                        }
                    }
                }
            }
        }
    }
}
