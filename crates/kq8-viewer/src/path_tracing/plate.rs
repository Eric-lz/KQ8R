//! Live plate-only settings. Independent of inventory and saved games.
use bevy::prelude::*;
use std::io::Write;

const TEMPLATE: &str = "# Daventry plate armour - edit the numbers and save while playing.
# All four lines are required. Use whole percentages without a % sign.
# Shine 0-200. 100 is the previous strength. Higher gives brighter reflections.
shine=200
# Roughness 50-150. Lower gives sharper glints. Higher gives a softer finish.
roughness=50
# Relief 0-200. Higher makes the scales tilt more. Zero leaves them flat.
relief=100
# Paint 0-100. Higher keeps more original shading on exposed steel.
paint=10
";

#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlateTuning(pub Vec4);

pub(crate) fn default_tuning() -> Vec4 {
    Vec4::new(2., 0.5, 1., 0.1)
}

fn parse(text: &str) -> Option<PlateTuning> {
    let mut values = [None; 4];
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.split('#').next()?.trim();
        if line.is_empty() {
            continue;
        }
        let (key, number) = line.split_once('=')?;
        let (slot, range) = match key.trim() {
            "shine" => (0, 0..=200),
            "roughness" => (1, 50..=150),
            "relief" => (2, 0..=200),
            "paint" => (3, 0..=100),
            _ => return None,
        };
        let value = number.trim().parse::<u16>().ok()?;
        if !range.contains(&value) || values[slot].is_some() {
            return None;
        }
        values[slot] = Some(f32::from(value) / 100.);
    }
    Some(PlateTuning(Vec4::new(
        values[0]?, values[1]?, values[2]?, values[3]?,
    )))
}

pub(super) fn add(app: &mut App) {
    let path = crate::paths::config_file("plate.cfg");
    // Never overwrite an existing tuning file, including one mid-edit.
    if std::fs::create_dir_all(crate::paths::config_dir()).is_ok() {
        if let Ok(mut file) = std::fs::File::create_new(&path) {
            if let Err(error) = file.write_all(TEMPLATE.as_bytes()) {
                warn!("Could not write {} ({error})", path.display());
            }
        }
    }
    app.insert_resource(parse(TEMPLATE).unwrap())
        .add_systems(Update, reload);
}

fn reload(
    time: Res<Time<Real>>,
    mut next: Local<f64>,
    mut last: Local<Option<String>>,
    mut tuning: ResMut<PlateTuning>,
    shared: Res<crate::Shared>,
) {
    if time.elapsed_secs_f64() < *next {
        return;
    }
    *next = time.elapsed_secs_f64() + 0.5;
    let path = crate::paths::config_file("plate.cfg");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    if last.as_ref() == Some(&text) {
        return;
    }
    let message = if let Some(new) = parse(&text) {
        tuning.set_if_neq(new);
        let [shine, roughness, relief, paint] = new.0.to_array();
        format!("shine={shine} roughness={roughness} relief={relief} paint={paint}")
    } else {
        "invalid or incomplete settings, keeping last valid values".into()
    };
    shared
        .log
        .lock()
        .unwrap()
        .summary(format!("PT: {} {message}", path.display()));
    *last = Some(text);
}

#[test]
fn plate_settings() {
    assert_eq!(
        parse(TEMPLATE),
        Some(PlateTuning(Vec4::new(2., 0.5, 1., 0.1)))
    );
    let edited = TEMPLATE.replace("shine=200", "shine = 100 # previous");
    assert_eq!(parse(&edited).unwrap().0.x, 1.);
    for invalid in [
        "",
        "shine=201",
        "shine=-1",
        "shine=NaN",
        "shine=88\nshine=99",
    ] {
        assert!(parse(&TEMPLATE.replace("shine=200", invalid)).is_none());
    }
}
