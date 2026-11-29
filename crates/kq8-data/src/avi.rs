//! General RIFF/AVI demuxer and pure-Rust AVI audio decoder (PCM + MS ADPCM).
//!
//! Splits any AVI file (including original CD `.dll` Indeo 5 files and GOG `.avi`
//! Cinepak/H.264 conversions) into its video stream chunks and decoded PCM 16-bit
//! [`Sound`] audio track for `kq8-audio`.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::aud::{Kind, Sound};

const DEFAULT_MS_ADPCM_COEFS: [(i16, i16); 7] = [
    (256, 0),
    (512, -256),
    (0, 0),
    (192, 64),
    (240, 0),
    (460, -208),
    (392, -232),
];

const MS_ADPCM_ADAPTATION_TABLE: [i32; 16] = [
    230, 230, 230, 230, 307, 409, 512, 614,
    768, 614, 512, 409, 307, 230, 230, 230,
];

#[derive(Debug, Clone)]
pub struct AviVideoInfo {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub fourcc: [u8; 4],
    pub stream_idx: u8,
    pub total_frames: u32,
}

impl AviVideoInfo {
    pub fn fourcc_str(&self) -> String {
        String::from_utf8_lossy(&self.fourcc).into_owned()
    }

    pub fn is_cinepak(&self) -> bool {
        self.fourcc.eq_ignore_ascii_case(b"cvid")
    }
}

#[derive(Debug, Clone)]
pub enum AviAudioFormat {
    Pcm {
        channels: u16,
        rate: u32,
        bits: u16,
    },
    MsAdpcm {
        channels: u16,
        rate: u32,
        block_align: u16,
        samples_per_block: u16,
        coefs: Vec<(i16, i16)>,
    },
    Other {
        format_tag: u16,
        channels: u16,
        rate: u32,
    },
}

#[derive(Debug, Clone)]
pub struct AviAudioInfo {
    pub stream_idx: u8,
    pub format: AviAudioFormat,
}

#[derive(Debug, Clone)]
pub struct AviInfo {
    pub video: AviVideoInfo,
    pub audio: Option<AviAudioInfo>,
}

/// Parsed RIFF/AVI container holding compressed video frames and raw audio chunks.
#[derive(Debug, Clone)]
pub struct AviFile {
    pub info: AviInfo,
    pub video_frames: Vec<Vec<u8>>,
    pub audio_chunks: Vec<Vec<u8>>,
}

impl AviFile {
    /// Reads up to 64 KB from `path` and parses only the RIFF `'hdrl'` metadata.
    pub fn probe(path: &Path) -> Result<AviInfo, String> {
        let mut file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
        let mut head = vec![0u8; 65_536];
        let n = file.read(&mut head).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        parse_avi_info(&head[..n]).ok_or_else(|| format!("{} is not a valid AVI video", path.display()))
    }

    /// Reads an entire AVI file into memory and extracts all video & audio chunks.
    pub fn open(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        Self::from_bytes(&bytes)
    }

    /// Parses an AVI container from an in-memory RIFF byte slice.
    pub fn from_bytes(data: &[u8]) -> Result<Self, String> {
        let info = parse_avi_info(data).ok_or_else(|| "not a valid RIFF AVI file".to_string())?;
        let mut video_frames = Vec::new();
        let mut audio_chunks = Vec::new();
        collect_movi_chunks(
            data,
            info.video.stream_idx,
            info.audio.as_ref().map(|a| a.stream_idx),
            &mut video_frames,
            &mut audio_chunks,
        )?;
        if video_frames.is_empty() {
            return Err("AVI contains no video frames".into());
        }
        Ok(Self {
            info,
            video_frames,
            audio_chunks,
        })
    }

