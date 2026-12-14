# ENJOY Earth Engine Binary Protocol Specification (v1)

All binary formats produced by `enjoy-earth-core` and consumed by the TypeScript Web Worker decoders (`src/lib/earth/chunkProtocol.ts`, `src/lib/earth/navWorker.ts`) are **Little-Endian** with zero implicit struct padding.

Files are stored uncompressed on the origin CDN (`/srv/earth/v<buildId>/<dataset>/...`); HTTP transfer compression (`br`/`gzip`) is handled exclusively by Nginx and Cloudflare.

## Copyright & Asset Boundary

No file in this protocol ever embeds or redistributes SCS `.dds`/`.tobj` texture data or `.pmg`/`.pmd` vertex/index/bone mesh buffers. Only procedural geometry parameters, elevation samples, road splines, oriented bounding boxes (derived from KDOP / 60-byte `.pmg` header BBox extents only), instanced prop transforms, topology, and localized place metadata are emitted.

---

## 1. `EJC1` — 3D Sector Chunk (`chunks/lod{0..3}/sec_<sx>_<sz>.ejc`)

Each sector covers a `4000m × 4000m` cell centered at:
- `origin_x = (sector_x as f32 + 0.5) * 4000.0`
- `origin_z = (sector_z as f32 + 0.5) * 4000.0`

Filename convention: `sec_<sx>_<sz>.ejc` where `<sx>` and `<sz>` are signed integers (e.g. `sec_0_0.ejc`, `sec_-3_2.ejc`).

### Header (64 bytes)

| Offset | Size | Type | Name | Description |
|-------:|-----:|------|------|-------------|
| `0` | 4 | `[u8; 4]` | `magic` | `b"EJC1"` (`0x45 0x4A 0x43 0x31`) |
| `4` | 2 | `u16` | `version` | `1` |
| `6` | 1 | `u8` | `lod` | `0..=3` (`0` = highest detail) |
| `7` | 1 | `u8` | `flags` | `bit0 = has_dem_blend` |
| `8` | 4 | `i32` | `sector_x` | Sector grid X index |
| `12` | 4 | `i32` | `sector_z` | Sector grid Z index |
| `16` | 4 | `f32` | `origin_x` | `(sector_x + 0.5) * 4000.0` |
| `20` | 4 | `f32` | `origin_z` | `(sector_z + 0.5) * 4000.0` |
| `24` | 4 | `f32` | `elev_base` | Center elevation in meters |
| `28` | 4 | `f32` | `elev_scale` | Meters per `i16` step (default `0.02`, auto-widened if relief > `±640m`) |
| `32` | 4 | `f32` | `pos_scale` | Meters per `i16` step for X/Z relative to origin (default `0.0625` => `±2047.9m`) |
| `36` | 4 | `u32` | `off_terrain` | Byte offset of Terrain section |
| `40` | 4 | `u32` | `off_roads` | Byte offset of Roads 3D section |
| `44` | 4 | `u32` | `off_prefabs` | Byte offset of Prefabs 3D section |
| `48` | 4 | `u32` | `off_buildings` | Byte offset of Buildings OBB section |
| `52` | 4 | `u32` | `off_props` | Byte offset of Props Instanced section |
| `56` | 4 | `u32` | `off_water` | Byte offset of Water & Areas section |
| `60` | 4 | `u32` | `reserved` | `0` |

### Coordinate Quantization

Encode:
- `qx = clamp(round((wx - origin_x) / pos_scale), -32767, 32767) as i16`
- `qy = clamp(round((wy - elev_base) / elev_scale), -32767, 32767) as i16`
- `qz = clamp(round((wz - origin_z) / pos_scale), -32767, 32767) as i16`

Decode:
- `wx = origin_x + (qx as f32) * pos_scale`
- `wy = elev_base + (qy as f32) * elev_scale`
- `wz = origin_z + (qz as f32) * pos_scale`

### Terrain Section (`off_terrain`)

| Field | Type | Description |
|-------|------|-------------|
| `grid_size` | `u16` | `129` (LOD0), `65` (LOD1), `33` (LOD2), `17` (LOD3) |
| `dem_blend_weight` | `u8` | `0..=255` reserved Copernicus DEM blend factor |
| `pad` | `u8` | `0` |
| `heights` | `[i16; grid_size * grid_size]` | Row-major (`iz * grid_size + ix`) spanning `-2000m..+2000m` around `(origin_x, origin_z)` |
| `biomes` | `[u8; grid_size * grid_size * 4]` | RGBA8 weights (`R=grass, G=forest/soil, B=rock/cliff, A=urban/sand`, `R+G+B+A = 255`) |

