use std::time::{Duration, Instant};

use glint_platform::{MonitorId, Rect, WindowId};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{Interface, factory};

use crate::{CaptureError, Frame, Result, Win32Context};

/// How long to wait for the compositor to hand over the window's first frame.
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_millis(800);

/// Captures one window straight from the compositor: its own pixels even where other windows
/// cover it, with the transparent rounded corners Windows 11 gives it.
///
/// `bounds` is where the window is on the desktop; the result is placed there.
pub fn capture_window(window: WindowId, bounds: Rect) -> Result<Frame> {
    let _apartment = Apartment::enter();
    let (device, context) = create_device()?;
    // SAFETY: plain WinRT and COM calls on objects created above.
    unsafe {
        let dxgi: IDXGIDevice = device.cast().context("ID3D11Device as IDXGIDevice")?;
        let direct3d: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)
            .context("CreateDirect3D11DeviceFromDXGIDevice")?
            .cast()
            .context("IInspectable as IDirect3DDevice")?;
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .context("GraphicsCaptureItem factory")?;
        let item: GraphicsCaptureItem = interop
            .CreateForWindow(HWND(window.0 as *mut _))
            .context("IGraphicsCaptureItemInterop::CreateForWindow")?;
        let size = item.Size().context("GraphicsCaptureItem::Size")?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &direct3d,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            1,
            size,
        )
        .context("Direct3D11CaptureFramePool::CreateFreeThreaded")?;
        let session = pool
            .CreateCaptureSession(&item)
            .context("CreateCaptureSession")?;
        // Older builds lack these switches; the capture still works, only with a cursor or border.
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture().context("StartCapture")?;

        let started = Instant::now();
        let frame = loop {
            if let Ok(frame) = pool.TryGetNextFrame() {
                break frame;
            }
            if started.elapsed() > FIRST_FRAME_TIMEOUT {
                let _ = session.Close();
                let _ = pool.Close();
                return Err(CaptureError::NoFrame);
            }
            std::thread::sleep(Duration::from_millis(4));
        };
        let delivered = frame.ContentSize().context("ContentSize")?;
        let texture: ID3D11Texture2D = frame
            .Surface()
            .context("Direct3D11CaptureFrame::Surface")?
            .cast::<IDirect3DDxgiInterfaceAccess>()
            .context("IDirect3DSurface as IDirect3DDxgiInterfaceAccess")?
            .GetInterface()
            .context("IDirect3DDxgiInterfaceAccess::GetInterface")?;
        let pixels = read_texture(
            &device,
            &context,
            &texture,
            delivered.Width,
            delivered.Height,
        );
        let _ = frame.Close();
        let _ = session.Close();
        let _ = pool.Close();
        let (width, height, pixels) = pixels?;
        Ok(Frame {
            monitor: MonitorId(0),
            bounds: placed(bounds, width, height),
            width,
            height,
            pixels,
        })
    }
}

/// The capture's place on the desktop: anchored at the window's corner, sized to what the
/// compositor actually delivered.
fn placed(bounds: Rect, width: u32, height: u32) -> Rect {
    let width = i32::try_from(width).unwrap_or(i32::MAX);
    let height = i32::try_from(height).unwrap_or(i32::MAX);
    Rect::new(
        bounds.left,
        bounds.top,
        bounds.left.saturating_add(width),
        bounds.top.saturating_add(height),
    )
}

fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device = None;
    let mut context = None;
    // SAFETY: out-parameters for a hardware device that supports BGRA surfaces.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            Some(&raw mut context),
        )
        .context("D3D11CreateDevice")?;
    }
    device.zip(context).ok_or(CaptureError::NoFrame)
}

/// Copies the top-left `width` × `height` of `texture` into packed BGRA rows.
fn read_texture(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    texture: &ID3D11Texture2D,
    width: i32,
    height: i32,
) -> Result<(u32, u32, Vec<u8>)> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: fills `desc` for a live texture.
    unsafe { texture.GetDesc(&raw mut desc) };
    let width = u32::try_from(width).unwrap_or(0).min(desc.Width);
    let height = u32::try_from(height).unwrap_or(0).min(desc.Height);
    if width == 0 || height == 0 {
        return Err(CaptureError::NoFrame);
    }
    let staging_desc = D3D11_TEXTURE2D_DESC {
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
        ..desc
    };
    let mut staging = None;
    // SAFETY: the staging texture matches the source; it is mapped only while copying.
    unsafe {
        device
            .CreateTexture2D(&raw const staging_desc, None, Some(&raw mut staging))
            .context("CreateTexture2D")?;
        let staging = staging.ok_or(CaptureError::NoFrame)?;
        context.CopyResource(&staging, texture);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))
            .context("ID3D11DeviceContext::Map")?;
        let row = width as usize * 4;
        let mut pixels = Vec::with_capacity(row * height as usize);
        for y in 0..height as usize {
            let source = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
            pixels.extend_from_slice(std::slice::from_raw_parts(source, row));
        }
        context.Unmap(&staging, 0);
        Ok((width, height, pixels))
    }
}

/// A COM apartment for the capture's `WinRT` objects, left again only if this call entered it.
struct Apartment {
    entered: bool,
}

impl Apartment {
    fn enter() -> Self {
        // SAFETY: balanced by `CoUninitialize` in `Drop` when it succeeds.
        let entered = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        Self { entered }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.entered {
            // SAFETY: matches the successful `CoInitializeEx` above.
            unsafe { CoUninitialize() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_capture_is_anchored_at_the_window_corner() {
        let bounds = Rect::new(-1500, 400, -700, 1000);
        assert_eq!(placed(bounds, 800, 600), bounds);
        assert_eq!(placed(bounds, 810, 590), Rect::new(-1500, 400, -690, 990));
    }
}
