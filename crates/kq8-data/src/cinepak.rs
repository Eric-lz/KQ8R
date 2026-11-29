//! Pure-Rust RIFF/AVI parser and Cinepak (`cvid`) video decoder.
//!
//! Used by `kq8-viewer` to play legacy Cinepak `.avi` cutscenes (`W32mdl_1.avi`
//! and `W32ndg_1.avi`, `submenus.md` rule 27) directly inside the game window
//! without needing a 64-bit `iccvid.dll` VFW codec on Windows 11.

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Decoded container metadata + raw compressed video chunks for a Cinepak AVI.
#[derive(Debug, Clone)]
pub struct CinepakAvi {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    frames: Vec<Vec<u8>>,
}

impl CinepakAvi {
    /// Returns `true` if `path` looks like a RIFF AVI whose video stream uses Cinepak (`cvid`).
    pub fn is_cinepak_avi(path: &Path) -> bool {
        let Ok(mut file) = File::open(path) else {
            return false;
        };
        let mut head = [0u8; 65_536];
        let Ok(n) = file.read(&mut head) else {
            return false;
        };
        parse_avi_header(&head[..n]).is_some()
    }

    /// Reads an entire Cinepak AVI from `path` into memory (`W32mdl_1.avi` / `W32ndg_1.avi`).
    pub fn open(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        Self::from_bytes(&bytes)
    }

