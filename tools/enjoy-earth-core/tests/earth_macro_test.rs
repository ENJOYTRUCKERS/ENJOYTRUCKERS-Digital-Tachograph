use std::collections::HashSet;
use std::fs;
use std::path::Path;

use enjoy_earth_core::earth_macro::{
    build_earth_macro, tile_grid_dims, EarthDatasetMetadata, EarthMacroConfig, EARTH_LAYERS,
};
use enjoy_earth_core::ejc_writer::decode_e2d;
use enjoy_earth_core::verify_manifest;
use image::{ImageFormat, Rgb, RgbImage};
use tempfile::TempDir;

const MAX_EARTH_BYTES: u64 = 150 * 1024 * 1024; // 150 MB hard ceiling

fn assert_valid_webp_header(bytes: &[u8], label: &str) {
    assert!(
        bytes.len() >= 12,
        "{label}: file too short ({} bytes) for RIFF/WEBP header",
        bytes.len()
    );
    assert_eq!(
        &bytes[0..4],
        b"RIFF",
        "{label}: missing RIFF magic header"
    );
    assert_eq!(
        &bytes[8..12],
        b"WEBP",
        "{label}: missing WEBP magic header"
    );
}

fn dir_total_bytes(root: &Path) -> u64 {
    let mut total = 0u64;
    for entry in fs::read_dir(root).expect("read_dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        let meta = entry.metadata().expect("metadata");
        if meta.is_dir() {
            total += dir_total_bytes(&path);
        } else if meta.is_file() {
            total += meta.len();
        }
    }
    total
}

