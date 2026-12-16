use std::collections::HashMap;
use std::mem::size_of;

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
    QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};

const ADVANCED_COLOR_ENABLED_BIT: u32 = 1 << 1;

/// Output properties that GDI does not expose: the exact refresh rate and HDR state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OutputInfo {
    pub refresh_hz: f64,
    pub hdr_enabled: bool,
}

/// Output properties keyed by GDI device name (`\\.\DISPLAY1`).
///
/// Returns an empty map when the display configuration cannot be read, so callers fall back to
/// the GDI refresh rate instead of failing the whole enumeration.
pub(crate) fn query_outputs() -> HashMap<String, OutputInfo> {
    let Some(paths) = active_paths() else {
        return HashMap::new();
    };
    paths
        .iter()
        .filter_map(|path| {
            let name = source_device_name(path)?;
            let info = OutputInfo {
                refresh_hz: rational_hz(
                    path.targetInfo.refreshRate.Numerator,
                    path.targetInfo.refreshRate.Denominator,
                ),
                hdr_enabled: advanced_color_enabled(path),
            };
            Some((name, info))
        })
        .collect()
}

fn active_paths() -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    loop {
        let mut path_count = 0;
        let mut mode_count = 0;
        // SAFETY: both out-pointers reference live locals.
        let status = unsafe {
            GetDisplayConfigBufferSizes(
                QDC_ONLY_ACTIVE_PATHS,
                &raw mut path_count,
                &raw mut mode_count,
            )
        };
        if status != ERROR_SUCCESS {
            tracing::warn!(?status, "GetDisplayConfigBufferSizes failed");
            return None;
        }

        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        // SAFETY: the buffers hold exactly the element counts passed alongside them.
        let status = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &raw mut path_count,
                paths.as_mut_ptr(),
                &raw mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
        };
        match status {
            ERROR_SUCCESS => {
                paths.truncate(path_count as usize);
                return Some(paths);
            }
            // The topology changed between the two calls; ask for the new sizes.
            ERROR_INSUFFICIENT_BUFFER => {}
            _ => {
                tracing::warn!(?status, "QueryDisplayConfig failed");
                return None;
            }
        }
    }
}

fn source_device_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    let mut request = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: the header describes the full request struct it is embedded in.
    let status = unsafe { DisplayConfigGetDeviceInfo(&raw mut request.header) };
    (status == 0).then(|| wide_to_string(&request.viewGdiDeviceName))
}

fn advanced_color_enabled(path: &DISPLAYCONFIG_PATH_INFO) -> bool {
    let mut request = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
            size: size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: the header describes the full request struct it is embedded in.
    let status = unsafe { DisplayConfigGetDeviceInfo(&raw mut request.header) };
    if status != 0 {
        return false;
    }
    // SAFETY: the union only ever holds the bitfield representation.
    let bits = unsafe { request.Anonymous.Anonymous._bitfield };
    bits & ADVANCED_COLOR_ENABLED_BIT != 0
}

pub(crate) fn rational_hz(numerator: u32, denominator: u32) -> f64 {
    if denominator == 0 {
        0.0
    } else {
        f64::from(numerator) / f64::from(denominator)
    }
}

pub(crate) fn wide_to_string(buffer: &[u16]) -> String {
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_refresh_rate_is_kept() {
        let hz = rational_hz(143_856_000, 1_000_000);
        assert!((hz - 143.856).abs() < 1e-9);
    }

    #[test]
    fn zero_denominator_means_unknown_rate() {
        assert!(rational_hz(60, 0).abs() < f64::EPSILON);
    }

    #[test]
    fn device_name_stops_at_nul() {
        let mut buffer = [0_u16; 32];
        for (slot, c) in buffer.iter_mut().zip(r"\\.\DISPLAY2".encode_utf16()) {
            *slot = c;
        }
        assert_eq!(wide_to_string(&buffer), r"\\.\DISPLAY2");
    }
}
