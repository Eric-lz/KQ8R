//! Pure-Rust Cinepak (`cvid`) video decoder built on [`crate::avi::AviFile`].
//!
//! Used by `kq8-viewer` to play legacy Cinepak `.avi` cutscenes (`W32mdl_1.avi`
//! and `W32ndg_1.avi`, `submenus.md` rule 27) directly inside the game window
//! without needing a 64-bit `iccvid.dll` VFW codec on Windows 11.

use std::path::Path;

use crate::aud::Sound;
use crate::avi::AviFile;

/// Decoded container metadata + raw compressed Cinepak video chunks and audio track.
#[derive(Debug, Clone)]
pub struct CinepakAvi {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    avi: AviFile,
}

impl CinepakAvi {
    /// Returns `true` if `path` looks like a RIFF AVI whose video stream uses Cinepak (`cvid`).
    pub fn is_cinepak_avi(path: &Path) -> bool {
        AviFile::probe(path).is_ok_and(|info| info.video.is_cinepak())
    }

    /// Reads an entire Cinepak AVI from `path` into memory (`W32mdl_1.avi` / `W32ndg_1.avi`).
    pub fn open(path: &Path) -> Result<Self, String> {
        let avi = AviFile::open(path)?;
        Self::from_avi(avi)
    }

    /// Parses a Cinepak AVI from an in-memory RIFF byte buffer.
    pub fn from_bytes(data: &[u8]) -> Result<Self, String> {
        let avi = AviFile::from_bytes(data)?;
        Self::from_avi(avi)
    }

    /// Wraps an already-parsed [`AviFile`] if its video stream uses Cinepak (`cvid`).
    pub fn from_avi(avi: AviFile) -> Result<Self, String> {
        if !avi.info.video.is_cinepak() {
            return Err(format!("not a Cinepak (cvid) AVI (fourcc {})", avi.info.video.fourcc_str()));
        }
        Ok(Self {
            width: avi.info.video.width,
            height: avi.info.video.height,
            fps: avi.info.video.fps,
            avi,
        })
    }

    pub fn frame_count(&self) -> usize {
        self.avi.video_frames.len()
    }

    pub fn frame_bytes(&self, idx: usize) -> Option<&[u8]> {
        self.avi.video_frames.get(idx).map(|v| v.as_slice())
    }

    pub fn duration_ms(&self) -> f64 {
        (self.avi.video_frames.len() as f64 / self.fps.max(1.0)) * 1000.0
    }

    /// Decodes the AVI's audio stream (MS ADPCM or PCM) into a 16-bit [`Sound`].
    pub fn decode_audio(&self) -> Option<Sound> {
        self.avi.decode_audio()
    }
}

#[inline]
fn be_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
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
