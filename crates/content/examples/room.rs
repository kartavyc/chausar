//! A small ray tracer that renders a furnished flat for the walkthrough proof: four rooms as
//! photographs and the living room as a 360-degree panorama. Nothing is downloaded; every model
//! is a handful of boxes and spheres placed here.
//!
//! cargo run --release -p chausar-content --example room -- <output folder>

use image::{Rgb, RgbImage};
use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, Default)]
struct V(f32, f32, f32);
impl Add for V {
    type Output = V;
    fn add(self, o: V) -> V {
        V(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
}
impl Sub for V {
    type Output = V;
    fn sub(self, o: V) -> V {
        V(self.0 - o.0, self.1 - o.1, self.2 - o.2)
    }
}
impl Mul<f32> for V {
    type Output = V;
    fn mul(self, s: f32) -> V {
        V(self.0 * s, self.1 * s, self.2 * s)
    }
}
impl V {
    fn dot(self, o: V) -> f32 {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    fn cross(self, o: V) -> V {
        V(self.1 * o.2 - self.2 * o.1, self.2 * o.0 - self.0 * o.2, self.0 * o.1 - self.1 * o.0)
    }
    fn norm(self) -> V {
        self * (1.0 / self.dot(self).sqrt())
    }
    fn mulv(self, o: V) -> V {
        V(self.0 * o.0, self.1 * o.1, self.2 * o.2)
    }
    fn get(self, i: usize) -> f32 {
        [self.0, self.1, self.2][i]
    }
}
fn hex(h: u32) -> V {
    let c = |s: u32| {
        let v = ((h >> s) & 255) as f32 / 255.0;
        v.powf(2.2)
    };
    V(c(16), c(8), c(0))
}

#[derive(Clone, Copy)]
enum Tex {
    Solid(V),
    /// Wooden planks along x.
    Planks(V, V),
    /// Square tiles with grout.
    Tiles(V, V, f32),
    /// A woven rug: border and field.
    Rug(V, V),
}
#[derive(Clone, Copy)]
enum Mat {
    Diffuse(Tex),
    Light(V),
    Mirror,
}
#[derive(Clone, Copy)]
enum Shape {
    Box(V, V),
    Ball(V, f32),
}
#[derive(Clone, Copy)]
struct Thing {
    shape: Shape,
    mat: Mat,
}

struct Hit {
    t: f32,
    p: V,
    n: V,
    mat: Mat,
}

fn hit(things: &[Thing], o: V, d: V, max: f32) -> Option<Hit> {
    let mut best: Option<(f32, V, Mat)> = None;
    for th in things {
        let limit = best.as_ref().map_or(max, |b| b.0);
        match th.shape {
            Shape::Box(lo, hi) => {
                let (mut t0, mut t1, mut axis, mut sign) = (1e-4f32, limit, 0usize, 1.0f32);
                let mut ok = true;
                for i in 0..3 {
                    let inv = 1.0 / d.get(i);
                    let (mut a, mut b) = ((lo.get(i) - o.get(i)) * inv, (hi.get(i) - o.get(i)) * inv);
                    let mut s = -1.0;
                    if a > b {
                        std::mem::swap(&mut a, &mut b);
                        s = 1.0;
                    }
                    if a > t0 {
                        t0 = a;
                        axis = i;
                        sign = s;
                    }
                    t1 = t1.min(b);
                    if t0 > t1 {
                        ok = false;
                        break;
                    }
                }
                if ok && t0 > 1e-4 && t0 < limit {
                    let n = match axis {
                        0 => V(sign, 0.0, 0.0),
                        1 => V(0.0, sign, 0.0),
                        _ => V(0.0, 0.0, sign),
                    };
                    best = Some((t0, n, th.mat));
                }
            }
            Shape::Ball(c, r) => {
                let oc = o - c;
                let b = oc.dot(d);
                let disc = b * b - (oc.dot(oc) - r * r);
                if disc > 0.0 {
                    let t = -b - disc.sqrt();
                    if t > 1e-4 && t < limit {
                        best = Some((t, (o + d * t - c).norm(), th.mat));
                    }
                }
            }
        }
    }
    best.map(|(t, n, mat)| Hit { t, p: o + d * t, n, mat })
}

fn albedo(t: Tex, p: V, n: V) -> V {
    match t {
        Tex::Solid(c) => c,
        Tex::Planks(a, b) => {
            let row = (p.2 / 0.18).floor();
            let off = (row * 0.37).fract() * 2.0;
            let plank = ((p.0 + off) / 1.2).floor();
            let k = ((row * 12.9898 + plank * 78.233).sin() * 43758.547).fract().abs();
            let grain = ((p.0 * 9.0 + row).sin() * 0.5 + 0.5) * 0.12;
            let seam = if ((p.2 / 0.18).fract() < 0.03) || (((p.0 + off) / 1.2).fract() < 0.004) {
                0.55
            } else {
                1.0
            };
            (a * (1.0 - k) + b * k) * ((1.0 - grain) * seam)
        }
        Tex::Tiles(a, grout, s) => {
            let (u, v) = if n.1.abs() > 0.5 {
                (p.0, p.2)
            } else if n.0.abs() > 0.5 {
                (p.2, p.1)
            } else {
                (p.0, p.1)
            };
            if (u / s).fract().abs() < 0.04 || (v / s).fract().abs() < 0.04 { grout } else { a }
        }
        Tex::Rug(border, field) => {
            let stripe = ((p.0 * 6.0).sin() * (p.2 * 6.0).sin()).abs();
            let edge = |x: f32| (x * 4.0).fract() < 0.12;
            if edge(p.0) && edge(p.2) { border } else { field * (0.85 + 0.15 * stripe) }
        }
    }
}

struct Rng(u64);
impl Rng {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

struct Scene {
    things: Vec<Thing>,
    sun: V,
    sun_colour: V,
    lamps: Vec<(V, V)>,
}

fn sky(d: V) -> V {
    if d.1 < 0.0 {
        return hex(0x8a9a6c) * 0.9;
    }
    let t = d.1.clamp(0.0, 1.0);
    V(0.55, 0.72, 1.0) * (1.3 - 0.4 * t) + V(1.0, 0.95, 0.85) * (0.4 * (1.0 - t))
}

/// Light arriving at a point straight from the sun and the lamps, with soft shadows.
fn direct(s: &Scene, p: V, n: V, rng: &mut Rng) -> V {
    let mut out = V::default();
    let j = V(rng.f() - 0.5, rng.f() - 0.5, rng.f() - 0.5) * 0.04;
    let l = (s.sun + j).norm();
    let c = n.dot(l);
    if c > 0.0 && hit(&s.things, p + n * 1e-3, l, 1e9).is_none() {
        out = out + s.sun_colour * c;
    }
    for &(pos, col) in &s.lamps {
        let jit = V(rng.f() - 0.5, rng.f() - 0.5, rng.f() - 0.5) * 0.15;
        let to = pos + jit - p;
        let dist = to.dot(to).sqrt();
        let l = to * (1.0 / dist);
        let c = n.dot(l);
        if c > 0.0 && hit(&s.things, p + n * 1e-3, l, dist - 0.2).is_none() {
            out = out + col * (c / (dist * dist));
        }
    }
    out
}

fn hemisphere(n: V, rng: &mut Rng) -> V {
    let (u, v) = (rng.f(), rng.f());
    let r = u.sqrt();
    let th = std::f32::consts::TAU * v;
    let a = if n.0.abs() > 0.9 { V(0.0, 1.0, 0.0) } else { V(1.0, 0.0, 0.0) };
    let t = n.cross(a).norm();
    let b = n.cross(t);
    (t * (r * th.cos()) + b * (r * th.sin()) + n * (1.0 - u).sqrt()).norm()
}

fn trace(s: &Scene, o: V, d: V, rng: &mut Rng, depth: u32) -> V {
    let Some(h) = hit(&s.things, o, d, 1e9) else { return sky(d) };
    match h.mat {
        Mat::Light(c) => c,
        Mat::Mirror if depth < 3 => {
            let r = d - h.n * (2.0 * d.dot(h.n));
            trace(s, h.p + h.n * 1e-3, r, rng, depth + 1) * 0.9
        }
        Mat::Mirror => V(0.1, 0.1, 0.1),
        Mat::Diffuse(t) => {
            let a = albedo(t, h.p, h.n);
            let mut light = direct(s, h.p, h.n, rng);
            if depth < 2 {
                let b = hemisphere(h.n, rng);
                light = light + trace(s, h.p + h.n * 1e-3, b, rng, depth + 1);
            }
            let _ = h.t;
            a.mulv(light)
        }
    }
}

fn tone(c: V) -> [u8; 3] {
    let f = |x: f32| {
        let x = x * 0.6;
        let y = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
        (y.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8
    };
    [f(c.0), f(c.1), f(c.2)]
}

fn render(s: &Scene, w: u32, h: u32, spp: u32, ray: &(dyn Fn(f32, f32) -> (V, V) + Sync)) -> RgbImage {
    let mut img = RgbImage::new(w, h);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) as u32;
    let rows: Vec<Vec<[u8; 3]>> = std::thread::scope(|sc| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                sc.spawn(move || {
                    let mut out = Vec::new();
                    let mut y = t;
                    while y < h {
                        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (y as u64 * 7919 + 1));
                        let row: Vec<[u8; 3]> = (0..w)
                            .map(|x| {
                                let mut c = V::default();
                                for _ in 0..spp {
                                    let (o, d) =
                                        ray((x as f32 + rng.f()) / w as f32, (y as f32 + rng.f()) / h as f32);
                                    c = c + trace(s, o, d, &mut rng, 0);
                                }
                                tone(c * (1.0 / spp as f32))
                            })
                            .collect();
                        out.push((y, row));
                        y += threads;
                    }
                    out
                })
            })
            .collect();
        let mut all = vec![Vec::new(); h as usize];
        for hd in handles {
            for (y, row) in hd.join().unwrap() {
                all[y as usize] = row;
            }
        }
        all
    });
    for (y, row) in rows.iter().enumerate() {
        for (x, p) in row.iter().enumerate() {
            img.put_pixel(x as u32, y as u32, Rgb(*p));
        }
    }
    img
}

