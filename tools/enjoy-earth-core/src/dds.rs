use std::io::Cursor;

use image::{ImageFormat, RgbaImage};

use crate::hashfs::RawTexture;
use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PixelEncoding {
    Bgra8 { preserve_alpha_x8: bool },
    Rgba8,
    Bc1,
    Bc3,
    Bc4,
    Bc5,
    Bc7,
}

fn encoding_from_dxgi(dxgi: u32) -> Option<PixelEncoding> {
    match dxgi {
        87 | 90 | 91 => Some(PixelEncoding::Bgra8 {
            preserve_alpha_x8: false,
        }),
        88 | 93 => Some(PixelEncoding::Bgra8 {
            preserve_alpha_x8: true,
        }),
        28 | 29 => Some(PixelEncoding::Rgba8),
        70..=72 => Some(PixelEncoding::Bc1),
        76..=78 => Some(PixelEncoding::Bc3),
        79..=81 => Some(PixelEncoding::Bc4),
        82..=84 => Some(PixelEncoding::Bc5),
        97..=99 => Some(PixelEncoding::Bc7),
        _ => None,
    }
}

fn parse_standard_dds(bytes: &[u8]) -> Result<(u32, u32, PixelEncoding, &[u8]), CoreError> {
    if bytes.len() < 128 || &bytes[0..4] != b"DDS " {
        return Err(CoreError::Archive("invalid DDS header".into()));
    }
    let height = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let width = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    let pf_flags = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
    let fourcc = &bytes[84..88];
    let rgb_bits = u32::from_le_bytes(bytes[88..92].try_into().unwrap());
    let r_mask = u32::from_le_bytes(bytes[92..96].try_into().unwrap());

    if (pf_flags & 0x04) != 0 && fourcc == b"DX10" {
        if bytes.len() < 148 {
            return Err(CoreError::Archive("truncated DDS DX10 header".into()));
        }
        let dxgi = u32::from_le_bytes(bytes[128..132].try_into().unwrap());
        let enc = encoding_from_dxgi(dxgi).ok_or_else(|| {
            CoreError::Archive(format!("unsupported DDS DX10 DXGI format {dxgi}"))
        })?;
        return Ok((width, height, enc, &bytes[148..]));
    }

    let enc = if (pf_flags & 0x04) != 0 {
        match fourcc {
            b"DXT1" => PixelEncoding::Bc1,
            b"DXT4" | b"DXT5" => PixelEncoding::Bc3,
            b"ATI1" | b"BC4U" => PixelEncoding::Bc4,
            b"ATI2" | b"BC5U" => PixelEncoding::Bc5,
            other => {
                return Err(CoreError::Archive(format!(
                    "unsupported DDS FourCC {:?}",
                    String::from_utf8_lossy(other)
                )));
            }
        }
    } else if rgb_bits == 32 {
        if r_mask == 0x00FF_0000 {
            PixelEncoding::Bgra8 {
                preserve_alpha_x8: (pf_flags & 0x01) == 0,
            }
        } else {
            PixelEncoding::Rgba8
        }
    } else {
        return Err(CoreError::Archive(format!(
            "unsupported uncompressed DDS bit depth {rgb_bits}"
        )));
    };

    Ok((width, height, enc, &bytes[128..]))
}

/// Decodes D3D12 256-byte row-pitch aligned or tightly packed mip0 rows into a tight buffer.
fn unpad_rows<'a>(
    src: &'a [u8],
    row_bytes: usize,
    row_count: usize,
    buf: &'a mut Vec<u8>,
) -> Result<&'a [u8], CoreError> {
    if row_count == 0 || row_bytes == 0 {
        return Err(CoreError::Archive("empty texture dimensions".into()));
    }
    let aligned_pitch = (row_bytes + 255) & !255;
    let padded_min = aligned_pitch
        .checked_mul(row_count.saturating_sub(1))
        .and_then(|v| v.checked_add(row_bytes))
        .unwrap_or(usize::MAX);
    let tight_total = row_bytes
        .checked_mul(row_count)
        .ok_or_else(|| CoreError::Archive("texture size overflow".into()))?;

    if aligned_pitch > row_bytes && src.len() >= padded_min {
        buf.clear();
        buf.reserve(tight_total);
        for r in 0..row_count {
            let start = r * aligned_pitch;
            buf.extend_from_slice(&src[start..start + row_bytes]);
        }
        return Ok(buf.as_slice());
    }
    if src.len() >= tight_total {
        return Ok(&src[..tight_total]);
    }
    Err(CoreError::Archive(format!(
        "texture data truncated: need {tight_total} bytes, got {}",
        src.len()
    )))
}