    /// Parses a Cinepak AVI from an in-memory RIFF byte buffer.
    pub fn from_bytes(data: &[u8]) -> Result<Self, String> {
        let hdr = parse_avi_header(data).ok_or_else(|| "not a Cinepak (cvid) AVI file".to_string())?;
        let mut frames = Vec::new();
        collect_movi_frames(data, hdr.video_stream_idx, &mut frames)?;
        if frames.is_empty() {
            return Err("Cinepak AVI contains no video frames".into());
        }
        Ok(Self {
            width: hdr.width,
            height: hdr.height,
            fps: hdr.fps,
            frames,
        })
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn frame_bytes(&self, idx: usize) -> Option<&[u8]> {
        self.frames.get(idx).map(|v| v.as_slice())
    }

    pub fn duration_ms(&self) -> f64 {
        (self.frames.len() as f64 / self.fps.max(1.0)) * 1000.0
    }
}

#[derive(Debug, Clone, Copy)]
struct AviHeaderInfo {
    width: u32,
    height: u32,
    fps: f64,
    video_stream_idx: u8,
}

fn le_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn le_i32(b: &[u8], off: usize) -> Option<i32> {
    let s = b.get(off..off + 4)?;
    Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn be_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn parse_avi_header(data: &[u8]) -> Option<AviHeaderInfo> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"AVI " {
        return None;
    }
    let riff_end = (8usize + le_u32(data, 4)? as usize).min(data.len());
    let mut pos = 12usize;
    while pos + 8 <= riff_end {
        let tag = &data[pos..pos + 4];
        let sz = le_u32(data, pos + 4)? as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(sz).min(data.len());
        if tag == b"LIST" && payload_start + 4 <= payload_end && &data[payload_start..payload_start + 4] == b"hdrl" {
            return parse_hdrl(&data[payload_start + 4..payload_end]);
        }
        let step = 8usize.saturating_add(sz).saturating_add(sz & 1);
        if step == 0 {
            break;
        }
        pos = pos.saturating_add(step);
    }
    None
}

fn parse_hdrl(hdrl: &[u8]) -> Option<AviHeaderInfo> {
    let mut pos = 0usize;
    let mut avih_w = 0u32;
    let mut avih_h = 0u32;
    let mut avih_us_per_frame = 0u32;
    let mut stream_idx: u8 = 0;

    while pos + 8 <= hdrl.len() {
        let tag = &hdrl[pos..pos + 4];
        let sz = le_u32(hdrl, pos + 4)? as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(sz).min(hdrl.len());
        let payload = &hdrl[payload_start..payload_end];

        if tag == b"avih" && payload.len() >= 40 {
            avih_us_per_frame = le_u32(payload, 0).unwrap_or(0);
            avih_w = le_u32(payload, 32).unwrap_or(0);
            avih_h = le_u32(payload, 36).unwrap_or(0);
        } else if tag == b"LIST" && payload.len() >= 4 && &payload[0..4] == b"strl" {
            if let Some(info) = parse_strl(&payload[4..], stream_idx, avih_w, avih_h, avih_us_per_frame) {
                return Some(info);
            }
            stream_idx = stream_idx.saturating_add(1);
        }

        let step = 8usize.saturating_add(sz).saturating_add(sz & 1);
        if step == 0 {
            break;
        }
        pos = pos.saturating_add(step);
    }
    None
}

fn parse_strl(strl: &[u8], stream_idx: u8, avih_w: u32, avih_h: u32, avih_us: u32) -> Option<AviHeaderInfo> {
    let mut pos = 0usize;
    let mut is_vids = false;
    let mut handler_cvid = false;
    let mut fmt_cvid = false;
    let mut scale = 0u32;
    let mut rate = 0u32;
    let mut w = avih_w;
    let mut h = avih_h;

    while pos + 8 <= strl.len() {
        let tag = &strl[pos..pos + 4];
        let sz = le_u32(strl, pos + 4)? as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(sz).min(strl.len());
        let payload = &strl[payload_start..payload_end];

        if tag == b"strh" && payload.len() >= 28 {
            is_vids = payload[0..4].eq_ignore_ascii_case(b"vids");
            handler_cvid = payload[4..8].eq_ignore_ascii_case(b"cvid");
            scale = le_u32(payload, 20).unwrap_or(0);
            rate = le_u32(payload, 24).unwrap_or(0);
        } else if tag == b"strf" && payload.len() >= 20 {
            let bw = le_i32(payload, 4).unwrap_or(0);
            let bh = le_i32(payload, 8).unwrap_or(0).unsigned_abs();
            if bw > 0 {
                w = bw as u32;
            }
            if bh > 0 {
                h = bh;
            }
            fmt_cvid = payload[16..20].eq_ignore_ascii_case(b"cvid");
        }

        let step = 8usize.saturating_add(sz).saturating_add(sz & 1);
        if step == 0 {
            break;
        }
        pos = pos.saturating_add(step);
    }

    if is_vids && (handler_cvid || fmt_cvid) && w > 0 && h > 0 {
        let fps = if scale > 0 && rate > 0 {
            rate as f64 / scale as f64
        } else if avih_us > 0 {
            1_000_000.0 / avih_us as f64
        } else {
            15.0
        };
        Some(AviHeaderInfo {
            width: w,
            height: h,
            fps,
            video_stream_idx: stream_idx,
        })
    } else {
        None
    }
}

fn collect_movi_frames(data: &[u8], video_stream_idx: u8, out: &mut Vec<Vec<u8>>) -> Result<(), String> {
    let riff_end = le_u32(data, 4)
        .map(|sz| (8usize + sz as usize).min(data.len()))
        .unwrap_or(data.len());
    let mut pos = 12usize;
    let dc_tag = format!("{video_stream_idx:02}dc");
    let db_tag = format!("{video_stream_idx:02}db");

    while pos + 8 <= riff_end {
        let tag = &data[pos..pos + 4];
        let sz = le_u32(data, pos + 4).ok_or_else(|| "truncated AVI chunk size".to_string())? as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(sz).min(data.len());
        if tag == b"LIST" && payload_start + 4 <= payload_end && &data[payload_start..payload_start + 4] == b"movi" {
            collect_movi_list(&data[payload_start + 4..payload_end], dc_tag.as_bytes(), db_tag.as_bytes(), out);
            return Ok(());
        }
        let step = 8usize.saturating_add(sz).saturating_add(sz & 1);
        if step == 0 {
            break;
        }
        pos = pos.saturating_add(step);
    }
    Err("AVI missing LIST 'movi' chunk".into())
}

fn collect_movi_list(list: &[u8], dc_tag: &[u8], db_tag: &[u8], out: &mut Vec<Vec<u8>>) {
    let mut pos = 0usize;
    while pos + 8 <= list.len() {
        let tag = &list[pos..pos + 4];
        let Some(sz_u32) = le_u32(list, pos + 4) else {
            break;
        };
        let sz = sz_u32 as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(sz).min(list.len());
        if tag == b"LIST" && payload_start + 4 <= payload_end {
            collect_movi_list(&list[payload_start + 4..payload_end], dc_tag, db_tag, out);
        } else if tag.eq_ignore_ascii_case(dc_tag) || tag.eq_ignore_ascii_case(db_tag) {
            out.push(list[payload_start..payload_end].to_vec());
        }
        let step = 8usize.saturating_add(sz).saturating_add(sz & 1);
        if step == 0 {
            break;
        }
        pos = pos.saturating_add(step);
    }
}

/// 2x2 RGBA block stored in a V1 or V4 codebook entry: `[tl, tr, bl, br]`.
type CodebookEntry = [[u8; 4]; 4];

#[derive(Clone)]
struct StripCodebooks {
    v4: [CodebookEntry; 256],
    v1: [CodebookEntry; 256],
}

impl Default for StripCodebooks {
    fn default() -> Self {
        Self {
            v4: [[[0, 0, 0, 255]; 4]; 256],
            v1: [[[0, 0, 0, 255]; 4]; 256],
        }
    }
}

/// Stateful Cinepak frame decoder producing packed `RGBA8` pixels.
pub struct CinepakDecoder {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    strips: Vec<StripCodebooks>,
}

impl CinepakDecoder {
    pub fn new(width: u32, height: u32) -> Self {
        let px_count = (width as usize).saturating_mul(height as usize);
        let mut rgba = vec![0u8; px_count * 4];
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Self {
            width,
            height,
            rgba,
            strips: Vec::new(),
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Decodes one Cinepak frame chunk in place into `self.rgba`.
    pub fn decode_frame(&mut self, chunk: &[u8]) -> Result<(), String> {
        if chunk.is_empty() {
            return Ok(());
        }
        if chunk.len() < 10 {
            return Err(format!("truncated Cinepak frame header ({} bytes)", chunk.len()));
        }
        let flags = chunk[0];
        let _frame_len = ((chunk[1] as usize) << 16) | ((chunk[2] as usize) << 8) | (chunk[3] as usize);
        let _coded_w = be_u16(chunk, 4).unwrap_or(self.width as u16);
        let _coded_h = be_u16(chunk, 6).unwrap_or(self.height as u16);
        let num_strips = be_u16(chunk, 8).unwrap_or(0) as usize;
        if self.strips.len() < num_strips {
            self.strips.resize_with(num_strips, StripCodebooks::default);
        }

        let mut sp = 10usize;
        let mut prev_y1 = 0u16;
        for s_idx in 0..num_strips {
            if sp + 12 > chunk.len() {
                return Err(format!("truncated strip header at strip {s_idx}"));
            }
            let strip_id = be_u16(chunk, sp).unwrap_or(0);
            let strip_size = be_u16(chunk, sp + 2).unwrap_or(0) as usize;
            if strip_size < 12 {
                return Err(format!("invalid Cinepak strip size {strip_size} at strip {s_idx}"));
            }
            let mut y0 = be_u16(chunk, sp + 4).unwrap_or(0);
            let x0 = be_u16(chunk, sp + 6).unwrap_or(0);
            let mut y1 = be_u16(chunk, sp + 8).unwrap_or(0);
            let x1 = be_u16(chunk, sp + 10).unwrap_or(0);

            if s_idx > 0 && y0 == 0 && y1 > 0 {
                y0 = y0.saturating_add(prev_y1);
                y1 = y1.saturating_add(prev_y1);
            }
            prev_y1 = y1;

            if (flags & 1) == 0 && s_idx > 0 && strip_id == 0x1100 {
                self.strips[s_idx] = self.strips[s_idx - 1].clone();
            }

            let strip_end = sp.saturating_add(strip_size).min(chunk.len());
            let mut cp = sp + 12;
            while cp + 4 <= strip_end {
                let cid = be_u16(chunk, cp).unwrap_or(0);
                let csize = be_u16(chunk, cp + 2).unwrap_or(0) as usize;
                if csize < 4 {
                    return Err(format!("invalid Cinepak chunk size {csize} for chunk {cid:#06x}"));
                }
                let c_end = cp.saturating_add(csize).min(strip_end);
                let payload = &chunk[cp + 4..c_end];
                match cid {
                    0x2000 => load_codebook_full_yuv(&mut self.strips[s_idx].v4, payload),
                    0x2100 => load_codebook_selective_yuv(&mut self.strips[s_idx].v4, payload),
                    0x2200 => load_codebook_full_yuv(&mut self.strips[s_idx].v1, payload),
                    0x2300 => load_codebook_selective_yuv(&mut self.strips[s_idx].v1, payload),
                    0x2400 => load_codebook_full_grey(&mut self.strips[s_idx].v4, payload),
                    0x2500 => load_codebook_selective_grey(&mut self.strips[s_idx].v4, payload),
                    0x2600 => load_codebook_full_grey(&mut self.strips[s_idx].v1, payload),
                    0x2700 => load_codebook_selective_grey(&mut self.strips[s_idx].v1, payload),
                    0x3000 => decode_vectors_intra(
                        &self.strips[s_idx],
                        payload,
                        (x0 as u32, y0 as u32, x1 as u32, y1 as u32),
                        self.width,
                        self.height,
                        &mut self.rgba,
                    ),
                    0x3100 => decode_vectors_inter(
                        &self.strips[s_idx],
                        payload,
                        (x0 as u32, y0 as u32, x1 as u32, y1 as u32),
                        self.width,
                        self.height,
                        &mut self.rgba,
                    ),
                    0x3200 => decode_vectors_v1_only(
                        &self.strips[s_idx],
                        payload,
                        (x0 as u32, y0 as u32, x1 as u32, y1 as u32),
                        self.width,
                        self.height,
                        &mut self.rgba,
                    ),
                    _ => {}
                }
                cp = c_end;
            }
            sp = strip_end;
        }
        Ok(())
    }
}

#[inline]
fn yuv_to_rgba(y: u8, u: u8, v: u8) -> [u8; 4] {
    let yi = y as i32;
    let ui = u as i8 as i32;
    let vi = v as i8 as i32;
    let r = (yi + (vi << 1)).clamp(0, 255) as u8;
    let g = (yi - (ui >> 1) - vi).clamp(0, 255) as u8;
    let b = (yi + (ui << 1)).clamp(0, 255) as u8;
    [r, g, b, 255]
}

#[inline]
fn entry_yuv(b: &[u8]) -> CodebookEntry {
    [
        yuv_to_rgba(b[0], b[4], b[5]),
        yuv_to_rgba(b[1], b[4], b[5]),
        yuv_to_rgba(b[2], b[4], b[5]),
        yuv_to_rgba(b[3], b[4], b[5]),
    ]
}

#[inline]
fn entry_grey(b: &[u8]) -> CodebookEntry {
    [
        [b[0], b[0], b[0], 255],
        [b[1], b[1], b[1], 255],
        [b[2], b[2], b[2], 255],
        [b[3], b[3], b[3], 255],
    ]
}

fn load_codebook_full_yuv(dst: &mut [CodebookEntry; 256], data: &[u8]) {
    for (entry, chunk) in dst.iter_mut().zip(data.chunks_exact(6)) {
        *entry = entry_yuv(chunk);
    }
}

fn load_codebook_selective_yuv(dst: &mut [CodebookEntry; 256], data: &[u8]) {
    let mut pos = 0usize;
    for group in 0..8 {
        if pos + 4 > data.len() {
            break;
        }
        let mask = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
        pos += 4;
        for bit in 0..32 {
            if (mask & (0x8000_0000 >> bit)) != 0 {
                if pos + 6 > data.len() {
                    return;
                }
                dst[group * 32 + bit] = entry_yuv(&data[pos..pos + 6]);
                pos += 6;
            }
        }
    }
}

fn load_codebook_full_grey(dst: &mut [CodebookEntry; 256], data: &[u8]) {
    for (entry, chunk) in dst.iter_mut().zip(data.chunks_exact(4)) {
        *entry = entry_grey(chunk);
    }
}

fn load_codebook_selective_grey(dst: &mut [CodebookEntry; 256], data: &[u8]) {
    let mut pos = 0usize;
    for group in 0..8 {
        if pos + 4 > data.len() {
            break;
        }
        let mask = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
        pos += 4;
        for bit in 0..32 {
            if (mask & (0x8000_0000 >> bit)) != 0 {
                if pos + 4 > data.len() {
                    return;
                }
                dst[group * 32 + bit] = entry_grey(&data[pos..pos + 4]);
                pos += 4;
            }
        }
    }
}

struct BitStream<'a> {
    data: &'a [u8],
    pos: usize,
    word: u32,
    left: u8,
}

impl<'a> BitStream<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            word: 0,
            left: 0,
        }
    }

    #[inline]
    fn next_bit(&mut self) -> Option<bool> {
        if self.left == 0 {
            if self.pos + 4 > self.data.len() {
                return None;
            }
            self.word = u32::from_be_bytes([
                self.data[self.pos],
                self.data[self.pos + 1],
                self.data[self.pos + 2],
                self.data[self.pos + 3],
            ]);
            self.pos += 4;
            self.left = 32;
        }
        let bit = (self.word & 0x8000_0000) != 0;
        self.word <<= 1;
        self.left -= 1;
        Some(bit)
    }

    #[inline]
    fn next_byte(&mut self) -> Option<u8> {
        let &b = self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }
}

