use std::fs;
use std::path::Path;

use enjoy_earth_core::hashfs::{
    open_archive, write_synthetic_hashfs_v1, write_synthetic_hashfs_v2, write_synthetic_zip,
    CompressionKind, VirtualFs,
};
use enjoy_earth_core::lan_sync::{export_local_dir, sync_to_lan_ingest, LanSyncConfig};
use enjoy_earth_core::pmg_bbox::{build_synthetic_pmg, read_pmg_bbox, PmgError};
use enjoy_earth_core::sector::synthetic::{
    build_aux_sector, build_base_sector, SyntheticCity, SyntheticModel, SyntheticNode,
    SyntheticRoad,
};
use enjoy_earth_core::{extract_dataset, verify_manifest, BuildManifest, ExtractConfig};
use tempfile::TempDir;

#[test]
fn reads_synthetic_hashfs_v1_uncompressed_compressed_and_dirs() {
    let dir = TempDir::new().unwrap();
    let scs_path = dir.path().join("test_v1.scs");

    let hello = b"SiiNunit\n{\n  city_data : city.berlin { city_name: \"Berlin\" }\n}\n";
    let repeated = b"road_look : road.hw2 { road_size_left: 7.5 road_size_right: 7.5 }\n".repeat(40);

    let archive_bytes = write_synthetic_hashfs_v1(&[
        ("def/city/berlin.sui", hello, false),
        ("def/world/road_look.sii", &repeated, true),
    ])
    .expect("build synthetic HashFS v1");
    fs::write(&scs_path, archive_bytes).unwrap();

    let arc = open_archive(&scs_path).expect("open HashFS v1");
    assert_eq!(arc.read_file("def/city/berlin.sui").unwrap(), hello);
    assert_eq!(arc.read_file("def/world/road_look.sii").unwrap(), repeated);

    let root_entries = arc.list_dir("").expect("list root dir");
    assert!(root_entries.iter().any(|e| e.name == "def" && e.is_dir));

    let city_entries = arc.list_dir("def/city").expect("list def/city");
    assert!(city_entries
        .iter()
        .any(|e| e.name == "berlin.sui" && !e.is_dir));
}

#[test]
fn reads_synthetic_hashfs_v2_zlib_and_zstd_and_dirs() {
    let dir = TempDir::new().unwrap();

    let payload_a = b"SiiNunit { city_data : city.tokyo { city_name: \"Tokyo\" } }".repeat(8);
    let payload_b = b"binary-sector-placeholder-payload-0123456789".repeat(16);
    let payload_c = b"raw-uncompressed-entry";

    // Zlib table + mixed entries
    let v2_zlib_path = dir.path().join("v2_zlib.scs");
    let v2_zlib_bytes = write_synthetic_hashfs_v2(
        &[
            ("def/city/tokyo.sui", &payload_a, CompressionKind::Zlib),
            (
                "map/europe/sec+0000+0000.base",
                &payload_b,
                CompressionKind::Zstd,
            ),
            ("locale/ja_jp/local.sii", payload_c, CompressionKind::None),
        ],
        CompressionKind::Zlib,
    )
    .expect("build HashFS v2 zlib");
    fs::write(&v2_zlib_path, v2_zlib_bytes).unwrap();

    let arc = open_archive(&v2_zlib_path).expect("open HashFS v2 zlib");
    assert_eq!(arc.read_file("def/city/tokyo.sui").unwrap(), payload_a);
    assert_eq!(
        arc.read_file("map/europe/sec+0000+0000.base").unwrap(),
        payload_b
    );
    assert_eq!(arc.read_file("locale/ja_jp/local.sii").unwrap(), payload_c);

    let map_dir = arc.list_dir("map/europe").expect("list map/europe");
    assert!(map_dir
        .iter()
        .any(|e| e.name == "sec+0000+0000.base" && !e.is_dir));

    // Zstd table
    let v2_zstd_path = dir.path().join("v2_zstd.scs");
    let v2_zstd_bytes = write_synthetic_hashfs_v2(
        &[("def/city/tokyo.sui", &payload_a, CompressionKind::Zstd)],
        CompressionKind::Zstd,
    )
    .expect("build HashFS v2 zstd");
    fs::write(&v2_zstd_path, v2_zstd_bytes).unwrap();

    let arc2 = open_archive(&v2_zstd_path).expect("open HashFS v2 zstd");
    assert_eq!(arc2.read_file("def/city/tokyo.sui").unwrap(), payload_a);
}