### Roads 3D Section (`off_roads`)

- `count: u32`
- Repeated `count` times:
  - `road_class: u8`: `0=motorway, 1=trunk, 2=primary, 3=secondary, 4=local, 5=dirt, 6=ramp`
  - `lanes_fwd: u8`
  - `lanes_bwd: u8`
  - `flags: u8`: `bit0=bridge, bit1=tunnel, bit2=oneway, bit3=shoulder_paved, bit4=toll`
  - `width_dm: u16` (decimeters, `0.1m`)
  - `point_count: u16`
  - `points: [(i16, i16, i16); point_count]` (`qx, qy, qz`)

### Prefabs 3D Section (`off_prefabs`)

- `count: u32`
- Repeated `count` times:
  - `kind: u8`: `0=intersection, 1=roundabout, 2=toll, 3=gas_station, 4=rest_area, 5=company, 6=ferry, 7=garage, 8=dealer, 9=service`
  - `flags: u8`
  - `node_count: u16`
  - `nodes: [(i16, i16, i16); node_count]` (`qx, qy, qz`)
  - `curve_count: u16`
  - Repeated `curve_count` times:
    - `pt_count: u16`
    - `pts: [(i16, i16, i16); pt_count]` (`qx, qy, qz`)

### Buildings OBB Section (`off_buildings`)

- `count: u32`
- Repeated `count` times (16 bytes per building):
  - `cx: i16`, `cy: i16`, `cz: i16` (base center quantized)
  - `w_dm: u16`, `h_dm: u16`, `d_dm: u16` (dimensions in decimeters)
  - `yaw_i16: i16` (`round(yaw_rad / PI * 32767.0)`)
  - `category: u8`: `0=generic, 1=warehouse, 2=office, 3=house, 4=station, 5=roof, 6=gatehouse, 7=tower, 8=farm`
  - `roof_style: u8`: `0=flat, 1=gable, 2=hip, 3=sawtooth`

### Props Instanced Section (`off_props`)

- `count: u32`
- Repeated `count` times (10 bytes per prop):
  - `kind: u8`: `0=tree_conifer, 1=tree_broadleaf, 2=lamp, 3=guardrail_post, 4=sign, 5=barrier, 6=hedge`
  - `scale_u8: u8` (`round(scale * 50.0)`)
  - `qx: i16`, `qy: i16`, `qz: i16`
  - `yaw_i16: i16`

### Water & Areas Section (`off_water`)

- `count: u32`
- Repeated `count` times:
  - `kind: u8`: `0=water, 1=park_forest, 2=industrial, 3=urban_plaza, 4=farmland`
  - `pad: u8` (`0`)
  - `elev_qy: i16`
  - `pt_count: u16`
  - `pts: [(i16, i16); pt_count]` (`qx, qz`)

---

## 2. `E2D1` — 2D Commercial-Navi Vector Tile (`chunks2d/z<z>/<tx>_<ty>.e2d`)

Zoom tiling grid (SCS world meters):
- `z = 4`: `extent_m = 4000.0` (1×1 sector; `tx = sx`, `ty = sz`)
- `z = 3`: `extent_m = 8000.0` (2×2 sectors; `tx = floor(sx / 2)`, `ty = floor(sz / 2)`)
- `z = 2`: `extent_m = 16000.0` (4×4 sectors; `tx = floor(sx / 4)`, `ty = floor(sz / 4)`)
- `origin_x = tx * extent_m`, `origin_z = ty * extent_m`

### Header (40 bytes)

| Offset | Size | Type | Name | Description |
|-------:|-----:|------|------|-------------|
| `0` | 4 | `[u8; 4]` | `magic` | `b"E2D1"` |
| `4` | 2 | `u16` | `version` | `1` |
| `6` | 1 | `u8` | `zoom` | Zoom level (`2..=4` for SCS world tiles; `0` for `earth/boundaries.e2d`) |
| `7` | 1 | `u8` | `flags` | `bit0 = wgs84_degree_space` (`0` = SCS meters, `1` = WGS84 degrees for `earth/boundaries.e2d`) |
| `8` | 4 | `i32` | `tile_x` | Tile X index (`0` for `earth/boundaries.e2d`) |
| `12` | 4 | `i32` | `tile_y` | Tile Y (Z) index (`0` for `earth/boundaries.e2d`) |
| `16` | 4 | `f32` | `origin_x` | Tile minimum X in meters (or `-180.0` degrees longitude when `flags & 1 != 0`) |
| `20` | 4 | `f32` | `origin_z` | Tile minimum Z in meters (or `-90.0` degrees latitude when `flags & 1 != 0`) |
| `24` | 4 | `f32` | `extent_m` | Tile width/height in meters (or `360.0` degrees when `flags & 1 != 0`) |
| `28` | 4 | `u32` | `off_roads` | Byte offset of Roads section |
| `32` | 4 | `u32` | `off_polys` | Byte offset of Polygons section |
| `36` | 4 | `u32` | `off_labels` | Byte offset of Labels section |

