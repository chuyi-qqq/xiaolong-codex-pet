//! Perspective projection of an articulated relief mesh, using premultiplied texture samples.
use super::{
    blend::{Guide, Landmarks, Offset},
    smooth, Pose,
};
use tiny_skia::{Pixmap, Transform};

const GRID: usize = 32;
#[derive(Clone, Copy, Default)]
pub(super) struct Vertex {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) u: f32,
    pub(super) v: f32,
}

struct Bones {
    yaw: (f32, f32),
    pitch: (f32, f32),
    tilt: (f32, f32),
    breath: f32,
    lean: f32,
    shoulder: f32,
    flick: f32,
    t: f32,
    strength: f32,
    desk: bool,
    ear: [f32; 2],
}

impl Bones {
    fn vertex(&self, u: f32, v: f32, n: f32, tr: Transform) -> Vertex {
        let (x, y) = (u * 627., v * 627.);
        let (mut a, mut b, z) = (x - 356., y - 263., {
            let r = ((x - 362.) / 164.).powi(2) + ((y - 172.) / 133.).powi(2);
            26. + 98. * (1. - r * 0.72).clamp(0., 1.).powi(2)
        });
        // The neck is the pivot. Shoulders turn less than the skull, the lap stays planted.
        let head = 1. - smooth((y - 241.) / 92.);
        let (sy, cy) = self.yaw;
        let (sp, cp) = self.pitch;
        let (sr, cr) = self.tilt;
        let z1 = z * cy - a * sy;
        a = a * cy + z * sy;
        let z2 = z1 * cp - b * sp;
        b = b * cp + z1 * sp;
        let perspective = 1280. / (1280. + z - z2);
        let torso = 1. - smooth((y - 250.) / 160.);
        let mut px = x + head * ((a * cr - b * sr) * perspective + 356. - x);
        let mut py = y + head * ((a * sr + b * cr) * perspective + 263. - y) - torso * self.breath;
        let t = self.t;
        let sleeve = (1. - smooth(((x - 371.).abs() - 54.) / 118.))
            * smooth((y - 224.) / 69.)
            * (1. - smooth((y - 310.) / 65.));
        px += self.lean * torso;
        py += self.shoulder * sleeve * ((x - 372.) / 84.).clamp(-1., 1.);
        let hair = smooth((y - 224.) / 245.) * (1. - smooth((x - 165.) / 130.));
        let lag = (y - 230.) * 0.005;
        px += self.strength * hair * (10. * (2.33 * t - lag).sin() + 6. * (1.24 * t - lag).sin());
        py += self.strength * hair * (5.5 * (2.3 * t - lag).cos() - self.breath * 0.7);
        // Rotate the ear tips around their roots. The head keeps its silhouette.
        let (side, ear, root, base) = if x < 360. {
            (-1., self.ear[0], 293., 246.)
        } else {
            (1., self.ear[1], 468., 223.)
        };
        if ear > 0. {
            let tip = smooth((side * (x - root) + 8.) / 40.)
                * smooth((65. - (y - base).abs()) / 37.)
                * smooth((83. - (x - root).abs()) / 28.);
            py -= tip * ear * 15.;
            px -= tip * side * ear * 3.;
        }
        // Two travelling phases run down the tail from the hand to the raised heart tip.
        let tip =
            smooth((x - 440.) / 104.) * smooth((y - 283.) / 65.) * (1. - smooth((y - 442.) / 64.));
        let wag = 0.26 * (t * 2.9 - 0.004 * (x - 450.)).sin() + 0.09 * (t * 4.6 - y * 0.014).sin();
        let tip = if self.desk {
            tip * smooth((x - 509.) / 44.)
        } else {
            tip
        };
        let wag_scale = if self.desk { 0.65 } else { self.strength };
        let (s, c) = ((wag + self.flick) * tip * wag_scale).sin_cos();
        px += (c - 1.) * (x - 499.) - s * (y - 448.);
        py += s * (x - 499.) + (c - 1.) * (y - 448.) + 5. * tip * (t * 3.1).sin() * self.strength;
        if self.desk {
            let lock =
                (1. - smooth(((x - 325.).abs() - 44.) / 24.)) * (1. - smooth((y - 20.) / 44.));
            px += lock * (4.8 * (t * 3.74).sin() + 2.6 * (t * 6.12).sin());
        }
        let (x, y) = (px * n / 627., py * n / 627.);
        Vertex {
            x: tr.sx * x + tr.kx * y + tr.tx,
            y: tr.ky * x + tr.sy * y + tr.ty,
            u: u * n - 0.5,
            v: v * n - 0.5,
        }
    }
}

