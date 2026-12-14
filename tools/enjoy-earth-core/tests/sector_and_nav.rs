use std::fs;

use enjoy_earth_core::ejc_writer::{decode_e2d, decode_ejc};
use enjoy_earth_core::lan_sync::LanSyncConfig;
use enjoy_earth_core::nav_graph::{build_nav_graph, decode_nav_graph, decode_pois};
use enjoy_earth_core::sector::synthetic::{
    build_aux_sector, build_base_sector, SyntheticArea, SyntheticCity, SyntheticModel,
    SyntheticNode, SyntheticRoad,
};
use enjoy_earth_core::sector::{
    ParsedRoad, ParsedSector, ROAD_FLAG_BRIDGE, ROAD_FLAG_TOLL, ROAD_FLAG_TUNNEL,
};
use enjoy_earth_core::{extract_dataset, DatasetMetadata, ExtractConfig};
use tempfile::TempDir;

fn build_overpass_and_hill_fixture(root: &std::path::Path) {
    let map_dir = root.join("map/europe");
    let def_world = root.join("def/world");
    let def_city = root.join("def/city");
    let locale_ja = root.join("locale/ja_jp");
    fs::create_dir_all(&map_dir).unwrap();
    fs::create_dir_all(&def_world).unwrap();
    fs::create_dir_all(&def_city).unwrap();
    fs::create_dir_all(&locale_ja).unwrap();

    fs::write(
        def_world.join("road_look.sii"),
        r#"SiiNunit
{
road_look : road.hw2 {
    name: "Highway 2 lanes"
    road_size_left: 8.5
    road_size_right: 8.5
    lanes_left[]: traffic_lane.road.motorway
    lanes_left[]: traffic_lane.road.motorway
    lanes_right[]: traffic_lane.road.motorway
    lanes_right[]: traffic_lane.road.motorway
}
road_look : road.bridge1 {
    name: "Bridge viaduct 1 lane"
    road_size_left: 5.0
    road_size_right: 5.0
    lanes_left[]: traffic_lane.road.local
    lanes_right[]: traffic_lane.road.local
}
}
"#,
    )
    .unwrap();

    fs::write(
        def_world.join("model.sii"),
        r#"SiiNunit
{
model_def : model.wh_01 {
    model_desc: "/model/building/warehouse_01.pmd"
}
model_def : model.pine_01 {
    model_desc: "/model/vegetation/pine_tree_01.pmd"
}
}
"#,
    )
    .unwrap();

    fs::write(
        def_city.join("berlin.sui"),
        r#"city_data : city.berlin {
    city_name: "Berlin"
    city_name_localized: "@@berlin@@"
    country: germany
}
"#,
    )
    .unwrap();

    fs::write(
        locale_ja.join("local.sii"),
        "SiiNunit {\nlocalization_db : .localization {\n  key[]: \"berlin\"\n  val[]: \"ベルリン\"\n}\n}\n",
    )
    .unwrap();

    // Sector (0, 0) center is (2000, 2000)
    // 1. Lower road: (1600, 10.0, 2000) -> (2400, 10.0, 2000) along +X (yaw = -PI/2 => fwd = (+1, 0, 0))
    // 2. Upper bridge road crossing over (2000, 22.0, 2000): (2000, 22.0, 1600) -> (2000, 22.0, 2400) along +Z (yaw = PI => fwd = (0, 0, +1))
    // 3. Steep hill road climbing +25m over 500m (+50 permille = +5.0%): (2400, 10.0, 2000) -> (2900, 35.0, 2000)
    // 4. Water polygon near (1500, 1500) + City node ("berlin")
    let nodes_base = vec![
        // Lower road nodes (uid 101 -> 102)
        SyntheticNode {
            uid: 101,
            x: 1600.0,
            y: 10.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 0,
            fw: 501,
        },
        SyntheticNode {
            uid: 102,
            x: 2400.0,
            y: 10.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 501,
            fw: 503,
        },
        // Steep hill end node (uid 103) at +500m X, +25m Y -> +50 permille grade
        SyntheticNode {
            uid: 103,
            x: 2900.0,
            y: 35.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 503,
            fw: 0,
        },
        // Upper bridge road nodes (uid 201 -> 202), crossing (2000, 22.0, 2000)
        SyntheticNode {
            uid: 201,
            x: 2000.0,
            y: 22.0,
            z: 1600.0,
            yaw_rad: std::f32::consts::PI,
            bw: 0,
            fw: 502,
        },
        SyntheticNode {
            uid: 202,
            x: 2000.0,
            y: 22.0,
            z: 2400.0,
            yaw_rad: std::f32::consts::PI,
            bw: 502,
            fw: 0,
        },
        // Water polygon nodes (uids 301..304)
        SyntheticNode {
            uid: 301,
            x: 1200.0,
            y: 6.0,
            z: 1200.0,
            yaw_rad: 0.0,
            bw: 601,
            fw: 0,
        },
        SyntheticNode {
            uid: 302,
            x: 1450.0,
            y: 6.0,
            z: 1200.0,
            yaw_rad: 0.0,
            bw: 601,
            fw: 0,
        },
        SyntheticNode {
            uid: 303,
            x: 1450.0,
            y: 6.0,
            z: 1450.0,
            yaw_rad: 0.0,
            bw: 601,
            fw: 0,
        },
        SyntheticNode {
            uid: 304,
            x: 1200.0,
            y: 6.0,
            z: 1450.0,
            yaw_rad: 0.0,
            bw: 601,
            fw: 0,
        },
        // City item node
        SyntheticNode {
            uid: 401,
            x: 2150.0,
            y: 11.0,
            z: 1850.0,
            yaw_rad: 0.0,
            bw: 701,
            fw: 0,
        },
    ];

    let base_bytes = build_base_sector(
        &[
            SyntheticRoad {
                uid: 501,
                look: "hw2".to_string(),
                start_uid: 101,
                end_uid: 102,
                length: 800.0,
                dlc_guard: 0,
            },
            SyntheticRoad {
                uid: 502,
                look: "bridge1".to_string(),
                start_uid: 201,
                end_uid: 202,
                length: 800.0,
                dlc_guard: 0,
            },
            SyntheticRoad {
                uid: 503,
                look: "hw2".to_string(),
                start_uid: 102,
                end_uid: 103,
                length: 500.62,
                dlc_guard: 0,
            },
        ],
        &[SyntheticArea {
            uid: 601,
            color_idx: 1, // water
            node_uids: vec![301, 302, 303, 304],
        }],
        &[SyntheticCity {
            uid: 701,
            token: "berlin".to_string(),
            node_uid: 401,
        }],
        &nodes_base,
    );

    let nodes_aux = vec![
        SyntheticNode {
            uid: 801,
            x: 1700.0,
            y: 12.0,
            z: 2200.0,
            yaw_rad: 0.25,
            bw: 901,
            fw: 0,
        },
        SyntheticNode {
            uid: 802,
            x: 1800.0,
            y: 14.0,
            z: 2250.0,
            yaw_rad: 0.0,
            bw: 902,
            fw: 0,
        },
        // Terrain elevation nodes near lower road (deliberately slightly higher at 15.0m to test carving!)
        SyntheticNode {
            uid: 803,
            x: 1950.0,
            y: 15.0,
            z: 2005.0,
            yaw_rad: 0.0,
            bw: 903,
            fw: 0,
        },
        SyntheticNode {
            uid: 804,
            x: 2050.0,
            y: 15.0,
            z: 1995.0,
            yaw_rad: 0.0,
            bw: 903,
            fw: 0,
        },
    ];

    let aux_bytes = build_aux_sector(
        &[
            SyntheticModel {
                uid: 901,
                token: "wh_01".to_string(),
                node_uid: 801,
                kmin: [1685.0, 12.0, 2190.0],
                kmax: [1715.0, 24.0, 2210.0],
            },
            SyntheticModel {
                uid: 902,
                token: "pine_01".to_string(),
                node_uid: 802,
                kmin: [1797.0, 14.0, 2247.0],
                kmax: [1803.0, 26.0, 2253.0],
            },
        ],
        &[(903, 803), (903, 804)],
        &nodes_aux,
    );

    fs::write(map_dir.join("sec+0000+0000.base"), base_bytes).unwrap();
    fs::write(map_dir.join("sec+0000+0000.aux"), aux_bytes).unwrap();
    // Corrupt neighbor sector to verify skip-with-warning resilience!
    fs::write(
        map_dir.join("sec+0001+0000.base"),
        b"CORRUPTED_BINARY_SECTOR_TRUNCATED_GARBAGE",
    )
    .unwrap();
}

