use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const MAX_TABLE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ENTRY_COUNT: usize = 2_000_000;
const MAX_META_WORDS: usize = 20_000_000;

#[derive(Debug)]
pub enum ArchiveError {
    Io(std::io::Error),
    Malformed(String),
    NotFound(String),
    Unsupported(String),
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArchiveError::Io(e) => write!(f, "io error: {e}"),
            ArchiveError::Malformed(s) => write!(f, "malformed archive: {s}"),
            ArchiveError::NotFound(s) => write!(f, "not found: {s}"),
            ArchiveError::Unsupported(s) => write!(f, "unsupported archive: {s}"),
        }
    }
}

impl std::error::Error for ArchiveError {}

impl From<std::io::Error> for ArchiveError {
    fn from(e: std::io::Error) -> Self {
        ArchiveError::Io(e)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionKind {
    None,
    Zlib,
    Zstd,
}

#[derive(Debug, Clone)]
pub struct RawTexture {
    pub width: u32,
    pub height: u32,
    pub dxgi_format: u32,
    pub data: Vec<u8>,
}

/// Extracts a referenced `.dds` path from a legacy/plain `.tobj` buffer.
pub fn parse_tobj_dds_path(tobj: &[u8]) -> Option<String> {
    if tobj.len() >= 48 {
        if let Ok(path_len) = read_u32_le(tobj, 40) {
            let len = path_len as usize;
            if len > 0 && len <= 512 && 48 + len <= tobj.len() {
                let s = String::from_utf8_lossy(&tobj[48..48 + len])
                    .trim_start_matches('/')
                    .to_string();
                if s.to_lowercase().ends_with(".dds") {
                    return Some(s);
                }
            }
        }
    }
    let text = String::from_utf8_lossy(tobj);
    if let Some(end) = text.to_lowercase().find(".dds") {
        let end_idx = end + 4;
        let start_idx = text[..end_idx]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '.')))
            .map(|i| i + 1)
            .unwrap_or(0);
        let candidate = text[start_idx..end_idx].trim_start_matches('/').to_string();
        if candidate.to_lowercase().ends_with(".dds") {
            return Some(candidate);
        }
    }
    None
}

fn decompress_gdeflate_bounded(raw: &[u8], limit: u64) -> Result<Vec<u8>, ArchiveError> {
    if raw.len() < 12 || raw[0] != 0x04 || raw[1] != 0xFB {
        return Err(ArchiveError::Malformed(format!("invalid GDeflate header: expected 0x04 0xFB, got {:02X?} (len={})", &raw.get(..2), raw.len())));
    }
    let num_tiles = u16::from_le_bytes([raw[2], raw[3]]) as usize;
    if num_tiles == 0 {
        return Err(ArchiveError::Malformed("GDeflate: num_tiles is 0".into()));
    }
    let bitfield = read_u32_le(raw, 4)?;
    let last_tile_uncompressed = {
        let v = ((bitfield >> 2) & 0x3FFFF) as usize;
        if v == 0 { 65536 } else { v }
    };
    let expected_total = ((num_tiles - 1) as u64)
        .checked_mul(65536)
        .and_then(|x| x.checked_add(last_tile_uncompressed as u64))
        .ok_or_else(|| ArchiveError::Malformed("GDeflate expected total size overflow".into()))?;


    if expected_total > limit {
        return Err(ArchiveError::Malformed("GDeflate uncompressed size exceeds limit".into()));
    }
    let data_start = 8usize
        .checked_add(num_tiles.saturating_mul(4))
        .ok_or_else(|| ArchiveError::Malformed(format!("GDeflate tile table overflow: num_tiles={}", num_tiles)))?;
    if data_start > raw.len() {
        return Err(ArchiveError::Malformed(format!("truncated GDeflate tile table: data_start={}, raw_len={}", data_start, raw.len())));
    }
    let mut tile_offsets = Vec::with_capacity(num_tiles);
    for i in 0..num_tiles {
        tile_offsets.push(read_u32_le(raw, 8 + i * 4)?);
    }
    let mut tiles = Vec::with_capacity(num_tiles);
    for i in 0..num_tiles {
        let csize = if num_tiles == 1 {
            tile_offsets[0]
        } else if i == 0 {
            tile_offsets[1]
        } else if i + 1 < num_tiles {
            tile_offsets[i + 1].saturating_sub(tile_offsets[i])
        } else {
            tile_offsets[0]
        };
        let u_size = if i + 1 < num_tiles { 65536 } else { last_tile_uncompressed as u32 };
        tiles.push(gdeflate::Tile {
            compressed_size: csize,
            uncompressed_size: u_size,
        });
    }
    let payload = &raw[data_start..];
    let mut dec = gdeflate::Decompressor::new()
        .map_err(|e| ArchiveError::Malformed(format!("GDeflate init failed: {e}")))?;
    dec.decompress(gdeflate::CompressionResult::new(payload, &tiles, 65536))
        .map_err(|e| ArchiveError::Malformed(format!("GDeflate decompress failed: {e}")))
}

pub trait ArchiveSource: Send + Sync {
    fn read_file(&self, path: &str) -> Result<Vec<u8>, ArchiveError>;
    fn list_dir(&self, path: &str) -> Result<Vec<DirEntry>, ArchiveError>;
    fn contains(&self, path: &str) -> bool {
        self.read_file(path).is_ok()
    }
    fn read_texture(&self, path: &str) -> Result<RawTexture, ArchiveError> {
        let norm = normalize_path(path);
        if norm.to_lowercase().ends_with(".dds") {
            let data = self.read_file(&norm)?;
            return Ok(RawTexture {
                width: 0,
                height: 0,
                dxgi_format: 0,
                data,
            });
        }
        let tobj = self.read_file(&norm)?;
        if tobj.starts_with(b"DDS ") {
            return Ok(RawTexture {
                width: 0,
                height: 0,
                dxgi_format: 0,
                data: tobj,
            });
        }
        let dds_path = match parse_tobj_dds_path(&tobj) {
            Some(path) => path,
            None => return Err(ArchiveError::Malformed(format!("tobj has no dds ref: {path}"))),
        };
        let data = self.read_file(&dds_path)?;
        Ok(RawTexture {
            width: 0,
            height: 0,
            dxgi_format: 0,
            data,
        })
    }
}

