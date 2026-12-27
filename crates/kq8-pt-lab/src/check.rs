//! Fixed-exposure previews and numerical checks on raw (linear) pixels.
use crate::gpu::{Pixel, HEIGHT, WIDTH};
use crate::Result;
use std::{fs, io::BufWriter, path::Path};

type Rgb = [f64; 3];

fn region(image: &[Pixel], tag: f32) -> Result<(usize, Rgb)> {
    let mut count = 0;
    let mut sum = [0.; 3];
    for pixel in image {
        if pixel.iter().any(|c| !c.is_finite() || *c < 0.) {
            return Err("invalid radiance or region tag".into());
        }
        if pixel[3] == tag {
            count += 1;
            for i in 0..3 {
                sum[i] += f64::from(pixel[i]);
            }
        }
    }
    if count < 100 {
        return Err(format!("too few hits for region {tag}: {count}").into());
    }
    Ok((count, sum.map(|c| c / count as f64)))
}

pub fn compare(direct: &[Pixel], bounce: &[Pixel], control: &[Pixel]) -> Result<String> {
    let (n, shadow) = region(direct, 1.)?;
    let (_, lit) = region(direct, 2.)?;
    let (_, red) = region(bounce, 1.)?;
    let (_, absent) = region(control, 1.)?;
    // The test patch is specified in world coordinates, independent of brightness.
    for other in [bounce, control] {
        if other.len() != direct.len()
            || direct
                .iter()
                .zip(other)
                .any(|(a, b)| (a[3] == 1.) != (b[3] == 1.))
        {
            return Err("measured floor region moved between passes".into());
        }
    }
    let summary = format!("floor_hits={n} direct_lit={lit:.5?} direct_shadow={shadow:.5?} bounce={red:.5?} no_wall={absent:.5?}");
    if shadow.iter().any(|&c| c > 0.0001) || lit.iter().any(|&c| c < 0.05) {
        return Err(format!("direct shadow check failed: {summary}").into());
    }
    if red[0] < 0.02 || red[0] < 1.5 * red[1].max(red[2]) || red[0] < 1.5 * absent[0] {
        return Err(format!("red wall contribution missing: {summary}").into());
    }
    Ok(summary)
}

pub fn red_error(samples: &[Pixel], bounce: &[Pixel]) -> Result<f64> {
    let (n, _) = region(samples, 1.)?;
    if samples.len() != bounce.len() || samples.iter().zip(bounce).any(|(a, b)| a[3] != b[3]) {
        return Err("sample coverage differs from reference".into());
    }
    let squared: f64 = samples
        .iter()
        .zip(bounce)
        .filter(|(p, _)| p[3] == 1.)
        .map(|(p, q)| f64::from(p[0] - q[0]).powi(2))
        .sum();
    Ok((squared / n as f64).sqrt())
}

fn display(light: f32) -> u8 {
    // One exposure for every image. Convert linear values to sRGB for display.
    let x = light.clamp(0., 1.);
    let encoded = if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    };
    (255. * encoded).round() as u8
}

pub fn preview(dir: &Path, name: &str, image: &[Pixel]) -> Result<()> {
    let file = fs::File::create(dir.join(format!("{name}.png")))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), WIDTH, HEIGHT);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    let bytes: Vec<_> = image
        .iter()
        .flat_map(|p| [display(p[0]), display(p[1]), display(p[2])])
        .collect();
    writer.write_image_data(&bytes)?;
    writer.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn images() -> (Vec<Pixel>, Vec<Pixel>, Vec<Pixel>) {
        let mut direct = vec![[0., 0., 0., 1.]; 100];
        direct.extend([[0.3, 0.3, 0.3, 2.]; 100]);
        let mut bounce = direct.clone();
        bounce[..100].fill([0.1, 0.035, 0.03, 1.]);
        let mut control = direct.clone();
        control[..100].fill([0.025, 0.025, 0.025, 1.]);
        (direct, bounce, control)
    }

    #[test]
    fn red_gain_requires_the_wall_and_a_real_shadow() {
        let (mut direct, bounce, control) = images();
        assert!(compare(&direct, &bounce, &control).is_ok());
        assert!(compare(&direct, &bounce, &bounce).is_err());
        assert!(compare(&direct, &control, &control).is_err());
        direct[0][0] = 0.5;
        assert!(compare(&direct, &bounce, &control).is_err());
    }
    #[test]
    fn reject_nan_or_changed_region() {
        let (direct, bounce, mut control) = images();
        control.swap(1, 101);
        assert!(compare(&direct, &bounce, &control).is_err());
        let mut one = bounce.clone();
        one[3][1] = f32::NAN;
        assert!(red_error(&one, &bounce).is_err());
        assert_eq!(red_error(&bounce, &bounce).unwrap(), 0.);
        assert!(red_error(&direct, &bounce).unwrap() > 0.09);
    }
    #[test]
    fn display_uses_fixed_exposure() {
        assert_eq!([0., 0.5, 1., 2.].map(display), [0, 188, 255, 255]);
    }
}
