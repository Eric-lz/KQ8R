//! Procedural PBR maps (`Rgba8Unorm`: R/G = tangent slope, B = coverage, A = roughness)
//! for every piece of Connor's armour (`con*.bmp`, `coniron.bmp`) and every weapon texture.
//!
//! Roughness convention shared with `object_light.wesl::plate_shading`:
//! - `0.20..0.72` (alpha 51..184): conductor (metal — steel, silver, bronze, gold, icy steel).
//! - `0.78..0.92` (alpha 199..235): dielectric (sculpted/stitched leather with soft grazing sheen).

use bevy::math::Vec2;

/// Returns true if `name` (case-insensitive) is one of Connor's 3rd-person body/armour
/// atlases (`con0.bmp`..`con69.bmp`, `coniron.bmp`, `conude.bmp`) eligible for 2× upscaling
/// in Enhanced mode.
pub(crate) fn is_connor_body_texture(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("con") && lower.ends_with(".bmp")
}

/// Edge-directed Catmull-Rom 2× upscaler with anti-ringing neighbourhood clamping and
/// subtle ring-free luminance unsharp masking (`sharpen` controls unsharp strength).
///
/// Designed for 1998 painted 8-bit textures (64×64, 128×128, 256×256):
/// - Preserves painted shading gradients and metal/leather texture detail.
/// - Follows diagonal edges (blades, sun rays, shield rims, scale curves) smoothly.
/// - Clamps bicubic & sharpen output to local min/max so dark outlines never ring or halo.
pub(crate) fn upscale_2x_with_sharpen(
    width: u32,
    height: u32,
    rgba: &[u8],
    sharpen: f32,
) -> (u32, u32, Vec<u8>) {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return (width, height, rgba.to_vec());
    }
    let (ow, oh) = (w * 2, h * 2);
    let mut pass1 = vec![0u8; ow * oh * 4];

    let sample = |x: isize, y: isize| -> [f32; 4] {
        let cx = x.clamp(0, (w - 1) as isize) as usize;
        let cy = y.clamp(0, (h - 1) as isize) as usize;
        let i = (cy * w + cx) * 4;
        [
            f32::from(rgba[i]),
            f32::from(rgba[i + 1]),
            f32::from(rgba[i + 2]),
            f32::from(rgba[i + 3]),
        ]
    };
    let luma = |c: [f32; 4]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    let cr_weight = |t: f32| -> f32 {
        let a = t.abs();
        if a <= 1.0 {
            (1.5 * a - 2.5) * a * a + 1.0
        } else if a < 2.0 {
            ((-0.5 * a + 2.5) * a - 4.0) * a + 2.0
        } else {
            0.0
        }
    };

    // Pass 1: Edge-directed Catmull-Rom 2× with 2×2 anti-ringing clamp.
    for oy in 0..oh {
        let sy = (oy as f32 + 0.5) * 0.5 - 0.5;
        let y0 = sy.floor() as isize;
        let fy = sy - y0 as f32;
        let wy = [
            cr_weight(fy + 1.0),
            cr_weight(fy),
            cr_weight(fy - 1.0),
            cr_weight(fy - 2.0),
        ];
        for ox in 0..ow {
            let sx = (ox as f32 + 0.5) * 0.5 - 0.5;
            let x0 = sx.floor() as isize;
            let fx = sx - x0 as f32;
            let wx = [
                cr_weight(fx + 1.0),
                cr_weight(fx),
                cr_weight(fx - 1.0),
                cr_weight(fx - 2.0),
            ];

            let mut acc = [0.0f32; 4];
            for (j, &w_y) in wy.iter().enumerate() {
                let yy = y0 + j as isize - 1;
                for (i, &w_x) in wx.iter().enumerate() {
                    let xx = x0 + i as isize - 1;
                    let c = sample(xx, yy);
                    let w_xy = w_x * w_y;
                    for k in 0..4 {
                        acc[k] += c[k] * w_xy;
                    }
                }
            }

            // Immediate 2×2 cell for diagonal edge direction & anti-ringing bounds.
            let c00 = sample(x0, y0);
            let c10 = sample(x0 + 1, y0);
            let c01 = sample(x0, y0 + 1);
            let c11 = sample(x0 + 1, y0 + 1);
            let d_main = (luma(c00) - luma(c11)).abs();
            let d_anti = (luma(c10) - luma(c01)).abs();
            let edge_diff = (d_main - d_anti).abs();
            if edge_diff > 18.0 {
                let blend = ((edge_diff - 18.0) / 48.0).clamp(0.0, 0.45);
                let dir = if d_main < d_anti {
                    // Interpolate along main diagonal (c00 <-> c11).
                    let t = (fx + fy) * 0.5;
                    [
                        c00[0] * (1.0 - t) + c11[0] * t,
                        c00[1] * (1.0 - t) + c11[1] * t,
                        c00[2] * (1.0 - t) + c11[2] * t,
                    ]
                } else {
                    // Interpolate along anti-diagonal (c10 <-> c01).
                    let t = ((1.0 - fx) + fy) * 0.5;
                    [
                        c10[0] * (1.0 - t) + c01[0] * t,
                        c10[1] * (1.0 - t) + c01[1] * t,
                        c10[2] * (1.0 - t) + c01[2] * t,
                    ]
                };
                for k in 0..3 {
                    acc[k] = acc[k] * (1.0 - blend) + dir[k] * blend;
                }
            }

            let out_i = (oy * ow + ox) * 4;
            for k in 0..3 {
                let lo = c00[k].min(c10[k]).min(c01[k]).min(c11[k]);
                let hi = c00[k].max(c10[k]).max(c01[k]).max(c11[k]);
                pass1[out_i + k] = acc[k].clamp(lo, hi).clamp(0.0, 255.0).round() as u8;
            }
            // Keep alpha clean without overshoot.
            let a_bilin = (c00[3] * (1.0 - fx) + c10[3] * fx) * (1.0 - fy)
                + (c01[3] * (1.0 - fx) + c11[3] * fx) * fy;
            pass1[out_i + 3] = a_bilin.clamp(0.0, 255.0).round() as u8;
        }
    }

    // Pass 2: Subtle ring-free luminance unsharp mask (3×3 Gaussian, clamped to 3×3 min/max).
    let mut out = pass1.clone();
    for oy in 0..oh {
        let ym = oy.saturating_sub(1);
        let yp = (oy + 1).min(oh - 1);
        for ox in 0..ow {
            let xm = ox.saturating_sub(1);
            let xp = (ox + 1).min(ow - 1);
            let idx = |x: usize, y: usize| (y * ow + x) * 4;
            let lum_at = |x: usize, y: usize| {
                let i = idx(x, y);
                0.299 * f32::from(pass1[i])
                    + 0.587 * f32::from(pass1[i + 1])
                    + 0.114 * f32::from(pass1[i + 2])
            };
            let l_c = lum_at(ox, oy);
            let l_blur = (lum_at(xm, ym)
                + 2.0 * lum_at(ox, ym)
                + lum_at(xp, ym)
                + 2.0 * lum_at(xm, oy)
                + 4.0 * l_c
                + 2.0 * lum_at(xp, oy)
                + lum_at(xm, yp)
                + 2.0 * lum_at(ox, yp)
                + lum_at(xp, yp))
                * (1.0 / 16.0);
            let delta = (l_c - l_blur) * sharpen;
            if delta.abs() < 0.25 {
                continue;
            }
            let i = idx(ox, oy);
            for k in 0..3 {
                let mut lo = pass1[i + k];
                let mut hi = pass1[i + k];
                for yy in [ym, oy, yp] {
                    for xx in [xm, ox, xp] {
                        let v = pass1[idx(xx, yy) + k];
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                }
                let v = (f32::from(pass1[i + k]) + delta).clamp(f32::from(lo), f32::from(hi));
                out[i + k] = v.round() as u8;
            }
        }
    }

    (ow as u32, oh as u32, out)
}