#[test]
fn overpass_elevation_carved_terrain_nav_grade_and_corrupt_sector_skip() {
    let dir = TempDir::new().unwrap();
    let src_dir = dir.path().join("src");
    let out_dir = dir.path().join("staging");
    build_overpass_and_hill_fixture(&src_dir);

    let summary = extract_dataset(
        &ExtractConfig {
            dataset: "ets2".to_string(),
            source_paths: vec![src_dir.clone()],
            def_dir: None,
            mod_paths: vec![],
            out_dir: out_dir.clone(),
            build_id: Some("1.53.9".to_string()),
            sector_filter: None,
            max_sectors: None,
            dem_blend_weight: 0,
        },
        |_| {},
    )
    .expect("extract_dataset should succeed while skipping corrupted sector");

    assert_eq!(summary.sectors_extracted, 1);
    assert_eq!(summary.sectors_skipped, 1);
    assert!(
        !summary.warnings.is_empty(),
        "corrupted sector must record a warning"
    );

    // 1. Verify EJC1 LOD0 round-trip: overpass preserves 10m vs 22m (>10m separation!)
    let ejc_bytes = fs::read(out_dir.join("chunks/lod0/sec_0_0.ejc")).expect("read lod0 ejc");
    let chunk = decode_ejc(&ejc_bytes).expect("decode EJC1");
    assert_eq!(chunk.lod, 0);
    assert_eq!(chunk.sector_x, 0);
    assert_eq!(chunk.sector_z, 0);
    assert_eq!(chunk.terrain.grid_size, 129);
    assert_eq!(chunk.terrain.heights.len(), 129 * 129);
    assert_eq!(chunk.terrain.biomes.len(), 129 * 129 * 4);

    // Every biome RGBA8 pixel sums to 255
    for px in chunk.terrain.biomes.as_chunks::<4>().0 {
        let sum: u32 = px[0] as u32 + px[1] as u32 + px[2] as u32 + px[3] as u32;
        assert_eq!(sum, 255, "biome weights must sum to 255, got {px:?}");
    }

    // Check road elevations near crossing (2000, 2000)
    let mut lower_y_at_cross: Option<f32> = None;
    let mut upper_y_at_cross: Option<f32> = None;
    for r in &chunk.roads {
        for pt in &r.points {
            let d = ((pt[0] - 2000.0).powi(2) + (pt[2] - 2000.0).powi(2)).sqrt();
            if d < 40.0 {
                if pt[1] < 15.0 {
                    lower_y_at_cross = Some(pt[1]);
                } else if pt[1] > 18.0 {
                    upper_y_at_cross = Some(pt[1]);
                }
            }
        }
    }
    let ly = lower_y_at_cross.expect("lower road sample near (2000,2000)");
    let uy = upper_y_at_cross.expect("upper bridge sample near (2000,2000)");
    assert!((ly - 10.0).abs() < 0.5, "lower road y={ly}");
    assert!((uy - 22.0).abs() < 0.5, "upper bridge y={uy}");
    assert!(
        uy - ly > 10.0,
        "overpass vertical separation must exceed 10m (got {})",
        uy - ly
    );

    // Check carved 129x129 terrain stays below lower road surface (10.0m) along lower road!
    // Center cell (ix=64, iz=64) is exact world (2000.0, 2000.0)
    for ix in 52..=76 {
        let h = chunk.terrain.heights[64 * 129 + ix];
        assert!(
            h <= 9.85,
            "terrain at lower road cell ix={ix} must be carved below 10.0m, got {h}"
        );
    }

    // 2. Verify E2D1 round-trip decode contains road polylines, polygons, and labels
    let e2d_bytes = fs::read(out_dir.join("chunks2d/z4/0_0.e2d")).expect("read z4 e2d");
    let tile = decode_e2d(&e2d_bytes).expect("decode E2D1");
    assert_eq!(tile.zoom, 4);
    assert!(!tile.roads.is_empty(), "E2D1 must contain roads");
    assert!(!tile.polys.is_empty(), "E2D1 must contain polygons");
    assert!(!tile.labels.is_empty(), "E2D1 must contain labels");

    // 3. Verify ENG1 (nav-graph.bin) overpass vertical separation + steep hill +50 permille grade!
    let nav_bytes = fs::read(out_dir.join("nav/nav-graph.bin")).expect("read nav-graph.bin");
    let graph = decode_nav_graph(&nav_bytes).expect("decode ENG1");
    assert!(graph.nodes.len() >= 5);
    assert!(graph.edges.len() >= 3);

    // Ensure upper bridge endpoints (y~22m) are NOT connected to lower road nodes (y~10m)
    for e in &graph.edges {
        let a = &graph.nodes[e.from_node as usize];
        let b = &graph.nodes[e.to_node as usize];
        let is_a_upper = (a.y_alt - 22.0).abs() < 1.5;
        let is_b_upper = (b.y_alt - 22.0).abs() < 1.5;
        if is_a_upper != is_b_upper {
            // Check that no edge directly links upper bridge to lower road at the crossing
            let a_near_cross = (a.x - 2000.0).abs() < 450.0 && (a.z - 2000.0).abs() < 450.0;
            let b_near_cross = (b.x - 2000.0).abs() < 450.0 && (b.z - 2000.0).abs() < 450.0;
            assert!(
                !(a_near_cross && b_near_cross && (a.y_alt - b.y_alt).abs() > 8.0 && (a.x - 2900.0).abs() > 50.0 && (b.x - 2900.0).abs() > 50.0),
                "overpass upper and lower levels must not merge into false intersection: edge {:?} -> {:?}",
                a, b
            );
        }
    }

    // Find the uphill edge climbing from y=10m to y=35m over 500m.
    // With zero-pitch endpoints, the cubic Hermite S-curve has net +25.0m (+250 dm, avg +50‰)
    // and analytical peak grade 1.5 * 50‰ = +75‰ at midpoint t=0.5.
    let uphill_edge = graph
        .edges
        .iter()
        .find(|e| e.net_elev_dm > 200 && e.length_m > 450.0)
        .expect("must contain steep uphill edge");
    assert_eq!(uphill_edge.net_elev_dm, 250);
    assert!(
        (uphill_edge.max_grade_permille - 75).abs() <= 3,
        "expected ~75 permille Hermite peak grade, got {}",
        uphill_edge.max_grade_permille
    );
    assert!(
        uphill_edge.elev_samples_dm.len() >= 2,
        "uphill edge must include elevation profile samples"
    );

    // 4. Verify EPO1 (pois.bin)
    let poi_bytes = fs::read(out_dir.join("nav/pois.bin")).expect("read pois.bin");
    let pois = decode_pois(&poi_bytes).expect("decode EPO1");
    assert!(
        pois.iter()
            .any(|p| p.name_en == "Berlin" && p.name_ja == "ベルリン"),
        "expected Berlin POI with EN+JA names, got {pois:?}"
    );
}