#[test]
fn builds_earth_macro_z2_with_valid_webp_tiles_seam_continuity_boundaries_and_manifest() {
    let tmp = TempDir::new().expect("tempdir");
    let out_dir = tmp.path().join("earth_z2");

    let cfg = EarthMacroConfig {
        out_dir: out_dir.clone(),
        build_id: Some("earth-test-z2".to_string()),
        max_zoom: 2,
        tile_size: 128,
        ..Default::default()
    };

    let summary = build_earth_macro(&cfg, |_| {}).expect("build_earth_macro z2 should succeed");
    assert_eq!(summary.dataset, "earth");
    assert_eq!(summary.build_id, "earth-test-z2");
    assert_eq!(summary.max_zoom, 2);
    assert_eq!(summary.tile_size, 128);

    // z0: 2*1=2, z1: 4*2=8, z2: 8*4=32 => 42 tiles per layer, 210 total
    assert_eq!(summary.tiles_per_layer, 42);
    assert_eq!(summary.total_tiles, 42 * EARTH_LAYERS.len());

    // 1. Verify dataset.json metadata schema
    let ds_bytes = fs::read(out_dir.join("dataset.json")).expect("read dataset.json");
    let ds_meta: EarthDatasetMetadata =
        serde_json::from_slice(&ds_bytes).expect("parse EarthDatasetMetadata");
    assert_eq!(ds_meta.id, "earth");
    assert_eq!(ds_meta.build_id, "earth-test-z2");
    assert_eq!(ds_meta.projection, "wgs84_equirectangular");
    assert_eq!(ds_meta.tile_size, 128);
    assert_eq!(ds_meta.max_zoom, 2);
    assert_eq!(
        ds_meta.layers,
        vec!["albedo", "night", "roughness", "elevation", "clouds"]
    );
    assert_eq!(ds_meta.boundaries, "boundaries.e2d");
    assert_eq!(ds_meta.bounds_wgs84, [-180.0, -90.0, 180.0, 90.0]);

    // 2. Verify every layer and zoom tile exists, has RIFF....WEBP magic, and decodes to tile_size x tile_size
    for layer in EARTH_LAYERS {
        for z in 0..=2u8 {
            let (cols, rows) = tile_grid_dims(z);
            for ty in 0..rows {
                for tx in 0..cols {
                    let rel = format!("{layer}/z{z}/{tx}_{ty}.webp");
                    let path = out_dir.join(&rel);
                    let bytes = fs::read(&path)
                        .unwrap_or_else(|e| panic!("missing tile {rel}: {e}"));
                    assert_valid_webp_header(&bytes, &rel);

                    let img = image::load_from_memory_with_format(&bytes, ImageFormat::WebP)
                        .unwrap_or_else(|e| panic!("failed to decode WebP {rel}: {e}"));
                    assert_eq!(img.width(), 128, "{rel} width mismatch");
                    assert_eq!(img.height(), 128, "{rel} height mismatch");
                }
            }
        }
    }

    // 3. Seamless antimeridian check across every layer at z1 (tx=0 left column vs tx=3 right column)
    for layer in EARTH_LAYERS {
        for ty in 0..2usize {
            let left_bytes = fs::read(out_dir.join(format!("{layer}/z1/0_{ty}.webp"))).unwrap();
            let right_bytes = fs::read(out_dir.join(format!("{layer}/z1/3_{ty}.webp"))).unwrap();
            let left_img = image::load_from_memory_with_format(&left_bytes, ImageFormat::WebP)
                .unwrap()
                .to_rgba8();
            let right_img = image::load_from_memory_with_format(&right_bytes, ImageFormat::WebP)
                .unwrap()
                .to_rgba8();

            let mut max_channel_diff: i32 = 0;
            let mut max_y = 0u32;
            let mut sum_diff: u64 = 0;
            let mut sum_interior_diff: u64 = 0;
            let mut samples: u64 = 0;
            let mut max_excess_jump = 0i32;

            for y in 0..128u32 {
                let a = right_img.get_pixel(126, y).0;
                let b = right_img.get_pixel(127, y).0;
                let c_px = left_img.get_pixel(0, y).0;
                let d_px = left_img.get_pixel(1, y).0;
                for ch in 0..4 {
                    let seam_step = (c_px[ch] as i32 - b[ch] as i32).abs();
                    let left_step = (b[ch] as i32 - a[ch] as i32).abs();
                    let right_step = (d_px[ch] as i32 - c_px[ch] as i32).abs();
                    if seam_step > max_channel_diff {
                        max_channel_diff = seam_step;
                        max_y = y;
                    }
                    sum_diff += seam_step as u64;
                    sum_interior_diff += ((left_step + right_step) / 2) as u64;
                    samples += 1;
                    let excess = seam_step - left_step.max(right_step);
                    max_excess_jump = max_excess_jump.max(excess);
                }
            }
            let mean_diff = sum_diff as f64 / samples as f64;
            let interior_mean_diff = sum_interior_diff as f64 / samples as f64;
            let l0 = left_img.get_pixel(0, max_y).0;
            let l1 = left_img.get_pixel(1, max_y).0;
            let r126 = right_img.get_pixel(126, max_y).0;
            let r127 = right_img.get_pixel(127, max_y).0;
            assert!(
                mean_diff < 6.0
                    && mean_diff <= interior_mean_diff + 1.5
                    && max_channel_diff <= 36
                    && max_excess_jump <= 12,
                "antimeridian seam detected in {layer}/z1 row {ty} at y={max_y}: mean_diff={mean_diff:.2} (interior={interior_mean_diff:.2}), max_diff={max_channel_diff}, max_excess_jump={max_excess_jump} (r126={r126:?} r127={r127:?} | l0={l0:?} l1={l1:?})"
            );
        }
    }

    // Also verify interior horizontal adjacency at z1 (right col of 0_0 vs left col of 1_0)
    {
        let left_img = image::load_from_memory_with_format(
            &fs::read(out_dir.join("albedo/z1/0_0.webp")).unwrap(),
            ImageFormat::WebP,
        )
        .unwrap()
        .to_rgb8();
        let right_img = image::load_from_memory_with_format(
            &fs::read(out_dir.join("albedo/z1/1_0.webp")).unwrap(),
            ImageFormat::WebP,
        )
        .unwrap()
        .to_rgb8();
        let mut sum_diff = 0u64;
        for y in 0..128u32 {
            let a = left_img.get_pixel(127, y).0;
            let b = right_img.get_pixel(0, y).0;
            for c in 0..3 {
                sum_diff += (a[c] as i32 - b[c] as i32).unsigned_abs() as u64;
            }
        }
        let mean_diff = sum_diff as f64 / (128.0 * 3.0);
        assert!(
            mean_diff < 6.0,
            "interior tile boundary discontinuity in albedo/z1 0_0->1_0: mean_diff={mean_diff:.2}"
        );
    }

    // 4. Verify boundaries.e2d decodes cleanly via decode_e2d and contains coastlines, borders, and world labels
    let boundaries_bytes = fs::read(out_dir.join("boundaries.e2d")).expect("read boundaries.e2d");
    let e2d = decode_e2d(&boundaries_bytes).expect("decode boundaries.e2d");
    assert_eq!(e2d.origin_x, -180.0);
    assert_eq!(e2d.origin_z, -90.0);
    assert_eq!(e2d.extent_m, 360.0);
    assert!(
        e2d.polys.iter().filter(|p| p.kind == 4 && p.points.len() >= 3).count() >= 10,
        "expected >= 10 land_coast polygons in boundaries.e2d, got {}",
        e2d.polys.len()
    );
    assert!(
        !e2d.roads.is_empty(),
        "expected non-empty country border polylines in boundaries.e2d"
    );

    let all_labels: Vec<&str> = e2d.labels.iter().map(|l| l.text.as_str()).collect();
    let has_label = |needle: &str| all_labels.iter().any(|t| t.contains(needle));
    for required in ["Europe", "North America", "Japan", "Germany", "Pacific Ocean"] {
        assert!(
            has_label(required),
            "boundaries.e2d missing required label containing '{required}'; found {} labels",
            all_labels.len()
        );
    }
    // Check decoded label coordinates are in valid WGS84 range
    for lbl in &e2d.labels {
        assert!(
            (-180.0..=180.0).contains(&lbl.x) && (-90.0..=90.0).contains(&lbl.z),
            "label '{}' out of WGS84 range: ({}, {})",
            lbl.text,
            lbl.x,
            lbl.z
        );
    }

    // 5. Verify build-manifest.json passes verify_manifest and total size is strictly < 150MB
    let report = verify_manifest(&out_dir).expect("verify_manifest should pass for earth dataset");
    assert_eq!(report.dataset, "earth");
    assert_eq!(report.build_id, "earth-test-z2");
    assert_eq!(report.verified_files, summary.total_files);
    assert!(
        report.total_bytes < MAX_EARTH_BYTES,
        "earth z2 total bytes {} exceeds 150MB ceiling",
        report.total_bytes
    );
    assert!(dir_total_bytes(&out_dir) < MAX_EARTH_BYTES);
}

