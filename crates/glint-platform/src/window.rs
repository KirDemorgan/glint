use std::mem::size_of;

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetClassNameW, GetLayeredWindowAttributes, GetShellWindow,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};
use windows::core::BOOL;

use crate::{Point, Rect, Result, Win32Context};

/// Opaque top-level window handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowId(pub isize);

impl WindowId {
    #[must_use]
    pub fn hwnd(self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

/// A top-level window as it was on screen when the snapshot was taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: WindowId,
    pub title: String,
    pub class_name: String,
    pub process_id: u32,
    /// Visible frame in physical pixels of virtual-desktop space, without the invisible resize
    /// borders and drop shadow that `GetWindowRect` includes.
    pub frame: Rect,
}

/// Top-level windows a user can point at, topmost first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowList {
    windows: Vec<WindowInfo>,
}

impl WindowList {
    #[must_use]
    pub fn new(windows: Vec<WindowInfo>) -> Self {
        Self { windows }
    }

    /// The window the user sees at `point`: the topmost one whose frame contains it.
    #[must_use]
    pub fn topmost_at(&self, point: Point) -> Option<&WindowInfo> {
        self.windows
            .iter()
            .find(|window| window.frame.contains(point))
    }

    #[must_use]
    pub fn get(&self, id: WindowId) -> Option<&WindowInfo> {
        self.windows.iter().find(|window| window.id == id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &WindowInfo> {
        self.windows.iter()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.windows.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }
}

/// Properties that decide whether a top-level window is a selection target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one window, each checked once"
)]
pub(crate) struct WindowTraits {
    pub visible: bool,
    pub minimized: bool,
    /// Hidden by DWM: windows on other virtual desktops and suspended UWP apps.
    pub cloaked: bool,
    /// Click-through overlays such as game and GPU-vendor HUDs.
    pub click_through: bool,
    /// Layered windows faded to zero opacity, which some vendors keep over the whole screen.
    pub invisible_layer: bool,
    pub is_shell_window: bool,
    pub owned_by_excluded_process: bool,
    pub frame_is_empty: bool,
}

impl WindowTraits {
    pub(crate) fn is_target(self) -> bool {
        self.visible
            && !self.minimized
            && !self.cloaked
            && !self.click_through
            && !self.invisible_layer
            && !self.is_shell_window
            && !self.owned_by_excluded_process
            && !self.frame_is_empty
    }
}

/// Takes a z-ordered snapshot of the windows the user can select.
///
/// Windows of `exclude_process` are skipped so the capture overlay never selects itself.
pub fn snapshot_windows(exclude_process: Option<u32>) -> Result<WindowList> {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: the callback only pushes into `handles`, which outlives the call.
    unsafe { EnumWindows(Some(collect_window), LPARAM(&raw mut handles as isize)) }
        .context("EnumWindows")?;

    // SAFETY: no arguments; returns null when there is no shell.
    let shell = unsafe { GetShellWindow() };
    let windows = handles
        .into_iter()
        .filter_map(|hwnd| describe_window(hwnd, shell, exclude_process))
        .collect();
    Ok(WindowList::new(windows))
}

unsafe extern "system" fn collect_window(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the `&mut Vec<HWND>` passed by `snapshot_windows`.
    let handles = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
    handles.push(hwnd);
    true.into()
}

fn describe_window(hwnd: HWND, shell: HWND, exclude_process: Option<u32>) -> Option<WindowInfo> {
    let mut process_id = 0;
    // SAFETY: `hwnd` came from EnumWindows; a window destroyed since then makes these calls
    // fail harmlessly.
    let (visible, minimized, ex_style) = unsafe {
        GetWindowThreadProcessId(hwnd, Some(&raw mut process_id));
        (
            IsWindowVisible(hwnd).as_bool(),
            IsIconic(hwnd).as_bool(),
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
        )
    };
    let frame = extended_frame(hwnd)?;
    let traits = WindowTraits {
        visible,
        minimized,
        cloaked: dwm_attribute::<u32>(hwnd, DWMWA_CLOAKED).is_some_and(|cloak| cloak != 0),
        click_through: ex_style & WS_EX_TRANSPARENT.0 != 0,
        invisible_layer: ex_style & WS_EX_LAYERED.0 != 0 && layer_is_invisible(hwnd),
        is_shell_window: hwnd == shell,
        owned_by_excluded_process: exclude_process == Some(process_id),
        frame_is_empty: frame.is_empty(),
    };
    traits.is_target().then(|| WindowInfo {
        id: WindowId(hwnd.0 as isize),
        title: window_title(hwnd),
        class_name: class_name(hwnd),
        process_id,
        frame,
    })
}

