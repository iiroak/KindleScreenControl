// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
//! Framebuffer reader, pixel conversion, transform, hashing, and PNG encoding.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

// Linux framebuffer ioctls (same on 32-bit and 64-bit Linux).
const FBIOGET_VSCREENINFO: u64 = 0x4600;
const FBIOGET_FSCREENINFO: u64 = 0x4602;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct FbVarScreeninfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    pixclock: u32,
    left_margin: u32,
    right_margin: u32,
    upper_margin: u32,
    lower_margin: u32,
    hsync_len: u32,
    vsync_len: u32,
    sync: u32,
    vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct FbFixScreeninfo {
    id: [u8; 16],
    smem_start: usize,
    smem_len: u32,
    fb_type: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: usize,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

#[cfg(unix)]
extern "C" {
    fn ioctl(fd: i32, request: usize, ...) -> i32;
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct ColorLayout {
    r_off: u32,
    r_len: u32,
    g_off: u32,
    g_len: u32,
    b_off: u32,
    b_len: u32,
}

impl ColorLayout {
    fn from_var(v: &FbVarScreeninfo) -> Option<Self> {
        if v.red.length > 0 && v.green.length > 0 && v.blue.length > 0 {
            Some(Self {
                r_off: v.red.offset,
                r_len: v.red.length,
                g_off: v.green.offset,
                g_len: v.green.length,
                b_off: v.blue.offset,
                b_len: v.blue.length,
            })
        } else {
            None
        }
    }

    fn luma(&self, px: u32) -> u8 {
        let extract = |off: u32, len: u32| -> u32 {
            if len == 0 || len > 16 || off >= 32 {
                return 0;
            }
            let max_val = (1u32 << len) - 1;
            (((px >> off) & max_val) * 255) / max_val
        };
        let r = extract(self.r_off, self.r_len);
        let g = extract(self.g_off, self.g_len);
        let b = extract(self.b_off, self.b_len);
        ((r * 299 + g * 587 + b * 114) / 1000) as u8
    }

    fn label(&self, bpp: u32) -> &'static str {
        match (bpp, self.r_off, self.g_off, self.b_off) {
            (16, 11, 5, 0) => "RGB565",
            (16, 0, 5, 11) => "BGR565",
            (24, 16, 8, 0) => "BGR24",
            (24, 0, 8, 16) => "RGB24",
            (32, 16, 8, 0) => "BGR32",
            (32, 0, 8, 16) => "RGB32",
            (32, 24, 16, 8) => "ABGR32",
            (32, 8, 16, 24) => "ARGB32",
            _ => "CUSTOM",
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct FbInfo {
    pub device: String,
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub virtual_width: u32,
    pub virtual_height: u32,
    pub xoffset: u32,
    pub yoffset: u32,
    pub bpp: u32,
    pub stride: u32,
    pub grayscale: u32,
    /// Clockwise rotation applied to captures and taps. Zero unless overridden.
    pub rotate: u32,
    /// Panel orientation reported by the driver, in degrees. Diagnostic only.
    pub driver_rotate: u32,
    pub smem_len: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pixel_format: Option<String>,
    #[serde(skip)]
    color_layout: Option<ColorLayout>,
}

#[derive(Clone, Debug)]
pub struct FrameOptions {
    pub scale: f32,
    pub crop: Option<(u32, u32, u32, u32)>,
    pub rotate: Option<u32>,
}

impl Default for FrameOptions {
    fn default() -> Self {
        Self {
            scale: 1.0,
            crop: None,
            rotate: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RawFrame {
    pub width: u32,
    pub height: u32,
    pub gray: Vec<u8>,
    pub hash: String,
}

pub fn rotated_dims(width: u32, height: u32, rotate: u32) -> (u32, u32) {
    if matches!(rotate % 360, 90 | 270) {
        (height, width)
    } else {
        (width, height)
    }
}

pub fn query_fb_info(device: &str) -> io::Result<FbInfo> {
    let file = File::open(device)?;
    query_fb_info_file(device, &file)
}

fn query_fb_info_file(device: &str, file: &File) -> io::Result<FbInfo> {
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let fd = file.as_raw_fd();
        let mut vinfo = FbVarScreeninfo::default();
        let mut finfo = FbFixScreeninfo::default();
        let rc_v = unsafe { ioctl(fd, FBIOGET_VSCREENINFO as usize, &mut vinfo as *mut _) };
        if rc_v != 0 {
            return Err(io::Error::last_os_error());
        }
        let rc_f = unsafe { ioctl(fd, FBIOGET_FSCREENINFO as usize, &mut finfo as *mut _) };
        if rc_f != 0 {
            return Err(io::Error::last_os_error());
        }
        let id_end = finfo
            .id
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(finfo.id.len());
        let id = String::from_utf8_lossy(&finfo.id[..id_end]).into_owned();
        let stride = if finfo.line_length > 0 {
            finfo.line_length
        } else {
            vinfo
                .xres_virtual
                .max(vinfo.xres)
                .saturating_mul(vinfo.bits_per_pixel)
                .div_ceil(8)
        };
        let color_layout = ColorLayout::from_var(&vinfo);
        let pixel_format = Some(
            match (vinfo.bits_per_pixel, vinfo.grayscale, color_layout) {
                (4, _, _) => "Y4".to_string(),
                (8, 2, _) => "Y8_INV".to_string(),
                (8, _, _) => "Y8".to_string(),
                (bpp, _, Some(layout)) => layout.label(bpp).to_string(),
                (16, _, None) => "RGB565".to_string(),
                (24, _, None) => "BGR24".to_string(),
                (32, _, None) => "BGR32".to_string(),
                (bpp, _, None) => format!("{bpp}BPP"),
            },
        );
        Ok(FbInfo {
            device: device.to_string(),
            id,
            width: vinfo.xres,
            height: vinfo.yres,
            virtual_width: vinfo.xres_virtual,
            virtual_height: vinfo.yres_virtual,
            xoffset: vinfo.xoffset,
            yoffset: vinfo.yoffset,
            bpp: vinfo.bits_per_pixel,
            stride,
            grayscale: vinfo.grayscale,
            // The driver already accounts for its own rotation: apps draw upright into
            // xres by yres. Applying vinfo.rotate again would turn the capture sideways.
            rotate: 0,
            // Linux FB_ROTATE_* values are quarter turns. Some drivers return degrees.
            driver_rotate: match vinfo.rotate {
                turns @ 0..=3 => turns * 90,
                degrees => degrees % 360,
            },
            smem_len: finfo.smem_len,
            pixel_format,
            color_layout,
        })
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Framebuffer ioctl requires Unix",
        ))
    }
}

fn fast_frame_hash(data: &[u8], info: &FbInfo) -> String {
    // FNV-style mixing by 32-bit words keeps polling cheap on ARMv7 while
    // covering every pixel, including a final partial word.
    let mut hash = 0xcbf29ce484222325u64;
    let mut mix = |word: u32| {
        hash = (hash ^ word as u64).wrapping_mul(0x100000001b3);
    };
    mix(info.width);
    mix(info.height);
    let (words, tail) = data.as_chunks::<4>();
    for word in words {
        mix(u32::from_le_bytes(*word));
    }
    for &byte in tail {
        mix(byte as u32);
    }
    format!("{hash:016x}")
}

pub fn capture_gray_frame(device: &str, invert: bool) -> io::Result<(FbInfo, RawFrame)> {
    let mut file = File::open(device)?;
    let info = query_fb_info_file(device, &file)?;
    let frame = read_frame(&mut file, &info, invert)?;
    Ok((info, frame))
}

fn read_frame(
    reader: &mut (impl Read + Seek),
    info: &FbInfo,
    invert: bool,
) -> io::Result<RawFrame> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid framebuffer geometry");
    let (width, height) = (info.width, info.height);
    // Bound dimensions and memory before allocating or doing arithmetic on ARM32.
    if !matches!(info.bpp, 4 | 8 | 16 | 24 | 32)
        || !(1..=8192).contains(&width)
        || !(1..=8192).contains(&height)
        || width * height > 8 * 1024 * 1024
    {
        return Err(invalid());
    }
    let stride = u64::from(info.stride);
    let bit_offset = u64::from(info.xoffset) * u64::from(info.bpp);
    let first_byte = bit_offset / 8;
    let row_end = (bit_offset + u64::from(width * info.bpp)).div_ceil(8);
    if row_end > stride {
        return Err(invalid());
    }
    // A panned window can end short of a full stride on the very last row.
    let offset = u64::from(info.yoffset) * stride + first_byte;
    let len = u64::from(height - 1) * stride + row_end - first_byte;
    let end = offset.checked_add(len).ok_or_else(invalid)?;
    if len > 32 * 1024 * 1024 || (info.smem_len != 0 && end > u64::from(info.smem_len)) {
        return Err(invalid());
    }

    reader.seek(SeekFrom::Start(offset))?;
    let mut raw = vec![0; len as usize];
    reader.read_exact(&mut raw)?;
    let mut gray = convert_to_gray(raw, info);
    // /api/screen/wait and SSE compare the native frame, regardless of display options.
    let hash = fast_frame_hash(&gray, info);
    if invert {
        for pixel in &mut gray {
            *pixel = !*pixel;
        }
    }
    Ok(RawFrame {
        width,
        height,
        gray,
        hash,
    })
}

/// Compute the native frame hash via `capture_gray_frame`.
pub fn capture_hash(device: &str) -> io::Result<String> {
    let (_info, frame) = capture_gray_frame(device, false)?;
    Ok(frame.hash)
}

fn convert_to_gray(raw: Vec<u8>, info: &FbInfo) -> Vec<u8> {
    let width = info.width as usize;
    let stride = info.stride as usize;
    // Linux FB grayscale=2 is GRAYSCALE_8BIT_INVERTED (0 = white, 255 = black).
    let invert_y8 = info.bpp == 8 && info.grayscale == 2;
    if info.bpp == 8 && stride == width && !invert_y8 {
        return raw;
    }

    let luma = |r: u32, g: u32, b: u32| ((r * 299 + g * 587 + b * 114) / 1000) as u8;
    let mut out = Vec::with_capacity(width * info.height as usize);
    for row in raw.chunks(stride) {
        match info.bpp {
            4 => {
                let start = (info.xoffset % 2) as usize;
                for x in start..start + width {
                    let byte = row[x / 2];
                    out.push(if x % 2 == 0 { byte >> 4 } else { byte & 0xf } * 17);
                }
            }
            8 => {
                if invert_y8 {
                    out.extend(row[..width].iter().map(|&b| !b));
                } else {
                    out.extend_from_slice(&row[..width]);
                }
            }
            16 => {
                for bytes in row.as_chunks::<2>().0.iter().take(width) {
                    let px = u16::from_le_bytes([bytes[0], bytes[1]]) as u32;
                    if let Some(c) = info.color_layout {
                        out.push(c.luma(px));
                    } else {
                        out.push(luma(
                            (px >> 11) * 255 / 31,
                            ((px >> 5) & 0x3f) * 255 / 63,
                            (px & 0x1f) * 255 / 31,
                        ));
                    }
                }
            }
            24 | 32 => {
                let step = info.bpp as usize / 8;
                for px_bytes in row.chunks_exact(step).take(width) {
                    if let Some(c) = info.color_layout {
                        let px = if step == 3 {
                            u32::from_le_bytes([px_bytes[0], px_bytes[1], px_bytes[2], 0])
                        } else {
                            u32::from_le_bytes([px_bytes[0], px_bytes[1], px_bytes[2], px_bytes[3]])
                        };
                        out.push(c.luma(px));
                    } else {
                        out.push(luma(
                            px_bytes[2] as u32,
                            px_bytes[1] as u32,
                            px_bytes[0] as u32,
                        ));
                    }
                }
            }
            _ => unreachable!("validated by read_frame"),
        }
    }
    out
}

/// Apply optional rotation, crop, and scale to an 8bpp grayscale frame.
pub fn transform_gray(
    src: &[u8],
    width: u32,
    height: u32,
    opts: &FrameOptions,
) -> (Vec<u8>, u32, u32) {
    let rot = opts.rotate.unwrap_or(0) % 360;
    let (mut data, mut w, mut h) = if rot == 0 {
        (src.to_vec(), width, height)
    } else {
        rotate_gray(src, width, height, rot)
    };

    if let Some((cx, cy, cw, ch)) = opts.crop {
        let x0 = cx.min(w);
        let y0 = cy.min(h);
        let x1 = x0.saturating_add(cw).min(w);
        let y1 = y0.saturating_add(ch).min(h);
        if x1 > x0 && y1 > y0 {
            let nw = x1 - x0;
            let nh = y1 - y0;
            let mut cropped = Vec::with_capacity((nw * nh) as usize);
            for y in y0..y1 {
                let start = (y * w + x0) as usize;
                let end = start + nw as usize;
                cropped.extend_from_slice(&data[start..end]);
            }
            data = cropped;
            w = nw;
            h = nh;
        }
    }

    let scale = opts.scale.clamp(0.1, 2.0);
    if scale.is_finite() && scale != 1.0 {
        let nw = ((w as f32) * scale).round().max(1.0) as u32;
        let nh = ((h as f32) * scale).round().max(1.0) as u32;
        data = resize_gray_area(&data, w, h, nw, nh);
        w = nw;
        h = nh;
    }

    (data, w, h)
}

fn rotate_gray(src: &[u8], w: u32, h: u32, deg: u32) -> (Vec<u8>, u32, u32) {
    let wu = w as usize;
    let hu = h as usize;
    match deg {
        90 => {
            let mut out = vec![0u8; wu * hu];
            for y in 0..hu {
                for x in 0..wu {
                    let nx = hu - 1 - y;
                    let ny = x;
                    out[ny * hu + nx] = src[y * wu + x];
                }
            }
            (out, h, w)
        }
        180 => {
            let mut out = vec![0u8; wu * hu];
            for y in 0..hu {
                for x in 0..wu {
                    out[(hu - 1 - y) * wu + (wu - 1 - x)] = src[y * wu + x];
                }
            }
            (out, w, h)
        }
        270 => {
            let mut out = vec![0u8; wu * hu];
            for y in 0..hu {
                for x in 0..wu {
                    let nx = y;
                    let ny = wu - 1 - x;
                    out[ny * hu + nx] = src[y * wu + x];
                }
            }
            (out, h, w)
        }
        _ => (src.to_vec(), w, h),
    }
}

/// Fast box/nearest hybrid downscaler for crisp E-Ink UI text.
fn resize_gray_area(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dw * dh) as usize];
    let swu = sw as usize;
    let shu = sh as usize;
    let dwu = dw as usize;
    let dhu = dh as usize;

    for dy in 0..dhu {
        let sy0 = (dy * shu) / dhu;
        let sy1 = (((dy + 1) * shu) / dhu).max(sy0 + 1).min(shu);
        for dx in 0..dwu {
            let sx0 = (dx * swu) / dwu;
            let sx1 = (((dx + 1) * swu) / dwu).max(sx0 + 1).min(swu);
            let mut sum = 0u32;
            let mut count = 0u32;
            for sy in sy0..sy1 {
                let row = sy * swu;
                for sx in sx0..sx1 {
                    sum += src[row + sx] as u32;
                    count += 1;
                }
            }
            out[dy * dwu + dx] = (sum / count.max(1)) as u8;
        }
    }
    out
}

/// Encode 8bpp grayscale buffer into a PNG byte vector.
pub fn encode_png_gray(gray: &[u8], width: u32, height: u32) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity((width * height / 4) as usize + 1024);
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .map_err(|e| io::Error::other(e.to_string()))?;
        writer
            .write_image_data(gray)
            .map_err(|e| io::Error::other(e.to_string()))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn geometry(width: u32, height: u32, stride: u32, bpp: u32) -> FbInfo {
        FbInfo {
            device: String::new(),
            id: String::new(),
            width,
            height,
            stride,
            bpp,
            virtual_width: width,
            virtual_height: height,
            xoffset: 0,
            yoffset: 0,
            grayscale: 1,
            rotate: 0,
            driver_rotate: 0,
            smem_len: 0,
            pixel_format: None,
            color_layout: None,
        }
    }

    #[test]
    fn respects_color_bitfields_for_rgb32_and_bgr565() {
        // Colorsoft / RGBA32 layout: R at offset 0, G at 8, B at 16.
        let mut rgba = geometry(2, 1, 8, 32);
        rgba.color_layout = Some(ColorLayout {
            r_off: 0,
            r_len: 8,
            g_off: 8,
            g_len: 8,
            b_off: 16,
            b_len: 8,
        });
        let raw_rgba = [255, 0, 0, 255, 0, 0, 255, 255]; // red, blue
        let g = convert_to_gray(raw_rgba.to_vec(), &rgba);
        assert_eq!(g, vec![76, 29]);

        // BGR565: B at offset 11, G at 5, R at 0.
        let mut bgr565 = geometry(2, 1, 4, 16);
        bgr565.color_layout = Some(ColorLayout {
            r_off: 0,
            r_len: 5,
            g_off: 5,
            g_len: 6,
            b_off: 11,
            b_len: 5,
        });
        let raw_bgr = [0x1f, 0x00, 0x00, 0xf8]; // red, blue
        let g2 = convert_to_gray(raw_bgr.to_vec(), &bgr565);
        assert_eq!(g2, vec![76, 29]);

        // GRAYSCALE_8BIT_INVERTED (grayscale == 2): 0 is white, 255 is black.
        let mut inv = geometry(2, 1, 2, 8);
        inv.grayscale = 2;
        assert_eq!(convert_to_gray(vec![0, 255], &inv), vec![255, 0]);
    }

    #[test]
    fn panned_window_reads_only_visible_bytes_and_rejects_short_frames() {
        let mut info = geometry(2, 2, 4, 8);
        info.xoffset = 2;
        info.yoffset = 1;
        info.virtual_width = 4;
        info.virtual_height = 3;
        let mut bytes = Cursor::new((0..12u8).collect::<Vec<_>>());
        assert_eq!(
            read_frame(&mut bytes, &info, false).unwrap().gray,
            [6, 7, 10, 11]
        );
        bytes.get_mut().pop();
        assert_eq!(
            read_frame(&mut bytes, &info, false).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        info.stride = 3;
        assert_eq!(
            read_frame(&mut bytes, &info, false).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn every_pixel_changes_hash_including_partial_word() {
        let info = geometry(19, 1, 19, 8);
        let mut data = [0u8; 19];
        let hash = fast_frame_hash(&data, &info);
        for i in 0..data.len() {
            data[i] = 1;
            assert_ne!(fast_frame_hash(&data, &info), hash);
            data[i] = 0;
        }
    }

    #[test]
    fn odd_four_bit_offset() {
        let mut info = geometry(3, 1, 2, 4);
        info.xoffset = 1;
        info.virtual_width = 4;
        let mut bytes = Cursor::new([0x01, 0x2f]);
        assert_eq!(
            read_frame(&mut bytes, &info, false).unwrap().gray,
            [17, 34, 255]
        );
    }

    #[test]
    fn test_convert_8bpp_and_invert() {
        let raw = [0u8, 64, 128, 255, 99, 99]; // stride 6, width 4, height 1
        let info = geometry(4, 1, 6, 8);
        let g = read_frame(&mut Cursor::new(raw), &info, false).unwrap();
        assert_eq!(g.gray, vec![0, 64, 128, 255]);
        let inv = read_frame(&mut Cursor::new(raw), &info, true).unwrap();
        assert_eq!(inv.gray, vec![255, 191, 127, 0]);
        assert_eq!(inv.hash, g.hash);
    }

    #[test]
    fn test_convert_16bpp_rgb565() {
        // Pure white (0xFFFF), pure black (0x0000)
        let raw = [0xff, 0xff, 0x00, 0x00];
        let g = convert_to_gray(raw.to_vec(), &geometry(2, 1, 4, 16));
        assert_eq!(g, vec![255, 0]);
    }

    #[test]
    fn test_convert_32bpp_bgra() {
        let raw = [0, 0, 255, 255, 255, 255, 255, 255]; // red, white
        let g = convert_to_gray(raw.to_vec(), &geometry(2, 1, 8, 32));
        assert_eq!(g[0], 76); // 255 * 299 / 1000
        assert_eq!(g[1], 255);
    }

    #[test]
    fn test_crop_rotate_scale_and_png_roundtrip() {
        let src = vec![0u8, 50, 100, 150, 200, 250]; // 3x2
        let (rot, rw, rh) = transform_gray(
            &src,
            3,
            2,
            &FrameOptions {
                rotate: Some(90),
                ..Default::default()
            },
        );
        assert_eq!((rw, rh), (2, 3));
        assert_eq!(rot, vec![150, 0, 200, 50, 250, 100]);

        let (cropped, cw, ch) = transform_gray(
            &src,
            3,
            2,
            &FrameOptions {
                crop: Some((1, 0, 2, 2)),
                ..Default::default()
            },
        );
        assert_eq!((cw, ch), (2, 2));
        assert_eq!(cropped, vec![50, 100, 200, 250]);

        let (scaled, sw, sh) = transform_gray(
            &[120u8; 16],
            4,
            4,
            &FrameOptions {
                scale: 0.5,
                ..Default::default()
            },
        );
        assert_eq!((sw, sh), (2, 2));
        assert_eq!(scaled, vec![120, 120, 120, 120]);

        let png_bytes = encode_png_gray(&cropped, cw, ch).expect("encode png");
        let decoder = png::Decoder::new(png_bytes.as_slice());
        let mut reader = decoder.read_info().expect("decode header");
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).expect("decode frame");
        assert_eq!((info.width, info.height), (2, 2));
        assert_eq!(&buf[..4], cropped.as_slice());
    }
}
