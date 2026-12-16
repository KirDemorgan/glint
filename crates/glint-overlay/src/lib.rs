//! The full-screen capture overlay: one window per monitor showing the frozen desktop.

mod window;

use glint_capture::Frame;
use glint_platform::{Monitor, Point, WindowId};
use glint_render::{FrozenFrame, FrozenFrameRenderer, Gpu};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, TranslateMessage,
};

use window::OverlayWindow;

/// Opacity of the black layer over the frozen desktop.
pub const DIM: f32 = 0.22;

/// Errors returned while opening the overlay.
#[derive(Debug, thiserror::Error)]
pub enum OverlayError {
    #[error("Windows API call `{call}` failed")]
    Win32 {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error("cannot register the overlay window class: {0}")]
    ClassRegistration(String),
    #[error(transparent)]
    Render(#[from] glint_render::RenderError),
    #[error("the GPU surface was lost while presenting")]
    SurfaceLost,
    #[error("got {frames} frozen frames for {monitors} monitors")]
    FrameCountMismatch { monitors: usize, frames: usize },
}

pub type Result<T> = std::result::Result<T, OverlayError>;

pub(crate) trait Win32Context<T> {
    fn context(self, call: &'static str) -> Result<T>;
}

impl<T> Win32Context<T> for windows::core::Result<T> {
    fn context(self, call: &'static str) -> Result<T> {
        self.map_err(|source| OverlayError::Win32 { call, source })
    }
}

/// One monitor's share of the overlay. Field order matters: the surface must be dropped before
/// the window it presents to.
#[derive(Debug)]
struct Screen {
    surface: wgpu::Surface<'static>,
    frozen: FrozenFrame,
    monitor: Monitor,
    window: OverlayWindow,
}

/// The overlay across every monitor. Dropping it closes all its windows.
#[derive(Debug)]
pub struct Overlay {
    screens: Vec<Screen>,
}

impl Overlay {
    /// Opens the overlay and shows the frozen frames once they are on screen.
    ///
    /// `frames[i]` must be the capture of `monitors[i]`.
    pub fn open(
        gpu: &Gpu,
        renderer: &FrozenFrameRenderer,
        monitors: &[Monitor],
        frames: &[Frame],
    ) -> Result<Self> {
        if monitors.len() != frames.len() {
            return Err(OverlayError::FrameCountMismatch {
                monitors: monitors.len(),
                frames: frames.len(),
            });
        }
        let screens = monitors
            .iter()
            .zip(frames)
            .map(|(monitor, frame)| {
                let window = OverlayWindow::create(monitor.bounds)?;
                let (width, height) = (monitor.bounds.width(), monitor.bounds.height());
                // SAFETY: the surface is stored next to its window in `Screen` and dropped first.
                let surface = unsafe { gpu.create_window_surface(window.handle(), width, height) }?;
                Ok(Screen {
                    surface,
                    frozen: renderer.upload(gpu, frame),
                    monitor: monitor.clone(),
                    window,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let overlay = Self { screens };

        overlay.present(gpu, renderer)?;
        // SAFETY: waits for DWM to compose the presented frames before revealing the windows.
        if let Err(error) = unsafe { DwmFlush() } {
            tracing::debug!(%error, "DwmFlush failed; revealing without waiting");
        }
        for screen in &overlay.screens {
            screen.window.set_cloaked(false)?;
        }
        Ok(overlay)
    }

    /// Gives keyboard focus to the overlay on the monitor under `cursor`.
    pub fn focus_at(&self, cursor: Point) {
        if let Some(screen) = self
            .screens
            .iter()
            .find(|screen| screen.monitor.bounds.contains(cursor))
            .or(self.screens.first())
        {
            screen.window.focus();
        }
    }

    /// Handles of the overlay windows, one per monitor in the order they were given.
    #[must_use]
    pub fn window_ids(&self) -> Vec<WindowId> {
        self.screens
            .iter()
            .map(|screen| screen.window.id())
            .collect()
    }

    /// Pumps window messages until the user dismisses the overlay.
    pub fn run_until_dismissed(&self) {
        let mut message = MSG::default();
        // SAFETY: standard message loop on the thread that owns the windows; GetMessageW
        // returns 0 on WM_QUIT and -1 on error, both of which end the loop.
        unsafe {
            while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
    }

    fn present(&self, gpu: &Gpu, renderer: &FrozenFrameRenderer) -> Result<()> {
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("overlay"),
            });
        let mut outputs = Vec::with_capacity(self.screens.len());
        for screen in &self.screens {
            let (wgpu::CurrentSurfaceTexture::Success(output)
            | wgpu::CurrentSurfaceTexture::Suboptimal(output)) =
                screen.surface.get_current_texture()
            else {
                return Err(OverlayError::SurfaceLost);
            };
            let view = output
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            renderer.draw(gpu, &mut encoder, &view, &screen.frozen, DIM);
            outputs.push(output);
        }
        gpu.queue.submit([encoder.finish()]);
        for output in outputs {
            gpu.queue.present(output);
        }
        Ok(())
    }
}
