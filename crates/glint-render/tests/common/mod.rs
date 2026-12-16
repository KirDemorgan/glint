#![allow(
    dead_code,
    reason = "each test binary uses a different subset of the helpers"
)]

use glint_capture::Frame;
use glint_platform::{MonitorId, Rect};
use glint_render::{Chrome, ChromeRenderer, FrozenFrameRenderer, GlassPane, Gpu, TARGET_FORMAT};

pub fn frame(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Frame {
    let pixels = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y))
        .collect();
    Frame {
        monitor: MonitorId(1),
        bounds: Rect::new(0, 0, width as i32, height as i32),
        width,
        height,
        pixels,
    }
}

/// Composites `source`, darkened by `dim` and optionally covered with `chrome`, and reads the
/// result back as packed BGRA.
pub fn composite(source: &Frame, dim: f32, chrome: Option<&Chrome>) -> Vec<u8> {
    composite_with_glass(source, dim, chrome, &[])
}

/// Like [`composite`], with the frame frosted under `glass`.
pub fn composite_with_glass(
    source: &Frame,
    dim: f32,
    chrome: Option<&Chrome>,
    glass: &[GlassPane],
) -> Vec<u8> {
    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let renderer = FrozenFrameRenderer::new(&gpu);
    let frozen = renderer.upload(&gpu, source, 8.0);
    if let Some(chrome) = chrome {
        ChromeRenderer::new(&gpu)
            .unwrap()
            .render(&gpu, &frozen, chrome)
            .unwrap();
    }

    let size = wgpu::Extent3d {
        width: source.width,
        height: source.height,
        depth_or_array_layers: 1,
    };
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let row = source.width * 4;
    let padded_row = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(padded_row * source.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    renderer.draw(&gpu, &mut encoder, &view, &frozen, dim, glass);
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: None,
            },
        },
        size,
    );
    gpu.queue.submit([encoder.finish()]);

    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, |result| result.expect("readback maps"));
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let mapped = readback.slice(..).get_mapped_range().unwrap();
    mapped
        .chunks_exact(padded_row as usize)
        .flat_map(|line| line[..row as usize].to_vec())
        .collect()
}

pub fn pixel(image: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * width + x) * 4) as usize;
    image[offset..offset + 4].try_into().unwrap()
}
