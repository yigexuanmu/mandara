//! Port of Noctalia's colour service (`src/theme/` in noctalia-dev/noctalia):
//! matugen-compatible wallpaper seed extraction, Material 3 dynamic schemes
//! and 49-role resolution, palette / standard terminal ANSI generation, fixed
//! palette expansion, and the pure-black / high-contrast transforms.

pub mod ansi;
pub mod fixed_palette;
pub mod hct;
pub mod math;
pub mod quantize;
pub mod scheme;

use std::collections::BTreeMap;

use hct::Hct;
use scheme::{material_tokens, make_dynamic_scheme};

pub use ansi::{AnsiColors, AnsiPair, apply_standard_terminal_colors, palette_ansi_colors, standard_ansi_colors, synthesize_terminal_palette_tokens};
pub use fixed_palette::{
    FixedPalette, Rgb, apply_high_contrast, apply_pure_black_dark, expand_fixed_palette_mode, set_generated_hover_tokens,
};
pub use quantize::{extract_seed, ranked_seeds};
pub use scheme::TonalPaletteSet;

pub type TokenMap = BTreeMap<String, u32>;

/// Noctalia's material scheme names (`m3-tonal-spot`, `m3-content`, ...).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scheme {
    TonalSpot,
    #[default]
    Content,
    FruitSalad,
    Rainbow,
    Monochrome,
    /// Mandara-only Material 3 style (Noctalia has no Vibrant scheme).
    Vibrant,
    /// Mandara-only Material 3 style (Noctalia has no Expressive scheme).
    Expressive,
    /// Mandara-only Material 3 style (Noctalia has no Neutral scheme).
    Neutral,
    /// Mandara's Content style: seed colour as-is with a complementary
    /// tertiary (upstream v0.87's `Content`, distinct from Noctalia's Content
    /// that stands in for `Fidelity`).
    Seeded,
}

/// A generated dark + light token pair, matching noctalia's `GeneratedPalette`.
#[derive(Clone, Debug, Default)]
pub struct Generated {
    pub dark: TokenMap,
    pub light: TokenMap,
}

impl Generated {
    pub fn mode(&mut self, dark: bool) -> &mut TokenMap {
        if dark { &mut self.dark } else { &mut self.light }
    }
}

fn to_variant(scheme: Scheme) -> scheme::Variant {
    match scheme {
        Scheme::TonalSpot => scheme::Variant::TonalSpot,
        Scheme::Content => scheme::Variant::Content,
        Scheme::FruitSalad => scheme::Variant::FruitSalad,
        Scheme::Rainbow => scheme::Variant::Rainbow,
        Scheme::Monochrome => scheme::Variant::Monochrome,
        Scheme::Vibrant => scheme::Variant::Vibrant,
        Scheme::Expressive => scheme::Variant::Expressive,
        Scheme::Neutral => scheme::Variant::Neutral,
        Scheme::Seeded => scheme::Variant::Seeded,
    }
}

/// Builds the dark and light token maps from an already-resolved seed colour.
pub fn generate_from_seed(seed: u32, scheme_kind: Scheme) -> Generated {
    let variant = to_variant(scheme_kind);
    let source = Hct::from_argb(seed);
    let mut dark = material_tokens(&make_dynamic_scheme(source.argb(), variant, true));
    let mut light = material_tokens(&make_dynamic_scheme(source.argb(), variant, false));
    dark.insert("source_color".to_owned(), seed);
    light.insert("source_color".to_owned(), seed);
    let mut out = Generated { dark, light };
    for tokens in [&mut out.dark, &mut out.light] {
        set_generated_hover_tokens(tokens);
        synthesize_terminal_palette_tokens(tokens);
    }
    out
}

/// The six tonal palettes of a noctalia M3 scheme, matching
/// [`generate_from_seed`] for the same seed and scheme.
pub fn tonal_palettes(seed: u32, scheme_kind: Scheme, is_dark: bool) -> TonalPaletteSet {
    make_dynamic_scheme(seed, to_variant(scheme_kind), is_dark).palettes()
}

/// Shrinks any RGBA image to the 112×112 buffer noctalia quantizes (image
/// crate's triangle filter; the same algorithm as `image_loader.cpp`).
pub fn resize_to_112(img: &image::RgbaImage) -> Vec<u8> {
    let resized = image::imageops::resize(img, 112, 112, image::imageops::FilterType::Triangle);
    let mut rgb = Vec::with_capacity(112 * 112 * 3);
    for p in resized.pixels() {
        rgb.extend_from_slice(&p.0[..3]);
    }
    rgb
}

/// Runs noctalia's `generateMaterial` on a 112×112 RGB buffer.
pub fn generate_material(rgb112: &[u8], scheme_kind: Scheme) -> Generated {
    generate_from_seed(extract_seed(rgb112), scheme_kind)
}

/// Resizes the image to 112×112, extracts the seed exactly like noctalia's
/// `generateMaterial`, and builds both modes.
pub fn generate_from_image(img: &image::RgbaImage, scheme_kind: Scheme) -> Generated {
    generate_material(&resize_to_112(img), scheme_kind)
}

/// Token value as `#rrggbb`.
pub fn hex(argb: u32) -> String {
    format!("#{:06x}", argb & 0x00ff_ffff)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> TokenMap {
        text.lines()
            .filter_map(|line| {
                let (k, v) = line.split_once('=')?;
                let v = v.trim().trim_start_matches('#');
                Some((k.trim().to_owned(), 0xff00_0000 | u32::from_str_radix(v, 16).ok()?))
            })
            .collect()
    }

    #[test]
    fn content_scheme_matches_noctalia_oracle() {
        let generated = generate_from_seed(0xffabc9f1, Scheme::Content);
        assert_eq!(generated.dark, parse(include_str!("testdata/content_dark.txt")));
        assert_eq!(generated.light, parse(include_str!("testdata/content_light.txt")));
        let spot = generate_from_seed(0xffe9c07f, Scheme::TonalSpot);
        assert_eq!(spot.dark, parse(include_str!("testdata/tonal_spot_dark.txt")));
    }

    #[test]
    fn standard_terminal_matches_noctalia_oracle() {
        let mut tokens = generate_from_seed(0xffabc9f1, Scheme::Content).dark;
        apply_standard_terminal_colors(&mut tokens);
        let expected = parse(include_str!("testdata/standard_dark.txt"));
        for (key, value) in &expected {
            assert_eq!(tokens.get(key), Some(value), "{key}");
        }
    }
}
