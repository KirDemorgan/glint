//! Crops a window out of a desktop picture, marks it up the way a person would and exports it on a
//! backdrop. Renders the editor result shown in the README.
//!
//! `cargo run -p glint-editor --example showcase -- <desktop.png> <out.png> <x> <y> <width> <height>`

use glint_capture::Frame;
use glint_editor::{Beautify, Document, Editor, Modifiers, Painter, Tool};
use glint_platform::{MonitorId, Rect};
use glint_render::{ChromeRenderer, Gpu};

const RED: usize = 0;
const ORANGE: usize = 1;
const WHITE: usize = 6;

fn main() {
    let mut args = std::env::args().skip(1);
    let input = args.next().expect("desktop path");
    let output = args.next().expect("output path");
    let crop: Vec<u32> = args
        .map(|value| value.parse().expect("crop in pixels"))
        .collect();
    let [x, y, width, height] = crop[..] else {
        panic!("crop as <x> <y> <width> <height>");
    };
    let desktop = image::open(&input).expect("readable image").to_rgba8();
    let window = image::imageops::crop_imm(&desktop, x, y, width, height).to_image();
    let frame = Frame {
        monitor: MonitorId(0),
        bounds: Rect::new(0, 0, width.cast_signed(), height.cast_signed()),
        width,
        height,
        pixels: window
            .pixels()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect(),
    };

    let mut editor = Editor::new(Document::new(width, height, 1.5));
    mark_up(&mut editor);
    editor.set_beautify(Some(Beautify::default()));

    let gpu = Gpu::new().expect("GPU");
    let mut renderer = ChromeRenderer::new(&gpu).expect("renderer");
    let image = Painter::new(frame)
        .export(&gpu, &mut renderer, editor.document())
        .expect("export");
    let rgba: Vec<u8> = image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[b, g, r, a]| [r, g, b, a])
        .collect();
    image::RgbaImage::from_raw(image.width, image.height, rgba)
        .expect("size")
        .save(&output)
        .expect("write");
    println!("{output}");
}

fn mark_up(editor: &mut Editor) {
    drag(editor, Tool::Pixelate, None, (16.0, 90.0), (284.0, 380.0));
    drag(
        editor,
        Tool::Rect,
        Some(ORANGE),
        (352.0, 584.0),
        (1028.0, 916.0),
    );
    drag(
        editor,
        Tool::Arrow,
        Some(RED),
        (1150.0, 680.0),
        (1046.0, 760.0),
    );
    for (x, y) in [(350.0, 340.0), (710.0, 340.0), (1070.0, 340.0)] {
        click(editor, Tool::Counter, None, (x, y));
    }
    click(editor, Tool::Text, Some(WHITE), (1060.0, 590.0));
    editor.type_text("Best week");
    editor.finish_text();
}

fn drag(editor: &mut Editor, tool: Tool, color: Option<usize>, from: (f64, f64), to: (f64, f64)) {
    pick(editor, tool, color);
    let plain = Modifiers::default();
    editor.pointer_down(from.into(), plain);
    editor.pointer_move(to.into(), plain);
    editor.pointer_up(to.into(), plain);
}

fn click(editor: &mut Editor, tool: Tool, color: Option<usize>, at: (f64, f64)) {
    pick(editor, tool, color);
    let plain = Modifiers::default();
    editor.pointer_down(at.into(), plain);
    editor.pointer_up(at.into(), plain);
}

fn pick(editor: &mut Editor, tool: Tool, color: Option<usize>) {
    editor.set_tool(tool);
    if let Some(color) = color {
        editor.set_color(color);
    }
}