fn camera(eye: V, at: V, fov_deg: f32, aspect: f32) -> impl Fn(f32, f32) -> (V, V) + Sync {
    let f = (at - eye).norm();
    let r = f.cross(V(0.0, 1.0, 0.0)).norm();
    let u = r.cross(f);
    let k = (fov_deg.to_radians() / 2.0).tan();
    move |sx, sy| (eye, (f + r * ((sx * 2.0 - 1.0) * k) + u * ((1.0 - sy * 2.0) * k / aspect)).norm())
}

fn equirect(eye: V) -> impl Fn(f32, f32) -> (V, V) + Sync {
    move |sx, sy| {
        let yaw = (sx - 0.5) * std::f32::consts::TAU;
        let pitch = (0.5 - sy) * std::f32::consts::PI;
        (eye, V(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos()))
    }
}

fn b(lo: V, hi: V, m: Mat) -> Thing {
    Thing { shape: Shape::Box(lo, hi), mat: m }
}
fn ball(c: V, r: f32, m: Mat) -> Thing {
    Thing { shape: Shape::Ball(c, r), mat: m }
}
fn solid(h: u32) -> Mat {
    Mat::Diffuse(Tex::Solid(hex(h)))
}

/// Walls, floor, ceiling and a window in the far wall (z = d), for a room `w` by `d`, 2.8 high.
fn shell(w: f32, d: f32, wall: Mat, floor: Mat) -> Vec<Thing> {
    let (t, hgt) = (0.15, 2.8);
    let (wx0, wx1, wy0, wy1) = (w * 0.25, w * 0.75, 0.9, 2.35);
    vec![
        b(V(-t, -t, -t), V(w + t, 0.0, d + t), floor),
        b(V(-t, hgt, -t), V(w + t, hgt + t, d + t), solid(0xf4f2ee)),
        b(V(-t, 0.0, -t), V(0.0, hgt, d + t), wall),
        b(V(w, 0.0, -t), V(w + t, hgt, d + t), wall),
        b(V(-t, 0.0, -t), V(w + t, hgt, 0.0), wall),
        // Far wall around the window opening.
        b(V(-t, 0.0, d), V(wx0, hgt, d + t), wall),
        b(V(wx1, 0.0, d), V(w + t, hgt, d + t), wall),
        b(V(wx0, 0.0, d), V(wx1, wy0, d + t), wall),
        b(V(wx0, wy1, d), V(wx1, hgt, d + t), wall),
        // Frame and sill.
        b(V(wx0, wy0 - 0.04, d - 0.12), V(wx1, wy0, d + t), solid(0xffffff)),
        b(
            V((wx0 + wx1) / 2.0 - 0.03, wy0, d + 0.05),
            V((wx0 + wx1) / 2.0 + 0.03, wy1, d + 0.09),
            solid(0xffffff),
        ),
        // Skirting.
        b(V(0.0, 0.0, 0.0), V(w, 0.08, 0.02), solid(0xffffff)),
        b(V(0.0, 0.0, 0.0), V(0.02, 0.08, d), solid(0xffffff)),
        b(V(w - 0.02, 0.0, 0.0), V(w, 0.08, d), solid(0xffffff)),
    ]
}