#[test]
fn dlc_guard_byte_at_offset_53_is_not_misread_as_bridge_tunnel_or_toll() {
    let dir = TempDir::new().unwrap();
    let src_dir = dir.path().join("src");
    let map_dir = src_dir.join("map/europe");
    let def_world = src_dir.join("def/world");
    fs::create_dir_all(&map_dir).unwrap();
    fs::create_dir_all(&def_world).unwrap();

    fs::write(
        def_world.join("road_look.sii"),
        r#"SiiNunit
{
road_look : road.hw2 {
    name: "Highway 2 lanes"
    road_size_left: 8.5
    road_size_right: 8.5
    lanes_left[]: traffic_lane.road.motorway
    lanes_right[]: traffic_lane.road.motorway
}
}
"#,
    )
    .unwrap();

    // Two ordinary highway segments carrying authentic ETS2 DlcGuard values at byte 53:
    //   0x0F (West Balkans — would falsely set BRIDGE|TUNNEL if byte 53 were read as road flags!)
    //   0x10 (Baltic Sea   — would falsely set TOLL if byte 53 were read as road flags!)
    let nodes_base = vec![
        SyntheticNode {
            uid: 101,
            x: 1600.0,
            y: 10.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 0,
            fw: 501,
        },
        SyntheticNode {
            uid: 102,
            x: 2400.0,
            y: 10.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 501,
            fw: 502,
        },
        SyntheticNode {
            uid: 103,
            x: 3000.0,
            y: 10.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 502,
            fw: 0,
        },
    ];
    let base_bytes = build_base_sector(
        &[
            SyntheticRoad {
                uid: 501,
                look: "hw2".into(),
                start_uid: 101,
                end_uid: 102,
                length: 800.0,
                dlc_guard: 0x0F, // West Balkans DlcGuard at offset 53
            },
            SyntheticRoad {
                uid: 502,
                look: "hw2".into(),
                start_uid: 102,
                end_uid: 103,
                length: 600.0,
                dlc_guard: 0x10, // Baltic Sea DlcGuard at offset 53
            },
        ],
        &[],
        &[],
        &nodes_base,
    );

    // Terrain nodes at y=16m right along the West Balkans road to verify terrain IS carved below 10.0m!
    let nodes_aux = vec![
        SyntheticNode {
            uid: 801,
            x: 1950.0,
            y: 16.0,
            z: 2000.0,
            yaw_rad: 0.0,
            bw: 901,
            fw: 0,
        },
        SyntheticNode {
            uid: 802,
            x: 2050.0,
            y: 16.0,
            z: 2000.0,
            yaw_rad: 0.0,
            bw: 901,
            fw: 0,
        },
    ];
    let aux_bytes = build_aux_sector(&[], &[(901, 801), (901, 802)], &nodes_aux);

    fs::write(map_dir.join("sec+0000+0000.base"), base_bytes).unwrap();
    fs::write(map_dir.join("sec+0000+0000.aux"), aux_bytes).unwrap();

    let out_dir = dir.path().join("out");
    extract_dataset(
        &ExtractConfig {
            dataset: "ets2".into(),
            source_paths: vec![src_dir],
            def_dir: None,
            mod_paths: vec![],
            out_dir: out_dir.clone(),
            build_id: Some("1.53.dlc".into()),
            sector_filter: None,
            max_sectors: None,
            dem_blend_weight: 0,
        },
        |_| {},
    )
    .expect("extract");

    let chunk = decode_ejc(&fs::read(out_dir.join("chunks/lod0/sec_0_0.ejc")).unwrap()).unwrap();
    assert_eq!(chunk.roads.len(), 2);
    for r in &chunk.roads {
        assert_eq!(
            r.flags & (ROAD_FLAG_BRIDGE | ROAD_FLAG_TUNNEL | ROAD_FLAG_TOLL),
            0,
            "DlcGuard at offset 53 must NOT set BRIDGE/TUNNEL/TOLL flags, got {:#04x}",
            r.flags
        );
    }

    // Center cell (ix=64, iz=64) = (2000, 2000) MUST be carved below 10.0m!
    let h_center = chunk.terrain.heights[64 * 129 + 64];
    assert!(
        h_center <= 9.85,
        "terrain under West Balkans road must be carved below 10.0m, got {h_center}"
    );
}