/// 2× edge-directed upscale (32% ring-free unsharp mask).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn upscale_2x(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    upscale_2x_with_sharpen(width, height, rgba, 0.32)
}

/// 4× edge-directed upscale via two chained 2× passes (30% then 22% ring-free sharpening)
/// so diagonal edges stay smooth without over-sharpening.
pub(crate) fn upscale_4x(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    let (w2, h2, pass2) = upscale_2x_with_sharpen(width, height, rgba, 0.30);
    upscale_2x_with_sharpen(w2, h2, &pass2, 0.22)
}

/// Returns true if `name` (case-insensitive) is one of Connor's 12 weapon/shield
/// texture sheets that receives a procedural PBR map.
/// Emissive flame overlays (`fireswrd.bmp`, `f_arrow.bmp`) are intentionally excluded.
pub(crate) fn is_weapon_pbr(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "ldysword.bmp"
            | "axdagger.bmp"
            | "gldsword.bmp"
            | "shield.bmp"
            | "weapons2.bmp"
            | "monstr01.bmp"
            | "items22.bmp"
            | "frstprsn.bmp"
            | "weapons3.bmp"
            | "weapons4.bmp"
            | "weapons5.bmp"
            | "crossbow.bmp"
    )
}

/// Basic highlight response `(steel, warm_metal)` for a weapon texture when
/// `Metal Highlights` is on and `Plate Armour Scales` (PBR) is off.
pub(crate) fn weapon_metal_response(name: &str) -> Option<Vec2> {
    let v = match name.to_ascii_lowercase().as_str() {
        "ldysword.bmp" => Vec2::new(0.75, 0.0),
        "axdagger.bmp" => Vec2::new(0.55, 0.0),
        "gldsword.bmp" => Vec2::new(0.40, 0.65),
        "shield.bmp" => Vec2::new(0.45, 0.55),
        "weapons2.bmp" => Vec2::new(0.60, 0.25),
        "monstr01.bmp" => Vec2::new(0.55, 0.15),
        "items22.bmp" => Vec2::new(0.50, 0.20),
        "frstprsn.bmp" => Vec2::new(0.60, 0.20),
        "weapons3.bmp" => Vec2::new(0.60, 0.25),
        "weapons4.bmp" => Vec2::new(0.50, 0.45),
        "weapons5.bmp" => Vec2::new(0.65, 0.0),
        "crossbow.bmp" => Vec2::new(0.35, 0.15),
        _ => return None,
    };
    Some(v)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn rgb_stats(p: &[u8]) -> (f32, f32, f32, f32, f32) {
    let (r, g, b) = (f32::from(p[0]), f32::from(p[1]), f32::from(p[2]));
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    (r, g, b, hi, lo)
}

/// Neutral metallic steel weight (0..1). Rejects dark outlines and saturated wood/cloth/skin.
#[inline]
fn steel_weight(p: &[u8], lo_ratio: f32, hi_start: f32, hi_end: f32) -> f32 {
    let (_, _, _, hi, lo) = rgb_stats(p);
    let neutral = ((lo / hi.max(1.0) - lo_ratio) * 4.0).clamp(0.0, 1.0);
    neutral * smoothstep(hi_start, hi_end, hi)
}

/// Warm gold / brass metal weight (0..1). Rejects red cloth (`g/r < 0.50`) and dark brown wood.
#[inline]
fn gold_weight(p: &[u8], hi_start: f32, hi_end: f32) -> f32 {
    let (r, g, b, hi, _) = rgb_stats(p);
    let warm = smoothstep(18.0, 46.0, r - b);
    let yellow = smoothstep(0.50, 0.68, g / r.max(1.0));
    let bright = smoothstep(hi_start, hi_end, hi);
    warm * yellow * bright
}

/// Warm burnished bronze weight (0..1) — darker & slightly warmer than gold, still rejects red cloth.
#[inline]
fn bronze_weight(p: &[u8], hi_start: f32, hi_end: f32) -> f32 {
    let (r, g, b, hi, _) = rgb_stats(p);
    let warm = smoothstep(10.0, 32.0, r - b);
    let not_red = smoothstep(0.52, 0.68, g / r.max(1.0));
    let bright = smoothstep(hi_start, hi_end, hi);
    warm * not_red * bright
}

/// Cool icy-steel / frosted metal weight (0..1) for `weapons5.bmp` and blued steel.
#[inline]
fn cool_steel_weight(p: &[u8], hi_start: f32, hi_end: f32) -> f32 {
    let (r, g, b, hi, _) = rgb_stats(p);
    let cool = smoothstep(-10.0, 12.0, b - r) * smoothstep(0.45, 0.72, g / hi.max(1.0));
    cool * smoothstep(hi_start, hi_end, hi)
}

/// Warm brown leather weight (0..1) for dielectric leather armour/gloves/boots.
#[inline]
fn leather_weight(p: &[u8]) -> f32 {
    let (r, g, b, hi, _) = rgb_stats(p);
    let brown = smoothstep(6.0, 22.0, r - b)
        * smoothstep(0.38, 0.56, g / r.max(1.0))
        * (1.0 - smoothstep(0.84, 0.96, g / r.max(1.0)));
    let lit = smoothstep(34.0, 76.0, hi);
    brown * lit
}

/// Skin-tone rejector (1.0 = definitely skin, 0.0 = not skin) to keep Connor's face inside helmets matte.
#[inline]
fn is_skin_tone(p: &[u8]) -> bool {
    let (r, g, b, _, _) = rgb_stats(p);
    r > 105.0 && r - b > 36.0 && g > 60.0 && g < r * 0.84 && b < g * 0.85
}

/// Apply standard Sobel-like tangent-space normal slopes to pixels where `mask[i] > 0`
/// and `normal_written[i]` is false (so PlateMail's custom scale-lip normals stay untouched).
/// `step` spaces the Sobel tap so 2×/4× upscaled maps keep full relief steepness.
fn fill_sobel_normals(
    width: usize,
    height: usize,
    step: usize,
    height_field: &[f32],
    mask: &[f32],
    normal_written: &[bool],
    strength: &[f32],
    map: &mut [u8],
) {
    let step = step.max(1);
    for y in 0..height {
        let ym = y.saturating_sub(step);
        let yp = (y + step).min(height - 1);
        for x in 0..width {
            let i = y * width + x;
            if mask[i] <= 0.001 || normal_written[i] {
                continue;
            }
            let xm = x.saturating_sub(step);
            let xp = (x + step).min(width - 1);
            let h = |xx: usize, yy: usize| height_field[yy * width + xx];
            let dx = (h(xm, ym) + 2.0 * h(xm, y) + h(xm, yp))
                - (h(xp, ym) + 2.0 * h(xp, y) + h(xp, yp));
            let dy = (h(xm, ym) + 2.0 * h(x, ym) + h(xp, ym))
                - (h(xm, yp) + 2.0 * h(x, yp) + h(xp, yp));
            let s = strength[i] * mask[i];
            map[4 * i] = (128.0 + (dx * s).clamp(-48.0, 48.0)).round() as u8;
            map[4 * i + 1] = (128.0 + (dy * s).clamp(-48.0, 48.0)).round() as u8;
        }
    }
}

/// Helper to write a pixel into the PBR map if it has stronger coverage than what's already there.
#[inline]
fn write_pbr(
    i: usize,
    cov: f32,
    rough: f32,
    h_val: f32,
    relief_gain: f32,
    coverage: &mut [f32],
    height_field: &mut [f32],
    strength: &mut [f32],
    map: &mut [u8],
) {
    let cov = cov.clamp(0.0, 1.0);
    if cov <= coverage[i] {
        return;
    }
    coverage[i] = cov;
    height_field[i] = h_val;
    strength[i] = relief_gain;
    map[4 * i] = 128;
    map[4 * i + 1] = 128;
    map[4 * i + 2] = (255.0 * cov).round() as u8;
    map[4 * i + 3] = (255.0 * rough.clamp(0.18, 0.94)).round() as u8;
}

/// Generates a linear `Rgba8Unorm` PBR map for any Connor armour skin
/// (`con*.bmp` or `coniron.bmp`), composed from the `ConnerSkinList` bitmask.
/// Supports both stock 256×256 and upscaled (e.g. 512×512) body atlases.
///
/// Returns `None` for plain clothes (`con0.bmp`, `conude.bmp`) or skins with no armour bits.
/// For `PlateMail`-only (`con18.bmp`) at 256×256, reproduces the exact stock scale-relief map.
pub(crate) fn armor_pbr_pixels(
    name: &str,
    width: u32,
    height: u32,
    rgba: &[u8],
    skins: &kq8_data::characters::SkinList,
) -> Option<Vec<u8>> {
    let (w, h) = (width as usize, height as usize);
    if w < 256 || h < 256 || rgba.len() != w * h * 4 {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let bits = skins
        .entries
        .iter()
        .find(|(s, _)| s.eq_ignore_ascii_case(&lower))
        .map(|(_, b)| *b)
        .unwrap_or(0);
    let has = |item: &str| skins.bit_of(item).is_some_and(|bit| bits & bit != 0);

    let is_iron = lower == "coniron.bmp" || has("Strength");
    let leather_gloves = has("LeatherGloves");
    let leather_boots = has("LeatherBoots");
    let leather_armor = has("LeatherArmor");
    let chain_shirt = has("ChainMailShirt");
    let chain_gloves = has("ChainMailGloves");
    let plate_mail = has("PlateMail") || lower == "con18.bmp";
    let bronze_plate = has("BronzePlate");
    let chain_suit = has("ChainMailSuit");
    let full_armor = has("FullArmor");
    let helmet = has("Helmet");
    let temple_armor = has("TempleArmor") || lower == "con65.bmp";

    let any_gear = is_iron
        || leather_gloves
        || leather_boots
        || leather_armor
        || chain_shirt
        || chain_gloves
        || plate_mail
        || bronze_plate
        || chain_suit
        || full_armor
        || helmet
        || temple_armor;
    if !any_gear {
        return None;
    }

    let n = w * h;
    let mut map = vec![0u8; n * 4];
    let mut coverage = vec![0.0f32; n];
    let mut height_field = vec![0.0f32; n];
    let mut strength = vec![0.0f32; n];
    let mut normal_written = vec![false; n];

    // Precompute luminance for smooth Sobel height sampling.
    for (i, p) in rgba.chunks_exact(4).enumerate() {
        let (_, _, _, hi, _) = rgb_stats(p);
        height_field[i] = hi / 255.0;
    }

    // Map pixel coordinates to canonical 256×256 atlas coordinates.
    let to_256 = |i: usize| -> (usize, usize) {
        let x = i % w;
        let y = i / w;
        ((x * 256) / w, (y * 256) / h)
    };

    // Region predicates on the standard 256×256 Connor body atlas.
    let in_torso = |x: usize, y: usize| -> bool {
        let torso_x = (22..78).contains(&x) || (98..157).contains(&x) || (179..235).contains(&x);
        (36..130).contains(&y) && (y < 77 || torso_x) && !(93..102).contains(&y)
    };
    let in_gloves = |x: usize, y: usize| -> bool {
        let upper = (102..149).contains(&y)
            && ((0..24).contains(&x)
                || (80..120).contains(&x)
                || (156..180).contains(&x)
                || (232..256).contains(&x));
        let lower_strip = (218..256).contains(&y) && (96..121).contains(&x);
        upper || lower_strip
    };
    let in_boots = |x: usize, y: usize| -> bool {
        (184..256).contains(&y)
            && ((22..78).contains(&x) || (120..158).contains(&x) || (178..234).contains(&x))
    };
    let in_arms = |x: usize, y: usize| -> bool {
        let outer = (36..149).contains(&y)
            && ((0..24).contains(&x)
                || (78..120).contains(&x)
                || (155..181).contains(&x)
                || (232..256).contains(&x));
        let lower_strip = (160..256).contains(&y) && (96..121).contains(&x);
        outer || lower_strip
    };
    let in_legs = |x: usize, y: usize| -> bool {
        (129..210).contains(&y)
            && ((22..78).contains(&x) || (120..158).contains(&x) || (178..234).contains(&x))
    };
    let in_helmet = |x: usize, y: usize| -> bool {
        (0..39).contains(&y)
            && ((32..142).contains(&x) || (188..224).contains(&x))
    };
    let in_face_opening = |x: usize, y: usize| -> bool {
        (10..33).contains(&y) && (39..61).contains(&x)
    };

    let sobel_step = (w / 256).max(1);

    // 1. Strength / Iron Skin (`coniron.bmp`): chrome-iron limbs, head, gauntlets; matte cloth tabard.
    if is_iron {
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = to_256(i);
            // Exclude the white/gold cloth tabard & red cross on the front/back/side torso.
            let tabard = (36..130).contains(&y)
                && ((24..77).contains(&x) || (121..157).contains(&x) || (180..233).contains(&x));
            if tabard || in_boots(x, y) {
                continue;
            }
            let (_, _, _, hi, _) = rgb_stats(p);
            let w = steel_weight(p, 0.64, 44.0, 120.0);
            if w > 0.001 {
                let rough = 0.46 - 0.22 * ((hi - 44.0) / 180.0).clamp(0.0, 1.0);
                write_pbr(i, w, rough, hi / 255.0, 14.0, &mut coverage, &mut height_field, &mut strength, &mut map);
            }
        }
        fill_sobel_normals(w, h, sobel_step, &height_field, &coverage, &normal_written, &strength, &mut map);
        return Some(map);
    }

    // 2. Temple Armor (`con65.bmp`): gleaming royal silver-steel + ornate gold sun emblem & trim + helmet.
    if temple_armor {
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = to_256(i);
            if in_face_opening(x, y) && is_skin_tone(p) {
                continue;
            }
            let (_, _, _, hi, _) = rgb_stats(p);
            let s_w = steel_weight(p, 0.62, 46.0, 130.0);
            let g_w = gold_weight(p, 76.0, 150.0);
            if g_w >= s_w && g_w > 0.001 {
                let rough = 0.40 - 0.16 * ((hi - 76.0) / 160.0).clamp(0.0, 1.0);
                write_pbr(i, g_w, rough, hi / 255.0, 22.0, &mut coverage, &mut height_field, &mut strength, &mut map);
            } else if s_w > 0.001 {
                let rough = 0.44 - 0.22 * ((hi - 46.0) / 180.0).clamp(0.0, 1.0);
                write_pbr(i, s_w, rough, hi / 255.0, 16.0, &mut coverage, &mut height_field, &mut strength, &mut map);
            }
        }
        fill_sobel_normals(w, h, sobel_step, &height_field, &coverage, &normal_written, &strength, &mut map);
        return Some(map);
    }

    // 3. Full Armor (`con31.bmp`, `con64.bmp`): polished steel plate + dark chainmail joints.
    if full_armor {
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (_, y) = to_256(i);
            if y < 36 {
                continue;
            }
            let (_, _, _, hi, _) = rgb_stats(p);
            let s_w = steel_weight(p, 0.60, 44.0, 128.0);
            let g_w = gold_weight(p, 88.0, 155.0);
            if g_w > s_w && g_w > 0.001 {
                let rough = 0.42 - 0.14 * ((hi - 88.0) / 140.0).clamp(0.0, 1.0);
                write_pbr(i, g_w, rough, hi / 255.0, 16.0, &mut coverage, &mut height_field, &mut strength, &mut map);
            } else if s_w > 0.001 {
                let rough = 0.48 - 0.24 * ((hi - 44.0) / 180.0).clamp(0.0, 1.0);
                write_pbr(i, s_w, rough, hi / 255.0, 16.0, &mut coverage, &mut height_field, &mut strength, &mut map);
            }
        }
    }

    // 4. Chain Mail Suit (`con30.bmp`, `con63.bmp`): steel chainmail sleeves & legs + gold brooch; matte red surcoat.
    if chain_suit && !full_armor {
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = to_256(i);
            let (_, _, _, hi, _) = rgb_stats(p);
            // Gold sunburst brooch on front chest.
            if (40..60).contains(&x) && (44..66).contains(&y) {
                let g_w = gold_weight(p, 85.0, 155.0);
                if g_w > 0.001 {
                    let rough = 0.38 - 0.14 * ((hi - 85.0) / 150.0).clamp(0.0, 1.0);
                    write_pbr(i, g_w, rough, hi / 255.0, 24.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                    continue;
                }
            }
            let neck = (34..52).contains(&y) && ((30..70).contains(&x) || (186..226).contains(&x));
            if in_arms(x, y) || in_legs(x, y) || neck {
                let s_w = steel_weight(p, 0.58, 52.0, 134.0);
                if s_w > 0.001 {
                    let rough = 0.58 - 0.22 * ((hi - 52.0) / 160.0).clamp(0.0, 1.0);
                    write_pbr(i, s_w, rough, hi / 255.0, 22.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
        }
    }

    // 5. Plate Mail (`con18.bmp` and combinations): preserve the exact tuned scale-lip relief!
    if plate_mail && !full_armor {
        let mut exposure = vec![0.0f32; n];
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = to_256(i);
            if !in_torso(x, y) {
                continue;
            }
            let (_, _, _, hi, lo) = rgb_stats(p);
            let neutral = ((lo / hi.max(1.0) - 0.58) * 4.0).clamp(0.0, 1.0);
            let relief = ((hi - 22.0) / 160.0).clamp(0.0, 1.0);
            let t = ((hi - 60.0) / 84.0).clamp(0.0, 1.0);
            let mask = neutral * t * t * (3.0 - 2.0 * t);
            exposure[i] = mask;
            if mask > 0.0 {
                coverage[i] = mask;
                let roughness = 0.64 - 0.29 * relief;
                map[4 * i + 2] = (255.0 * mask).round() as u8;
                map[4 * i + 3] = (255.0 * roughness).round() as u8;
                normal_written[i] = true;
            }
        }
        let y_start = (36 * h) / 256;
        let y_end = ((130 * h) / 256).min(h - sobel_step);
        for py in y_start.max(sobel_step)..y_end {
            for px in 0..w {
                let i = py * w + px;
                let (x256, y256) = to_256(i);
                if !in_torso(x256, y256) {
                    continue;
                }
                let left = py * w + px.saturating_sub(sobel_step);
                let right = py * w + (px + sobel_step).min(w - 1);
                let dy_stride = sobel_step * w;
                let blur = |k: usize| (exposure[k - dy_stride] + 2.0 * exposure[k] + exposure[k + dy_stride]) * 0.25;
                let edge = (exposure[i] - exposure[i + dy_stride]).max(0.0);
                map[4 * i] = (128.0 + 20.0 * (blur(left) - blur(right))).round() as u8;
                map[4 * i + 1] = (128.0 - 16.0 * exposure[i] - 9.0 * edge).round() as u8;
                normal_written[i] = true;
            }
        }
    }

    // 6. Bronze Plate (`con24.bmp` and combinations): warm burnished bronze cuirass, pauldrons & pteruges.
    if bronze_plate && !full_armor {
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = to_256(i);
            if !in_torso(x, y) {
                continue;
            }
            let (_, _, _, hi, _) = rgb_stats(p);
            let b_w = bronze_weight(p, 48.0, 124.0);
            if b_w > 0.001 {
                let rough = 0.56 - 0.22 * ((hi - 48.0) / 160.0).clamp(0.0, 1.0);
                write_pbr(i, b_w, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
            }
        }
    }

    // 7. Chain Mail Shirt (`con8.bmp` and combinations): chainmail torso + smooth steel pauldrons.
    if chain_shirt && !plate_mail && !bronze_plate && !full_armor && !chain_suit {
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = to_256(i);
            let sleeve_patch = (160..192).contains(&y) && (96..121).contains(&x);
            if !in_torso(x, y) && !sleeve_patch {
                continue;
            }
            let (_, _, _, hi, _) = rgb_stats(p);
            let s_w = steel_weight(p, 0.58, 50.0, 134.0);
            if s_w > 0.001 {
                let pauldron = y < 70;
                let rough = if pauldron {
                    0.48 - 0.18 * ((hi - 50.0) / 160.0).clamp(0.0, 1.0)
                } else {
                    0.58 - 0.22 * ((hi - 50.0) / 160.0).clamp(0.0, 1.0)
                };
                let gain = if pauldron { 16.0 } else { 24.0 };
                write_pbr(i, s_w, rough, hi / 255.0, gain, &mut coverage, &mut height_field, &mut strength, &mut map);
            }
        }
    }

    // 8. Leather Armor (`con3.bmp` and combinations): sculpted dielectric brown leather + steel rivets.
    if leather_armor && !chain_shirt && !plate_mail && !bronze_plate && !full_armor && !chain_suit {
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = to_256(i);
            if !in_torso(x, y) {
                continue;
            }
            let (_, _, _, hi, _) = rgb_stats(p);
            let rivet = steel_weight(p, 0.65, 92.0, 155.0);
            if rivet > 0.15 {
                let rough = 0.36 - 0.10 * ((hi - 92.0) / 130.0).clamp(0.0, 1.0);
                write_pbr(i, rivet, rough, hi / 255.0, 22.0, &mut coverage, &mut height_field, &mut strength, &mut map);
            } else {
                let lw = leather_weight(p) * 0.72;
                if lw > 0.001 {
                    let rough = 0.88 - 0.08 * ((hi - 36.0) / 120.0).clamp(0.0, 1.0);
                    write_pbr(i, lw, rough, hi / 255.0, 22.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
        }
    }

    // 9. Chain Mail Gloves (`con12.bmp` and combinations): steel gauntlets on forearms/hands.
    if chain_gloves && !full_armor {
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = to_256(i);
            if !in_gloves(x, y) {
                continue;
            }
            let (_, _, _, hi, _) = rgb_stats(p);
            let s_w = steel_weight(p, 0.56, 48.0, 130.0);
            if s_w > 0.001 {
                let rough = 0.50 - 0.20 * ((hi - 48.0) / 160.0).clamp(0.0, 1.0);
                write_pbr(i, s_w, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
            }
        }
    }

    // 10. Leather Gloves (`con1.bmp` and combinations): dielectric dark leather gauntlets.
    if leather_gloves && !chain_gloves && !full_armor {
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = to_256(i);
            if !in_gloves(x, y) {
                continue;
            }
            let (_, _, _, hi, _) = rgb_stats(p);
            let lw = leather_weight(p) * 0.65;
            if lw > 0.001 {
                let rough = 0.88 - 0.07 * ((hi - 36.0) / 110.0).clamp(0.0, 1.0);
                write_pbr(i, lw, rough, hi / 255.0, 20.0, &mut coverage, &mut height_field, &mut strength, &mut map);
            }
        }
    }

    // 11. Leather Boots (`con2.bmp` and combinations): dielectric buckled brown leather boots.
    if leather_boots && !full_armor {
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = to_256(i);
            if !in_boots(x, y) {
                continue;
            }
            let (_, _, _, hi, _) = rgb_stats(p);
            let lw = leather_weight(p) * 0.62;
            if lw > 0.001 {
                let rough = 0.89 - 0.07 * ((hi - 36.0) / 110.0).clamp(0.0, 1.0);
                write_pbr(i, lw, rough, hi / 255.0, 20.0, &mut coverage, &mut height_field, &mut strength, &mut map);
            }
        }
    }

    // 12. Helmet (`con32..69`, `con64.bmp`): steel helmet & visor, excluding Connor's face.
    if helmet {
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = to_256(i);
            if !in_helmet(x, y) || (in_face_opening(x, y) && is_skin_tone(p)) {
                continue;
            }
            let (_, _, _, hi, _) = rgb_stats(p);
            let s_w = steel_weight(p, 0.60, 46.0, 128.0);
            if s_w > 0.001 {
                let rough = 0.46 - 0.20 * ((hi - 46.0) / 170.0).clamp(0.0, 1.0);
                write_pbr(i, s_w, rough, hi / 255.0, 16.0, &mut coverage, &mut height_field, &mut strength, &mut map);
            }
        }
    }

    fill_sobel_normals(w, h, sobel_step, &height_field, &coverage, &normal_written, &strength, &mut map);
    Some(map)
}