#[inline]
fn put_px(rgba: &mut [u8], width: u32, height: u32, x: u32, y: u32, col: [u8; 4]) {
    if x < width && y < height {
        let off = ((y as usize) * (width as usize) + (x as usize)) * 4;
        rgba[off..off + 4].copy_from_slice(&col);
    }
}

#[inline]
fn draw_v1_block(rgba: &mut [u8], width: u32, height: u32, bx: u32, by: u32, e: &CodebookEntry) {
    put_px(rgba, width, height, bx, by, e[0]);
    put_px(rgba, width, height, bx + 1, by, e[0]);
    put_px(rgba, width, height, bx + 2, by, e[1]);
    put_px(rgba, width, height, bx + 3, by, e[1]);

    put_px(rgba, width, height, bx, by + 1, e[0]);
    put_px(rgba, width, height, bx + 1, by + 1, e[0]);
    put_px(rgba, width, height, bx + 2, by + 1, e[1]);
    put_px(rgba, width, height, bx + 3, by + 1, e[1]);

    put_px(rgba, width, height, bx, by + 2, e[2]);
    put_px(rgba, width, height, bx + 1, by + 2, e[2]);
    put_px(rgba, width, height, bx + 2, by + 2, e[3]);
    put_px(rgba, width, height, bx + 3, by + 2, e[3]);

    put_px(rgba, width, height, bx, by + 3, e[2]);
    put_px(rgba, width, height, bx + 1, by + 3, e[2]);
    put_px(rgba, width, height, bx + 2, by + 3, e[3]);
    put_px(rgba, width, height, bx + 3, by + 3, e[3]);
}