### Coordinate Quantization

- `ux = clamp(round(((wx - origin_x) / extent_m) * 65535.0), 0, 65535) as u16`
- `uz = clamp(round(((wz - origin_z) / extent_m) * 65535.0), 0, 65535) as u16`

### Sections

- **Roads (`off_roads`)**:
  - `count: u32`
  - Per road: `road_class: u8`, `flags: u8`, `width_dm: u16`, `pt_count: u16`, `pts: [(u16, u16); pt_count]`
- **Polygons (`off_polys`)**:
  - `count: u32`
  - Per polygon: `kind: u8` (`0=water, 1=park, 2=building, 3=urban, 4=land_coast`), `pad: u8`, `pt_count: u16`, `pts: [(u16, u16); pt_count]`
- **Labels (`off_labels`)**:
  - `count: u32`
  - Per label: `kind: u8` (`0=city, 1=ic_jct, 2=intersection, 3=country, 4=water_name, 5=poi`), `priority: u8`, `ux: u16`, `uz: u16`, `text_len: u16`, `utf8: [u8; text_len]`

---

## 3. `ENG1` — 3D Navigation Graph (`nav/nav-graph.bin`)

### Header (32 bytes)

| Offset | Size | Type | Name | Description |
|-------:|-----:|------|------|-------------|
| `0` | 4 | `[u8; 4]` | `magic` | `b"ENG1"` |
| `4` | 2 | `u16` | `version` | `1` |
| `6` | 1 | `u8` | `driving_side` | `0=right, 1=left` |
| `7` | 1 | `u8` | `flags` | Reserved (`0`) |
| `8` | 4 | `u32` | `node_count` | Number of nodes |
| `12` | 4 | `u32` | `edge_count` | Number of directed edges |
| `16` | 4 | `u32` | `off_nodes` | Byte offset of Nodes array |
| `20` | 4 | `u32` | `off_edges` | Byte offset of Edges array |
| `24` | 4 | `u32` | `off_elev_samples` | Byte offset of Elevation Samples table |
| `28` | 4 | `u32` | `off_strings` | Byte offset of UTF-8 String Pool |

### Nodes (`off_nodes`, 16 bytes each)

| Offset | Size | Type | Name | Description |
|-------:|-----:|------|------|-------------|
| `0` | 4 | `f32` | `x` | World X (meters) |
| `4` | 4 | `f32` | `y_alt` | True world elevation Y (meters) |
| `8` | 4 | `f32` | `z` | World Z (meters) |
| `12` | 4 | `u32` | `flags` | `bit0=intersection, bit1=signal, bit2=roundabout, bit3=toll, bit4=ferry_port, bit5=ic_jct` |

### Edges (`off_edges`, 36 bytes each)

| Offset | Size | Type | Name | Description |
|-------:|-----:|------|------|-------------|
| `0` | 4 | `u32` | `from_node` | Source node index |
| `4` | 4 | `u32` | `to_node` | Destination node index |
| `8` | 4 | `f32` | `length_m` | 3D arc length (meters) |
| `12` | 2 | `i16` | `max_grade_permille` | Signed max slope in permille (`+50` = `+5.0%` uphill) |
| `14` | 2 | `i16` | `net_elev_dm` | Signed `round((y_end - y_start) * 10.0)` |
| `16` | 1 | `u8` | `road_class` | Same enum as `EJC1` |
| `17` | 1 | `u8` | `lanes` | Active lanes in edge direction |
| `18` | 1 | `u8` | `speed_limit_kph` | Nominal speed limit (km/h) |
| `19` | 1 | `u8` | `flags` | `bit0=highway, bit1=ferry, bit2=toll, bit3=bridge, bit4=tunnel, bit5=oneway` |
| `20` | 2 | `u16` | `bearing_start_deg` | `[0..359]` clockwise from North (`-Z`) |
| `22` | 2 | `u16` | `bearing_end_deg` | `[0..359]` clockwise from North (`-Z`) |
| `24` | 4 | `u32` | `elev_sample_offset` | Index into `elev_samples` array |
| `28` | 2 | `u16` | `elev_sample_count` | Number of `i16` samples for this edge |
| `30` | 2 | `u16` | `name_str_len` | Byte length in String Pool |
| `32` | 4 | `u32` | `name_str_offset` | Byte offset in String Pool |

