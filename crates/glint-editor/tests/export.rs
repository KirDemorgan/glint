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

#[test]
fn every_annotation_lands_on_the_export_and_the_overlay_does_not() {
    let source = gradient(320, 240);
    let mut editor = Editor::new(Document::new(320, 240, 1.0));
    drag(&mut editor, Tool::Arrow, (20.0, 200.0), (120.0, 200.0));
    drag(&mut editor, Tool::Rect, (150.0, 20.0), (210.0, 80.0));
    drag(&mut editor, Tool::Ellipse, (220.0, 20.0), (300.0, 80.0));
    editor.set_tool(editor.tool());
    editor.set_color(2);
    drag(&mut editor, Tool::Marker, (20.0, 100.0), (120.0, 130.0));
    editor.set_tool(editor.tool());
    editor.set_color(0);
    editor.set_tool(Tool::Freehand);
    editor.pointer_down((150.0, 150.0).into(), Modifiers::default());
    editor.pointer_move((180.0, 170.0).into(), Modifiers::default());
    editor.pointer_up((200.0, 150.0).into(), Modifiers::default());
    editor.set_tool(Tool::Counter);
    editor.pointer_down((260.0, 180.0).into(), Modifiers::default());
    editor.pointer_up((260.0, 180.0).into(), Modifiers::default());
    editor.set_tool(Tool::Text);
    editor.pointer_down((20.0, 40.0).into(), Modifiers::default());
    editor.type_text("Glint");
    editor.set_tool(Tool::Select);
    editor.pointer_down((180.0, 50.0).into(), Modifiers::default());
    editor.pointer_up((180.0, 50.0).into(), Modifiers::default());
    assert!(editor.selected().is_some());

    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let mut painter = Painter::new(source.clone());
    let image = painter
        .export(&gpu, &mut renderer, editor.document())
        .unwrap();

    let red = PALETTE[0].to_rgba8();
    let red = [red.b, red.g, red.r, 255];
    assert_eq!(pixel(&image, 60, 200), red, "arrow shaft");
    assert_eq!(pixel(&image, 150, 50), red, "rectangle edge");
    assert_eq!(pixel(&image, 260, 20), red, "ellipse top");
    assert_eq!(
        pixel(&image, 250, 180),
        red,
        "counter badge beside its number"
    );
    assert_eq!(
        pixel(&image, 260, 180)[..3],
        [255, 255, 255],
        "white number on red"
    );
    let marked = pixel(&image, 70, 115);
    let plain = pixel(&source, 70, 115);
    assert!(
        marked[0] < plain[0] && marked[3] == 255,
        "marker multiplies: {marked:?} over {plain:?}"
    );
    assert_eq!(
        pixel(&image, 180, 50),
        pixel(&source, 180, 50),
        "no selection frame in the export"
    );
    let text_area: Vec<[u8; 4]> = (40..90).map(|x| pixel(&image, x, 40)).collect();
    assert!(
        text_area.iter().any(|p| *p != pixel(&source, 40, 40)),
        "text is drawn"
    );

    let mut scene = vello::Scene::new();
    painter.paint(
        &mut scene,
        editor.document(),
        vello::kurbo::Affine::IDENTITY,
        glint_editor::Overlay {
            selected: editor.selected(),
            typing: None,
            pixel: 0.0,
            whole_image: true,
            window: None,
        },
    );
    let with_frame = renderer.render_rgba(&gpu, &scene, 320, 240).unwrap();
    let accent_on_left_edge = (142..=145).any(|x| {
        (14..86).any(|y| {
            let at = ((y * 320 + x) * 4) as usize;
            let [r, _, b, _] = with_frame[at..at + 4] else {
                return false;
            };
            let accent = glint_render::theme().accent.to_rgba8();
            (i32::from(r) - i32::from(accent.r)).abs() < 40
                && (i32::from(b) - i32::from(accent.b)).abs() < 40
        })
    });
    assert!(
        accent_on_left_edge,
        "the selection is drawn in the theme accent"
    );
}

