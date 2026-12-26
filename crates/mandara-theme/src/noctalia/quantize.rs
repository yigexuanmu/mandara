//! Seed extraction ported from Noctalia's `theme/m3_schemes.cpp` and
//! `theme/material/quantize_wu.cpp`: Wu quantization, the matugen-ordered
//! WSMeans pass, Material's score ranking and the dominant-seed pick.

use std::collections::HashMap;

use super::hct::{Hct, cam_from_argb};
use super::math::{Lab, argb_from_lab, argb_from_rgb, diff_degrees, lab_from_argb, sanitize_degrees_int};

const SIDE: usize = 33;
const CELLS: usize = SIDE * SIDE * SIDE;

const fn cell(r: usize, g: usize, b: usize) -> usize {
    (r * SIDE + g) * SIDE + b
}

#[derive(Copy, Clone, Default)]
struct Box3 {
    r0: usize,
    r1: usize,
    g0: usize,
    g1: usize,
    b0: usize,
    b1: usize,
}

impl Box3 {
    fn volume(self) -> usize {
        (self.r1 - self.r0) * (self.g1 - self.g0) * (self.b1 - self.b0)
    }
}

#[derive(Copy, Clone, Default)]
struct Moments {
    w: i64,
    r: i64,
    g: i64,
    b: i64,
}

#[derive(Copy, Clone)]
enum Axis {
    Red,
    Green,
    Blue,
}

struct Wu {
    m_w: Vec<i64>,
    m_r: Vec<i64>,
    m_g: Vec<i64>,
    m_b: Vec<i64>,
    m_sq: Vec<f64>,
}

impl Wu {
    fn new(pixels: &[u32]) -> Self {
        let mut m_w = vec![0i64; CELLS];
        let mut m_r = vec![0i64; CELLS];
        let mut m_g = vec![0i64; CELLS];
        let mut m_b = vec![0i64; CELLS];
        let mut m_sq = vec![0.0f64; CELLS];
        for &p in pixels {
            let r = ((p >> 16) & 0xff) as usize;
            let g = ((p >> 8) & 0xff) as usize;
            let b = (p & 0xff) as usize;
            let i = cell((r >> 3) + 1, (g >> 3) + 1, (b >> 3) + 1);
            m_w[i] += 1;
            m_r[i] += r as i64;
            m_g[i] += g as i64;
            m_b[i] += b as i64;
            m_sq[i] += (r * r + g * g + b * b) as f64;
        }
        Self::accum(&mut m_w);
        Self::accum(&mut m_r);
        Self::accum(&mut m_g);
        Self::accum(&mut m_b);
        Self::accum_f(&mut m_sq);
        Self {
            m_w,
            m_r,
            m_g,
            m_b,
            m_sq,
        }
    }

    fn accum(m: &mut [i64]) {
        for r in 1..SIDE {
            for g in 1..SIDE {
                for b in 1..SIDE {
                    let idx = cell(r, g, b);
                    m[idx] += m[cell(r - 1, g, b)] + m[cell(r, g - 1, b)] + m[cell(r, g, b - 1)]
                        - m[cell(r - 1, g - 1, b)]
                        - m[cell(r - 1, g, b - 1)]
                        - m[cell(r, g - 1, b - 1)]
                        + m[cell(r - 1, g - 1, b - 1)];
                }
            }
        }
    }

    fn accum_f(m: &mut [f64]) {
        for r in 1..SIDE {
            for g in 1..SIDE {
                for b in 1..SIDE {
                    let idx = cell(r, g, b);
                    m[idx] += m[cell(r - 1, g, b)] + m[cell(r, g - 1, b)] + m[cell(r, g, b - 1)]
                        - m[cell(r - 1, g - 1, b)]
                        - m[cell(r - 1, g, b - 1)]
                        - m[cell(r, g - 1, b - 1)]
                        + m[cell(r - 1, g - 1, b - 1)];
                }
            }
        }
    }

    fn vol_i(m: &[i64], x: &Box3) -> i64 {
        m[cell(x.r1, x.g1, x.b1)] - m[cell(x.r1, x.g1, x.b0)] - m[cell(x.r1, x.g0, x.b1)] + m[cell(x.r1, x.g0, x.b0)]
            - m[cell(x.r0, x.g1, x.b1)]
            + m[cell(x.r0, x.g1, x.b0)]
            + m[cell(x.r0, x.g0, x.b1)]
            - m[cell(x.r0, x.g0, x.b0)]
    }

