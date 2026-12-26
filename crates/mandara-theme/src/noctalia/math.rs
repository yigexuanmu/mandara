//! Colour maths ported from Noctalia's `theme/material/color_utils.cpp` and
//! `theme/contrast.cpp`: exact sRGB/Lab/HCT helpers and the OKLCH contrast
//! guard used by the terminal palette synthesis.

use std::sync::OnceLock;

const WHITE_X: f64 = 95.047;
const WHITE_Y: f64 = 100.0;
const WHITE_Z: f64 = 108.883;
const EPSILON: f64 = 216.0 / 24389.0;
const KAPPA: f64 = 24389.0 / 27.0;

fn rgb_to_xyz() -> &'static [[f64; 3]; 3] {
    static MATRIX: OnceLock<[[f64; 3]; 3]> = OnceLock::new();
    MATRIX.get_or_init(|| {
        let xs = [0.64, 0.30, 0.15];
        let ys = [0.33, 0.60, 0.06];
        let lum = [0.2126, 0.7152, 0.0722];
        let mut out = [[0.0; 3]; 3];
        let mut sum_x = 0.0;
        let mut sum_z = 0.0;
        for i in 0..3 {
            out[0][i] = xs[i] / ys[i] * lum[i];
            out[1][i] = lum[i];
            out[2][i] = (1.0 - xs[i] - ys[i]) / ys[i] * lum[i];
            sum_x += out[0][i];
            sum_z += out[2][i];
        }
        for i in 0..3 {
            out[0][i] = (out[0][i] * (WHITE_X / 100.0) / sum_x * 1e8).round() / 1e8;
            out[2][i] = (out[2][i] * (WHITE_Z / 100.0) / sum_z * 1e8).round() / 1e8;
        }
        out
    })
}

fn lab_f(t: f64) -> f64 {
    if t > EPSILON {
        t.cbrt()
    } else {
        (KAPPA * t + 16.0) / 116.0
    }
}

fn lab_f_inv(f: f64) -> f64 {
    let f3 = f * f * f;
    if f3 > EPSILON {
        f3
    } else {
        (116.0 * f - 16.0) / KAPPA
    }
}

/// sRGB component (0..255) to linear RGB on a 0..100 scale.
pub fn linearized(component: i32) -> f64 {
    static TABLE: OnceLock<[f64; 256]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0.0; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let n = i as f64 / 255.0;
            *slot = if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            } * 100.0;
        }
        t
    });
    table[component.clamp(0, 255) as usize]
}

/// Linear value (0..100) at which the rounded sRGB component steps from k to k+1.
pub fn rounding_boundary(k: i32) -> f64 {
    static BOUNDARY: OnceLock<[f64; 255]> = OnceLock::new();
    let boundary = BOUNDARY.get_or_init(|| {
        let mut b = [0.0; 255];
        for (i, slot) in b.iter_mut().enumerate() {
            let n = (i as f64 + 0.5) / 255.0;
            *slot = if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            } * 100.0;
        }
        b
    });
    boundary[k.clamp(0, 254) as usize]
}

