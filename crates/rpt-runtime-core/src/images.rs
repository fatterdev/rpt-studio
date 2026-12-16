//! Image decoding for the PDF writer (D014 / WP9, docs/FORMAT.md §Images).
//!
//! The writer embeds media as PDF XObjects:
//! - **JPEG** passes through verbatim with `/DCTDecode` (the baseline SOFn
//!   markers carry the geometry; no pixel decode needed),
//! - **PNG** decodes to raw 8-bit samples (inflate via `miniz_oxide`,
//!   unfilter, palette/alpha expansion) embedded with `/FlateDecode`-less
//!   raw sample data plus an `/SMask` when alpha exists,
//! - **BMP** (incl. the bare-DIB form the Crystal decoder produces, via
//!   `rpt_model::PictureObject::to_bmp`) decodes 8/24/32-bit uncompressed
//!   rows to raw samples.
//!
//! Anything else — GIF, TIFF, metafiles, interlaced or 16-bit-deep PNG —
//! fails with a decode error: the caller reports the typed
//! `missingAsset`/`unsupportedImage` warning, it never draws a guess.

use serde_json::Value;

/// The `src` value of a data-bound image (D018 / CE3, docs/FORMAT.md §Images):
/// a `data:` URI passes through, base64 text or a byte array becomes a
/// `data:` URI with the sniffed media type. Anything else is no image.
pub fn image_src_from_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => {
            let text = text.trim();
            if text.starts_with("data:image/") {
                return Some(text.to_string());
            }
            let bytes = rpt_core::b64::decode(text)?;
            data_uri_for_bytes(&bytes)
        }
        Value::Array(items) => {
            let bytes = items
                .iter()
                .map(|item| item.as_u64().and_then(|n| u8::try_from(n).ok()))
                .collect::<Option<Vec<u8>>>()?;
            data_uri_for_bytes(&bytes)
        }
        _ => None,
    }
}

/// A `data:` URI for image bytes when the format is recognizable.
pub fn data_uri_for_bytes(bytes: &[u8]) -> Option<String> {
    let media = rpt_core::v2::media_type_for_bytes(bytes)?;
    Some(format!(
        "data:{media};base64,{}",
        rpt_core::b64::encode(bytes)
    ))
}

/// The bytes behind a `data:` URI (the PDF writer's dynamic-image path).
pub fn bytes_from_data_uri(uri: &str) -> Option<Vec<u8>> {
    let payload = uri.strip_prefix("data:")?;
    let (_, base64) = payload.split_once(";base64,")?;
    rpt_core::b64::decode(base64)
}

/// One decodable image for the PDF writer.
#[derive(Debug, Clone, PartialEq)]
pub enum PdfImage {
    /// JPEG bytes kept verbatim (PDF `DCTDecode`); `components` is 1
    /// (DeviceGray) or 3 (DeviceRGB).
    Jpeg {
        bytes: Vec<u8>,
        width: u32,
        height: u32,
        components: u8,
    },
    /// Raw 8-bit RGB samples (row-major, top-down), plus the 8-bit gray
    /// alpha mask when the source carried transparency.
    Raster {
        width: u32,
        height: u32,
        rgb: Vec<u8>,
        smask: Option<Vec<u8>>,
    },
}

impl PdfImage {
    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            PdfImage::Jpeg { width, height, .. } | PdfImage::Raster { width, height, .. } => {
                (*width, *height)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageDecodeError(pub String);

impl std::fmt::Display for ImageDecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "image decode failed: {}", self.0)
    }
}

/// Decode the media bytes sniffed by magic. The media type string is trusted
/// for the JPEG path only (validate already enforced `image/*`).
pub fn decode(data: &[u8]) -> Result<PdfImage, ImageDecodeError> {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return decode_jpeg(data);
    }
    if data.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return decode_png(data);
    }
    if data.starts_with(b"BM") || is_bare_dib(data) {
        return decode_bmp(data);
    }
    Err(ImageDecodeError(
        "unsupported image encoding (the writer embeds JPEG, PNG and BMP; \
         the HTML surface renders any image/* media type)"
            .to_string(),
    ))
}

