//! Noctalia's Material 3 dynamic scheme and 49-role tone resolver, ported
//! from `theme/material/dynamic_scheme.cpp`.

use std::collections::BTreeMap;

use super::hct::{Hct, TonalPalette};
use super::math::{lab_from_argb, sanitize_degrees, sanitize_degrees_int};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Variant {
    TonalSpot,
    #[default]
    Content,
    FruitSalad,
    Rainbow,
    Monochrome,
    /// Mandara's Vibrant style (Material spec 2021 palette definitions;
    /// Noctalia only ships the five variants above).
    Vibrant,
    /// Mandara's Expressive style (Material spec 2021 palette definitions;
    /// Noctalia only ships the five variants above).
    Expressive,
    /// Mandara's Neutral style (Material spec 2021 palette definitions):
    /// near-grey with a breath of the seed's colour.
    Neutral,
    /// Mandara's Content style: the seed colour kept as-is with a complementary
    /// tertiary and seed-tinted surfaces (upstream v0.87's `Content` variant).
    /// Distinct from [`Variant::Content`], which is Noctalia's Content scheme
    /// and stands in for Material's `Fidelity` here.
    Seeded,
}

#[derive(Copy, Clone, Debug)]
pub struct DynamicScheme {
    pub source: u32,
    pub variant: Variant,
    pub is_dark: bool,
    primary: TonalPalette,
    secondary: TonalPalette,
    tertiary: TonalPalette,
    neutral: TonalPalette,
    neutral_variant: TonalPalette,
    error: TonalPalette,
}

/// The six tonal palettes of an M3 scheme, for template `palettes.*`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TonalPaletteSet {
    pub primary: TonalPalette,
    pub secondary: TonalPalette,
    pub tertiary: TonalPalette,
    pub error: TonalPalette,
    pub neutral: TonalPalette,
    pub neutral_variant: TonalPalette,
}

impl DynamicScheme {
    pub fn palettes(&self) -> TonalPaletteSet {
        TonalPaletteSet {
            primary: self.primary,
            secondary: self.secondary,
            tertiary: self.tertiary,
            error: self.error,
            neutral: self.neutral,
            neutral_variant: self.neutral_variant,
        }
    }
}

const fn trunc_abs(x: f64) -> f64 {
    ((x as i32).abs()) as f64
}

fn ratio_of_tones(a: f64, b: f64) -> f64 {
    let ya = super::math::y_from_lstar(a.clamp(0.0, 100.0));
    let yb = super::math::y_from_lstar(b.clamp(0.0, 100.0));
    (ya.max(yb) + 5.0) / (ya.min(yb) + 5.0)
}

fn lighter(tone: f64, ratio: f64) -> f64 {
    if !(0.0..=100.0).contains(&tone) {
        return -1.0;
    }
    let dark_y = super::math::y_from_lstar(tone);
    let light_y = ratio * (dark_y + 5.0) - 5.0;
    let real = (light_y.max(dark_y) + 5.0) / (light_y.min(dark_y) + 5.0);
    if real < ratio && trunc_abs(real - ratio) > 0.04 {
        return -1.0;
    }
    let v = super::math::lstar_from_y(light_y) + 0.4;
    if !(0.0..=100.0).contains(&v) { -1.0 } else { v }
}

fn darker(tone: f64, ratio: f64) -> f64 {
    if !(0.0..=100.0).contains(&tone) {
        return -1.0;
    }
    let light_y = super::math::y_from_lstar(tone);
    let dark_y = (light_y + 5.0) / ratio - 5.0;
    let real = (light_y.max(dark_y) + 5.0) / (light_y.min(dark_y) + 5.0);
    if real < ratio && trunc_abs(real - ratio) > 0.04 {
        return -1.0;
    }
    let v = super::math::lstar_from_y(dark_y) - 0.4;
    if !(0.0..=100.0).contains(&v) { -1.0 } else { v }
}

fn lighter_unsafe(tone: f64, ratio: f64) -> f64 {
    let v = lighter(tone, ratio);
    if v < 0.0 { 100.0 } else { v }
}

fn darker_unsafe(tone: f64, ratio: f64) -> f64 {
    let v = darker(tone, ratio);
    if v < 0.0 { 0.0 } else { v }
}

