use bytemuck::{Pod, Zeroable};
use glint_capture::Frame;

use crate::{Gpu, TARGET_FORMAT};

/// Format vello renders the overlay layer in; it stores straight (not premultiplied) alpha.
const OVERLAY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The backdrop behind glass is blurred at this fraction of the frame's resolution; the blur
/// radius is far larger than the detail lost.
const BACKDROP_DOWNSCALE: u32 = 4;
/// Upper bound on the blur kernel half-width in backdrop texels.
const MAX_KERNEL_RADIUS: i32 = 48;

/// Most glass panes one frame can carry.
pub const MAX_GLASS_PANES: usize = 8;

pub(crate) const FULLSCREEN_VERTEX: &str = r"
@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}
";

const COMPOSITE_SHADER: &str = r"
struct Pane {
    rect: vec4<f32>,
    // x: corner radius, y: opacity
    shape: vec4<f32>,
}

struct Params {
    dim: f32,
    pane_count: u32,
    _padding: vec2<f32>,
    panes: array<Pane, 8>,
}

@group(0) @binding(0) var frame: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: Params;
@group(0) @binding(2) var overlay: texture_2d<f32>;
@group(0) @binding(3) var backdrop: texture_2d<f32>;
@group(0) @binding(4) var smooth_sampler: sampler;

fn pane_coverage(p: vec2<f32>, pane: Pane) -> f32 {
    let center = (pane.rect.xy + pane.rect.zw) * 0.5;
    let half_size = (pane.rect.zw - pane.rect.xy) * 0.5;
    let radius = min(pane.shape.x, min(half_size.x, half_size.y));
    let q = abs(p - center) - half_size + radius;
    let distance = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
    return clamp(0.5 - distance, 0.0, 1.0) * pane.shape.y;
}

// CSS saturate(170%), which keeps frosted glass from looking washed out.
fn saturate_color(color: vec3<f32>) -> vec3<f32> {
    let luma = dot(color, vec3<f32>(0.2126, 0.7152, 0.0722));
    return clamp(mix(vec3<f32>(luma), color, 1.7), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let last = vec2<i32>(textureDimensions(frame)) - 1;
    let texel = min(vec2<i32>(position.xy), last);
    var color = textureLoad(frame, texel, 0).rgb;

    var glass = 0.0;
    for (var i = 0u; i < params.pane_count; i++) {
        glass = max(glass, pane_coverage(position.xy, params.panes[i]));
    }
    if (glass > 0.0) {
        let uv = position.xy / vec2<f32>(textureDimensions(frame));
        let frosted = saturate_color(textureSampleLevel(backdrop, smooth_sampler, uv, 0.0).rgb);
        color = mix(color, frosted, glass);
    }

    let base = color * (1.0 - params.dim);
    let layer = textureLoad(overlay, texel, 0);
    return vec4<f32>(mix(base, layer.rgb, layer.a), 1.0);
}
";

const DOWNSAMPLE_SHADER: &str = r"
@group(0) @binding(0) var source: texture_2d<f32>;

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let last = vec2<i32>(textureDimensions(source)) - 1;
    let origin = vec2<i32>(position.xy) * 4;
    var sum = vec3<f32>(0.0);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            sum += textureLoad(source, min(origin + vec2<i32>(x, y), last), 0).rgb;
        }
    }
    return vec4<f32>(sum / 16.0, 1.0);
}
";

const BLUR_SHADER: &str = r"
struct Blur {
    direction: vec2<i32>,
    radius: i32,
    sigma: f32,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> blur: Blur;

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let last = vec2<i32>(textureDimensions(source)) - 1;
    let center = vec2<i32>(position.xy);
    var sum = vec3<f32>(0.0);
    var weight_sum = 0.0;
    for (var i = -blur.radius; i <= blur.radius; i++) {
        let offset = f32(i);
        let weight = exp(-(offset * offset) / (2.0 * blur.sigma * blur.sigma));
        let texel = clamp(center + blur.direction * i, vec2<i32>(0), last);
        sum += textureLoad(source, texel, 0).rgb * weight;
        weight_sum += weight;
    }
    return vec4<f32>(sum / weight_sum, 1.0);
}
";

