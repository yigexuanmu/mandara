//! Terminal ANSI generation, ported from Noctalia's `theme/fixed_palette.cpp`
//! and `theme/contrast.cpp`.

use std::collections::BTreeMap;

use super::hct::Hct;
use super::math::{diff_degrees, ensure_contrast, is_dark, rotation_direction, sanitize_degrees};

type TokenMap = BTreeMap<String, u32>;

const OPAQUE_BLACK: u32 = 0xff00_0000;
const OPAQUE_WHITE: u32 = 0xffff_ffff;

/// Lightness step between a normal ANSI color and its bright variant.
const ANSI_BRIGHT_TONE_STEP: f64 = 12.0;
/// Below this chroma a hue is noise (monochrome schemes).
const ANSI_MIN_HUE_CHROMA: f64 = 12.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AnsiPair {
    pub normal: u32,
    pub bright: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AnsiColors {
    pub red: AnsiPair,
    pub green: AnsiPair,
    pub yellow: AnsiPair,
    pub blue: AnsiPair,
    pub magenta: AnsiPair,
    pub cyan: AnsiPair,
}

fn bright_tone(tone: f64, dark_background: bool) -> f64 {
    (if dark_background { tone + ANSI_BRIGHT_TONE_STEP } else { tone - ANSI_BRIGHT_TONE_STEP }).clamp(0.0, 100.0)
}

// --- Palette style: ANSI colors come from the scheme roles. ---

/// Two ANSI colors closer than this (CAM16-UCS distance) read as the same.
const ANSI_MIN_DISTANCE: f64 = 8.0;
const ANSI_SEPARATION_HUE_STEP: f64 = 24.0;
const ANSI_SEPARATION_TONE_STEP: f64 = 8.0;
const PALETTE_BRIGHT_TONE_STEP: f64 = 6.0;
const PALETTE_BRIGHT_CHROMA_SCALE: f64 = 1.35;
const ANSI_MIN_BRIGHT_DISTANCE: f64 = 3.0;
const ANSI_MAX_SEPARATION_STEPS: i32 = 6;
const ANSI_BRIGHT_SEPARATION_TONE_STEP: f64 = 2.0;

fn ucs_distance(a: Hct, b: Hct) -> f64 {
    let ca = super::hct::cam_from_argb(a.argb());
    let cb = super::hct::cam_from_argb(b.argb());
    ((ca.jstar - cb.jstar).powi(2) + (ca.astar - cb.astar).powi(2) + (ca.bstar - cb.bstar).powi(2)).sqrt()
}

fn nearest_distance(color: Hct, taken: &[Hct]) -> f64 {
    let mut nearest = f64::MAX;
    for &other in taken {
        nearest = nearest.min(ucs_distance(color, other));
    }
    nearest
}

#[derive(Copy, Clone)]
struct ToneRange {
    min: f64,
    max: f64,
}

impl ToneRange {
    const FULL: Self = Self { min: 0.0, max: 100.0 };
    fn contains(self, tone: f64) -> bool {
        tone >= self.min && tone <= self.max
    }
}

fn ensure_terminal_text_contrast(foreground: u32, background: u32) -> u32 {
    ensure_contrast(foreground, background, 4.5, 0)
}

fn distinct_color(color: Hct, taken: &[Hct], background: u32, range: ToneRange, tone_step: f64) -> Hct {
    let readable = |hue: f64, tone: f64| {
        Hct::from_argb(ensure_terminal_text_contrast(Hct::from_hct(hue, color.chroma(), tone.clamp(0.0, 100.0)).argb(), background))
    };
    let mut best = readable(color.hue(), color.tone());
    let mut best_distance = nearest_distance(best, taken);
    let mut consider = |hue: f64, tone: f64| {
        if best_distance >= ANSI_MIN_DISTANCE || !range.contains(tone) {
            return;
        }
        let candidate = readable(hue, tone);
        if !range.contains(candidate.tone()) {
            return;
        }
        let distance = nearest_distance(candidate, taken);
        if distance > best_distance {
            best = candidate;
            best_distance = distance;
        }
    };
    if color.chroma() >= ANSI_MIN_HUE_CHROMA {
        for step in 1..=ANSI_MAX_SEPARATION_STEPS {
            for sign in [1.0, -1.0] {
                consider(sanitize_degrees(color.hue() + sign * f64::from(step) * ANSI_SEPARATION_HUE_STEP), color.tone());
            }
        }
    }
    for step in 1..=ANSI_MAX_SEPARATION_STEPS {
        for sign in [1.0, -1.0] {
            consider(color.hue(), color.tone() + sign * f64::from(step) * tone_step);
        }
    }
    best
}

fn token_or(tokens: &TokenMap, key: &str, fallback: u32) -> u32 {
    tokens.get(key).copied().unwrap_or(fallback)
}

fn set_missing(tokens: &mut TokenMap, key: &str, value: u32) {
    tokens.entry(key.to_owned()).or_insert(value);
}

pub fn palette_ansi_colors(tokens: &TokenMap, foreground: u32, background: u32) -> AnsiColors {
    let primary = token_or(tokens, "primary", foreground);
    let secondary = token_or(tokens, "secondary", primary);
    let roles = [
        token_or(tokens, "error", foreground),
        primary,
        secondary,
        token_or(tokens, "tertiary", secondary),
        token_or(tokens, "primary_fixed_dim", primary),
        token_or(tokens, "secondary_fixed_dim", secondary),
    ];
    let dark_background = is_dark(background);
    let min_normal_tone = if dark_background { 0.0 } else { PALETTE_BRIGHT_TONE_STEP };
    let max_normal_tone = if dark_background { 100.0 - PALETTE_BRIGHT_TONE_STEP } else { 100.0 };
    let mut normals: Vec<Hct> = Vec::with_capacity(roles.len());
    let mut brights: Vec<Hct> = Vec::with_capacity(roles.len());
    let mut pairs = [AnsiPair { normal: 0, bright: 0 }; 6];
    for (i, role_argb) in roles.iter().enumerate() {
        let mut role = Hct::from_argb(*role_argb);
        role.set_tone(role.tone().clamp(min_normal_tone, max_normal_tone));
        let normal = distinct_color(role, &normals, background, ToneRange::FULL, ANSI_SEPARATION_TONE_STEP);
        let bright_base = Hct::from_hct(
            normal.hue(),
            normal.chroma() * PALETTE_BRIGHT_CHROMA_SCALE,
            if dark_background { normal.tone() + PALETTE_BRIGHT_TONE_STEP } else { normal.tone() - PALETTE_BRIGHT_TONE_STEP },
        );
        let bright_range = if dark_background {
            ToneRange { min: normal.tone() + 1.0, max: 100.0 }
        } else {
            ToneRange { min: 0.0, max: normal.tone() - 1.0 }
        };
        let mut bright = distinct_color(bright_base, &brights, background, bright_range, ANSI_BRIGHT_SEPARATION_TONE_STEP);
        if ucs_distance(bright, normal) < ANSI_MIN_BRIGHT_DISTANCE {
            brights.push(normal);
            bright = distinct_color(bright_base, &brights, background, bright_range, ANSI_BRIGHT_SEPARATION_TONE_STEP);
            brights.pop();
        }
        brights.push(bright);
        pairs[i] = AnsiPair { normal: normal.argb(), bright: bright.argb() };
        normals.push(normal);
    }
    AnsiColors {
        red: pairs[0],
        green: pairs[1],
        yellow: pairs[2],
        blue: pairs[3],
        magenta: pairs[4],
        cyan: pairs[5],
    }
}

// --- Standard style: canonical ANSI hues. ---

const ANSI_RED_HUE: f64 = 27.0;
const ANSI_YELLOW_HUE: f64 = 100.0;
const ANSI_GREEN_HUE: f64 = 142.0;
const ANSI_CYAN_HUE: f64 = 196.0;
const ANSI_BLUE_HUE: f64 = 270.0;
const ANSI_MAGENTA_HUE: f64 = 334.0;
const ANSI_MIN_CHROMA: f64 = 36.0;
const ANSI_MAX_CHROMA: f64 = 64.0;
const ANSI_MAX_HARMONIZE_DEGREES: f64 = 15.0;
const ANSI_DARK_NORMAL_TONE: f64 = 70.0;
const ANSI_LIGHT_NORMAL_TONE: f64 = 45.0;

fn harmonize_hue(hue: f64, accent: Hct) -> f64 {
    if accent.chroma() < ANSI_MIN_HUE_CHROMA {
        return hue;
    }
    let rotation = (diff_degrees(hue, accent.hue()) * 0.5).min(ANSI_MAX_HARMONIZE_DEGREES);
    sanitize_degrees(hue + rotation * rotation_direction(hue, accent.hue()))
}

fn standard_ansi_pair(hue: f64, accent: Hct, background: u32) -> AnsiPair {
    let chroma = accent.chroma().clamp(ANSI_MIN_CHROMA, ANSI_MAX_CHROMA);
    let harmonized_hue = harmonize_hue(hue, accent);
    let dark_background = is_dark(background);
    let normal_tone = if dark_background { ANSI_DARK_NORMAL_TONE } else { ANSI_LIGHT_NORMAL_TONE };
    let at = |tone: f64| {
        ensure_terminal_text_contrast(Hct::from_hct(harmonized_hue, chroma, tone).argb(), background)
    };
    AnsiPair { normal: at(normal_tone), bright: at(bright_tone(normal_tone, dark_background)) }
}

pub fn standard_ansi_colors(tokens: &TokenMap, foreground: u32, background: u32) -> AnsiColors {
    let accent = Hct::from_argb(token_or(tokens, "primary", foreground));
    AnsiColors {
        red: standard_ansi_pair(ANSI_RED_HUE, accent, background),
        green: standard_ansi_pair(ANSI_GREEN_HUE, accent, background),
        yellow: standard_ansi_pair(ANSI_YELLOW_HUE, accent, background),
        blue: standard_ansi_pair(ANSI_BLUE_HUE, accent, background),
        magenta: standard_ansi_pair(ANSI_MAGENTA_HUE, accent, background),
        cyan: standard_ansi_pair(ANSI_CYAN_HUE, accent, background),
    }
}

fn write_ansi_colors(tokens: &mut TokenMap, colors: &AnsiColors, only_missing: bool) {
    let mut put = |key: &str, value: u32| {
        if only_missing {
            set_missing(tokens, key, value);
        } else {
            tokens.insert(key.to_owned(), value);
        }
    };
    put("terminal_normal_red", colors.red.normal);
    put("terminal_normal_green", colors.green.normal);
    put("terminal_normal_yellow", colors.yellow.normal);
    put("terminal_normal_blue", colors.blue.normal);
    put("terminal_normal_magenta", colors.magenta.normal);
    put("terminal_normal_cyan", colors.cyan.normal);
    put("terminal_bright_red", colors.red.bright);
    put("terminal_bright_green", colors.green.bright);
    put("terminal_bright_yellow", colors.yellow.bright);
    put("terminal_bright_blue", colors.blue.bright);
    put("terminal_bright_magenta", colors.magenta.bright);
    put("terminal_bright_cyan", colors.cyan.bright);
}

/// Fills missing terminal tokens from the M3 roles (`terminal_colors = "palette"`).
pub fn synthesize_terminal_palette_tokens(tokens: &mut TokenMap) {
    let background = token_or(tokens, "background", token_or(tokens, "surface", OPAQUE_BLACK));
    let foreground = token_or(tokens, "on_surface", OPAQUE_WHITE);
    let surface = token_or(tokens, "surface", background);
    let surface_variant = token_or(tokens, "surface_variant", surface);
    let on_surface_variant = token_or(tokens, "on_surface_variant", foreground);
    let outline = token_or(tokens, "outline", on_surface_variant);

    set_missing(tokens, "terminal_foreground", foreground);
    set_missing(tokens, "terminal_background", background);
    set_missing(tokens, "terminal_cursor", foreground);
    set_missing(tokens, "terminal_cursor_text", background);
    set_missing(tokens, "terminal_selection_fg", on_surface_variant);
    set_missing(tokens, "terminal_selection_bg", surface_variant);

    set_missing(tokens, "terminal_normal_black", surface_variant);
    set_missing(tokens, "terminal_normal_white", on_surface_variant);
    set_missing(tokens, "terminal_bright_black", outline);
    set_missing(tokens, "terminal_bright_white", foreground);

    let terminal_background = token_or(tokens, "terminal_background", background);
    let colors = palette_ansi_colors(tokens, foreground, terminal_background);
    write_ansi_colors(tokens, &colors, true);
}

/// Overwrites the six normal / bright color pairs with the standard ANSI hues.
pub fn apply_standard_terminal_colors(tokens: &mut TokenMap) {
    let background = token_or(tokens, "background", token_or(tokens, "surface", OPAQUE_BLACK));
    let foreground = token_or(tokens, "on_surface", OPAQUE_WHITE);
    let terminal_background = token_or(tokens, "terminal_background", background);
    let colors = standard_ansi_colors(tokens, foreground, terminal_background);
    write_ansi_colors(tokens, &colors, false);
}
