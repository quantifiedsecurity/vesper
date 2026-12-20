//! Colour science used by the palette audit, computed in code.
//!
//! * OKLab/OKLCH <-> linear sRGB uses Björn Ottosson's published matrices
//!   (2020-12, the form CSS Color 4 cites).
//! * Relative luminance and contrast ratio follow WCAG 2.x (sRGB transfer
//!   with the 0.04045 knee, `(L1 + 0.05) / (L2 + 0.05)`).
//! * APCA Lc follows APCA-W3 0.0.98G-4g (the constants of the `apca-w3`
//!   reference implementation, version 0.1.9).

/// Splits `0xRRGGBB` into 8-bit channels.
pub fn hex_channels(hex: u32) -> [u8; 3] {
    #[cfg(vesper_port)]
    {
        const CHANNEL_GREEN_SHIFT: u32 = 8;
        const CHANNEL_BLUE_SHIFT: u32 = 16;
        let packed = crate::port::color_hex_channels(hex);
        [
            packed as u8,
            (packed >> CHANNEL_GREEN_SHIFT) as u8,
            (packed >> CHANNEL_BLUE_SHIFT) as u8,
        ]
    }
    #[cfg(not(vesper_port))]
    {
        hex_channels_reference(hex)
    }
}

#[cfg(any(not(vesper_port), test))]
pub(crate) fn hex_channels_reference(hex: u32) -> [u8; 3] {
    const CHANNEL_GREEN_SHIFT: u32 = 8;
    const CHANNEL_RED_SHIFT: u32 = 16;
    [
        (hex >> CHANNEL_RED_SHIFT) as u8,
        (hex >> CHANNEL_GREEN_SHIFT) as u8,
        hex as u8,
    ]
}

/// Joins 8-bit channels into `0xRRGGBB`.
pub fn channels_hex(c: [u8; 3]) -> u32 {
    #[cfg(vesper_port)]
    {
        crate::port::color_channels_hex(c[0], c[1], c[2])
    }
    #[cfg(not(vesper_port))]
    {
        (u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2])
    }
}

/// sRGB transfer function: encoded `0..=1` to linear light.
pub fn srgb_to_linear(c: f64) -> f64 {
    #[cfg(vesper_port)]
    {
        f64::from_bits(crate::port::color_srgb_to_linear(c.to_bits()))
    }
    #[cfg(not(vesper_port))]
    {
        srgb_to_linear_reference(c)
    }
}