/// Computes CityHash64 v1.0.3 matching SCS Software HashFS v1 & v2 path hashing (little-endian).
/// Verified 100% against all entries in real ETS2 1.53+ `base_map.scs` and `def.scs`.
pub fn cityhash64(s: &[u8]) -> u64 {
    const K0: u64 = 0xc3a5c85c97cb3127;
    const K1: u64 = 0xb492b66fbe98f273;
    const K2: u64 = 0x9ae16a3b2f90404f;
    const K3: u64 = 0xc949d7c7509e6557;
    const K_MUL: u64 = 0x9ddfea08eb382d69;

    #[inline]
    fn fetch64(p: &[u8], off: usize) -> u64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&p[off..off + 8]);
        u64::from_le_bytes(b)
    }

    #[inline]
    fn fetch32(p: &[u8], off: usize) -> u64 {
        let mut b = [0u8; 4];
        b.copy_from_slice(&p[off..off + 4]);
        u32::from_le_bytes(b) as u64
    }

    #[inline]
    fn shift_mix(val: u64) -> u64 {
        val ^ (val >> 47)
    }

    #[inline]
    fn hash_len_16(u: u64, v: u64) -> u64 {
        let mut a = (u ^ v).wrapping_mul(K_MUL);
        a ^= a >> 47;
        let mut b = (v ^ a).wrapping_mul(K_MUL);
        b ^= b >> 47;
        b.wrapping_mul(K_MUL)
    }

    #[inline]
    fn weak_hash_len_32_with_seeds(s: &[u8], off: usize, mut a: u64, mut b: u64) -> (u64, u64) {
        let w = fetch64(s, off);
        let x = fetch64(s, off + 8);
        let y = fetch64(s, off + 16);
        let z = fetch64(s, off + 24);
        a = a.wrapping_add(w);
        b = b.wrapping_add(a).wrapping_add(z).rotate_right(21);
        let c = a;
        a = a.wrapping_add(x);
        a = a.wrapping_add(y);
        b = b.wrapping_add(a.rotate_right(44));
        (a.wrapping_add(z), b.wrapping_add(c))
    }

    let len = s.len();
    if len <= 16 {
        if len > 8 {
            let a = fetch64(s, 0);
            let b = fetch64(s, len - 8);
            return hash_len_16(a, b.wrapping_add(len as u64).rotate_right(len as u32)) ^ b;
        }
        if len >= 4 {
            let a = fetch32(s, 0);
            return hash_len_16((len as u64).wrapping_add(a << 3), fetch32(s, len - 4));
        }
        if len > 0 {
            let a = s[0] as u64;
            let b = s[len >> 1] as u64;
            let c = s[len - 1] as u64;
            let y = a.wrapping_add(b << 8);
            let z = (len as u64).wrapping_add(c << 2);
            return shift_mix(y.wrapping_mul(K2) ^ z.wrapping_mul(K3)).wrapping_mul(K2);
        }
        return K2;
    }

    if len <= 32 {
        let a = fetch64(s, 0).wrapping_mul(K1);
        let b = fetch64(s, 8);
        let c = fetch64(s, len - 8).wrapping_mul(K2);
        let d = fetch64(s, len - 16).wrapping_mul(K0);
        return hash_len_16(
            a.wrapping_sub(b)
                .rotate_right(43)
                .wrapping_add(c.rotate_right(30))
                .wrapping_add(d),
            a.wrapping_add((b ^ K3).rotate_right(20))
                .wrapping_sub(c)
                .wrapping_add(len as u64),
        );
    }

    if len <= 64 {
        let mut z = fetch64(s, 24);
        let mut a = fetch64(s, 0)
            .wrapping_add((len as u64).wrapping_add(fetch64(s, len - 16)).wrapping_mul(K0));
        let mut b = a.wrapping_add(z).rotate_right(52);
        let mut c = a.rotate_right(37);
        a = a.wrapping_add(fetch64(s, 8));
        c = c.wrapping_add(a.rotate_right(7));
        a = a.wrapping_add(fetch64(s, 16));
        let vf = a.wrapping_add(z);
        let vs = b.wrapping_add(a.rotate_right(31)).wrapping_add(c);
        a = fetch64(s, 16).wrapping_add(fetch64(s, len - 32));
        z = fetch64(s, len - 8);
        b = a.wrapping_add(z).rotate_right(52);
        c = a.rotate_right(37);
        a = a.wrapping_add(fetch64(s, len - 24));
        c = c.wrapping_add(a.rotate_right(7));
        a = a.wrapping_add(fetch64(s, len - 16));
        let wf = a.wrapping_add(z);
        let ws = b.wrapping_add(a.rotate_right(31)).wrapping_add(c);
        let r = shift_mix(
            vf.wrapping_add(ws)
                .wrapping_mul(K2)
                .wrapping_add(wf.wrapping_add(vs).wrapping_mul(K0)),
        );
        return shift_mix(r.wrapping_mul(K0).wrapping_add(vs)).wrapping_mul(K2);
    }

    let mut x = fetch64(s, len - 40);
    let mut y = fetch64(s, len - 16).wrapping_add(fetch64(s, len - 56));
    let mut z = hash_len_16(
        fetch64(s, len - 48).wrapping_add(len as u64),
        fetch64(s, len - 24),
    );
    let mut v = weak_hash_len_32_with_seeds(s, len - 64, len as u64, z);
    let mut w = weak_hash_len_32_with_seeds(s, len - 32, y.wrapping_add(K1), x);
    x = x.wrapping_mul(K1).wrapping_add(fetch64(s, 0));

    let mut rem = (len - 1) & !63usize;
    let mut pos = 0usize;
    loop {
        x = x
            .wrapping_add(y)
            .wrapping_add(v.0)
            .wrapping_add(fetch64(s, pos + 8))
            .rotate_right(37)
            .wrapping_mul(K1);
        y = y
            .wrapping_add(v.1)
            .wrapping_add(fetch64(s, pos + 48))
            .rotate_right(42)
            .wrapping_mul(K1);
        x ^= w.1;
        y = y.wrapping_add(v.0).wrapping_add(fetch64(s, pos + 40));
        z = z.wrapping_add(w.0).rotate_right(33).wrapping_mul(K1);
        v = weak_hash_len_32_with_seeds(s, pos, v.1.wrapping_mul(K1), x.wrapping_add(w.0));
        w = weak_hash_len_32_with_seeds(
            s,
            pos + 32,
            z.wrapping_add(w.1),
            y.wrapping_add(fetch64(s, pos + 16)),
        );
        std::mem::swap(&mut z, &mut x);
        pos += 64;
        rem -= 64;
        if rem == 0 {
            break;
        }
    }

    hash_len_16(
        hash_len_16(v.0, w.0)
            .wrapping_add(shift_mix(y).wrapping_mul(K1))
            .wrapping_add(z),
        hash_len_16(v.1, w.1).wrapping_add(x),
    )
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/")
        .trim_matches('/')
        .to_string()
}

fn hash_path(path: &str, salt: u16) -> u64 {
    let norm = normalize_path(path);
    if salt == 0 {
        cityhash64(norm.as_bytes())
    } else {
        let salted = format!("{salt}{norm}");
        cityhash64(salted.as_bytes())
    }
}