/// A rounded rectangle, in the frame's physical pixels, through which the frame shows frosted:
/// blurred and saturated, the way translucent panels read on macOS and Windows 11.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassPane {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub radius: f32,
    /// How strongly the frost shows, `0.0..=1.0`; follows the panel's fade.
    pub opacity: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PaneUniform {
    rect: [f32; 4],
    shape: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    dim: f32,
    pane_count: u32,
    _padding: [f32; 2],
    panes: [PaneUniform; MAX_GLASS_PANES],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurParams {
    direction: [i32; 2],
    radius: i32,
    sigma: f32,
}

/// A captured monitor image uploaded to the GPU, ready to be drawn by [`FrozenFrameRenderer`].
#[derive(Debug)]
pub struct FrozenFrame {
    bind_group: wgpu::BindGroup,
    params: wgpu::Buffer,
    overlay: wgpu::TextureView,
}

impl FrozenFrame {
    /// The transparent layer composited over the frame, drawn by [`crate::ChromeRenderer`].
    #[must_use]
    pub fn overlay_view(&self) -> &wgpu::TextureView {
        &self.overlay
    }
}

/// Draws a frozen desktop image pixel for pixel, darkened by a uniform dim and frosted under
/// glass panes.
#[derive(Debug)]
pub struct FrozenFrameRenderer {
    composite: wgpu::RenderPipeline,
    composite_layout: wgpu::BindGroupLayout,
    downsample: wgpu::RenderPipeline,
    downsample_layout: wgpu::BindGroupLayout,
    blur: wgpu::RenderPipeline,
    blur_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl FrozenFrameRenderer {
    #[must_use]
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let composite_layout = bind_group_layout(
            device,
            "frozen frame",
            &[
                texture_entry(0),
                uniform_entry(1),
                texture_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        );
        let downsample_layout =
            bind_group_layout(device, "backdrop downsample", &[texture_entry(0)]);
        let blur_layout = bind_group_layout(
            device,
            "backdrop blur",
            &[texture_entry(0), uniform_entry(1)],
        );
        Self {
            composite: pipeline(device, "frozen frame", COMPOSITE_SHADER, &composite_layout),
            downsample: pipeline(
                device,
                "backdrop downsample",
                DOWNSAMPLE_SHADER,
                &downsample_layout,
            ),
            blur: pipeline(device, "backdrop blur", BLUR_SHADER, &blur_layout),
            composite_layout,
            downsample_layout,
            blur_layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("backdrop"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..wgpu::SamplerDescriptor::default()
            }),
        }
    }

    /// Uploads a captured frame and prepares its frosted backdrop, blurred with a Gaussian of
    /// `blur_sigma` physical pixels. The GPU resources live as long as the [`FrozenFrame`].
    #[must_use]
    pub fn upload(&self, gpu: &Gpu, frame: &Frame, blur_sigma: f32) -> FrozenFrame {
        use wgpu::util::DeviceExt;

        let size = wgpu::Extent3d {
            width: frame.width,
            height: frame.height,
            depth_or_array_layers: 1,
        };
        let texture = gpu.device.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: Some("frozen frame"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: TARGET_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &frame.pixels,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let backdrop = self.blur_backdrop(gpu, &view, size, blur_sigma);
        let params = gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("frozen frame params"),
                contents: bytemuck::bytes_of(&Params::new(0.0, &[])),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        let overlay = gpu
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("overlay layer"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: OVERLAY_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frozen frame"),
            layout: &self.composite_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&overlay),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&backdrop),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        FrozenFrame {
            bind_group,
            params,
            overlay,
        }
    }

    /// Records a pass that fills `target` with the frame, frosted under `glass` and darkened by
    /// `dim` in `0.0..=1.0`. Panes past [`MAX_GLASS_PANES`] are ignored.
    pub fn draw(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        frame: &FrozenFrame,
        dim: f32,
        glass: &[GlassPane],
    ) {
        gpu.queue.write_buffer(
            &frame.params,
            0,
            bytemuck::bytes_of(&Params::new(dim.clamp(0.0, 1.0), glass)),
        );
        run_fullscreen_pass(
            encoder,
            "frozen frame",
            target,
            &self.composite,
            &frame.bind_group,
        );
    }

    /// Downsamples the frame and blurs it in two separable passes.
    fn blur_backdrop(
        &self,
        gpu: &Gpu,
        frame: &wgpu::TextureView,
        size: wgpu::Extent3d,
        blur_sigma: f32,
    ) -> wgpu::TextureView {
        use wgpu::util::DeviceExt;

        let small = wgpu::Extent3d {
            width: size.width.div_ceil(BACKDROP_DOWNSCALE),
            height: size.height.div_ceil(BACKDROP_DOWNSCALE),
            depth_or_array_layers: 1,
        };
        let target = |label| {
            gpu.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: small,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: TARGET_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let (downsampled, across, backdrop) = (
            target("backdrop"),
            target("backdrop blur"),
            target("backdrop"),
        );

        #[expect(clippy::cast_precision_loss, reason = "the downscale factor is 4")]
        let sigma = (blur_sigma / BACKDROP_DOWNSCALE as f32).max(0.5);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "bounded by MAX_KERNEL_RADIUS before the cast"
        )]
        let radius = (sigma * 3.0).ceil().min(MAX_KERNEL_RADIUS as f32) as i32;
        let blur_pass = |source: &wgpu::TextureView, direction: [i32; 2]| {
            let params = gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("backdrop blur"),
                    contents: bytemuck::bytes_of(&BlurParams {
                        direction,
                        radius,
                        sigma,
                    }),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("backdrop blur"),
                layout: &self.blur_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: params.as_entire_binding(),
                    },
                ],
            })
        };
        let downsample = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("backdrop downsample"),
            layout: &self.downsample_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(frame),
            }],
        });

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("backdrop"),
            });
        run_fullscreen_pass(
            &mut encoder,
            "backdrop downsample",
            &downsampled,
            &self.downsample,
            &downsample,
        );
        run_fullscreen_pass(
            &mut encoder,
            "backdrop blur",
            &across,
            &self.blur,
            &blur_pass(&downsampled, [1, 0]),
        );
        run_fullscreen_pass(
            &mut encoder,
            "backdrop blur",
            &backdrop,
            &self.blur,
            &blur_pass(&across, [0, 1]),
        );
        gpu.queue.submit([encoder.finish()]);
        backdrop
    }
}

impl Params {
    fn new(dim: f32, glass: &[GlassPane]) -> Self {
        let mut panes = [PaneUniform::zeroed(); MAX_GLASS_PANES];
        let used = glass.len().min(MAX_GLASS_PANES);
        for (slot, pane) in panes.iter_mut().zip(&glass[..used]) {
            *slot = PaneUniform {
                rect: [pane.left, pane.top, pane.right, pane.bottom],
                shape: [pane.radius, pane.opacity.clamp(0.0, 1.0), 0.0, 0.0],
            };
        }
        Self {
            dim,
            #[expect(clippy::cast_possible_truncation, reason = "at most MAX_GLASS_PANES")]
            pane_count: used as u32,
            _padding: [0.0; 2],
            panes,
        }
    }
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub(crate) fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(crate) fn bind_group_layout(
    device: &wgpu::Device,
    label: &str,
    entries: &[wgpu::BindGroupLayoutEntry],
) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries,
    })
}

fn pipeline(
    device: &wgpu::Device,
    label: &str,
    fragment: &str,
    layout: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(format!("{FULLSCREEN_VERTEX}{fragment}").into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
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
                format: TARGET_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

pub(crate) fn run_fullscreen_pass(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[]);
    pass.draw(0..3, 0..1);
}
