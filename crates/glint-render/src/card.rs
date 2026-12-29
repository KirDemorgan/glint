use glint_capture::Frame;
use vello::kurbo::{
    Affine, BezPath, Cap, Circle, Join, Line, Point, Rect, RoundedRect, Stroke, Vec2,
};
use vello::peniko::{Blob, Color, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use vello::{AaConfig, RenderParams};

use crate::{ChromeRenderer, Gpu, RenderError, Result};

const MAX_WIDTH: f64 = 240.0;
const MAX_HEIGHT: f64 = 160.0;
const MIN_WIDTH: f64 = 66.0;
const MIN_HEIGHT: f64 = 40.0;
const RADIUS: f64 = 10.0;
const MARGIN: f64 = 20.0;
const SHADOW_SIGMA: f64 = 14.0;
const SHADOW_OFFSET: f64 = 6.0;
const CLOSE_SIZE: f64 = 22.0;
const CLOSE_INSET: f64 = 7.0;

/// Tilt of the pushpin, in radians.
const PIN_TILT: f64 = 0.6;

const PLATE: Color = Color::from_rgb8(31, 31, 33);
const SHADOW: Color = Color::from_rgba8(0, 0, 0, 82);
const INNER_EDGE: Color = Color::from_rgba8(255, 255, 255, 36);
const OUTER_EDGE: Color = Color::from_rgba8(0, 0, 0, 56);
const HOVER_SHADE: Color = Color::from_rgba8(0, 0, 0, 46);
const BUTTON_FILL: Color = Color::from_rgba8(31, 31, 33, 224);
const BUTTON_EDGE: Color = Color::from_rgba8(255, 255, 255, 52);

/// Where the parts of the preview card sit inside its window, in physical pixels.
///
/// The window is larger than the card so the card's shadow fits around it.
#[derive(Debug, Clone, PartialEq)]
pub struct CardLayout {
    pub scale: f64,
    pub window_width: u32,
    pub window_height: u32,
    pub card: Rect,
    /// Where the thumbnail is drawn; smaller than the card only for very thin captures.
    pub image: Rect,
    pub thumbnail_width: u32,
    pub thumbnail_height: u32,
    pub close: Rect,
    /// The button that keeps the capture on the screen.
    pub pin: Rect,
}

/// The part of the card under a window-local point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardPart {
    Card,
    Close,
    Pin,
}

impl CardLayout {
    /// Lays out the card for a `width` × `height` capture on a monitor with `scale`.
    #[must_use]
    pub fn new(width: u32, height: u32, scale: f64) -> Self {
        let (width, height) = (f64::from(width.max(1)), f64::from(height.max(1)));
        let fit = (MAX_WIDTH * scale / width)
            .min(MAX_HEIGHT * scale / height)
            .min(1.0);
        let thumbnail_width = (width * fit).round().max(1.0);
        let thumbnail_height = (height * fit).round().max(1.0);
        let card_width = thumbnail_width.max(MIN_WIDTH * scale).round();
        let card_height = thumbnail_height.max(MIN_HEIGHT * scale).round();

        let pad = ((SHADOW_SIGMA * 2.5 + SHADOW_OFFSET) * scale).ceil();
        let card = Rect::new(pad, pad, pad + card_width, pad + card_height);
        let image = Rect::from_center_size(card.center(), (thumbnail_width, thumbnail_height));
        let image = Rect::new(
            image.x0.round(),
            image.y0.round(),
            image.x0.round() + thumbnail_width,
            image.y0.round() + thumbnail_height,
        );
        let inset = CLOSE_INSET * scale;
        let close = Rect::new(
            card.x0 + inset,
            card.y0 + inset,
            card.x0 + inset + CLOSE_SIZE * scale,
            card.y0 + inset + CLOSE_SIZE * scale,
        );
        let pin = close + Vec2::new(card.x1 - inset - close.x1, 0.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "sizes are small positive pixel counts"
        )]
        let to_px = |v: f64| v as u32;
        Self {
            scale,
            window_width: to_px(card.x1 + pad),
            window_height: to_px(card.y1 + pad),
            card,
            image,
            thumbnail_width: to_px(thumbnail_width),
            thumbnail_height: to_px(thumbnail_height),
            close,
            pin,
        }
    }

    /// Top-left corner of the window that puts the card `MARGIN` away from the bottom-right
    /// corner of `work_area`.
    #[must_use]
    pub fn resting_origin(&self, work_area: glint_platform::Rect) -> (i32, i32) {
        let margin = MARGIN * self.scale;
        let x = f64::from(work_area.right) - margin - self.card.x1;
        let y = f64::from(work_area.bottom) - margin - self.card.y1;
        #[expect(clippy::cast_possible_truncation, reason = "desktop coordinates")]
        (x.round() as i32, y.round() as i32)
    }

    /// The part of the card at a window-local point; the shadow around it is not part of it.
    #[must_use]
    pub fn hit(&self, x: f64, y: f64) -> Option<CardPart> {
        let point = Point::new(x, y);
        let is_on = |button: Rect| point.distance(button.center()) <= button.width() / 2.0;
        if is_on(self.close) {
            return Some(CardPart::Close);
        }
        if is_on(self.pin) {
            return Some(CardPart::Pin);
        }
        self.card.contains(point).then_some(CardPart::Card)
    }
}