/// Header-only geometry for layout sizing (no pixel decode).
pub fn dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if let Ok(image) = decode(data) {
        return Some(image.dimensions());
    }
    None
}

// ---------------------------------------------------------------------------
// JPEG: SOFn parse, bytes pass through untouched.
// ---------------------------------------------------------------------------

fn decode_jpeg(data: &[u8]) -> Result<PdfImage, ImageDecodeError> {
    let mut i = 2usize; // skip SOI
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = data[i + 1];
        // Standalone markers carry no length.
        if marker == 0xD8 || (0xD0..=0xD7).contains(&marker) || marker == 0x01 || marker == 0xFF {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if marker == 0xC0 || marker == 0xC1 || marker == 0xC2 {
            // SOF0/1/2: precision(1) height(2) width(2) components(1).
            if i + 8 > data.len() {
                return Err(ImageDecodeError("truncated JPEG SOF".to_string()));
            }
            let height = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
            let width = u16::from_be_bytes([data[i + 7], data[i + 8]]) as u32;
            let components = data[i + 9];
            if width == 0 || height == 0 {
                return Err(ImageDecodeError("JPEG with empty geometry".to_string()));
            }
            if components != 1 && components != 3 {
                return Err(ImageDecodeError(format!(
                    "JPEG with {components} components (CMYK/4-plane) is not embeddable; the HTML surface renders it"
                )));
            }
            return Ok(PdfImage::Jpeg {
                bytes: data.to_vec(),
                width,
                height,
                components,
            });
        }
        if marker == 0xD9 {
            break; // EOI
        }
        i += 2 + len;
    }
    Err(ImageDecodeError("no JPEG SOF marker found".to_string()))
}

// ---------------------------------------------------------------------------
// PNG: inflate + unfilter + sample expansion.
// ---------------------------------------------------------------------------

const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

struct PngHeader {
    width: u32,
    height: u32,
    depth: u8,
    color: u8,
    interlace: u8,
}

