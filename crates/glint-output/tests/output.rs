use glint_capture::Frame;
use glint_output::{Timestamp, copy_image, save_png, screenshots_folder};
use glint_platform::{MonitorId, Rect};
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::core::w;

const TIME: Timestamp = Timestamp {
    year: 2026,
    month: 12,
    day: 16,
    hour: 12,
    minute: 40,
    second: 31,
};

fn image() -> Frame {
    let (width, height) = (5, 3);
    let pixels = (0..width * height)
        .flat_map(|i| [i as u8, 100, 200, 255])
        .collect();
    Frame {
        monitor: MonitorId(1),
        bounds: Rect::new(0, 0, width as i32, height as i32),
        width,
        height,
        pixels,
    }
}

#[test]
fn saving_twice_in_one_second_keeps_both_files() {
    let folder = std::env::temp_dir().join(format!("glint-save-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);

    let first = save_png(&image(), &folder, TIME).unwrap();
    let second = save_png(&image(), &folder, TIME).unwrap();
    assert_eq!(
        first.file_name().unwrap(),
        "Screenshot 2026-12-16 124031.png"
    );
    assert_eq!(
        second.file_name().unwrap(),
        "Screenshot 2026-12-16 124031 (2).png"
    );
    let decoded = image::open(&second).unwrap().to_rgba8();
    assert_eq!(decoded.dimensions(), (5, 3));
    assert_eq!(decoded.get_pixel(4, 2).0, [200, 100, 14, 255]);

    glint_output::replace_png(&image(), &first).unwrap();
    let replaced = image::open(&first).unwrap().to_rgba8();
    assert_eq!(replaced.dimensions(), (5, 3));
    assert_eq!(
        std::fs::read_dir(&folder).unwrap().count(),
        2,
        "no staging file left"
    );

    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_screenshots_folder_exists() {
    let folder = screenshots_folder().unwrap();
    assert!(folder.is_dir(), "{}", folder.display());
    assert!(folder.is_absolute());
}

fn clipboard_bytes(format: u32) -> Vec<u8> {
    // SAFETY: reads a clipboard block while the clipboard is open and the block locked.
    unsafe {
        let handle = GetClipboardData(format).unwrap();
        let memory = HGLOBAL(handle.0);
        let size = GlobalSize(memory);
        let data = GlobalLock(memory).cast::<u8>();
        let bytes = std::slice::from_raw_parts(data, size).to_vec();
        let _ = GlobalUnlock(memory);
        bytes
    }
}

#[test]
#[ignore = "replaces whatever the user has on the clipboard"]
fn copied_image_reads_back_as_dib_v5_and_png() {
    copy_image(&image()).unwrap();

    // SAFETY: opened and closed on this thread around the reads.
    unsafe { OpenClipboard(None) }.unwrap();
    let dib = clipboard_bytes(17);
    // SAFETY: registers or looks up a format name.
    let png = clipboard_bytes(unsafe { RegisterClipboardFormatW(w!("PNG")) });
    // SAFETY: closes the clipboard opened above.
    unsafe { CloseClipboard() }.unwrap();

    assert_eq!(u32::from_le_bytes(dib[4..8].try_into().unwrap()), 5);
    assert_eq!(&dib[124..128], &[10, 100, 200, 255], "bottom row first");
    let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(decoded.get_pixel(0, 0).0, [200, 100, 0, 255]);
}
