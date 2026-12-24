//! Track the visible pose, including interrupted transitions. The face moves
//! about the neck before the lower body settles into its new seat.
use super::{
    rig::{triangle, Vertex},
    smooth, Art, Pose,
};
use tiny_skia::{Pixmap, Transform};

#[derive(Clone, Copy)]
pub(super) struct Landmarks {
    eyes: [f32; 2],
    crown: [f32; 2],
    roll: f32,
    seat: [f32; 2],
}

impl Landmarks {
    pub(super) fn new(index: usize, map: impl Fn(f32, f32) -> [f32; 2]) -> Self {
        // Eye midpoint, angle of the lash line, and the centre under the skirt.
        let (x, y, degrees, seat_x, seat_y): (f32, f32, f32, f32, f32) = match index {
            2 | 8 => (375., 236., -7., 379., 435.),
            3 => (357., 198., -17., 357., 432.),
            4 => (376., 207., -11., 378., 429.),
            5 => (367., 198., -18., 366., 434.),
            6 => (370., 244., -12., 374., 447.),
            7 | 10 | 11 => (351., 187., -15., 339., 403.),
            12..=15 => (371., 201., -17., 370., 426.),
            16 => (381., 210., -11., 382., 421.),
            17 => (370., 282., 17., 349., 408.),
            18 => (390., 237., -15., 380., 438.),
            19 => (342., 213., -19., 369., 416.),
            20..=23 => (360., 200., -13., 360., 405.),
            24..=27 => (370., 206., -14., 373., 424.),
            _ => (383., 204., -17.8, 381., 432.),
        };
        let crown = match index {
            2 | 8 => map(317., 35.),
            3 => map(301., 35.),
            4 => map(326., 32.),
            5 => map(307., 34.),
            7 | 10 | 11 => map(290., 34.),
            17 => map(411., 92.),
            _ => map(x - 54., 34.),
        };
        let eyes = map(x, y);
        let (s, c) = degrees.to_radians().sin_cos();
        let side = map(x + c * 40., y + s * 40.);
        Self {
            eyes,
            crown,
            roll: (side[1] - eyes[1]).atan2(side[0] - eyes[0]),
            seat: map(seat_x, seat_y),
        }
    }
    pub(super) fn flat(index: usize, tr: Transform, n: f32) -> Self {
        Self::new(index, |x, y| {
            [
                tr.sx * x + tr.kx * y + tr.tx * 627. / n,
                tr.ky * x + tr.sy * y + tr.ty * 627. / n,
            ]
        })
    }
    fn between(self, other: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32, w: f32| a + (b - a) * w;
        let head = smooth(t / 0.9);
        let settle = smooth((t - 0.1) / 0.9);
        Self {
            crown: std::array::from_fn(|i| mix(self.crown[i], other.crown[i], head)),
            eyes: std::array::from_fn(|i| mix(self.eyes[i], other.eyes[i], head)),
            seat: std::array::from_fn(|i| mix(self.seat[i], other.seat[i], settle)),
            roll: mix(self.roll, other.roll, head),
        }
    }
}

