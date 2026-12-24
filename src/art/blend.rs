//! Move the drawing's control points, never resample a displayed bitmap.
use super::{rig::Vertex, smooth, Art, Pose};
use tiny_skia::{Pixmap, Transform};

#[derive(Clone, Copy)]
pub(super) struct Landmarks {
    eyes: [f32; 2],
    crown: [f32; 2],
    roll: f32,
    seat: [f32; 2],
    tail: [f32; 2],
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
            tail: map(547., 368.),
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
        let settle = smooth((t - 0.18) / 0.82);
        Self {
            tail: std::array::from_fn(|i| mix(self.tail[i], other.tail[i], settle)),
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

// Guide both sides of a switch along the same path. Discrete drawings change
// at peak speed. Interpolating their pixels would draw two sets of lashes.
#[derive(Clone, Copy)]
pub(super) struct Guide {
    from: Landmarks,
    to: Option<Landmarks>,
    change_drawing: bool,
    t: f32,
}

impl Guide {
    pub(super) fn lift(self) -> f32 {
        // Lift the forearms just before the drawing changes. Weight returns
        // to the lap a little later than the head.
        if self.change_drawing {
            11. * super::bump(self.t, 0.52, 0.46)
        } else {
            0.
        }
    }
    pub(super) fn target(self, native: Landmarks) -> Landmarks {
        self.from.between(self.to.unwrap_or(native), self.t)
    }
}

pub(super) struct Offset {
    at: Landmarks,
    target: Landmarks,
    rotation: (f32, f32),
    lift: f32,
}
impl Offset {
    pub(super) fn new(at: Landmarks, target: Landmarks, lift: f32) -> Self {
        Self {
            at,
            target,
            lift,
            rotation: (target.roll - at.roll).clamp(-0.27, 0.27).sin_cos(),
        }
    }
    // Work in atlas units before the rasterizer looks up a single texel.
    pub(super) fn apply(&self, mut v: Vertex, scale: f32) -> Vertex {
        let (x, y) = (v.x / scale, v.y / scale);
        let a = self.at;
        let b = self.target;
        let (s, c) = self.rotation;
        let dx = x - a.eyes[0];
        let dy = y - a.eyes[1];
        let face = smooth((dy + 142.) / 111.) * smooth((218. - dx.abs()) / 105.);
        let head = 1. - smooth((dy - 24.) / 146.);
        let amount = scale * smooth(y.min(627. - y) / 88.) * smooth(x.min(627. - x) / 102.);
        let shift = |i: usize, r: f32| {
            let eye = b.eyes[i] - a.eyes[i] + r;
            let skull = b.crown[i] - a.crown[i];
            let body = b.seat[i] - a.seat[i];
            amount * (head * (face * eye + (1. - face) * skull) + (1. - head) * body)
        };
        v.x += shift(0, (c - 1.) * dx - s * dy);
        v.y += shift(1, s * dx + (c - 1.) * dy);
        let lap = smooth((160. - dx.abs()) / 67.) * smooth((95. - (y - 365.).abs()) / 59.);
        v.y -= lap * scale * self.lift;
        v
    }
}

#[derive(Clone, Copy)]
pub(super) struct Sample {
    pub(super) pose: Pose,
    pub(super) ms: u64,
    pub(super) clock: f32,
    pub(super) gaze: [f32; 2],
    pub(super) lag: [f32; 2],
    pub(super) inertia: f32,
}
#[derive(Clone, Copy)]
struct Cut {
    outgoing: Sample,
    from: Landmarks,
    to: Landmarks,
    start: f32,
    duration: f32,
    change_drawing: bool,
}

#[derive(Default)]
pub struct Animator {
    last: Option<Frame>,
    visible: Option<Sample>,
    requested: Option<(Pose, usize)>,
    last_clock: f32,
    neck: [f32; 2],
    cut: Option<Cut>,
}
impl Animator {
    pub fn over_tail(&self, x: f32, y: f32) -> bool {
        self.cut.is_none()
            && self.last.as_ref().is_some_and(|f| {
                let [u, v] = f.at.tail;
                f.index == 0 && (x * 627. - u).hypot(y * 627. - v) < 42.
            })
    }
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
        let continuous = (0.0..0.35).contains(&dt)
            && self
                .last
                .as_ref()
                .is_some_and(|f| f.pixels.width() == art.size);
        let follow = if continuous {
            1. - (-dt * 7.6).exp()
        } else {
            1.
        };
        let lag = std::array::from_fn(|i| {
            self.neck[i] += (gaze[i] - self.neck[i]) * follow;
            (self.neck[i] - gaze[i]) * 0.93
        });
        self.last_clock = clock;
        let sample = Sample {
            pose,
            ms,
            clock,
            gaze,
            lag,
            inertia,
        };
        let switched = self.requested.is_none_or(|(p, _)| p != pose);
        if !continuous || switched {
            self.cut = None;
        }
        let mut guide = None;
        if let Some(cut) = self.cut {
            let t = (clock - cut.start) / cut.duration;
            if t >= 1. {
                self.cut = None;
            } else if t == 0. {
                return &self.last.as_ref().unwrap().pixels;
            } else if cut.change_drawing && t < 0.47 {
                let old = art.render(
                    cut.outgoing,
                    Some(Guide {
                        from: cut.from,
                        to: Some(cut.to),
                        change_drawing: true,
                        t,
                    }),
                );
                self.visible = Some(cut.outgoing);
                return &self.last.insert(old).pixels;
            } else {
                guide = Some(Guide {
                    from: cut.from,
                    to: None,
                    change_drawing: cut.change_drawing,
                    t,
                });
            }
        }
        let next = art.render(sample, guide);
        let key = (pose, next.index);
        let changed = self.requested.replace(key) != Some(key);
        if continuous && changed {
            let old = self.last.as_ref().unwrap();
            let change_drawing = old.index != next.index;
            let duration = if matches!(pose, Pose::Drag | Pose::Land) {
                0.093
            } else if !switched {
                0.104
            } else if change_drawing {
                0.167
            } else {
                0.108
            };
            self.cut = Some(Cut {
                outgoing: self.visible.unwrap(),
                from: old.at,
                to: next.at,
                start: clock,
                duration,
                change_drawing,
            });
            return &self.last.as_ref().unwrap().pixels;
        }
        self.visible = Some(sample);
        &self.last.insert(next).pixels
    }
}