fn read_u16_le(b: &[u8], off: usize) -> Result<u16, ArchiveError> {
    let s = b
        .get(off..off + 2)
        .ok_or_else(|| ArchiveError::Malformed("unexpected EOF reading u16".into()))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32_le(b: &[u8], off: usize) -> Result<u32, ArchiveError> {
    let s = b
        .get(off..off + 4)
        .ok_or_else(|| ArchiveError::Malformed("unexpected EOF reading u32".into()))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64_le(b: &[u8], off: usize) -> Result<u64, ArchiveError> {
    let s = b
        .get(off..off + 8)
        .ok_or_else(|| ArchiveError::Malformed("unexpected EOF reading u64".into()))?;
    Ok(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

fn decompress_zlib_bounded(raw: &[u8], max_bytes: u64) -> Result<Vec<u8>, ArchiveError> {
    let mut dec = ZlibDecoder::new(Cursor::new(raw));
    // Note: ZlibDecoder doesn't have a .test() method in flate2, 
    // but we handle errors during read.
    let mut out = Vec::new();
    let mut limited = dec.by_ref().take(max_bytes + 1);
    limited
        .read_to_end(&mut out)
        .map_err(|e| ArchiveError::Malformed(format!("zlib decode failed: {e}")))?;
    if out.len() as u64 > max_bytes {
        return Err(ArchiveError::Malformed(
            "zlib output exceeded safety limit".into(),
        ));
    }
    Ok(out)
}

fn decompress_zstd_bounded(raw: &[u8], max_bytes: u64) -> Result<Vec<u8>, ArchiveError> {
    let mut dec = zstd::stream::read::Decoder::new(raw)
        .map_err(|e| ArchiveError::Malformed(format!("zstd init failed: {e}")))?;
    let mut out = Vec::new();
    let mut limited = dec.by_ref().take(max_bytes + 1);
    limited
        .read_to_end(&mut out)
        .map_err(|e| ArchiveError::Malformed(format!("zstd decode failed: {e}")))?;
    if out.len() as u64 > max_bytes {
        return Err(ArchiveError::Malformed(
            "zstd output exceeded safety limit".into(),
        ));
    }
    Ok(out)
}

fn decompress_table_auto(
    raw: &[u8],
    expected_len: usize,
) -> Result<Vec<u8>, ArchiveError> {
    if raw.len() >= 4 && raw[0..4] == [0x28, 0xB5, 0x2F, 0xFD] {
        let out = decompress_zstd_bounded(raw, MAX_TABLE_BYTES)?;
        if out.len() < expected_len {
            return Err(ArchiveError::Malformed(format!(
                "zstd table too short: got {}, expected {}",
                out.len(),
                expected_len
            )));
        }
        return Ok(out);
    }
    if raw.len() >= 2 && raw[0] == 0x78 && matches!(raw[1], 0x01 | 0x5E | 0x9C | 0xDA) {
        if let Ok(out) = decompress_zlib_bounded(raw, MAX_TABLE_BYTES) {
            if out.len() >= expected_len {
                return Ok(out);
            }
        }
    }
    if raw.len() == expected_len {
        return Ok(raw.to_vec());
    }
    if let Ok(out) = decompress_zlib_bounded(raw, MAX_TABLE_BYTES) {
        if out.len() >= expected_len {
            return Ok(out);
        }
    }
    if let Ok(out) = decompress_zstd_bounded(raw, MAX_TABLE_BYTES) {
        if out.len() >= expected_len {
            return Ok(out);
        }
    }
    Err(ArchiveError::Malformed(
        "could not decompress HashFS v2 table".into(),
    ))
}

#[derive(Debug, Clone, Copy)]
struct V1Entry {
    offset: u64,
    flags: u32,
    size: u32,
    csize: u32,
}

pub struct HashFsV1Archive {
    file: Mutex<File>,
    file_len: u64,
    salt: u16,
    entries: HashMap<u64, V1Entry>,
}

impl HashFsV1Archive {
    fn open(mut file: File, file_len: u64) -> Result<Self, ArchiveError> {
        if file_len < 20 {
            return Err(ArchiveError::Malformed("file length is too short".into()));
        }
        let mut header = [0u8; 20];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut header)?;
        if &header[0..4] != b"SCS#" {
            return Err(ArchiveError::Malformed("bad SCS# magic".into()));
        }
        let version = read_u16_le(&header, 4)?;
        if version != 1 {
            return Err(ArchiveError::Unsupported(format!(
                "expected HashFS v1, got v{version}"
            )));
        }
        let salt = read_u16_le(&header, 6)?;
        if &header[8..12] != b"CITY" {
            return Err(ArchiveError::Unsupported("unsupported hash method".into()));
        }
        let entry_count = read_u32_le(&header, 12)? as usize;
        let start_offset = read_u32_le(&header, 16)? as u64;
        if entry_count > MAX_ENTRY_COUNT {
            return Err(ArchiveError::Malformed(format!(
                "HashFS v1 entry_count {entry_count} exceeds limit"
            )));
        }
        let table_bytes = (entry_count as u64)
            .checked_mul(32)
            .ok_or_else(|| ArchiveError::Malformed("entry table overflow".into()))?;
        let table_end = start_offset
            .checked_add(table_bytes)
            .ok_or_else(|| ArchiveError::Malformed("entry table offset overflow".into()))?;
        if table_end > file_len {
            return Err(ArchiveError::Malformed(
                "HashFS v1 entry table extends past EOF".into(),
            ));
        }

        let mut table = vec![0u8; table_bytes as usize];
        file.seek(SeekFrom::Start(start_offset))?;
        file.read_exact(&mut table)?;

        let mut entries = HashMap::with_capacity(entry_count);
        for i in 0..entry_count {
            let base = i * 32;
            let hash = read_u64_le(&table, base)?;
            let offset = read_u64_le(&table, base + 8)?;
            let flags = read_u32_le(&table, base + 16)?;
            let size = read_u32_le(&table, base + 24)?;
            let csize = read_u32_le(&table, base + 28)?;
            entries.insert(
                hash,
                V1Entry {
                    offset,
                    flags,
                    size,
                    csize,
                },
            );
        }

        Ok(Self {
            file: Mutex::new(file),
            file_len,
            salt,
            entries,
        })
    }

    fn read_entry_raw(&self, entry: &V1Entry) -> Result<Vec<u8>, ArchiveError> {
        let csize = entry.csize as u64;
        let usize_val = entry.size as u64;
        if csize > MAX_ENTRY_BYTES || usize_val > MAX_ENTRY_BYTES {
            return Err(ArchiveError::Malformed("entry size exceeds limit".into()));
        }
        let end = entry
            .offset
            .checked_add(csize)
            .ok_or_else(|| ArchiveError::Malformed("entry offset overflow".into()))?;
        if end > self.file_len {
            return Err(ArchiveError::Malformed(
                "HashFS v1 entry extends past EOF".into(),
            ));
        }

        let mut raw = vec![0u8; entry.csize as usize];
        if !raw.is_empty() {
            let mut guard = self
                .file
                .lock()
                .map_err(|_| ArchiveError::Malformed("archive mutex poisoned".into()))?;
            guard.seek(SeekFrom::Start(entry.offset))?;
            guard.read_exact(&mut raw)?;
        }

        let is_compressed = (entry.flags & 0x02) != 0 || entry.csize != entry.size;
        if is_compressed && !raw.is_empty() {
            decompress_zlib_bounded(&raw, MAX_ENTRY_BYTES)
        } else {
            Ok(raw)
        }
    }
}

impl ArchiveSource for HashFsV1Archive {
    fn read_file(&self, path: &str) -> Result<Vec<u8>, ArchiveError> {
        let h = hash_path(path, self.salt);
        let entry = self
            .entries
            .get(&h)
            .ok_or_else(|| ArchiveError::NotFound(path.to_string()))?;
        if (entry.flags & 0x01) != 0 {
            return Err(ArchiveError::NotFound(format!(
                "path '{path}' is a directory"
            )));
        }
        self.read_entry_raw(entry)
    }

    fn list_dir(&self, path: &str) -> Result<Vec<DirEntry>, ArchiveError> {
        let h = hash_path(path, self.salt);
        let entry = self
            .entries
            .get(&h)
            .ok_or_else(|| ArchiveError::NotFound(path.to_string()))?;
        let bytes = self.read_entry_raw(entry)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| ArchiveError::Malformed("v1 directory listing not UTF-8".into()))?;
        let mut out = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(sub) = trimmed.strip_prefix('*') {
                out.push(DirEntry {
                    name: sub.to_string(),
                    is_dir: true,
                });
            } else {
                out.push(DirEntry {
                    name: trimmed.to_string(),
                    is_dir: false,
                });
            }
        }
        Ok(out)
    }
}

#[derive(Debug, Clone, Copy)]
struct V2Entry {
    meta_idx: u32,
    meta_count: u16,
    flags: u16,
}

pub struct HashFsV2Archive {
    file: Mutex<File>,
    file_len: u64,
    salt: u16,
    entries: HashMap<u64, V2Entry>,
    meta_words: Vec<u32>,
}

impl HashFsV2Archive {
    fn open(mut file: File, file_len: u64) -> Result<Self, ArchiveError> {
        if file_len < 44 {
            return Err(ArchiveError::Malformed("HashFS v2 header too short".into()));
        }
        let mut header = [0u8; 44];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut header)?;
        if &header[0..4] != b"SCS#" {
            return Err(ArchiveError::Malformed("bad SCS# magic".into()));
        }
        let version = read_u16_le(&header, 4)?;
        if version != 2 {
            return Err(ArchiveError::Unsupported(format!(
                "expected HashFS v2, got v{version}"
            )));
        }
        let salt = read_u16_le(&header, 6)?;
        if &header[8..12] != b"CITY" {
            return Err(ArchiveError::Unsupported("unsupported hash method".into()));
        }

        let entry_count = read_u32_le(&header, 12)? as usize;
        let entry_table_size = read_u32_le(&header, 16)? as u64;
        let meta_count = read_u32_le(&header, 20)? as usize;
        let meta_table_size = read_u32_le(&header, 24)? as u64;
        let entry_table_start = read_u64_le(&header, 28)?;
        let meta_table_start = read_u64_le(&header, 36)?;

        if entry_count > MAX_ENTRY_COUNT || meta_count > MAX_META_WORDS {
            return Err(ArchiveError::Malformed(
                "HashFS v2 table counts exceed safety bounds".into(),
            ));
        }
        if entry_table_size > MAX_TABLE_BYTES || meta_table_size > MAX_TABLE_BYTES {
            return Err(ArchiveError::Malformed(
                "HashFS v2 compressed tables exceed safety bounds".into(),
            ));
        }

        let entry_end = entry_table_start
            .checked_add(entry_table_size)
            .ok_or_else(|| ArchiveError::Malformed("entry table offset overflow".into()))?;
        let meta_end = meta_table_start
            .checked_add(meta_table_size)
            .ok_or_else(|| ArchiveError::Malformed("meta table offset overflow".into()))?;
        if entry_end > file_len || meta_end > file_len {
            return Err(ArchiveError::Malformed(
                "HashFS v2 tables extend past EOF".into(),
            ));
        }

        let mut raw_entries = vec![0u8; entry_table_size as usize];
        file.seek(SeekFrom::Start(entry_table_start))?;
        file.read_exact(&mut raw_entries)?;
        let dec_entries = decompress_table_auto(&raw_entries, entry_count * 16)?;

        let mut raw_meta = vec![0u8; meta_table_size as usize];
        file.seek(SeekFrom::Start(meta_table_start))?;
        file.read_exact(&mut raw_meta)?;
        let dec_meta = decompress_table_auto(&raw_meta, meta_count * 4)?;

        let mut entries = HashMap::with_capacity(entry_count);
        for i in 0..entry_count {
            let base = i * 16;
            let hash = read_u64_le(&dec_entries, base)?;
            let meta_idx = read_u32_le(&dec_entries, base + 8)?;
            let meta_count_entry = read_u16_le(&dec_entries, base + 12)?;
            let flags = read_u16_le(&dec_entries, base + 14)?;
            entries.insert(
                hash,
                V2Entry {
                    meta_idx,
                    meta_count: meta_count_entry,
                    flags,
                },
            );
        }

        let mut meta_words = Vec::with_capacity(meta_count);
        for i in 0..meta_count {
            meta_words.push(read_u32_le(&dec_meta, i * 4)?);
        }

        Ok(Self {
            file: Mutex::new(file),
            file_len,
            salt,
            entries,
            meta_words,
        })
    }

    fn resolve_plain_meta(&self, entry: &V2Entry) -> Result<(bool, u8, u64, u64, u64), ArchiveError> {
        let base = entry.meta_idx as usize;
        let mut idx = base;
        let max_records = entry.meta_count.max(1) as usize;
        for _ in 0..max_records {
            if idx >= self.meta_words.len() {
                return Err(ArchiveError::Malformed(
                    "HashFS v2 meta_idx out of bounds".into(),
                ));
            }
            let m0 = self.meta_words[idx];
            let tag = (m0 >> 24) as u8;
            if tag == 0x80 || tag == 0x81 {
                let ptr = (m0 & 0x00FF_FFFF) as usize;
                let pidx = if ptr > base && ptr + 4 <= self.meta_words.len() {
                    ptr
                } else {
                    idx + 1
                };
                if pidx + 4 > self.meta_words.len() {
                    return Err(ArchiveError::Malformed(
                        "HashFS v2 plain meta truncated".into(),
                    ));
                }
                let m1 = self.meta_words[pidx];
                let m2 = self.meta_words[pidx + 1];
                let m4 = self.meta_words[pidx + 3];
                let csize = (m1 & 0x0FFF_FFFF) as u64;
                let ctype = ((m1 >> 28) & 0x0F) as u8;
                let usize_val = (m2 & 0x0FFF_FFFF) as u64;
                let offset = (m4 as u64)
                    .checked_mul(16)
                    .ok_or_else(|| ArchiveError::Malformed("offset overflow".into()))?;
                let is_dir = tag == 0x81 || (entry.flags & 0x01) != 0;
                return Ok((is_dir, ctype, csize, usize_val, offset));
            } else if tag == 0x01 {
                // Inline image metadata record (4 words) when pointer bits are unset, else 1-word descriptor
                let ptr = (m0 & 0x00FF_FFFF) as usize;
                idx = idx.saturating_add(if ptr > base { 1 } else { 4 });
            } else {
                idx = idx.saturating_add(1);
            }
        }
        Err(ArchiveError::Unsupported(
            "HashFS v2 entry has no plain/directory metadata record".into(),
        ))
    }

    fn read_entry_payload(&self, entry: &V2Entry) -> Result<(bool, Vec<u8>), ArchiveError> {
        let (is_dir, ctype, csize, usize_val, offset) = self.resolve_plain_meta(entry)?;
        if csize > MAX_ENTRY_BYTES || usize_val > MAX_ENTRY_BYTES {
            return Err(ArchiveError::Malformed(
                "HashFS v2 entry size exceeds safety limit".into(),
            ));
        }
        let end = offset
            .checked_add(csize)
            .ok_or_else(|| ArchiveError::Malformed("HashFS v2 entry offset overflow".into()))?;
        if end > self.file_len {
            return Err(ArchiveError::Malformed(
                "HashFS v2 entry extends past EOF".into(),
            ));
        }

        let mut raw = vec![0u8; csize as usize];
        if !raw.is_empty() {
            let mut guard = self
                .file
                .lock()
                .map_err(|_| ArchiveError::Malformed("archive mutex poisoned".into()))?;
            guard.seek(SeekFrom::Start(offset))?;
            guard.read_exact(&mut raw)?;
        }

        let decoded = match ctype {
            0 => raw,
            1 => {
                if raw.len() >= 4 && raw[0..4] == [0x28, 0xB5, 0x2F, 0xFD] {
                    decompress_zstd_bounded(&raw, MAX_ENTRY_BYTES)?
                } else {
                    decompress_zlib_bounded(&raw, MAX_ENTRY_BYTES)?
                }
            }
            2 | 3 => decompress_zstd_bounded(&raw, MAX_ENTRY_BYTES)?,
            other => {
                return Err(ArchiveError::Unsupported(format!(
                    "unsupported HashFS v2 compression type {other}"
                )));
            }
        };

        Ok((is_dir, decoded))
    }

    fn resolve_image_meta(&self, entry: &V2Entry) -> Result<(u32, u32, u32, u8, u64, u64, u64), ArchiveError> {
        let base = entry.meta_idx as usize;
        if base + 10 > self.meta_words.len() {
            return Err(ArchiveError::Unsupported(
                "HashFS v2 entry lacks 10-word image metadata".into(),
            ));
        }
        let m = &self.meta_words[base..base + 10];
        let tag0 = (m[0] >> 24) as u8;
        let tag_payload = (m[5] >> 24) as u8;
        let tag_alt = (m[6] >> 24) as u8;
        if tag0 != 0x01 && tag_payload != 0x84 && tag_alt != 0x84 {
            return Err(ArchiveError::Unsupported(
                "HashFS v2 entry is not an image metadata record".into(),
            ));
        }
        let width = (m[3] & 0xFFFF) + 1;
        let height = ((m[3] >> 16) & 0xFFFF) + 1;
        let dxgi_format = (m[4] >> 4) & 0xFF;
        // Handle both standard 0x01(4w)+0x02(2w)+0x84(4w) layout where m[6]=csize,m[7]=usize,m[9]=off/16
        let csize = (m[6] & 0x0FFF_FFFF) as u64;
        let ctype = ((m[6] >> 28) & 0x0F) as u8;
        let usize_val = (m[7] & 0x0FFF_FFFF) as u64;
        let offset = (m[9] as u64)
            .checked_mul(16)
            .ok_or_else(|| ArchiveError::Malformed("image offset overflow".into()))?;
        Ok((width, height, dxgi_format, ctype, csize, usize_val, offset))
    }

    fn read_entry_texture(&self, entry: &V2Entry) -> Result<RawTexture, ArchiveError> {
        let (width, height, dxgi_format, ctype, csize, usize_val, offset) =
            self.resolve_image_meta(entry)?;
        if csize > MAX_ENTRY_BYTES || usize_val > MAX_ENTRY_BYTES {
            return Err(ArchiveError::Malformed(
                "HashFS v2 texture size exceeds safety limit".into(),
            ));
        }
        let end = offset
            .checked_add(csize)
            .ok_or_else(|| ArchiveError::Malformed("HashFS v2 texture offset overflow".into()))?;
        if end > self.file_len {
            return Err(ArchiveError::Malformed(
                "HashFS v2 texture extends past EOF".into(),
            ));
        }
        let mut raw = vec![0u8; csize as usize];
        if !raw.is_empty() {
            let mut guard = self
                .file
                .lock()
                .map_err(|_| ArchiveError::Malformed("archive mutex poisoned".into()))?;
            guard.seek(SeekFrom::Start(offset))?;
            guard.read_exact(&mut raw)?;
        }
        let data = match ctype {
            0 => raw,
            1 => {
                if raw.len() >= 4 && raw[0..4] == [0x28, 0xB5, 0x2F, 0xFD] {
                    decompress_zstd_bounded(&raw, MAX_ENTRY_BYTES)?
                } else {
                    decompress_zlib_bounded(&raw, MAX_ENTRY_BYTES)?
                }
            }
            2 => decompress_zstd_bounded(&raw, MAX_ENTRY_BYTES)?,
            3 => {
                if raw.len() >= 2 && raw[0] == 0x04 && raw[1] == 0xFB {
                    decompress_gdeflate_bounded(&raw, MAX_ENTRY_BYTES)?
                } else {
                    decompress_zstd_bounded(&raw, MAX_ENTRY_BYTES)?
                }
            }
            other => {
                return Err(ArchiveError::Unsupported(format!(
                    "unsupported HashFS v2 texture compression {other}"
                )));
            }
        };
        Ok(RawTexture {
            width,
            height,
            dxgi_format,
            data,
        })
    }
}