/// Linear RGB (0..100) to an sRGB component, rounded and clamped to 0..255.
pub fn delinearized(linear: f64) -> i32 {
    let mut lo = 0;
    let mut hi = 255;
    while lo < hi {
        let mid = (lo + hi) / 2;
        if rounding_boundary(mid) <= linear {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

pub const fn argb_from_rgb(r: i32, g: i32, b: i32) -> u32 {
    0xff00_0000 | (((r & 0xff) as u32) << 16) | (((g & 0xff) as u32) << 8) | ((b & 0xff) as u32)
}

pub fn argb_from_linrgb(r: f64, g: f64, b: f64) -> u32 {
    argb_from_rgb(delinearized(r), delinearized(g), delinearized(b))
}

pub const fn red(argb: u32) -> i32 {
    ((argb >> 16) & 0xff) as i32
}
pub const fn green(argb: u32) -> i32 {
    ((argb >> 8) & 0xff) as i32
}
pub const fn blue(argb: u32) -> i32 {
    (argb & 0xff) as i32
}

pub fn y_from_lstar(lstar: f64) -> f64 {
    if lstar > 8.0 {
        let f = (lstar + 16.0) / 116.0;
        f * f * f * 100.0
    } else {
        lstar / KAPPA * 100.0
    }
}

pub fn lstar_from_y(y: f64) -> f64 {
    let t = y / 100.0;
    if t <= EPSILON {
        KAPPA * t
    } else {
        116.0 * t.cbrt() - 16.0
    }
}

pub fn lstar_from_argb(argb: u32) -> f64 {
    let y = 0.2126 * linearized(red(argb)) + 0.7152 * linearized(green(argb)) + 0.0722 * linearized(blue(argb));
    lstar_from_y(y)
}

pub fn argb_from_lstar(lstar: f64) -> u32 {
    let c = delinearized(y_from_lstar(lstar));
    argb_from_rgb(c, c, c)
}

pub fn xyz_from_linrgb(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let m = rgb_to_xyz();
    (
        m[0][0] * r + m[0][1] * g + m[0][2] * b,
        m[1][0] * r + m[1][1] * g + m[1][2] * b,
        m[2][0] * r + m[2][1] * g + m[2][2] * b,
    )
}

pub fn linrgb_from_xyz(x: f64, y: f64, z: f64) -> (f64, f64, f64) {
    (
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    )
}

#[derive(Copy, Clone, Debug, Default)]
pub struct Lab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

impl Lab {
    /// Squared Euclidean distance.
    pub fn delta_e(self, other: &Lab) -> f64 {
        let dl = self.l - other.l;
        let da = self.a - other.a;
        let db = self.b - other.b;
        dl * dl + da * da + db * db
    }
}

pub fn lab_from_argb(argb: u32) -> Lab {
    let (x, y, z) = xyz_from_linrgb(linearized(red(argb)), linearized(green(argb)), linearized(blue(argb)));
    let fx = lab_f(x / WHITE_X);
    let fy = lab_f(y / WHITE_Y);
    let fz = lab_f(z / WHITE_Z);
    Lab {
        l: 116.0 * fy - 16.0,
        a: 500.0 * (fx - fy),
        b: 200.0 * (fy - fz),
    }
}

pub fn argb_from_lab(lab: &Lab) -> u32 {
    let fy = (lab.l + 16.0) / 116.0;
    let fx = lab.a / 500.0 + fy;
    let fz = fy - lab.b / 200.0;
    let yr = if lab.l > 8.0 { fy * fy * fy } else { lab.l / KAPPA };
    let (r, g, b) = linrgb_from_xyz(lab_f_inv(fx) * WHITE_X, yr * WHITE_Y, lab_f_inv(fz) * WHITE_Z);
    argb_from_linrgb(r, g, b)
}

pub fn sanitize_degrees(mut degrees: f64) -> f64 {
    degrees %= 360.0;
    if degrees < 0.0 { degrees + 360.0 } else { degrees }
}

pub fn sanitize_degrees_int(mut degrees: i32) -> i32 {
    degrees %= 360;
    if degrees < 0 { degrees + 360 } else { degrees }
}

pub fn diff_degrees(a: f64, b: f64) -> f64 {
    180.0 - ((a - b).abs() - 180.0).abs()
}

pub fn rotation_direction(from: f64, to: f64) -> f64 {
    if sanitize_degrees(to - from) <= 180.0 { 1.0 } else { -1.0 }
}

// ─── Contrast (theme/contrast.cpp) ─────────────────────────────────────────

fn linearize_channel(channel: i32) -> f64 {
    let normalized = f64::from(channel) / 255.0;
    if normalized <= 0.04045 {
        normalized / 12.92
    } else {
        ((normalized + 0.055) / 1.055).powf(2.4)
    }
}

fn delinearize_channel(channel: f64) -> f64 {
    if channel <= 0.0031308 {
        channel * 12.92
    } else {
        1.055 * channel.powf(1.0 / 2.4) - 0.055
    }
}

#[derive(Copy, Clone)]
struct Oklch {
    lightness: f64,
    chroma: f64,
    hue_radians: f64,
}

#[derive(Copy, Clone)]
struct LinearRgb {
    red: f64,
    green: f64,
    blue: f64,
}

fn to_oklch(argb: u32) -> Oklch {
    let red = linearize_channel(red(argb));
    let green = linearize_channel(green(argb));
    let blue = linearize_channel(blue(argb));
    let l = (0.4122214708 * red + 0.5363325363 * green + 0.0514459929 * blue).cbrt();
    let m = (0.2119034982 * red + 0.6806995451 * green + 0.1073969566 * blue).cbrt();
    let s = (0.0883024619 * red + 0.2817188376 * green + 0.6299787005 * blue).cbrt();
    let lightness = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    Oklch {
        lightness,
        chroma: a.hypot(b),
        hue_radians: b.atan2(a),
    }
}

fn from_oklch(color: &Oklch) -> LinearRgb {
    let a = color.chroma * color.hue_radians.cos();
    let b = color.chroma * color.hue_radians.sin();
    let l_root = color.lightness + 0.3963377774 * a + 0.2158037573 * b;
    let m_root = color.lightness - 0.1055613458 * a - 0.0638541728 * b;
    let s_root = color.lightness - 0.0894841775 * a - 1.2914855480 * b;
    let l = l_root * l_root * l_root;
    let m = m_root * m_root * m_root;
    let s = s_root * s_root * s_root;
    LinearRgb {
        red: 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        green: -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        blue: -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    }
}

fn in_srgb_gamut(color: &LinearRgb) -> bool {
    let tolerance = 1e-7;
    let within = |v: f64| v >= -tolerance && v <= 1.0 + tolerance;
    within(color.red) && within(color.green) && within(color.blue)
}

fn to_srgb_argb(color: &LinearRgb) -> u32 {
    let to_byte = |channel: f64| -> i32 {
        let srgb = delinearize_channel(channel).clamp(0.0, 1.0);
        (srgb * 255.0).round() as i32
    };
    argb_from_rgb(to_byte(color.red), to_byte(color.green), to_byte(color.blue))
}

fn gamut_map_to_srgb(mut color: Oklch) -> u32 {
    let linear = from_oklch(&color);
    if in_srgb_gamut(&linear) {
        return to_srgb_argb(&linear);
    }
    let mut low = 0.0;
    let mut high = color.chroma;
    color.chroma = 0.0;
    let mut best = from_oklch(&color);
    for _ in 0..20 {
        let candidate_chroma = (low + high) / 2.0;
        color.chroma = candidate_chroma;
        let candidate = from_oklch(&color);
        if in_srgb_gamut(&candidate) {
            low = candidate_chroma;
            best = candidate;
        } else {
            high = candidate_chroma;
        }
    }
    to_srgb_argb(&best)
}

pub fn relative_luminance(argb: u32) -> f64 {
    0.2126 * linearize_channel(red(argb)) + 0.7152 * linearize_channel(green(argb)) + 0.0722 * linearize_channel(blue(argb))
}

pub fn contrast_ratio(a: u32, b: u32) -> f64 {
    let l1 = relative_luminance(a);
    let l2 = relative_luminance(b);
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

pub fn is_dark(argb: u32) -> bool {
    relative_luminance(argb) < 0.179
}

/// Binary-searches the foreground's OKLCH lightness toward black or white
/// until its sRGB WCAG contrast ratio against `background` meets `min_ratio`.
pub fn ensure_contrast(foreground: u32, background: u32, min_ratio: f64, prefer_light: i32) -> u32 {
    if contrast_ratio(foreground, background) >= min_ratio {
        return foreground;
    }
    let source = to_oklch(foreground);
    let lighten = if prefer_light > 0 {
        true
    } else if prefer_light < 0 {
        false
    } else {
        is_dark(background)
    };
    let endpoint_at = |lightness: f64| {
        gamut_map_to_srgb(Oklch {
            lightness,
            chroma: source.chroma,
            hue_radians: source.hue_radians,
        })
    };
    let preferred_endpoint = endpoint_at(if lighten { 1.0 } else { 0.0 });
    let preferred_endpoint_ratio = contrast_ratio(preferred_endpoint, background);
    if preferred_endpoint_ratio < min_ratio {
        let opposite_endpoint = endpoint_at(if lighten { 0.0 } else { 1.0 });
        return if contrast_ratio(opposite_endpoint, background) > preferred_endpoint_ratio {
            opposite_endpoint
        } else {
            preferred_endpoint
        };
    }
    let mut low = if lighten { source.lightness } else { 0.0 };
    let mut high = if lighten { 1.0 } else { source.lightness };
    let mut best = preferred_endpoint;
    for _ in 0..20 {
        let lightness = (low + high) / 2.0;
        let test = gamut_map_to_srgb(Oklch {
            lightness,
            chroma: source.chroma,
            hue_radians: source.hue_radians,
        });
        if contrast_ratio(test, background) >= min_ratio {
            best = test;
            if lighten {
                high = lightness;
            } else {
                low = lightness;
            }
        } else if lighten {
            low = lightness;
        } else {
            high = lightness;
        }
    }
    best
}