fn wood() -> Mat {
    Mat::Diffuse(Tex::Planks(hex(0xb5835a), hex(0x8f6240)))
}
fn plant(x: f32, z: f32) -> Vec<Thing> {
    vec![
        b(V(x - 0.18, 0.0, z - 0.18), V(x + 0.18, 0.42, z + 0.18), solid(0xd8d2c6)),
        ball(V(x, 0.85, z), 0.42, solid(0x3f7a3a)),
        ball(V(x + 0.18, 1.2, z - 0.05), 0.28, solid(0x4d8a45)),
    ]
}
fn pendant(x: f32, z: f32) -> (Vec<Thing>, (V, V)) {
    let c = V(x, 2.25, z);
    (
        vec![
            b(V(x - 0.01, 2.3, z - 0.01), V(x + 0.01, 2.8, z + 0.01), solid(0x222222)),
            ball(c, 0.13, Mat::Light(V(9.0, 7.5, 5.5))),
        ],
        (c - V(0.0, 0.2, 0.0), V(3.2, 2.6, 1.9)),
    )
}

fn living() -> Scene {
    let (w, d) = (6.0, 5.0);
    let mut t = shell(w, d, solid(0xe9e4dc), wood());
    let fabric = solid(0x5d6f7e);
    t.extend([
        // Rug.
        b(V(1.4, 0.0, 1.6), V(4.6, 0.012, 3.8), Mat::Diffuse(Tex::Rug(hex(0x9c4f3a), hex(0xd9cdb8)))),
        // Sofa against the left wall, facing +x.
        b(V(0.1, 0.0, 1.5), V(1.05, 0.45, 3.9), fabric),
        b(V(0.1, 0.45, 1.5), V(0.35, 0.95, 3.9), fabric),
        b(V(0.1, 0.45, 1.5), V(1.05, 0.65, 1.72), fabric),
        b(V(0.1, 0.45, 3.68), V(1.05, 0.65, 3.9), fabric),
        b(V(0.4, 0.45, 2.0), V(0.62, 0.8, 2.5), solid(0xe0b14a)),
        b(V(0.4, 0.45, 2.9), V(0.62, 0.8, 3.4), solid(0xc9d6cf)),
        // Coffee table.
        b(V(2.0, 0.38, 2.2), V(3.2, 0.43, 3.2), solid(0x8f6240)),
        b(V(2.05, 0.0, 2.25), V(2.1, 0.38, 2.3), solid(0x222222)),
        b(V(3.1, 0.0, 2.25), V(3.15, 0.38, 2.3), solid(0x222222)),
        b(V(2.05, 0.0, 3.1), V(2.1, 0.38, 3.15), solid(0x222222)),
        b(V(3.1, 0.0, 3.1), V(3.15, 0.38, 3.15), solid(0x222222)),
        b(V(2.4, 0.43, 2.5), V(2.8, 0.47, 2.8), solid(0x2f6e8f)),
        // Media unit and screen on the right wall.
        b(V(5.55, 0.0, 1.4), V(6.0, 0.5, 3.8), solid(0xf2efe9)),
        b(V(5.9, 0.95, 1.8), V(5.97, 1.75, 3.4), solid(0x15171a)),
        // Shelf with books on the near wall.
        b(V(3.6, 0.0, 0.0), V(5.2, 2.0, 0.35), solid(0xf2efe9)),
        b(V(3.7, 1.0, 0.05), V(4.3, 1.3, 0.3), solid(0x9c4f3a)),
        b(V(4.35, 1.0, 0.05), V(5.0, 1.25, 0.3), solid(0x2f6e8f)),
        b(V(3.7, 1.45, 0.05), V(4.6, 1.7, 0.3), solid(0xe0b14a)),
        // Art above the sofa.
        b(V(0.0, 1.35, 2.1), V(0.03, 2.05, 3.3), solid(0x2a3a4a)),
        b(
            V(0.03, 1.42, 2.18),
            V(0.04, 1.98, 3.22),
            Mat::Diffuse(Tex::Tiles(hex(0xd98b5f), hex(0xf0e2c8), 0.3)),
        ),
    ]);
    t.extend(plant(5.3, 4.5));
    let (pt, lamp) = pendant(2.6, 2.7);
    t.extend(pt);
    Scene { things: t, sun: V(-0.35, 0.55, -0.75).norm(), sun_colour: V(4.2, 3.8, 3.2), lamps: vec![lamp] }
}