impl ArchiveSource for HashFsV2Archive {
    fn read_texture(&self, path: &str) -> Result<RawTexture, ArchiveError> {
        let h = hash_path(path, self.salt);
        let entry = self
            .entries
            .get(&h)
            .ok_or_else(|| ArchiveError::NotFound(path.to_string()))?;
        if let Ok(tex) = self.read_entry_texture(entry) {
            return Ok(tex);
        }
        // Fallback for plain `.tobj` or direct `.dds` stored with tag 0x80
        let (is_dir, data) = self.read_entry_payload(entry)?;
        if is_dir {
            return Err(ArchiveError::NotFound(format!("path '{path}' is a directory")));
        }
        if data.starts_with(b"DDS ") {
            return Ok(RawTexture {
                width: 0,
                height: 0,
                dxgi_format: 0,
                data,
            });
        }
        let dds_path = parse_tobj_dds_path(&data)
            .ok_or_else(|| ArchiveError::Unsupported(format!("tobj has no dds ref: {path}")))?;
        let dds_bytes = self.read_file(&dds_path)?;
        Ok(RawTexture {
            width: 0,
            height: 0,
            dxgi_format: 0,
            data: dds_bytes,
        })
    }
    fn read_file(&self, path: &str) -> Result<Vec<u8>, ArchiveError> {
        let h = hash_path(path, self.salt);
        let entry = self
            .entries
            .get(&h)
            .ok_or_else(|| ArchiveError::NotFound(path.to_string()))?;
        let (is_dir, data) = self.read_entry_payload(entry)?;
        if is_dir {
            return Err(ArchiveError::NotFound(format!(
                "path '{path}' is a directory"
            )));
        }
        Ok(data)
    }