    /// Decodes the AVI's audio track (PCM or MS ADPCM) into a 16-bit signed [`Sound`].
    /// Returns `None` if the AVI has no audio stream or uses an unsupported audio tag.
    pub fn decode_audio(&self) -> Option<Sound> {
        let aud = self.info.audio.as_ref()?;
        if self.audio_chunks.is_empty() {
            return None;
        }
        let total_bytes: usize = self.audio_chunks.iter().map(|c| c.len()).sum();
        if total_bytes == 0 {
            return None;
        }
        let mut raw = Vec::with_capacity(total_bytes);
        for c in &self.audio_chunks {
            raw.extend_from_slice(c);
        }

        let (rate, channels, bits_reported, samples) = match &aud.format {
            AviAudioFormat::Pcm { channels, rate, bits } => {
                if *channels == 0 || *rate == 0 {
                    return None;
                }
                let samples = decode_pcm(&raw, *bits)?;
                (*rate, *channels, *bits, samples)
            }
            AviAudioFormat::MsAdpcm {
                channels,
                rate,
                block_align,
                samples_per_block,
                coefs,
            } => {
                if !matches!(*channels, 1 | 2) || *rate == 0 {
                    return None;
                }
                let samples = decode_ms_adpcm(&raw, *channels, *block_align as usize, *samples_per_block as usize, coefs)?;
                (*rate, *channels, 4, samples)
            }
            AviAudioFormat::Other { .. } => return None,
        };

        if samples.is_empty() {
            return None;
        }
        let peak = samples.iter().map(|&s| (s as i32).unsigned_abs()).max().unwrap_or(0);
        Some(Sound {
            kind: Kind::Wav { bits: bits_reported },
            rate,
            channels,
            samples,
            declared_len: total_bytes as u64,
            present_len: total_bytes as u64,
            wraps: 0,
            peak,
        })
    }
}

