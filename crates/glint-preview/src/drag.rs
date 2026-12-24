#![expect(
    clippy::inline_always,
    reason = "the COM `implement` macro marks its glue `#[inline(always)]`"
)]

use std::path::Path;

use windows::Win32::Foundation::{
    COLORREF, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, POINT, S_OK,
    SIZE,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IDataObject};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropSource, IDropSource_Impl, OleInitialize,
    OleUninitialize,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows::Win32::UI::Shell::{
    BHID_DataObject, CLSID_DragDropHelper, IDragSourceHelper, IShellItem,
    SHCreateItemFromParsingName, SHDRAGIMAGE, SHDoDragDrop,
};
use windows::core::{BOOL, HRESULT, HSTRING, implement};

use crate::{PreviewError, Result};

/// The picture that follows the pointer while dragging: premultiplied BGRA, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DragImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// Where the pointer holds the image, from its top-left corner.
    pub grip: (i32, i32),
}

impl DragImage {
    /// Cuts `area` (left, top, width, height) out of a `stride_width`-pixel-wide image.
    #[must_use]
    pub fn crop(
        pixels: &[u8],
        stride_width: u32,
        area: (u32, u32, u32, u32),
        grip: (i32, i32),
    ) -> Self {
        let (left, top, width, height) = area;
        let row = stride_width as usize * 4;
        let cropped = pixels
            .chunks_exact(row)
            .skip(top as usize)
            .take(height as usize)
            .flat_map(|line| &line[left as usize * 4..(left + width) as usize * 4])
            .copied()
            .collect();
        Self {
            width,
            height,
            pixels: cropped,
            grip,
        }
    }
}

/// Shell data for the file at `path`: the same formats Explorer offers when a file is dragged
/// out of a folder, so chats, browsers and folders all accept it.
pub fn file_data_object(path: &Path) -> Result<IDataObject> {
    let win32 = |call| move |source| PreviewError::Win32 { call, source };
    // SAFETY: plain shell calls with a live path string.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)
            .map_err(win32("SHCreateItemFromParsingName"))?;
        item.BindToHandler(None, &BHID_DataObject)
            .map_err(win32("IShellItem::BindToHandler"))
    }
}

/// Drags the file at `path` until the user drops it. Returns whether something accepted it.
pub(crate) fn drag_file(window: HWND, path: &Path, image: &DragImage) -> Result<bool> {
    let _ole = Ole::initialize()?;
    let data = file_data_object(path)?;
    if let Err(error) = attach_image(&data, image) {
        tracing::warn!(%error, "dragging without a picture");
    }
    let drop_source: IDropSource = DropSource.into();
    // SAFETY: runs the shell's modal drag loop on this thread.
    let effect = unsafe { SHDoDragDrop(Some(window), &data, &drop_source, DROPEFFECT_COPY) }
        .map_err(|source| PreviewError::Win32 {
            call: "SHDoDragDrop",
            source,
        })?;
    Ok(effect != DROPEFFECT_NONE)
}

fn attach_image(data: &IDataObject, image: &DragImage) -> Result<()> {
    let win32 = |call| move |source| PreviewError::Win32 { call, source };
    let size = SIZE {
        cx: i32::try_from(image.width).map_err(|_| PreviewError::TooLarge)?,
        cy: i32::try_from(image.height).map_err(|_| PreviewError::TooLarge)?,
    };
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.cx,
            biHeight: -size.cy,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    // SAFETY: the bitmap is filled with exactly its size; the helper takes ownership of it on
    // success, and it is deleted here otherwise.
    unsafe {
        let helper: IDragSourceHelper =
            CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)
                .map_err(win32("CoCreateInstance"))?;
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(
            None,
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut bits,
            None,
            0,
        )
        .map_err(win32("CreateDIBSection"))?;
        let length = image
            .pixels
            .len()
            .min(image.width as usize * image.height as usize * 4);
        std::ptr::copy_nonoverlapping(image.pixels.as_ptr(), bits.cast::<u8>(), length);
        let description = SHDRAGIMAGE {
            sizeDragImage: size,
            ptOffset: POINT {
                x: image.grip.0,
                y: image.grip.1,
            },
            hbmpDragImage: bitmap,
            crColorKey: COLORREF(0xFFFF_FFFF),
        };
        helper
            .InitializeFromBitmap(&raw const description, data)
            .inspect_err(|_| {
                let _ = DeleteObject(bitmap.into());
            })
            .map_err(win32("IDragSourceHelper::InitializeFromBitmap"))
    }
}