// Evaluate texture coordinates once per scanline. Shared edges use half-open pixel coverage.
pub(super) fn triangle(
    out: &mut [[u8; 4]],
    src: &[[u8; 4]],
    n: usize,
    [mut a, mut b, mut c]: [Vertex; 3],
) {
    if a.y > b.y {
        std::mem::swap(&mut a, &mut b)
    }
    if b.y > c.y {
        std::mem::swap(&mut b, &mut c)
    }
    if a.y > b.y {
        std::mem::swap(&mut a, &mut b)
    }
    let det = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
    if det.abs() < 0.0001 {
        return;
    }
    let grad = |p: f32, q: f32| {
        (
            (p * (c.y - a.y) - q * (b.y - a.y)) / det,
            (q * (b.x - a.x) - p * (c.x - a.x)) / det,
        )
    };
    let (du, uy) = grad(b.u - a.u, c.u - a.u);
    let (dv, vy) = grad(b.v - a.v, c.v - a.v);
    let edge = |x: f32| ((x - 0.5).ceil() as usize).min(n);
    for y in edge(a.y)..edge(c.y) {
        let yc = y as f32 + 0.5;
        let cut = |p: Vertex, q: Vertex| p.x + (q.x - p.x) * ((yc - p.y) / (q.y - p.y));
        let one = cut(a, c);
        let other = if yc < b.y { cut(a, b) } else { cut(b, c) };
        let start = edge(one.min(other));
        let end = edge(one.max(other));
        let mut u = a.u + du * (start as f32 + 0.5 - a.x) + uy * (yc - a.y);
        let mut v = a.v + dv * (start as f32 + 0.5 - a.x) + vy * (yc - a.y);
        for dst in &mut out[y * n + start..y * n + end] {
            if u >= 0. && v >= 0. && u < (n - 1) as f32 && v < (n - 1) as f32 {
                let i = u as usize + v as usize * n;
                let w = (u.fract() * 256.) as u32;
                let h = (v.fract() * 256.) as u32;
                let (a, b, c, d) = (src[i], src[i + 1], src[i + n], src[i + n + 1]);
                if a[3] | b[3] | c[3] | d[3] != 0 {
                    let p: [u8; 4] = std::array::from_fn(|k| {
                        let top = a[k] as u32 * (256 - w) + b[k] as u32 * w;
                        let bot = c[k] as u32 * (256 - w) + d[k] as u32 * w;
                        ((top * (256 - h) + bot * h + 32768) >> 16) as u8
                    });
                    if p[3] == 255 || dst[3] == 0 {
                        *dst = p
                    } else {
                        let back = 255 - p[3] as u32;
                        *dst = std::array::from_fn(|k| {
                            (p[k] as u32 + (dst[k] as u32 * back + 127) / 255) as u8
                        });
                    }
                }
            }
            u += du;
            v += dv;
        }
    }
}