#[inline]
fn le_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn le_i16(b: &[u8], off: usize) -> Option<i16> {
    let s = b.get(off..off + 2)?;
    Some(i16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn le_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn le_i32(b: &[u8], off: usize) -> Option<i32> {
    let s = b.get(off..off + 4)?;
    Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn parse_avi_info(data: &[u8]) -> Option<AviInfo> {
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

fn parse_hdrl(hdrl: &[u8]) -> Option<AviInfo> {
    let mut pos = 0usize;
    let mut avih_us_per_frame = 0u32;
    let mut avih_total_frames = 0u32;
    let mut avih_w = 0u32;
    let mut avih_h = 0u32;
    let mut stream_idx: u8 = 0;
    let mut video: Option<AviVideoInfo> = None;
    let mut audio: Option<AviAudioInfo> = None;

    while pos + 8 <= hdrl.len() {
        let tag = &hdrl[pos..pos + 4];
        let sz = le_u32(hdrl, pos + 4)? as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(sz).min(hdrl.len());
        let payload = &hdrl[payload_start..payload_end];

        if tag == b"avih" && payload.len() >= 40 {
            avih_us_per_frame = le_u32(payload, 0).unwrap_or(0);
            avih_total_frames = le_u32(payload, 16).unwrap_or(0);
            avih_w = le_u32(payload, 32).unwrap_or(0);
            avih_h = le_u32(payload, 36).unwrap_or(0);
        } else if tag == b"LIST" && payload.len() >= 4 && &payload[0..4] == b"strl" {
            match parse_strl(
                &payload[4..],
                stream_idx,
                avih_w,
                avih_h,
                avih_us_per_frame,
                avih_total_frames,
            ) {
                Some(StrlKind::Video(v)) if video.is_none() => video = Some(v),
                Some(StrlKind::Audio(a)) if audio.is_none() => audio = Some(a),
                _ => {}
            }
            stream_idx = stream_idx.saturating_add(1);
        }

        let step = 8usize.saturating_add(sz).saturating_add(sz & 1);
        if step == 0 {
            break;
        }
        pos = pos.saturating_add(step);
    }

    video.map(|v| AviInfo { video: v, audio })
}

enum StrlKind {
    Video(AviVideoInfo),
    Audio(AviAudioInfo),
}

fn parse_strl(
    strl: &[u8],
    stream_idx: u8,
    avih_w: u32,
    avih_h: u32,
    avih_us: u32,
    avih_total_frames: u32,
) -> Option<StrlKind> {
    let mut pos = 0usize;
    let mut kind: Option<&'static str> = None;
    let mut strh_handler = [0u8; 4];
    let mut strh_length = 0u32;
    let mut scale = 0u32;
    let mut rate = 0u32;

    let mut w = avih_w;
    let mut h = avih_h;
    let mut fmt_fourcc: Option<[u8; 4]> = None;
    let mut audio_format: Option<AviAudioFormat> = None;

    while pos + 8 <= strl.len() {
        let tag = &strl[pos..pos + 4];
        let sz = le_u32(strl, pos + 4)? as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(sz).min(strl.len());
        let payload = &strl[payload_start..payload_end];

        if tag == b"strh" && payload.len() >= 36 {
            if payload[0..4].eq_ignore_ascii_case(b"vids") {
                kind = Some("vids");
            } else if payload[0..4].eq_ignore_ascii_case(b"auds") {
                kind = Some("auds");
            }
            strh_handler.copy_from_slice(&payload[4..8]);
            scale = le_u32(payload, 20).unwrap_or(0);
            rate = le_u32(payload, 24).unwrap_or(0);
            strh_length = le_u32(payload, 32).unwrap_or(0);
        } else if tag == b"strf" {
            match kind {
                Some("vids") if payload.len() >= 20 => {
                    let bw = le_i32(payload, 4).unwrap_or(0);
                    let bh = le_i32(payload, 8).unwrap_or(0).unsigned_abs();
                    if bw > 0 {
                        w = bw as u32;
                    }
                    if bh > 0 {
                        h = bh;
                    }
                    let mut cc = [0u8; 4];
                    cc.copy_from_slice(&payload[16..20]);
                    fmt_fourcc = Some(cc);
                }
                Some("auds") if payload.len() >= 16 => {
                    let tag_id = le_u16(payload, 0).unwrap_or(0);
                    let channels = le_u16(payload, 2).unwrap_or(0);
                    let sample_rate = le_u32(payload, 4).unwrap_or(0);
                    let block_align = le_u16(payload, 12).unwrap_or(0);
                    let bits = le_u16(payload, 14).unwrap_or(0);
                    audio_format = Some(match tag_id {
                        0x0001 => AviAudioFormat::Pcm {
                            channels,
                            rate: sample_rate,
                            bits,
                        },
                        0x0002 => {
                            let samples_per_block = le_u16(payload, 18).unwrap_or(0);
                            let ncoef = le_u16(payload, 20).unwrap_or(0) as usize;
                            let mut coefs = Vec::with_capacity(ncoef);
                            for i in 0..ncoef {
                                let off = 22 + i * 4;
                                if let (Some(c1), Some(c2)) = (le_i16(payload, off), le_i16(payload, off + 2)) {
                                    coefs.push((c1, c2));
                                }
                            }
                            if coefs.is_empty() {
                                coefs.extend_from_slice(&DEFAULT_MS_ADPCM_COEFS);
                            }
                            AviAudioFormat::MsAdpcm {
                                channels,
                                rate: sample_rate,
                                block_align,
                                samples_per_block,
                                coefs,
                            }
                        }
                        other => AviAudioFormat::Other {
                            format_tag: other,
                            channels,
                            rate: sample_rate,
                        },
                    });
                }
                _ => {}
            }
        }

        let step = 8usize.saturating_add(sz).saturating_add(sz & 1);
        if step == 0 {
            break;
        }
        pos = pos.saturating_add(step);
    }

    match kind {
        Some("vids") if w > 0 && h > 0 => {
            let fourcc = match fmt_fourcc {
                Some(cc) if cc != [0, 0, 0, 0] => cc,
                _ => strh_handler,
            };
            let fps = if scale > 0 && rate > 0 {
                rate as f64 / scale as f64
            } else if avih_us > 0 {
                1_000_000.0 / avih_us as f64
            } else {
                15.0
            };
            let total_frames = if strh_length > 0 { strh_length } else { avih_total_frames };
            Some(StrlKind::Video(AviVideoInfo {
                width: w,
                height: h,
                fps,
                fourcc,
                stream_idx,
                total_frames,
            }))
        }
        Some("auds") => audio_format.map(|format| {
            StrlKind::Audio(AviAudioInfo {
                stream_idx,
                format,
            })
        }),
        _ => None,
    }
}

fn collect_movi_chunks(
    data: &[u8],
    vid_idx: u8,
    aud_idx: Option<u8>,
    video_out: &mut Vec<Vec<u8>>,
    audio_out: &mut Vec<Vec<u8>>,
) -> Result<(), String> {
    let riff_end = le_u32(data, 4)
        .map(|sz| (8usize + sz as usize).min(data.len()))
        .unwrap_or(data.len());
    let mut pos = 12usize;
    let vid_prefix = format!("{vid_idx:02}");
    let wb_tag = aud_idx.map(|i| format!("{i:02}wb"));

    while pos + 8 <= riff_end {
        let tag = &data[pos..pos + 4];
        let sz = le_u32(data, pos + 4).ok_or_else(|| "truncated AVI chunk size".to_string())? as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(sz).min(data.len());
        if tag == b"LIST" && payload_start + 4 <= payload_end && &data[payload_start..payload_start + 4] == b"movi" {
            collect_movi_list(
                &data[payload_start + 4..payload_end],
                vid_prefix.as_bytes(),
                wb_tag.as_ref().map(|s| s.as_bytes()),
                video_out,
                audio_out,
            );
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

fn collect_movi_list(
    list: &[u8],
    vid_prefix: &[u8],
    wb_tag: Option<&[u8]>,
    video_out: &mut Vec<Vec<u8>>,
    audio_out: &mut Vec<Vec<u8>>,
) {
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
            collect_movi_list(&list[payload_start + 4..payload_end], vid_prefix, wb_tag, video_out, audio_out);
        } else if &tag[0..2] == vid_prefix
            && (tag[2..4].eq_ignore_ascii_case(b"dc")
                || tag[2..4].eq_ignore_ascii_case(b"db")
                || tag[2..4].eq_ignore_ascii_case(b"iv"))
        {
            video_out.push(list[payload_start..payload_end].to_vec());
        } else if wb_tag.is_some_and(|w| tag.eq_ignore_ascii_case(w)) {
            audio_out.push(list[payload_start..payload_end].to_vec());
        }
        let step = 8usize.saturating_add(sz).saturating_add(sz & 1);
        if step == 0 {
            break;
        }
        pos = pos.saturating_add(step);
    }
}

fn decode_pcm(raw: &[u8], bits: u16) -> Option<Vec<i16>> {
    match bits {
        16 => Some(
            raw.chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect(),
        ),
        8 => Some(raw.iter().map(|&b| ((b as i16) - 128) * 256).collect()),
        _ => None,
    }
}

fn decode_ms_adpcm(
    raw: &[u8],
    channels: u16,
    block_align: usize,
    samples_per_block: usize,
    coefs: &[(i16, i16)],
) -> Option<Vec<i16>> {
    let ch = channels as usize;
    let hdr_len = ch * 7;
    if block_align < hdr_len || coefs.is_empty() {
        return None;
    }

    let step_nibble = |nib: u8, s1: &mut i32, s2: &mut i32, delta: &mut i32, c1: i32, c2: i32| -> i16 {
        let signed_n = if nib >= 8 { nib as i32 - 16 } else { nib as i32 };
        let pred = ((*s1 * c1 + *s2 * c2) >> 8) + signed_n * *delta;
        let clamped = pred.clamp(-32_768, 32_767);
        *s2 = *s1;
        *s1 = clamped;
        *delta = ((MS_ADPCM_ADAPTATION_TABLE[nib as usize] * *delta) >> 8).max(16);
        clamped as i16
    };

    let mut out = Vec::new();
    for blk in raw.chunks(block_align) {
        if blk.len() < hdr_len {
            break;
        }
        if ch == 2 {
            let p0 = (blk[0] as usize).min(coefs.len() - 1);
            let p1 = (blk[1] as usize).min(coefs.len() - 1);
            let (c1_0, c2_0) = (coefs[p0].0 as i32, coefs[p0].1 as i32);
            let (c1_1, c2_1) = (coefs[p1].0 as i32, coefs[p1].1 as i32);
            let mut d0 = le_i16(blk, 2)? as i32;
            let mut d1 = le_i16(blk, 4)? as i32;
            let mut s1_0 = le_i16(blk, 6)? as i32;
            let mut s1_1 = le_i16(blk, 8)? as i32;
            let s2_0_init = le_i16(blk, 10)? as i32;
            let s2_1_init = le_i16(blk, 12)? as i32;
            let (mut s2_0, mut s2_1) = (s2_0_init, s2_1_init);

            out.push(s2_0 as i16);
            out.push(s2_1 as i16);
            out.push(s1_0 as i16);
            out.push(s1_1 as i16);
            let mut frames = 2usize;

            for &byte in &blk[14..] {
                if samples_per_block > 0 && frames >= samples_per_block {
                    break;
                }
                let n0 = (byte >> 4) & 0x0F;
                let n1 = byte & 0x0F;
                let y0 = step_nibble(n0, &mut s1_0, &mut s2_0, &mut d0, c1_0, c2_0);
                let y1 = step_nibble(n1, &mut s1_1, &mut s2_1, &mut d1, c1_1, c2_1);
                out.push(y0);
                out.push(y1);
                frames += 1;
            }
        } else {
            let p = (blk[0] as usize).min(coefs.len() - 1);
            let (c1, c2) = (coefs[p].0 as i32, coefs[p].1 as i32);
            let mut delta = le_i16(blk, 1)? as i32;
            let mut s1 = le_i16(blk, 3)? as i32;
            let mut s2 = le_i16(blk, 5)? as i32;

            out.push(s2 as i16);
            out.push(s1 as i16);
            let mut frames = 2usize;

            for &byte in &blk[7..] {
                for nib in [(byte >> 4) & 0x0F, byte & 0x0F] {
                    if samples_per_block > 0 && frames >= samples_per_block {
                        break;
                    }
                    let y = step_nibble(nib, &mut s1, &mut s2, &mut delta, c1, c2);
                    out.push(y);
                    frames += 1;
                }
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn build_test_avi(
        w: u32,
        h: u32,
        v_fourcc: &[u8; 4],
        frames: &[Vec<u8>],
        aud_strf: Option<&[u8]>,
        aud_chunks: &[Vec<u8>],
    ) -> Vec<u8> {
        let mut strh = vec![0u8; 56];
        strh[0..4].copy_from_slice(b"vids");
        strh[4..8].copy_from_slice(v_fourcc);
        strh[20..24].copy_from_slice(&1u32.to_le_bytes());
        strh[24..28].copy_from_slice(&15u32.to_le_bytes());
        strh[32..36].copy_from_slice(&(frames.len() as u32).to_le_bytes());

        let mut strf = vec![0u8; 40];
        strf[0..4].copy_from_slice(&40u32.to_le_bytes());
        strf[4..8].copy_from_slice(&(w as i32).to_le_bytes());
        strf[8..12].copy_from_slice(&(h as i32).to_le_bytes());
        strf[16..20].copy_from_slice(v_fourcc);

        let mut strl0 = Vec::new();
        strl0.extend_from_slice(b"strh");
        strl0.extend_from_slice(&(strh.len() as u32).to_le_bytes());
        strl0.extend_from_slice(&strh);
        strl0.extend_from_slice(b"strf");
        strl0.extend_from_slice(&(strf.len() as u32).to_le_bytes());
        strl0.extend_from_slice(&strf);

        let mut avih = vec![0u8; 56];
        avih[0..4].copy_from_slice(&66_666u32.to_le_bytes());
        avih[16..20].copy_from_slice(&(frames.len() as u32).to_le_bytes());
        avih[32..36].copy_from_slice(&w.to_le_bytes());
        avih[36..40].copy_from_slice(&h.to_le_bytes());

        let mut hdrl = Vec::new();
        hdrl.extend_from_slice(b"avih");
        hdrl.extend_from_slice(&(avih.len() as u32).to_le_bytes());
        hdrl.extend_from_slice(&avih);
        hdrl.extend_from_slice(b"LIST");
        hdrl.extend_from_slice(&((4 + strl0.len()) as u32).to_le_bytes());
        hdrl.extend_from_slice(b"strl");
        hdrl.extend_from_slice(&strl0);

        if let Some(afmt) = aud_strf {
            let mut astrh = vec![0u8; 56];
            astrh[0..4].copy_from_slice(b"auds");
            let mut strl1 = Vec::new();
            strl1.extend_from_slice(b"strh");
            strl1.extend_from_slice(&(astrh.len() as u32).to_le_bytes());
            strl1.extend_from_slice(&astrh);
            strl1.extend_from_slice(b"strf");
            strl1.extend_from_slice(&(afmt.len() as u32).to_le_bytes());
            strl1.extend_from_slice(afmt);
            if afmt.len() % 2 == 1 {
                strl1.push(0);
            }
            hdrl.extend_from_slice(b"LIST");
            hdrl.extend_from_slice(&((4 + strl1.len()) as u32).to_le_bytes());
            hdrl.extend_from_slice(b"strl");
            hdrl.extend_from_slice(&strl1);
        }

        let mut movi = Vec::new();
        for fr in frames {
            movi.extend_from_slice(b"00dc");
            movi.extend_from_slice(&(fr.len() as u32).to_le_bytes());
            movi.extend_from_slice(fr);
            if fr.len() % 2 == 1 {
                movi.push(0);
            }
        }
        for ac in aud_chunks {
            movi.extend_from_slice(b"01wb");
            movi.extend_from_slice(&(ac.len() as u32).to_le_bytes());
            movi.extend_from_slice(ac);
            if ac.len() % 2 == 1 {
                movi.push(0);
            }
        }

        let mut avi = Vec::new();
        avi.extend_from_slice(b"RIFF");
        let total_sz = 4 + (8 + hdrl.len() + 4) + (8 + movi.len() + 4);
        avi.extend_from_slice(&(total_sz as u32).to_le_bytes());
        avi.extend_from_slice(b"AVI ");
        avi.extend_from_slice(b"LIST");
        avi.extend_from_slice(&((4 + hdrl.len()) as u32).to_le_bytes());
        avi.extend_from_slice(b"hdrl");
        avi.extend_from_slice(&hdrl);
        avi.extend_from_slice(b"LIST");
        avi.extend_from_slice(&((4 + movi.len()) as u32).to_le_bytes());
        avi.extend_from_slice(b"movi");
        avi.extend_from_slice(&movi);
        avi
    }

    #[test]
    fn decodes_synthetic_pcm_and_stereo_ms_adpcm_avi_audio() {
        // 16-bit stereo PCM
        let mut pcm_fmt = vec![0u8; 16];
        pcm_fmt[0..2].copy_from_slice(&1u16.to_le_bytes());
        pcm_fmt[2..4].copy_from_slice(&2u16.to_le_bytes());
        pcm_fmt[4..8].copy_from_slice(&22050u32.to_le_bytes());
        pcm_fmt[12..14].copy_from_slice(&4u16.to_le_bytes());
        pcm_fmt[14..16].copy_from_slice(&16u16.to_le_bytes());
        let pcm_data: Vec<u8> = [100i16, -200, 300, -400].iter().flat_map(|s| s.to_le_bytes()).collect();
        let avi_pcm = AviFile::from_bytes(&build_test_avi(8, 4, b"cvid", &[vec![0]], Some(&pcm_fmt), &[pcm_data])).unwrap();
        let snd_pcm = avi_pcm.decode_audio().unwrap();
        assert_eq!((snd_pcm.rate, snd_pcm.channels, snd_pcm.peak), (22050, 2, 400));
        assert_eq!(snd_pcm.samples, vec![100, -200, 300, -400]);

        // Stereo MS-ADPCM block (predictor 0 -> (256, 0), s2=[10,20], s1=[30,40], delta=[16,16], nibbles=[0x23, 0x1E])
        let mut adpcm_fmt = vec![0u8; 22 + 7 * 4];
        adpcm_fmt[0..2].copy_from_slice(&2u16.to_le_bytes());
        adpcm_fmt[2..4].copy_from_slice(&2u16.to_le_bytes());
        adpcm_fmt[4..8].copy_from_slice(&22050u32.to_le_bytes());
        adpcm_fmt[12..14].copy_from_slice(&16u16.to_le_bytes());
        adpcm_fmt[14..16].copy_from_slice(&4u16.to_le_bytes());
        adpcm_fmt[16..18].copy_from_slice(&32u16.to_le_bytes());
        adpcm_fmt[18..20].copy_from_slice(&4u16.to_le_bytes());
        adpcm_fmt[20..22].copy_from_slice(&7u16.to_le_bytes());
        for (i, (c1, c2)) in DEFAULT_MS_ADPCM_COEFS.iter().enumerate() {
            adpcm_fmt[22 + i * 4..24 + i * 4].copy_from_slice(&c1.to_le_bytes());
            adpcm_fmt[24 + i * 4..26 + i * 4].copy_from_slice(&c2.to_le_bytes());
        }
        let mut blk = vec![0u8; 16];
        blk[0] = 0;
        blk[1] = 0;
        blk[2..4].copy_from_slice(&16i16.to_le_bytes());
        blk[4..6].copy_from_slice(&16i16.to_le_bytes());
        blk[6..8].copy_from_slice(&30i16.to_le_bytes());
        blk[8..10].copy_from_slice(&40i16.to_le_bytes());
        blk[10..12].copy_from_slice(&10i16.to_le_bytes());
        blk[12..14].copy_from_slice(&20i16.to_le_bytes());
        blk[14] = 0x23; // L:+2*16 -> 62, R:+3*16 -> 88
        blk[15] = 0x1E; // L:+1*16 -> 78, R:-2*16 -> 56
        let avi_adpcm = AviFile::from_bytes(&build_test_avi(8, 4, b"cvid", &[vec![0]], Some(&adpcm_fmt), &[blk])).unwrap();
        let snd_adpcm = avi_adpcm.decode_audio().unwrap();
        assert_eq!(snd_adpcm.samples, vec![10, 20, 30, 40, 62, 88, 78, 56]);
    }

    #[test]
    fn probes_and_decodes_audio_across_all_mask_avi_and_dll_files_if_present() {
        let Some(root) = [
            Path::new("MASK"),
            Path::new("../MASK"),
            Path::new("../../MASK"),
        ]
        .into_iter()
        .find(|p| p.join("W32mdl_1.dll").is_file() || p.join("W32mdl_1.avi").is_file())
        else {
            return;
        };

        let cases = [
            ("W32mdl_1.avi", b"cvid", Some(255usize)),
            ("W32ndg_1.avi", b"cvid", Some(774usize)),
            ("w32opn_1.avi", b"H264", None),
            ("W32opn_1.dll", b"IV50", None),
            ("W32mdl_1.dll", b"IV50", Some(255usize)),
            ("W32ndg_1.dll", b"IV50", Some(774usize)),
        ];
        let mut checked = 0usize;
        for (file, expected_cc, expected_frames) in cases {
            let path = root.join(file);
            if !path.is_file() {
                continue;
            }
            checked += 1;
            let info = AviFile::probe(&path).unwrap();
            assert_eq!((info.video.width, info.video.height), (640, 480), "{file}");
            assert!(
                info.video.fourcc.eq_ignore_ascii_case(expected_cc),
                "{file}: got fourcc {}",
                info.video.fourcc_str()
            );

            let avi = AviFile::open(&path).unwrap();
            assert_eq!(avi.video_frames.len(), info.video.total_frames as usize, "{file}");
            if let Some(n) = expected_frames {
                assert_eq!(avi.video_frames.len(), n, "{file}");
            } else {
                assert!(avi.video_frames.len() > 1000, "{file}");
            }
            let video_secs = avi.video_frames.len() as f64 / avi.info.video.fps;
            let snd = avi.decode_audio().expect("audio track must decode");
            assert_eq!((snd.rate, snd.channels), (22_050, 2), "{file}");
            assert!(snd.peak > 1_000, "{file}: silent audio?");
            assert!(
                (snd.seconds() - video_secs).abs() < 2.5,
                "{file}: audio {:.2}s vs video {:.2}s",
                snd.seconds(),
                video_secs
            );
        }
        assert!(checked > 0, "expected at least one movie file in MASK/");
    }
}