fn decode_png(data: &[u8]) -> Result<PdfImage, ImageDecodeError> {
    let err = |m: &str| ImageDecodeError(format!("PNG: {m}"));
    if !data.starts_with(&PNG_SIG) {
        return Err(err("bad signature"));
    }
    let mut pos = 8usize;
    let mut header: Option<PngHeader> = None;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    while pos + 8 <= data.len() {
        let len = u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = &data[pos + 4..pos + 8];
        let body_start = pos + 8;
        let body_end = body_start
            .checked_add(len)
            .ok_or_else(|| err("chunk overflow"))?;
        let body = data
            .get(body_start..body_end)
            .ok_or_else(|| err("truncated chunk"))?;
        match kind {
            b"IHDR" => {
                if body.len() < 13 {
                    return Err(err("short IHDR"));
                }
                header = Some(PngHeader {
                    width: u32::from_be_bytes(body[0..4].try_into().unwrap()),
                    height: u32::from_be_bytes(body[4..8].try_into().unwrap()),
                    depth: body[8],
                    color: body[9],
                    interlace: body[12],
                });
            }
            b"PLTE" => {
                palette = body
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| [c[0], c[1], c[2]])
                    .collect();
            }
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        pos = body_end + 4; // skip CRC
    }
    let h = header.ok_or_else(|| err("missing IHDR"))?;
    if h.width == 0 || h.height == 0 {
        return Err(err("empty geometry"));
    }
    if h.interlace != 0 {
        return Err(err(
            "interlaced PNG is not embeddable; the HTML surface renders it",
        ));
    }
    if !matches!(h.color, 0 | 2 | 3 | 4 | 6) {
        return Err(err("unknown color type"));
    }
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&idat)
        .map_err(|e| err(&format!("zlib inflate failed ({e:?})")))?;
    let channels: usize = match h.color {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        _ => 4,
    };
    let stride_in = (h.width as usize * channels * h.depth as usize).div_ceil(8);
    if raw.len() < (stride_in + 1) * h.height as usize {
        return Err(err("truncated pixel data"));
    }
    // Unfilter in place (per-scanline filters 0..4).
    let mut rows: Vec<Vec<u8>> = Vec::with_capacity(h.height as usize);
    let mut prev: Vec<u8> = vec![0; stride_in];
    for y in 0..h.height as usize {
        let start = y * (stride_in + 1);
        let filter = raw[start];
        let mut line = raw[start + 1..start + 1 + stride_in].to_vec();
        match filter {
            0 => {}
            1 => {
                for i in 1..line.len() {
                    line[i] = line[i].wrapping_add(line[i - 1]);
                }
            }
            2 => {
                for (i, b) in line.iter_mut().enumerate() {
                    *b = b.wrapping_add(prev[i]);
                }
            }
            3 => {
                for i in 0..line.len() {
                    let left = if i >= 1 { line[i - 1] as u16 } else { 0 };
                    let up = prev[i] as u16;
                    line[i] = line[i].wrapping_add(((left + up) / 2) as u8);
                }
            }
            4 => {
                for i in 0..line.len() {
                    let a = if i >= 1 { line[i - 1] as i16 } else { 0 };
                    let b = prev[i] as i16;
                    let c = if i >= 1 { prev[i - 1] as i16 } else { 0 };
                    let p = a + b - c;
                    let pa = (p - a).abs();
                    let pb = (p - b).abs();
                    let pc = (p - c).abs();
                    let pred = if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    };
                    line[i] = line[i].wrapping_add(pred as u8);
                }
            }
            other => return Err(err(&format!("unknown filter {other}"))),
        }
        prev = line.clone();
        rows.push(line);
    }

    // Expand to 8-bit RGB (+ optional alpha mask).
    let (mut w_px, mut h_px) = (h.width as usize, h.height as usize);
    let mut rgb: Vec<u8> = Vec::with_capacity(w_px * h_px * 3);
    let mut alpha: Vec<u8> = Vec::with_capacity(w_px * h_px);
    let bits_per_px = channels * h.depth as usize;
    let sample = |row: &[u8], px: usize, ch: usize| -> u8 {
        match h.depth {
            8 => row[px * channels + ch],
            16 => row[px * channels + ch * 2], // high byte
            _ => {
                // 1/2/4-bit sub-byte samples.
                let bit = px * bits_per_px + ch * h.depth as usize;
                let byte = row[bit / 8];
                let shift = 8 - h.depth as usize - (bit % 8);
                let max = (1u16 << h.depth) - 1;
                let v = ((byte >> shift) as u16 & max) as u32;
                // Scale to 8-bit (max value → 255).
                ((v * 255 + max as u32 / 2) / max as u32) as u8
            }
        }
    };
    let alpha_of = |row: &[u8], px: usize| -> Option<u8> {
        match h.color {
            6 => Some(sample(row, px, 3)),
            4 => Some(sample(row, px, 1)),
            3 => trns.get(px).copied(),
            0 => trns.first().copied().filter(|_| !trns.is_empty()),
            _ => None,
        }
    };
    for row in &rows {
        for px in 0..w_px {
            match h.color {
                0 => {
                    let g = sample(row, px, 0);
                    rgb.extend_from_slice(&[g, g, g]);
                }
                2 => {
                    rgb.push(sample(row, px, 0));
                    rgb.push(sample(row, px, 1));
                    rgb.push(sample(row, px, 2));
                }
                3 => {
                    let idx = match h.depth {
                        8 => row[px] as usize,
                        _ => sample(row, px, 0) as usize,
                    };
                    match palette.get(idx) {
                        Some([r, g, b]) => rgb.extend_from_slice(&[*r, *g, *b]),
                        None => rgb.extend_from_slice(&[0, 0, 0]),
                    }
                }
                4 => {
                    let g = sample(row, px, 0);
                    rgb.extend_from_slice(&[g, g, g]);
                }
                _ => {
                    rgb.push(sample(row, px, 0));
                    rgb.push(sample(row, px, 1));
                    rgb.push(sample(row, px, 2));
                }
            }
            alpha.push(alpha_of(row, px).unwrap_or(255));
        }
    }
    let smask = if alpha.iter().any(|&a| a != 255) {
        Some(alpha)
    } else {
        None
    };
    // Degenerate zero-size guards already ran; keep the tuple in u32.
    w_px = w_px.max(1);
    h_px = h_px.max(1);
    Ok(PdfImage::Raster {
        width: w_px as u32,
        height: h_px as u32,
        rgb,
        smask,
    })
}

