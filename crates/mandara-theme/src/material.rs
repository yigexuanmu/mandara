//! CAM16/HCT Material 3 bridge: wallpaper / album-art quantization and
//! dynamic tonal schemes mapped onto Mandara tokens.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use material_colors::color::Rgb;
use material_colors::hct::Hct;
use material_colors::scheme::Scheme;
use serde::{Deserialize, Serialize};

pub use mandara_media::picture::{open_image, open_shared};

use crate::color::Color;
use crate::noctalia;
use crate::palette::{MandaraPalette, accent_gradient_end_for, glow_for};

/// Material 3 dynamic scheme flavours exposed in the Studio.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SchemeVariant {
    #[default]
    TonalSpot,
    Vibrant,
    Expressive,
    Fidelity,
    FruitSalad,
    Monochrome,
    /// Close to gray, with a breath of the color.
    Neutral,
    /// The color exactly as it is, on surfaces tinted with it.
    Content,
    /// A playful accent over plain gray surfaces.
    Rainbow,
}

impl SchemeVariant {
    pub const ALL: [SchemeVariant; 9] = [
        SchemeVariant::TonalSpot,
        SchemeVariant::Vibrant,
        SchemeVariant::Expressive,
        SchemeVariant::Fidelity,
        SchemeVariant::FruitSalad,
        SchemeVariant::Monochrome,
        SchemeVariant::Neutral,
        SchemeVariant::Content,
        SchemeVariant::Rainbow,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            SchemeVariant::TonalSpot => "Tonal Spot",
            SchemeVariant::Vibrant => "Vibrant",
            SchemeVariant::Expressive => "Expressive",
            SchemeVariant::Fidelity => "Fidelity",
            SchemeVariant::FruitSalad => "Fruit Salad",
            SchemeVariant::Monochrome => "Monochrome",
            SchemeVariant::Neutral => "Neutral",
            SchemeVariant::Content => "Content",
            SchemeVariant::Rainbow => "Rainbow",
        }
    }

}

/// A dominant color cluster extracted from an image.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeedColor {
    pub color: Color,
    /// Fraction of sampled pixels belonging to this cluster, `0..=1`.
    pub proportion: f32,
    /// CAM16 hue / chroma / tone.
    pub hue: f32,
    pub chroma: f32,
    pub tone: f32,
}

/// Errors from image-driven color extraction.
#[derive(Debug, thiserror::Error)]
pub enum ExtractError {
    #[error("failed to decode image {path}: {source}")]
    Decode {
        path: String,
        #[source]
        source: image::ImageError,
    },
    #[error("failed to decode video {path}: {reason}")]
    Video { path: String, reason: String },
    #[error("image contains no opaque pixels")]
    Empty,
}

/// Noctalia (and matugen) quantize a 112x112 triangle-resized buffer.
pub const SAMPLE_EDGE: u32 = 112;

fn from_rgb(rgb: Rgb) -> Color {
    Color::from_rgba8(rgb.red, rgb.green, rgb.blue, 255)
}

/// Extracts up to `count` seed colors ranked by Material's chroma/proportion
/// score from already-decoded pixels. Runs noctalia's exact 112x112 triangle
/// resize + Wu / WSMeans / Score pipeline.
pub fn extract_seeds_from_image(img: &image::DynamicImage, count: usize) -> Result<Vec<SeedColor>, ExtractError> {
    let resized = img.resize_exact(SAMPLE_EDGE, SAMPLE_EDGE, image::imageops::FilterType::Triangle).to_rgba8();
    seeds_from_112(&resized, count)
}

/// Samples per side of [`mean_luma`]'s grid.
const LUMA_GRID: u32 = 24;

/// Mean luma (Rec. 709 weights on sRGB values, 0–1) of the top `share` of
/// `img`, from a sparse grid of samples (no copy): how light the part of a
/// wallpaper behind a lock or login clock is.
pub fn mean_luma(img: &image::DynamicImage, share: f32) -> f32 {
    use image::GenericImageView as _;
    let (w, h) = img.dimensions();
    let rows = ((h as f32 * share.clamp(0.0, 1.0)) as u32).max(1).min(h.max(1));
    if w == 0 || h == 0 {
        return 0.0;
    }
    let mut sum = 0.0;
    for gy in 0..LUMA_GRID {
        for gx in 0..LUMA_GRID {
            let p = img.get_pixel((gx * 2 + 1) * w / (LUMA_GRID * 2), (gy * 2 + 1) * rows / (LUMA_GRID * 2));
            sum += (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])) / 255.0;
        }
    }
    sum / (LUMA_GRID * LUMA_GRID) as f32
}