    fn list_dir(&self, path: &str) -> Result<Vec<DirEntry>, ArchiveError> {
        let h = hash_path(path, self.salt);
        let entry = self
            .entries
            .get(&h)
            .ok_or_else(|| ArchiveError::NotFound(path.to_string()))?;
        let (is_dir, data) = self.read_entry_payload(entry)?;
        if !is_dir {
            return Err(ArchiveError::Malformed(format!(
                "path '{path}' is not a directory"
            )));
        }
        if data.len() < 4 {
            return Err(ArchiveError::Malformed(
                "HashFS v2 directory payload too short".into(),
            ));
        }
        let count = read_u32_le(&data, 0)? as usize;
        let lengths_end = 4usize
            .checked_add(count)
            .ok_or_else(|| ArchiveError::Malformed("dir entry count overflow".into()))?;
        if lengths_end > data.len() {
            return Err(ArchiveError::Malformed(
                "HashFS v2 directory lengths truncated".into(),
            ));
        }
        let lengths = &data[4..lengths_end];
        let mut pos = lengths_end;
        let mut out = Vec::with_capacity(count);
        for &l in lengths {
            let len = l as usize;
            let end = pos
                .checked_add(len)
                .ok_or_else(|| ArchiveError::Malformed("dir name offset overflow".into()))?;
            if end > data.len() {
                return Err(ArchiveError::Malformed(
                    "HashFS v2 directory name truncated".into(),
                ));
            }
            let raw_name = std::str::from_utf8(&data[pos..end])
                .map_err(|_| ArchiveError::Malformed("dir name not UTF-8".into()))?;
            pos = end;
            if let Some(sub) = raw_name.strip_prefix('/') {
                out.push(DirEntry {
                    name: sub.to_string(),
                    is_dir: true,
                });
            } else {
                out.push(DirEntry {
                    name: raw_name.to_string(),
                    is_dir: false,
                });
            }
        }
        Ok(out)
    }
}

pub struct ZipModArchive {
    archive: Mutex<ZipArchive<File>>,
    file_index: HashMap<String, usize>,
    dir_index: HashMap<String, Vec<DirEntry>>,
}

impl ZipModArchive {
    fn open(file: File) -> Result<Self, ArchiveError> {
        let mut archive = ZipArchive::new(file)
            .map_err(|e| ArchiveError::Malformed(format!("invalid zip archive: {e}")))?;
        let mut file_index = HashMap::new();
        let mut dir_children: BTreeMap<String, BTreeMap<String, bool>> = BTreeMap::new();

        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| ArchiveError::Malformed(format!("zip entry error: {e}")))?;
            let is_dir = entry.is_dir();
            let entry_name = entry
                .name()
                .map_err(|e| ArchiveError::Malformed(format!("zip entry name error: {e}")))?;
            let norm = normalize_path(&entry_name);
            if norm.is_empty() {
                continue;
            }
            if !is_dir {
                file_index.insert(norm.clone(), i);
            }
            let parts: Vec<&str> = norm.split('/').collect();
            for depth in 0..parts.len() {
                let parent = if depth == 0 {
                    String::new()
                } else {
                    parts[..depth].join("/")
                };
                let child = parts[depth].to_string();
                let child_is_dir = depth + 1 < parts.len() || is_dir;
                let slot = dir_children.entry(parent).or_default();
                let prev = slot.get(&child).copied().unwrap_or(false);
                slot.insert(child, prev || child_is_dir);
            }
        }

        let dir_index = dir_children
            .into_iter()
            .map(|(k, map)| {
                let list = map
                    .into_iter()
                    .map(|(name, is_dir)| DirEntry { name, is_dir })
                    .collect();
                (k, list)
            })
            .collect();

        Ok(Self {
            archive: Mutex::new(archive),
            file_index,
            dir_index,
        })
    }
}

impl ArchiveSource for ZipModArchive {
    fn read_file(&self, path: &str) -> Result<Vec<u8>, ArchiveError> {
        let norm = normalize_path(path);
        let &idx = self
            .file_index
            .get(&norm)
            .ok_or_else(|| ArchiveError::NotFound(norm.clone()))?;
        let mut guard = self
            .archive
            .lock()
            .map_err(|_| ArchiveError::Malformed("zip mutex poisoned".into()))?;
        let entry = guard
            .by_index(idx)
            .map_err(|e| ArchiveError::Malformed(format!("zip read error: {e}")))?;
        let mut out = Vec::new();
        entry
            .take(MAX_ENTRY_BYTES + 1)
            .read_to_end(&mut out)
            .map_err(|e| ArchiveError::Malformed(format!("zip stream error: {e}")))?;
        if out.len() as u64 > MAX_ENTRY_BYTES {
            return Err(ArchiveError::Malformed(
                "zip entry exceeded safety limit".into(),
            ));
        }
        Ok(out)
    }

    fn list_dir(&self, path: &str) -> Result<Vec<DirEntry>, ArchiveError> {
        let norm = normalize_path(path);
        self.dir_index
            .get(&norm)
            .cloned()
            .ok_or(ArchiveError::NotFound(norm))
    }
}

pub struct DirSource {
    root: PathBuf,
    top_entries: BTreeSet<String>,
}

impl DirSource {
    pub fn new(root: PathBuf) -> Self {
        let mut top_entries = BTreeSet::new();
        if let Ok(rd) = fs::read_dir(&root) {
            for e in rd.flatten() {
                if let Some(name) = e.file_name().to_str() {
                    top_entries.insert(name.to_string());
                }
            }
        }
        Self { root, top_entries }
    }

