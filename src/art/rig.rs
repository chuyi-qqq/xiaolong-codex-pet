//! Perspective projection of an articulated relief mesh, using premultiplied texture samples.
use super::{smooth, Pose};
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
    t: f32,
    strength: f32,
    desk: bool,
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
        let hair = smooth((y - 224.) / 245.) * (1. - smooth((x - 165.) / 130.));
        let lag = (y - 230.) * 0.005;
        px += self.strength * hair * (10. * (2.33 * t - lag).sin() + 6. * (1.24 * t - lag).sin());
        py += self.strength * hair * (5.5 * (2.3 * t - lag).cos() - self.breath * 0.7);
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
        let (s, c) = (wag * tip * wag_scale).sin_cos();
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
    pose: Pose,
    t: f32,
    look: [f32; 2],
) {
    let strength = match pose {
        Pose::Type => 0.79,
        Pose::Think | Pose::Wait => 0.46,
        _ => 1.,
    };
    let bones = Bones {
        yaw: (strength * (0.155 * look[0] + 0.042 * (t * 1.55).sin())).sin_cos(),
        pitch: (strength * (0.101 * look[1] + 0.034 * (t * 2.56).sin())).sin_cos(),
        tilt: (strength * (0.059 * look[0] + 0.043 * (1.71 * t).sin() + 0.018 * (3.75 * t).sin()))
            .sin_cos(),
        breath: (3.8 * (t * 2.47).sin() + 1.8 * (t * 1.26).sin()) * strength,
        t,
        strength,
        desk: pose == Pose::Type,
    };
    let n = out.width() as usize;
    let pixels = out.data_mut().as_chunks_mut::<4>().0;
    let src = src.data().as_chunks::<4>().0;
    let row = |j: usize| -> [Vertex; GRID + 1] {
        std::array::from_fn(|i| {
            bones.vertex(i as f32 / GRID as f32, j as f32 / GRID as f32, n as f32, tr)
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
}