#[test]
fn beautify_puts_the_capture_on_a_padded_gradient_with_round_corners() {
    let source = gradient(400, 200);
    let mut editor = Editor::new(Document::new(400, 200, 1.0));
    editor.set_beautify(Some(glint_editor::Beautify::default()));

    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let mut painter = Painter::new(source.clone());
    let image = painter
        .export(&gpu, &mut renderer, editor.document())
        .unwrap();
    assert_eq!(
        (image.width, image.height),
        (456, 256),
        "28 px of padding on each side"
    );

    let corner = pixel(&image, 0, 0);
    let darkest = glint_editor::BACKDROPS[0].stops[0].to_rgba8();
    assert!(
        corner[0] >= darkest.b && corner[3] == 255,
        "the backdrop starts from its first colour, lifted by the glow: {corner:?}"
    );
    assert_ne!(
        pixel(&image, 455, 255),
        corner,
        "and changes towards bottom-right"
    );
    assert_eq!(
        pixel(&image, 28 + 200, 28 + 100),
        pixel(&source, 200, 100),
        "the capture itself"
    );
    assert_ne!(
        pixel(&image, 29, 29),
        pixel(&source, 1, 1),
        "its corner is rounded off"
    );
    let below = pixel(&image, 228, 28 + 200 + 4);
    let beside = pixel(&image, 228, 2);
    assert!(
        below[0] < beside[0] || below[1] < beside[1],
        "a shadow under it: {below:?} vs {beside:?}"
    );
}

#[test]
fn redaction_covers_solidly_and_spotlights_dim_everything_else() {
    let source = gradient(300, 200);
    let mut editor = Editor::new(Document::new(300, 200, 1.0));
    editor.set_tool(Tool::Pixelate);
    editor.toggle_redact_style();
    drag(&mut editor, Tool::Pixelate, (10.0, 10.0), (60.0, 40.0));
    drag(&mut editor, Tool::Spotlight, (100.0, 50.0), (200.0, 150.0));
    drag(&mut editor, Tool::Spotlight, (180.0, 130.0), (260.0, 190.0));
    drag(&mut editor, Tool::Line, (240.0, 20.0), (290.0, 20.0));

    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let mut painter = Painter::new(source.clone());
    let image = painter
        .export(&gpu, &mut renderer, editor.document())
        .unwrap();

    let covered = pixel(&image, 35, 25);
    assert!(
        covered[..3].iter().all(|&c| c < 30),
        "solid cover: {covered:?}"
    );
    assert_eq!(
        pixel(&image, 150, 100),
        pixel(&source, 150, 100),
        "inside a spotlight"
    );
    assert_eq!(
        pixel(&image, 190, 140),
        pixel(&source, 190, 140),
        "where two overlap"
    );
    let outside = pixel(&image, 280, 60);
    let original = pixel(&source, 280, 60);
    assert!(
        outside[1] < original[1] / 2 + 10,
        "dimmed: {outside:?} from {original:?}"
    );
}

#[test]
fn cropping_past_the_edge_adds_blank_space_for_notes() {
    let source = gradient(200, 100);
    let mut editor = Editor::new(Document::new(200, 100, 1.0));
    drag(&mut editor, Tool::Crop, (0.0, 0.0), (200.0, 160.0));
    editor.set_tool(Tool::Text);
    editor.pointer_down((20.0, 130.0).into(), Modifiers::default());
    editor.type_text("Note");
    editor.finish_text();

    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let mut painter = Painter::new(source.clone());
    let image = painter
        .export(&gpu, &mut renderer, editor.document())
        .unwrap();
    assert_eq!((image.width, image.height), (200, 160));
    assert_eq!(
        pixel(&image, 50, 50),
        pixel(&source, 50, 50),
        "the capture is unchanged"
    );
    assert_eq!(
        pixel(&image, 190, 150),
        [255, 255, 255, 255],
        "below it is blank"
    );
    let note: Vec<[u8; 4]> = (20..80).map(|x| pixel(&image, x, 130)).collect();
    assert!(
        note.iter().any(|p| p[0] < 200),
        "the note is written on the blank space"
    );
}

fn screen(
    painter: &mut Painter,
    gpu: &Gpu,
    renderer: &mut ChromeRenderer,
    editor: &Editor,
) -> Vec<u8> {
    let document = editor.document();
    painter.prepare(gpu, renderer, document).unwrap();
    let mut scene = vello::Scene::new();
    painter.paint(
        &mut scene,
        document,
        vello::kurbo::Affine::IDENTITY,
        glint_editor::Overlay::default(),
    );
    renderer
        .render_rgba(gpu, &scene, document.width, document.height)
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| [b, g, r, a])
        .collect()
}