    fn vol_f(m: &[f64], x: &Box3) -> f64 {
        m[cell(x.r1, x.g1, x.b1)] - m[cell(x.r1, x.g1, x.b0)] - m[cell(x.r1, x.g0, x.b1)] + m[cell(x.r1, x.g0, x.b0)]
            - m[cell(x.r0, x.g1, x.b1)]
            + m[cell(x.r0, x.g1, x.b0)]
            + m[cell(x.r0, x.g0, x.b1)]
            - m[cell(x.r0, x.g0, x.b0)]
    }

    fn moments(&self, x: &Box3) -> Moments {
        Moments {
            w: Self::vol_i(&self.m_w, x),
            r: Self::vol_i(&self.m_r, x),
            g: Self::vol_i(&self.m_g, x),
            b: Self::vol_i(&self.m_b, x),
        }
    }

    fn variance(&self, x: &Box3) -> f64 {
        let m = self.moments(x);
        if m.w == 0 {
            return 0.0;
        }
        let dr = m.r as f64;
        let dg = m.g as f64;
        let db = m.b as f64;
        Self::vol_f(&self.m_sq, x) - (dr * dr + dg * dg + db * db) / m.w as f64
    }

    fn score(m: &Moments) -> f64 {
        if m.w == 0 {
            return 0.0;
        }
        let dr = m.r as f64;
        let dg = m.g as f64;
        let db = m.b as f64;
        (dr * dr + dg * dg + db * db) / m.w as f64
    }

    fn maximize(&self, bx: &Box3, axis: Axis, whole: &Moments) -> Option<(f64, usize)> {
        let (lo, hi) = match axis {
            Axis::Red => (bx.r0, bx.r1),
            Axis::Green => (bx.g0, bx.g1),
            Axis::Blue => (bx.b0, bx.b1),
        };
        let mut best = 0.0;
        let mut cut_at = None;
        for i in (lo + 1)..hi {
            let mut lower = *bx;
            match axis {
                Axis::Red => lower.r1 = i,
                Axis::Green => lower.g1 = i,
                Axis::Blue => lower.b1 = i,
            }
            let half = self.moments(&lower);
            if half.w == 0 {
                continue;
            }
            let rest = Moments {
                w: whole.w - half.w,
                r: whole.r - half.r,
                g: whole.g - half.g,
                b: whole.b - half.b,
            };
            if rest.w == 0 {
                continue;
            }
            let s = Self::score(&half) + Self::score(&rest);
            if s > best {
                best = s;
                cut_at = Some(i);
            }
        }
        cut_at.map(|i| (best, i))
    }

    fn cut(&self, one: &mut Box3, two: &mut Box3) -> bool {
        let whole = self.moments(one);
        let max_r = self.maximize(one, Axis::Red, &whole);
        let max_g = self.maximize(one, Axis::Green, &whole);
        let max_b = self.maximize(one, Axis::Blue, &whole);
        let mr = max_r.map_or(0.0, |x| x.0);
        let mg = max_g.map_or(0.0, |x| x.0);
        let mb = max_b.map_or(0.0, |x| x.0);
        let (axis, cut) = if mr >= mg && mr >= mb {
            let Some((_, cut)) = max_r else { return false };
            (Axis::Red, cut)
        } else if mg >= mr && mg >= mb {
            let Some((_, cut)) = max_g else { return false };
            (Axis::Green, cut)
        } else {
            let Some((_, cut)) = max_b else { return false };
            (Axis::Blue, cut)
        };
        two.r1 = one.r1;
        two.g1 = one.g1;
        two.b1 = one.b1;
        match axis {
            Axis::Red => {
                one.r1 = cut;
                two.r0 = cut;
                two.g0 = one.g0;
                two.b0 = one.b0;
            }
            Axis::Green => {
                one.g1 = cut;
                two.r0 = one.r0;
                two.g0 = cut;
                two.b0 = one.b0;
            }
            Axis::Blue => {
                one.b1 = cut;
                two.r0 = one.r0;
                two.g0 = one.g0;
                two.b0 = cut;
            }
        }
        true
    }
}