#[inline]
fn draw_v4_quad(rgba: &mut [u8], width: u32, height: u32, qx: u32, qy: u32, e: &CodebookEntry) {
    put_px(rgba, width, height, qx, qy, e[0]);
    put_px(rgba, width, height, qx + 1, qy, e[1]);
    put_px(rgba, width, height, qx, qy + 1, e[2]);
    put_px(rgba, width, height, qx + 1, qy + 1, e[3]);
}

#[inline]
fn draw_v4_block(
    cb: &StripCodebooks,
    bs: &mut BitStream<'_>,
    rgba: &mut [u8],
    width: u32,
    height: u32,
    bx: u32,
    by: u32,
) -> bool {
    let Some(i0) = bs.next_byte() else { return false };
    let Some(i1) = bs.next_byte() else { return false };
    let Some(i2) = bs.next_byte() else { return false };
    let Some(i3) = bs.next_byte() else { return false };
    draw_v4_quad(rgba, width, height, bx, by, &cb.v4[i0 as usize]);
    draw_v4_quad(rgba, width, height, bx + 2, by, &cb.v4[i1 as usize]);
    draw_v4_quad(rgba, width, height, bx, by + 2, &cb.v4[i2 as usize]);
    draw_v4_quad(rgba, width, height, bx + 2, by + 2, &cb.v4[i3 as usize]);
    true
}