#[test]
fn a_glass_drop_exports_exactly_as_it_is_shown() {
    let source = gradient(320, 240);
    let mut editor = Editor::new(Document::new(320, 240, 1.0));
    drag(&mut editor, Tool::Line, (100.0, 120.0), (220.0, 120.0));
    drag(&mut editor, Tool::Lens, (160.0, 120.0), (210.0, 120.0));
    drag(&mut editor, Tool::Lens, (60.0, 60.0), (90.0, 60.0));

    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let mut painter = Painter::new(source.clone());
    let shown = screen(&mut painter, &gpu, &mut renderer, &editor);
    let exported = painter
        .export(&gpu, &mut renderer, editor.document())
        .unwrap();
    assert_eq!(exported.pixels, shown, "the export is the screen");

    let beside = pixel(&exported, 104, 120);
    assert!(
        beside[2] > 230 && beside[1] < 60,
        "the line beside the drop, in its soft shadow: {beside:?}"
    );
    let magnified = (114..=125).all(|y| {
        let at = pixel(&exported, 160, y);
        at[2] > 150 && at[1] < 120
    });
    assert!(magnified, "the drop doubles the line's width");
    let past = pixel(&exported, 160, 129);
    assert!(past[1] > 120, "and no further: {past:?}");
    assert_ne!(
        pixel(&exported, 160, 116),
        pixel(&source, 160, 116),
        "the glass changes what it covers"
    );
    assert_eq!(
        pixel(&exported, 300, 220),
        pixel(&source, 300, 220),
        "away from the drops nothing changes"
    );

    editor.undo();
    let one_left = painter
        .export(&gpu, &mut renderer, editor.document())
        .unwrap();
    assert_eq!(
        pixel(&one_left, 60, 60),
        pixel(&source, 60, 60),
        "an undone drop is gone"
    );
    painter.release(&mut renderer);
}

#[test]
fn a_drop_over_a_mosaic_magnifies_the_mosaic_not_what_it_hides() {
    let source = gradient(240, 160);
    let mut editor = Editor::new(Document::new(240, 160, 1.0));
    drag(&mut editor, Tool::Pixelate, (60.0, 40.0), (180.0, 120.0));
    drag(&mut editor, Tool::Lens, (120.0, 80.0), (160.0, 80.0));

    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let mut painter = Painter::new(source.clone());
    let image = painter
        .export(&gpu, &mut renderer, editor.document())
        .unwrap();
    let row: Vec<[u8; 4]> = (110..=130).map(|x| pixel(&image, x, 80)).collect();
    let distinct = row
        .windows(2)
        .filter(|pair| pair[0][2].abs_diff(pair[1][2]) > 2)
        .count();
    assert!(
        distinct <= 2,
        "blocks stay blocks under the glass, the gradient does not show through: {row:?}"
    );
}

#[test]
fn a_machine_without_a_graphics_card_can_still_export() {
    let source = gradient(320, 240);
    let mut editor = Editor::new(Document::new(320, 240, 1.0));
    drag(&mut editor, Tool::Line, (20.0, 40.0), (120.0, 40.0));
    drag(&mut editor, Tool::Pixelate, (160.0, 20.0), (300.0, 100.0));
    drag(&mut editor, Tool::Spotlight, (10.0, 10.0), (310.0, 200.0));
    drag(&mut editor, Tool::Lens, (200.0, 150.0), (230.0, 150.0));
    editor.set_beautify(Some(glint_editor::Beautify::default()));

    let gpu = Gpu::software().expect("Windows ships a software adapter");
    assert!(gpu.is_software());
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let image = Painter::new(source.clone())
        .export(&gpu, &mut renderer, editor.document())
        .unwrap();

    let padding = (image.width - source.width) / 2;
    let red = PALETTE[0].to_rgba8();
    assert_eq!(
        pixel(&image, padding + 70, padding + 40),
        [red.b, red.g, red.r, 255],
        "the line"
    );
    assert_eq!(
        pixel(&image, padding + 60, padding + 120),
        pixel(&source, 60, 120),
        "untouched capture"
    );
}

#[test]
fn a_page_taller_than_any_texture_is_exported_whole() {
    let source = {
        let mut page = gradient(120, 9000);
        for (index, pixel) in page.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel[2] = (index / 120 / 256) as u8 * 7;
        }
        page
    };
    let mut editor = Editor::new(Document::new(120, 9000, 1.0));
    drag(&mut editor, Tool::Line, (10.0, 4096.0), (110.0, 4096.0));
    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let image = Painter::new(source.clone())
        .export(&gpu, &mut renderer, editor.document())
        .unwrap();
    assert_eq!((image.width, image.height), (120, 9000));
    for y in [0, 2047, 2048, 4000, 6143, 6144, 8191, 8192, 8999] {
        assert_eq!(pixel(&image, 60, y), pixel(&source, 60, y), "row {y}");
    }
    let red = PALETTE[0].to_rgba8();
    for y in [4095, 4096] {
        assert_eq!(pixel(&image, 60, y), [red.b, red.g, red.r, 255], "row {y}");
    }
}