fn kitchen() -> Scene {
    let (w, d) = (4.5, 4.0);
    let mut t = shell(w, d, solid(0xf1eee8), Mat::Diffuse(Tex::Tiles(hex(0xcfc8bc), hex(0x9a948a), 0.6)));
    let cab = solid(0x3e5a4c);
    let top = solid(0xe8e4dc);
    t.extend([
        // Counter along the right wall with a splashback.
        b(V(3.9, 0.0, 0.3), V(4.5, 0.86, 3.6), cab),
        b(V(3.85, 0.86, 0.3), V(4.5, 0.9, 3.6), top),
        b(V(4.48, 0.9, 0.3), V(4.5, 1.5, 3.6), Mat::Diffuse(Tex::Tiles(hex(0xffffff), hex(0xbfc4c6), 0.15))),
        b(V(4.15, 1.5, 0.3), V(4.5, 2.2, 3.6), cab),
        // Fridge.
        b(V(3.8, 0.0, 0.0), V(4.5, 2.0, 0.3), solid(0xd8dadc)),
        // Island with stools.
        b(V(1.4, 0.0, 1.5), V(2.8, 0.88, 2.5), cab),
        b(V(1.3, 0.88, 1.4), V(2.9, 0.93, 2.6), top),
        b(V(1.55, 0.0, 1.05), V(1.6, 0.65, 1.1), solid(0x222222)),
        b(V(1.45, 0.65, 0.95), V(1.7, 0.7, 1.2), solid(0xb5835a)),
        b(V(2.45, 0.0, 1.05), V(2.5, 0.65, 1.1), solid(0x222222)),
        b(V(2.35, 0.65, 0.95), V(2.6, 0.7, 1.2), solid(0xb5835a)),
        // Fruit bowl.
        ball(V(2.1, 1.0, 2.0), 0.07, solid(0xe08a2e)),
        ball(V(2.2, 1.0, 2.05), 0.07, solid(0xd84a3a)),
    ]);
    t.extend(plant(0.4, 3.6));
    let (pt, lamp) = pendant(2.1, 2.0);
    t.extend(pt);
    Scene { things: t, sun: V(0.3, 0.6, -0.75).norm(), sun_colour: V(4.0, 3.7, 3.2), lamps: vec![lamp] }
}