/// Generates a linear `Rgba8Unorm` PBR map for any of Connor's 12 weapon/shield textures.
/// Returns `None` for non-weapon or emissive-flame textures.
pub(crate) fn weapon_pbr_pixels(
    name: &str,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Option<Vec<u8>> {
    let lower = name.to_ascii_lowercase();
    if !is_weapon_pbr(&lower) {
        return None;
    }
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return None;
    }

    let n = w * h;
    let mut map = vec![0u8; n * 4];
    let mut coverage = vec![0.0f32; n];
    let mut height_field = vec![0.0f32; n];
    let mut strength = vec![0.0f32; n];
    let normal_written = vec![false; n];

    for (i, p) in rgba.chunks_exact(4).enumerate() {
        let (_, _, _, hi, _) = rgb_stats(p);
        height_field[i] = hi / 255.0;
    }

    for (i, p) in rgba.chunks_exact(4).enumerate() {
        let (x, y) = (i % w, i / w);
        let (_, _, _, hi, _) = rgb_stats(p);
        match lower.as_str() {
            "ldysword.bmp" => {
                // Polished silver-steel blade & crossguard + gold pommel/wrap accents.
                let s_w = steel_weight(p, 0.58, 46.0, 126.0);
                let g_w = gold_weight(p, 88.0, 155.0);
                if s_w >= g_w && s_w > 0.001 {
                    let rough = 0.38 - 0.16 * ((hi - 46.0) / 180.0).clamp(0.0, 1.0);
                    write_pbr(i, s_w, rough, hi / 255.0, 16.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                } else if g_w > 0.001 {
                    let rough = 0.42 - 0.16 * ((hi - 88.0) / 150.0).clamp(0.0, 1.0);
                    write_pbr(i, g_w, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
            "axdagger.bmp" => {
                // Left strip (x < w/6) is wooden axe handle: keep matte.
                if x * 6 < w {
                    continue;
                }
                let s_w = steel_weight(p, 0.56, 48.0, 128.0);
                let g_w = gold_weight(p, 92.0, 155.0);
                if g_w > s_w && g_w > 0.001 {
                    let rough = 0.40 - 0.14 * ((hi - 92.0) / 145.0).clamp(0.0, 1.0);
                    write_pbr(i, g_w, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                } else if s_w > 0.001 {
                    let rough = 0.46 - 0.18 * ((hi - 48.0) / 170.0).clamp(0.0, 1.0);
                    write_pbr(i, s_w, rough, hi / 255.0, 16.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
            "gldsword.bmp" => {
                // Left strip (x < w*3/16): mirror-polished silver blade.
                // Grip (x: 50%..66%, y: 39%..72%): leather-wrapped handle.
                let grip = x * 16 >= w * 8 && x * 16 < w * 11 && y * 16 >= h * 6 && y * 16 < h * 12;
                if grip {
                    let lw = leather_weight(p) * 0.55;
                    if lw > 0.001 {
                        write_pbr(i, lw, 0.84, hi / 255.0, 12.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                    }
                    continue;
                }
                let s_w = steel_weight(p, 0.60, 52.0, 134.0);
                let g_w = gold_weight(p, 82.0, 148.0);
                if g_w >= s_w && g_w > 0.001 {
                    let rough = 0.36 - 0.14 * ((hi - 82.0) / 160.0).clamp(0.0, 1.0);
                    write_pbr(i, g_w, rough, hi / 255.0, 22.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                } else if s_w > 0.001 {
                    let rough = 0.34 - 0.14 * ((hi - 52.0) / 180.0).clamp(0.0, 1.0);
                    write_pbr(i, s_w, rough, hi / 255.0, 14.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
            "shield.bmp" => {
                // Left half: polished steel face + bright raised gold sun crest, sunburst & rim.
                // Right half: rougher dark iron shield back.
                let front = x * 16 < w * 9;
                let s_w = steel_weight(p, 0.60, 42.0, 124.0);
                let g_w = if front {
                    gold_weight(p, 46.0, 108.0).max(bronze_weight(p, 44.0, 105.0) * 0.90)
                } else {
                    0.0
                };
                if g_w >= s_w && g_w > 0.001 {
                    let rough = 0.34 - 0.14 * ((hi - 44.0) / 160.0).clamp(0.0, 1.0);
                    write_pbr(i, g_w, rough, hi / 255.0, 24.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                } else if s_w > 0.001 {
                    let rough = if front {
                        0.42 - 0.18 * ((hi - 42.0) / 170.0).clamp(0.0, 1.0)
                    } else {
                        0.60 - 0.14 * ((hi - 42.0) / 140.0).clamp(0.0, 1.0)
                    };
                    write_pbr(i, s_w, rough, hi / 255.0, if front { 18.0 } else { 10.0 }, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
            "weapons2.bmp" => {
                // Skeleton King sword (steel blade + gold crossguard), Azriel's Hammer, axes.
                let s_w = steel_weight(p, 0.56, 44.0, 126.0);
                let g_w = gold_weight(p, 90.0, 155.0);
                if g_w > s_w && g_w > 0.001 {
                    let rough = 0.40 - 0.14 * ((hi - 90.0) / 150.0).clamp(0.0, 1.0);
                    write_pbr(i, g_w, rough, hi / 255.0, 20.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                } else if s_w > 0.001 {
                    let rough = 0.44 - 0.20 * ((hi - 44.0) / 170.0).clamp(0.0, 1.0);
                    write_pbr(i, s_w, rough, hi / 255.0, 20.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
            "monstr01.bmp" => {
                // Left strip (x < w*3/16) is bone club: keep matte.
                if x * 16 < w * 3 {
                    continue;
                }
                let s_w = steel_weight(p, 0.55, 52.0, 134.0);
                let g_w = gold_weight(p, 105.0, 165.0);
                if g_w > s_w && g_w > 0.001 {
                    let rough = 0.38 - 0.12 * ((hi - 105.0) / 135.0).clamp(0.0, 1.0);
                    write_pbr(i, g_w, rough, hi / 255.0, 16.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                } else if s_w > 0.001 {
                    let rough = 0.46 - 0.20 * ((hi - 52.0) / 170.0).clamp(0.0, 1.0);
                    write_pbr(i, s_w, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
            "items22.bmp" => {
                // SmallAx blade, steel plate, chainmail, gold/steel dagger, gauntlets.
                let s_w = steel_weight(p, 0.58, 48.0, 130.0);
                let g_w = gold_weight(p, 100.0, 165.0);
                if g_w > s_w && g_w > 0.001 {
                    let rough = 0.40 - 0.14 * ((hi - 100.0) / 140.0).clamp(0.0, 1.0);
                    write_pbr(i, g_w, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                } else if s_w > 0.001 {
                    let rough = 0.48 - 0.20 * ((hi - 48.0) / 170.0).clamp(0.0, 1.0);
                    write_pbr(i, s_w, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
            "frstprsn.bmp" => {
                // BattleAx, WarHammer, Pike (dark blued-steel spearhead), arrow tip, brass bow bands.
                let pike_head = x * 16 >= w * 2 && x * 16 < w * 6 && y * 16 >= h * 7;
                let s_w = steel_weight(p, 0.56, 50.0, 132.0);
                let blued = if pike_head { cool_steel_weight(p, 24.0, 72.0) } else { 0.0 };
                let g_w = gold_weight(p, 100.0, 165.0);
                let metal_w = s_w.max(blued);
                if g_w > metal_w && g_w > 0.001 {
                    let rough = 0.42 - 0.14 * ((hi - 100.0) / 140.0).clamp(0.0, 1.0);
                    write_pbr(i, g_w, rough, hi / 255.0, 16.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                } else if metal_w > 0.001 {
                    let rough = 0.44 - 0.20 * ((hi - 40.0) / 180.0).clamp(0.0, 1.0);
                    write_pbr(i, metal_w, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
            "weapons3.bmp" => {
                // LongSword blade & crossguard, steel/gold crossbow fittings; matte wood bow limbs.
                let s_w = steel_weight(p, 0.58, 52.0, 134.0);
                let g_w = gold_weight(p, 102.0, 165.0);
                if g_w > s_w && g_w > 0.001 {
                    let rough = 0.40 - 0.14 * ((hi - 102.0) / 140.0).clamp(0.0, 1.0);
                    write_pbr(i, g_w, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                } else if s_w > 0.001 {
                    let rough = 0.42 - 0.20 * ((hi - 52.0) / 180.0).clamp(0.0, 1.0);
                    write_pbr(i, s_w, rough, hi / 255.0, 16.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
            "weapons4.bmp" => {
                // Top half: brass/gold CrossBow fittings. Bottom half: polished steel CpndCrossBow fittings.
                let top_half = y * 2 < h;
                if top_half {
                    let g_w = gold_weight(p, 88.0, 150.0);
                    let s_w = steel_weight(p, 0.62, 56.0, 136.0);
                    let w_val = g_w.max(s_w);
                    if w_val > 0.001 {
                        let rough = 0.44 - 0.16 * ((hi - 80.0) / 150.0).clamp(0.0, 1.0);
                        write_pbr(i, w_val, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                    }
                } else {
                    let s_w = steel_weight(p, 0.58, 50.0, 130.0);
                    if s_w > 0.001 {
                        let rough = 0.42 - 0.18 * ((hi - 50.0) / 170.0).clamp(0.0, 1.0);
                        write_pbr(i, s_w, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                    }
                }
            }
            "weapons5.bmp" => {
                // Top region (y < 42%): stone/lava ground swatches, skip.
                // Bottom region: frosted icy-blue steel IceCrossBow & cyan ice bow limb.
                if y * 100 < h * 42 {
                    continue;
                }
                let ice_w = cool_steel_weight(p, 50.0, 128.0);
                let s_w = steel_weight(p, 0.58, 52.0, 130.0);
                let w_val = ice_w.max(s_w);
                if w_val > 0.001 {
                    let rough = 0.40 - 0.20 * ((hi - 50.0) / 180.0).clamp(0.0, 1.0);
                    write_pbr(i, w_val, rough, hi / 255.0, 18.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
            "crossbow.bmp" => {
                // Mostly dark wood stock & prod; pick out steel bolt tip, trigger & rivets + brass bolt bands.
                let s_w = steel_weight(p, 0.60, 56.0, 134.0);
                let bolt_band = y * 16 >= h * 9 && y * 16 < h * 12;
                let g_w = if bolt_band { gold_weight(p, 115.0, 175.0) } else { 0.0 };
                if g_w > s_w && g_w > 0.001 {
                    let rough = 0.42 - 0.12 * ((hi - 115.0) / 120.0).clamp(0.0, 1.0);
                    write_pbr(i, g_w, rough, hi / 255.0, 14.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                } else if s_w > 0.001 {
                    let rough = 0.46 - 0.18 * ((hi - 56.0) / 160.0).clamp(0.0, 1.0);
                    write_pbr(i, s_w, rough, hi / 255.0, 16.0, &mut coverage, &mut height_field, &mut strength, &mut map);
                }
            }
            _ => {}
        }
    }

    let stock_w = if matches!(lower.as_str(), "ldysword.bmp" | "axdagger.bmp") { 64 } else { 128 };
    let sobel_step = (w / stock_w).max(1);
    fill_sobel_normals(w, h, sobel_step, &height_field, &coverage, &normal_written, &strength, &mut map);
    Some(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_skins() -> kq8_data::characters::SkinList {
        kq8_data::characters::SkinList {
            items: [
                "LeatherGloves",
                "LeatherBoots",
                "LeatherArmor",
                "ChainMailShirt",
                "ChainMailGloves",
                "PlateMail",
                "BronzePlate",
                "ChainMailSuit",
                "FullArmor",
                "Helmet",
                "TempleArmor",
                "Strength",
                "BirthdaySuit",
            ]
            .map(|s| format!("INVITEM_{s}"))
            .to_vec(),
            entries: vec![
                ("con0.bmp".into(), 0),
                ("con1.bmp".into(), 1),
                ("con3.bmp".into(), 4),
                ("con18.bmp".into(), 32),
                ("con24.bmp".into(), 64),
                ("con31.bmp".into(), 256),
                ("con65.bmp".into(), 1024),
                ("coniron.bmp".into(), 2048),
            ],
        }
    }

    #[test]
    fn plain_clothes_and_flame_weapons_return_none() {
        let skins = test_skins();
        let blank = vec![128u8; 256 * 256 * 4];
        assert!(armor_pbr_pixels("con0.bmp", 256, 256, &blank, &skins).is_none());
        assert!(armor_pbr_pixels("conude.bmp", 256, 256, &blank, &skins).is_none());
        assert!(weapon_pbr_pixels("fireswrd.bmp", 64, 128, &vec![200u8; 64 * 128 * 4]).is_none());
        assert!(weapon_pbr_pixels("f_arrow.bmp", 32, 64, &vec![200u8; 32 * 64 * 4]).is_none());
        assert!(weapon_pbr_pixels("unknown.bmp", 64, 64, &vec![200u8; 64 * 64 * 4]).is_none());
    }

    #[test]
    fn leather_uses_dielectric_roughness_and_steel_uses_metal_roughness() {
        let skins = test_skins();
        // Warm brown leather pixel across torso.
        let mut leather_rgba = vec![0u8; 256 * 256 * 4];
        for p in leather_rgba.chunks_exact_mut(4) {
            p.copy_from_slice(&[110, 62, 34, 255]);
        }
        let lmap = armor_pbr_pixels("con3.bmp", 256, 256, &leather_rgba, &skins).unwrap();
        let i = 60 * 256 + 50;
        assert!(lmap[4 * i + 2] > 50, "leather torso should have coverage");
        assert!(lmap[4 * i + 3] >= 199, "leather roughness must be dielectric (>=0.78), got {}", lmap[4 * i + 3]);

        // Neutral silver-steel pixel across torso on FullArmor, tested at 2× (512×512).
        let mut steel_rgba = vec![0u8; 512 * 512 * 4];
        for p in steel_rgba.chunks_exact_mut(4) {
            p.copy_from_slice(&[165, 165, 170, 255]);
        }
        let smap = armor_pbr_pixels("con31.bmp", 512, 512, &steel_rgba, &skins).unwrap();
        let i2 = 120 * 512 + 100;
        assert!(smap[4 * i2 + 2] > 200, "full armor steel should have high coverage at 512x512");
        assert!(smap[4 * i2 + 3] <= 150, "steel roughness must be metallic (<=0.59), got {}", smap[4 * i2 + 3]);
    }

    #[test]
    fn upscale_2x_doubles_dimensions_and_avoids_ringing() {
        // 8×8 high-contrast diagonal step (black 10 vs bright steel 220).
        let mut src = vec![0u8; 8 * 8 * 4];
        for y in 0..8 {
            for x in 0..8 {
                let v = if x + y >= 7 { 220u8 } else { 10u8 };
                let i = (y * 8 + x) * 4;
                src[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let (ow, oh, dst) = upscale_2x(8, 8, &src);
        assert_eq!((ow, oh), (16, 16));
        assert_eq!(dst.len(), 16 * 16 * 4);
        for p in dst.chunks_exact(4) {
            assert!(p[0] >= 10 && p[0] <= 220, "ringing out of [10,220]: {}", p[0]);
            assert_eq!(p[3], 255);
        }
        let (ow4, oh4, dst4) = upscale_4x(8, 8, &src);
        assert_eq!((ow4, oh4), (32, 32));
        assert_eq!(dst4.len(), 32 * 32 * 4);
        for p in dst4.chunks_exact(4) {
            assert!(p[0] >= 10 && p[0] <= 220, "4x ringing out of [10,220]: {}", p[0]);
            assert_eq!(p[3], 255);
        }
    }
}
