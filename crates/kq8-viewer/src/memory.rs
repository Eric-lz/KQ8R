//! How much memory the program uses, for the logs (M6 6e-2: a world
//! change must not leave the old world behind). Reported on Windows via
//! `K32GetProcessMemoryInfo` and on Linux via `/proc/self/status`;
//! elsewhere the line says it is not known.
//!
//! The allocator is `mimalloc` (chosen by the user 2026-10-22: with the
//! Windows one, reading a world slowed with every world change, Daventry
//! 3.5 s fresh, 14.6 s after a tour of all worlds; with `mimalloc`
//! 3.1-3.7 s throughout). Its purge delay is 0: memory it no longer uses
//! goes back to the system at once instead of after 1 s (the tour's end
//! in Daventry: 3.0 GB working set, 5.1 GB private, against 3.5 and 5.4).

/// `mi_option_purge_delay` in `mimalloc.h` (v3; the Rust bindings don't
/// name it).
const PURGE_DELAY: libmimalloc_sys::mi_option_t = 15;
/// `mi_option_purge_decommits` (1, its default: give the pages back, not
/// only mark them unused).
const PURGE_DECOMMITS: libmimalloc_sys::mi_option_t = 5;

/// Sets the allocator's options; first thing in `main`. A
/// `MIMALLOC_PURGE_DELAY` set outside wins (mimalloc reads it itself), to
/// compare without rebuilding.
pub fn set_allocator() {
    if std::env::var_os("MIMALLOC_PURGE_DELAY").is_some() {
        return;
    }
    // SAFETY: plain setters of mimalloc's global options.
    unsafe { libmimalloc_sys::mi_option_set(PURGE_DELAY, 0) };
}

/// "allocator: mimalloc 3.3.2, purge delay 0 ms, purge decommits 1".
pub fn allocator_line() -> String {
    // SAFETY: plain getters of mimalloc's version and global options.
    let (v, delay, decommits) = unsafe {
        (libmimalloc_sys::mi_version(), libmimalloc_sys::mi_option_get(PURGE_DELAY), libmimalloc_sys::mi_option_get(PURGE_DECOMMITS))
    };
    format!("allocator: mimalloc {}.{}.{}, purge delay {delay} ms, purge decommits {decommits}", v / 10000, v / 100 % 100, v % 100)
}

/// "memory: working set N MB, private N MB" (or "not known").
pub fn line() -> String {
    match usage() {
        Some((working, private)) => format!("memory: working set {} MB, private {} MB", working / (1 << 20), private / (1 << 20)),
        None => "memory: not known".to_string(),
    }
}

/// (working set, private bytes) of this process.
#[cfg(windows)]
fn usage() -> Option<(usize, usize)> {
    // `PROCESS_MEMORY_COUNTERS` (psapi.h), filled by Windows.
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
    // SAFETY: `c` is a correctly sized, writable `PROCESS_MEMORY_COUNTERS`
    // and `cb` says its size; the pseudo-handle of the current process
    // needs no closing.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (ok != 0).then_some((c.working_set_size, c.pagefile_usage))
}

/// Parses Linux `/proc/self/status` into `(working_set_bytes, private_bytes)`
/// using `VmRSS` and `RssAnon` (falling back to `VmData`, then `VmRSS`).
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn parse_proc_status(text: &str) -> Option<(usize, usize)> {
    let mut rss = None;
    let mut rss_anon = None;
    let mut vm_data = None;
    for line in text.lines() {
        let parse_kb = |rest: &str| {
            rest.split_whitespace()
                .next()
                .and_then(|n| n.parse::<usize>().ok())
                .and_then(|kb| kb.checked_mul(1024))
        };
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("RssAnon:") {
            rss_anon = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("VmData:") {
            vm_data = parse_kb(rest);
        }
    }
    let rss = rss?;
    Some((rss, rss_anon.or(vm_data).unwrap_or(rss)))
}

#[cfg(target_os = "linux")]
fn usage() -> Option<(usize, usize)> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    parse_proc_status(&text)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn usage() -> Option<(usize, usize)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_proc_status_reads_rss_and_rss_anon() {
        let sample = "\
Name:\tkq8r
VmRSS:\t  772096 kB
RssAnon:\t  512000 kB
VmData:\t 1048576 kB
";
        assert_eq!(
            parse_proc_status(sample),
            Some((772_096 * 1024, 512_000 * 1024))
        );
    }

    #[test]
    fn parse_proc_status_falls_back_to_vm_data_then_rss() {
        let with_vm_data = "VmRSS:\t1000 kB\nVmData:\t2000 kB\n";
        assert_eq!(parse_proc_status(with_vm_data), Some((1000 * 1024, 2000 * 1024)));

        let rss_only = "VmRSS:\t1500 kB\n";
        assert_eq!(parse_proc_status(rss_only), Some((1500 * 1024, 1500 * 1024)));
    }

    #[test]
    fn parse_proc_status_missing_rss_returns_none() {
        let missing = "Name:\tkq8r\nRssAnon:\t512 kB\n";
        assert_eq!(parse_proc_status(missing), None);
    }

    #[cfg(windows)]
    #[test]
    fn line_formats_windows_memory_usage() {
        let s = line();
        assert!(s.starts_with("memory: working set ") && s.contains(" MB, private ") && s.ends_with(" MB"), "got: {s}");
    }
}
