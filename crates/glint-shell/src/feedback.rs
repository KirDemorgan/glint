use std::sync::OnceLock;
use std::time::{Duration, Instant};

use glint_platform::Rect;
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, HBRUSH};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, LWA_ALPHA, RegisterClassExW, SW_SHOWNOACTIVATE,
    SetLayeredWindowAttributes, ShowWindow, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::{Result, ShellError, Win32Context};

const FLASH_CLASS: PCWSTR = w!("GlintFlash");
/// How long the flash takes to fade out.
pub const FLASH_TIME: Duration = Duration::from_millis(320);
const FLASH_START: f64 = 0.55;

/// The flash's opacity `elapsed` after it starts: bright at once, then easing out.
#[must_use]
pub fn flash_opacity(elapsed: Duration) -> f64 {
    let progress = (elapsed.as_secs_f64() / FLASH_TIME.as_secs_f64()).clamp(0.0, 1.0);
    FLASH_START * (1.0 - progress).powi(2)
}

unsafe extern "system" fn flash_proc(
    hwnd: HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    // SAFETY: default handling; the background brush paints the flash white.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// A white flash over a captured area. It never takes focus or clicks and fades away by itself;
/// call [`Flash::update`] from the message loop until it reports that it is done.
#[derive(Debug)]
pub struct Flash {
    hwnd: HWND,
    started: Instant,
}

impl Flash {
    pub fn show(area: Rect) -> Result<Self> {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        // SAFETY: registers the class once and creates a click-through popup on this thread.
        unsafe {
            let instance = GetModuleHandleW(None).context("GetModuleHandleW")?;
            let registered = *REGISTERED.get_or_init(|| {
                let white: HBRUSH = CreateSolidBrush(COLORREF(0x00FF_FFFF));
                let class = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(flash_proc),
                    hInstance: instance.into(),
                    hbrBackground: white,
                    lpszClassName: FLASH_CLASS,
                    ..WNDCLASSEXW::default()
                };
                RegisterClassExW(&raw const class) != 0
            });
            if !registered {
                return Err(ShellError::Win32 {
                    call: "RegisterClassExW",
                    source: windows::core::Error::from_thread(),
                });
            }
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                FLASH_CLASS,
                w!("Glint flash"),
                WS_POPUP,
                area.left,
                area.top,
                i32::try_from(area.width()).unwrap_or(i32::MAX),
                i32::try_from(area.height()).unwrap_or(i32::MAX),
                None,
                None,
                Some(instance.into()),
                None,
            )
            .context("CreateWindowExW")?;
            let flash = Self {
                hwnd,
                started: Instant::now(),
            };
            flash.set_opacity(FLASH_START);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Ok(flash)
        }
    }

    /// Fades the flash; returns `false` once it has gone.
    #[must_use]
    pub fn update(&self) -> bool {
        let elapsed = self.started.elapsed();
        self.set_opacity(flash_opacity(elapsed));
        elapsed < FLASH_TIME
    }

    fn set_opacity(&self, opacity: f64) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=255"
        )]
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        // SAFETY: sets the whole-window opacity of a layered window this value owns.
        let _ = unsafe { SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA) };
    }
}

impl Drop for Flash {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this value and this thread.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

const SAMPLE_RATE: u32 = 44_100;

/// A soft two-part mechanical shutter: a crisp click and a quieter one as the curtain returns,
/// as a 16-bit mono WAV file.
#[must_use]
pub fn shutter_sound() -> &'static [u8] {
    static SOUND: OnceLock<Vec<u8>> = OnceLock::new();
    SOUND.get_or_init(|| {
        let mut samples = vec![0.0f64; (SAMPLE_RATE as usize) * 140 / 1000];
        add_click(&mut samples, 0.0, 0.30, 0.0042);
        add_click(&mut samples, 0.068, 0.16, 0.0055);
        wav(&samples)
    })
}

/// Adds a burst of filtered noise starting at `at` seconds, decaying with time constant `decay`.
fn add_click(samples: &mut [f64], at: f64, loudness: f64, decay: f64) {
    let mut seed: u32 = 0x9E37_79B9;
    let mut smoothed = 0.0;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a sample index"
    )]
    let start = (at * f64::from(SAMPLE_RATE)) as usize;
    for (index, sample) in samples.iter_mut().enumerate().skip(start) {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let noise = f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0;
        smoothed += (noise - smoothed) * 0.45;
        let time = (index - start) as f64 / f64::from(SAMPLE_RATE);
        *sample += smoothed * loudness * (-time / decay).exp();
    }
}

fn wav(samples: &[f64]) -> Vec<u8> {
    let data_len = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX);
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "clamped to the 16-bit range"
        )]
        let value = (sample.clamp(-1.0, 1.0) * f64::from(i16::MAX)).round() as i16;
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// Plays the shutter without waiting for it.
pub fn play_shutter() {
    let sound = shutter_sound();
    // SAFETY: the sound lives for the whole process, as asynchronous playback from memory needs.
    let _ = unsafe {
        PlaySoundW(
            PCWSTR(sound.as_ptr().cast()),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flash_starts_bright_and_fades_out_quickly() {
        assert!((flash_opacity(Duration::ZERO) - FLASH_START).abs() < 1e-12);
        let halfway = flash_opacity(FLASH_TIME / 2);
        assert!(halfway < FLASH_START / 2.0, "eases out: {halfway}");
        assert!(flash_opacity(FLASH_TIME).abs() < 1e-12);
        assert!(flash_opacity(FLASH_TIME * 3).abs() < 1e-12);
    }

    #[test]
    fn the_shutter_is_a_short_quiet_wav() {
        let sound = shutter_sound();
        assert_eq!(&sound[..4], b"RIFF");
        assert_eq!(&sound[8..16], b"WAVEfmt ");
        let samples: Vec<i16> = sound[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes(*pair))
            .collect();
        assert_eq!(samples.len(), 44_100 * 140 / 1000);
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!(
            peak > 1000 && peak < i16::MAX as u16 / 2,
            "audible but soft: {peak}"
        );
        let tail = samples[samples.len() - 200..]
            .iter()
            .map(|s| s.unsigned_abs())
            .max()
            .unwrap();
        assert!(tail < 200, "it dies away: {tail}");
    }

    #[test]
    fn a_flash_window_comes_and_goes() {
        let flash = Flash::show(Rect::new(-10_000, -10_000, -9_990, -9_990)).unwrap();
        assert!(flash.update());
        std::thread::sleep(FLASH_TIME + Duration::from_millis(20));
        assert!(!flash.update());
    }
}