pub fn quantize_wu(pixels: &[u32], max_colors: u16) -> Vec<u32> {
    if max_colors == 0 || max_colors > 256 || pixels.is_empty() {
        return Vec::new();
    }
    let wu = Wu::new(pixels);
    let mut boxes = [Box3::default(); 256];
    let mut variances = [0.0; 256];
    boxes[0] = Box3 {
        r0: 0,
        r1: SIDE - 1,
        g0: 0,
        g1: SIDE - 1,
        b0: 0,
        b1: SIDE - 1,
    };
    let mut color_count = max_colors as usize;
    let mut next = 0usize;
    let max = max_colors as usize;
    let mut i = 1usize;
    while i < max {
        let slot = i;
        let mut one = boxes[next];
        let mut two = boxes[slot];
        let ok = wu.cut(&mut one, &mut two);
        if ok {
            boxes[next] = one;
            boxes[slot] = two;
            variances[next] = if boxes[next].volume() > 1 { wu.variance(&boxes[next]) } else { 0.0 };
            variances[slot] = if boxes[slot].volume() > 1 { wu.variance(&boxes[slot]) } else { 0.0 };
        } else {
            variances[next] = 0.0;
        }
        next = 0;
        let mut best = variances[0];
        for j in 1..=i {
            if variances[j] > best {
                best = variances[j];
                next = j;
            }
        }
        if best <= 0.0 {
            color_count = i + 1;
            break;
        }
        if ok {
            i += 1;
        }
    }
    let mut out = Vec::with_capacity(color_count);
    for i in 0..color_count {
        let m = wu.moments(&boxes[i]);
        if m.w > 0 {
            out.push(argb_from_rgb((m.r / m.w) as i32, (m.g / m.w) as i32, (m.b / m.w) as i32));
        }
    }
    out
}

#[derive(Copy, Clone)]
struct ClusterEntry {
    argb: u32,
    population: u32,
}

#[derive(Copy, Clone)]
struct DistanceToIndex {
    distance: f64,
    _index: usize,
}

fn wsmeans_matugen_order(input_pixels: &[u32], starting_clusters: &[u32], max_colors: u16) -> Vec<ClusterEntry> {
    if max_colors == 0 || input_pixels.is_empty() {
        return Vec::new();
    }
    let max_colors = max_colors.min(256);

    let mut pixel_to_index: HashMap<u32, usize> = HashMap::new();
    let mut counts: Vec<u32> = Vec::new();
    let mut points: Vec<Lab> = Vec::new();
    for &pixel in input_pixels {
        if let Some(&index) = pixel_to_index.get(&pixel) {
            counts[index] += 1;
        } else {
            let index = counts.len();
            pixel_to_index.insert(pixel, index);
            counts.push(1);
            points.push(lab_from_argb(pixel));
        }
    }

    let mut cluster_count = (max_colors as usize).min(points.len());
    let mut clusters: Vec<Lab> = starting_clusters.iter().map(|&argb| lab_from_argb(argb)).collect();
    if !starting_clusters.is_empty() {
        cluster_count = cluster_count.min(starting_clusters.len());
    }
    let mut cluster_indices: Vec<usize> = (0..points.len()).map(|i| i % cluster_count).collect();
    let mut pixel_count_sums = [0u32; 256];
    let mut dmat = vec![vec![DistanceToIndex { distance: 0.0, _index: 0 }; cluster_count]; cluster_count];

    for iter in 0..10 {
        for i in 0..cluster_count {
            for j in (i + 1)..cluster_count {
                let d = clusters[i].delta_e(&clusters[j]);
                dmat[j][i] = DistanceToIndex { distance: d, _index: i };
                dmat[i][j] = DistanceToIndex { distance: d, _index: j };
            }
        }
        for row in &mut dmat {
            row.sort_unstable_by(|a, b| a.distance.total_cmp(&b.distance));
        }
        let mut points_moved = 0;
        for (i, point) in points.iter().enumerate() {
            let prev_idx = cluster_indices[i];
            let prev_d = point.delta_e(&clusters[prev_idx]);
            let mut min_d = prev_d;
            let mut new_idx = cluster_count;
            for j in 0..cluster_count {
                if dmat[prev_idx][j].distance >= 4.0 * prev_d {
                    continue;
                }
                let d = point.delta_e(&clusters[j]);
                if d < min_d {
                    min_d = d;
                    new_idx = j;
                }
            }
            if new_idx != cluster_count {
                points_moved += 1;
                cluster_indices[i] = new_idx;
            }
        }
        if points_moved == 0 && iter > 0 {
            break;
        }

        let mut sa = [0.0; 256];
        let mut sb = [0.0; 256];
        let mut sc = [0.0; 256];
        for slot in pixel_count_sums.iter_mut().take(cluster_count) {
            *slot = 0;
        }
        for (i, point) in points.iter().enumerate() {
            let ci = cluster_indices[i];
            let cnt = counts[i];
            pixel_count_sums[ci] += cnt;
            sa[ci] += point.l * f64::from(cnt);
            sb[ci] += point.a * f64::from(cnt);
            sc[ci] += point.b * f64::from(cnt);
        }
        for i in 0..cluster_count {
            let cnt = pixel_count_sums[i];
            if cnt == 0 {
                clusters[i] = Lab::default();
                continue;
            }
            clusters[i] = Lab {
                l: sa[i] / f64::from(cnt),
                a: sb[i] / f64::from(cnt),
                b: sc[i] / f64::from(cnt),
            };
        }
    }

    let mut result: Vec<ClusterEntry> = Vec::new();
    for i in 0..cluster_count {
        let cnt = pixel_count_sums[i];
        if cnt == 0 {
            continue;
        }
        let argb = argb_from_lab(&clusters[i]);
        if result.iter().any(|e| e.argb == argb) {
            continue;
        }
        result.push(ClusterEntry { argb, population: cnt });
    }
    result
}