/// A capture shrunk to the size the card shows it at, in straight-alpha BGRA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Thumbnail {
    /// Shrinks `frame` to `width` × `height` by averaging the source pixels each target pixel
    /// covers, which keeps text and thin lines legible where plain sampling would alias.
    #[must_use]
    pub fn of(frame: &Frame, width: u32, height: u32) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let source_row = frame.width as usize * 4;
        let span = |target: u32, target_len: u32, source_len: u32| {
            let start = u64::from(target) * u64::from(source_len) / u64::from(target_len);
            let end = (u64::from(target + 1) * u64::from(source_len) / u64::from(target_len))
                .max(start + 1)
                .min(u64::from(source_len));
            #[expect(
                clippy::cast_possible_truncation,
                reason = "bounded by the source size"
            )]
            (start as usize, end as usize)
        };
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for ty in 0..height {
            let (y0, y1) = span(ty, height, frame.height);
            for tx in 0..width {
                let (x0, x1) = span(tx, width, frame.width);
                let mut sum = [0u64; 4];
                for row in frame.pixels[y0 * source_row..y1 * source_row].chunks_exact(source_row) {
                    for pixel in row[x0 * 4..x1 * 4].as_chunks::<4>().0 {
                        for (total, &channel) in sum.iter_mut().zip(pixel) {
                            *total += u64::from(channel);
                        }
                    }
                }
                let count = ((y1 - y0) * (x1 - x0)) as u64;
                #[expect(clippy::cast_possible_truncation, reason = "an average of bytes")]
                pixels.extend(sum.map(|total| ((total + count / 2) / count) as u8));
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }
}

impl ChromeRenderer {
    /// Draws the preview card and reads it back as premultiplied BGRA rows, top row first,
    /// the layout a layered window takes.
    pub fn render_card(
        &mut self,
        gpu: &Gpu,
        layout: &CardLayout,
        thumbnail: &Thumbnail,
        hovered: bool,
    ) -> Result<Vec<u8>> {
        self.scene.reset();
        build_card(&mut self.scene, layout, thumbnail, hovered);

        let rgba = render_rgba(
            &mut self.renderer,
            gpu,
            &self.scene,
            layout.window_width,
            layout.window_height,
        )?;
        Ok(premultiplied_bgra(&rgba))
    }
}

fn build_card(scene: &mut vello::Scene, layout: &CardLayout, thumbnail: &Thumbnail, hovered: bool) {
    let s = layout.scale;
    let radius = RADIUS * s;
    let card = RoundedRect::from_rect(layout.card, radius);
    scene.draw_blurred_rounded_rect(
        Affine::translate((0.0, SHADOW_OFFSET * s)),
        layout.card,
        SHADOW,
        radius,
        SHADOW_SIGMA * s,
    );
    scene.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &card);
    scene.fill(Fill::NonZero, Affine::IDENTITY, PLATE, None, &layout.card);
    let image = ImageData {
        data: Blob::from(thumbnail.pixels.clone()),
        format: ImageFormat::Bgra8,
        alpha_type: ImageAlphaType::Alpha,
        width: thumbnail.width,
        height: thumbnail.height,
    };
    scene.draw_image(
        &ImageBrush::new(image),
        Affine::translate((layout.image.x0, layout.image.y0)),
    );
    if hovered {
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            HOVER_SHADE,
            None,
            &layout.card,
        );
    }
    scene.pop_layer();
    scene.stroke(
        &Stroke::new(s),
        Affine::IDENTITY,
        INNER_EDGE,
        None,
        &RoundedRect::from_rect(layout.card.inset(-0.5 * s), radius - 0.5 * s),
    );
    scene.stroke(
        &Stroke::new(s),
        Affine::IDENTITY,
        OUTER_EDGE,
        None,
        &RoundedRect::from_rect(layout.card.inset(0.5 * s), radius + 0.5 * s),
    );
    if hovered {
        draw_close_button(scene, layout.close, s);
        draw_pin_button(scene, layout.pin, s);
    }
}