/// What the drag loop does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragStep {
    Continue,
    Drop,
    Cancel,
}

fn next_step(escape: bool, button_down: bool) -> DragStep {
    if escape {
        DragStep::Cancel
    } else if button_down {
        DragStep::Continue
    } else {
        DragStep::Drop
    }
}

/// Ends the drag on release or Escape. The card never takes keyboard focus, so the Escape that
/// OLE reports from this thread's messages never arrives; the physical key state is read instead.
#[implement(IDropSource)]
struct DropSource;

impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        // SAFETY: reads the physical key state; no other effects.
        let escape_held = unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } < 0;
        match next_step(escape.as_bool() || escape_held, keys.0 & MK_LBUTTON.0 != 0) {
            DragStep::Continue => S_OK,
            DragStep::Drop => DRAGDROP_S_DROP,
            DragStep::Cancel => DRAGDROP_S_CANCEL,
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// OLE kept initialised on this thread for the length of a drag.
struct Ole;

impl Ole {
    fn initialize() -> Result<Self> {
        // SAFETY: balanced by `OleUninitialize` on drop, on this thread.
        unsafe { OleInitialize(None) }.map_err(|source| PreviewError::Win32 {
            call: "OleInitialize",
            source,
        })?;
        Ok(Self)
    }
}

impl Drop for Ole {
    fn drop(&mut self) {
        // SAFETY: matches the successful `OleInitialize` above.
        unsafe { OleUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::Ole::{CF_HDROP, ReleaseStgMedium};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    #[test]
    fn escape_cancels_and_releasing_the_button_drops() {
        assert_eq!(next_step(false, true), DragStep::Continue);
        assert_eq!(next_step(false, false), DragStep::Drop);
        assert_eq!(next_step(true, true), DragStep::Cancel);
        assert_eq!(next_step(true, false), DragStep::Cancel);
    }

    #[test]
    fn drop_source_answers_the_drag_loop() {
        let source: IDropSource = DropSource.into();
        // SAFETY: calls the object's own methods.
        unsafe {
            assert_eq!(
                source.QueryContinueDrag(true, MK_LBUTTON),
                DRAGDROP_S_CANCEL
            );
            assert_eq!(
                source.QueryContinueDrag(false, MODIFIERKEYS_FLAGS(0)),
                DRAGDROP_S_DROP
            );
            assert_eq!(
                source.GiveFeedback(DROPEFFECT_COPY),
                DRAGDROP_S_USEDEFAULTCURSORS
            );
        }
    }

    #[test]
    fn crops_a_rectangle_and_keeps_the_grip() {
        let pixels: Vec<u8> = (0..4 * 3 * 4).map(|i| i as u8).collect();
        let image = DragImage::crop(&pixels, 4, (1, 1, 2, 2), (3, 4));
        assert_eq!((image.width, image.height, image.grip), (2, 2, (3, 4)));
        assert_eq!(
            image.pixels,
            [
                20, 21, 22, 23, 24, 25, 26, 27, 36, 37, 38, 39, 40, 41, 42, 43
            ]
        );
    }

    #[test]
    fn data_object_offers_the_file_as_a_file_drop() {
        let _ole = Ole::initialize().unwrap();
        let folder = std::env::temp_dir().join(format!("glint-drag-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Screenshot test.png");
        std::fs::write(&path, b"png").unwrap();

        let data = file_data_object(&path).unwrap();
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        // SAFETY: reads the file list from the returned medium, then releases it.
        let dropped = unsafe {
            let mut medium = data.GetData(&raw const format).unwrap();
            let drop = HDROP(medium.u.hGlobal.0);
            assert_eq!(DragQueryFileW(drop, u32::MAX, None), 1);
            let mut name = [0u16; 512];
            let length = DragQueryFileW(drop, 0, Some(&mut name)) as usize;
            ReleaseStgMedium(&raw mut medium);
            String::from_utf16_lossy(&name[..length])
        };
        assert_eq!(
            Path::new(&dropped).canonicalize().unwrap(),
            path.canonicalize().unwrap()
        );
        let picture = DragImage {
            width: 3,
            height: 2,
            pixels: vec![255; 3 * 2 * 4],
            grip: (1, 1),
        };
        attach_image(&data, &picture).unwrap();
        assert!(file_data_object(&folder.join("missing.png")).is_err());

        std::fs::remove_dir_all(&folder).unwrap();
    }
}
