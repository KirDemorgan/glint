//! Glint's colours, derived from the Windows accent so the app feels at home on any desktop.
//!
//! Only the accent's hue is kept. Lightness and chroma are Glint's own, set in OKLCH, a
//! perceptual space where equal numbers look equally bright: any hue the user picked comes out
//! as the same vivid, slightly neon tone instead of the muted shade Windows stores.

use std::sync::RwLock;

use vello::peniko::Color;

/// The accent asks for more chroma than any screen shows, so every hue comes out as the most
/// vivid colour sRGB has at that lightness.
///
/// Hue used when Windows has a grey accent: an electric blue leaning to violet.
pub const SIGNATURE_HUE: f64 = 262.0;
/// Accents with less chroma than this count as grey.
const GREY_CHROMA: f64 = 0.045;

/// A colour in OKLCH: lightness 0–1, chroma, hue in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
}

impl Oklch {
    #[must_use]
    pub const fn new(l: f64, c: f64, h: f64) -> Self {
        Self { l, c, h }
    }

    /// The colour of an sRGB pixel.
    #[must_use]
    #[expect(
        clippy::many_single_char_names,
        reason = "the names of the published OKLab formulas"
    )]
    pub fn from_srgb(rgb: [u8; 3]) -> Self {
        let [r, g, b] = rgb.map(|channel| to_linear(f64::from(channel) / 255.0));
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        let lightness = 0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s;
        let a = 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s;
        let b = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s;
        Self {
            l: lightness,
            c: a.hypot(b),
            h: b.atan2(a).to_degrees().rem_euclid(360.0),
        }
    }

    /// Linear sRGB channels; values outside 0–1 mean the colour cannot be shown.
    #[expect(
        clippy::many_single_char_names,
        reason = "the names of the published OKLab formulas"
    )]
    fn to_linear_srgb(self) -> [f64; 3] {
        let (a, b) = (
            self.c * self.h.to_radians().cos(),
            self.c * self.h.to_radians().sin(),
        );
        let l = (self.l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
        let m = (self.l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
        let s = (self.l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
        [
            4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
            -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
            -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
        ]
    }

    fn in_gamut(self) -> bool {
        self.to_linear_srgb()
            .iter()
            .all(|channel| (-1e-4..=1.0 + 1e-4).contains(channel))
    }

    /// The nearest colour a screen can show: chroma is reduced until it fits sRGB, keeping
    /// lightness and hue, which is what the eye notices first.
    #[must_use]
    pub fn fit_to_screen(self) -> Self {
        if self.in_gamut() {
            return self;
        }
        let (mut low, mut high) = (0.0, self.c);
        for _ in 0..24 {
            let middle = f64::midpoint(low, high);
            if Self::new(self.l, middle, self.h).in_gamut() {
                low = middle;
            } else {
                high = middle;
            }
        }
        Self { c: low, ..self }
    }

    #[must_use]
    pub fn to_color(self) -> Color {
        let rgb = self.fit_to_screen().to_linear_srgb().map(|channel| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to 0..=255"
            )]
            let byte = (from_linear(channel.clamp(0.0, 1.0)) * 255.0).round() as u8;
            byte
        });
        Color::from_rgb8(rgb[0], rgb[1], rgb[2])
    }
}

fn to_linear(channel: f64) -> f64 {
    if channel <= 0.040_45 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(channel: f64) -> f64 {
    if channel <= 0.003_130_8 {
        channel * 12.92
    } else {
        1.055 * channel.powf(1.0 / 2.4) - 0.055
    }
}

/// The colours every Glint surface draws its highlights with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    /// Selected buttons, selection rings, primary actions.
    pub accent: Color,
    /// The accent under the pointer.
    pub accent_hover: Color,
    /// A lighter tone of the accent for glows and window highlights.
    pub glow: Color,
    /// Text and icons on an accent fill.
    pub on_accent: Color,
}