#[test]
fn builds_earth_macro_z3_under_150mb_size_budget() {
    let tmp = TempDir::new().expect("tempdir");
    let out_dir = tmp.path().join("earth_z3");

    let cfg = EarthMacroConfig {
        out_dir: out_dir.clone(),
        build_id: Some("earth-test-z3".to_string()),
        max_zoom: 3,
        tile_size: 256,
        ..Default::default()
    };

    let summary = build_earth_macro(&cfg, |_| {}).expect("build_earth_macro z3 should succeed");
    // z0: 2, z1: 8, z2: 32, z3: 128 => 170 tiles per layer, 850 tiles total
    assert_eq!(summary.tiles_per_layer, 170);
    assert_eq!(summary.total_tiles, 850);
    // 850 tiles + boundaries.e2d + dataset.json = 852 manifest files
    assert_eq!(summary.total_files, 852);
    assert!(
        summary.total_bytes > 100_000 && summary.total_bytes < MAX_EARTH_BYTES,
        "z3 output size {} bytes must be non-trivial and strictly < 150MB",
        summary.total_bytes
    );

    // Spot-check z0 and z3 tiles + full verify_manifest
    for rel in [
        "albedo/z0/0_0.webp",
        "albedo/z3/0_0.webp",
        "albedo/z3/15_7.webp",
        "night/z3/8_2.webp",
        "roughness/z3/14_2.webp",
        "elevation/z3/8_2.webp",
        "clouds/z3/7_3.webp",
    ] {
        let bytes = fs::read(out_dir.join(rel)).expect("spot check tile");
        assert_valid_webp_header(&bytes, rel);
        let img = image::load_from_memory_with_format(&bytes, ImageFormat::WebP).unwrap();
        assert_eq!((img.width(), img.height()), (256, 256));
    }

    let report = verify_manifest(&out_dir).expect("verify_manifest z3 should pass");
    assert_eq!(report.verified_files, 852);
    assert!(report.total_bytes < MAX_EARTH_BYTES);
}