fn draw_plate(scene: &mut vello::Scene, area: Rect, s: f64) {
    let circle = Circle::new(area.center(), area.width() / 2.0);
    scene.fill(Fill::NonZero, Affine::IDENTITY, BUTTON_FILL, None, &circle);
    scene.stroke(
        &Stroke::new(s),
        Affine::IDENTITY,
        BUTTON_EDGE,
        None,
        &circle,
    );
}

fn draw_pin_button(scene: &mut vello::Scene, area: Rect, s: f64) {
    draw_plate(scene, area, s);
    let place = Affine::translate(area.center().to_vec2())
        * Affine::rotate(PIN_TILT)
        * Affine::scale(area.width() / CLOSE_SIZE);
    let mut head = BezPath::new();
    head.move_to((-2.6, -5.6));
    for corner in [
        (2.6, -5.6),
        (1.9, -1.6),
        (4.0, 0.9),
        (-4.0, 0.9),
        (-1.9, -1.6),
    ] {
        head.line_to(corner);
    }
    head.close_path();
    let round = Stroke::new(1.0)
        .with_join(Join::Round)
        .with_caps(Cap::Round);
    scene.fill(Fill::NonZero, place, Color::WHITE, None, &head);
    scene.stroke(&round, place, Color::WHITE, None, &head);
    let needle = Line::new((0.0, 0.9), (0.0, 5.6));
    scene.stroke(
        &Stroke::new(1.3).with_caps(Cap::Round),
        place,
        Color::WHITE,
        None,
        &needle,
    );
}

fn draw_close_button(scene: &mut vello::Scene, area: Rect, s: f64) {
    draw_plate(scene, area, s);
    let center = area.center();
    let arm = area.width() * 0.16;
    let cross = Stroke::new(1.6 * s).with_caps(Cap::Round);
    for (dx, dy) in [(arm, arm), (arm, -arm)] {
        let line = Line::new(
            (center.x - dx, center.y - dy),
            (center.x + dx, center.y + dy),
        );
        scene.stroke(&cross, Affine::IDENTITY, Color::WHITE, None, &line);
    }
}

impl ChromeRenderer {
    /// Renders `scene` into a `width` × `height` image and reads it back as straight-alpha RGBA,
    /// top row first.
    pub fn render_rgba(
        &mut self,
        gpu: &Gpu,
        scene: &vello::Scene,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>> {
        render_rgba(&mut self.renderer, gpu, scene, width, height)
    }

    /// Renders `scene` into premultiplied BGRA rows, top row first, the layout a layered window
    /// takes.
    pub fn render_layered(
        &mut self,
        gpu: &Gpu,
        scene: &vello::Scene,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>> {
        let rgba = render_rgba(&mut self.renderer, gpu, scene, width, height)?;
        Ok(premultiplied_bgra(&rgba))
    }

    /// Renders `scene` into a vello-compatible (`Rgba8Unorm`, storage) texture view.
    pub fn render_to_view(
        &mut self,
        gpu: &Gpu,
        scene: &vello::Scene,
        view: &wgpu::TextureView,
        width: u32,
        height: u32,
    ) -> Result<()> {
        render_to_view(&mut self.renderer, gpu, scene, view, width, height)
    }
}

fn render_to_view(
    renderer: &mut vello::Renderer,
    gpu: &Gpu,
    scene: &vello::Scene,
    view: &wgpu::TextureView,
    width: u32,
    height: u32,
) -> Result<()> {
    renderer
        .render_to_texture(
            &gpu.device,
            &gpu.queue,
            scene,
            view,
            &RenderParams {
                base_color: Color::TRANSPARENT,
                width,
                height,
                antialiasing_method: AaConfig::Area,
            },
        )
        .map_err(|error| RenderError::Vector(error.to_string()))
}

fn render_rgba(
    renderer: &mut vello::Renderer,
    gpu: &Gpu,
    scene: &vello::Scene,
    width: u32,
    height: u32,
) -> Result<Vec<u8>> {
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen vector layer"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    render_to_view(renderer, gpu, scene, &view, width, height)?;
    Ok(read_texture(gpu, &target, size))
}

fn read_texture(gpu: &Gpu, texture: &wgpu::Texture, size: wgpu::Extent3d) -> Vec<u8> {
    let row = size.width * 4;
    let padded_row = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("preview card readback"),
        size: u64::from(padded_row * size.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: None,
            },
        },
        size,
    );
    gpu.queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let Ok(mapped) = buffer.slice(..).get_mapped_range() else {
        return vec![0; (row * size.height) as usize];
    };
    mapped
        .chunks_exact(padded_row as usize)
        .flat_map(|line| line[..row as usize].iter().copied())
        .collect()
}