pub(super) fn draw(
    out: &mut Pixmap,
    src: &Pixmap,
    tr: Transform,
    sample: super::Sample,
    look: [f32; 2],
    guide: Option<Guide>,
) -> Landmarks {
    let pose = sample.pose;
    let t = sample.clock;
    let act = super::play::Acting::at(pose, sample.ms as f32 * 0.001);
    let strength = match pose {
        Pose::Type => 0.79,
        Pose::Think | Pose::Wait => 0.46,
        _ => 1.,
    };
    // A glance starts in the eyes. The torso follows, checks its motion,
    // then relaxes. The tail flick trails the weight shift.
    let beat = t.rem_euclid(16.4);
    let pulse = |center, span| super::bump(beat, center, span);
    let settle = pulse(3.86, 1.23) - 0.55 * pulse(5.16, 0.65) - 0.83 * pulse(11.35, 1.75);
    let nod = pulse(7.57, 0.33) - 0.64 * pulse(7.97, 0.35) + 0.52 * pulse(8.37, 0.28);
    let attention = if pose == Pose::Type { 0.31 } else { strength };
    let air = (t * 1.96).sin();
    let bones = Bones {
        ear: act.ear,
        lean: act.tilt * 25. + attention * (5.5 * settle + 2.7 * look[0]),
        shoulder: act.tilt * 48. + attention * (5.6 * settle + 1.8 * (t * 2.3 - 0.64).sin()),
        flick: act.tail
            + attention
                * (0.24 * pulse(4.51, 0.44) - 0.15 * pulse(4.97, 0.51) + 0.22 * pulse(11.95, 0.6)),
        yaw: (strength * (0.155 * look[0] + 0.042 * (t * 1.55).sin())).sin_cos(),
        pitch: (strength * (0.126 * look[1] + 0.019 * (t * 2.56).sin()) + 0.124 * nod * attention)
            .sin_cos(),
        tilt: (act.tilt + strength * (0.076 * look[0] + 0.027 * (1.71 * t).sin() + 0.096 * settle))
            .sin_cos(),
        breath: act.lift + (4.2 * air + 0.78 * air * air + 1.4 * (t * 1.26).sin()) * strength
            - 3.7 * nod * attention,
        t,
        strength,
        desk: pose == Pose::Type,
    };
    let n = out.width() as f32;
    let index = match pose {
        Pose::Type => 2,
        Pose::Think => 5,
        Pose::Wait => 3,
        _ => 0,
    };
    let at = Landmarks::new(index, |x, y| {
        let p = bones.vertex(x / 627., y / 627., n, tr);
        [p.x * 627. / n, p.y * 627. / n]
    });
    mesh(out, src, at, guide, |u, v| bones.vertex(u, v, n, tr))
}

pub(super) fn flat(
    out: &mut Pixmap,
    src: &Pixmap,
    tr: Transform,
    index: usize,
    guide: Guide,
) -> Landmarks {
    let n = out.width() as f32;
    let at = Landmarks::flat(index, tr, n);
    mesh(out, src, at, Some(guide), |u, v| Vertex {
        x: (tr.sx * u + tr.kx * v) * n + tr.tx,
        y: (tr.ky * u + tr.sy * v) * n + tr.ty,
        u: u * n - 0.5,
        v: v * n - 0.5,
    })
}
fn mesh(
    out: &mut Pixmap,
    src: &Pixmap,
    at: Landmarks,
    guide: Option<Guide>,
    vertex: impl Fn(f32, f32) -> Vertex,
) -> Landmarks {
    let goal = guide.map_or(at, |g| g.target(at));
    let shift = guide.map(|g| Offset::new(at, goal, g.lift()));
    let n = out.width() as usize;
    let pixels = out.data_mut().as_chunks_mut::<4>().0;
    let src = src.data().as_chunks::<4>().0;
    let row = |j: usize| -> [Vertex; GRID + 1] {
        std::array::from_fn(|i| {
            let p = vertex(i as f32 / GRID as f32, j as f32 / GRID as f32);
            shift.as_ref().map_or(p, |d| d.apply(p, n as f32 / 627.))
        })
    };
    let mut top = row(0);
    for y in 1..=GRID {
        let bottom = row(y);
        for i in 0..GRID {
            triangle(pixels, src, n, [top[i], top[i + 1], bottom[i]]);
            triangle(pixels, src, n, [top[i + 1], bottom[i + 1], bottom[i]]);
        }
        top = bottom;
    }
    goal
}
