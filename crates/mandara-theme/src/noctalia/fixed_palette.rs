//! Fixed palette expansion and palette transforms, ported from Noctalia's
//! `theme/fixed_palette.cpp`, `theme/palette_transform.cpp`, and `theme/color.cpp`.

use std::collections::BTreeMap;

use super::hct::Hct;
use super::math::ensure_contrast;

pub type TokenMap = BTreeMap<String, u32>;

/// Minimal 8-bit RGB color, matching noctalia's `theme::Color`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Rgb {
    pub r: i32,
    pub g: i32,
    pub b: i32,
}

fn round_clamp_255(v: f64) -> i32 {
    (v * 255.0).round().clamp(0.0, 255.0) as i32
}

impl Rgb {
    pub const fn new(r: i32, g: i32, b: i32) -> Self {
        Self { r, g, b }
    }

    pub const fn from_argb(argb: u32) -> Self {
        Self {
            r: ((argb >> 16) & 0xff) as i32,
            g: ((argb >> 8) & 0xff) as i32,
            b: (argb & 0xff) as i32,
        }
    }

    pub const fn to_argb(self) -> u32 {
        0xff00_0000 | ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    /// Returns `(hue degrees [0, 360), saturation, lightness)`.
    pub fn to_hsl(self) -> (f64, f64, f64) {
        let rn = f64::from(self.r) / 255.0;
        let gn = f64::from(self.g) / 255.0;
        let bn = f64::from(self.b) / 255.0;
        let max_c = rn.max(gn).max(bn);
        let min_c = rn.min(gn).min(bn);
        let delta = max_c - min_c;
        let l = (max_c + min_c) / 2.0;
        let mut h = 0.0;
        let mut s = 0.0;
        if delta != 0.0 {
            if l != 0.0 && l != 1.0 {
                s = delta / (1.0 - (2.0 * l - 1.0).abs());
            }
            if max_c == rn {
                let mut t = ((gn - bn) / delta) % 6.0;
                if t < 0.0 {
                    t += 6.0;
                }
                h = 60.0 * t;
            } else if max_c == gn {
                h = 60.0 * ((bn - rn) / delta + 2.0);
            } else {
                h = 60.0 * ((rn - gn) / delta + 4.0);
            }
        }
        (h, s, l)
    }

    pub fn from_hsl(h: f64, s: f64, l: f64) -> Self {
        if s == 0.0 {
            let v = round_clamp_255(l);
            return Self::new(v, v, v);
        }
        let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
        let p = 2.0 * l - q;
        let hn = h / 360.0;
        let hue_to_rgb = |mut t: f64| -> f64 {
            if t < 0.0 {
                t += 1.0;
            }
            if t > 1.0 {
                t -= 1.0;
            }
            if t < 1.0 / 6.0 {
                return p + (q - p) * 6.0 * t;
            }
            if t < 1.0 / 2.0 {
                return q;
            }
            if t < 2.0 / 3.0 {
                return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
            }
            p
        };
        Self::new(
            round_clamp_255(hue_to_rgb(hn + 1.0 / 3.0)),
            round_clamp_255(hue_to_rgb(hn)),
            round_clamp_255(hue_to_rgb(hn - 1.0 / 3.0)),
        )
    }
}

fn interpolate_color(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let mix = |lhs: i32, rhs: i32| (f64::from(lhs) + f64::from(rhs - lhs) * t) as i32;
    Rgb::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b))
}

fn ensure_rgb_contrast(foreground: Rgb, background: Rgb, min_ratio: f64) -> Rgb {
    Rgb::from_argb(ensure_contrast(foreground.to_argb(), background.to_argb(), min_ratio, 0))
}

/// Source format of builtin, community and custom palettes: the 15 hand-picked
/// colors that [`expand_fixed_palette_mode`] grows into the full token set.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FixedPalette {
    pub primary: Rgb,
    pub on_primary: Rgb,
    pub secondary: Rgb,
    pub on_secondary: Rgb,
    pub tertiary: Rgb,
    pub on_tertiary: Rgb,
    pub error: Rgb,
    pub on_error: Rgb,
    pub surface: Rgb,
    pub on_surface: Rgb,
    pub surface_container: Rgb,
    pub on_surface_variant: Rgb,
    pub outline_variant: Rgb,
    pub hover: Rgb,
    pub on_hover: Rgb,
}

