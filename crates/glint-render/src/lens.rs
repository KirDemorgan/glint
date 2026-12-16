use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use vello::kurbo::{Affine, Circle, Point, Rect, Stroke};
use vello::peniko::{Blob, Color, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use vello::{AaConfig, RenderParams, Scene};

use crate::frozen::{FULLSCREEN_VERTEX, bind_group_layout, run_fullscreen_pass, uniform_entry};
use crate::{ChromeRenderer, Gpu, RenderError, Result};

/// Vello reads override images in this format and renders into storage textures of it.
const LAYER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// How far from the centre, relative to the radius, the rim of the drop looks: past its own edge,
/// so the glass seems to bend the surroundings in rather than cut them off.
const EDGE_REACH: f64 = 1.25;
/// Width of the curved rim, as a fraction of the radius; inside it the glass is flat.
const BEZEL: f64 = 0.34;
/// Widest frost on the rim and the spread between red and blue there, in logical pixels.
const RIM_BLUR: f64 = 2.6;
const RIM_DISPERSION: f64 = 0.07;

const LENS_SHADER: &str = r"
struct Lens {
    center: vec2<f32>,
    radius: f32,
    zoom: f32,
    origin: vec2<f32>,
    reach_origin: vec2<f32>,
    reach_size: vec2<f32>,
    scale: f32,
    edge_gain: f32,
    bezel: f32,
    blur: f32,
    dispersion: f32,
    _padding: f32,
}

@group(0) @binding(0) var under: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var<uniform> lens: Lens;

const LIGHT: vec2<f32> = vec2<f32>(-0.42, -0.907);

// A golden-angle disk: eight taps spread evenly enough for a soft frost without banding.
const DISK = array<vec2<f32>, 8>(
    vec2<f32>(0.35, 0.0),
    vec2<f32>(-0.45, 0.41),
    vec2<f32>(0.08, -0.74),
    vec2<f32>(0.55, 0.62),
    vec2<f32>(-0.92, -0.15),
    vec2<f32>(0.86, -0.43),
    vec2<f32>(-0.37, 0.93),
    vec2<f32>(-0.48, -0.88),
);

// What lies under the glass at an image point; blank areas read as white paper.
fn under_at(p: vec2<f32>) -> vec4<f32> {
    let uv = (p - lens.reach_origin) / lens.reach_size;
    let color = textureSampleLevel(under, smooth_sampler, uv, 0.0);
    return vec4<f32>(mix(vec3<f32>(1.0), color.rgb, color.a), 1.0);
}

// Where light through the glass at offset `d` from the centre comes from. The middle magnifies
// evenly; across the rim the surface curves away and pulls in more and more of the
// surroundings, which is what makes the drop read as thick glass.
fn refracted(d: vec2<f32>, rim: f32, spread: f32) -> vec2<f32> {
    let bend = 1.0 + lens.edge_gain * (1.0 + spread) * rim * rim;
    return lens.center + d / lens.zoom * bend;
}

fn frosted(p: vec2<f32>, radius: f32) -> vec4<f32> {
    var sum = under_at(p);
    for (var i = 0; i < 8; i++) {
        sum += under_at(p + DISK[i] * radius);
    }
    return sum / 9.0;
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = lens.origin + position.xy;
    let d = p - lens.center;
    let r = length(d);
    let coverage = clamp(lens.radius - r + 0.5, 0.0, 1.0);
    if (coverage <= 0.0) {
        return vec4<f32>(0.0);
    }
    let n = r / lens.radius;
    let dir = d / max(r, 1e-4);
    let rim = clamp((n - (1.0 - lens.bezel)) / lens.bezel, 0.0, 1.0);
    let blur = lens.blur * rim * rim;

    let red = frosted(refracted(d, rim, -lens.dispersion), blur).r;
    let green = frosted(refracted(d, rim, 0.0), blur).g;
    let blue = frosted(refracted(d, rim, lens.dispersion), blur).b;
    var color = vec3<f32>(red, green, blue);

    let toward_light = dot(dir, LIGHT);
    let lit = max(toward_light, 0.0);
    let away = max(-toward_light, 0.0);

    // The rim catches light on the lit side and falls into shade on the other.
    color *= 1.0 - 0.16 * rim * rim * rim * (0.35 + away);
    color += vec3<f32>(0.10 * rim * rim * lit);

    let near_edge = 1.0 - smoothstep(0.975, 1.0, n);
    let crescent = pow(lit, 5.0) * smoothstep(0.74, 0.95, n) * near_edge;
    let caustic = pow(away, 4.0) * smoothstep(0.82, 0.97, n) * near_edge;
    let sheen = 1.0 - smoothstep(-0.95, 0.15, d.y / lens.radius);
    let glare = clamp(0.7 * crescent + 0.3 * caustic + 0.09 * sheen, 0.0, 1.0);
    color += (vec3<f32>(1.0) - color) * glare;

    let width = 1.1 * lens.scale;
    let shade = smoothstep(lens.radius - 4.0 * width, lens.radius - 2.0 * width, r)
        * (1.0 - smoothstep(lens.radius - 1.6 * width, lens.radius - 0.8 * width, r));
    color *= 1.0 - 0.12 * shade;
    let edge = smoothstep(lens.radius - width - 1.0, lens.radius - 0.4 * width, r);
    color = mix(color, vec3<f32>(1.0), edge * (0.32 + 0.5 * lit + 0.18 * away));

    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)) * coverage, coverage);
}
";