#[test]
fn reads_synthetic_zip_mod_scs_and_vfs_layering() {
    let dir = TempDir::new().unwrap();
    let base_path = dir.path().join("base.scs");
    let mod_path = dir.path().join("sakurajimap_mod.scs");

    let base_bytes = write_synthetic_hashfs_v1(&[
        ("def/city/osaka.sui", b"base-osaka", false),
        ("def/city/kyoto.sui", b"base-kyoto", false),
    ])
    .unwrap();
    fs::write(&base_path, base_bytes).unwrap();

    let zip_bytes = write_synthetic_zip(&[
        ("def/city/osaka.sui", b"mod-osaka-override"),
        ("def/city/sapporo.sui", b"mod-sapporo"),
    ])
    .unwrap();
    fs::write(&mod_path, zip_bytes).unwrap();

    let mut vfs = VirtualFs::new();
    vfs.mount_path(&base_path).unwrap();
    vfs.mount_path(&mod_path).unwrap();

    assert_eq!(
        vfs.read_file("def/city/osaka.sui").unwrap(),
        b"mod-osaka-override"
    );
    assert_eq!(vfs.read_file("def/city/kyoto.sui").unwrap(), b"base-kyoto");
    assert_eq!(
        vfs.read_file("def/city/sapporo.sui").unwrap(),
        b"mod-sapporo"
    );

    let cities = vfs.list_dir("def/city").unwrap();
    let names: Vec<_> = cities.iter().map(|e| e.name.as_str()).collect();
    assert!(names.contains(&"osaka.sui"));
    assert!(names.contains(&"kyoto.sui"));
    assert!(names.contains(&"sapporo.sui"));
}

#[test]
fn malformed_and_truncated_archives_return_err_without_panic() {
    let dir = TempDir::new().unwrap();

    let cases: &[(&str, &[u8])] = &[
        ("empty.scs", b""),
        ("short_magic.scs", b"SCS#\x01\x00"),
        ("bad_magic.scs", b"NOPE123456789012345678901234567890"),
        (
            "v1_huge_count.scs",
            b"SCS#\x01\x00\x00\x00CITY\xff\xff\xff\x7f\x20\x00\x00\x00",
        ),
        (
            "v2_truncated_tables.scs",
            &[
                b'S', b'C', b'S', b'#', 2, 0, 0, 0, b'C', b'I', b'T', b'Y', 5, 0, 0, 0, 100, 0, 0,
                0, 25, 0, 0, 0, 100, 0, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0, 200, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0,
            ],
        ),
        ("corrupt_zip.scs", b"PK\x03\x04\x14\x00corruptedzippayload"),
    ];

    for (name, bytes) in cases {
        let p = dir.path().join(name);
        fs::write(&p, bytes).unwrap();
        let res = open_archive(&p);
        assert!(res.is_err(), "expected Err for malformed archive {name}");
    }
}

fn collect_all_files_recursively(root: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(root).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            collect_all_files_recursively(&p, out);
        } else {
            out.push(p);
        }
    }
}

