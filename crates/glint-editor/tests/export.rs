use glint_capture::Frame;
use glint_editor::{Document, Editor, Modifiers, PALETTE, Painter, Tool};
use glint_platform::{MonitorId, Rect};
use glint_render::{ChromeRenderer, Gpu};

fn gradient(width: u32, height: u32) -> Frame {
    let pixels = (0..height)
        .flat_map(|y| (0..width).map(move |x| [(x % 256) as u8, (y % 256) as u8, 90, 255]))
        .flatten()
        .collect();
    Frame {
        monitor: MonitorId(1),
        bounds: Rect::new(100, 50, 100 + width as i32, 50 + height as i32),
        width,
        height,
        pixels,
    }
}

fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * frame.width + x) * 4) as usize;
    frame.pixels[offset..offset + 4].try_into().unwrap()
}

fn drag(editor: &mut Editor, tool: Tool, from: (f64, f64), to: (f64, f64)) {
    editor.set_tool(tool);
    editor.pointer_down(from.into(), Modifiers::default());
    editor.pointer_up(to.into(), Modifiers::default());
}

#[test]
fn export_keeps_the_capture_draws_annotations_pixelates_and_crops() {
    let source = gradient(240, 160);
    let mut editor = Editor::new(Document::new(240, 160, 1.0));
    drag(&mut editor, Tool::Line, (10.0, 20.0), (110.0, 20.0));
    drag(&mut editor, Tool::Pixelate, (120.0, 40.0), (240.0, 160.0));

    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let mut painter = Painter::new(source.clone());
    let image = painter
        .export(&gpu, &mut renderer, editor.document())
        .unwrap();
    assert_eq!((image.width, image.height), (240, 160));
    assert_eq!(
        pixel(&image, 60, 100),
        pixel(&source, 60, 100),
        "untouched capture"
    );

    let red = PALETTE[0].to_rgba8();
    assert_eq!(
        pixel(&image, 60, 20),
        [red.b, red.g, red.r, 255],
        "the line"
    );

    let block_a = pixel(&image, 121, 49);
    let block_b = pixel(&image, 130, 58);
    assert_eq!(block_a, block_b, "one mosaic block is one colour");
    assert_ne!(
        block_a,
        pixel(&image, 145, 49),
        "neighbouring blocks differ"
    );
    assert_ne!(pixel(&image, 121, 49), pixel(&source, 121, 49));

    drag(&mut editor, Tool::Crop, (20.0, 10.0), (120.0, 70.0));
    let cropped = painter
        .export(&gpu, &mut renderer, editor.document())
        .unwrap();
    assert_eq!((cropped.width, cropped.height), (100, 60));
    assert_eq!(cropped.bounds, Rect::new(120, 60, 220, 120));
    assert_eq!(pixel(&cropped, 50, 10), [red.b, red.g, red.r, 255]);
    assert_eq!(pixel(&cropped, 50, 40), pixel(&source, 70, 50));
}