### Elevation Samples (`off_elev_samples`)

- `sample_count: u32`
- `samples: [i16; sample_count]` (decimeters, `0.1m`)

### String Pool (`off_strings`)

- `byte_len: u32`
- `utf8: [u8; byte_len]`

---

## 4. `EPO1` — POI Table (`nav/pois.bin`) & `nav/places.json`

### Header (24 bytes)

| Offset | Size | Type | Name | Description |
|-------:|-----:|------|------|-------------|
| `0` | 4 | `[u8; 4]` | `magic` | `b"EPO1"` |
| `4` | 2 | `u16` | `version` | `1` |
| `6` | 2 | `u16` | `pad` | `0` |
| `8` | 4 | `u32` | `poi_count` | Number of POI records |
| `12` | 4 | `u32` | `off_records` | Byte offset of Records array |
| `16` | 4 | `u32` | `off_strings` | Byte offset of UTF-8 String Pool |
| `20` | 4 | `u32` | `reserved` | `0` |

### Records (`off_records`, 32 bytes each)

| Offset | Size | Type | Name | Description |
|-------:|-----:|------|------|-------------|
| `0` | 4 | `f32` | `x` | World X (meters) |
| `4` | 4 | `f32` | `y_alt` | World Y elevation (meters) |
| `8` | 4 | `f32` | `z` | World Z (meters) |
| `12` | 1 | `u8` | `kind` | `0=city, 1=company, 2=rest_sapa, 3=fuel, 4=service, 5=dealer, 6=garage, 7=ferry, 8=weigh_station` |
| `13` | 1 | `u8` | `flags` | Reserved (`0`) |
| `14` | 2 | `u16` | `name_en_len` | Byte length of English name |
| `16` | 4 | `u32` | `name_en_off` | Byte offset of English name in String Pool |
| `20` | 4 | `u32` | `name_ja_off` | Byte offset of Japanese name in String Pool |
| `24` | 2 | `u16` | `name_ja_len` | Byte length of Japanese name |
| `26` | 2 | `u16` | `country_len` | Byte length of country ID/name |
| `28` | 4 | `u32` | `country_off` | Byte offset of country in String Pool |

### String Pool (`off_strings`)

- `byte_len: u32`
- `utf8: [u8; byte_len]`

### `nav/places.json`

UTF-8 JSON array mirroring the deduplicated POI table for instant client-side fuzzy search without loading `pois.bin`:

```json
[
  {
    "x": 2150.0,
    "yAlt": 11.0,
    "z": 1850.0,
    "kind": 0,
    "flags": 0,
    "nameEn": "Berlin",
    "nameJa": "ベルリン",
    "country": "germany"
  }
]
```

Field meanings match `EPO1` records (`kind`: `0=city, 1=company, 2=rest_sapa, 3=fuel, 4=service, 5=dealer, 6=garage, 7=ferry, 8=weigh_station`).

---

## 5. JSON Metadata (`dataset.json` & `build-manifest.json`)

- `dataset.json`:
  ```json
  {
    "id": "ets2",
    "buildId": "1.53.1",
    "projection": "ets2_lcc",
    "drivingSide": "right",
    "boundsWgs84": [minLng, minLat, maxLng, maxLat],
    "sectorGrid": {
      "sizeM": 4000,
      "sectors": [
        { "sx": 0, "sz": 0, "minElevM": -5.0, "maxElevM": 91.8, "lods": [0, 1, 2, 3] }
      ]
    }
  }
  ```
  Canonical `projection` values by dataset:
  - `"ets2"` -> `"ets2_lcc"`
  - `"ats"` -> `"ats_lcc"`
  - `"sakurajimap"` -> `"japan_lcc"`
- `build-manifest.json`:
  ```json
  {
    "dataset": "ets2",
    "buildId": "1.53.1",
    "files": [
      { "path": "dataset.json", "sha256": "<64-char-lower-hex>", "size": 512 }
    ]
  }
  ```
  All `path` entries use `/` separators, no NUL bytes, no leading/trailing `/`, no backslashes, no `..`, no dotfiles (`.`-prefixed segments), no symlinks, no copyrighted SCS extensions (`.dds`, `.pmg`, `.pmd`, `.tobj`, `.mat`), and no reserved prefixes (`objects`, `objects/`, `releases`, `releases/`, `tmp`, `tmp/`), matching `enjoy-earth-ingest` (`POST /ingest/sessions`).

---