    fn resolve_safe(&self, path: &str) -> Result<PathBuf, ArchiveError> {
        let norm = normalize_path(path);
        if norm.is_empty() {
            return Ok(self.root.clone());
        }
        let mut parts = norm.split('/');
        if let Some(first) = parts.next() {
            if !self.top_entries.contains(first) {
                return Err(ArchiveError::NotFound(path.to_string()));
            }
        }
        let mut out = self.root.clone();
        for seg in norm.split('/') {
            if seg.is_empty() || seg == "." || seg == ".." {
                return Err(ArchiveError::Malformed(format!(
                    "unsafe path segment in '{path}'"
                )));
            }
            out.push(seg);
        }
        Ok(out)
    }
}

impl ArchiveSource for DirSource {
    fn read_file(&self, path: &str) -> Result<Vec<u8>, ArchiveError> {
        let p = self.resolve_safe(path)?;
        if !p.is_file() {
            return Err(ArchiveError::NotFound(path.to_string()));
        }
        Ok(fs::read(p)?)
    }

    fn list_dir(&self, path: &str) -> Result<Vec<DirEntry>, ArchiveError> {
        let p = self.resolve_safe(path)?;
        if !p.is_dir() {
            return Err(ArchiveError::NotFound(path.to_string()));
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(p)? {
            let entry = entry?;
            if let Some(name) = entry.file_name().to_str() {
                let ft = entry.file_type()?;
                out.push(DirEntry {
                    name: name.to_string(),
                    is_dir: ft.is_dir(),
                });
            }
        }
        Ok(out)
    }
}

/// Opens a HashFS v1, HashFS v2, ZIP Mod `.scs`, or unpacked directory.
pub fn open_archive(path: &Path) -> Result<Box<dyn ArchiveSource>, ArchiveError> {
    if path.is_dir() {
        return Ok(Box::new(DirSource::new(path.to_path_buf())));
    }
    let mut file = File::open(path)?;
    let file_len = file.metadata()?.len();
    if file_len < 4 {
        return Err(ArchiveError::Malformed("archive file too short".into()));
    }
    let mut magic = [0u8; 6];
    let to_read = (file_len as usize).min(6);
    file.read_exact(&mut magic[..to_read])?;

    if &magic[0..4] == b"SCS#" {
        if to_read < 6 {
            return Err(ArchiveError::Malformed("truncated SCS# header".into()));
        }
        let ver = u16::from_le_bytes([magic[4], magic[5]]);
        match ver {
            1 => Ok(Box::new(HashFsV1Archive::open(file, file_len)?)),
            2 => Ok(Box::new(HashFsV2Archive::open(file, file_len)?)),
            _ => Err(ArchiveError::Unsupported(format!(
                "unsupported HashFS version {ver}"
            ))),
        }
    } else if magic[0..4] == [0x50, 0x4B, 0x03, 0x04] || magic[0..4] == [0x50, 0x4B, 0x05, 0x06] {
        file.seek(SeekFrom::Start(0))?;
        Ok(Box::new(ZipModArchive::open(file)?))
    } else {
        Err(ArchiveError::Malformed(
            "unknown archive magic (expected SCS# or ZIP PK)".into(),
        ))
    }
}

pub struct VirtualFs {
    mounts: Vec<Box<dyn ArchiveSource>>,
}

impl VirtualFs {
    pub fn new() -> Self {
        Self { mounts: Vec::new() }
    }

    pub fn mount(&mut self, source: Box<dyn ArchiveSource>) {
        self.mounts.push(source);
    }

    pub fn mount_path(&mut self, path: &Path) -> Result<(), ArchiveError> {
        let src = open_archive(path)?;
        self.mounts.push(src);
        Ok(())
    }

    /// Mounts a game root directory: first mounts official base/def/locale/dlc `.scs` archives
    /// (if present), then mounts the directory itself so unpacked overrides work seamlessly.
    pub fn mount_game_root(&mut self, path: &Path) -> Result<Vec<String>, ArchiveError> {
        let mut warnings = Vec::new();
        if path.is_file() {
            self.mount_path(path)?;
            return Ok(warnings);
        }
        if !path.is_dir() {
            return Err(ArchiveError::NotFound(format!(
                "source path not found: {}",
                path.display()
            )));
        }

        // Order: base.scs -> base_map.scs -> def.scs -> locale.scs -> dlc_*.scs -> unpacked directory
        let mut scs_files: Vec<(u8, String, PathBuf)> = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !fname.ends_with(".scs") && !fname.ends_with(".mp") {
                continue;
            }
            let prio = match fname {
                "base.scs" => 0,
                "base_map.scs" => 1,
                "base_share.scs" => 2,
                "def.scs" => 3,
                "locale.scs" => 4,
                _ if fname.starts_with("dlc_") => 5,
                _ => 6,
            };
            scs_files.push((prio, fname.to_string(), p));
        }
        scs_files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        for (_, fname, p) in scs_files {
            match open_archive(&p) {
                Ok(src) => self.mounts.push(src),
                Err(e) => warnings.push(format!("skipped archive {fname}: {e}")),
            }
        }

        // Unpacked directory takes precedence over .scs in the same root
        self.mounts.push(Box::new(DirSource::new(path.to_path_buf())));
        Ok(warnings)
    }

    pub fn read_file(&self, path: &str) -> Result<Vec<u8>, ArchiveError> {
        for mount in self.mounts.iter().rev() {
            if let Ok(bytes) = mount.read_file(path) {
                return Ok(bytes);
            }
        }
        Err(ArchiveError::NotFound(path.to_string()))
    }

    pub fn read_texture(&self, path: &str) -> Result<RawTexture, ArchiveError> {
        for mount in self.mounts.iter().rev() {
            if let Ok(tex) = mount.read_texture(path) {
                return Ok(tex);
            }
            if let Ok(tobj_bytes) = mount.read_file(path) {
                if let Some(dds_path) = parse_tobj_dds_path(&tobj_bytes) {
                    if let Ok(dds_bytes) = self.read_file(&dds_path) {
                        return Ok(RawTexture {
                            width: 0,
                            height: 0,
                            dxgi_format: 0,
                            data: dds_bytes,
                        });
                    }
                }
            }
        }
        Err(ArchiveError::NotFound(path.to_string()))
    }

    pub fn list_dir(&self, path: &str) -> Result<Vec<DirEntry>, ArchiveError> {
        let mut merged: BTreeMap<String, bool> = BTreeMap::new();
        let mut any_found = false;
        for mount in &self.mounts {
            if let Ok(entries) = mount.list_dir(path) {
                any_found = true;
                for e in entries {
                    let prev = merged.get(&e.name).copied().unwrap_or(false);
                    merged.insert(e.name, prev || e.is_dir);
                }
            }
        }
        if !any_found {
            return Err(ArchiveError::NotFound(path.to_string()));
        }
        Ok(merged
            .into_iter()
            .map(|(name, is_dir)| DirEntry { name, is_dir })
            .collect())
    }
}

impl Default for VirtualFs {
    fn default() -> Self {
        Self::new()
    }
}

fn collect_directory_tree(paths: &[String]) -> BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> {
    let mut dirs: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
    dirs.entry(String::new()).or_default();
    for p in paths {
        let norm = normalize_path(p);
        if norm.is_empty() {
            continue;
        }
        let parts: Vec<&str> = norm.split('/').collect();
        for depth in 0..parts.len() {
            let parent = if depth == 0 {
                String::new()
            } else {
                parts[..depth].join("/")
            };
            let child = parts[depth].to_string();
            let entry = dirs.entry(parent).or_default();
            if depth + 1 < parts.len() {
                entry.0.insert(child);
                let sub_path = parts[..=depth].join("/");
                dirs.entry(sub_path).or_default();
            } else {
                entry.1.insert(child);
            }
        }
    }
    dirs
}