/// Straight-alpha RGBA to the premultiplied BGRA that layered windows composite.
fn premultiplied_bgra(rgba: &[u8]) -> Vec<u8> {
    let premultiply = |channel: u8, alpha: u8| {
        let product = u16::from(channel) * u16::from(alpha) + 127;
        ((product + (product >> 8)) >> 8) as u8
    };
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| [premultiply(b, a), premultiply(g, a), premultiply(r, a), a])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::MonitorId;

    fn frame(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Frame {
        let pixels = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| pixel(x, y))
            .collect();
        Frame {
            monitor: MonitorId(1),
            bounds: glint_platform::Rect::new(0, 0, width as i32, height as i32),
            width,
            height,
            pixels,
        }
    }

    #[test]
    fn wide_capture_fits_the_width_and_keeps_its_aspect() {
        let layout = CardLayout::new(2560, 1440, 1.0);
        assert_eq!(
            (layout.thumbnail_width, layout.thumbnail_height),
            (240, 135)
        );
        assert_eq!(layout.card.size(), layout.image.size());
        assert_eq!(layout.card.x0, 41.0);
        assert_eq!(layout.window_width, 41 + 240 + 41);
    }

    #[test]
    fn tall_and_tiny_captures_respect_height_and_minimum_size() {
        let tall = CardLayout::new(1080, 1920, 1.5);
        assert_eq!(tall.thumbnail_height, 240);
        assert_eq!(tall.thumbnail_width, 135);

        let tiny = CardLayout::new(12, 8, 1.0);
        assert_eq!((tiny.thumbnail_width, tiny.thumbnail_height), (12, 8));
        assert_eq!((tiny.card.width(), tiny.card.height()), (66.0, 40.0));
        assert!(tiny.close.x1 < tiny.pin.x0, "both buttons fit");
        assert_eq!(tiny.image.center(), tiny.card.center());
    }

    #[test]
    fn rests_in_the_bottom_right_corner_of_the_work_area() {
        let layout = CardLayout::new(1920, 1080, 1.25);
        let work_area = glint_platform::Rect::new(-1920, 363, 0, 1395);
        let (x, y) = layout.resting_origin(work_area);
        let card_right = f64::from(x) + layout.card.x1;
        let card_bottom = f64::from(y) + layout.card.y1;
        assert!((card_right - (0.0 - 25.0)).abs() <= 0.5, "{card_right}");
        assert!(
            (card_bottom - (1395.0 - 25.0)).abs() <= 0.5,
            "{card_bottom}"
        );
    }

    #[test]
    fn hit_testing_finds_the_close_button_card_and_shadow() {
        let layout = CardLayout::new(800, 600, 1.0);
        let close = layout.close.center();
        assert_eq!(layout.hit(close.x, close.y), Some(CardPart::Close));
        let pin = layout.pin.center();
        assert_eq!(layout.hit(pin.x, pin.y), Some(CardPart::Pin));
        assert_eq!(
            layout.card.x1 - layout.pin.x1,
            layout.close.x0 - layout.card.x0
        );
        let middle = layout.card.center();
        assert_eq!(layout.hit(middle.x, middle.y), Some(CardPart::Card));
        assert_eq!(layout.hit(5.0, 5.0), None, "the shadow is not clickable");
        assert_eq!(
            layout.hit(layout.close.x0 + 0.5, layout.close.y0 + 0.5),
            Some(CardPart::Card),
            "the close button is round"
        );
    }

    #[test]
    fn thumbnail_averages_the_area_each_pixel_covers() {
        let source = frame(4, 2, |x, _| {
            if x % 2 == 0 {
                [0, 0, 0, 255]
            } else {
                [200, 100, 50, 255]
            }
        });
        let thumbnail = Thumbnail::of(&source, 2, 1);
        assert_eq!(thumbnail.pixels, [100, 50, 25, 255, 100, 50, 25, 255]);

        let same = Thumbnail::of(&source, 4, 2);
        assert_eq!(same.pixels, source.pixels);
        let upscaled = Thumbnail::of(&source, 8, 3);
        assert_eq!(upscaled.pixels.len(), 8 * 3 * 4);
        assert_eq!(&upscaled.pixels[4..8], &[0, 0, 0, 255]);
    }

    #[test]
    fn premultiplies_and_swaps_channels() {
        assert_eq!(
            premultiplied_bgra(&[255, 128, 0, 128, 10, 20, 30, 255, 99, 99, 99, 0]),
            [0, 64, 128, 128, 30, 20, 10, 255, 0, 0, 0, 0]
        );
    }
}
