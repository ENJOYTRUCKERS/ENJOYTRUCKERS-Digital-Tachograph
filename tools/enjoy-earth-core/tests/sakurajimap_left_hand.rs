use std::fs;

use enjoy_earth_core::nav_graph::decode_nav_graph;
use enjoy_earth_core::sector::synthetic::{
    build_aux_sector, build_base_sector, SyntheticCity, SyntheticNode, SyntheticRoad,
};
use enjoy_earth_core::{extract_dataset, DatasetMetadata, ExtractConfig};
use tempfile::TempDir;

#[test]
fn sakurajimap_emits_japan_lcc_1_to_1_scale_left_hand_metadata_and_eng1() {
    let tmp = TempDir::new().unwrap();
    let src_root = tmp.path().join("src_japan");
    let out_dir = tmp.path().join("out_sakurajimap");

    let map_dir = src_root.join("map/japan");
    let def_world = src_root.join("def/world");
    let def_city = src_root.join("def/city");
    let locale_ja = src_root.join("locale/ja_jp");
    fs::create_dir_all(&map_dir).unwrap();
    fs::create_dir_all(&def_world).unwrap();
    fs::create_dir_all(&def_city).unwrap();
    fs::create_dir_all(&locale_ja).unwrap();

    fs::write(
        def_world.join("road_look.sii"),
        r#"SiiNunit
{
road_look : road.jp_exp {
    name: "E1 Tomei Expressway"
    road_size_left: 7.5
    road_size_right: 7.5
    lanes_left[]: traffic_lane.road.motorway
    lanes_left[]: traffic_lane.road.motorway
    lanes_right[]: traffic_lane.road.motorway
    lanes_right[]: traffic_lane.road.motorway
}
}
"#,
    )
    .unwrap();

    fs::write(
        def_city.join("tokyo.sui"),
        r#"city_data : city.tokyo {
    city_name: "Tokyo"
    city_name_localized: "@@tokyo@@"
    country: japan
}
"#,
    )
    .unwrap();
    fs::write(locale_ja.join("local.sii"), "key[]: \"tokyo\"\nval[]: \"東京\"\n").unwrap();

    let nodes_base = vec![
        SyntheticNode {
            uid: 101,
            x: 1000.0,
            y: 12.0,
            z: 1000.0,
            yaw_rad: 0.0,
            bw: 0,
            fw: 501,
        },
        SyntheticNode {
            uid: 102,
            x: 1000.0,
            y: 14.0,
            z: 1800.0,
            yaw_rad: 0.0,
            bw: 501,
            fw: 0,
        },
        SyntheticNode {
            uid: 401,
            x: 1400.0,
            y: 12.0,
            z: 1400.0,
            yaw_rad: 0.0,
            bw: 701,
            fw: 0,
        },
    ];

    let base_bytes = build_base_sector(
        &[SyntheticRoad {
            uid: 501,
            look: "jp_exp".to_string(),
            start_uid: 101,
            end_uid: 102,
            length: 800.0,
            dlc_guard: 0,
        }],
        &[],
        &[SyntheticCity {
            uid: 701,
            token: "tokyo".to_string(),
            node_uid: 401,
        }],
        &nodes_base,
    );
    let aux_bytes = build_aux_sector(&[], &[], &[]);

    fs::write(map_dir.join("sec+0000+0000.base"), base_bytes).unwrap();
    fs::write(map_dir.join("sec+0000+0000.aux"), aux_bytes).unwrap();

    let cfg = ExtractConfig {
        dataset: "sakurajimap".to_string(),
        source_paths: vec![src_root],
        def_dir: None,
        mod_paths: vec![],
        out_dir: out_dir.clone(),
        build_id: Some("jp-20261214".to_string()),
        sector_filter: None,
        max_sectors: None,
        dem_blend_weight: 0,
    };

    let summary = extract_dataset(&cfg, |_| {}).expect("extract_dataset sakurajimap");
    assert_eq!(summary.dataset, "sakurajimap");

    let meta_raw = fs::read_to_string(out_dir.join("dataset.json")).unwrap();
    let meta: DatasetMetadata = serde_json::from_str(&meta_raw).unwrap();
    assert_eq!(meta.id, "sakurajimap");
    assert_eq!(meta.projection, "japan_lcc");
    assert_eq!(meta.driving_side, "left");
    assert_eq!(meta.scale, Some(1.0));

    let nav_bytes = fs::read(out_dir.join("nav/nav-graph.bin")).unwrap();
    let nav = decode_nav_graph(&nav_bytes).unwrap();
    assert_eq!(nav.driving_side, 1);
}