fn foreground_tone(bg: f64, ratio: f64) -> f64 {
    let l = lighter_unsafe(bg, ratio);
    let d = darker_unsafe(bg, ratio);
    let r_l = ratio_of_tones(l, bg);
    let r_d = ratio_of_tones(d, bg);
    if bg.round() < 60.0 {
        let negligible = trunc_abs(r_l - r_d) < 0.1 && r_l < ratio && r_d < ratio;
        return if r_l >= ratio || r_l >= r_d || negligible { l } else { d };
    }
    if r_d >= ratio || r_d >= r_l { d } else { l }
}

fn is_disliked(hct: Hct) -> bool {
    let hue = hct.hue().round();
    (90.0..=111.0).contains(&hue) && hct.chroma().round() > 16.0 && hct.tone().round() < 65.0
}

fn fix_if_disliked(hct: Hct) -> Hct {
    if is_disliked(hct) {
        Hct::from_hct(hct.hue(), hct.chroma(), 70.0)
    } else {
        hct
    }
}

fn find_desired_chroma_by_tone(hue: f64, chroma: f64, tone: f64, by_decreasing_tone: bool) -> f64 {
    let mut answer = tone;
    let mut closest = Hct::from_hct(hue, chroma, tone);
    if closest.chroma() < chroma {
        let mut peak = closest.chroma();
        while closest.chroma() < chroma {
            answer += if by_decreasing_tone { -1.0 } else { 1.0 };
            let p = Hct::from_hct(hue, chroma, answer);
            if peak > p.chroma() || trunc_abs(p.chroma() - chroma) < 0.4 {
                break;
            }
            if trunc_abs(p.chroma() - chroma) < trunc_abs(closest.chroma() - chroma) {
                closest = p;
            }
            peak = peak.max(p.chroma());
        }
    }
    answer
}

fn raw_temperature(hct: Hct) -> f64 {
    let lab = lab_from_argb(hct.argb());
    let hue = sanitize_degrees(lab.b.atan2(lab.a) * 180.0 / std::f64::consts::PI);
    let c = lab.a.hypot(lab.b);
    -0.5 + 0.02 * c.powf(1.07) * (sanitize_degrees(hue - 50.0) * std::f64::consts::PI / 180.0).cos()
}