#[test]
fn ingests_external_albedo_png_and_geojson_boundaries() {
    let tmp = TempDir::new().expect("tempdir");
    let src_png = tmp.path().join("synthetic_albedo.png");
    let src_geojson = tmp.path().join("synthetic_boundaries.geojson");
    let out_dir = tmp.path().join("earth_ext");

    // Synthetic 64x32 equirectangular raster:
    // Left half (Western Hemisphere, tx=0 at z0) = coral red (220, 40, 60)
    // Right half (Eastern Hemisphere, tx=1 at z0) = emerald green (30, 190, 80)
    let mut img = RgbImage::new(64, 32);
    for y in 0..32u32 {
        for x in 0..64u32 {
            let px = if x < 32 {
                Rgb([220u8, 40u8, 60u8])
            } else {
                Rgb([30u8, 190u8, 80u8])
            };
            img.put_pixel(x, y, px);
        }
    }
    img.save_with_format(&src_png, ImageFormat::Png)
        .expect("save synthetic albedo png");

    // Synthetic GeoJSON with one coastline polygon, one border polyline, and one custom label
    let geojson = serde_json::json!({
        "type": "FeatureCollection",
        "features": [
            {
                "type": "Feature",
                "properties": { "name": "Test Island" },
                "geometry": {
                    "type": "Polygon",
                    "coordinates": [[[10.0, 45.0], [20.0, 45.0], [20.0, 55.0], [10.0, 55.0], [10.0, 45.0]]]
                }
            },
            {
                "type": "Feature",
                "properties": { "name": "Test Border" },
                "geometry": {
                    "type": "LineString",
                    "coordinates": [[12.0, 46.0], [18.0, 52.0]]
                }
            },
            {
                "type": "Feature",
                "properties": { "name": "Custom Testonia", "kind": "country" },
                "geometry": {
                    "type": "Point",
                    "coordinates": [15.0, 50.0]
                }
            }
        ]
    });
    fs::write(&src_geojson, serde_json::to_vec_pretty(&geojson).unwrap()).unwrap();

    let cfg = EarthMacroConfig {
        out_dir: out_dir.clone(),
        build_id: Some("earth-ext-test".to_string()),
        max_zoom: 1,
        tile_size: 64,
        albedo_src: Some(src_png),
        boundaries_geojson: Some(src_geojson),
        ..Default::default()
    };

    build_earth_macro(&cfg, |_| {}).expect("build_earth_macro with external inputs should succeed");

    // Verify Western tile (z0/0_0.webp) center pixel reflects coral red (220, 40, 60)
    let west = image::load_from_memory_with_format(
        &fs::read(out_dir.join("albedo/z0/0_0.webp")).unwrap(),
        ImageFormat::WebP,
    )
    .unwrap()
    .to_rgb8();
    let wp = west.get_pixel(32, 32).0;
    assert!(
        (wp[0] as i32 - 220).abs() <= 5
            && (wp[1] as i32 - 40).abs() <= 5
            && (wp[2] as i32 - 60).abs() <= 5,
        "albedo/z0/0_0.webp center pixel {wp:?} did not reflect external raster red (220, 40, 60)"
    );

    // Verify Eastern tile (z0/1_0.webp) center pixel reflects emerald green (30, 190, 80)
    let east = image::load_from_memory_with_format(
        &fs::read(out_dir.join("albedo/z0/1_0.webp")).unwrap(),
        ImageFormat::WebP,
    )
    .unwrap()
    .to_rgb8();
    let ep = east.get_pixel(32, 32).0;
    assert!(
        (ep[0] as i32 - 30).abs() <= 5
            && (ep[1] as i32 - 190).abs() <= 5
            && (ep[2] as i32 - 80).abs() <= 5,
        "albedo/z0/1_0.webp center pixel {ep:?} did not reflect external raster green (30, 190, 80)"
    );

    // Verify GeoJSON polygon, polyline, and custom label made it into boundaries.e2d
    let e2d = decode_e2d(&fs::read(out_dir.join("boundaries.e2d")).unwrap()).unwrap();
    assert!(
        e2d.polys.iter().any(|p| p.kind == 4 && p.points.len() >= 4),
        "expected GeoJSON polygon in boundaries.e2d"
    );
    assert!(
        !e2d.roads.is_empty(),
        "expected GeoJSON border polyline in boundaries.e2d"
    );
    let label_texts: HashSet<&str> = e2d.labels.iter().map(|l| l.text.as_str()).collect();
    assert!(
        label_texts.contains("Custom Testonia"),
        "expected GeoJSON point label 'Custom Testonia' in boundaries.e2d"
    );

    verify_manifest(&out_dir).expect("verify_manifest on external-input dataset should pass");
}