/// Builds a valid HashFS v1 `.scs` archive in memory for deterministic testing.
/// Each tuple is `(relative_path, data, compress_with_zlib)`.
pub fn write_synthetic_hashfs_v1(entries: &[(&str, &[u8], bool)]) -> Result<Vec<u8>, ArchiveError> {
    let norm_paths: Vec<String> = entries.iter().map(|(p, _, _)| normalize_path(p)).collect();
    let dir_tree = collect_directory_tree(&norm_paths);

    // Header (20 bytes) + data blobs + entry table
    let mut out = vec![0u8; 32];
    struct Record {
        hash: u64,
        offset: u64,
        flags: u32,
        size: u32,
        csize: u32,
    }
    let mut records = Vec::new();

    for (dir_path, (subdirs, files)) in &dir_tree {
        let mut lines = Vec::new();
        for sd in subdirs {
            lines.push(format!("*{sd}"));
        }
        for f in files {
            lines.push(f.clone());
        }
        let payload = lines.join("\n").into_bytes();
        let offset = out.len() as u64;
        out.extend_from_slice(&payload);
        records.push(Record {
            hash: cityhash64(dir_path.as_bytes()),
            offset,
            flags: 0x01,
            size: payload.len() as u32,
            csize: payload.len() as u32,
        });
    }

    for (path, data, compress) in entries {
        let norm = normalize_path(path);
        let offset = out.len() as u64;
        let (blob, flags) = if *compress {
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
            enc.write_all(data)?;
            let compressed = enc.finish()?;
            (compressed, 0x02u32)
        } else {
            (data.to_vec(), 0x00u32)
        };
        out.extend_from_slice(&blob);
        records.push(Record {
            hash: cityhash64(norm.as_bytes()),
            offset,
            flags,
            size: data.len() as u32,
            csize: blob.len() as u32,
        });
    }

    records.sort_by_key(|r| r.hash);
    let table_start = out.len() as u32;
    for r in &records {
        out.extend_from_slice(&r.hash.to_le_bytes());
        out.extend_from_slice(&r.offset.to_le_bytes());
        out.extend_from_slice(&r.flags.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // crc
        out.extend_from_slice(&r.size.to_le_bytes());
        out.extend_from_slice(&r.csize.to_le_bytes());
    }

    out[0..4].copy_from_slice(b"SCS#");
    out[4..6].copy_from_slice(&1u16.to_le_bytes());
    out[6..8].copy_from_slice(&0u16.to_le_bytes());
    out[8..12].copy_from_slice(b"CITY");
    out[12..16].copy_from_slice(&(records.len() as u32).to_le_bytes());
    out[16..20].copy_from_slice(&table_start.to_le_bytes());
    Ok(out)
}

fn compress_bytes(data: &[u8], kind: CompressionKind) -> Result<(Vec<u8>, u8), ArchiveError> {
    match kind {
        CompressionKind::None => Ok((data.to_vec(), 0)),
        CompressionKind::Zlib => {
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
            enc.write_all(data)?;
            Ok((enc.finish()?, 1))
        }
        CompressionKind::Zstd => {
            let compressed = zstd::bulk::compress(data, 3)
                .map_err(|e| ArchiveError::Malformed(format!("zstd compress failed: {e}")))?;
            Ok((compressed, 2))
        }
    }
}

/// Builds a valid HashFS v2 (ETS2 1.50+) `.scs` archive in memory for deterministic testing.
pub fn write_synthetic_hashfs_v2(
    entries: &[(&str, &[u8], CompressionKind)],
    table_compression: CompressionKind,
) -> Result<Vec<u8>, ArchiveError> {
    let norm_paths: Vec<String> = entries.iter().map(|(p, _, _)| normalize_path(p)).collect();
    let dir_tree = collect_directory_tree(&norm_paths);

    // Reserve 64-byte header (16-byte aligned start for payload blobs)
    let mut out = vec![0u8; 64];
    let mut meta_words: Vec<u32> = Vec::new();
    let mut entry_recs: Vec<(u64, u32, u16, u16)> = Vec::new();

    let align16 = |buf: &mut Vec<u8>| {
        let rem = buf.len() % 16;
        if rem != 0 {
            buf.resize(buf.len() + (16 - rem), 0);
        }
    };

    for (dir_path, (subdirs, files)) in &dir_tree {
        let mut names: Vec<String> = Vec::new();
        for sd in subdirs {
            names.push(format!("/{sd}"));
        }
        for f in files {
            names.push(f.clone());
        }
        let mut payload = Vec::new();
        payload.extend_from_slice(&(names.len() as u32).to_le_bytes());
        for nm in &names {
            payload.push(nm.len() as u8);
        }
        for nm in &names {
            payload.extend_from_slice(nm.as_bytes());
        }

        align16(&mut out);
        let offset_blocks = (out.len() / 16) as u32;
        out.extend_from_slice(&payload);

        let meta_idx = meta_words.len() as u32;
        let csize_word = payload.len() as u32; // ctype = 0
        meta_words.push(0x8100_0001);
        meta_words.push(csize_word);
        meta_words.push(payload.len() as u32);
        meta_words.push(0);
        meta_words.push(offset_blocks);

        entry_recs.push((cityhash64(dir_path.as_bytes()), meta_idx, 1, 0x0005));
    }

    for (path, data, ckind) in entries {
        let norm = normalize_path(path);
        let (blob, ctype) = compress_bytes(data, *ckind)?;
        align16(&mut out);
        let offset_blocks = (out.len() / 16) as u32;
        out.extend_from_slice(&blob);

        let meta_idx = meta_words.len() as u32;
        let csize_word = ((ctype as u32) << 28) | (blob.len() as u32 & 0x0FFF_FFFF);
        meta_words.push(0x8000_0001);
        meta_words.push(csize_word);
        meta_words.push(data.len() as u32 & 0x0FFF_FFFF);
        meta_words.push(0);
        meta_words.push(offset_blocks);

        entry_recs.push((cityhash64(norm.as_bytes()), meta_idx, 1, 0x0004));
    }

    entry_recs.sort_by_key(|r| r.0);

    let mut raw_entry_table = Vec::with_capacity(entry_recs.len() * 16);
    for (h, midx, mcnt, flags) in &entry_recs {
        raw_entry_table.extend_from_slice(&h.to_le_bytes());
        raw_entry_table.extend_from_slice(&midx.to_le_bytes());
        raw_entry_table.extend_from_slice(&mcnt.to_le_bytes());
        raw_entry_table.extend_from_slice(&flags.to_le_bytes());
    }

    let mut raw_meta_table = Vec::with_capacity(meta_words.len() * 4);
    for w in &meta_words {
        raw_meta_table.extend_from_slice(&w.to_le_bytes());
    }

    let (enc_entries, _) = compress_bytes(&raw_entry_table, table_compression)?;
    let (enc_meta, _) = compress_bytes(&raw_meta_table, table_compression)?;

    align16(&mut out);
    let entry_table_start = out.len() as u64;
    out.extend_from_slice(&enc_entries);

    align16(&mut out);
    let meta_table_start = out.len() as u64;
    out.extend_from_slice(&enc_meta);

    out[0..4].copy_from_slice(b"SCS#");
    out[4..6].copy_from_slice(&2u16.to_le_bytes());
    out[6..8].copy_from_slice(&0u16.to_le_bytes());
    out[8..12].copy_from_slice(b"CITY");
    out[12..16].copy_from_slice(&(entry_recs.len() as u32).to_le_bytes());
    out[16..20].copy_from_slice(&(enc_entries.len() as u32).to_le_bytes());
    out[20..24].copy_from_slice(&(meta_words.len() as u32).to_le_bytes());
    out[24..28].copy_from_slice(&(enc_meta.len() as u32).to_le_bytes());
    out[28..36].copy_from_slice(&entry_table_start.to_le_bytes());
    out[36..44].copy_from_slice(&meta_table_start.to_le_bytes());

    Ok(out)
}

/// Builds a standard ZIP-based Mod `.scs` archive in memory for testing.
pub fn write_synthetic_zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, ArchiveError> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (path, data) in entries {
            let norm = normalize_path(path);
            zw.start_file(norm, opts)
                .map_err(|e| ArchiveError::Malformed(format!("zip write error: {e}")))?;
            zw.write_all(data)?;
        }
        zw.finish()
            .map_err(|e| ArchiveError::Malformed(format!("zip finish error: {e}")))?;
    }
    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashfs_v2_resolves_multi_descriptor_0x80_and_0x06_pointer() {
        let dir = tempfile::TempDir::new().unwrap();
        let scs_path = dir.path().join("multi_desc_v2.scs");

        let payload = b"\x15gmP_synthetic_pmg_payload_bytes_0123456789";
        let (blob, ctype) = compress_bytes(payload, CompressionKind::Zlib).unwrap();

        let mut out = vec![0u8; 64];
        let offset_blocks = (out.len() / 16) as u32;
        out.extend_from_slice(&blob);
        while out.len() % 16 != 0 {
            out.push(0);
        }

        // Meta words simulating real ETS2 1.50+ PMG entry:
        // [0] = padding word, [1] = 0x80 | pidx(3), [2] = 0x06 | 7,
        // [3..7] = 4-word payload record (csize, usize, 0, offset/16)
        let base_idx = 1u32;
        let ptr_idx = 3u32;
        let csize_word = ((ctype as u32) << 28) | (blob.len() as u32 & 0x0FFF_FFFF);
        let meta_words: Vec<u32> = vec![
            0,
            0x8000_0000 | ptr_idx,
            0x0600_0000 | (ptr_idx + 4),
            csize_word,
            payload.len() as u32,
            0,
            offset_blocks,
        ];

        let hash = cityhash64(b"prefab/test.pmg");
        let mut raw_entry = Vec::new();
        raw_entry.extend_from_slice(&hash.to_le_bytes());
        raw_entry.extend_from_slice(&base_idx.to_le_bytes());
        raw_entry.extend_from_slice(&2u16.to_le_bytes());
        raw_entry.extend_from_slice(&0u16.to_le_bytes());

        let mut raw_meta = Vec::new();
        for w in &meta_words {
            raw_meta.extend_from_slice(&w.to_le_bytes());
        }

        let (enc_entries, _) = compress_bytes(&raw_entry, CompressionKind::Zlib).unwrap();
        let (enc_meta, _) = compress_bytes(&raw_meta, CompressionKind::Zlib).unwrap();
        let entry_start = out.len() as u64;
        out.extend_from_slice(&enc_entries);
        let meta_start = out.len() as u64;
        out.extend_from_slice(&enc_meta);

        out[0..4].copy_from_slice(b"SCS#");
        out[4..6].copy_from_slice(&2u16.to_le_bytes());
        out[6..8].copy_from_slice(&0u16.to_le_bytes());
        out[8..12].copy_from_slice(b"CITY");
        out[12..16].copy_from_slice(&1u32.to_le_bytes());
        out[16..20].copy_from_slice(&(enc_entries.len() as u32).to_le_bytes());
        out[20..24].copy_from_slice(&(meta_words.len() as u32).to_le_bytes());
        out[24..28].copy_from_slice(&(enc_meta.len() as u32).to_le_bytes());
        out[28..36].copy_from_slice(&entry_start.to_le_bytes());
        out[36..44].copy_from_slice(&meta_start.to_le_bytes());

        fs::write(&scs_path, &out).unwrap();
        let arc = open_archive(&scs_path).unwrap();
        assert_eq!(arc.read_file("prefab/test.pmg").unwrap(), payload);
    }

    #[test]
    fn gdeflate_single_tile_expected_total_does_not_overcount_by_64k() {
        // DirectStorage GDeflate header: magic 0x04 0xFB, num_tiles=1, last_tile_uncompressed=100
        let mut raw = Vec::new();
        raw.extend_from_slice(&[0x04, 0xFB]);
        raw.extend_from_slice(&1u16.to_le_bytes());
        let bitfield: u32 = 100u32 << 2;
        raw.extend_from_slice(&bitfield.to_le_bytes());
        // Tile offset table (1 tile, compressed_size=0) - malformed payload after header
        raw.extend_from_slice(&0u32.to_le_bytes());

        // With limit=100, a single tile of 100 bytes must succeed (not falsely compute 65636 > 100).
        let out = decompress_gdeflate_bounded(&raw, 100)
            .expect("single-tile GDeflate (100 bytes) must fit within limit=100");
        assert_eq!(out.len(), 100);

        // And with limit=99, it must be rejected for exceeding the limit.
        let err = decompress_gdeflate_bounded(&raw, 99).unwrap_err();
        assert!(
            format!("{err}").contains("exceeds limit"),
            "expected exceeds limit error for limit=99, got: {err}"
        );
    }

    #[test]
    fn poisoned_mutex_returns_malformed_error_without_panic_or_deadlock() {
        let dir = tempfile::TempDir::new().unwrap();

        // HashFS v1 (read_entry_raw)
        let v1_path = dir.path().join("v1.scs");
        let v1_bytes = write_synthetic_hashfs_v1(&[("def/test.sii", b"hello-v1", false)]).unwrap();
        fs::write(&v1_path, v1_bytes).unwrap();
        let v1_file = File::open(&v1_path).unwrap();
        let v1_len = v1_file.metadata().unwrap().len();
        let v1_arc = HashFsV1Archive::open(v1_file, v1_len).unwrap();
        std::thread::scope(|s| {
            let res = s
                .spawn(|| {
                    let _guard = v1_arc.file.lock().unwrap();
                    panic!("intentional v1 poison");
                })
                .join();
            assert!(res.is_err());
        });
        for _ in 0..2 {
            match v1_arc.read_file("def/test.sii") {
                Err(ArchiveError::Malformed(msg)) => {
                    assert!(
                        msg.contains("archive mutex poisoned"),
                        "unexpected v1 error message: {msg}"
                    );
                }
                other => panic!("expected Malformed error for poisoned v1 mutex, got: {other:?}"),
            }
        }

        // HashFS v2 (read_entry_payload and read_texture)
        let v2_path = dir.path().join("v2.scs");
        let v2_bytes = write_synthetic_hashfs_v2(
            &[("def/test.sii", b"hello-v2", CompressionKind::None)],
            CompressionKind::None,
        )
        .unwrap();
        fs::write(&v2_path, v2_bytes).unwrap();
        let v2_file = File::open(&v2_path).unwrap();
        let v2_len = v2_file.metadata().unwrap().len();
        let v2_arc = HashFsV2Archive::open(v2_file, v2_len).unwrap();
        std::thread::scope(|s| {
            let res = s
                .spawn(|| {
                    let _guard = v2_arc.file.lock().unwrap();
                    panic!("intentional v2 poison");
                })
                .join();
            assert!(res.is_err());
        });
        for _ in 0..2 {
            match v2_arc.read_file("def/test.sii") {
                Err(ArchiveError::Malformed(msg)) => {
                    assert!(
                        msg.contains("archive mutex poisoned"),
                        "unexpected v2 error message: {msg}"
                    );
                }
                other => panic!("expected Malformed error for poisoned v2 mutex, got: {other:?}"),
            }
        }
        match v2_arc.read_texture("def/test.sii") {
            Err(ArchiveError::Malformed(msg)) => {
                assert!(
                    msg.contains("archive mutex poisoned"),
                    "unexpected v2 texture error message: {msg}"
                );
            }
            other => {
                panic!("expected Malformed error for poisoned v2 texture mutex, got: {other:?}")
            }
        }

        // ZIP mod archive (ZipModArchive::read_file)
        let zip_path = dir.path().join("mod.scs");
        let zip_bytes = write_synthetic_zip(&[("def/test.sii", b"hello-zip")]).unwrap();
        fs::write(&zip_path, zip_bytes).unwrap();
        let zip_file = File::open(&zip_path).unwrap();
        let zip_arc = ZipModArchive::open(zip_file).unwrap();
        std::thread::scope(|s| {
            let res = s
                .spawn(|| {
                    let _guard = zip_arc.archive.lock().unwrap();
                    panic!("intentional zip poison");
                })
                .join();
            assert!(res.is_err());
        });
        for _ in 0..2 {
            match zip_arc.read_file("def/test.sii") {
                Err(ArchiveError::Malformed(msg)) => {
                    assert!(
                        msg.contains("zip mutex poisoned"),
                        "unexpected zip error message: {msg}"
                    );
                }
                other => {
                    panic!("expected Malformed error for poisoned zip mutex, got: {other:?}")
                }
            }
        }
    }
}
