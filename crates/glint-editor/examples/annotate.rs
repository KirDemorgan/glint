//! Draws one of every annotation over a PNG and exports the result.
//!
//! `cargo run -p glint-editor --example annotate -- <screenshot.png> <out.png>`

use glint_capture::Frame;
use glint_editor::{Document, Editor, Modifiers, Painter, Tool};
use glint_platform::{MonitorId, Rect};
use glint_render::{ChromeRenderer, Gpu};

fn main() {
    let mut args = std::env::args().skip(1);
    let input = args.next().expect("screenshot path");
    let output = args.next().unwrap_or_else(|| "annotated.png".into());
    let rgba = image::open(&input).expect("readable image").to_rgba8();
    let (width, height) = rgba.dimensions();
    let frame = Frame {
        monitor: MonitorId(0),
        bounds: Rect::new(0, 0, width as i32, height as i32),
        width,
        height,
        pixels: rgba
            .pixels()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect(),
    };

    let (w, h) = (f64::from(width), f64::from(height));
    let mut editor = Editor::new(Document::new(width, height, 1.25));
    let drag = |editor: &mut Editor, tool, from: (f64, f64), to: (f64, f64)| {
        editor.set_tool(tool);
        let plain = Modifiers::default();
        editor.pointer_down((from.0 * w, from.1 * h).into(), plain);
        editor.pointer_move((to.0 * w, to.1 * h).into(), plain);
        editor.pointer_up((to.0 * w, to.1 * h).into(), plain);
    };
    drag(&mut editor, Tool::Arrow, (0.55, 0.15), (0.35, 0.35));
    let plain = Modifiers::default();
    editor.pointer_down((0.45 * w, 0.25 * h).into(), plain);
    editor.pointer_up((0.52 * w, 0.32 * h).into(), plain);
    editor.set_tool(editor.tool());
    editor.set_color(4);
    drag(&mut editor, Tool::Rect, (0.05, 0.05), (0.3, 0.3));
    editor.set_tool(editor.tool());
    editor.set_color(3);
    drag(&mut editor, Tool::Ellipse, (0.6, 0.6), (0.9, 0.85));
    editor.set_tool(editor.tool());
    editor.set_color(2);
    drag(&mut editor, Tool::Marker, (0.35, 0.45), (0.8, 0.52));
    editor.set_tool(editor.tool());
    editor.set_color(5);
    drag(&mut editor, Tool::Line, (0.1, 0.9), (0.5, 0.9));
    drag(&mut editor, Tool::Pixelate, (0.62, 0.05), (0.95, 0.4));
    editor.set_tool(editor.tool());
    editor.set_color(0);
    editor.set_tool(Tool::Freehand);
    editor.pointer_down((0.1 * w, 0.6 * h).into(), Modifiers::default());
    for step in 0..60 {
        let t = f64::from(step) / 60.0;
        let point = (w * (0.1 + 0.2 * t), h * (0.6 + 0.08 * (t * 12.0).sin()));
        editor.pointer_move(point.into(), Modifiers::default());
    }
    editor.pointer_up((0.3 * w, 0.6 * h).into(), Modifiers::default());
    editor.set_tool(Tool::Counter);
    for x in [0.4, 0.47, 0.54] {
        editor.pointer_down((x * w, 0.7 * h).into(), Modifiers::default());
        editor.pointer_up((x * w, 0.7 * h).into(), Modifiers::default());
    }
    editor.set_tool(Tool::Text);
    editor.set_tool(editor.tool());
    editor.set_color(6);
    editor.pointer_down((0.08 * w, 0.4 * h).into(), Modifiers::default());
    editor.type_text("Привет, Glint!");
    editor.finish_text();

    drag(&mut editor, Tool::Spotlight, (0.3, 0.25), (0.7, 0.75));
    editor.set_tool(Tool::Pixelate);
    editor.toggle_redact_style();
    drag(&mut editor, Tool::Pixelate, (0.05, 0.92), (0.25, 0.97));
    editor.set_beautify(Some(glint_editor::Beautify {
        backdrop: 3,
        ..glint_editor::Beautify::default()
    }));
    let gpu = Gpu::new().expect("GPU");
    let mut renderer = ChromeRenderer::new(&gpu).expect("renderer");
    let mut painter = Painter::new(frame);
    let image = painter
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