pub(super) struct Frame {
    pub(super) pixels: Pixmap,
    pub(super) index: usize,
    pub(super) at: Landmarks,
}
impl Frame {
    fn align(&self, goal: Landmarks) -> Pixmap {
        const GRID: usize = 18;
        let n = self.pixels.width();
        let mut dst = Pixmap::new(n, n).unwrap();
        let pixels = dst.data_mut().as_chunks_mut::<4>().0;
        let source = self.pixels.data().as_chunks::<4>().0;
        let n = n as usize;
        let k = n as f32 / 627.;
        let a = self.at;
        let (s, c) = (goal.roll - a.roll).clamp(-0.31, 0.31).sin_cos();
        let row = |j: usize| -> [Vertex; GRID + 1] {
            let y = 627. * j as f32 / GRID as f32;
            let head = 1. - smooth((y - a.eyes[1] - 24.) / 146.);
            let weight = smooth(y.min(627. - y) / 97.);
            let dy = y - a.eyes[1];
            std::array::from_fn(|i| {
                let x = 627. * i as f32 / GRID as f32;
                let amount = weight * smooth(x.min(627. - x) / 119.);
                let dx = x - a.eyes[0];
                let mx = goal.eyes[0] - a.eyes[0] + (c - 1.) * dx - s * dy;
                let my = goal.eyes[1] - a.eyes[1] + s * dx + (c - 1.) * dy;
                let face = smooth((y - a.eyes[1] + 139.) / 110.) * smooth((208. - dx.abs()) / 97.);
                let mx = face * mx + (1. - face) * (goal.crown[0] - a.crown[0]);
                let my = face * my + (1. - face) * (goal.crown[1] - a.crown[1]);
                let tx = mx * head + (goal.seat[0] - a.seat[0]) * (1. - head);
                let ty = my * head + (goal.seat[1] - a.seat[1]) * (1. - head);
                Vertex {
                    x: (x + amount * tx) * k,
                    y: (y + amount * ty) * k,
                    u: x * k - 0.5,
                    v: y * k - 0.5,
                }
            })
        };
        let mut top = row(0);
        for j in 1..=GRID {
            let bottom = row(j);
            for i in 0..GRID {
                triangle(pixels, source, n, [top[i], top[i + 1], bottom[i]]);
                triangle(pixels, source, n, [top[i + 1], bottom[i + 1], bottom[i]]);
            }
            top = bottom;
        }
        dst
    }
    fn enter(&mut self, previous: &Self, t: f32) {
        let new_at = previous.at.between(self.at, t);
        let mut old = previous.align(new_at);
        let incoming = self.align(new_at);
        let n = old.width() as usize;
        let scale = 627. / n as f32;
        for (y, (to, from)) in old
            .data_mut()
            .chunks_exact_mut(n * 4)
            .zip(incoming.data().chunks_exact(n * 4))
            .enumerate()
        {
            let y = y as f32 * scale;
            let body = smooth((t - 0.25 - 0.22 * smooth((y - 196.) / 174.)) / 0.31);
            // Keep the eye and mouth drawings crisp while changing expressions.
            let face = smooth((t - 0.36) / 0.15);
            let mask = smooth((104. - (y - new_at.eyes[1] - 10.).abs()) / 36.);
            for (i, (dst, src)) in to
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(from.as_chunks::<4>().0)
                .enumerate()
            {
                if dst[3] | src[3] == 0 {
                    continue;
                }
                let eyes = mask * smooth((132. - (i as f32 * scale - new_at.eyes[0]).abs()) / 41.);
                let mix = (256. * (body + (face - body) * eyes)).round() as u32;
                for j in 0..4 {
                    dst[j] = ((dst[j] as u32 * (256 - mix) + src[j] as u32 * mix + 128) >> 8) as u8;
                }
            }
        }
        self.at = new_at;
        self.pixels = old;
    }
}
struct Cut {
    old: Frame,
    start: f32,
    duration: f32,
}
#[derive(Default)]
pub struct Animator {
    last: Option<Frame>,
    pose: Option<Pose>,
    last_clock: f32,
    neck: [f32; 2],
    cut: Option<Cut>,
}
impl Animator {
    pub fn transitioning(&self) -> bool {
        self.cut.is_some()
    }
    pub fn draw(
        &mut self,
        art: &Art,
        pose: Pose,
        ms: u64,
        clock: f32,
        gaze: [f32; 2],
        inertia: f32,
    ) -> &Pixmap {
        let dt = clock - self.last_clock;
        let follow = if self.pose.is_none() || !(0.0..0.35).contains(&dt) {
            1.
        } else {
            1. - (-dt * 7.6).exp()
        };
        let lag = std::array::from_fn(|i| {
            self.neck[i] += (gaze[i] - self.neck[i]) * follow;
            (self.neck[i] - gaze[i]) * 0.93
        });
        let mut next = art.render(pose, ms, clock, gaze, lag, inertia);
        let switched = self.pose != Some(pose);
        if !(0.0..0.35).contains(&dt)
            || self
                .last
                .as_ref()
                .is_none_or(|f| f.pixels.width() != next.pixels.width())
        {
            self.cut = None;
        } else if let Some(old) = self.last.take() {
            if old.index != next.index || switched {
                let duration = if matches!(pose, Pose::Drag | Pose::Land) {
                    0.106
                } else if switched {
                    0.195
                } else {
                    0.133
                };
                self.cut = Some(Cut {
                    old,
                    start: clock,
                    duration,
                });
            }
        }
        if let Some(cut) = &self.cut {
            let t = (clock - cut.start) / cut.duration;
            if t >= 1. {
                self.cut = None;
            } else if t == 0. {
                next.pixels = cut.old.pixels.clone();
                next.at = cut.old.at;
            } else {
                next.enter(&cut.old, t)
            }
        }
        self.last_clock = clock;
        self.pose = Some(pose);
        &self.last.insert(next).pixels
    }
}