fn layer_is_invisible(hwnd: HWND) -> bool {
    let mut alpha = 0_u8;
    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
    // SAFETY: out-pointers reference live locals.
    let queried = unsafe {
        GetLayeredWindowAttributes(hwnd, None, Some(&raw mut alpha), Some(&raw mut flags))
    };
    queried.is_ok() && flags & LWA_ALPHA == LWA_ALPHA && alpha == 0
}

fn extended_frame(hwnd: HWND) -> Option<Rect> {
    dwm_attribute::<RECT>(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS).map(Rect::from)
}

fn dwm_attribute<T: Default>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut value = T::default();
    // SAFETY: `value` is a live `T` and the size passed matches it.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            attribute,
            (&raw mut value).cast(),
            size_of::<T>() as u32,
        )
    }
    .ok()
    .map(|()| value)
}

fn window_title(hwnd: HWND) -> String {
    // SAFETY: plain queries on a window handle; the buffer is sized from the reported length.
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buffer = vec![0_u16; len as usize + 1];
        let copied = GetWindowTextW(hwnd, &mut buffer);
        String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
    }
}

fn class_name(hwnd: HWND) -> String {
    // Window class names are limited to 256 characters.
    let mut buffer = [0_u16; 257];
    // SAFETY: the buffer is a live, writable slice.
    let copied = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: isize, frame: Rect) -> WindowInfo {
        WindowInfo {
            id: WindowId(id),
            title: format!("window {id}"),
            class_name: "Test".into(),
            process_id: 1,
            frame,
        }
    }

    fn stacked() -> WindowList {
        WindowList::new(vec![
            window(1, Rect::new(100, 100, 300, 300)),
            window(2, Rect::new(0, 0, 500, 500)),
            window(3, Rect::new(-1920, 0, 0, 1080)),
        ])
    }

    #[test]
    fn topmost_window_wins_where_frames_overlap() {
        let list = stacked();
        assert_eq!(
            list.topmost_at(Point::new(150, 150)).unwrap().id,
            WindowId(1)
        );
        assert_eq!(
            list.topmost_at(Point::new(400, 50)).unwrap().id,
            WindowId(2)
        );
    }

    #[test]
    fn windows_on_negative_monitors_are_hit() {
        assert_eq!(
            stacked().topmost_at(Point::new(-1, 1079)).unwrap().id,
            WindowId(3)
        );
    }

    #[test]
    fn empty_desktop_area_has_no_window() {
        assert_eq!(stacked().topmost_at(Point::new(600, 600)), None);
        assert_eq!(WindowList::default().topmost_at(Point::new(0, 0)), None);
    }

    #[test]
    fn lookup_by_id() {
        let list = stacked();
        assert_eq!(list.len(), 3);
        assert!(!list.is_empty());
        assert_eq!(list.get(WindowId(2)).unwrap().title, "window 2");
        assert_eq!(list.get(WindowId(9)), None);
        assert_eq!(list.iter().count(), 3);
    }

    #[test]
    fn only_plain_visible_windows_are_targets() {
        let plain = WindowTraits {
            visible: true,
            ..WindowTraits::default()
        };
        assert!(plain.is_target());

        let rejected = [
            WindowTraits {
                visible: false,
                ..plain
            },
            WindowTraits {
                minimized: true,
                ..plain
            },
            WindowTraits {
                cloaked: true,
                ..plain
            },
            WindowTraits {
                click_through: true,
                ..plain
            },
            WindowTraits {
                invisible_layer: true,
                ..plain
            },
            WindowTraits {
                is_shell_window: true,
                ..plain
            },
            WindowTraits {
                owned_by_excluded_process: true,
                ..plain
            },
            WindowTraits {
                frame_is_empty: true,
                ..plain
            },
        ];
        for traits in rejected {
            assert!(!traits.is_target(), "{traits:?}");
        }
    }

    #[test]
    fn window_id_keeps_the_raw_handle() {
        assert_eq!(WindowId(0x42).hwnd().0 as isize, 0x42);
    }
}