fn content_tertiary_seed(input: Hct) -> Hct {
    let mut hcts = Vec::with_capacity(361);
    for i in 0..=360 {
        hcts.push(Hct::from_hct(i as f64, input.chroma(), input.tone()));
    }
    // std::map<double,double> keyed by hue: later entries overwrite duplicates.
    let mut by_hue: BTreeMap<u64, f64> = BTreeMap::new();
    for h in &hcts {
        by_hue.insert(h.hue().to_bits(), raw_temperature(*h));
    }
    by_hue.insert(input.hue().to_bits(), raw_temperature(input));
    let lookup = |hue: f64| by_hue[&hue.to_bits()];
    let input_temp = lookup(input.hue());
    let mut temp = [0.0; 361];
    let mut coldest = input_temp;
    let mut warmest = input_temp;
    for (i, slot) in temp.iter_mut().enumerate() {
        *slot = lookup(hcts[i].hue());
        coldest = coldest.min(*slot);
        warmest = warmest.max(*slot);
    }
    let range = warmest - coldest;
    let relative = |i: usize| if range == 0.0 { 0.5 } else { (temp[i] - coldest) / range };
    let s = input.hue().round() as i32;
    let mut last = relative(sanitize_degrees_int(s) as usize);
    let mut total = 0.0;
    for i in 0..360 {
        let r = relative(sanitize_degrees_int(s + i) as usize);
        total += (r - last).abs();
        last = r;
    }
    let step = total / 6.0;
    last = relative(sanitize_degrees_int(s) as usize);
    let mut acc = 0.0;
    for k in 1..=360 {
        let idx = sanitize_degrees_int(s + k);
        let r = relative(idx as usize);
        acc += (r - last).abs();
        last = r;
        if acc >= step {
            return hcts[idx as usize];
        }
    }
    hcts[sanitize_degrees_int(s + 360) as usize]
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Role {
    Background,
    OnBackground,
    Surface,
    SurfaceDim,
    SurfaceBright,
    SurfaceContainerLowest,
    SurfaceContainerLow,
    SurfaceContainer,
    SurfaceContainerHigh,
    SurfaceContainerHighest,
    OnSurface,
    SurfaceVariant,
    OnSurfaceVariant,
    InverseSurface,
    InverseOnSurface,
    Outline,
    OutlineVariant,
    Shadow,
    Scrim,
    SurfaceTint,
    Primary,
    OnPrimary,
    PrimaryContainer,
    OnPrimaryContainer,
    InversePrimary,
    Secondary,
    OnSecondary,
    SecondaryContainer,
    OnSecondaryContainer,
    Tertiary,
    OnTertiary,
    TertiaryContainer,
    OnTertiaryContainer,
    Error,
    OnError,
    ErrorContainer,
    OnErrorContainer,
    PrimaryFixed,
    PrimaryFixedDim,
    OnPrimaryFixed,
    OnPrimaryFixedVariant,
    SecondaryFixed,
    SecondaryFixedDim,
    OnSecondaryFixed,
    OnSecondaryFixedVariant,
    TertiaryFixed,
    TertiaryFixedDim,
    OnTertiaryFixed,
    OnTertiaryFixedVariant,
    HighestSurface,
    None,
}

const ROLE_COUNT: usize = Role::HighestSurface as usize;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Pal {
    P,
    S,
    T,
    N,
    Nv,
    E,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Polarity {
    Nearer,
    Lighter,
}

#[derive(Copy, Clone, Default)]
struct Tones {
    dark: f64,
    light: f64,
}

#[derive(Copy, Clone)]
struct RoleSpec {
    name: &'static str,
    palette: Pal,
    initial: Tones,
    mono: Tones,
    is_background: bool,
    background: Role,
    second_background: Role,
    contrast: f64,
    pair_a: Role,
    pair_b: Role,
    polarity: Polarity,
}

const NO: Tones = Tones { dark: -1.0, light: -1.0 };
const NO_BG: Role = Role::None;

const fn bg_role(name: &'static str, palette: Pal, initial: Tones) -> RoleSpec {
    RoleSpec {
        name,
        palette,
        initial,
        mono: Tones { dark: -1.0, light: -1.0 },
        is_background: true,
        background: NO_BG,
        second_background: NO_BG,
        contrast: 0.0,
        pair_a: NO_BG,
        pair_b: NO_BG,
        polarity: Polarity::Nearer,
    }
}

const fn fg_role(name: &'static str, palette: Pal, initial: Tones, mono: Tones, background: Role, contrast: f64, second_background: Role) -> RoleSpec {
    RoleSpec {
        name,
        palette,
        initial,
        mono,
        is_background: false,
        background,
        second_background,
        contrast,
        pair_a: NO_BG,
        pair_b: NO_BG,
        polarity: Polarity::Nearer,
    }
}

const fn pair_role(name: &'static str, palette: Pal, initial: Tones, mono: Tones, contrast: f64, pair_a: Role, pair_b: Role, polarity: Polarity) -> RoleSpec {
    RoleSpec {
        name,
        palette,
        initial,
        mono,
        is_background: true,
        background: Role::HighestSurface,
        second_background: NO_BG,
        contrast,
        pair_a,
        pair_b,
        polarity,
    }
}

const fn t(dark: f64, light: f64) -> Tones {
    Tones { dark, light }
}

// The C++ table writes fgRole(name, palette, initial, mono, bg, contrast[, bg2]).
// All entries below mirror kRoles in dynamic_scheme.cpp one for one.
const ROLES: [RoleSpec; ROLE_COUNT] = {
    use Pal::{E, N, Nv, P, S, T as TP};
    use Polarity::{Lighter, Nearer};
    use Role::{
        Background as Bg, Error as Er, ErrorContainer as ErC, HighestSurface as HS, InverseSurface as Inv, Primary as Pr, PrimaryContainer as PrC,
        PrimaryFixed as PrF, PrimaryFixedDim as PrFD, Secondary as Sc, SecondaryContainer as ScC, SecondaryFixed as ScF, SecondaryFixedDim as ScFD,
        Tertiary as Tr, TertiaryContainer as TrC, TertiaryFixed as TrF, TertiaryFixedDim as TrFD,
    };
    [
        bg_role("background", N, t(6.0, 98.0)),
        fg_role("on_background", N, t(90.0, 10.0), NO, Bg, 3.0, NO_BG),
        bg_role("surface", N, t(6.0, 98.0)),
        bg_role("surface_dim", N, t(6.0, 87.0)),
        bg_role("surface_bright", N, t(24.0, 98.0)),
        bg_role("surface_container_lowest", N, t(4.0, 100.0)),
        bg_role("surface_container_low", N, t(10.0, 96.0)),
        bg_role("surface_container", N, t(12.0, 94.0)),
        bg_role("surface_container_high", N, t(17.0, 92.0)),
        bg_role("surface_container_highest", N, t(22.0, 90.0)),
        fg_role("on_surface", N, t(90.0, 10.0), NO, HS, 7.0, NO_BG),
        bg_role("surface_variant", Nv, t(30.0, 90.0)),
        fg_role("on_surface_variant", Nv, t(80.0, 30.0), NO, HS, 4.5, NO_BG),
        RoleSpec { name: "inverse_surface", palette: N, initial: t(90.0, 20.0), mono: NO, is_background: false, background: NO_BG, second_background: NO_BG, contrast: 0.0, pair_a: NO_BG, pair_b: NO_BG, polarity: Nearer },
        fg_role("inverse_on_surface", N, t(20.0, 95.0), NO, Inv, 7.0, NO_BG),
        fg_role("outline", Nv, t(60.0, 50.0), NO, HS, 3.0, NO_BG),
        fg_role("outline_variant", Nv, t(30.0, 80.0), NO, HS, 1.0, NO_BG),
        RoleSpec { name: "shadow", palette: N, initial: t(0.0, 0.0), mono: NO, is_background: false, background: NO_BG, second_background: NO_BG, contrast: 0.0, pair_a: NO_BG, pair_b: NO_BG, polarity: Nearer },
        RoleSpec { name: "scrim", palette: N, initial: t(0.0, 0.0), mono: NO, is_background: false, background: NO_BG, second_background: NO_BG, contrast: 0.0, pair_a: NO_BG, pair_b: NO_BG, polarity: Nearer },
        bg_role("surface_tint", P, t(80.0, 40.0)),
        pair_role("primary", P, t(80.0, 40.0), t(100.0, 0.0), 4.5, PrC, Pr, Nearer),
        fg_role("on_primary", P, t(20.0, 100.0), t(10.0, 90.0), Pr, 7.0, NO_BG),
        pair_role("primary_container", P, t(30.0, 90.0), t(85.0, 25.0), 1.0, PrC, Pr, Nearer),
        fg_role("on_primary_container", P, t(90.0, 30.0), t(0.0, 100.0), PrC, 4.5, NO_BG),
        fg_role("inverse_primary", P, t(40.0, 80.0), NO, Inv, 4.5, NO_BG),
        pair_role("secondary", S, t(80.0, 40.0), NO, 4.5, ScC, Sc, Nearer),
        fg_role("on_secondary", S, t(20.0, 100.0), t(10.0, 100.0), Sc, 7.0, NO_BG),
        pair_role("secondary_container", S, t(30.0, 90.0), t(30.0, 85.0), 1.0, ScC, Sc, Nearer),
        fg_role("on_secondary_container", S, t(90.0, 30.0), t(90.0, 10.0), ScC, 4.5, NO_BG),
        pair_role("tertiary", TP, t(80.0, 40.0), t(90.0, 25.0), 4.5, TrC, Tr, Nearer),
        fg_role("on_tertiary", TP, t(20.0, 100.0), t(10.0, 90.0), Tr, 7.0, NO_BG),
        pair_role("tertiary_container", TP, t(30.0, 90.0), t(60.0, 49.0), 1.0, TrC, Tr, Nearer),
        fg_role("on_tertiary_container", TP, t(90.0, 30.0), t(0.0, 100.0), TrC, 4.5, NO_BG),
        pair_role("error", E, t(80.0, 40.0), NO, 4.5, ErC, Er, Nearer),
        fg_role("on_error", E, t(20.0, 100.0), NO, Er, 7.0, NO_BG),
        pair_role("error_container", E, t(30.0, 90.0), NO, 1.0, ErC, Er, Nearer),
        fg_role("on_error_container", E, t(90.0, 30.0), t(90.0, 10.0), ErC, 4.5, NO_BG),
        pair_role("primary_fixed", P, t(90.0, 90.0), t(40.0, 40.0), 1.0, PrF, PrFD, Lighter),
        pair_role("primary_fixed_dim", P, t(80.0, 80.0), t(30.0, 30.0), 1.0, PrF, PrFD, Lighter),
        fg_role("on_primary_fixed", P, t(10.0, 10.0), t(100.0, 100.0), PrFD, 7.0, PrF),
        fg_role("on_primary_fixed_variant", P, t(30.0, 30.0), t(90.0, 90.0), PrFD, 4.5, PrF),
        pair_role("secondary_fixed", S, t(90.0, 90.0), t(80.0, 80.0), 1.0, ScF, ScFD, Lighter),
        pair_role("secondary_fixed_dim", S, t(80.0, 80.0), t(70.0, 70.0), 1.0, ScF, ScFD, Lighter),
        fg_role("on_secondary_fixed", S, t(10.0, 10.0), NO, ScFD, 7.0, ScF),
        fg_role("on_secondary_fixed_variant", S, t(30.0, 30.0), t(25.0, 25.0), ScFD, 4.5, ScF),
        pair_role("tertiary_fixed", TP, t(90.0, 90.0), t(40.0, 40.0), 1.0, TrF, TrFD, Lighter),
        pair_role("tertiary_fixed_dim", TP, t(80.0, 80.0), t(30.0, 30.0), 1.0, TrF, TrFD, Lighter),
        fg_role("on_tertiary_fixed", TP, t(10.0, 10.0), t(100.0, 100.0), TrFD, 7.0, TrF),
        fg_role("on_tertiary_fixed_variant", TP, t(30.0, 30.0), t(90.0, 90.0), TrFD, 4.5, TrF),
    ]
};

struct Resolver<'a> {
    s: &'a DynamicScheme,
    initial: [Option<f64>; ROLE_COUNT],
    resolved: [Option<f64>; ROLE_COUNT],
}

impl<'a> Resolver<'a> {
    fn new(s: &'a DynamicScheme) -> Self {
        Self {
            s,
            initial: [None; ROLE_COUNT],
            resolved: [None; ROLE_COUNT],
        }
    }

    fn palette(&self, p: Pal) -> TonalPalette {
        match p {
            Pal::P => self.s.primary,
            Pal::S => self.s.secondary,
            Pal::T => self.s.tertiary,
            Pal::N => self.s.neutral,
            Pal::Nv => self.s.neutral_variant,
            Pal::E => self.s.error,
        }
    }

    fn argb(&mut self, role: Role) -> u32 {
        let spec = &ROLES[role as usize];
        let tone = self.resolved(role);
        self.palette(spec.palette).tone(tone)
    }

    fn initial(&mut self, role: Role) -> f64 {
        if let Some(v) = self.initial[role as usize] {
            return v;
        }
        let v = self.compute_initial(role);
        self.initial[role as usize] = Some(v);
        v
    }

    fn compute_initial(&mut self, role: Role) -> f64 {
        let spec = ROLES[role as usize];
        let dark = self.s.is_dark;
        if self.s.variant == Variant::Monochrome && spec.mono.dark >= 0.0 {
            return if dark { spec.mono.dark } else { spec.mono.light };
        }
        if self.s.variant == Variant::Content {
            match role {
                Role::PrimaryContainer => return Hct::from_argb(self.s.source).tone(),
                Role::OnPrimaryContainer => {
                    let pc = self.initial(Role::PrimaryContainer);
                    return foreground_tone(pc, 4.5);
                }
                Role::SecondaryContainer => {
                    return find_desired_chroma_by_tone(self.s.secondary.hue, self.s.secondary.chroma, if dark { 30.0 } else { 90.0 }, !dark);
                }
                Role::OnSecondaryContainer => {
                    let sc = self.initial(Role::SecondaryContainer);
                    return foreground_tone(sc, 4.5);
                }
                Role::TertiaryContainer => {
                    let src_tone = Hct::from_argb(self.s.source).tone();
                    let t = self.s.tertiary.tone(src_tone);
                    return fix_if_disliked(Hct::from_argb(t)).tone();
                }
                Role::OnTertiaryContainer => {
                    let tc = self.initial(Role::TertiaryContainer);
                    return foreground_tone(tc, 4.5);
                }
                _ => {}
            }
        }
        if dark { spec.initial.dark } else { spec.initial.light }
    }

    fn resolved(&mut self, role: Role) -> f64 {
        if role == Role::HighestSurface {
            let target = if self.s.is_dark { Role::SurfaceBright } else { Role::SurfaceDim };
            return self.resolved(target);
        }
        if role == Role::None {
            return 0.0;
        }
        if let Some(v) = self.resolved[role as usize] {
            return v;
        }
        let v = self.compute_resolved(role);
        self.resolved[role as usize] = Some(v);
        v
    }

    fn compute_resolved(&mut self, role: Role) -> f64 {
        let spec = ROLES[role as usize];
        if spec.pair_a != Role::None {
            return self.resolve_pair(role, &spec);
        }
        let mut answer = self.initial(role);
        if spec.background == Role::None {
            return answer;
        }
        let bg = self.resolved(spec.background);
        if ratio_of_tones(bg, answer) < spec.contrast {
            answer = foreground_tone(bg, spec.contrast);
        }
        if spec.is_background && (50.0..60.0).contains(&answer) {
            answer = if ratio_of_tones(49.0, bg) >= spec.contrast { 49.0 } else { 60.0 };
        }
        if spec.second_background != Role::None {
            let bg2 = self.resolved(spec.second_background);
            let upper = bg.max(bg2);
            let lower = bg.min(bg2);
            if ratio_of_tones(upper, answer) >= spec.contrast && ratio_of_tones(lower, answer) >= spec.contrast {
                return answer;
            }
            let lo = lighter(upper, spec.contrast);
            let dk = darker(lower, spec.contrast);
            if bg.round() < 60.0 || bg2.round() < 60.0 {
                return if lo < 0.0 { 100.0 } else { lo };
            }
            if (lo != -1.0) != (dk != -1.0) {
                return if lo != -1.0 { lo } else { dk };
            }
            return if dk < 0.0 { 0.0 } else { dk };
        }
        answer
    }

    fn resolve_pair(&mut self, role: Role, spec: &RoleSpec) -> f64 {
        let dark = self.s.is_dark;
        let bg = self.resolved(spec.background);
        let a_nearer = spec.polarity == Polarity::Nearer || !dark;
        let nearer = if a_nearer { spec.pair_a } else { spec.pair_b };
        let farther = if a_nearer { spec.pair_b } else { spec.pair_a };
        let dir = if dark { 1.0 } else { -1.0 };
        let delta = 10.0;
        let start = |this: &mut Self, r: Role| -> f64 {
            let contrast = ROLES[r as usize].contrast;
            let tone = this.initial(r);
            if ratio_of_tones(bg, tone) < contrast { foreground_tone(bg, contrast) } else { tone }
        };
        let mut n = start(self, nearer);
        let mut f = start(self, farther);
        if (f - n) * dir < delta {
            f = (n + delta * dir).clamp(0.0, 100.0);
            if (f - n) * dir < delta {
                n = (f - delta * dir).clamp(0.0, 100.0);
            }
        }
        if (50.0..60.0).contains(&n) {
            if dir > 0.0 {
                n = 60.0;
                f = f.max(n + delta);
            } else {
                n = 49.0;
                f = f.min(n - delta);
            }
        } else if (50.0..60.0).contains(&f) {
            if spec.polarity == Polarity::Lighter {
                if dir > 0.0 {
                    n = 60.0;
                    f = f.max(n + delta);
                } else {
                    n = 49.0;
                    f = f.min(n - delta);
                }
            } else {
                f = if dir > 0.0 { 60.0 } else { 49.0 };
            }
        }
        if role == nearer { n } else { f }
    }
}

pub fn material_tokens(scheme: &DynamicScheme) -> BTreeMap<String, u32> {
    let mut resolver = Resolver::new(scheme);
    let mut out = BTreeMap::new();
    for (i, spec) in ROLES.iter().enumerate() {
        let role = match i {
            0 => Role::Background,
            1 => Role::OnBackground,
            2 => Role::Surface,
            3 => Role::SurfaceDim,
            4 => Role::SurfaceBright,
            5 => Role::SurfaceContainerLowest,
            6 => Role::SurfaceContainerLow,
            7 => Role::SurfaceContainer,
            8 => Role::SurfaceContainerHigh,
            9 => Role::SurfaceContainerHighest,
            10 => Role::OnSurface,
            11 => Role::SurfaceVariant,
            12 => Role::OnSurfaceVariant,
            13 => Role::InverseSurface,
            14 => Role::InverseOnSurface,
            15 => Role::Outline,
            16 => Role::OutlineVariant,
            17 => Role::Shadow,
            18 => Role::Scrim,
            19 => Role::SurfaceTint,
            20 => Role::Primary,
            21 => Role::OnPrimary,
            22 => Role::PrimaryContainer,
            23 => Role::OnPrimaryContainer,
            24 => Role::InversePrimary,
            25 => Role::Secondary,
            26 => Role::OnSecondary,
            27 => Role::SecondaryContainer,
            28 => Role::OnSecondaryContainer,
            29 => Role::Tertiary,
            30 => Role::OnTertiary,
            31 => Role::TertiaryContainer,
            32 => Role::OnTertiaryContainer,
            33 => Role::Error,
            34 => Role::OnError,
            35 => Role::ErrorContainer,
            36 => Role::OnErrorContainer,
            37 => Role::PrimaryFixed,
            38 => Role::PrimaryFixedDim,
            39 => Role::OnPrimaryFixed,
            40 => Role::OnPrimaryFixedVariant,
            41 => Role::SecondaryFixed,
            42 => Role::SecondaryFixedDim,
            43 => Role::OnSecondaryFixed,
            44 => Role::OnSecondaryFixedVariant,
            45 => Role::TertiaryFixed,
            46 => Role::TertiaryFixedDim,
            47 => Role::OnTertiaryFixed,
            48 => Role::OnTertiaryFixedVariant,
            _ => unreachable!(),
        };
        out.insert(spec.name.to_string(), resolver.argb(role));
    }
    out
}

/// Rotates `source_hue` by a Material breakpoint table, as the Vibrant and
/// Expressive schemes do for their secondary and tertiary palettes.
fn rotated_hue(source_hue: f64, breakpoints: &[f64], rotations: &[f64]) -> f64 {
    let rotation = breakpoints
        .windows(2)
        .position(|w| source_hue >= w[0] && source_hue < w[1])
        .and_then(|i| rotations.get(i).copied())
        .unwrap_or(0.0);
    sanitize_degrees(source_hue + rotation)
}

const VIBRANT_BREAKPOINTS: [f64; 9] = [0.0, 41.0, 61.0, 101.0, 131.0, 181.0, 251.0, 301.0, 360.0];
const EXPRESSIVE_BREAKPOINTS: [f64; 9] = [0.0, 21.0, 51.0, 121.0, 151.0, 191.0, 271.0, 321.0, 360.0];

pub fn make_dynamic_scheme(source_argb: u32, variant: Variant, is_dark: bool) -> DynamicScheme {
    let source = Hct::from_argb(source_argb);
    let h = source.hue();
    let c = source.chroma();
    let primary = match variant {
        Variant::TonalSpot => TonalPalette { hue: h, chroma: 36.0 },
        Variant::Content => TonalPalette { hue: h, chroma: c },
        Variant::FruitSalad => TonalPalette { hue: sanitize_degrees(h - 50.0), chroma: 48.0 },
        Variant::Rainbow => TonalPalette { hue: h, chroma: 48.0 },
        Variant::Monochrome => TonalPalette { hue: h, chroma: 0.0 },
        Variant::Vibrant => TonalPalette { hue: h, chroma: 200.0 },
        Variant::Expressive => TonalPalette { hue: sanitize_degrees(h + 240.0), chroma: 40.0 },
        Variant::Neutral => TonalPalette { hue: h, chroma: 12.0 },
        Variant::Seeded => TonalPalette { hue: h, chroma: c },
    };
    let mut s = DynamicScheme {
        source: source_argb,
        variant,
        is_dark,
        primary,
        secondary: TonalPalette { hue: h, chroma: 0.0 },
        tertiary: TonalPalette { hue: h, chroma: 0.0 },
        neutral: TonalPalette { hue: h, chroma: 0.0 },
        neutral_variant: TonalPalette { hue: h, chroma: 0.0 },
        error: TonalPalette { hue: 25.0, chroma: 84.0 },
    };
    match variant {
        Variant::TonalSpot => {
            s.secondary.chroma = 16.0;
            s.tertiary = TonalPalette { hue: sanitize_degrees(h + 60.0), chroma: 24.0 };
            s.neutral.chroma = 6.0;
            s.neutral_variant.chroma = 8.0;
        }
        Variant::Content => {
            s.secondary.chroma = (c - 32.0).max(c * 0.5);
            let t = fix_if_disliked(content_tertiary_seed(source));
            s.tertiary = TonalPalette { hue: t.hue(), chroma: t.chroma() };
            s.neutral.chroma = c / 8.0;
            s.neutral_variant.chroma = c / 8.0 + 4.0;
        }
        Variant::FruitSalad => {
            s.secondary = TonalPalette { hue: sanitize_degrees(h - 50.0), chroma: 36.0 };
            s.tertiary.chroma = 36.0;
            s.neutral.chroma = 10.0;
            s.neutral_variant.chroma = 16.0;
        }
        Variant::Rainbow => {
            s.secondary.chroma = 16.0;
            s.tertiary = TonalPalette { hue: sanitize_degrees(h + 60.0), chroma: 24.0 };
        }
        Variant::Monochrome => {}
        Variant::Neutral => {
            s.secondary.chroma = 8.0;
            s.tertiary.chroma = 16.0;
            s.neutral.chroma = 2.0;
            s.neutral_variant.chroma = 2.0;
        }
        Variant::Seeded => {
            s.secondary.chroma = (c - 32.0).max(c * 0.5);
            s.tertiary = TonalPalette { hue: sanitize_degrees(h + 180.0), chroma: c };
            s.neutral.chroma = c / 8.0;
            s.neutral_variant.chroma = c / 8.0 + 4.0;
        }
        Variant::Vibrant => {
            s.secondary = TonalPalette {
                hue: rotated_hue(h, &VIBRANT_BREAKPOINTS, &[18.0, 15.0, 10.0, 12.0, 15.0, 18.0, 15.0, 12.0, 12.0]),
                chroma: 24.0,
            };
            s.tertiary = TonalPalette {
                hue: rotated_hue(h, &VIBRANT_BREAKPOINTS, &[35.0, 30.0, 20.0, 25.0, 30.0, 35.0, 30.0, 25.0, 25.0]),
                chroma: 32.0,
            };
            s.neutral.chroma = 10.0;
            s.neutral_variant.chroma = 12.0;
        }
        Variant::Expressive => {
            s.secondary = TonalPalette {
                hue: rotated_hue(h, &EXPRESSIVE_BREAKPOINTS, &[45.0, 95.0, 45.0, 20.0, 45.0, 90.0, 45.0, 45.0, 45.0]),
                chroma: 24.0,
            };
            s.tertiary = TonalPalette {
                hue: rotated_hue(h, &EXPRESSIVE_BREAKPOINTS, &[120.0, 120.0, 20.0, 45.0, 20.0, 15.0, 20.0, 120.0, 120.0]),
                chroma: 32.0,
            };
            let neutral_hue = sanitize_degrees(h + 15.0);
            s.neutral = TonalPalette { hue: neutral_hue, chroma: 8.0 };
            s.neutral_variant = TonalPalette { hue: neutral_hue, chroma: 12.0 };
        }
    }
    s
}