/// A drop of liquid glass that magnifies what lies under it. Everything is in image pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassLens {
    pub center: Point,
    pub radius: f64,
    /// Magnification in the flat middle of the drop.
    pub zoom: f64,
    /// Display scale of the image, which sets the width of the rim's details.
    pub scale: f64,
}

impl GlassLens {
    /// The pixel-aligned square the drop is rendered into. Its size depends only on the radius,
    /// so moving the drop reuses the same textures.
    #[must_use]
    pub fn frame(&self) -> Rect {
        aligned_square(self.center, self.radius.max(1.0).ceil() + 2.0)
    }

    /// The pixel-aligned area the glass gathers light from.
    #[must_use]
    pub fn reach(&self) -> Rect {
        let extent =
            self.radius.max(1.0) * EDGE_REACH + (RIM_BLUR + 2.0 * RIM_DISPERSION) * self.scale;
        aligned_square(self.center, extent.ceil() + 2.0)
    }

    /// How much farther than the flat middle the rim reaches, so that its outer edge shows
    /// what lies [`EDGE_REACH`] radii from the centre at any zoom.
    #[must_use]
    pub fn edge_gain(&self) -> f64 {
        (EDGE_REACH * self.zoom.max(1.0) - 1.0).max(0.0)
    }

    /// Where the glass at `point` gathers its light from, for the middle (green) channel.
    #[must_use]
    pub fn refract(&self, point: Point) -> Point {
        let offset = point - self.center;
        let n = offset.hypot() / self.radius.max(1.0);
        let rim = ((n - (1.0 - BEZEL)) / BEZEL).clamp(0.0, 1.0);
        let bend = 1.0 + self.edge_gain() * rim * rim;
        self.center + offset / self.zoom.max(1.0) * bend
    }

    /// Adds the drop to `scene`: its shadow, the rendered glass of `layer` and a hairline that
    /// keeps it apart from light backgrounds. `view` maps image pixels to the scene.
    pub fn draw(&self, scene: &mut Scene, view: Affine, layer: &LensLayer) {
        let radius = self.radius;
        let disc = Rect::from_center_size(self.center, (radius * 2.0, radius * 2.0));
        scene.draw_blurred_rounded_rect(
            view * Affine::translate((0.0, radius * 0.09)),
            disc,
            Color::from_rgba8(0, 0, 0, 72),
            radius,
            radius * 0.14,
        );
        scene.draw_blurred_rounded_rect(
            view * Affine::translate((0.0, radius * 0.015)),
            disc,
            Color::from_rgba8(0, 0, 0, 60),
            radius,
            (radius * 0.025).max(self.scale),
        );
        let frame = self.frame();
        scene.draw_image(
            &ImageBrush::new(layer.image.clone()),
            view * Affine::translate((frame.x0, frame.y0)),
        );
        scene.stroke(
            &Stroke::new(0.75 * self.scale),
            view,
            Color::from_rgba8(0, 0, 0, 34),
            None,
            &Circle::new(self.center, radius + 0.375 * self.scale),
        );
    }