fn bgra_u32_to_rgba_bytes(pixels: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels.len() * 4);
    for &px in pixels {
        let [b, g, r, a] = px.to_le_bytes();
        out.extend_from_slice(&[r, g, b, a]);
    }
    out
}

/// Decodes a `RawTexture` (either HashFS v2 mipmap payload or standard `.dds`) into `RgbaImage`.
pub fn decode_raw_texture(tex: &RawTexture) -> Result<RgbaImage, CoreError> {
    let (w, h, enc, payload) = if tex.data.starts_with(b"DDS ") {
        parse_standard_dds(&tex.data)?
    } else {
        let enc = encoding_from_dxgi(tex.dxgi_format).ok_or_else(|| {
            CoreError::Archive(format!(
                "unsupported HashFS v2 texture DXGI format {}",
                tex.dxgi_format
            ))
        })?;
        (tex.width, tex.height, enc, tex.data.as_slice())
    };

    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return Err(CoreError::Archive(format!(
            "invalid texture dimensions {w}x{h}"
        )));
    }
    let width = w as usize;
    let height = h as usize;
    let mut scratch = Vec::new();

    let rgba = match enc {
        PixelEncoding::Bgra8 { preserve_alpha_x8 } => {
            let tight = unpad_rows(payload, width * 4, height, &mut scratch)?;
            let mut has_non_opaque_non_zero_alpha = false;
            if preserve_alpha_x8 {
                has_non_opaque_non_zero_alpha = tight.chunks_exact(4).any(|c| c[3] != 0);
            }
            let mut out = Vec::with_capacity(width * height * 4);
            for px in tight.chunks_exact(4) {
                let a = if preserve_alpha_x8 && !has_non_opaque_non_zero_alpha {
                    255
                } else {
                    px[3]
                };
                out.extend_from_slice(&[px[2], px[1], px[0], a]);
            }
            out
        }
        PixelEncoding::Rgba8 => {
            let tight = unpad_rows(payload, width * 4, height, &mut scratch)?;
            tight.to_vec()
        }
        PixelEncoding::Bc1 | PixelEncoding::Bc4 => {
            let bx = width.div_ceil(4);
            let by = height.div_ceil(4);
            let tight = unpad_rows(payload, bx * 8, by, &mut scratch)?;
            let mut decoded = vec![0u32; width * height];
            let res = match enc {
                PixelEncoding::Bc1 => texture2ddecoder::decode_bc1(tight, width, height, &mut decoded),
                _ => texture2ddecoder::decode_bc4(tight, width, height, &mut decoded),
            };
            res.map_err(|e| CoreError::Archive(format!("BCn decode error: {e}")))?;
            bgra_u32_to_rgba_bytes(&decoded)
        }
        PixelEncoding::Bc3 | PixelEncoding::Bc5 | PixelEncoding::Bc7 => {
            let bx = width.div_ceil(4);
            let by = height.div_ceil(4);
            let tight = unpad_rows(payload, bx * 16, by, &mut scratch)?;
            let mut decoded = vec![0u32; width * height];
            let res = match enc {
                PixelEncoding::Bc3 => texture2ddecoder::decode_bc3(tight, width, height, &mut decoded),
                PixelEncoding::Bc5 => texture2ddecoder::decode_bc5(tight, width, height, &mut decoded),
                _ => texture2ddecoder::decode_bc7(tight, width, height, &mut decoded),
            };
            res.map_err(|e| CoreError::Archive(format!("BCn decode error: {e}")))?;
            bgra_u32_to_rgba_bytes(&decoded)
        }
    };

    RgbaImage::from_raw(w, h, rgba)
        .ok_or_else(|| CoreError::Archive("failed to construct RgbaImage".into()))
}

/// Encodes an `RgbaImage` as lossless WebP bytes.
pub fn encode_rgba_to_webp(img: &RgbaImage) -> Result<Vec<u8>, CoreError> {
    let mut cursor = Cursor::new(Vec::new());
    img.write_to(&mut cursor, ImageFormat::WebP)
        .map_err(|e| CoreError::Protocol(format!("WebP encode failed: {e}")))?;
    Ok(cursor.into_inner())
}
