//! `kq8 vol-verify`: proves the VOL reader works on the real game data.
//!
//! For every `data/<World>/<volume>.vol` it opens the archive and
//! decompresses every entry in memory, verifying sizes and decompression
//! without touching the game folder.

use std::process::ExitCode;
use std::time::Instant;

use kq8_data::game_dir::{VOLUMES, WORLDS};
use kq8_data::{GameDir, VolArchive};

use crate::log::Log;

#[derive(Default)]
struct Totals {
    archives: usize,
    archives_failed: usize,
    archive_bytes: usize,
    entries: usize,
    unpacked_bytes: usize,
    decompress_errors: usize,
    // compressed bytes read != space the entry occupies
    size_slack: usize,
}

pub fn run(game: &GameDir) -> ExitCode {
    let mut log = match Log::create("vol-verify") {
        Ok(l) => l,
        Err(e) => {
            eprintln!("error: cannot create log file: {e}");
            return ExitCode::FAILURE;
        }
    };
    let started = Instant::now();
    log.summary(format!("vol-verify: game folder {}", game.root().display()));
    log.summary(format!("log file: {}", log.path().display()));

    let mut t = Totals::default();
    for world in WORLDS {
        for volume in VOLUMES {
            verify_archive(game, world, volume, &mut log, &mut t);
        }
    }

    log.summary("");
    log.summary(format!(
        "TOTAL archives={} (failed={}) archive_bytes={} entries={} unpacked_bytes={} decompress_errors={} size_slack={} time_ms={}",
        t.archives,
        t.archives_failed,
        t.archive_bytes,
        t.entries,
        t.unpacked_bytes,
        t.decompress_errors,
        t.size_slack,
        started.elapsed().as_millis()
    ));

    let ok = t.archives_failed == 0
        && t.decompress_errors == 0
        && t.archives == WORLDS.len() * VOLUMES.len()
        && t.entries > 0;
    log.summary(if ok { "RESULT: PASS" } else { "RESULT: FAIL" });
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn verify_archive(game: &GameDir, world: &str, volume: &str, log: &mut Log, t: &mut Totals) {
    let label = format!("{world}/{volume}.vol");
    let Some(path) = game.volume_path(world, volume) else {
        log.summary(format!("{label}: MISSING archive"));
        t.archives_failed += 1;
        return;
    };
    let started = Instant::now();
    let vol = match VolArchive::open(&path) {
        Ok(v) => v,
        Err(e) => {
            log.summary(format!("{label}: FAILED to read: {e}"));
            t.archives_failed += 1;
            return;
        }
    };
    t.archives += 1;
    t.archive_bytes += vol.len();

    let (mut errors, mut slack) = (0, 0);
    let mut unpacked_bytes = 0;
    for entry in vol.entries() {
        let unpacked = match vol.unpack(entry) {
            Ok(u) => u,
            Err(e) => {
                log.detail(format!("  ERROR {e}"));
                errors += 1;
                continue;
            }
        };
        unpacked_bytes += unpacked.data.len();
        if unpacked.compressed_used != entry.compressed_size() {
            slack += 1;
            log.detail(format!(
                "  SLACK {} used={} stored={}",
                entry.name,
                unpacked.compressed_used,
                entry.compressed_size()
            ));
        }
    }

    log.summary(format!(
        "{label}: bytes={} entries={} unpacked_bytes={} errors={} slack={} time_ms={}",
        vol.len(),
        vol.entries().len(),
        unpacked_bytes,
        errors,
        slack,
        started.elapsed().as_millis()
    ));

    t.entries += vol.entries().len();
    t.unpacked_bytes += unpacked_bytes;
    t.decompress_errors += errors;
    t.size_slack += slack;
}