fn decode_vectors_intra(
    cb: &StripCodebooks,
    payload: &[u8],
    rect: (u32, u32, u32, u32),
    width: u32,
    height: u32,
    rgba: &mut [u8],
) {
    let (x0, y0, x1, y1) = rect;
    let mut bs = BitStream::new(payload);
    for by in (y0..y1).step_by(4) {
        for bx in (x0..x1).step_by(4) {
            let Some(is_v4) = bs.next_bit() else { return };
            if is_v4 {
                if !draw_v4_block(cb, &mut bs, rgba, width, height, bx, by) {
                    return;
                }
            } else {
                let Some(idx) = bs.next_byte() else { return };
                draw_v1_block(rgba, width, height, bx, by, &cb.v1[idx as usize]);
            }
        }
    }
}

fn decode_vectors_inter(
    cb: &StripCodebooks,
    payload: &[u8],
    rect: (u32, u32, u32, u32),
    width: u32,
    height: u32,
    rgba: &mut [u8],
) {
    let (x0, y0, x1, y1) = rect;
    let mut bs = BitStream::new(payload);
    for by in (y0..y1).step_by(4) {
        for bx in (x0..x1).step_by(4) {
            let Some(coded) = bs.next_bit() else { return };
            if !coded {
                continue;
            }
            let Some(is_v4) = bs.next_bit() else { return };
            if is_v4 {
                if !draw_v4_block(cb, &mut bs, rgba, width, height, bx, by) {
                    return;
                }
            } else {
                let Some(idx) = bs.next_byte() else { return };
                draw_v1_block(rgba, width, height, bx, by, &cb.v1[idx as usize]);
            }
        }
    }
}