    fn uniform(&self) -> LensUniform {
        let frame = self.frame();
        let reach = self.reach();
        LensUniform {
            center: [self.center.x as f32, self.center.y as f32],
            radius: self.radius.max(1.0) as f32,
            zoom: self.zoom.max(1.0) as f32,
            origin: [frame.x0 as f32, frame.y0 as f32],
            reach_origin: [reach.x0 as f32, reach.y0 as f32],
            reach_size: [reach.width() as f32, reach.height() as f32],
            scale: self.scale as f32,
            edge_gain: self.edge_gain() as f32,
            bezel: BEZEL as f32,
            blur: (RIM_BLUR * self.scale) as f32,
            dispersion: RIM_DISPERSION as f32,
            _padding: 0.0,
        }
    }
}

/// A square of whole pixels, `half` pixels each way from the pixel that holds `center`.
fn aligned_square(center: Point, half: f64) -> Rect {
    let (x, y) = (center.x.floor(), center.y.floor());
    Rect::new(x - half, y - half, x + half, y + half)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LensUniform {
    center: [f32; 2],
    radius: f32,
    zoom: f32,
    origin: [f32; 2],
    reach_origin: [f32; 2],
    reach_size: [f32; 2],
    scale: f32,
    edge_gain: f32,
    bezel: f32,
    blur: f32,
    dispersion: f32,
    _padding: f32,
}

/// The GPU side of one drop: what lies under it and the glass rendered from that. Kept between
/// frames and redrawn only when the drop or what is under it changes.
#[derive(Debug)]
pub struct LensLayer {
    under: wgpu::TextureView,
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
    params: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    image: ImageData,
    sizes: (u32, u32),
}

impl LensLayer {
    /// The rendered glass, usable only in scenes drawn by the [`ChromeRenderer`] that made it.
    #[must_use]
    pub fn image(&self) -> &ImageData {
        &self.image
    }
}

#[derive(Debug)]
pub(crate) struct LensPipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl LensPipeline {
    fn new(device: &wgpu::Device) -> Self {
        let layout = bind_group_layout(
            device,
            "glass lens",
            &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                uniform_entry(2),
            ],
        );
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("glass lens"),
            source: wgpu::ShaderSource::Wgsl(format!("{FULLSCREEN_VERTEX}{LENS_SHADER}").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("glass lens"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("glass lens"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: LAYER_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("glass lens"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        Self {
            pipeline,
            layout,
            sampler,
        }
    }

    fn layer(&self, device: &wgpu::Device, sizes: (u32, u32)) -> LensLayer {
        let texture = |label, side: u32, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: LAYER_FORMAT,
                usage,
                view_formats: &[],
            })
        };
        let under = texture(
            "under the lens",
            sizes.1,
            wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&wgpu::TextureViewDescriptor::default());
        let output = texture(
            "glass lens",
            sizes.0,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let output_view = output.create_view(&wgpu::TextureViewDescriptor::default());
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glass lens"),
            size: std::mem::size_of::<LensUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glass lens"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&under),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: params.as_entire_binding(),
                },
            ],
        });
        let image = ImageData {
            data: Blob::new(Arc::new([0u8; 0])),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::AlphaPremultiplied,
            width: sizes.0,
            height: sizes.0,
        };
        LensLayer {
            under,
            output,
            output_view,
            params,
            bind_group,
            image,
            sizes,
        }
    }
}