impl Theme {
    /// The theme for a Windows accent colour, or Glint's own when there is none.
    #[must_use]
    pub fn from_accent(accent: Option<[u8; 3]>) -> Self {
        let hue = accent
            .map(Oklch::from_srgb)
            .filter(|colour| colour.c >= GREY_CHROMA)
            .map_or(SIGNATURE_HUE, |colour| colour.h);
        Self::from_hue(hue)
    }

    #[must_use]
    pub fn from_hue(hue: f64) -> Self {
        Self {
            accent: Oklch::new(0.66, 0.30, hue).to_color(),
            accent_hover: Oklch::new(0.72, 0.26, hue).to_color(),
            glow: Oklch::new(0.80, 0.19, hue).to_color(),
            on_accent: Color::WHITE,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::from_hue(SIGNATURE_HUE)
    }
}

static CURRENT: RwLock<Option<Theme>> = RwLock::new(None);

/// The theme in use.
#[must_use]
pub fn theme() -> Theme {
    CURRENT
        .read()
        .ok()
        .and_then(|current| *current)
        .unwrap_or_default()
}

/// Switches every surface to `theme` from its next frame.
pub fn set_theme(theme: Theme) {
    if let Ok(mut current) = CURRENT.write() {
        *current = Some(theme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(color: Color) -> [u8; 3] {
        let rgba = color.to_rgba8();
        [rgba.r, rgba.g, rgba.b]
    }

    #[test]
    fn round_trips_through_oklch() {
        for pixel in [
            [255, 0, 0],
            [0, 120, 215],
            [20, 200, 90],
            [128, 128, 128],
            [255, 255, 255],
        ] {
            assert_eq!(rgb(Oklch::from_srgb(pixel).to_color()), pixel);
        }
        let white = Oklch::from_srgb([255, 255, 255]);
        assert!((white.l - 1.0).abs() < 1e-3 && white.c < 1e-3);
    }

    #[test]
    fn colours_beyond_the_screen_keep_hue_and_lightness() {
        let wild = Oklch::new(0.7, 0.5, 145.0);
        let fitted = wild.fit_to_screen();
        assert!(fitted.c < 0.5 && fitted.c > 0.1);
        assert_eq!((fitted.l, fitted.h), (0.7, 145.0));
        assert!(fitted.in_gamut());
    }

    #[test]
    fn the_windows_blue_becomes_a_brighter_more_vivid_blue() {
        let windows_blue = [0, 120, 215];
        let theme = Theme::from_accent(Some(windows_blue));
        let accent = Oklch::from_srgb(rgb(theme.accent));
        let source = Oklch::from_srgb(windows_blue);
        assert!((accent.h - source.h).abs() < 3.0, "same hue");
        assert!(
            accent.l > source.l && accent.c > source.c * 0.9,
            "lifted: {accent:?} from {source:?}"
        );
        let hover = Oklch::from_srgb(rgb(theme.accent_hover));
        let glow = Oklch::from_srgb(rgb(theme.glow));
        assert!(accent.l < hover.l && hover.l < glow.l);
    }

    #[test]
    fn every_hue_comes_out_equally_bright() {
        let lightness: Vec<f64> = [0.0, 60.0, 120.0, 200.0, 262.0, 320.0]
            .map(|hue| Oklch::from_srgb(rgb(Theme::from_hue(hue).accent)).l)
            .to_vec();
        for l in &lightness {
            assert!((l - 0.66).abs() < 0.01, "{lightness:?}");
        }
    }

    #[test]
    fn grey_accents_fall_back_to_the_signature_hue() {
        assert_eq!(Theme::from_accent(Some([110, 110, 112])), Theme::default());
        assert_eq!(Theme::from_accent(None), Theme::default());
        assert_ne!(Theme::from_accent(Some([230, 60, 40])), Theme::default());
    }

    #[test]
    fn the_current_theme_can_be_switched() {
        let warm = Theme::from_hue(30.0);
        set_theme(warm);
        assert_eq!(theme(), warm);
        set_theme(Theme::default());
        assert_eq!(theme(), Theme::default());
    }
}