fn sample_layer_pixel(
    out_dir: &Path,
    layer: &str,
    zoom: u8,
    tile_size: u32,
    lng_deg: f64,
    lat_deg: f64,
) -> [u8; 4] {
    let (cols, rows) = tile_grid_dims(zoom);
    let full_w = cols as f64 * tile_size as f64;
    let full_h = rows as f64 * tile_size as f64;
    let gx = (((lng_deg + 180.0) / 360.0) * full_w)
        .floor()
        .clamp(0.0, full_w - 1.0) as u32;
    let gy = (((90.0 - lat_deg) / 180.0) * full_h)
        .floor()
        .clamp(0.0, full_h - 1.0) as u32;
    let tx = gx / tile_size;
    let ty = gy / tile_size;
    let px = gx % tile_size;
    let py = gy % tile_size;
    let bytes = fs::read(out_dir.join(format!("{layer}/z{zoom}/{tx}_{ty}.webp"))).unwrap();
    let img = image::load_from_memory_with_format(&bytes, ImageFormat::WebP)
        .unwrap()
        .to_rgba8();
    img.get_pixel(px, py).0
}

#[test]
fn verifies_semantic_layer_encodings_and_rejects_corrupt_webp() {
    let tmp = TempDir::new().expect("tempdir");
    let out_dir = tmp.path().join("earth_sem");

    let cfg = EarthMacroConfig {
        out_dir: out_dir.clone(),
        build_id: Some("earth-sem-test".to_string()),
        max_zoom: 1,
        tile_size: 128,
        ..Default::default()
    };
    build_earth_macro(&cfg, |_| {}).expect("build_earth_macro z1 should succeed");

    // 1. Night lights: Tokyo & Berlin glow brightly while open Pacific is dark
    let tokyo_night = sample_layer_pixel(&out_dir, "night", 1, 128, 139.7, 35.7);
    let berlin_night = sample_layer_pixel(&out_dir, "night", 1, 128, 13.4, 52.5);
    let pacific_night = sample_layer_pixel(&out_dir, "night", 1, 128, -150.0, 0.0);
    assert!(
        tokyo_night[0] > 100 && berlin_night[0] > 100,
        "expected major cities to glow in night layer: tokyo={tokyo_night:?}, berlin={berlin_night:?}"
    );
    assert_eq!(
        pacific_night[0], 0,
        "expected open Pacific ocean to be dark in night layer, got {pacific_night:?}"
    );

    // 2. Roughness: ocean specular (low roughness) vs continental land (high roughness)
    let pacific_rough = sample_layer_pixel(&out_dir, "roughness", 1, 128, -150.0, 0.0);
    let germany_rough = sample_layer_pixel(&out_dir, "roughness", 1, 128, 10.5, 51.0);
    assert!(
        pacific_rough[0] < 80 && germany_rough[0] > 180,
        "expected ocean roughness < 80 and land roughness > 180: ocean={pacific_rough:?}, land={germany_rough:?}"
    );

    // 3. Elevation: Himalayas high above sea level (~141) vs deep Pacific below sea level
    let himalaya_elev = sample_layer_pixel(&out_dir, "elevation", 1, 128, 86.9, 28.0);
    let pacific_elev = sample_layer_pixel(&out_dir, "elevation", 1, 128, -150.0, 0.0);
    assert!(
        himalaya_elev[0] > 175 && pacific_elev[0] < 130,
        "expected Himalayas elevation > 175 and Pacific < 130: himalaya={himalaya_elev:?}, pacific={pacific_elev:?}"
    );

    // 4. verify_manifest rejects invalid WebP header even if manifest size & sha256 match
    let tile_path = out_dir.join("albedo/z0/0_0.webp");
    let fake_payload = b"NOT_A_WEBP_FILE_AT_ALL";
    fs::write(&tile_path, fake_payload).unwrap();
    // First, mismatched size/hash fails:
    let err_tampered = verify_manifest(&out_dir).expect_err("tampered webp should fail verify_manifest");
    assert!(
        err_tampered.to_string().contains("size mismatch")
            || err_tampered.to_string().contains("sha256"),
        "unexpected verify_manifest error: {err_tampered}"
    );
    // Second, even if build-manifest.json is re-signed with matching size & sha256, invalid RIFF/WEBP magic fails:
    let manifest_path = out_dir.join("build-manifest.json");
    let mut manifest_val: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    let fake_sha = {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(fake_payload))
    };
    for entry in manifest_val["files"].as_array_mut().unwrap() {
        if entry["path"].as_str() == Some("albedo/z0/0_0.webp") {
            entry["size"] = serde_json::json!(fake_payload.len() as u64);
            entry["sha256"] = serde_json::json!(fake_sha);
        }
    }
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest_val).unwrap(),
    )
    .unwrap();
    let err_magic =
        verify_manifest(&out_dir).expect_err("invalid WebP magic should fail verify_manifest");
    assert!(
        err_magic.to_string().contains("WebP"),
        "expected WebP magic error, got: {err_magic}"
    );
}