/// Quantizes the 112x112 buffer exactly like noctalia's `generateMaterial`:
/// Wu seeds -> WSMeans (matugen order) -> chroma filter -> matugen Score.
fn seeds_from_112(thumb: &image::RgbaImage, count: usize) -> Result<Vec<SeedColor>, ExtractError> {
    if thumb.pixels().all(|p| p.0[3] == 0) {
        return Err(ExtractError::Empty);
    }
    let mut rgb112 = Vec::with_capacity(thumb.pixels().len() * 3);
    for p in thumb.pixels() {
        rgb112.extend_from_slice(&p.0[..3]);
    }
    seeds_from_rgb112(&rgb112, count)
}

fn seeds_from_rgb112(rgb112: &[u8], count: usize) -> Result<Vec<SeedColor>, ExtractError> {
    let pixels: Vec<[u8; 3]> = rgb112.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
    let ranked = noctalia::ranked_seeds(rgb112);
    if ranked.is_empty() {
        return Err(ExtractError::Empty);
    }
    let rgb_of = |argb: u32| [((argb >> 16) & 0xff) as i32, ((argb >> 8) & 0xff) as i32, (argb & 0xff) as i32];
    let seeds_rgb: Vec<[i32; 3]> = ranked.iter().map(|&c| rgb_of(c)).collect();
    let mut counts = vec![0u32; seeds_rgb.len()];
    for p in &pixels {
        let mut best = 0usize;
        let mut best_d = i64::MAX;
        for (i, s) in seeds_rgb.iter().enumerate() {
            let dr = i64::from(p[0] as i32 - s[0]);
            let dg = i64::from(p[1] as i32 - s[1]);
            let db = i64::from(p[2] as i32 - s[2]);
            let d = dr * dr + dg * dg + db * db;
            if d < best_d {
                best_d = d;
                best = i;
            }
        }
        counts[best] += 1;
    }
    let total = pixels.len() as f32;
    let mut seeds: Vec<SeedColor> = ranked
        .iter()
        .zip(counts.iter())
        .map(|(&argb, &count)| {
            let rgb = Rgb::new(((argb >> 16) & 0xff) as u8, ((argb >> 8) & 0xff) as u8, (argb & 0xff) as u8);
            let hct = Hct::new(rgb);
            SeedColor {
                color: from_rgb(rgb),
                proportion: count as f32 / total,
                hue: hct.get_hue() as f32,
                chroma: hct.get_chroma() as f32,
                tone: hct.get_tone() as f32,
            }
        })
        .collect();
    seeds.truncate(count.max(1));
    Ok(seeds)
}