#[cfg(any(not(vesper_port), test))]
pub(crate) fn srgb_to_linear_reference(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Inverse sRGB transfer function: linear light to encoded `0..=1`.
pub fn linear_to_srgb(x: f64) -> f64 {
    #[cfg(vesper_port)]
    {
        f64::from_bits(crate::port::color_linear_to_srgb(x.to_bits()))
    }
    #[cfg(not(vesper_port))]
    {
        linear_to_srgb_reference(x)
    }
}

#[cfg(any(not(vesper_port), test))]
pub(crate) fn linear_to_srgb_reference(x: f64) -> f64 {
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// OKLCH (L in 0..=1, C, hue in degrees) to unclamped encoded sRGB in
/// 0..=255 per channel. Values outside 0..=255 are out of gamut.
pub fn oklch_to_srgb(l: f64, c: f64, hue_deg: f64) -> [f64; 3] {
    #[cfg(vesper_port)]
    {
        let mut out = [0u64; 3];
        let ok =
            crate::port::color_oklch_to_srgb(l.to_bits(), c.to_bits(), hue_deg.to_bits(), &mut out);
        debug_assert!(ok);
        [
            f64::from_bits(out[0]),
            f64::from_bits(out[1]),
            f64::from_bits(out[2]),
        ]
    }
    #[cfg(not(vesper_port))]
    {
        oklch_to_srgb_reference(l, c, hue_deg)
    }
}

#[cfg(any(not(vesper_port), test))]
pub(crate) fn oklch_to_srgb_reference(l: f64, c: f64, hue_deg: f64) -> [f64; 3] {
    let (sin, cos) = hue_deg.to_radians().sin_cos();
    let (a, b) = (c * cos, c * sin);
    let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l - 0.089_484_177_5 * a - 1.291_485_548_0 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let r = 4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3;
    let g = -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3;
    let bl = -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_612_701_0 * s3;
    [r, g, bl].map(|x| linear_to_srgb_reference(x) * 255.0)
}

/// Encoded sRGB `0xRRGGBB` to OKLCH (L, C, hue in degrees 0..360).
pub fn srgb_to_oklch(hex: u32) -> (f64, f64, f64) {
    #[cfg(vesper_port)]
    {
        let mut out = [0u64; 3];
        let ok = crate::port::color_srgb_to_oklch(hex, &mut out);
        debug_assert!(ok);
        (
            f64::from_bits(out[0]),
            f64::from_bits(out[1]),
            f64::from_bits(out[2]),
        )
    }
    #[cfg(not(vesper_port))]
    {
        srgb_to_oklch_reference(hex)
    }
}

#[cfg(any(not(vesper_port), test))]
pub(crate) fn srgb_to_oklch_reference(hex: u32) -> (f64, f64, f64) {
    let [r, g, b] =
        hex_channels_reference(hex).map(|c| srgb_to_linear_reference(f64::from(c) / 255.0));
    let l = 0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b;
    let m = 0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b;
    let s = 0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b;
    let (l_, m_, s_) = (l.cbrt(), m.cbrt(), s.cbrt());
    let ll = 0.210_454_255_3 * l_ + 0.793_617_785_0 * m_ - 0.004_072_046_8 * s_;
    let a = 1.977_998_495_1 * l_ - 2.428_592_205_0 * m_ + 0.450_593_709_9 * s_;
    let bb = 0.025_904_037_1 * l_ + 0.782_771_766_2 * m_ - 0.808_675_766_0 * s_;
    let hue = bb.atan2(a).to_degrees().rem_euclid(360.0);
    (ll, a.hypot(bb), hue)
}

/// Rounds unclamped sRGB channels into gamut, reporting whether clamping
/// moved any channel by more than half a step.
pub fn quantize(rgb: [f64; 3]) -> ([u8; 3], bool) {
    #[cfg(vesper_port)]
    {
        const CHANNEL_GREEN_SHIFT: u32 = 8;
        const CHANNEL_BLUE_SHIFT: u32 = 16;
        const CLIPPED_SHIFT: u32 = 24;
        let packed =
            crate::port::color_quantize(rgb[0].to_bits(), rgb[1].to_bits(), rgb[2].to_bits());
        let c = [
            packed as u8,
            (packed >> CHANNEL_GREEN_SHIFT) as u8,
            (packed >> CHANNEL_BLUE_SHIFT) as u8,
        ];
        let clipped = (packed >> CLIPPED_SHIFT) != 0;
        (c, clipped)
    }
    #[cfg(not(vesper_port))]
    {
        quantize_reference(rgb)
    }
}

#[cfg(any(not(vesper_port), test))]
pub(crate) fn quantize_reference(rgb: [f64; 3]) -> ([u8; 3], bool) {
    const CLIP_LO: f64 = -0.5;
    const CLIP_HI: f64 = 255.5;
    const CLAMP_LO: f64 = 0.0;
    const CLAMP_HI: f64 = 255.0;
    let mut clipped = false;
    let c = rgb.map(|x| {
        clipped |= !(CLIP_LO..=CLIP_HI).contains(&x);
        x.round().clamp(CLAMP_LO, CLAMP_HI) as u8
    });
    (c, clipped)
}

/// WCAG 2.x relative luminance of `0xRRGGBB`.
pub fn relative_luminance(hex: u32) -> f64 {
    #[cfg(vesper_port)]
    {
        const CHANNEL_MAX_F64: f64 = 255.0;
        let [r, g, b] = hex_channels(hex).map(|c| srgb_to_linear(f64::from(c) / CHANNEL_MAX_F64));
        f64::from_bits(crate::port::color_relative_luminance_from_lin(
            r.to_bits(),
            g.to_bits(),
            b.to_bits(),
        ))
    }
    #[cfg(not(vesper_port))]
    {
        relative_luminance_reference(hex)
    }
}

#[cfg(any(not(vesper_port), test))]
pub(crate) fn relative_luminance_reference(hex: u32) -> f64 {
    const CHANNEL_MAX_F64: f64 = 255.0;
    const LUM_WEIGHT_R: f64 = 0.2126;
    const LUM_WEIGHT_G: f64 = 0.7152;
    const LUM_WEIGHT_B: f64 = 0.0722;
    let [r, g, b] =
        hex_channels_reference(hex).map(|c| srgb_to_linear(f64::from(c) / CHANNEL_MAX_F64));
    LUM_WEIGHT_R * r + LUM_WEIGHT_G * g + LUM_WEIGHT_B * b
}

/// WCAG 2.x contrast ratio of two colours (1..=21).
pub fn contrast_ratio(a: u32, b: u32) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    #[cfg(vesper_port)]
    {
        f64::from_bits(crate::port::color_contrast_ratio_from_lums(
            la.to_bits(),
            lb.to_bits(),
        ))
    }
    #[cfg(not(vesper_port))]
    {
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }
}

/// APCA-W3 0.0.98G-4g lightness contrast Lc of `text` on `background`:
/// positive for dark text on a light background, negative for light text on
/// a dark one. |Lc| 75 is APCA's body-text level, 60 its minimum for content
/// text, 90 its preferred level.
pub fn apca_lc(text: u32, background: u32) -> f64 {
    #[cfg(vesper_port)]
    {
        f64::from_bits(crate::port::color_apca_lc(text, background))
    }
    #[cfg(not(vesper_port))]
    {
        apca_lc_reference(text, background)
    }
}

#[cfg(any(not(vesper_port), test))]
pub(crate) fn apca_lc_reference(text: u32, background: u32) -> f64 {
    const BLK_THRS: f64 = 0.022;
    const BLK_CLMP: f64 = 1.414;
    fn y(hex: u32) -> f64 {
        let [r, g, b] = hex_channels_reference(hex).map(|c| (f64::from(c) / 255.0).powf(2.4));
        let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
        if y < BLK_THRS {
            y + (BLK_THRS - y).powf(BLK_CLMP)
        } else {
            y
        }
    }
    let (yt, yb) = (y(text), y(background));
    if (yb - yt).abs() < 0.0005 {
        return 0.0;
    }
    let lc = if yb > yt {
        let sapc = (yb.powf(0.56) - yt.powf(0.57)) * 1.14;
        if sapc < 0.1 { 0.0 } else { sapc - 0.027 }
    } else {
        let sapc = (yb.powf(0.65) - yt.powf(0.62)) * 1.14;
        if sapc > -0.1 { 0.0 } else { sapc + 0.027 }
    };
    lc * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luminance_endpoints() {
        assert_eq!(relative_luminance(0x000000), 0.0);
        assert!((relative_luminance(0xFFFFFF) - 1.0).abs() < 1e-12);
        assert!((contrast_ratio(0x000000, 0xFFFFFF) - 21.0).abs() < 1e-9);
        // WCAG's worked example: #777 on white is 4.48:1.
        assert!((contrast_ratio(0x777777, 0xFFFFFF) - 4.48).abs() < 0.01);
    }

    #[test]
    fn oklch_round_trip() {
        for hex in [
            0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFB454, 0x111625,
        ] {
            let (l, c, h) = srgb_to_oklch(hex);
            let (rgb, clipped) = quantize(oklch_to_srgb(l, c, h));
            assert!(!clipped, "{hex:06X}");
            assert_eq!(channels_hex(rgb), hex);
        }
        // OKLab white is L = 1, C = 0.
        let (l, c, _) = srgb_to_oklch(0xFFFFFF);
        assert!((l - 1.0).abs() < 1e-4 && c < 1e-4);
    }

    #[test]
    fn apca_reference_values() {
        // apca-w3 0.1.9 README: #888 on #fff is Lc 63.06; #fff on #888 is -68.54.
        assert!((apca_lc(0x888888, 0xFFFFFF) - 63.056).abs() < 0.01);
        assert!((apca_lc(0xFFFFFF, 0x888888) + 68.541).abs() < 0.01);
        assert!((apca_lc(0x000000, 0xFFFFFF) - 106.04).abs() < 0.01);
        assert!((apca_lc(0xFFFFFF, 0x000000) + 107.88).abs() < 0.01);
    }

    #[test]
    fn hex_channels_matches_reference() {
        for hex in [
            0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0x123456, 0xABCDEF,
        ] {
            assert_eq!(hex_channels(hex), hex_channels_reference(hex));
        }
    }

    #[test]
    fn relative_luminance_matches_reference() {
        for hex in [
            0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0x777777, 0x111625, 0xFFB454,
        ] {
            assert!(
                (relative_luminance(hex) - relative_luminance_reference(hex)).abs() < 1e-13,
                "hex={hex:06X}"
            );
        }
    }

    #[test]
    fn color_math_matches_reference() {
        for c in [0.0, 0.01, 0.04045, 0.04046, 0.25, 0.5, 0.75, 1.0] {
            assert!(
                (srgb_to_linear(c) - srgb_to_linear_reference(c)).abs() < 1e-13,
                "srgb_to_linear({c})"
            );
        }
        for x in [0.0, 0.001, 0.003_130_8, 0.003_130_9, 0.1, 0.5, 0.9, 1.0] {
            assert!(
                (linear_to_srgb(x) - linear_to_srgb_reference(x)).abs() < 1e-13,
                "linear_to_srgb({x})"
            );
        }
        for hex in [
            0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFB454, 0x5CCFE6, 0xD2A6FF,
            0x111625, 0x777777,
        ] {
            let (gl, gc, gh) = srgb_to_oklch(hex);
            let (wl, wc, wh) = srgb_to_oklch_reference(hex);
            assert!((gl - wl).abs() < 1e-12, "L mismatch for {hex:06X}");
            assert!((gc - wc).abs() < 1e-12, "C mismatch for {hex:06X}");
            if wc > 1e-6 {
                assert!(
                    (gh - wh).abs() < 1e-9 || (gh - wh).abs() > 360.0 - 1e-9,
                    "H mismatch for {hex:06X}: {gh} vs {wh}"
                );
            }
            let grgb = oklch_to_srgb(wl, wc, wh);
            let wrgb = oklch_to_srgb_reference(wl, wc, wh);
            for i in 0..3 {
                assert!(
                    (grgb[i] - wrgb[i]).abs() < 1e-9,
                    "oklch_to_srgb[{i}] mismatch for {hex:06X}: {} vs {}",
                    grgb[i],
                    wrgb[i]
                );
            }
        }
        for (fg, bg) in [
            (0x000000, 0xFFFFFF),
            (0xFFFFFF, 0x000000),
            (0x888888, 0xFFFFFF),
            (0xFFFFFF, 0x888888),
            (0xFFB454, 0x111625),
            (0x1B2030, 0xF8F9FC),
            (0x111625, 0x111625),
        ] {
            assert!(
                (apca_lc(fg, bg) - apca_lc_reference(fg, bg)).abs() < 1e-11,
                "apca_lc({fg:06X}, {bg:06X})"
            );
        }
    }

    #[test]
    fn quantize_matches_reference() {
        let samples = [
            [0.0, 0.0, 0.0],
            [255.0, 255.0, 255.0],
            [-0.5, 0.499_999_999_999_999_94, 0.5],
            [-0.500_000_000_000_000_1, 254.5, 255.5],
            [255.500_000_000_000_03, -10.0, 300.0],
            [12.3, 127.5, 254.499_999_999_999_97],
            [f64::NAN, f64::INFINITY, f64::NEG_INFINITY],
        ];
        for rgb in samples {
            assert_eq!(quantize(rgb), quantize_reference(rgb), "{rgb:?}");
        }
    }
}