## 6. Earth Globe Macro Dataset (`earth`)

Produced by `enjoy-earth-builder earth` (`enjoy_earth_core::earth_macro`) and consumed by `src/lib/earth/globeLayer.ts` (M2) with zero runtime external map/texture dependencies.

### Directory Layout (`/srv/earth/v<buildId>/earth/`)

- `dataset.json` — Earth macro metadata (see schema below)
- `boundaries.e2d` — Global vector coastlines, international/regional borders, and world labels in `E2D1` format (`flags = 0x01`)
- `<layer>/z<z>/<tx>_<ty>.webp` — Lossless VP8L WebP tile pyramids for `z = 0..=maxZoom` (`tileSize × tileSize`, default `256 × 256`)

### Equirectangular WGS84 Tile Grid & Spherical Continuity

For zoom level `z` (`0..=maxZoom`, default `maxZoom = 3`):
- Horizontal tile count: `cols = 2 << z` (`z0: 2`, `z1: 4`, `z2: 8`, `z3: 16`)
- Vertical tile count: `rows = 1 << z` (`z0: 1`, `z1: 2`, `z2: 4`, `z3: 8`)
- Global pixel grid: `globalW = cols * tileSize`, `globalH = rows * tileSize` (exact 2:1 equirectangular aspect)
- Pixel center `(px, py)` in tile `(tx, ty)` maps to WGS84:
  - `u = (tx * tileSize + px + 0.5) / globalW` -> `lngDeg = -180.0 + u * 360.0` (periodic wrap across `±180°`)
  - `v = (ty * tileSize + py + 0.5) / globalH` -> `latDeg = 90.0 - v * 180.0` (`ty = 0` top edge is North Pole `+90°`)

### WebP Layer Channel Semantics

| Layer | Color Type | Semantics for `globeLayer.ts` |
|-------|------------|-------------------------------|
| `albedo` | `Rgb8` | Daytime sRGB Earth surface color (oceans, continental shelf, biomes, polar & alpine snow/ice) |
| `night` | `Rgb8` | Nighttime city lights sRGB emission map (`(0,0,0)` on oceans/unlit terrain; amber-to-white urban cores) |
| `roughness` | `Rgb8` (`R=G=B`) | PBR surface roughness `[0..255]` (`~32..56` specular oceans, `~168` ice/snow, `~220..240` matte land) |
| `elevation` | `Rgb8` (`R=G=B`) | Linearly normalized elevation/bathymetry `[0..255]` spanning `elevationRangeM` (`[-11000m, +8848m]`, sea level `0m ≈ 141`) |
| `clouds` | `Rgba8` (`R=G=B=A`) | Global cloud cover opacity (`0` clear sky, `230` dense clouds); readable via `.r` or `.a` and compatible with `transparent: true` |

### `boundaries.e2d` Degree-Space Mapping (`E2D1`, `flags = 0x01`)

`boundaries.e2d` uses the locked `E2D1` wire format with uniform square degree quantization so `decode_e2d` / `decodeE2dBuffer` needs zero special-case math:
- Header: `version = 1`, `zoom = 0`, `flags = 0x01`, `tile_x = 0`, `tile_y = 0`, `origin_x = -180.0`, `origin_z = -90.0`, `extent_m = 360.0`
- Dequantization (identical formula to SCS tiles):
  - `lngDeg = origin_x + (ux / 65535.0) * extent_m` (`[-180.0 .. +180.0]`, resolution `~0.0055°`)
  - `latDeg = origin_z + (uz / 65535.0) * extent_m` (`[-90.0 .. +90.0]`, `uz` spans `0..=32768`, resolution `~0.0055°`)
- Sections:
  - `polys`: `kind = 4` (`land_coast`) continent and major island coastline rings
  - `roads`: `road_class = 0` international and major regional border polylines
  - `labels`: `kind = 3` continents/countries, `kind = 0` major states/cities, `kind = 4` oceans/seas (EN + JA text)

### `earth/dataset.json` Schema

```json
{
  "id": "earth",
  "buildId": "earth-20261212",
  "projection": "wgs84_equirectangular",
  "tileSize": 256,
  "maxZoom": 3,
  "layers": ["albedo", "night", "roughness", "elevation", "clouds"],
  "boundaries": "boundaries.e2d",
  "boundsWgs84": [-180.0, -90.0, 180.0, 90.0],
  "boundariesCoordSpace": {
    "units": "wgs84_degrees",
    "originLng": -180.0,
    "originLat": -90.0,
    "extentDeg": 360.0
  },
  "elevationRangeM": [-11000.0, 8848.0]
}
```