#[test]
fn pmg_bbox_reads_only_header_dimensions_and_pipeline_emits_zero_dds_or_pmg_vertices() {
    let vertex_marker = b"FAKE_PMG_VERTEX_BLOB_DO_NOT_EMIT_9988776655";
    let dds_marker = b"DDS |\x00\x00\x00FAKE_TEXTURE_DATA_DO_NOT_EMIT_11223344";

    // Test PMG v0x14 and v0x15
    for ver in [0x14u8, 0x15u8] {
        let pmg = build_synthetic_pmg(ver, [-12.5, 0.0, -7.25], [12.5, 14.0, 7.25], vertex_marker);
        let bbox = read_pmg_bbox(&pmg).expect("read pmg bbox");
        assert!((bbox.width - 25.0).abs() < 1e-3, "width={}", bbox.width);
        assert!((bbox.height - 14.0).abs() < 1e-3, "height={}", bbox.height);
        assert!((bbox.depth - 14.5).abs() < 1e-3, "depth={}", bbox.depth);
    }

    assert_eq!(read_pmg_bbox(b"too_short").unwrap_err(), PmgError::TooShort);

    // Build a full synthetic SCS archive containing a valid sector, a .pmg model with vertex marker,
    // and a .dds texture with DDS magic, then run full extraction and verify ZERO copyright leakage!
    let dir = TempDir::new().unwrap();
    let scs_path = dir.path().join("copyright_check.scs");
    let out_dir = dir.path().join("out");

    let nodes_base = vec![
        SyntheticNode {
            uid: 1001,
            x: 1800.0,
            y: 12.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 0,
            fw: 5001,
        },
        SyntheticNode {
            uid: 1002,
            x: 2200.0,
            y: 12.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 5001,
            fw: 0,
        },
        SyntheticNode {
            uid: 1003,
            x: 2000.0,
            y: 12.0,
            z: 1950.0,
            yaw_rad: 0.0,
            bw: 5002,
            fw: 0,
        },
    ];
    let base_bytes = build_base_sector(
        &[SyntheticRoad {
            uid: 5001,
            look: "hw2".to_string(),
            start_uid: 1001,
            end_uid: 1002,
            length: 400.0,
            dlc_guard: 0,
        }],
        &[],
        &[SyntheticCity {
            uid: 5002,
            token: "berlin".to_string(),
            node_uid: 1003,
        }],
        &nodes_base,
    );

    let nodes_aux = vec![SyntheticNode {
        uid: 2001,
        x: 2050.0,
        y: 12.0,
        z: 2120.0,
        yaw_rad: 0.0,
        bw: 6001,
        fw: 0,
    }];
    let aux_bytes = build_aux_sector(
        &[SyntheticModel {
            uid: 6001,
            token: "wh_01".to_string(),
            node_uid: 2001,
            kmin: [2038.0, 12.0, 2112.0],
            kmax: [2062.0, 26.0, 2128.0],
        }],
        &[],
        &nodes_aux,
    );

    let model_sii = br#"SiiNunit
{
model_def : model.wh_01 {
    model_desc: "/model/building/warehouse_01.pmd"
}
}
"#;
    let pmg_bytes = build_synthetic_pmg(
        0x15,
        [-12.0, 0.0, -8.0],
        [12.0, 14.0, 8.0],
        vertex_marker,
    );
    let city_sii = br#"city_data : city.berlin {
    city_name: "Berlin"
    city_name_localized: "@@berlin@@"
    country: germany
}
"#;
    let locale_sii = "SiiNunit {\nlocalization_db : .localization {\n  key[]: \"berlin\"\n  val[]: \"ベルリン\"\n}\n}\n".as_bytes();

    let archive_bytes = write_synthetic_hashfs_v2(
        &[
            (
                "map/europe/sec+0000+0000.base",
                &base_bytes,
                CompressionKind::Zlib,
            ),
            (
                "map/europe/sec+0000+0000.aux",
                &aux_bytes,
                CompressionKind::Zlib,
            ),
            (
                "def/world/model.sii",
                model_sii,
                CompressionKind::Zlib,
            ),
            (
                "def/city/berlin.sui",
                city_sii,
                CompressionKind::Zlib,
            ),
            (
                "locale/ja_jp/local.sii",
                locale_sii,
                CompressionKind::Zlib,
            ),
            (
                "model/building/warehouse_01.pmg",
                &pmg_bytes,
                CompressionKind::None,
            ),
            (
                "material/road/asphalt.dds",
                dds_marker,
                CompressionKind::None,
            ),
        ],
        CompressionKind::Zlib,
    )
    .unwrap();
    fs::write(&scs_path, archive_bytes).unwrap();

    let summary = extract_dataset(
        &ExtractConfig {
            dataset: "ets2".to_string(),
            source_paths: vec![scs_path],
            def_dir: None,
            mod_paths: vec![],
            out_dir: out_dir.clone(),
            build_id: Some("1.53.test".to_string()),
            sector_filter: None,
            max_sectors: None,
            dem_blend_weight: 0,
        },
        |_| {},
    )
    .expect("extract_dataset");

    assert_eq!(summary.sectors_extracted, 1);
    verify_manifest(&out_dir).expect("verify_manifest");

    let mut all_files = Vec::new();
    collect_all_files_recursively(&out_dir, &mut all_files);
    assert!(!all_files.is_empty());

    for f in all_files {
        let name = f.to_string_lossy().to_lowercase();
        assert!(!name.ends_with(".dds"), "forbidden .dds emitted: {name}");
        assert!(!name.ends_with(".pmg"), "forbidden .pmg emitted: {name}");
        let raw = fs::read(&f).unwrap();
        assert!(
            !raw.windows(4).any(|w| w == b"DDS "),
            "DDS magic header leaked into output file {name}"
        );
        assert!(
            !raw.windows(vertex_marker.len())
                .any(|w| w == vertex_marker),
            "raw PMG vertex bytes leaked into output file {name}"
        );
    }
}