fn bedroom() -> Scene {
    let (w, d) = (4.5, 4.5);
    let mut t = shell(w, d, solid(0xdfe3e6), wood());
    t.extend([
        // Bed against the left wall, head at x = 0.
        b(V(0.0, 0.0, 1.2), V(2.2, 0.35, 3.0), solid(0x8f6240)),
        b(V(0.0, 0.35, 1.25), V(2.15, 0.55, 2.95), solid(0xf7f5f0)),
        b(V(0.7, 0.55, 1.25), V(2.15, 0.62, 2.95), solid(0x6b7f99)),
        b(V(0.0, 0.35, 1.2), V(0.08, 1.2, 3.0), solid(0x8f6240)),
        b(V(0.12, 0.55, 1.4), V(0.5, 0.72, 2.0), solid(0xffffff)),
        b(V(0.12, 0.55, 2.2), V(0.5, 0.72, 2.8), solid(0xffffff)),
        // Bedside tables with a lamp.
        b(V(0.0, 0.0, 0.55), V(0.5, 0.5, 1.05), solid(0xf2efe9)),
        b(V(0.0, 0.0, 3.15), V(0.5, 0.5, 3.65), solid(0xf2efe9)),
        ball(V(0.25, 0.68, 0.8), 0.14, Mat::Light(V(5.0, 4.0, 2.8))),
        // Wardrobe on the right wall.
        b(V(3.85, 0.0, 0.4), V(4.5, 2.3, 2.4), solid(0xe7e1d6)),
        b(V(3.84, 1.0, 1.38), V(3.85, 1.4, 1.42), solid(0x444444)),
        // Rug.
        b(V(1.0, 0.0, 0.8), V(3.2, 0.012, 3.4), Mat::Diffuse(Tex::Rug(hex(0x4a5a6a), hex(0xe6e1d8)))),
    ]);
    t.extend(plant(3.9, 4.0));
    let (pt, lamp) = pendant(2.2, 2.2);
    t.extend(pt);
    Scene {
        things: t,
        sun: V(-0.4, 0.5, -0.75).norm(),
        sun_colour: V(4.0, 3.6, 3.0),
        lamps: vec![(V(0.25, 0.9, 0.8), V(0.9, 0.7, 0.45)), lamp],
    }
}

