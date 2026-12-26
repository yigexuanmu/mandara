//! CAM16 / HCT ported from Noctalia's `theme/material/hct.cpp`.

use std::f64::consts::PI;
use std::sync::OnceLock;

use super::math::{argb_from_linrgb, argb_from_lstar, blue, green, linearized, lstar_from_argb, red, sanitize_degrees, xyz_from_linrgb};

type Vec3 = [f64; 3];
type Mat3 = [[f64; 3]; 3];

fn mul(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    out
}

fn mul_vec(m: &Mat3, v: &Vec3) -> Vec3 {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn inverse(m: &Mat3) -> Mat3 {
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = m[1][2] * m[2][0] - m[1][0] * m[2][2];
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    let s = 1.0 / det;
    [
        [c00 * s, (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * s, (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * s],
        [c01 * s, (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * s, (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * s],
        [c02 * s, (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * s, (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * s],
    ]
}

const M16: Mat3 = [
    [0.401288, 0.650173, -0.051461],
    [-0.250268, 1.204414, 0.045854],
    [-0.002079, 0.048952, 0.953127],
];

struct ViewingConditions {
    aw: f64,
    nbb: f64,
    ncb: f64,
    c: f64,
    nc: f64,
    z: f64,
    fl: f64,
    fl_root: f64,
    alpha_denom: f64,
    d: Vec3,
    rgb_to_cone: Mat3,
    cone_to_rgb: Mat3,
}

fn adapt(rd: f64, fl: f64) -> f64 {
    let q = (fl * rd.abs() / 100.0).powf(0.42);
    (400.0 * q / (q + 27.13)).copysign(rd)
}

fn unadapt(x: f64, fl: f64) -> f64 {
    let ax = x.abs();
    let base = (27.13 * ax / (400.0 - ax)).max(0.0);
    (100.0 / fl * base.powf(1.0 / 0.42)).copysign(x)
}

fn vc() -> &'static ViewingConditions {
    static VC: OnceLock<ViewingConditions> = OnceLock::new();
    VC.get_or_init(|| {
        let white = [95.047, 100.0, 108.883];
        let y50 = super::math::y_from_lstar(50.0);
        let n = y50 / white[1];
        let la = (200.0 / PI) * y50 / 100.0;
        let f = 1.0;
        let c = 0.69;
        let nc = 1.0;
        let d = (f * (1.0 - (1.0 / 3.6) * ((-la - 42.0) / 92.0).exp())).clamp(0.0, 1.0);
        let k = 1.0 / (5.0 * la + 1.0);
        let k4 = k * k * k * k;
        let fl = k4 * la + 0.1 * (1.0 - k4) * (1.0 - k4) * (5.0 * la).cbrt();
        let fl_root = fl.powf(0.25);
        let z = 1.48 + n.sqrt();
        let nbb = 0.725 * n.powf(-0.2);
        let ncb = nbb;
        let alpha_denom = (1.64 - 0.29_f64.powf(n)).powf(0.73);
        let mut rgb_to_xyz = [[0.0; 3]; 3];
        for i in 0..3 {
            let mut e = [0.0; 3];
            e[i] = 1.0;
            let (x, y, zz) = xyz_from_linrgb(e[0], e[1], e[2]);
            rgb_to_xyz[0][i] = x;
            rgb_to_xyz[1][i] = y;
            rgb_to_xyz[2][i] = zz;
        }
        let rgb_to_cone = mul(&M16, &rgb_to_xyz);
        let cone_to_rgb = inverse(&rgb_to_cone);
        let rgb_w = mul_vec(&M16, &white);
        let mut dd = [0.0; 3];
        let mut aw_arr = [0.0; 3];
        for i in 0..3 {
            dd[i] = d * 100.0 / rgb_w[i] + 1.0 - d;
            aw_arr[i] = adapt(dd[i] * rgb_w[i], fl);
        }
        let aw = ((40.0 * aw_arr[0] + 20.0 * aw_arr[1] + aw_arr[2]) / 20.0) * nbb;
        ViewingConditions {
            aw,
            nbb,
            ncb,
            c,
            nc,
            z,
            fl,
            fl_root,
            alpha_denom,
            d: dd,
            rgb_to_cone,
            cone_to_rgb,
        }
    })
}

fn adapted(r: f64, g: f64, b: f64) -> Vec3 {
    let v = vc();
    let mut c = mul_vec(&v.rgb_to_cone, &[r, g, b]);
    for (i, slot) in c.iter_mut().enumerate() {
        *slot = adapt(*slot * v.d[i], v.fl);
    }
    c
}

fn hue_radians(ra: &Vec3) -> f64 {
    let a = (11.0 * ra[0] - 12.0 * ra[1] + ra[2]) / 11.0;
    let b = (ra[0] + ra[1] - 2.0 * ra[2]) / 9.0;
    let h = b.atan2(a);
    if h < 0.0 { h + 2.0 * PI } else { h }
}

struct HueTerms {
    cos_h: f64,
    sin_h: f64,
    p1: f64,
}

impl HueTerms {
    fn new(hue_deg: f64) -> Self {
        let v = vc();
        let h_rad = hue_deg * PI / 180.0;
        let cos_h = h_rad.cos();
        let sin_h = h_rad.sin();
        let p1 = 50000.0 / 13.0 * (0.25 * ((h_rad + 2.0).cos() + 3.8)) * v.nc * v.ncb;
        Self { cos_h, sin_h, p1 }
    }
}

fn linrgb_from_jch(j: f64, chroma: f64, h: &HueTerms) -> Vec3 {
    let v = vc();
    let alpha = if chroma == 0.0 || j == 0.0 { 0.0 } else { chroma / (j / 100.0).sqrt() };
    let t = (alpha / v.alpha_denom).powf(1.0 / 0.9);
    let p2 = v.aw * (j / 100.0).powf(1.0 / (v.c * v.z)) / v.nbb;
    let gamma = 23.0 * (p2 + 0.305) * t / (23.0 * h.p1 + 11.0 * t * h.cos_h + 108.0 * t * h.sin_h);
    let a = gamma * h.cos_h;
    let b = gamma * h.sin_h;
    let ra = [
        (460.0 * p2 + 451.0 * a + 288.0 * b) / 1403.0,
        (460.0 * p2 - 891.0 * a - 261.0 * b) / 1403.0,
        (460.0 * p2 - 220.0 * a - 6300.0 * b) / 1403.0,
    ];
    let mut c = [0.0; 3];
    for (i, slot) in c.iter_mut().enumerate() {
        *slot = unadapt(ra[i], v.fl) / v.d[i];
    }
    mul_vec(&v.cone_to_rgb, &c)
}

#[derive(Copy, Clone)]
struct Ab {
    a: f64,
    b: f64,
}

fn opponent(ra: &Vec3) -> Ab {
    Ab {
        a: (11.0 * ra[0] - 12.0 * ra[1] + ra[2]) / 11.0,
        b: (ra[0] + ra[1] - 2.0 * ra[2]) / 9.0,
    }
}

fn cross(u: &Ab, v: &Ab) -> f64 {
    u.a * v.b - u.b * v.a
}

fn turns_before(l: &Ab, t: &Ab, m: &Ab) -> bool {
    let half = |v: &Ab| {
        let c = cross(l, v);
        if c > 0.0 || (c == 0.0 && l.a * v.a + l.b * v.b > 0.0) { 0 } else { 1 }
    };
    let ht = half(t);
    let hm = half(m);
    if ht != hm { ht < hm } else { cross(t, m) > 0.0 }
}

fn cyclic(a: f64) -> f64 {
    if a < 0.0 { a + 2.0 * PI } else { a }
}

fn gamut_map(hue_rad: f64, y: f64) -> u32 {
    const LUM: Vec3 = [0.2126, 0.7152, 0.0722];
    let mut verts = [[0.0; 3]; 12];
    let mut hues = [0.0; 12];
    let mut count = 0usize;
    for axis in 0..3 {
        let o1 = (axis + 1) % 3;
        let o2 = (axis + 2) % 3;
        for e in 0..4 {
            let mut p = [0.0; 3];
            p[o1] = if (e & 1) != 0 { 100.0 } else { 0.0 };
            p[o2] = if (e & 2) != 0 { 100.0 } else { 0.0 };
            p[axis] = (y - LUM[o1] * p[o1] - LUM[o2] * p[o2]) / LUM[axis];
            if !(0.0..=100.0).contains(&p[axis]) {
                continue;
            }
            verts[count] = p;
            hues[count] = hue_radians(&adapted(p[0], p[1], p[2]));
            count += 1;
        }
    }
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by(|&a, &b| hues[a].total_cmp(&hues[b]));
    let mut left = verts[order[0]];
    let mut right = left;
    for i in 0..count {
        let a = order[i];
        let b = order[(i + 1) % count];
        if cyclic(hue_rad - hues[a]) <= cyclic(hues[b] - hues[a]) {
            left = verts[a];
            right = verts[b];
            break;
        }
    }
    let target = Ab {
        a: hue_rad.cos(),
        b: hue_rad.sin(),
    };
    let mut left_ab = opponent(&adapted(left[0], left[1], left[2]));
    for axis in 0..3 {
        if left[axis] == right[axis] {
            continue;
        }
        let lc = super::math::delinearized(left[axis]);
        let rc = super::math::delinearized(right[axis]);
        let mut li = if left[axis] < right[axis] { lc - 1 } else { lc };
        let mut ri = if left[axis] < right[axis] { rc } else { rc - 1 };
        while (ri - li).abs() > 1 {
            let mi = ((li + ri) as f64 / 2.0).floor() as i32;
            let t = (super::math::rounding_boundary(mi) - left[axis]) / (right[axis] - left[axis]);
            let mut mid = [0.0; 3];
            for i in 0..3 {
                mid[i] = left[i] + (right[i] - left[i]) * t;
            }
            let mid_ab = opponent(&adapted(mid[0], mid[1], mid[2]));
            if turns_before(&left_ab, &target, &mid_ab) {
                right = mid;
                ri = mi;
            } else {
                left = mid;
                left_ab = mid_ab;
                li = mi;
            }
        }
    }
    argb_from_linrgb((left[0] + right[0]) / 2.0, (left[1] + right[1]) / 2.0, (left[2] + right[2]) / 2.0)
}

/// CAM16 appearance of an sRGB colour under the fixed HCT viewing conditions.
#[derive(Copy, Clone, Debug, Default)]
pub struct Cam {
    pub hue: f64,
    pub chroma: f64,
    pub jstar: f64,
    pub astar: f64,
    pub bstar: f64,
}

pub fn cam_from_argb(argb: u32) -> Cam {
    let v = vc();
    let ra = adapted(linearized(red(argb)), linearized(green(argb)), linearized(blue(argb)));
    let a = (11.0 * ra[0] - 12.0 * ra[1] + ra[2]) / 11.0;
    let b = (ra[0] + ra[1] - 2.0 * ra[2]) / 9.0;
    let u = (20.0 * ra[0] + 20.0 * ra[1] + 21.0 * ra[2]) / 20.0;
    let achromatic = ((40.0 * ra[0] + 20.0 * ra[1] + ra[2]) / 20.0) * v.nbb;
    let hue = sanitize_degrees(b.atan2(a) * 180.0 / PI);
    let h_rad = hue * PI / 180.0;
    let j = 100.0 * (achromatic / v.aw).powf(v.c * v.z);
    let et = 0.25 * ((h_rad + 2.0).cos() + 3.8);
    let t = (50000.0 / 13.0 * v.nc * v.ncb * et * a.hypot(b)) / (u + 0.305);
    let alpha = t.powf(0.9) * v.alpha_denom;
    let chroma = alpha * (j / 100.0).sqrt();
    let m = chroma * v.fl_root;
    let mstar = (1.0 + 0.0228 * m).ln() / 0.0228;
    Cam {
        hue,
        chroma,
        jstar: 1.7 * j / (1.0 + 0.007 * j),
        astar: mstar * h_rad.cos(),
        bstar: mstar * h_rad.sin(),
    }
}

/// The sRGB colour with the given CAM16 hue, L* tone, and chroma as close to
/// the requested one as the sRGB gamut allows.
pub fn solve_to_argb(hue: f64, chroma: f64, tone: f64) -> u32 {
    if chroma < 0.0001 || tone < 0.0001 || tone > 99.9999 {
        return argb_from_lstar(tone);
    }
    let h = sanitize_degrees(hue);
    let y = super::math::y_from_lstar(tone);
    let terms = HueTerms::new(h);
    let mut j = 11.0 * y.sqrt();
    for round in 1..=5 {
        let rgb = linrgb_from_jch(j, chroma, &terms);
        if rgb[0] < 0.0 || rgb[1] < 0.0 || rgb[2] < 0.0 {
            break;
        }
        let yj = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        if yj <= 0.0 {
            break;
        }
        if (yj - y).abs() < 0.002 || round == 5 {
            if rgb[0] > 100.01 || rgb[1] > 100.01 || rgb[2] > 100.01 {
                break;
            }
            return argb_from_linrgb(rgb[0], rgb[1], rgb[2]);
        }
        j -= (yj - y) * j / (2.0 * yj);
    }
    gamut_map(h * PI / 180.0, y)
}

#[derive(Copy, Clone, Debug, Default)]
pub struct Hct {
    hue: f64,
    chroma: f64,
    tone: f64,
    argb: u32,
}

impl Hct {
    pub fn from_argb(argb: u32) -> Self {
        let cam = cam_from_argb(argb);
        Self {
            hue: cam.hue,
            chroma: cam.chroma,
            tone: lstar_from_argb(argb),
            argb,
        }
    }

    pub fn from_hct(hue: f64, chroma: f64, tone: f64) -> Self {
        Self::from_argb(solve_to_argb(hue, chroma, tone))
    }

    pub fn hue(self) -> f64 {
        self.hue
    }
    pub fn chroma(self) -> f64 {
        self.chroma
    }
    pub fn tone(self) -> f64 {
        self.tone
    }
    pub fn argb(self) -> u32 {
        self.argb
    }
    pub fn set_tone(&mut self, tone: f64) {
        *self = Self::from_hct(self.hue, self.chroma, tone);
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct TonalPalette {
    pub hue: f64,
    pub chroma: f64,
}

impl TonalPalette {
    pub fn from_argb(argb: u32) -> Self {
        let cam = cam_from_argb(argb);
        Self { hue: cam.hue, chroma: cam.chroma }
    }

    pub fn tone(self, tone: f64) -> u32 {
        solve_to_argb(self.hue, self.chroma, tone)
    }
}