#[test]
fn pmg_bbox_rejects_nan_inf_overflow_bad_magic_and_bad_version() {
    let nan_pmg = build_synthetic_pmg(0x15, [f32::NAN, 0.0, 0.0], [10.0, 10.0, 10.0], b"");
    assert_eq!(read_pmg_bbox(&nan_pmg).unwrap_err(), PmgError::InvalidBounds);

    let inf_pmg = build_synthetic_pmg(0x15, [0.0, 0.0, 0.0], [f32::INFINITY, 10.0, 10.0], b"");
    assert_eq!(read_pmg_bbox(&inf_pmg).unwrap_err(), PmgError::InvalidBounds);

    // Subtraction overflow: (2e38 - (-2e38)) == inf in f32!
    let overflow_pmg =
        build_synthetic_pmg(0x15, [-2.0e38, 0.0, 0.0], [2.0e38, 10.0, 10.0], b"");
    assert_eq!(
        read_pmg_bbox(&overflow_pmg).unwrap_err(),
        PmgError::InvalidBounds
    );

    // Implausibly giant bounding box (> 10,000m) must be rejected instead of clamped
    let giant_pmg = build_synthetic_pmg(0x15, [0.0, 0.0, 0.0], [50_000.0, 10.0, 10.0], b"");
    assert_eq!(
        read_pmg_bbox(&giant_pmg).unwrap_err(),
        PmgError::InvalidBounds
    );

    // Bad magic
    let mut bad_magic = build_synthetic_pmg(0x15, [0.0, 0.0, 0.0], [10.0, 10.0, 10.0], b"");
    bad_magic[1..4].copy_from_slice(b"BAD");
    assert_eq!(read_pmg_bbox(&bad_magic).unwrap_err(), PmgError::BadMagic);

    // Unsupported version
    let bad_ver = build_synthetic_pmg(0x12, [0.0, 0.0, 0.0], [10.0, 10.0, 10.0], b"");
    assert_eq!(
        read_pmg_bbox(&bad_ver).unwrap_err(),
        PmgError::UnsupportedVersion(0x12)
    );
}

#[test]
fn non_ascii_ten_byte_sector_filename_does_not_panic() {
    let dir = TempDir::new().unwrap();
    let src_dir = dir.path().join("src");
    let map_dir = src_dir.join("map/europe");
    fs::create_dir_all(&map_dir).unwrap();

    // Stem "テストa" is exactly 10 UTF-8 bytes (3+3+3+1) — naive &stem[0..5] panics!
    fs::write(map_dir.join("secテストa.base"), b"not a valid sector").unwrap();

    // Also place one valid sector so extraction succeeds cleanly
    let nodes = vec![
        SyntheticNode {
            uid: 1,
            x: 1900.0,
            y: 10.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 0,
            fw: 10,
        },
        SyntheticNode {
            uid: 2,
            x: 2100.0,
            y: 10.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 10,
            fw: 0,
        },
    ];
    let base_bytes = build_base_sector(
        &[SyntheticRoad {
            uid: 10,
            look: "hw2".into(),
            start_uid: 1,
            end_uid: 2,
            length: 200.0,
            dlc_guard: 0,
        }],
        &[],
        &[],
        &nodes,
    );
    fs::write(map_dir.join("sec+0000+0000.base"), base_bytes).unwrap();

    let out_dir = dir.path().join("out");
    let summary = extract_dataset(
        &ExtractConfig {
            dataset: "ets2".into(),
            source_paths: vec![src_dir],
            def_dir: None,
            mod_paths: vec![],
            out_dir,
            build_id: Some("1.53.test".into()),
            sector_filter: None,
            max_sectors: None,
            dem_blend_weight: 0,
        },
        |_| {},
    )
    .expect("extraction should ignore non-ASCII sector filename without panicking");
    assert_eq!(summary.sectors_extracted, 1);
}