impl ChromeRenderer {
    /// Renders the glass of `lens` over `under`, a scene in image pixels of what lies beneath
    /// it. `layer` is the drop's previous layer, whose textures are reused when the drop kept
    /// its size.
    pub fn render_lens(
        &mut self,
        gpu: &Gpu,
        layer: Option<LensLayer>,
        lens: &GlassLens,
        under: &Scene,
    ) -> Result<LensLayer> {
        let pipeline = self
            .lens
            .get_or_insert_with(|| LensPipeline::new(&gpu.device));
        let (frame, reach) = (lens.frame(), lens.reach());
        let sizes = (frame.width() as u32, reach.width() as u32);
        let layer = match layer {
            Some(layer) if layer.sizes == sizes => {
                self.renderer.mark_override_image_dirty(&layer.image);
                layer
            }
            stale => {
                if let Some(stale) = stale {
                    self.renderer.override_image(&stale.image, None);
                }
                let layer = pipeline.layer(&gpu.device, sizes);
                self.renderer.override_image(
                    &layer.image,
                    Some(wgpu::TexelCopyTextureInfoBase {
                        texture: layer.output.clone(),
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    }),
                );
                layer
            }
        };

        let mut local = Scene::new();
        local.append(under, Some(Affine::translate((-reach.x0, -reach.y0))));
        self.renderer
            .render_to_texture(
                &gpu.device,
                &gpu.queue,
                &local,
                &layer.under,
                &RenderParams {
                    base_color: Color::TRANSPARENT,
                    width: sizes.1,
                    height: sizes.1,
                    antialiasing_method: AaConfig::Area,
                },
            )
            .map_err(|error| RenderError::Vector(error.to_string()))?;

        gpu.queue
            .write_buffer(&layer.params, 0, bytemuck::bytes_of(&lens.uniform()));
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("glass lens"),
            });
        run_fullscreen_pass(
            &mut encoder,
            "glass lens",
            &layer.output_view,
            &pipeline.pipeline,
            &layer.bind_group,
        );
        gpu.queue.submit([encoder.finish()]);
        Ok(layer)
    }

    /// Frees a drop's textures once it is gone from the document.
    pub fn release_lens(&mut self, layer: LensLayer) {
        let LensLayer { image, .. } = layer;
        self.renderer.override_image(&image, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lens(center: (f64, f64), radius: f64, zoom: f64) -> GlassLens {
        GlassLens {
            center: center.into(),
            radius,
            zoom,
            scale: 1.0,
        }
    }

    #[test]
    fn the_frame_is_pixel_aligned_and_keeps_its_size_as_the_drop_moves() {
        let here = lens((100.4, 50.9), 30.2, 2.0).frame();
        let there = lens((260.7, 10.1), 30.2, 2.0).frame();
        assert_eq!(here, Rect::new(67.0, 17.0, 133.0, 83.0));
        assert_eq!(here.size(), there.size());
        assert!(here.contains(Point::new(100.4 - 30.2, 50.9 + 30.2)));
    }

    #[test]
    fn the_reach_covers_everything_the_rim_gathers_light_from() {
        let drop = lens((200.0, 200.0), 80.0, 3.0);
        let reach = drop.reach();
        assert_eq!(reach.center(), Point::new(200.0, 200.0));
        let rim = drop.refract(Point::new(280.0, 200.0));
        assert!(
            (rim.x - (200.0 + 80.0 * EDGE_REACH)).abs() < 1e-9,
            "{rim:?}"
        );
        assert!(reach.inflate(-RIM_BLUR, -RIM_BLUR).contains(rim));
    }

    #[test]
    fn the_middle_magnifies_evenly_and_the_rim_pulls_the_surroundings_in() {
        let drop = lens((0.0, 0.0), 100.0, 2.0);
        assert_eq!(drop.refract(Point::ZERO), Point::ZERO);
        assert_eq!(drop.refract(Point::new(0.0, 40.0)), Point::new(0.0, 20.0));
        assert_eq!(drop.refract(Point::new(-60.0, 0.0)), Point::new(-30.0, 0.0));
        let distances: Vec<f64> = (66..=100)
            .map(|r| drop.refract(Point::new(f64::from(r), 0.0)).x)
            .collect();
        assert!(
            distances.windows(2).all(|pair| pair[1] > pair[0]),
            "no folds"
        );
        let steps: Vec<f64> = distances.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(
            steps.windows(2).all(|pair| pair[1] >= pair[0]),
            "stronger towards the edge"
        );
    }

    #[test]
    fn a_drop_without_magnification_still_bends_at_the_rim() {
        let flat = lens((0.0, 0.0), 50.0, 0.5);
        assert_eq!(flat.refract(Point::new(10.0, 0.0)), Point::new(10.0, 0.0));
        assert!((flat.edge_gain() - (EDGE_REACH - 1.0)).abs() < 1e-12);
        assert!(lens((0.0, 0.0), 50.0, 4.0).edge_gain() > flat.edge_gain());
    }
}