fn bathroom() -> Scene {
    let (w, d) = (3.0, 3.2);
    let tile = Mat::Diffuse(Tex::Tiles(hex(0xf4f4f2), hex(0xc9cccd), 0.3));
    let mut t = shell(w, d, tile, Mat::Diffuse(Tex::Tiles(hex(0x5f6a72), hex(0x3c444a), 0.4)));
    t.extend([
        // Bath along the far wall.
        b(V(0.0, 0.0, 2.45), V(1.7, 0.55, 3.2), solid(0xffffff)),
        b(V(0.08, 0.3, 2.53), V(1.62, 0.56, 3.12), solid(0xdfe8ec)),
        // Vanity, basin and mirror on the right wall.
        b(V(2.45, 0.35, 0.6), V(3.0, 0.85, 1.6), solid(0x8f6240)),
        b(V(2.5, 0.85, 0.8), V(2.9, 0.95, 1.4), solid(0xffffff)),
        b(V(2.97, 1.2, 0.7), V(3.0, 2.0, 1.5), Mat::Mirror),
        // Towel.
        b(V(0.0, 1.0, 0.6), V(0.06, 1.6, 1.1), solid(0xd98b5f)),
    ]);
    t.extend(plant(2.7, 2.9));
    let (pt, lamp) = pendant(1.5, 1.4);
    t.extend(pt);
    Scene { things: t, sun: V(0.2, 0.6, -0.75).norm(), sun_colour: V(3.6, 3.4, 3.0), lamps: vec![lamp] }
}

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
    std::fs::create_dir_all(&out).unwrap();
    let quick = std::env::var("ROOM_QUICK").is_ok();
    let (w, h, spp) = if quick { (600, 400, 8) } else { (1800, 1200, 40) };
    let aspect = w as f32 / h as f32;
    let shots: [(&str, Scene, V, V); 5] = [
        ("living", living(), V(5.6, 1.45, 0.4), V(1.5, 0.8, 3.6)),
        ("living-2", living(), V(0.9, 1.3, 4.6), V(4.5, 0.9, 1.2)),
        ("kitchen", kitchen(), V(0.35, 1.5, 0.35), V(3.0, 0.9, 2.6)),
        ("bedroom", bedroom(), V(3.6, 1.5, 0.3), V(0.8, 0.6, 2.4)),
        ("bathroom", bathroom(), V(0.5, 1.6, 0.2), V(1.9, 0.9, 2.4)),
    ];
    for (name, scene, eye, at) in shots {
        let cam = camera(eye, at, 72.0, aspect);
        let img = render(&scene, w, h, spp, &cam);
        img.save(out.join(format!("{name}.jpg"))).unwrap();
        eprintln!("{name} done");
    }
    let (pw, ph, pspp) = if quick { (800, 400, 6) } else { (3072, 1536, 20) };
    let pano = render(&living(), pw, ph, pspp, &equirect(V(3.9, 1.5, 1.6)));
    pano.save(out.join("living-360.jpg")).unwrap();
    eprintln!("panorama done");
}