#[test]
fn malformed_and_oom_binary_payloads_return_err_without_panic() {
    // 1. ENG1 truncated right at edge[0] offset base+17 (previously panicked indexing bytes[base+17]!)
    let mut eng_trunc = vec![0u8; 32 + 4 + 4 + 17];
    eng_trunc[0..4].copy_from_slice(b"ENG1");
    eng_trunc[4..6].copy_from_slice(&1u16.to_le_bytes());
    eng_trunc[8..12].copy_from_slice(&0u32.to_le_bytes()); // node_count = 0
    eng_trunc[12..16].copy_from_slice(&1u32.to_le_bytes()); // edge_count = 1
    eng_trunc[16..20].copy_from_slice(&32u32.to_le_bytes()); // off_nodes
    eng_trunc[20..24].copy_from_slice(&40u32.to_le_bytes()); // off_edges (only 17 bytes remain!)
    eng_trunc[24..28].copy_from_slice(&32u32.to_le_bytes()); // off_elev (count=0)
    eng_trunc[28..32].copy_from_slice(&36u32.to_le_bytes()); // off_strings (len=0)
    assert!(
        decode_nav_graph(&eng_trunc).is_err(),
        "truncated ENG1 edge must return Err without panic"
    );

    // 2. ENG1 with u32::MAX node_count / edge_count (must NOT OOM or overflow!)
    let mut eng_oom = vec![0u8; 40];
    eng_oom[0..4].copy_from_slice(b"ENG1");
    eng_oom[4..6].copy_from_slice(&1u16.to_le_bytes());
    eng_oom[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    eng_oom[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    eng_oom[16..20].copy_from_slice(&32u32.to_le_bytes());
    eng_oom[20..24].copy_from_slice(&32u32.to_le_bytes());
    eng_oom[24..28].copy_from_slice(&32u32.to_le_bytes());
    eng_oom[28..32].copy_from_slice(&36u32.to_le_bytes());
    assert!(decode_nav_graph(&eng_oom).is_err());

    // 3. EPO1 with u32::MAX poi_count and overflowing off_strings
    let mut epo_oom = vec![0u8; 32];
    epo_oom[0..4].copy_from_slice(b"EPO1");
    epo_oom[4..6].copy_from_slice(&1u16.to_le_bytes());
    epo_oom[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    epo_oom[12..16].copy_from_slice(&24u32.to_le_bytes());
    epo_oom[16..20].copy_from_slice(&24u32.to_le_bytes());
    assert!(decode_pois(&epo_oom).is_err());

    // 4. EJC1 with grid_size = 65535 (previously attempted ~17 GB allocation!)
    let mut ejc_oom = vec![0u8; 80];
    ejc_oom[0..4].copy_from_slice(b"EJC1");
    ejc_oom[4..6].copy_from_slice(&1u16.to_le_bytes());
    ejc_oom[36..40].copy_from_slice(&64u32.to_le_bytes()); // off_terrain
    ejc_oom[40..44].copy_from_slice(&68u32.to_le_bytes()); // off_roads
    ejc_oom[44..48].copy_from_slice(&68u32.to_le_bytes());
    ejc_oom[48..52].copy_from_slice(&68u32.to_le_bytes());
    ejc_oom[52..56].copy_from_slice(&68u32.to_le_bytes());
    ejc_oom[56..60].copy_from_slice(&68u32.to_le_bytes());
    ejc_oom[64..66].copy_from_slice(&65535u16.to_le_bytes()); // huge grid_size
    assert!(decode_ejc(&ejc_oom).is_err());

    // 5. E2D1 with road_count = u32::MAX
    let mut e2d_oom = vec![0u8; 56];
    e2d_oom[0..4].copy_from_slice(b"E2D1");
    e2d_oom[4..6].copy_from_slice(&1u16.to_le_bytes());
    e2d_oom[28..32].copy_from_slice(&40u32.to_le_bytes()); // off_roads
    e2d_oom[32..36].copy_from_slice(&44u32.to_le_bytes());
    e2d_oom[36..40].copy_from_slice(&48u32.to_le_bytes());
    e2d_oom[40..44].copy_from_slice(&u32::MAX.to_le_bytes()); // road_count
    assert!(decode_e2d(&e2d_oom).is_err());
}

#[test]
fn nav_graph_merges_across_y_bucket_boundary_while_separating_overpasses() {
    // Bucket size in Y is 2.5m, so boundary lies at y = 1.25m:
    //   y = 1.24m -> round(1.24 / 2.5) = 0
    //   y = 1.26m -> round(1.26 / 2.5) = 1
    // Two roads sharing an endpoint across y = 1.24m and y = 1.26m (|dy| = 0.02m) with different UIDs
    // MUST merge into ONE shared junction node, while an overpass at y = 12.0m stays separate!
    let sec = ParsedSector {
        sx: 0,
        sz: 0,
        roads: vec![
            ParsedRoad {
                uid: 1,
                start_uid: 10,
                end_uid: 11,
                look_token: "hw2".into(),
                road_class: 0,
                lanes_fwd: 2,
                lanes_bwd: 2,
                flags: 0,
                width_m: 15.0,
                speed_limit_kph: 90,
                points: vec![[100.0, 1.24, 100.0], [200.0, 1.24, 100.0]],
            },
            ParsedRoad {
                uid: 2,
                start_uid: 21, // distinct UID at same XZ, y=1.26m across Y bucket boundary!
                end_uid: 22,
                look_token: "hw2".into(),
                road_class: 0,
                lanes_fwd: 2,
                lanes_bwd: 2,
                flags: 0,
                width_m: 15.0,
                speed_limit_kph: 90,
                points: vec![[200.0, 1.26, 100.0], [300.0, 1.26, 100.0]],
            },
            ParsedRoad {
                uid: 3,
                start_uid: 31, // overpass directly above (200, 100) at y=12.0m
                end_uid: 32,
                look_token: "bridge1".into(),
                road_class: 1,
                lanes_fwd: 1,
                lanes_bwd: 1,
                flags: ROAD_FLAG_BRIDGE,
                width_m: 10.0,
                speed_limit_kph: 80,
                points: vec![[200.0, 12.0, 100.0], [200.0, 12.0, 200.0]],
            },
        ],
        ..Default::default()
    };

    let graph = build_nav_graph(&[sec], 0);
    // Expected 5 distinct nodes: (100,1.24,100), merged (200,1.24/1.26,100), (300,1.26,100),
    // plus separate overpass nodes (200,12,100) and (200,12,200).
    assert_eq!(
        graph.nodes.len(),
        5,
        "nodes at y=1.24m and y=1.26m must merge across Y-bucket boundary (got {} nodes: {:?})",
        graph.nodes.len(),
        graph.nodes
    );
}

#[test]
fn lan_sync_config_debug_redacts_grant_token_and_dataset_uses_canonical_projection() {
    let secret_tok = "eyJzdWIiOiJmb3VuZGVyIn0.deadbeefcafebabe0123456789";
    let cfg = LanSyncConfig {
        staging_dir: std::path::PathBuf::from("/tmp/stg"),
        dataset: "ets2".into(),
        build_id: "1.53.1".into(),
        lan_url: "http://10.0.0.2:8787".into(),
        grant_token: secret_tok.into(),
        concurrency: 4,
    };
    let dbg = format!("{cfg:?}");
    assert!(
        !dbg.contains(secret_tok),
        "Debug output leaked grant_token: {dbg}"
    );
    assert!(
        dbg.contains("[REDACTED]"),
        "Debug output should show [REDACTED], got: {dbg}"
    );

    // Check canonical dataset.json projection names ("ets2_lcc", "ats_lcc", "japan_lcc")
    let dir = TempDir::new().unwrap();
    let src_dir = dir.path().join("src");
    build_overpass_and_hill_fixture(&src_dir);
    let out_dir = dir.path().join("out");
    extract_dataset(
        &ExtractConfig {
            dataset: "ets2".into(),
            source_paths: vec![src_dir],
            def_dir: None,
            mod_paths: vec![],
            out_dir: out_dir.clone(),
            build_id: Some("1.53.proj".into()),
            sector_filter: None,
            max_sectors: None,
            dem_blend_weight: 0,
        },
        |_| {},
    )
    .expect("extract");

    let meta: DatasetMetadata =
        serde_json::from_slice(&fs::read(out_dir.join("dataset.json")).unwrap()).unwrap();
    assert_eq!(meta.projection, "ets2_lcc");
}
