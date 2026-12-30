//! Asks Windows for a fullscreen mode before winit does (M8, ours).
//!
//! A monitor can list a mode that its driver then refuses. winit 0.30.13
//! asserts that the change succeeds, so a refusal would end the game. Once a
//! mode is accepted here, winit's own call only repeats it.
use bevy::window::VideoMode;

/// The first mode Windows accepts, and why it refused the ones before it.
pub(crate) fn first_accepted(
    candidates: &[VideoMode],
    mut attempt: impl FnMut(&VideoMode) -> Result<(), String>,
) -> (Option<VideoMode>, Vec<String>) {
    let mut refusals = Vec::new();
    for mode in candidates {
        match attempt(mode) {
            Ok(()) => return (Some(*mode), refusals),
            Err(error) => refusals.push(format!("{}x{} at {} Hz, {} bit: {error}",
                mode.physical_size.x, mode.physical_size.y,
                mode.refresh_rate_millihertz / 1000, mode.bit_depth)),
        }
    }
    (None, refusals)
}

#[cfg(not(windows))]
pub(crate) fn change(_monitor: &str, _mode: &VideoMode) -> Result<(), String> { Ok(()) }

/// `monitor` is the Windows device name, which Bevy keeps as the monitor's
/// name. The change is temporary: Windows undoes it when the game ends.
#[cfg(windows)]
pub(crate) fn change(monitor: &str, mode: &VideoMode) -> Result<(), String> {
    use windows_sys::Win32::Graphics::Gdi::{
        ChangeDisplaySettingsExW, EnumDisplaySettingsExW, CDS_FULLSCREEN, DEVMODEW,
        DISP_CHANGE_SUCCESSFUL,
    };
    let device: Vec<u16> = monitor.encode_utf16().chain([0]).collect();
    // The first listed match, which is also the one winit keeps.
    for index in 0.. {
        // SAFETY: DEVMODEW is plain data for which all zeros is valid.
        let mut listed: DEVMODEW = unsafe { std::mem::zeroed() };
        listed.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        // SAFETY: the name ends in a zero and dmSize gives the buffer's size.
        if unsafe { EnumDisplaySettingsExW(device.as_ptr(), index, &mut listed, 0) } == 0 { break; }
        if [listed.dmPelsWidth, listed.dmPelsHeight] != mode.physical_size.to_array()
            || listed.dmBitsPerPel != u32::from(mode.bit_depth)
            || listed.dmDisplayFrequency * 1000 != mode.refresh_rate_millihertz { continue; }
        // SAFETY: as above, with a mode Windows filled in; no window or
        // extra parameter is passed.
        let result = unsafe { ChangeDisplaySettingsExW(device.as_ptr(), &listed,
            std::ptr::null_mut(), CDS_FULLSCREEN, std::ptr::null()) };
        return if result == DISP_CHANGE_SUCCESSFUL { Ok(()) }
            else { Err(format!("Windows refused it (code {result})")) };
    }
    Err(format!("{monitor} no longer lists it"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_the_monitor_does_not_list_is_refused_not_a_crash() {
        let mode = VideoMode { physical_size: bevy::math::UVec2::new(12_345, 6_789),
            bit_depth: 32, refresh_rate_millihertz: 60_000 };
        assert_eq!(first_accepted(&[mode], |mode| change("no such monitor", mode)).0,
            if cfg!(windows) { None } else { Some(mode) });
    }

    #[test]
    fn lower_refresh_is_tried_after_driver_refusal() {
        let mut mode = VideoMode { physical_size: bevy::math::UVec2::new(1600, 1200),
            bit_depth: 32, refresh_rate_millihertz: 100_000 };
        let fast = mode;
        mode.refresh_rate_millihertz = 60_000;
        let modes = [fast, mode];
        let (accepted, errors) = first_accepted(&modes, |v| {
            if *v == fast { Err("unsupported".into()) } else { Ok(()) }
        });
        assert_eq!(accepted, Some(mode));
        assert_eq!(errors.len(), 1);
        assert_eq!(first_accepted(&modes, |_| Err("unsupported".into())).0, None);
    }
}
