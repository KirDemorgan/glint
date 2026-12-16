use glint_capture::Frame;
use glint_platform::{MonitorId, Rect};
use glint_render::{FrozenFrameRenderer, Gpu, TARGET_FORMAT};

const WIDTH: u32 = 70;
const HEIGHT: u32 = 3;

fn checker() -> Frame {
    let pixels = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).flat_map(move |x| [(x * 3) as u8, (y * 80) as u8, 200, 255]))
        .collect();
    Frame {
        monitor: MonitorId(1),
        bounds: Rect::new(0, 0, WIDTH as i32, HEIGHT as i32),
        width: WIDTH,
        height: HEIGHT,
        pixels,
    }
}

fn render(dim: f32) -> Vec<u8> {
    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let renderer = FrozenFrameRenderer::new(&gpu);
    let source = checker();
    let frozen = renderer.upload(&gpu, &source);

    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let padded_row = (WIDTH * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(padded_row * HEIGHT),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    renderer.draw(&gpu, &mut encoder, &view, &frozen, dim);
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
        target.size(),
    );
    gpu.queue.submit([encoder.finish()]);

    readback.slice(..).map_async(wgpu::MapMode::Read, |result| {
        result.expect("readback buffer maps");
    });
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let mapped = readback.slice(..).get_mapped_range().unwrap();
    mapped
        .chunks_exact(padded_row as usize)
        .flat_map(|row| row[..(WIDTH * 4) as usize].to_vec())
        .collect()
}

#[test]
fn undimmed_frame_is_reproduced_pixel_for_pixel() {
    assert_eq!(render(0.0), checker().pixels);
}

#[test]
fn dim_darkens_color_in_gamma_space_and_keeps_alpha_opaque() {
    let source = checker().pixels;
    let dimmed = render(0.22);
    for (out, original) in dimmed
        .as_chunks::<4>()
        .0
        .iter()
        .zip(source.as_chunks::<4>().0)
    {
        for channel in 0..3 {
            let expected = f32::from(original[channel]) * 0.78;
            assert!(
                (f32::from(out[channel]) - expected).abs() <= 1.0,
                "{out:?} vs {original:?}"
            );
        }
        assert_eq!(out[3], 255);
    }
}

#[test]
fn out_of_range_dim_is_clamped() {
    assert!(
        render(3.0)
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[..3] == [0, 0, 0])
    );
    assert_eq!(render(-1.0), checker().pixels);
}
