use std::collections::HashMap;

use crate::hashfs::VirtualFs;
use crate::pmg_bbox::{read_pmg_bbox, PmgBBox};

#[derive(Debug, Clone)]
pub struct RoadLookDef {
    pub token: String,
    pub width_m: f32,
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
}

#[derive(Debug, Clone)]
pub struct CityDef {
    pub token: String,
    pub name_en: String,
    pub name_ja: String,
    pub country: String,
}

#[derive(Debug, Clone, Default)]
pub struct SiiDefs {
    pub road_looks: HashMap<String, RoadLookDef>,
    pub model_descs: HashMap<String, String>,
    pub model_pmg_paths: HashMap<String, String>,
    pub model_bboxes: HashMap<String, PmgBBox>,
    pub prefab_descs: HashMap<String, String>,
    pub building_schemes: HashMap<String, String>,
    pub cities: HashMap<String, CityDef>,
    pub locale_ja: HashMap<String, String>,
    pub country_driving_left: HashMap<String, bool>,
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
    let combined = format!("{token} {name} {}", lane_types.join(" ")).to_lowercase();
    if is_dirt || combined.contains("dirt") || combined.contains("gravel") || combined.contains("unpaved") {
        return (5, 40);
    }
    if combined.contains("ramp") || combined.contains("exit") || combined.contains("slip") {
        return (6, 60);
    }
    if combined.contains("motorway")
        || combined.contains("highway")
        || combined.contains("autobahn")
        || combined.contains("freeway")
        || combined.contains("hw")
        || combined.contains("expressway")
        || lanes_fwd >= 2 && lanes_bwd >= 2
    {
        return (0, 90);
    }
    if combined.contains("trunk") || combined.contains("dual") || lanes_fwd + lanes_bwd >= 3 {
        return (1, 80);
    }
    if combined.contains("primary") || combined.contains("national") || combined.contains("main") {
        return (2, 70);
    }
    if combined.contains("secondary") || combined.contains("regional") {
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

        // 2. def/world/*.sii
        if let Ok(entries) = vfs.list_dir("def/world") {
            for e in entries {
                if e.is_dir || !(e.name.ends_with(".sii") || e.name.ends_with(".sui")) {
                    continue;
                }
                let path = format!("def/world/{}", e.name);
                let Ok(bytes) = vfs.read_file(&path) else {
                    continue;
                };
                let text = String::from_utf8_lossy(&bytes);
                if e.name.starts_with("road_look") {
                    defs.parse_road_looks(&text);
                } else if e.name.starts_with("prefab") {
                    defs.parse_prefabs(&text);
                } else if e.name.starts_with("model") {
                    defs.parse_models(&text);
                } else if e.name.starts_with("building_scheme") || e.name.starts_with("building_model") {
                    defs.parse_building_schemes(&text);
                }
            }
        }

        // 3. def/city/*.sui + def/city.sii
        if let Ok(entries) = vfs.list_dir("def/city") {
            for e in entries {
                if !e.is_dir && (e.name.ends_with(".sui") || e.name.ends_with(".sii")) {
                    let path = format!("def/city/{}", e.name);
                    if let Ok(bytes) = vfs.read_file(&path) {
                        let text = String::from_utf8_lossy(&bytes);
                        defs.parse_cities(&text);
                    }
                }
            }
        }
        if let Ok(bytes) = vfs.read_file("def/city.sii") {
            let text = String::from_utf8_lossy(&bytes);
            defs.parse_cities(&text);
        }

        // 4. def/country/*.sui + def/country.sii
        if let Ok(entries) = vfs.list_dir("def/country") {
            for e in entries {
                if !e.is_dir && (e.name.ends_with(".sui") || e.name.ends_with(".sii")) {
                    let path = format!("def/country/{}", e.name);
                    if let Ok(bytes) = vfs.read_file(&path) {
                        let text = String::from_utf8_lossy(&bytes);
                        defs.parse_countries(&text);
                    }
                }
            }
        }

        // Resolve Japanese city names using locale_ja
        let locale_snapshot = defs.locale_ja.clone();
        for city in defs.cities.values_mut() {
            let lookup = city.name_ja.trim_matches('@').to_string();
            if !lookup.is_empty() {
                if let Some(ja) = locale_snapshot.get(&lookup) {
                    city.name_ja = ja.clone();
                } else if city.name_ja.contains('@') {
                    city.name_ja = locale_snapshot
                        .get(&city.token)
                        .cloned()
                        .unwrap_or_else(|| city.name_en.clone());
                }
            } else if let Some(ja) = locale_snapshot.get(&city.token) {
                city.name_ja = ja.clone();
            } else {
                city.name_ja = city.name_en.clone();
            }
        }

        // Resolve optional copyright-safe PMG header BBoxes (60-byte header only!)
        let pmg_paths: Vec<(String, String)> = defs
            .model_pmg_paths
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (tok, pmg_path) in pmg_paths {
            if let Ok(bytes) = vfs.read_file(&pmg_path) {
                if let Ok(bbox) = read_pmg_bbox(&bytes) {
                    defs.model_bboxes.insert(tok, bbox);
                }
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
                    self.locale_ja.insert(k, v);
                }
            }
        }
    }

    pub fn parse_road_looks(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut name = String::new();
        let mut size_left = 4.0f32;
        let mut size_right = 4.0f32;
        let mut shoulder_left = 0.0f32;
        let mut shoulder_right = 0.0f32;
        let mut lanes_left: u8 = 0;
        let mut lanes_right: u8 = 0;
        let mut lane_types: Vec<String> = Vec::new();
        let mut is_dirt = false;

        let flush = |defs: &mut SiiDefs,
                     tok: String,
                     name: &str,
                     sl: f32,
                     sr: f32,
                     shl: f32,
                     shr: f32,
                     ll: u8,
                     lr: u8,
                     ltypes: &[String],
                     dirt: bool| {
            let oneway = (ll == 0 && lr > 0) || (lr == 0 && ll > 0) || tok.contains("ow");
            let lanes_fwd = if lr > 0 { lr } else { 1 };
            let lanes_bwd = if oneway { 0 } else if ll > 0 { ll } else { 1 };
            let width_m = (sl + sr).clamp(3.5, 40.0);
            let (road_class, speed_limit_kph) =
                classify_road_class(&tok, name, lanes_fwd, lanes_bwd, dirt, ltypes);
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
                    width_m,
                    lanes_fwd,
                    lanes_bwd,
                    road_class,
                    shoulder_paved: (shl + shr) >= 0.8,
                    oneway,
                    speed_limit_kph,
                    is_dirt: dirt,
                    is_bridge,
                    is_tunnel,
                    is_toll,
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
                        shoulder_left,
                        shoulder_right,
                        lanes_left,
                        lanes_right,
                        &lane_types,
                        is_dirt,
                    );
                }
                cur_tok = parse_unit_token(t, "road.");
                name.clear();
                size_left = 4.0;
                size_right = 4.0;
                shoulder_left = 0.0;
                shoulder_right = 0.0;
                lanes_left = 0;
                lanes_right = 0;
                lane_types.clear();
                is_dirt = false;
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
                            shoulder_left,
                            shoulder_right,
                            lanes_left,
                            lanes_right,
                            &lane_types,
                            is_dirt,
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
                    }
                } else if t.starts_with("road_size_right:") {
                    if let Some(v) = parse_f32_prop(t) {
                        size_right = v.max(0.0);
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
                }
            }
        }
    }

    pub fn parse_models(&mut self, text: &str) {
        let mut cur_tok: Option<String> = None;
        let mut desc_parts: Vec<String> = Vec::new();
        let mut pmg_path: Option<String> = None;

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
                            self.model_pmg_paths.insert(tok, pp);
                        }
                    }
                } else if t.starts_with("model_desc:") {
                    if let Some(val) = extract_quoted(t) {
                        desc_parts.push(val.clone());
                        let norm = val.trim_start_matches('/');
                        let pmg = if let Some(stem) = norm.strip_suffix(".pmd") {
                            format!("{stem}.pmg")
                        } else if norm.ends_with(".pmg") {
                            norm.to_string()
                        } else {
                            format!("{norm}.pmg")
                        };
                        pmg_path = Some(pmg);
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
        for raw_line in text.lines() {
            let t = strip_comment(raw_line);
            if t.is_empty() {
                continue;
            }
            if t.starts_with("prefab_model") && t.contains("prefab.") {
                cur_tok = parse_unit_token(t, "prefab.");
                desc_parts.clear();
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
                        self.prefab_descs.insert(tok, combined);
                    }
                } else if t.starts_with("model_desc:")
                    || t.starts_with("prefab_desc:")
                    || t.starts_with("name:")
                {
                    if let Some(v) = extract_quoted(t) {
                        desc_parts.push(v);
                    }
                }
            }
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
}