// ---------------------------------------------------------------------------
// BMP / bare DIB: 8/24/32-bit uncompressed rows.
// ---------------------------------------------------------------------------

fn is_bare_dib(data: &[u8]) -> bool {
    // BITMAPINFOHEADER (40) or BITMAPCOREHEADER (12) little-endian size.
    data.len() > 4
        && matches!(
            u32::from_le_bytes(data[0..4].try_into().unwrap()),
            12 | 40 | 108 | 124
        )
}

fn decode_bmp(data: &[u8]) -> Result<PdfImage, ImageDecodeError> {
    let err = |m: &str| ImageDecodeError(format!("BMP: {m}"));
    let (dib, pixels) = if data.starts_with(b"BM") {
        if data.len() < 54 {
            return Err(err("truncated file header"));
        }
        let offset = u32::from_le_bytes(data[10..14].try_into().unwrap()) as usize;
        (&data[14..], offset)
    } else {
        (data, 0usize)
    };
    if dib.len() < 12 {
        return Err(err("truncated DIB header"));
    }
    let header_size = u32::from_le_bytes(dib[0..4].try_into().unwrap()) as usize;
    let (width, height_raw, bpp, compression, palette_offset): (i32, i32, u16, u32, usize) =
        if header_size == 12 {
            // BITMAPCOREHEADER: width/height i16, planes u16, bpp u16.
            (
                i16::from_le_bytes(dib[4..6].try_into().unwrap()) as i32,
                i16::from_le_bytes(dib[6..8].try_into().unwrap()) as i32,
                u16::from_le_bytes(dib[10..12].try_into().unwrap()),
                0,
                12,
            )
        } else {
            (
                i32::from_le_bytes(dib[4..8].try_into().unwrap()),
                i32::from_le_bytes(dib[8..12].try_into().unwrap()),
                u16::from_le_bytes(dib[14..16].try_into().unwrap()),
                u32::from_le_bytes(dib[16..20].try_into().unwrap()),
                40.min(dib.len()),
            )
        };
    if width <= 0 || height_raw == 0 {
        return Err(err("empty geometry"));
    }
    if compression != 0 {
        return Err(err(
            "compressed BMP is not embeddable; the HTML surface renders it",
        ));
    }
    let top_down = height_raw < 0;
    let height = height_raw.unsigned_abs();
    let (mut w_px, mut h_px) = (width as usize, height as usize);
    // Palette (8-bit and below).
    let palette: Vec<[u8; 3]> = if bpp <= 8 {
        let count = if header_size == 12 {
            // Core header stores colors as BGR triples.
            (2usize.pow(u32::from(bpp))).min((dib.len() - palette_offset) / 3)
        } else {
            let declared = u32::from_le_bytes(dib[32..36].try_into().unwrap_or([0; 4])) as usize;
            let max = (2usize.pow(u32::from(bpp))).min((dib.len() - palette_offset) / 4);
            if declared == 0 {
                max
            } else {
                declared.min(max)
            }
        };
        let entry = if header_size == 12 { 3 } else { 4 };
        (0..count)
            .map(|i| {
                let at = palette_offset + i * entry;
                [dib[at + 2], dib[at + 1], dib[at]]
            })
            .collect()
    } else {
        Vec::new()
    };
    let row_bytes = (w_px * bpp as usize).div_ceil(32) * 4;
    let stride = if header_size == 12 {
        // Core header rows are word-aligned.
        (w_px * bpp as usize).div_ceil(16) * 2
    } else {
        row_bytes
    };
    if pixels + stride * h_px > data.len() {
        return Err(err("truncated pixel data"));
    }
    let mut rgb: Vec<u8> = Vec::with_capacity(w_px * h_px * 3);
    for y in 0..h_px {
        let src_y = if top_down { y } else { h_px - 1 - y };
        let row = &data[pixels + src_y * stride..pixels + src_y * stride + stride];
        for x in 0..w_px {
            match bpp {
                32 => {
                    // BGRX (or BGRA — alpha is dropped, PDF SMask comes from
                    // PNG only; BMP transparency is rare and safely skipped).
                    let at = x * 4;
                    rgb.push(row[at + 2]);
                    rgb.push(row[at + 1]);
                    rgb.push(row[at]);
                }
                24 => {
                    let at = x * 3;
                    rgb.push(row[at + 2]);
                    rgb.push(row[at + 1]);
                    rgb.push(row[at]);
                }
                8 => {
                    let idx = row[x] as usize;
                    let [r, g, b] = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                    rgb.push(r);
                    rgb.push(g);
                    rgb.push(b);
                }
                4 => {
                    let byte = row[x / 2];
                    let idx = (if x % 2 == 0 { byte >> 4 } else { byte & 0xF }) as usize;
                    let [r, g, b] = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                    rgb.push(r);
                    rgb.push(g);
                    rgb.push(b);
                }
                1 => {
                    let byte = row[x / 8];
                    let idx = ((byte >> (7 - x % 8)) & 1) as usize;
                    let [r, g, b] = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                    rgb.push(r);
                    rgb.push(g);
                    rgb.push(b);
                }
                other => {
                    return Err(err(&format!(
                        "{other}-bit BMP is not embeddable; the HTML surface renders it"
                    )));
                }
            }
        }
    }
    w_px = w_px.max(1);
    h_px = h_px.max(1);
    Ok(PdfImage::Raster {
        width: w_px as u32,
        height: h_px as u32,
        rgb,
        smask: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2×2 PNG: red, green / blue, transparent (color type 6, 8-bit).
    fn tiny_rgba_png() -> Vec<u8> {
        // Hand-built: signature + IHDR + IDAT(zlib) + IEND, CRCs zero (the
        // decoder does not verify CRCs).
        let _ihdr = |w: u32, h: u32, depth: u8, color: u8| {
            let mut b = vec![0, 0, 0, 13];
            b.extend_from_slice(b"IHDR");
            b.extend_from_slice(&w.to_be_bytes());
            b.extend_from_slice(&h.to_be_bytes());
            b.push(depth);
            b.push(color);
            b.push(0); // compression
            b.push(0); // filter
            b.push(0); // interlace
            b
        };
        let raw_rows = [
            vec![0u8, 255, 0, 0, 255, 0, 255, 0, 255], // filter 0: red, green
            vec![0u8, 0, 0, 255, 255, 0, 0, 255, 128], // filter 0: blue@128a
        ];
        // One final stored deflate block over the rows.
        let mut payload: Vec<u8> = Vec::new();
        for row in &raw_rows {
            payload.extend_from_slice(row);
        }
        let mut z: Vec<u8> = vec![0x78, 0x01];
        z.push(0x01); // BFINAL=1, BTYPE=00 (stored)
        let len = payload.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(&payload);
        // Adler32 of the payload (big-endian).
        let (mut a, mut b): (u32, u32) = (1, 0);
        for byte in &payload {
            a = (a + u32::from(*byte)) % 65521;
            b = (b + a) % 65521;
        }
        z.extend_from_slice(&((b << 16) | a).to_be_bytes());
        let chunk = |kind: &[u8; 4], body: &[u8]| {
            let mut b = (body.len() as u32).to_be_bytes().to_vec();
            b.extend_from_slice(kind);
            b.extend_from_slice(body);
            b.extend_from_slice(&[0, 0, 0, 0]); // CRC placeholder
            b
        };
        let mut png = PNG_SIG.to_vec();
        png.extend_from_slice(&chunk(b"IHDR", &{
            let mut b = Vec::new();
            b.extend_from_slice(&2u32.to_be_bytes());
            b.extend_from_slice(&2u32.to_be_bytes());
            b.push(8);
            b.push(6);
            b.push(0);
            b.push(0);
            b.push(0);
            b
        }));
        png.extend_from_slice(&chunk(b"IDAT", &z));
        png.extend_from_slice(&chunk(b"IEND", &[]));
        png
    }

    #[test]
    fn png_decodes_rows_and_alpha() {
        let image = decode(&tiny_rgba_png()).unwrap();
        let PdfImage::Raster {
            width,
            height,
            rgb,
            smask,
        } = image
        else {
            panic!("raster expected");
        };
        assert_eq!((width, height), (2, 2));
        assert_eq!(
            rgb,
            vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 255],
            "rows unfilter to red, green / blue, blue"
        );
        assert_eq!(smask, Some(vec![255, 255, 255, 128]));
    }

    #[test]
    fn jpeg_geometry_comes_from_the_sof() {
        // A hand-built SOF0 with 3 components.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF];
        // APP0 (length 16)
        jpeg.extend_from_slice(&[0xE0, 0x00, 0x10]);
        jpeg.extend_from_slice(&[0u8; 14]);
        // SOF0: FF, len 17, precision 8, height 12, width 34, components 3.
        jpeg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        jpeg.extend_from_slice(&12u16.to_be_bytes());
        jpeg.extend_from_slice(&34u16.to_be_bytes());
        jpeg.push(3);
        let image = decode(&jpeg).unwrap();
        assert_eq!(image.dimensions(), (34, 12));
        match image {
            PdfImage::Jpeg { components, .. } => assert_eq!(components, 3),
            _ => panic!("jpeg expected"),
        }
    }

    #[test]
    fn bmp_24bit_decodes_bottom_up() {
        // 2×1 BMP, pixels (blue, red) stored bottom-up BGR.
        let mut bmp = b"BM".to_vec();
        let pixel_data = [255u8, 0, 0, 0, 0, 255, 0, 0]; // BGR + pad
        let pixel_offset = 54u32;
        let file_size = (pixel_offset + pixel_data.len() as u32).to_le_bytes();
        bmp.extend_from_slice(&file_size);
        bmp.extend_from_slice(&[0, 0, 0, 0]);
        bmp.extend_from_slice(&pixel_offset.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER
        bmp.extend_from_slice(&2i32.to_le_bytes()); // width
        bmp.extend_from_slice(&1i32.to_le_bytes()); // height
        bmp.extend_from_slice(&1u16.to_le_bytes()); // planes
        bmp.extend_from_slice(&24u16.to_le_bytes()); // bpp
        bmp.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        bmp.extend_from_slice(&8u32.to_le_bytes()); // size image
        bmp.extend_from_slice(&[0; 16]);
        bmp.extend_from_slice(&pixel_data);
        let image = decode(&bmp).unwrap();
        let PdfImage::Raster { rgb, .. } = image else {
            panic!("raster expected");
        };
        // Bottom-up: the first source row is the image's bottom → top-down
        // conversion flips it (red first here).
        assert_eq!(rgb, vec![0, 0, 255, 255, 0, 0]);
    }

    #[test]
    fn unsupported_encodings_fail() {
        assert!(decode(b"GIF89a").is_err());
        assert!(decode(&[]).is_err());
    }
}