#[test]
fn verify_sync_and_export_reject_traversal_hidden_symlinks_stray_dds_and_nested_dest() {
    let dir = TempDir::new().unwrap();
    let src_dir = dir.path().join("src");
    let map_dir = src_dir.join("map/europe");
    fs::create_dir_all(&map_dir).unwrap();

    let nodes = vec![
        SyntheticNode {
            uid: 1,
            x: 1900.0,
            y: 10.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 0,
            fw: 10,
        },
        SyntheticNode {
            uid: 2,
            x: 2100.0,
            y: 10.0,
            z: 2000.0,
            yaw_rad: -std::f32::consts::FRAC_PI_2,
            bw: 10,
            fw: 0,
        },
    ];
    let base_bytes = build_base_sector(
        &[SyntheticRoad {
            uid: 10,
            look: "hw2".into(),
            start_uid: 1,
            end_uid: 2,
            length: 200.0,
            dlc_guard: 0,
        }],
        &[],
        &[],
        &nodes,
    );
    fs::write(map_dir.join("sec+0000+0000.base"), base_bytes).unwrap();

    let staging = dir.path().join("staging");
    extract_dataset(
        &ExtractConfig {
            dataset: "ets2".into(),
            source_paths: vec![src_dir],
            def_dir: None,
            mod_paths: vec![],
            out_dir: staging.clone(),
            build_id: Some("1.53.sec".into()),
            sector_filter: None,
            max_sectors: None,
            dem_blend_weight: 0,
        },
        |_| {},
    )
    .expect("extract");

    // 1. Nested export destination inside staging must be rejected (prevents infinite recursion)
    let nested_dest = staging.join("sub_export");
    assert!(
        export_local_dir(&staging, &nested_dest).is_err(),
        "export_local_dir must reject dest_dir inside staging_dir"
    );
    assert!(
        export_local_dir(&staging, &staging).is_err(),
        "export_local_dir must reject dest_dir == staging_dir"
    );

    // 2. Stray .dds dropped in staging must fail BOTH verify_manifest and export_local_dir
    let stray_dds = staging.join("stray.dds");
    fs::write(&stray_dds, b"DDS stray texture").unwrap();
    assert!(verify_manifest(&staging).is_err());
    assert!(export_local_dir(&staging, &dir.path().join("exp_dds")).is_err());
    fs::remove_file(&stray_dds).unwrap();

    // 3. Symlink dropped in staging must fail verify_manifest and export_local_dir
    #[cfg(unix)]
    {
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, b"secret").unwrap();
        let link = staging.join("nav/evil_link.json");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert!(
            verify_manifest(&staging).is_err(),
            "verify_manifest must reject symlinks"
        );
        assert!(
            export_local_dir(&staging, &dir.path().join("exp_sym")).is_err(),
            "export_local_dir must reject symlinks"
        );
        // Also verify sync_to_lan_ingest rejects symlinks referenced by build-manifest.json before network
        let saved_manifest = fs::read(staging.join("build-manifest.json")).unwrap();
        let mut sym_manifest: BuildManifest = serde_json::from_slice(&saved_manifest).unwrap();
        sym_manifest.files[0].path = "nav/evil_link.json".to_string();
        fs::write(
            staging.join("build-manifest.json"),
            serde_json::to_vec_pretty(&sym_manifest).unwrap(),
        )
        .unwrap();
        let sym_sync_err = sync_to_lan_ingest(
            &LanSyncConfig {
                staging_dir: staging.clone(),
                dataset: "ets2".into(),
                build_id: "1.53.sec".into(),
                lan_url: "http://127.0.0.1:1".into(),
                grant_token: "super-secret-grant-token".into(),
                concurrency: 1,
            },
            |_| {},
        )
        .expect_err("sync_to_lan_ingest must reject symlinks")
        .to_string();
        assert!(
            sym_sync_err.contains("symlink"),
            "expected symlink rejection before network, got: {sym_sync_err}"
        );
        fs::write(staging.join("build-manifest.json"), saved_manifest).unwrap();
        fs::remove_file(&link).unwrap();
    }

    // 4. Tampered build-manifest.json with traversal / .hidden / reserved prefix must fail BOTH verify_manifest and sync_to_lan_ingest BEFORE network call
    let orig_manifest_raw = fs::read(staging.join("build-manifest.json")).unwrap();
    for bad_path in ["../escape.txt", ".hidden", "chunks/.dotfile", "objects", "tmp"] {
        let mut m: BuildManifest = serde_json::from_slice(&orig_manifest_raw).unwrap();
        m.files[0].path = bad_path.to_string();
        fs::write(
            staging.join("build-manifest.json"),
            serde_json::to_vec_pretty(&m).unwrap(),
        )
        .unwrap();

        assert!(
            verify_manifest(&staging).is_err(),
            "verify_manifest must reject bad path {bad_path}"
        );

        let sync_res = sync_to_lan_ingest(
            &LanSyncConfig {
                staging_dir: staging.clone(),
                dataset: "ets2".into(),
                build_id: "1.53.sec".into(),
                lan_url: "http://127.0.0.1:1".into(), // unreachable port; validation must fail BEFORE network
                grant_token: "super-secret-grant-token".into(),
                concurrency: 1,
            },
            |_| {},
        );
        let err_msg = sync_res
            .expect_err(&format!("sync must reject bad path {bad_path}"))
            .to_string();
        assert!(
            !err_msg.contains("connection refused") && !err_msg.contains("transport"),
            "sync should fail local path validation before network for {bad_path}, got: {err_msg}"
        );
    }

    // Restore original manifest and verify clean state passes
    fs::write(staging.join("build-manifest.json"), orig_manifest_raw).unwrap();
    verify_manifest(&staging).expect("restored manifest passes");
}