fn set_token(tokens: &mut TokenMap, key: &str, color: Rgb) {
    tokens.insert(key.to_owned(), color.to_argb());
}

pub fn expand_fixed_palette_mode(palette: &FixedPalette, is_dark: bool) -> TokenMap {
    let primary = palette.primary;
    let on_primary = palette.on_primary;
    let secondary = palette.secondary;
    let on_secondary = palette.on_secondary;
    let tertiary = palette.tertiary;
    let on_tertiary = palette.on_tertiary;
    let error = palette.error;
    let on_error = palette.on_error;
    let surface = palette.surface;
    let on_surface = palette.on_surface;
    let surface_container = palette.surface_container;
    let on_surface_variant = palette.on_surface_variant;
    let outline_variant = palette.outline_variant;

    let make_container = |accent: Rgb| interpolate_color(surface, accent, 0.30);
    let make_fixed_dark = |base: Rgb| {
        let (h, s, _) = base.to_hsl();
        (
            Rgb::from_hsl(h, s.max(0.70), 0.85),
            Rgb::from_hsl(h, s.max(0.65), 0.75),
        )
    };
    let make_fixed_light = |base: Rgb| {
        let (h, s, _) = base.to_hsl();
        (
            Rgb::from_hsl(h, s.max(0.70), 0.40),
            Rgb::from_hsl(h, s.max(0.65), 0.30),
        )
    };

    let primary_container = make_container(primary);
    let secondary_container = make_container(secondary);
    let tertiary_container = make_container(tertiary);
    let error_container = make_container(error);

    let (primary_h, primary_s, _) = primary.to_hsl();
    let (secondary_h, _secondary_s, _) = secondary.to_hsl();
    let (tertiary_h, _tertiary_s, _) = tertiary.to_hsl();

    let on_primary_container = ensure_rgb_contrast(primary, primary_container, 4.5);
    let on_secondary_container = ensure_rgb_contrast(secondary, secondary_container, 4.5);
    let on_tertiary_container = ensure_rgb_contrast(tertiary, tertiary_container, 4.5);
    let on_error_container = ensure_rgb_contrast(error, error_container, 4.5);

    let (primary_fixed, primary_fixed_dim) = if is_dark { make_fixed_dark(primary) } else { make_fixed_light(primary) };
    let (secondary_fixed, secondary_fixed_dim) = if is_dark { make_fixed_dark(secondary) } else { make_fixed_light(secondary) };
    let (tertiary_fixed, tertiary_fixed_dim) = if is_dark { make_fixed_dark(tertiary) } else { make_fixed_light(tertiary) };

    let on_primary_fixed = if is_dark {
        ensure_rgb_contrast(Rgb::from_hsl(primary_h, 0.15, 0.15), primary_fixed, 4.5)
    } else {
        ensure_rgb_contrast(Rgb::from_hsl(primary_h, 0.15, 0.90), primary_fixed, 4.5)
    };
    let on_primary_fixed_variant = if is_dark {
        ensure_rgb_contrast(Rgb::from_hsl(primary_h, 0.15, 0.20), primary_fixed_dim, 4.5)
    } else {
        ensure_rgb_contrast(Rgb::from_hsl(primary_h, 0.15, 0.85), primary_fixed_dim, 4.5)
    };
    let on_secondary_fixed = if is_dark {
        ensure_rgb_contrast(Rgb::from_hsl(secondary_h, 0.15, 0.15), secondary_fixed, 4.5)
    } else {
        ensure_rgb_contrast(Rgb::from_hsl(secondary_h, 0.15, 0.90), secondary_fixed, 4.5)
    };
    let on_secondary_fixed_variant = if is_dark {
        ensure_rgb_contrast(Rgb::from_hsl(secondary_h, 0.15, 0.20), secondary_fixed_dim, 4.5)
    } else {
        ensure_rgb_contrast(Rgb::from_hsl(secondary_h, 0.15, 0.85), secondary_fixed_dim, 4.5)
    };
    let on_tertiary_fixed = if is_dark {
        ensure_rgb_contrast(Rgb::from_hsl(tertiary_h, 0.15, 0.15), tertiary_fixed, 4.5)
    } else {
        ensure_rgb_contrast(Rgb::from_hsl(tertiary_h, 0.15, 0.90), tertiary_fixed, 4.5)
    };
    let on_tertiary_fixed_variant = if is_dark {
        ensure_rgb_contrast(Rgb::from_hsl(tertiary_h, 0.15, 0.20), tertiary_fixed_dim, 4.5)
    } else {
        ensure_rgb_contrast(Rgb::from_hsl(tertiary_h, 0.15, 0.85), tertiary_fixed_dim, 4.5)
    };

    let (surface_h, surface_s, surface_l) = surface.to_hsl();
    let (surface_container_h, surface_container_s, surface_container_l) = surface_container.to_hsl();
    let surface_container_lowest = interpolate_color(surface, surface_container, 0.2);
    let surface_container_low = interpolate_color(surface, surface_container, 0.5);
    let surface_container_high = if is_dark {
        Rgb::from_hsl(surface_container_h, surface_container_s, (surface_container_l + 0.04).min(0.40))
    } else {
        Rgb::from_hsl(surface_container_h, surface_container_s, (surface_container_l - 0.04).max(0.60))
    };
    let surface_container_highest = if is_dark {
        Rgb::from_hsl(surface_container_h, surface_container_s, (surface_container_l + 0.08).min(0.45))
    } else {
        Rgb::from_hsl(surface_container_h, surface_container_s, (surface_container_l - 0.08).max(0.55))
    };
    let surface_dim = if is_dark {
        Rgb::from_hsl(surface_h, surface_s, (surface_l - 0.04).max(0.02))
    } else {
        Rgb::from_hsl(surface_container_h, surface_container_s, (surface_container_l - 0.12).max(0.50))
    };
    let surface_bright = if is_dark {
        Rgb::from_hsl(surface_container_h, surface_container_s, (surface_container_l + 0.12).min(0.50))
    } else {
        Rgb::from_hsl(surface_h, surface_s, (surface_l + 0.03).min(0.98))
    };

    let outline = ensure_rgb_contrast(outline_variant, surface, 3.0);
    let scrim = Rgb::new(0, 0, 0);
    let inverse_surface = if is_dark {
        Rgb::from_hsl(surface_h, 0.08, 0.90)
    } else {
        Rgb::from_hsl(surface_h, 0.08, 0.15)
    };
    let inverse_on_surface = if is_dark {
        Rgb::from_hsl(surface_h, 0.05, 0.15)
    } else {
        Rgb::from_hsl(surface_h, 0.05, 0.90)
    };
    let inverse_primary = if is_dark {
        Rgb::from_hsl(primary_h, (primary_s * 0.8).max(0.5), 0.40)
    } else {
        Rgb::from_hsl(primary_h, (primary_s * 0.8).max(0.5), 0.70)
    };
    let background = surface;
    let on_background = on_surface;

    let mut result = TokenMap::new();
    set_token(&mut result, "source_color", primary);
    set_token(&mut result, "primary", primary);
    set_token(&mut result, "on_primary", on_primary);
    set_token(&mut result, "primary_container", primary_container);
    set_token(&mut result, "on_primary_container", on_primary_container);
    set_token(&mut result, "primary_fixed", primary_fixed);
    set_token(&mut result, "primary_fixed_dim", primary_fixed_dim);
    set_token(&mut result, "on_primary_fixed", on_primary_fixed);
    set_token(&mut result, "on_primary_fixed_variant", on_primary_fixed_variant);
    set_token(&mut result, "secondary", secondary);
    set_token(&mut result, "on_secondary", on_secondary);
    set_token(&mut result, "secondary_container", secondary_container);
    set_token(&mut result, "on_secondary_container", on_secondary_container);
    set_token(&mut result, "secondary_fixed", secondary_fixed);
    set_token(&mut result, "secondary_fixed_dim", secondary_fixed_dim);
    set_token(&mut result, "on_secondary_fixed", on_secondary_fixed);
    set_token(&mut result, "on_secondary_fixed_variant", on_secondary_fixed_variant);
    set_token(&mut result, "tertiary", tertiary);
    set_token(&mut result, "on_tertiary", on_tertiary);
    set_token(&mut result, "tertiary_container", tertiary_container);
    set_token(&mut result, "on_tertiary_container", on_tertiary_container);
    set_token(&mut result, "tertiary_fixed", tertiary_fixed);
    set_token(&mut result, "tertiary_fixed_dim", tertiary_fixed_dim);
    set_token(&mut result, "on_tertiary_fixed", on_tertiary_fixed);
    set_token(&mut result, "on_tertiary_fixed_variant", on_tertiary_fixed_variant);
    set_token(&mut result, "error", error);
    set_token(&mut result, "on_error", on_error);
    set_token(&mut result, "error_container", error_container);
    set_token(&mut result, "on_error_container", on_error_container);
    set_token(&mut result, "surface", surface);
    set_token(&mut result, "on_surface", on_surface);
    set_token(&mut result, "surface_variant", surface_container);
    set_token(&mut result, "on_surface_variant", on_surface_variant);
    set_token(&mut result, "surface_dim", surface_dim);
    set_token(&mut result, "surface_bright", surface_bright);
    set_token(&mut result, "surface_container_lowest", surface_container_lowest);
    set_token(&mut result, "surface_container_low", surface_container_low);
    set_token(&mut result, "surface_container", surface_container);
    set_token(&mut result, "surface_container_high", surface_container_high);
    set_token(&mut result, "surface_container_highest", surface_container_highest);
    set_token(&mut result, "surface_tint", primary);
    set_token(&mut result, "outline", outline);
    set_token(&mut result, "outline_variant", outline_variant);
    set_token(&mut result, "shadow", scrim);
    set_token(&mut result, "hover", palette.hover);
    set_token(&mut result, "on_hover", palette.on_hover);
    set_token(&mut result, "scrim", scrim);
    set_token(&mut result, "inverse_surface", inverse_surface);
    set_token(&mut result, "inverse_on_surface", inverse_on_surface);
    set_token(&mut result, "inverse_primary", inverse_primary);
    set_token(&mut result, "background", background);
    set_token(&mut result, "on_background", on_background);
    result
}

