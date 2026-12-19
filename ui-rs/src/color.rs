//! Colour helpers. Port of lkRgb / lkHex / lkBlend / lkLum from app/index.html.

/// "#RRGGBB" to its three channels. Anything that is not 7 characters of hex gives black.
pub fn rgb(hex: &str) -> [u8; 3] {
    let h = hex.strip_prefix('#').unwrap_or(hex);
    if h.len() != 6 || !h.is_ascii() {
        return [0, 0, 0];
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    [c(0), c(2), c(4)]
}

pub fn hex(c: [f64; 3]) -> String {
    let b = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    format!("#{:02X}{:02X}{:02X}", b(c[0]), b(c[1]), b(c[2]))
}

/// `k` of `a` mixed with `1 - k` of `b`.
pub fn blend(a: &str, b: &str, k: f64) -> String {
    let (x, y) = (rgb(a), rgb(b));
    hex([0, 1, 2].map(|i| f64::from(x[i]) * k + f64::from(y[i]) * (1.0 - k)))
}

/// WCAG relative luminance, 0 (black) to 1 (white).
pub fn lum(h: &str) -> f64 {
    let c = rgb(h).map(|n| {
        let v = f64::from(n) / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// WCAG contrast ratio, 1 to 21.
pub fn contrast(a: &str, b: &str) -> f64 {
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats() {
        assert_eq!(rgb("#2540D9"), [0x25, 0x40, 0xD9]);
        assert_eq!(rgb("nope"), [0, 0, 0]);
        assert_eq!(hex([37.2, 64.0, 217.4]), "#2540D9");
        assert_eq!(hex([-5.0, 300.0, 0.4]), "#00FF00");
    }

    #[test]
    fn blends_between_the_two_colours() {
        assert_eq!(blend("#FFFFFF", "#000000", 1.0), "#FFFFFF");
        assert_eq!(blend("#FFFFFF", "#000000", 0.0), "#000000");
        assert_eq!(blend("#FF0000", "#0000FF", 0.5), "#800080");
    }

    #[test]
    fn luminance_and_contrast_match_wcag() {
        assert!((lum("#FFFFFF") - 1.0).abs() < 1e-9);
        assert!(lum("#000000").abs() < 1e-9);
        assert!((contrast("#FFFFFF", "#000000") - 21.0).abs() < 1e-6);
        assert!((contrast("#777777", "#777777") - 1.0).abs() < 1e-9);
    }

    #[test]
    fn page_text_keeps_contrast() {
        // The look settings tint the page colour; the ink must stay readable on it.
        assert!(contrast("#252525", "#F3F5F8") > 12.0);
        assert!(contrast("#EDEDED", "#252525") > 10.0);
    }
}
