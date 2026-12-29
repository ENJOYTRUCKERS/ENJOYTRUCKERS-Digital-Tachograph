use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use image::{imageops::FilterType, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::dds::{decode_raw_texture, encode_rgba_to_webp};
use crate::hashfs::VirtualFs;
use crate::sector::ParsedPoi;
use crate::sii::SiiDefs;
use crate::terrain::LandMask;
use crate::CoreError;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Map2dBgMeta {
    pub image: String,
    pub width: u32,
    pub height: u32,
    pub min_x: f32,
    pub min_z: f32,
    pub max_x: f32,
    pub max_z: f32,
    pub ocean_color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IconEntryMeta {
    pub path: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IconsManifest {
    pub icons: BTreeMap<String, IconEntryMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TexturesManifest {
    pub textures: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichPoiJsonEntry {
    pub x: f32,
    pub y_alt: f32,
    pub z: f32,
    pub kind: u8,
    pub flags: u8,
    pub name_en: String,
    pub name_ja: String,
    pub country: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub company_token: Option<String>,
}

fn read_decoded_image(vfs: &VirtualFs, path: &str) -> Option<RgbaImage> {
    let raw = vfs.read_texture(path).ok()?;
    decode_raw_texture(&raw).ok()
}

fn find_first_texture(vfs: &VirtualFs, candidates: &[&str], dir_scan: Option<(&str, &[&str])>) -> Option<RgbaImage> {
    for &cand in candidates {
        if let Some(img) = read_decoded_image(vfs, cand) {
            return Some(img);
        }
    }
    if let Some((dir, kws)) = dir_scan {
        if let Ok(entries) = vfs.list_dir(dir) {
            for kw in kws {
                for e in &entries {
                    if e.is_dir || !e.name.ends_with(".tobj") {
                        continue;
                    }
                    let lc = e.name.to_lowercase();
                    if lc.contains("nrm") || lc.contains("height") || lc.contains("spec") || lc.contains("normal") {
                        continue;
                    }
                    if lc.contains(kw) {
                        let p = format!("{dir}/{}", e.name);
                        if let Some(img) = read_decoded_image(vfs, &p) {
                            return Some(img);
                        }
                    }
                }
            }
        }
    }
    None
}

/// Extracts `assets/map2d/bg.webp`, `assets/map2d/bg.json`, `LandMask`, and `assets/textures/*.webp`.
pub fn extract_pre_assets(
    vfs: &VirtualFs,
    defs: &SiiDefs,
    dataset: &str,
    out_dir: &Path,
    warnings: &mut Vec<String>,
) -> Result<Option<LandMask>, CoreError> {
    let map2d_dir = out_dir.join("assets/map2d");
    let tex_dir = out_dir.join("assets/textures");
    fs::create_dir_all(&map2d_dir)?;
    fs::create_dir_all(&tex_dir)?;

    let mut land_mask: Option<LandMask> = None;

    // 1. 2D UI map background stitching (map0..map3 2x2 grid)
    let tile_paths = [
        "material/ui/map/map0.tobj",
        "material/ui/map/map1.tobj",
        "material/ui/map/map2.tobj",
        "material/ui/map/map3.tobj",
    ];
    let tiles: Vec<Option<RgbaImage>> = tile_paths.iter().map(|p| read_decoded_image(vfs, p)).collect();
    let has_2x2 = tiles.iter().all(|t| t.is_some());

    if has_2x2 {
        let t0 = tiles[0].as_ref().unwrap();
        let t1 = tiles[1].as_ref().unwrap();
        let t2 = tiles[2].as_ref().unwrap();
        let t3 = tiles[3].as_ref().unwrap();
        let tw = t0.width();
        let th = t0.height();
        let full_w = tw * 2;
        let full_h = th * 2;
        let out_size = 2048u32;
        let scale_x = full_w as f32 / out_size as f32;
        let scale_y = full_h as f32 / out_size as f32;

        let mut composite = RgbaImage::new(out_size, out_size);
        let mut mask_bits = vec![1u8; (out_size * out_size) as usize];

        let scale_factor = match dataset {
            "ats" => 20.0f32,
            "sakurajimap" => 1.0f32,
            _ => 19.35f32,
        };
        let (center, map_km) = defs
            .map_data
            .map(|m| (m.ui_map_center, m.ui_map_size))
            .unwrap_or_else(|| {
                if dataset == "ats" {
                    ([-1550.0, -1250.0], [5240.0, 5240.0])
                } else {
                    ([-13500.0, -4950.0], [5308.2, 5200.0])
                }
            });
        let span_x = map_km[0] * 1000.0 / scale_factor;
        let span_z = map_km[1] * 1000.0 / scale_factor;
        let min_x = center[0] - span_x * 0.5;
        let max_x = center[0] + span_x * 0.5;
        let min_z = center[1] - span_z * 0.5;
        let max_z = center[1] + span_z * 0.5;

        for oy in 0..out_size {
            let fy = ((oy as f32 + 0.5) * scale_y) as u32;
            let (row_left, row_right, ly) = if fy < th {
                (t0, t1, fy)
            } else {
                (t2, t3, (fy - th).min(th - 1))
            };
            for ox in 0..out_size {
                let fx = ((ox as f32 + 0.5) * scale_x) as u32;
                let px = if fx < tw {
                    row_left.get_pixel(fx, ly)
                } else {
                    row_right.get_pixel((fx - tw).min(tw - 1), ly)
                };
                let a = px[3];
                let idx = (oy * out_size + ox) as usize;
                // Ocean = #0b1628 (alpha < 64), Land = slate/olive topo tinted with relief intensity
                if a < 64 {
                    mask_bits[idx] = 0;
                    composite.put_pixel(ox, oy, image::Rgba([11, 22, 40, 255]));
                } else {
                    mask_bits[idx] = 1;
                    let luma = (px[0] as f32 * 0.299 + px[1] as f32 * 0.587 + px[2] as f32 * 0.114) / 255.0;
                    let blend = a as f32 / 255.0;
                    // Lift dark ETS2 grey land mask into clear nautical dark-slate terrain with subtle border lines
                    let land_r = 24.0 + luma * 38.0;
                    let land_g = 36.0 + luma * 44.0;
                    let land_b = 50.0 + luma * 38.0;
                    let r = (11.0 * (1.0 - blend) + land_r * blend).clamp(0.0, 255.0) as u8;
                    let g = (22.0 * (1.0 - blend) + land_g * blend).clamp(0.0, 255.0) as u8;
                    let b = (40.0 * (1.0 - blend) + land_b * blend).clamp(0.0, 255.0) as u8;
                    composite.put_pixel(ox, oy, image::Rgba([r, g, b, 255]));
                }
            }
        }

        let webp_bytes = encode_rgba_to_webp(&composite)?;
        fs::write(map2d_dir.join("bg.webp"), webp_bytes)?;

        let bg_meta = Map2dBgMeta {
            image: "assets/map2d/bg.webp".to_string(),
            width: out_size,
            height: out_size,
            min_x,
            min_z,
            max_x,
            max_z,
            ocean_color: "#0b1628".to_string(),
        };
        fs::write(
            map2d_dir.join("bg.json"),
            serde_json::to_vec_pretty(&bg_meta)
                .map_err(|e| CoreError::Protocol(format!("serialize bg.json: {e}")))?,
        )?;

        land_mask = Some(LandMask {
            width: out_size,
            height: out_size,
            min_x,
            min_z,
            max_x,
            max_z,
            land_bits: mask_bits,
        });
    } else if !defs.map_data.is_none() {
        warnings.push("2D map background map0..3.tobj not found in archive; continuing without bg.webp".into());
    }

    // 2. Real 3D Terrain, Road & Building Textures (resized to crisp 512x512 WebP)
    let mut tex_map: BTreeMap<String, String> = BTreeMap::new();
    let tex_specs: [(&str, &[&str], Option<(&str, &[&str])>); 7] = [
        (
            "terrain_grass",
            &[
                "material/terrain/grass_01.tobj",
                "material/terrain/grass.tobj",
                "material/terrain/grass_green.tobj",
                "material/terrain/fr_grass_01.tobj",
            ],
            Some(("material/terrain", &["grass", "meadow", "lawn", "field"])),
        ),
        (
            "terrain_forest",
            &[
                "material/terrain/forest_01.tobj",
                "material/terrain/soil.tobj",
                "material/terrain/dirt.tobj",
            ],
            Some(("material/terrain", &["forest", "soil", "mud", "earth", "dirt"])),
        ),
        (
            "terrain_rock",
            &[
                "material/terrain/rock_01.tobj",
                "material/terrain/rock.tobj",
                "material/terrain/cliff.tobj",
            ],
            Some(("material/terrain", &["rock", "cliff", "stone", "gravel"])),
        ),
        (
            "terrain_urban",
            &[
                "material/terrain/asphalt.tobj",
                "material/terrain/asphalt_new_01_fr.tobj",
                "material/terrain/concrete.tobj",
            ],
            Some(("material/terrain", &["asphalt", "concrete", "cobble", "pavement"])),
        ),
        (
            "road_asphalt",
            &[
                "material/road/asphalt.tobj",
                "material/road/asphalt2.tobj",
                "material/road/asphalt10.tobj",
            ],
            Some(("material/road", &["asphalt"])),
        ),
        (
            "building_wall",
            &[
                "material/terrain/concrete_01.tobj",
                "material/terrain/artificial_tiles_14_01_difspec.tobj",
                "material/terrain/concrete.tobj",
            ],
            Some(("material/terrain", &["concrete", "brick", "wall", "tiles"])),
        ),
        (
            "building_roof",
            &[
                "material/terrain/dark_asphalt.tobj",
                "material/terrain/asphalt_dirt.tobj",
                "material/terrain/asphalt.tobj",
            ],
            Some(("material/terrain", &["slate", "roof", "asphalt_dirt", "asphalt"])),
        ),
    ];

    for (key, cands, scan) in tex_specs {
        if let Some(img) = find_first_texture(vfs, cands, scan) {
            let resized = if img.width() > 512 || img.height() > 512 {
                image::imageops::resize(&img, 512, 512, FilterType::Triangle)
            } else {
                img
            };
            let webp = encode_rgba_to_webp(&resized)?;
            let fname = format!("{key}.webp");
            fs::write(tex_dir.join(&fname), webp)?;
            tex_map.insert(key.to_string(), format!("assets/textures/{fname}"));
        }
    }

    if !tex_map.is_empty() {
        let manifest = TexturesManifest { textures: tex_map };
        fs::write(
            tex_dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest)
                .map_err(|e| CoreError::Protocol(format!("serialize textures manifest: {e}")))?,
        )?;
    }

    Ok(land_mask)
}

fn resolve_company_icon_key(
    vfs: &VirtualFs,
    defs: &SiiDefs,
    tok: &str,
) -> Option<(String, RgbaImage)> {
    let mut candidates: Vec<String> = Vec::with_capacity(6);
    candidates.push(tok.to_string());
    if let Some(cdef) = defs.companies.get(tok) {
        if let Some(tl) = &cdef.trailer_look {
            if !tl.is_empty() {
                candidates.push(tl.clone());
            }
        }
        if let Some(sn) = &cdef.sort_name {
            let compact: String = sn
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let underscored = sn.replace([' ', '-'], "_");
            if !compact.is_empty() {
                candidates.push(compact);
            }
            if !underscored.is_empty() {
                candidates.push(underscored);
            }
        }
        let nm = cdef.name.to_lowercase();
        let nm_compact: String = nm
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let nm_under = nm
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>()
            .split('_')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("_");
        let nm_first = nm_under.split('_').next().unwrap_or("").to_string();
        if !nm_compact.is_empty() {
            candidates.push(nm_compact);
        }
        if !nm_under.is_empty() {
            candidates.push(nm_under);
        }
        if nm_first.len() >= 3 {
            candidates.push(nm_first);
        }
    }
    if let Some((prefix, _)) = tok.split_once('_') {
        if prefix.len() >= 3 {
            candidates.push(prefix.to_string());
        }
    }
    let mut seen = HashSet::new();
    for cand in candidates {
        if !seen.insert(cand.clone()) {
            continue;
        }
        let p = format!("material/ui/company/small/{cand}.tobj");
        if let Some(img) = read_decoded_image(vfs, &p) {
            return Some((cand, img));
        }
    }
    None
}

/// Extracts ALL real game UI map icons, company logos (with trailer_look / sort_name resolution),
/// road shields + special road overlays, and writes `assets/map-pois.json` with verified icon keys.
pub fn extract_post_assets(
    vfs: &VirtualFs,
    defs: &SiiDefs,
    pois: &[ParsedPoi],
    out_dir: &Path,
) -> Result<(), CoreError> {
    let icon_map_dir = out_dir.join("assets/icons/map");
    let icon_comp_dir = out_dir.join("assets/icons/company");
    let icon_road_dir = out_dir.join("assets/icons/road");
    fs::create_dir_all(&icon_map_dir)?;
    fs::create_dir_all(&icon_comp_dir)?;
    fs::create_dir_all(&icon_road_dir)?;

    let mut manifest_icons: BTreeMap<String, IconEntryMeta> = BTreeMap::new();

    // 1. ALL map icons from material/ui/map/*.tobj (excluding UI chrome / bg tiles)
    const EXCLUDE_MAP_STEMS: &[&str] = &[
        "map",
        "map0",
        "map1",
        "map2",
        "map3",
        "map_info",
        "map_legend",
        "map_overlay_zoom",
        "road",
        "gps_hint",
        "gps_hint_disabled",
        "city_destination_hint",
        "city_source_hint",
        "pan_both",
        "pan_hint",
        "zoom_in_n",
        "zoom_in_s",
        "zoom_out_n",
        "zoom_out_s",
    ];
    let excluded: HashSet<&str> = EXCLUDE_MAP_STEMS.iter().copied().collect();
    let mut map_icon_stems: HashSet<String> = [
        "gas_ico",
        "gas_small_ico",
        "service_ico",
        "dealer_ico",
        "garage_large_ico",
        "garage_small_ico",
        "garage_tiny_ico",
        "garage_owned_ico",
        "garage_free_ico",
        "parking_ico",
        "parking_small_ico",
        "recruitment_ico",
        "bus_ico",
        "bus_stop_ico",
        "weigh_station_ico",
        "portal_ico",
        "road_border_ico",
        "road_numbers_ico",
        "viewpoint",
        "viewpoint_unseen",
        "photo_sight_captured",
        "photo_sight_not_captured",
        "player",
        "player_truck",
        "player_bus",
        "player_car",
        "truck_ico",
        "trailer_ico",
        "car_ico",
        "unknown_ico",
        "roll_arrow",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    if let Ok(entries) = vfs.list_dir("material/ui/map") {
        for e in entries {
            if !e.is_dir && e.name.ends_with(".tobj") {
                if let Some(stem) = e.name.strip_suffix(".tobj") {
                    if !excluded.contains(stem) {
                        map_icon_stems.insert(stem.to_string());
                    }
                }
            }
        }
    }

    for stem in map_icon_stems {
        let tobj_path = format!("material/ui/map/{stem}.tobj");
        if let Some(img) = read_decoded_image(vfs, &tobj_path) {
            let webp = encode_rgba_to_webp(&img)?;
            let rel = format!("assets/icons/map/{stem}.webp");
            fs::write(out_dir.join(&rel), webp)?;
            manifest_icons.insert(
                format!("map/{stem}"),
                IconEntryMeta {
                    path: rel,
                    width: img.width(),
                    height: img.height(),
                },
            );
        }
    }

    // 2. Company small logos referenced in POIs (resolved via token / trailer_look / sort_name)
    let comp_tokens: HashSet<String> = pois
        .iter()
        .filter_map(|p| p.company_token.clone())
        .collect();
    let mut resolved_company_keys: BTreeMap<String, String> = BTreeMap::new();
    for tok in comp_tokens {
        if let Some((actual_stem, img)) = resolve_company_icon_key(vfs, defs, &tok) {
            let key = format!("company/{actual_stem}");
            if !manifest_icons.contains_key(&key) {
                let webp = encode_rgba_to_webp(&img)?;
                let rel = format!("assets/icons/company/{actual_stem}.webp");
                fs::write(out_dir.join(&rel), webp)?;
                manifest_icons.insert(
                    key.clone(),
                    IconEntryMeta {
                        path: rel,
                        width: img.width(),
                        height: img.height(),
                    },
                );
            }
            resolved_company_keys.insert(tok, key);
        }
    }

    // 3. Road shields referenced in POIs + mandatory special road overlay icons
    let mut road_keys: HashSet<String> = pois
        .iter()
        .filter_map(|p| p.icon_key.as_ref())
        .filter(|k| k.starts_with("road/"))
        .map(|k| k.trim_start_matches("road/").to_string())
        .collect();
    for special in [
        "road_port_overlay",
        "road_train_ico",
        "road_toll_ico",
        "road_border_ico",
        "road_weigh_ico",
        "road_agri_check",
    ] {
        road_keys.insert(special.to_string());
    }
    for rk in road_keys {
        let tobj_path = format!("material/ui/map/road/{rk}.tobj");
        if let Some(img) = read_decoded_image(vfs, &tobj_path) {
            let webp = encode_rgba_to_webp(&img)?;
            let rel = format!("assets/icons/road/{rk}.webp");
            fs::write(out_dir.join(&rel), webp)?;
            manifest_icons.insert(
                format!("road/{rk}"),
                IconEntryMeta {
                    path: rel,
                    width: img.width(),
                    height: img.height(),
                },
            );
        }
    }

    let manifest = IconsManifest {
        icons: manifest_icons.clone(),
    };
    fs::write(
        out_dir.join("assets/icons/manifest.json"),
        serde_json::to_vec_pretty(&manifest)
            .map_err(|e| CoreError::Protocol(format!("serialize icons manifest: {e}")))?,
    )?;

    // 4. Write full rich POIs JSON with verified icon keys (zero broken sprite refs)
    let rich_pois: Vec<RichPoiJsonEntry> = pois
        .iter()
        .map(|p| {
            let resolved_icon = if let Some(ct) = &p.company_token {
                resolved_company_keys
                    .get(ct)
                    .cloned()
                    .or_else(|| p.icon_key.clone().filter(|k| manifest_icons.contains_key(k)))
            } else if let Some(k) = &p.icon_key {
                if manifest_icons.contains_key(k) {
                    Some(k.clone())
                } else if k == "road/road_weigh_ico" && manifest_icons.contains_key("map/weigh_station_ico") {
                    Some("map/weigh_station_ico".to_string())
                } else if k == "map/weigh_station_ico" && manifest_icons.contains_key("road/road_weigh_ico") {
                    Some("road/road_weigh_ico".to_string())
                } else if k == "road/road_border_ico" && manifest_icons.contains_key("map/road_border_ico") {
                    Some("map/road_border_ico".to_string())
                } else if k == "map/road_border_ico" && manifest_icons.contains_key("road/road_border_ico") {
                    Some("road/road_border_ico".to_string())
                } else if k == "road/road_port_overlay" && manifest_icons.contains_key("map/port_overlay") {
                    Some("map/port_overlay".to_string())
                } else if k == "map/photo_sight_not_captured" && manifest_icons.contains_key("map/photo_sight_captured") {
                    Some("map/photo_sight_captured".to_string())
                } else {
                    None
                }
            } else {
                None
            };
            RichPoiJsonEntry {
                x: p.pos[0],
                y_alt: p.pos[1],
                z: p.pos[2],
                kind: p.kind,
                flags: p.flags,
                name_en: p.name_en.clone(),
                name_ja: p.name_ja.clone(),
                country: p.country.clone(),
                icon_key: resolved_icon,
                company_token: p.company_token.clone(),
            }
        })
        .collect();
    fs::write(
        out_dir.join("assets/map-pois.json"),
        serde_json::to_vec_pretty(&rich_pois)
            .map_err(|e| CoreError::Protocol(format!("serialize map-pois.json: {e}")))?,
    )?;

    Ok(())
}
