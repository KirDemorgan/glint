use std::num::NonZeroIsize;

use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
};

use crate::{RenderError, Result, TARGET_FORMAT};

/// The GPU device shared by every overlay window.
#[derive(Debug)]
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
    /// The adapter Windows prefers, which is the software one on a machine without a GPU.
    pub fn new() -> Result<Self> {
        Self::with_adapter(false)
    }

    /// The software adapter Windows ships, whatever hardware is present.
    pub fn software() -> Result<Self> {
        Self::with_adapter(true)
    }

    fn with_adapter(force_fallback_adapter: bool) -> Result<Self> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::DX12;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::None,
            force_fallback_adapter,
            ..Default::default()
        }))?;
        let info = adapter.get_info();
        tracing::info!(adapter = %info.name, backend = ?info.backend, "GPU selected");

        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("glint"),
                ..Default::default()
            }))?;
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
        })
    }

    /// Whether drawing happens on the processor instead of a graphics card.
    #[must_use]
    pub fn is_software(&self) -> bool {
        self.adapter.get_info().device_type == wgpu::DeviceType::Cpu
    }

    /// Creates a surface for a window and configures it to the window's physical size.
    ///
    /// # Safety
    ///
    /// `hwnd` must be a valid window that outlives the returned surface.
    pub unsafe fn create_window_surface(
        &self,
        hwnd: NonZeroIsize,
        width: u32,
        height: u32,
    ) -> Result<wgpu::Surface<'static>> {
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
            raw_window_handle: RawWindowHandle::Win32(Win32WindowHandle::new(hwnd)),
        };
        // SAFETY: the caller guarantees the window outlives the surface.
        let surface = unsafe { self.instance.create_surface_unsafe(target) }?;
        self.configure_surface(&surface, width, height)?;
        Ok(surface)
    }

    /// Sizes a window surface to `width` × `height` physical pixels, as after a resize.
    pub fn configure_surface(
        &self,
        surface: &wgpu::Surface<'_>,
        width: u32,
        height: u32,
    ) -> Result<()> {
        let mut config = surface
            .get_default_config(&self.adapter, width, height)
            .ok_or(RenderError::UnsupportedSurface)?;
        if !surface
            .get_capabilities(&self.adapter)
            .formats
            .contains(&TARGET_FORMAT)
        {
            return Err(RenderError::UnsupportedSurface);
        }
        config.format = TARGET_FORMAT;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        config.desired_maximum_frame_latency = 1;
        surface.configure(&self.device, &config);
        Ok(())
    }
}