fn score_matugen(clusters: &[ClusterEntry], desired: usize, filter: bool) -> Vec<u32> {
    let target_chroma = 48.0;
    let weight_proportion = 0.7;
    let weight_chroma_above = 0.3;
    let weight_chroma_below = 0.1;
    let cutoff_chroma = 5.0;
    let cutoff_excited_proportion = 0.01;
    const HUE_COUNT: usize = 360;

    let mut colors_hct = Vec::with_capacity(clusters.len());
    let mut hue_population = [0u32; HUE_COUNT];
    let mut population_sum = 0.0;
    for c in clusters {
        let hct = Hct::from_argb(c.argb);
        colors_hct.push(hct);
        let hue = sanitize_degrees_int(hct.hue().floor() as i32) as usize;
        hue_population[hue] += c.population;
        population_sum += f64::from(c.population);
    }
    let mut hue_excited = [0.0f64; HUE_COUNT];
    for hue in 0..HUE_COUNT {
        let prop = f64::from(hue_population[hue]) / population_sum;
        let hue_int = hue as i32;
        for i in (hue_int - 14)..(hue_int + 16) {
            let nh = sanitize_degrees_int(i) as usize;
            hue_excited[nh] += prop;
        }
    }
    struct Scored {
        hct: Hct,
        score: f64,
    }
    let mut scored: Vec<Scored> = Vec::with_capacity(colors_hct.len());
    for hct in colors_hct {
        let hue = sanitize_degrees_int((hct.hue() + 0.0).round() as i32) as usize;
        let prop = hue_excited[hue];
        if filter && (hct.chroma() < cutoff_chroma || prop <= cutoff_excited_proportion) {
            continue;
        }
        let prop_score = prop * 100.0 * weight_proportion;
        let cw = if hct.chroma() < target_chroma { weight_chroma_below } else { weight_chroma_above };
        let chroma_score = (hct.chroma() - target_chroma) * cw;
        scored.push(Scored {
            hct,
            score: prop_score + chroma_score,
        });
    }
    scored.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut chosen: Vec<Hct> = Vec::new();
    for diff in (15..=90).rev() {
        chosen.clear();
        for e in &scored {
            if !chosen.iter().any(|ch| diff_degrees(e.hct.hue(), ch.hue()) < diff as f64) {
                chosen.push(e.hct);
                if chosen.len() >= desired {
                    break;
                }
            }
        }
        if chosen.len() >= desired {
            break;
        }
    }
    if chosen.is_empty() {
        return vec![0xff42_85f4];
    }
    chosen.into_iter().map(Hct::argb).collect()
}

/// Builds pixels → Wu seeds → WSMeans (matugen order) → chroma filter →
/// matugen-style score → ranked seeds.
pub fn ranked_seeds(rgb112: &[u8]) -> Vec<u32> {
    let mut pixels = Vec::with_capacity(rgb112.len() / 3);
    for chunk in rgb112.chunks_exact(3) {
        pixels.push(argb_from_rgb(i32::from(chunk[0]), i32::from(chunk[1]), i32::from(chunk[2])));
    }
    let wu_seeds = quantize_wu(&pixels, 128);
    let mut clusters = wsmeans_matugen_order(&pixels, &wu_seeds, 128);
    clusters.retain(|c| cam_from_argb(c.argb).chroma >= 5.0);
    let ranked = score_matugen(&clusters, 4, true);
    if ranked.is_empty() { vec![0xff42_85f4] } else { ranked }
}

/// The single dominant seed Noctalia's M3 schemes use.
pub fn extract_seed(rgb112: &[u8]) -> u32 {
    ranked_seeds(rgb112).first().copied().unwrap_or(0xff42_85f4)
}