fn decode_vectors_v1_only(
    cb: &StripCodebooks,
    payload: &[u8],
    rect: (u32, u32, u32, u32),
    width: u32,
    height: u32,
    rgba: &mut [u8],
) {
    let (x0, y0, x1, y1) = rect;
    let mut pos = 0usize;
    for by in (y0..y1).step_by(4) {
        for bx in (x0..x1).step_by(4) {
            let Some(&idx) = payload.get(pos) else { return };
            pos += 1;
            draw_v1_block(rgba, width, height, bx, by, &cb.v1[idx as usize]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_be16(out: &mut Vec<u8>, v: u16) {
        out.extend_from_slice(&v.to_be_bytes());
    }

    fn build_synthetic_avi(w: u32, h: u32, frames: &[Vec<u8>]) -> Vec<u8> {
        let mut strh = vec![0u8; 56];
        strh[0..4].copy_from_slice(b"vids");
        strh[4..8].copy_from_slice(b"cvid");
        strh[20..24].copy_from_slice(&1u32.to_le_bytes());
        strh[24..28].copy_from_slice(&15u32.to_le_bytes());

        let mut strf = vec![0u8; 40];
        strf[0..4].copy_from_slice(&40u32.to_le_bytes());
        strf[4..8].copy_from_slice(&(w as i32).to_le_bytes());
        strf[8..12].copy_from_slice(&(h as i32).to_le_bytes());
        strf[16..20].copy_from_slice(b"cvid");

        let mut strl_body = Vec::new();
        strl_body.extend_from_slice(b"strh");
        strl_body.extend_from_slice(&(strh.len() as u32).to_le_bytes());
        strl_body.extend_from_slice(&strh);
        strl_body.extend_from_slice(b"strf");
        strl_body.extend_from_slice(&(strf.len() as u32).to_le_bytes());
        strl_body.extend_from_slice(&strf);

        let mut avih = vec![0u8; 56];
        avih[0..4].copy_from_slice(&66_666u32.to_le_bytes());
        avih[32..36].copy_from_slice(&w.to_le_bytes());
        avih[36..40].copy_from_slice(&h.to_le_bytes());

        let mut hdrl_body = Vec::new();
        hdrl_body.extend_from_slice(b"avih");
        hdrl_body.extend_from_slice(&(avih.len() as u32).to_le_bytes());
        hdrl_body.extend_from_slice(&avih);
        hdrl_body.extend_from_slice(b"LIST");
        hdrl_body.extend_from_slice(&((4 + strl_body.len()) as u32).to_le_bytes());
        hdrl_body.extend_from_slice(b"strl");
        hdrl_body.extend_from_slice(&strl_body);

        let mut movi_body = Vec::new();
        for fr in frames {
            movi_body.extend_from_slice(b"00dc");
            movi_body.extend_from_slice(&(fr.len() as u32).to_le_bytes());
            movi_body.extend_from_slice(fr);
            if fr.len() % 2 == 1 {
                movi_body.push(0);
            }
        }

        let mut avi_body = Vec::new();
        avi_body.extend_from_slice(b"AVI ");
        avi_body.extend_from_slice(b"LIST");
        avi_body.extend_from_slice(&((4 + hdrl_body.len()) as u32).to_le_bytes());
        avi_body.extend_from_slice(b"hdrl");
        avi_body.extend_from_slice(&hdrl_body);
        avi_body.extend_from_slice(b"LIST");
        avi_body.extend_from_slice(&((4 + movi_body.len()) as u32).to_le_bytes());
        avi_body.extend_from_slice(b"movi");
        avi_body.extend_from_slice(&movi_body);

        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(avi_body.len() as u32).to_le_bytes());
        out.extend_from_slice(&avi_body);
        out
    }

    #[test]
    fn decodes_synthetic_v1_v4_and_inter_skip_frames() {
        // 8x4 frame = 2 blocks: left block V1 grey=200, right block V4 quadrants [10,20,30,40].
        let mut cb_v1 = Vec::new();
        push_be16(&mut cb_v1, 0x2200);
        push_be16(&mut cb_v1, 4 + 6);
        cb_v1.extend_from_slice(&[200, 200, 200, 200, 0, 0]);

        let mut cb_v4 = Vec::new();
        push_be16(&mut cb_v4, 0x2000);
        push_be16(&mut cb_v4, 4 + 6 * 4);
        cb_v4.extend_from_slice(&[10, 10, 10, 10, 0, 0]);
        cb_v4.extend_from_slice(&[20, 20, 20, 20, 0, 0]);
        cb_v4.extend_from_slice(&[30, 30, 30, 30, 0, 0]);
        cb_v4.extend_from_slice(&[40, 40, 40, 40, 0, 0]);

        // 0x3000: bit0=0 (V1 idx 0), bit1=1 (V4 idx 0,1,2,3) -> 0x4000_0000
        let mut vec0 = Vec::new();
        push_be16(&mut vec0, 0x3000);
        push_be16(&mut vec0, 4 + 4 + 1 + 4);
        vec0.extend_from_slice(&0x4000_0000u32.to_be_bytes());
        vec0.extend_from_slice(&[0, 0, 1, 2, 3]);

        let mut strip0 = Vec::new();
        let s0_sz = (12 + cb_v1.len() + cb_v4.len() + vec0.len()) as u16;
        push_be16(&mut strip0, 0x1000);
        push_be16(&mut strip0, s0_sz);
        push_be16(&mut strip0, 0);
        push_be16(&mut strip0, 0);
        push_be16(&mut strip0, 4);
        push_be16(&mut strip0, 8);
        strip0.extend_from_slice(&cb_v1);
        strip0.extend_from_slice(&cb_v4);
        strip0.extend_from_slice(&vec0);

        let f0_len = 10 + strip0.len();
        let mut f0 = vec![0, (f0_len >> 16) as u8, (f0_len >> 8) as u8, f0_len as u8];
        push_be16(&mut f0, 8);
        push_be16(&mut f0, 4);
        push_be16(&mut f0, 1);
        f0.extend_from_slice(&strip0);

        // Frame 1 (inter): update V1[0] to 150, skip left block (bit=0), update right block via V1[0] (bits=1,0 -> 0x4000_0000).
        let mut cb1_v1 = Vec::new();
        push_be16(&mut cb1_v1, 0x2200);
        push_be16(&mut cb1_v1, 4 + 6);
        cb1_v1.extend_from_slice(&[150, 150, 150, 150, 0, 0]);
        let mut vec1 = Vec::new();
        push_be16(&mut vec1, 0x3100);
        push_be16(&mut vec1, 4 + 4 + 1);
        vec1.extend_from_slice(&0x4000_0000u32.to_be_bytes());
        vec1.push(0);

        let mut strip1 = Vec::new();
        let s1_sz = (12 + cb1_v1.len() + vec1.len()) as u16;
        push_be16(&mut strip1, 0x1100);
        push_be16(&mut strip1, s1_sz);
        push_be16(&mut strip1, 0);
        push_be16(&mut strip1, 0);
        push_be16(&mut strip1, 4);
        push_be16(&mut strip1, 8);
        strip1.extend_from_slice(&cb1_v1);
        strip1.extend_from_slice(&vec1);

        let f1_len = 10 + strip1.len();
        let mut f1 = vec![1, (f1_len >> 16) as u8, (f1_len >> 8) as u8, f1_len as u8];
        push_be16(&mut f1, 8);
        push_be16(&mut f1, 4);
        push_be16(&mut f1, 1);
        f1.extend_from_slice(&strip1);

        let bytes = build_synthetic_avi(8, 4, &[f0, f1]);
        let avi = CinepakAvi::from_bytes(&bytes).unwrap();
        assert_eq!((avi.width, avi.height, avi.frame_count()), (8, 4, 2));
        assert!((avi.fps - 15.0).abs() < 1e-6);

        let mut dec = CinepakDecoder::new(avi.width, avi.height);
        dec.decode_frame(avi.frame_bytes(0).unwrap()).unwrap();
        // (0,0) = 200, (4,0) = 10, (6,0) = 20, (4,2) = 30, (6,2) = 40
        assert_eq!(&dec.rgba()[0..4], &[200, 200, 200, 255]);
        assert_eq!(&dec.rgba()[4 * 4..4 * 4 + 4], &[10, 10, 10, 255]);
        assert_eq!(&dec.rgba()[6 * 4..6 * 4 + 4], &[20, 20, 20, 255]);
        assert_eq!(&dec.rgba()[(2 * 8 + 4) * 4..(2 * 8 + 4) * 4 + 4], &[30, 30, 30, 255]);
        assert_eq!(&dec.rgba()[(2 * 8 + 6) * 4..(2 * 8 + 6) * 4 + 4], &[40, 40, 40, 255]);

        dec.decode_frame(avi.frame_bytes(1).unwrap()).unwrap();
        // Left block skipped (kept at 200), right block overwritten to 150.
        assert_eq!(&dec.rgba()[0..4], &[200, 200, 200, 255]);
        assert_eq!(&dec.rgba()[4 * 4..4 * 4 + 4], &[150, 150, 150, 255]);
        assert_eq!(&dec.rgba()[(3 * 8 + 7) * 4..(3 * 8 + 7) * 4 + 4], &[150, 150, 150, 255]);
    }

    #[test]
    fn decodes_real_mask_cinepak_avis_if_present() {
        let Some(root) = [
            Path::new("MASK"),
            Path::new("../MASK"),
            Path::new("../../MASK"),
        ]
        .into_iter()
        .find(|p| p.join("W32mdl_1.avi").is_file())
        else {
            return;
        };

        for (file, expected_frames) in [("W32mdl_1.avi", 255usize), ("W32ndg_1.avi", 774usize)] {
            let path = root.join(file);
            assert!(CinepakAvi::is_cinepak_avi(&path), "{file} must detect as cvid");
            let avi = CinepakAvi::open(&path).unwrap();
            assert_eq!((avi.width, avi.height, avi.frame_count()), (640, 480, expected_frames), "{file}");
            assert!((avi.fps - 15.0).abs() < 0.05, "{file} fps={}", avi.fps);

            let mut dec = CinepakDecoder::new(avi.width, avi.height);
            let mid = expected_frames / 2;
            let mut upper_nonblack = 0usize;
            let mut lower_nonblack = 0usize;
            for i in 0..avi.frame_count() {
                dec.decode_frame(avi.frame_bytes(i).unwrap()).unwrap();
                if i == mid {
                    let half = (640 * 240) * 4;
                    upper_nonblack = dec.rgba()[..half]
                        .chunks_exact(4)
                        .filter(|p| p[0] > 8 || p[1] > 8 || p[2] > 8)
                        .count();
                    lower_nonblack = dec.rgba()[half..]
                        .chunks_exact(4)
                        .filter(|p| p[0] > 8 || p[1] > 8 || p[2] > 8)
                        .count();
                }
            }
            assert!(
                upper_nonblack > 1000 && lower_nonblack > 1000,
                "{file} mid frame {mid} must have lit pixels across upper ({upper_nonblack}) and lower ({lower_nonblack}) strips"
            );
        }

        let h264 = root.join("w32opn_1.avi");
        if h264.is_file() {
            assert!(!CinepakAvi::is_cinepak_avi(&h264), "w32opn_1.avi is H.264, not cvid");
        }
    }
}