/// Wallpaper schemes have no hover role of their own: hover uses the muted
/// tertiary container, so it stays calmer than the accent.
pub fn set_generated_hover_tokens(tokens: &mut TokenMap) {
    let hover = tokens.get("tertiary_container").copied().unwrap_or(0);
    let on_hover = tokens.get("on_tertiary_container").copied().unwrap_or(0);
    tokens.insert("hover".to_owned(), hover);
    tokens.insert("on_hover".to_owned(), on_hover);
}

/// The dark elevation ladder plus the two terminal tokens that are the
/// background itself.
const SURFACE_RAMP: [&str; 12] = [
    "background",
    "surface",
    "surface_variant",
    "surface_dim",
    "surface_bright",
    "surface_container_lowest",
    "surface_container_low",
    "surface_container",
    "surface_container_high",
    "surface_container_highest",
    "terminal_background",
    "terminal_cursor_text",
];

fn lower_tone(argb: u32, shift: f64) -> u32 {
    let mut hct = Hct::from_argb(argb);
    hct.set_tone((hct.tone() - shift).max(0.0));
    hct.argb()
}

pub fn apply_pure_black_dark(dark_tokens: &mut TokenMap) {
    let Some(base) = dark_tokens.get("surface").copied() else {
        return;
    };
    let shift = Hct::from_argb(base).tone();
    if shift <= 0.0 {
        return;
    }
    for key in SURFACE_RAMP {
        if let Some(value) = dark_tokens.get_mut(key) {
            *value = lower_tone(*value, shift);
        }
    }
}

pub fn apply_high_contrast(tokens: &mut TokenMap, is_dark: bool) {
    for (key, value) in tokens.iter_mut() {
        let mut hct = Hct::from_argb(*value);
        let mut tone = hct.tone();
        if key == "outline" || key == "outline_variant" {
            tone = if is_dark { tone.max(80.0) } else { tone.min(20.0) };
        } else if tone < 50.0 {
            tone = (tone - 20.0).max(0.0);
        } else {
            tone = (tone + 20.0).min(100.0);
        }
        hct.set_tone(tone);
        *value = hct.argb();
    }
}
