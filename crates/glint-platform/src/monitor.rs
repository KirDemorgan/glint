use std::mem::size_of;

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW,
    HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::{BOOL, PCWSTR};

use crate::display_config::{OutputInfo, query_outputs, wide_to_string};
use crate::{PlatformError, Rect, Result, Win32Context};

const MONITORINFOF_PRIMARY: u32 = 1;
const BASE_DPI: f32 = 96.0;

/// Opaque monitor handle, valid until the display configuration changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MonitorId(pub isize);

impl MonitorId {
    #[must_use]
    pub fn hmonitor(self) -> HMONITOR {
        HMONITOR(self.0 as *mut _)
    }
}

/// A display attached to the desktop, as it is configured right now.
#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub id: MonitorId,
    /// GDI device name, for example `\\.\DISPLAY1`.
    pub device_name: String,
    /// Bounds in physical pixels of virtual-desktop space.
    pub bounds: Rect,
    /// Bounds minus the taskbar and docked app bars.
    pub work_area: Rect,
    pub dpi: u32,
    pub refresh_hz: f64,
    pub hdr_enabled: bool,
    pub is_primary: bool,
}

impl Monitor {
    /// Ratio of physical pixels to device-independent pixels.
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.dpi as f32 / BASE_DPI
    }

    /// Duration of one refresh interval, used to pace animations on this monitor.
    #[must_use]
    pub fn frame_interval(&self) -> std::time::Duration {
        let hz = if self.refresh_hz > 0.0 {
            self.refresh_hz
        } else {
            60.0
        };
        std::time::Duration::from_secs_f64(1.0 / hz)
    }
}

/// Lists every monitor with its current geometry, scale, refresh rate and HDR state.
///
/// The result reflects the configuration at call time; re-run it after `WM_DISPLAYCHANGE`
/// or `WM_DPICHANGED`.
pub fn enumerate_monitors() -> Result<Vec<Monitor>> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback only runs during this call and receives a pointer to `handles`.
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM(&raw mut handles as isize),
        )
    };
    ok.ok().context("EnumDisplayMonitors")?;

    let outputs = query_outputs();
    let monitors = handles
        .into_iter()
        .map(|handle| describe_monitor(handle, &outputs))
        .collect::<Result<Vec<_>>>()?;

    if monitors.is_empty() {
        return Err(PlatformError::NoMonitors);
    }
    Ok(monitors)
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the `&mut Vec<HMONITOR>` passed by `enumerate_monitors`.
    let handles = unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) };
    handles.push(monitor);
    true.into()
}

fn describe_monitor(
    handle: HMONITOR,
    outputs: &std::collections::HashMap<String, OutputInfo>,
) -> Result<Monitor> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: cbSize marks the extended struct, which GetMonitorInfoW fills in place.
    unsafe { GetMonitorInfoW(handle, (&raw mut info).cast::<MONITORINFO>()) }
        .ok()
        .context("GetMonitorInfoW")?;

    let mut dpi_x = 0;
    let mut dpi_y = 0;
    // SAFETY: both out-pointers reference live locals.
    unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) }
        .context("GetDpiForMonitor")?;

    let device_name = wide_to_string(&info.szDevice);
    let output = outputs.get(&device_name).copied();
    let refresh_hz = output
        .map(|output| output.refresh_hz)
        .filter(|hz| *hz > 0.0)
        .unwrap_or_else(|| gdi_refresh_hz(&info.szDevice));

    Ok(Monitor {
        id: MonitorId(handle.0 as isize),
        device_name,
        bounds: info.monitorInfo.rcMonitor.into(),
        work_area: info.monitorInfo.rcWork.into(),
        dpi: dpi_x,
        refresh_hz,
        hdr_enabled: output.is_some_and(|output| output.hdr_enabled),
        is_primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

fn gdi_refresh_hz(device: &[u16; 32]) -> f64 {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: `device` is a NUL-terminated device name and `mode` has its size set.
    let ok = unsafe {
        EnumDisplaySettingsW(
            PCWSTR(device.as_ptr()),
            ENUM_CURRENT_SETTINGS,
            &raw mut mode,
        )
    };
    if ok.as_bool() {
        f64::from(mode.dmDisplayFrequency)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(dpi: u32, refresh_hz: f64) -> Monitor {
        Monitor {
            id: MonitorId(1),
            device_name: r"\\.\DISPLAY1".into(),
            bounds: Rect::new(0, 0, 3840, 2160),
            work_area: Rect::new(0, 0, 3840, 2100),
            dpi,
            refresh_hz,
            hdr_enabled: false,
            is_primary: true,
        }
    }

    #[test]
    fn scale_follows_effective_dpi() {
        assert!((monitor(96, 60.0).scale() - 1.0).abs() < f32::EPSILON);
        assert!((monitor(144, 60.0).scale() - 1.5).abs() < f32::EPSILON);
        assert!((monitor(240, 60.0).scale() - 2.5).abs() < f32::EPSILON);
    }

    #[test]
    fn frame_interval_matches_refresh_rate() {
        let interval = monitor(96, 144.0).frame_interval();
        assert_eq!(interval.as_micros(), 6944);
    }

    #[test]
    fn unknown_refresh_rate_paces_at_sixty_hertz() {
        assert_eq!(monitor(96, 0.0).frame_interval().as_micros(), 16_666);
    }

    #[test]
    fn hmonitor_keeps_the_raw_handle() {
        assert_eq!(MonitorId(0x1234).hmonitor().0 as isize, 0x1234);
    }

    #[test]
    fn gdi_reports_a_rate_for_an_attached_display() {
        let primary = enumerate_monitors()
            .unwrap()
            .into_iter()
            .find(|m| m.is_primary)
            .unwrap();
        let mut name = [0_u16; 32];
        for (slot, c) in name.iter_mut().zip(primary.device_name.encode_utf16()) {
            *slot = c;
        }
        assert!(gdi_refresh_hz(&name) >= 1.0);
    }

    #[test]
    fn gdi_reports_zero_for_an_unknown_display() {
        let mut name = [0_u16; 32];
        for (slot, c) in name.iter_mut().zip(r"\\.\DISPLAY999".encode_utf16()) {
            *slot = c;
        }
        assert!(gdi_refresh_hz(&name).abs() < f64::EPSILON);
    }
}