/// Cache of the 112×112 triangle buffer for a wallpaper, keyed by path,
/// file length and modification time. Decoding a multi-megapixel wallpaper
/// and resizing it to 112×112 costs ~100 ms (more than 200 ms in debug
/// builds); the same wallpaper is re-queried on every dark/light switch,
/// every Studio preview and every app-theme export. Keeping the small
/// `112*112*3` byte buffer makes those repeats nearly free while staying
/// bit-identical to noctalia's pipeline.
#[derive(Eq, Hash, PartialEq)]
struct ThumbKey {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

static THUMB_CACHE: OnceLock<Mutex<HashMap<ThumbKey, Vec<u8>>>> = OnceLock::new();

/// Returns the cached 112×112 RGB buffer for `path`, if the file is unchanged.
fn cached_rgb112(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    let key = ThumbKey { path: path.to_path_buf(), len: meta.len(), modified: meta.modified().ok() };
    THUMB_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()?
        .get(&key)
        .cloned()
}

fn remember_rgb112(path: &Path, rgb: Vec<u8>) {
    let Ok(meta) = std::fs::metadata(path) else { return };
    let key = ThumbKey { path: path.to_path_buf(), len: meta.len(), modified: meta.modified().ok() };
    let Ok(mut cache) = THUMB_CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock() else { return };
    // Bound the cache to a handful of wallpapers (each buffer is ~37 KB).
    if cache.len() >= 16 && !cache.contains_key(&key) {
        cache.clear();
    }
    cache.insert(key, rgb);
}

/// Decodes `path` and extracts its seed colors using noctalia's pipeline.
/// Video wallpapers (`.webm`, `.mkv`, `.ivf`) use a representative frame.
pub fn extract_seeds(path: &Path, count: usize) -> Result<Vec<SeedColor>, ExtractError> {
    let thumb = match cached_rgb112(path) {
        Some(rgb) => rgb,
        None => {
            let rgba = if mandara_media::is_video(path) {
                let frame = mandara_media::representative_frame(path).map_err(|reason| ExtractError::Video { path: path.display().to_string(), reason })?;
                image::DynamicImage::ImageRgba8(frame)
                    .resize_exact(SAMPLE_EDGE, SAMPLE_EDGE, image::imageops::FilterType::Triangle)
                    .to_rgba8()
            } else {
                let img = open_shared(path).map_err(|source| ExtractError::Decode { path: path.display().to_string(), source })?;
                img.resize_exact(SAMPLE_EDGE, SAMPLE_EDGE, image::imageops::FilterType::Triangle)
                    .to_rgba8()
            };
            if rgba.pixels().all(|p| p.0[3] == 0) {
                return Err(ExtractError::Empty);
            }
            let mut rgb = Vec::with_capacity(rgba.pixels().len() * 3);
            for p in rgba.pixels() {
                rgb.extend_from_slice(&p.0[..3]);
            }
            remember_rgb112(path, rgb.clone());
            rgb
        }
    };
    seeds_from_rgb112(&thumb, count)
}

fn to_argb(c: Color) -> u32 {
    let [r, g, b, _] = c.to_rgba8();
    0xff00_0000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

fn from_argb(argb: u32) -> Color {
    Color::from_rgba8(((argb >> 16) & 0xff) as u8, ((argb >> 8) & 0xff) as u8, (argb & 0xff) as u8, 255)
}

fn noctalia_scheme(variant: SchemeVariant) -> noctalia::Scheme {
    match variant {
        SchemeVariant::TonalSpot => noctalia::Scheme::TonalSpot,
        SchemeVariant::Vibrant => noctalia::Scheme::Vibrant,
        SchemeVariant::Expressive => noctalia::Scheme::Expressive,
        SchemeVariant::Fidelity => noctalia::Scheme::Content,
        SchemeVariant::FruitSalad => noctalia::Scheme::FruitSalad,
        SchemeVariant::Monochrome => noctalia::Scheme::Monochrome,
        SchemeVariant::Neutral => noctalia::Scheme::Neutral,
        SchemeVariant::Content => noctalia::Scheme::Seeded,
        SchemeVariant::Rainbow => noctalia::Scheme::Rainbow,
    }
}

/// Builds a Material 3 scheme from a seed with noctalia's port of the
/// dynamic-scheme resolver and maps the noctalia tokens onto Mandara tokens.
pub fn palette_from_seed(seed: Color, variant: SchemeVariant, is_dark: bool) -> MandaraPalette {
    let generated = noctalia::generate_from_seed(to_argb(seed), noctalia_scheme(variant));
    let tokens = if is_dark { &generated.dark } else { &generated.light };
    let palettes = noctalia::tonal_palettes(to_argb(seed), noctalia_scheme(variant), is_dark);
    palette_from_noctalia(tokens, is_dark, format!("Dynamic · {}", variant.display_name()), palettes)
}

/// Maps a noctalia token map onto the Mandara semantic palette.
pub fn palette_from_noctalia(
    tokens: &noctalia::TokenMap,
    is_dark: bool,
    name: String,
    palettes: noctalia::TonalPaletteSet,
) -> MandaraPalette {
    let c = |key: &str| from_argb(tokens.get(key).copied().unwrap_or(0xff42_85f4));
    let primary = c("primary");
    let surface_base = c("surface");
    let rim_light = Color::oklcha(
        pick(RIM_LIGHT_L, is_dark),
        (primary.chroma() * RIM_LIGHT_CHROMA_SHARE).min(RIM_LIGHT_CHROMA_MAX),
        primary.hue(),
        pick(RIM_LIGHT_ALPHA, is_dark),
    );
    let rim_shadow = Color::oklcha(pick(RIM_SHADOW_L, is_dark), surface_base.chroma() * RIM_SHADOW_CHROMA_SHARE, surface_base.hue(), pick(RIM_SHADOW_ALPHA, is_dark));
    let status = |hex: &str| {
        let base = Color::hex(hex);
        let base = if is_dark { base } else { base.lighten(-STATUS_LIGHT_THEME_DARKEN) };
        base.harmonize_toward(primary).gamut_mapped()
    };
    let error = c("error");
    MandaraPalette {
        name: name.into(),
        is_dark,
        surface_dim: c("surface_dim"),
        surface_base,
        surface_container_low: c("surface_container_low"),
        surface_container: c("surface_container"),
        surface_container_high: c("surface_container_high"),
        surface_glass_tint: surface_base.with_alpha(GLASS_TINT_ALPHA),
        specular_rim_light: rim_light,
        specular_rim_shadow: rim_shadow,
        on_surface: c("on_surface"),
        on_surface_variant: c("on_surface_variant"),
        outline: c("outline"),
        error,
        surface_variant: c("surface_variant"),
        primary_fixed_dim: c("primary_fixed_dim"),
        secondary_fixed_dim: c("secondary_fixed_dim"),
        primary,
        on_primary: c("on_primary"),
        primary_container: c("primary_container"),
        primary_glow: glow_for(primary, is_dark),
        secondary: c("secondary"),
        tertiary: c("tertiary"),
        accent_gradient_start: primary,
        accent_gradient_end: accent_gradient_end_for(primary),
        urgent_coral: error.mix(status(STATUS_CORAL), CORAL_MIX),
        success_emerald: status(STATUS_EMERALD),
        warning_amber: status(STATUS_AMBER),
        m3_palette: Some(std::sync::Arc::new(crate::palette::M3Palette {
            tokens: tokens
                .iter()
                .map(|(key, &argb)| (key.clone(), from_argb(argb)))
                .collect(),
            palettes,
        })),
        terminal_colors: crate::palette::TerminalColors::Palette,
        pure_black_dark: false,
    }
}

/// Specular rim light: OKLCH lightness and alpha on dark / light themes,
/// the share of the primary's chroma it keeps and its chroma ceiling.
const RIM_LIGHT_L: (f32, f32) = (0.97, 1.0);
const RIM_LIGHT_ALPHA: (f32, f32) = (0.34, 0.85);
const RIM_LIGHT_CHROMA_SHARE: f32 = 0.12;
const RIM_LIGHT_CHROMA_MAX: f32 = 0.02;
/// Specular rim shadow: lightness, alpha (dark / light) and surface chroma share.
const RIM_SHADOW_L: (f32, f32) = (0.04, 0.35);
const RIM_SHADOW_ALPHA: (f32, f32) = (0.5, 0.18);
const RIM_SHADOW_CHROMA_SHARE: f32 = 0.5;
/// Status colors are darkened by this much OKLCH lightness on light themes.
const STATUS_LIGHT_THEME_DARKEN: f32 = 0.18;
/// Glass tint opacity over the base surface.
const GLASS_TINT_ALPHA: f32 = 0.62;
/// Signature status hues before harmonizing toward the primary.
const STATUS_CORAL: &str = "#ff7a6b";
const STATUS_EMERALD: &str = "#3ddc97";
const STATUS_AMBER: &str = "#ffc145";
/// Share of the signature coral mixed into Material's error color.
const CORAL_MIX: f32 = 0.5;

/// Picks the dark- or light-theme value of a `(dark, light)` pair.
fn pick((dark, light): (f32, f32), is_dark: bool) -> f32 {
    if is_dark { dark } else { light }
}

/// Maps a resolved Material scheme onto the Mandara semantic tokens.
pub fn palette_from_scheme(scheme: &Scheme, is_dark: bool, name: String) -> MandaraPalette {
    let c = |rgb: Rgb| from_rgb(rgb);
    let primary = c(scheme.primary);
    let surface_base = c(scheme.surface);
    let rim_light = Color::oklcha(
        pick(RIM_LIGHT_L, is_dark),
        (primary.chroma() * RIM_LIGHT_CHROMA_SHARE).min(RIM_LIGHT_CHROMA_MAX),
        primary.hue(),
        pick(RIM_LIGHT_ALPHA, is_dark),
    );
    let rim_shadow = Color::oklcha(pick(RIM_SHADOW_L, is_dark), surface_base.chroma() * RIM_SHADOW_CHROMA_SHARE, surface_base.hue(), pick(RIM_SHADOW_ALPHA, is_dark));
    let status = |hex: &str| {
        let base = Color::hex(hex);
        let base = if is_dark { base } else { base.lighten(-STATUS_LIGHT_THEME_DARKEN) };
        base.harmonize_toward(primary).gamut_mapped()
    };
    MandaraPalette {
        name: name.into(),
        is_dark,
        surface_dim: c(scheme.surface_dim),
        surface_base,
        surface_container_low: c(scheme.surface_container_low),
        surface_container: c(scheme.surface_container),
        surface_container_high: c(scheme.surface_container_high),
        surface_glass_tint: surface_base.with_alpha(GLASS_TINT_ALPHA),
        specular_rim_light: rim_light,
        specular_rim_shadow: rim_shadow,
        on_surface: c(scheme.on_surface),
        on_surface_variant: c(scheme.on_surface_variant),
        outline: c(scheme.outline),
        error: c(scheme.error),
        surface_variant: c(scheme.surface_variant),
        primary_fixed_dim: c(scheme.primary_fixed_dim),
        secondary_fixed_dim: c(scheme.secondary_fixed_dim),
        primary,
        on_primary: c(scheme.on_primary),
        primary_container: c(scheme.primary_container),
        primary_glow: glow_for(primary, is_dark),
        secondary: c(scheme.secondary),
        tertiary: c(scheme.tertiary),
        accent_gradient_start: primary,
        accent_gradient_end: accent_gradient_end_for(primary),
        urgent_coral: c(scheme.error).mix(status(STATUS_CORAL), CORAL_MIX),
        success_emerald: status(STATUS_EMERALD),
        warning_amber: status(STATUS_AMBER),
        m3_palette: None,
        terminal_colors: crate::palette::TerminalColors::Palette,
        pure_black_dark: false,
    }
}

/// Mini-palette used by the Media Island (ambient glow + FFT gradient).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MiniPalette {
    pub glow: Color,
    pub gradient_start: Color,
    pub gradient_end: Color,
    pub backdrop: Color,
    pub text: Color,
}

/// CAM16 chroma a seed needs to lead the mini-palette / to partner it.
const MINI_LEAD_CHROMA: f32 = 12.0;
const MINI_PARTNER_CHROMA: f32 = 8.0;
/// Smallest hue distance (degrees) between lead and partner.
const MINI_PARTNER_MIN_HUE_DELTA: f32 = 20.0;
/// Luminous band accents are lifted into (OKLCH lightness) and their chroma boost.
const MINI_LIFT_L: (f32, f32) = (0.68, 0.86);
const MINI_LIFT_CHROMA_BOOST: f32 = 1.1;
/// Backdrop lightness, share of the lead's chroma and chroma ceiling.
const MINI_BACKDROP_L: f32 = 0.2;
const MINI_BACKDROP_CHROMA_SHARE: f32 = 0.5;
const MINI_BACKDROP_CHROMA_MAX: f32 = 0.06;
/// Ambient glow opacity.
const MINI_GLOW_ALPHA: f32 = 0.45;
/// Text candidates: (lightness, chroma) of near-white and near-black.
const MINI_TEXT_LIGHT: (f32, f32) = (0.97, 0.01);
const MINI_TEXT_DARK: (f32, f32) = (0.15, 0.02);

impl MiniPalette {
    /// Derives a mini-palette from ranked seeds; falls back to the shell
    /// palette's accents when the art is achromatic.
    pub fn from_seeds(seeds: &[SeedColor], fallback: &MandaraPalette) -> MiniPalette {
        let lead = seeds
            .iter()
            .find(|s| s.chroma > MINI_LEAD_CHROMA)
            .map(|s| s.color)
            .unwrap_or(fallback.primary);
        let partner = seeds
            .iter()
            .filter(|s| s.chroma > MINI_PARTNER_CHROMA)
            .map(|s| s.color)
            .find(|c| crate::color::shortest_hue_delta(lead.hue(), c.hue()).abs() > MINI_PARTNER_MIN_HUE_DELTA)
            .unwrap_or_else(|| accent_gradient_end_for(lead));
        // Lift accents into a luminous band so they glow on dark glass.
        let lift = |c: Color| c.with_lightness(c.lightness().clamp(MINI_LIFT_L.0, MINI_LIFT_L.1)).scale_chroma(MINI_LIFT_CHROMA_BOOST);
        let backdrop = lead.with_lightness(MINI_BACKDROP_L).with_chroma((lead.chroma() * MINI_BACKDROP_CHROMA_SHARE).min(MINI_BACKDROP_CHROMA_MAX));
        MiniPalette {
            glow: lift(lead).with_alpha(MINI_GLOW_ALPHA),
            gradient_start: lift(lead),
            gradient_end: lift(partner),
            backdrop,
            text: backdrop.best_on(Color::oklch(MINI_TEXT_LIGHT.0, MINI_TEXT_LIGHT.1, lead.hue()), Color::oklch(MINI_TEXT_DARK.0, MINI_TEXT_DARK.1, lead.hue())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mean_luma_reads_the_top_of_a_picture() {
        let mut img = image::RgbaImage::from_pixel(64, 40, image::Rgba([240, 240, 240, 255]));
        for y in 20..40 {
            for x in 0..64 {
                img.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
        let img = image::DynamicImage::ImageRgba8(img);
        assert!(mean_luma(&img, 0.5) > 0.9, "a light top");
        assert!((mean_luma(&img, 1.0) - 0.47).abs() < 0.05, "half light, half dark");
        assert_eq!(mean_luma(&image::DynamicImage::new_rgba8(0, 0), 0.5), 0.0);
    }

    use image::{DynamicImage, Rgba, RgbaImage};

    fn split_image(left: [u8; 3], right: [u8; 3], left_share: f32) -> DynamicImage {
        let (w, h) = (200u32, 100u32);
        let split = (w as f32 * left_share) as u32;
        DynamicImage::ImageRgba8(RgbaImage::from_fn(w, h, |x, _| {
            let c = if x < split { left } else { right };
            Rgba([c[0], c[1], c[2], 255])
        }))
    }

    #[test]
    fn extracts_dominant_clusters() {
        let img = split_image([20, 120, 200], [230, 160, 40], 0.7);
        let seeds = extract_seeds_from_image(&img, 4).unwrap();
        assert!(!seeds.is_empty());
        // The blue half dominates.
        let top = seeds[0];
        assert!((200.0..280.0).contains(&top.color.hue()), "top hue {}", top.color.hue());
        assert!(top.proportion > 0.5);
    }

    #[test]
    fn repeated_extract_seeds_uses_the_cached_buffer_identically() {
        let dir = std::env::temp_dir().join(format!("mandara-seed-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("wallpaper.png");
        let img = split_image([20, 120, 200], [220, 60, 40], 0.4);
        img.save(&path).unwrap();
        let first = extract_seeds(&path, 4).unwrap();
        let second = extract_seeds(&path, 4).unwrap();
        assert_eq!(first, second, "cached reads must return bit-identical seeds");
        let from_image = extract_seeds_from_image(&img, 4).unwrap();
        assert_eq!(first, from_image, "cached path must match the direct image path");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn transparent_image_is_rejected() {
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, Rgba([0, 0, 0, 0])));
        assert!(matches!(extract_seeds_from_image(&img, 4), Err(ExtractError::Empty)));
    }

    #[test]
    fn consumed_thumbnails_keep_seed_colors_across_pixel_formats() {
        for image in [
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(257, 129, Rgba([20, 120, 200, 255]))),
            DynamicImage::ImageRgb8(image::RgbImage::from_pixel(257, 129, image::Rgb([20, 120, 200]))),
            DynamicImage::ImageLuma8(image::GrayImage::from_pixel(257, 129, image::Luma([120]))),
        ] {
            let expected = seeds_from_112(&image.resize_exact(SAMPLE_EDGE, SAMPLE_EDGE, image::imageops::FilterType::Triangle).to_rgba8(), 4).unwrap();
            assert_eq!(extract_seeds_from_image(&image, 4).unwrap(), expected);
        }
    }

    #[test]
    fn vibrant_and_expressive_keep_their_own_m3_palettes() {
        use material_colors::dynamic_color::dynamic_scheme::DynamicScheme;
        use material_colors::dynamic_color::variant::Variant;
        let seed = Color::hex("#8a5cc7");
        let [r, g, b, _] = seed.to_rgba8();
        let rgb = Rgb::new(r, g, b);
        let rgb_of = |c: Rgb| [c.red, c.green, c.blue];
        // Noctalia's Content stands in for Fidelity and already differs from
        // material-colors' Fidelity tertiary; the other styles stay exact.
        for (variant, old_variant) in [
            (SchemeVariant::TonalSpot, Variant::TonalSpot),
            (SchemeVariant::Vibrant, Variant::Vibrant),
            (SchemeVariant::Expressive, Variant::Expressive),
            (SchemeVariant::FruitSalad, Variant::FruitSalad),
            (SchemeVariant::Monochrome, Variant::Monochrome),
        ] {
            for dark in [true, false] {
                let p = palette_from_seed(seed, variant, dark);
                let old = Scheme::from(DynamicScheme::by_variant(rgb, &old_variant, dark, None));
                assert_eq!(p.primary.to_rgba8()[..3], rgb_of(old.primary), "{variant:?} dark={dark} primary");
                assert_eq!(p.secondary.to_rgba8()[..3], rgb_of(old.secondary), "{variant:?} dark={dark} secondary");
                assert_eq!(p.tertiary.to_rgba8()[..3], rgb_of(old.tertiary), "{variant:?} dark={dark} tertiary");
                assert!(p.m3_palette.is_some(), "{variant:?} keeps the full token set");
            }
        }
        for dark in [true, false] {
            let sig = |v| {
                let p = palette_from_seed(seed, v, dark);
                [p.primary, p.secondary, p.tertiary]
            };
            let spot = sig(SchemeVariant::TonalSpot);
            let vibrant = sig(SchemeVariant::Vibrant);
            let expressive = sig(SchemeVariant::Expressive);
            assert_ne!(spot, vibrant);
            assert_ne!(spot, expressive);
            assert_ne!(vibrant, expressive);
        }
    }

    #[test]
    fn every_variant_builds_accessible_palettes() {
        for seed in ["#1f8a9e", "#c2402f", "#e8b400", "#6b46c1", "#777777"] {
            let seed = Color::hex(seed);
            for variant in SchemeVariant::ALL {
                for dark in [true, false] {
                    let p = palette_from_seed(seed, variant, dark);
                    for (on, over) in [(p.on_surface, p.surface_base), (p.on_surface, p.surface_container_high), (p.on_surface_variant, p.surface_container), (p.on_primary, p.primary)] {
                        let ratio = on.contrast_ratio(over);
                        assert!(ratio >= 4.5, "{variant:?} dark={dark}: contrast {ratio:.2}");
                    }
                    assert_eq!(p.is_dark, dark);
                }
            }
        }
    }

    /// The schemes read as different palettes, and each is saved by its name.
    #[test]
    fn every_variant_has_a_character_of_its_own() {
        let of = |v| palette_from_seed(Color::hex("#c2402f"), v, true);
        for (i, a) in SchemeVariant::ALL.iter().enumerate() {
            assert_eq!(serde_json::from_value::<SchemeVariant>(serde_json::to_value(a).unwrap()).unwrap(), *a);
            for b in &SchemeVariant::ALL[i + 1..] {
                let (x, y) = (of(*a), of(*b));
                assert_ne!((x.primary.to_hex(), x.tertiary.to_hex(), x.surface_container.to_hex()), (y.primary.to_hex(), y.tertiary.to_hex(), y.surface_container.to_hex()), "{a:?} and {b:?}");
            }
        }
        assert!(of(SchemeVariant::Neutral).primary.chroma() < of(SchemeVariant::TonalSpot).primary.chroma());
        assert!(of(SchemeVariant::Rainbow).surface_container.chroma() < 0.01, "gray surfaces");
        assert!(of(SchemeVariant::Content).primary_container.chroma() > of(SchemeVariant::TonalSpot).primary_container.chroma());
    }

    #[test]
    fn mini_palette_falls_back_for_gray_art() {
        let fallback = crate::engine::default_palette(true);
        let gray = SeedColor { color: Color::hex("#808080"), proportion: 1.0, hue: 0.0, chroma: 0.0, tone: 50.0 };
        let mini = MiniPalette::from_seeds(&[gray], &fallback);
        assert!((mini.gradient_start.hue() - fallback.primary.hue()).abs() < 3.0);
    }
}
