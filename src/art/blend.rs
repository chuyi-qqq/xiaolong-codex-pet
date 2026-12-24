//! Move the drawing's control points, never resample a displayed bitmap.
use super::{rig::Vertex, smooth, Art, Pose};
use tiny_skia::{Pixmap, Transform};

#[derive(Clone, Copy)]
pub(super) struct Landmarks {
    eyes: [f32; 2],
    crown: [f32; 2],
    roll: f32,
    seat: [f32; 2],
    desk: bool,
    wrists: [[f32; 2]; 2],
    flower: [f32; 2],
    ear: [f32; 2],
    left_ear: [f32; 2],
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
        let (left, right, flower) = match index {
            2 => ((336., 357.), (433., 354.), (237., 160.)),
            3 => ((342., 329.), (388., 329.), (222., 164.)),
            5 => ((330., 284.), (398., 377.), (228., 167.)),
            _ => ((368., 374.), (417., 371.), (246., 162.)),
        };
        let eyes = map(x, y);
        let (s, c) = degrees.to_radians().sin_cos();
        let side = map(x + c * 40., y + s * 40.);
        Self {
            eyes,
            desk: index == 2,
            wrists: [map(left.0, left.1), map(right.0, right.1)],
            flower: map(flower.0, flower.1),
            left_ear: match index {
                2 => map(230., 260.),
                3 => map(225., 260.),
                5 => map(238., 258.),
                _ => map(250., 260.),
            },
            ear: match index {
                2 => map(498., 235.),
                3 => map(488., 222.),
                5 => map(494., 207.),
                _ => map(510., 217.),
            },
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
            left_ear: std::array::from_fn(|i| mix(self.left_ear[i], other.left_ear[i], head)),
            ear: std::array::from_fn(|i| mix(self.ear[i], other.ear[i], head)),
            flower: std::array::from_fn(|i| mix(self.flower[i], other.flower[i], head)),
            desk: other.desk,
            wrists: std::array::from_fn(|hand| {
                let arc = smooth((t - 0.075 * hand as f32) / 0.89);
                std::array::from_fn(|i| mix(self.wrists[hand][i], other.wrists[hand][i], arc))
            }),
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
    staged: bool,
}

impl Guide {
    pub(super) fn board(self) -> f32 {
        if !self.staged {
            return 0.;
        }
        if self.from.desk {
            smooth((0.93 - self.t) / 0.37)
        } else if self.to.is_some_and(|to| to.desk) {
            smooth((self.t - 0.16) / 0.37)
        } else {
            0.
        }
    }
    pub(super) fn blink(self) -> f32 {
        if self.staged {
            super::bump(self.t, 0.345, 0.32)
        } else {
            0.
        }
    }
    pub(super) fn lift(self) -> f32 {
        // Lift the forearms just before the drawing changes. Weight returns
        // to the lap a little later than the head.
        if self.change_drawing {
            if self.staged {
                17. * super::bump(self.t, 0.54, 0.44) - 4. * super::bump(self.t, 0.13, 0.13)
            } else {
                11. * super::bump(self.t, 0.52, 0.46)
            }
        } else {
            0.
        }
    }
    pub(super) fn target(self, native: Landmarks) -> Landmarks {
        let mut goal = self.from.between(self.to.unwrap_or(native), self.t);
        if self.staged {
            let dip = 9. * super::bump(self.t, 0.36, 0.32) - 3. * super::bump(self.t, 0.75, 0.21);
            goal.eyes[1] += dip;
            goal.crown[1] += 0.65 * dip;
            goal.flower[1] += 0.8 * dip;
            goal.ear[1] += 0.9 * dip;
            goal.left_ear[1] += 0.9 * dip;
        }
        goal
    }
}

pub(super) struct Offset {
    at: Landmarks,
    target: Landmarks,
    rotation: (f32, f32),
    lift: f32,
    staged: bool,
}
impl Offset {
    pub(super) fn new(at: Landmarks, target: Landmarks, guide: Guide) -> Self {
        Self {
            at,
            target,
            lift: guide.lift(),
            staged: guide.staged,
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
        let mut movement = [
            shift(0, (c - 1.) * dx - s * dy),
            shift(1, s * dx + (c - 1.) * dy),
        ];
        if self.staged {
            // A planted elbow leaves the two cuffs free to lead and follow.
            let flower = smooth((116. - (x - a.flower[0]).abs()) / 89.)
                * smooth((107. - (y - a.flower[1]).abs()) / 85.);
            let (tip, goal) = if dx < 0. {
                (a.left_ear, b.left_ear)
            } else {
                (a.ear, b.ear)
            };
            let ear =
                smooth((68. - (x - tip[0]).abs()) / 43.) * smooth((76. - (y - tip[1]).abs()) / 49.);
            let mut weight = 0.;
            let mut reach = [0.; 2];
            for (wrist, goal) in a.wrists.iter().zip(b.wrists) {
                let w = smooth((86. - (x - wrist[0]).abs()) / 76.)
                    * smooth((86. - (y - wrist[1]).abs()) / 74.)
                    * smooth((y - a.eyes[1] - 45.) / 46.);
                weight += w;
                for i in 0..2 {
                    reach[i] += (goal[i] - wrist[i]) * w;
                }
            }
            for i in 0..2 {
                let d = &mut movement[i];
                *d += ear * ((goal[i] - tip[i]) * scale - *d);
                *d += flower * ((b.flower[i] - a.flower[i]) * scale - *d);
                let reach_mask = if a.desk { smooth((379. - y) / 40.) } else { 1. };
                *d += 0.55
                    * reach_mask
                    * (scale * reach[i] / weight.max(1.) - *d * weight.min(1.))
                        .clamp(-scale * 21., scale * 21.);
            }
        }
        v.x += movement[0];
        v.y += movement[1];
        let lap = smooth((160. - dx.abs()) / 67.) * smooth((95. - (y - 365.).abs()) / 59.);
        if a.desk && self.staged {
            // The board tips toward the lap while the fingers lift away.
            let board = smooth((178. - (x - 377.).abs()) / 40.)
                * smooth((y - 345.) / 38.)
                * smooth((458. - y) / 34.);
            v.y += board * scale * self.lift * (0.42 + 0.013 * (397. - y));
        }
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
    staged: bool,
}

// The head leads the hands. Find a short low-contrast
// boundary along the collar so each pixel belongs to one drawing.
fn join(lower: &mut Pixmap, upper: &Pixmap, center: f32) {
    let n = lower.width() as usize;
    let mid = (center * n as f32 / 627.) as usize;
    let r = n / 7;
    let h = 2 * r + 1;
    let top = mid.clamp(r, n - r - 1) - r;
    let a = lower.data_mut().as_chunks_mut::<4>().0;
    let b = upper.data().as_chunks::<4>().0;
    let mut back = vec![0i8; n * h];
    let mut cost = vec![0u32; h + 2];
    let mut next = cost.clone();
    for x in 0..n {
        cost[0] = u32::MAX / 2;
        cost[h + 1] = cost[0];
        let dx = (x as f32 / n as f32) * 627. - 370.;
        let side = if dx > 0. {
            smooth((dx - 41.) / 104.)
        } else {
            smooth((-dx - 131.) / 76.)
        };
        let ideal = r - (side * 0.94 * r as f32) as usize;
        for y in 0..h {
            let i = (top + y) * n + x;
            let error: u32 = (0..4).map(|k| a[i][k].abs_diff(b[i][k]) as u32).sum();
            let (best, step) = [(cost[y + 1], 0), (cost[y] + 9, -1), (cost[y + 2] + 9, 1)]
                .into_iter()
                .min()
                .unwrap();
            let distance = (y.abs_diff(ideal) * 627 / n) as u32;
            next[y + 1] = best + error + distance * distance / 8;
            back[x * h + y] = step;
        }
        std::mem::swap(&mut cost, &mut next);
    }
    let mut y = (0..h).min_by_key(|i| cost[i + 1]).unwrap();
    for x in (0..n).rev() {
        for i in 0..top + y {
            a[i * n + x] = b[i * n + x];
        }
        y = y.wrapping_add_signed(back[x * h + y] as isize);
    }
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
            } else {
                let g = Guide {
                    from: cut.from,
                    to: None,
                    change_drawing: cut.change_drawing,
                    t,
                    staged: cut.staged,
                };
                if cut.change_drawing && t < if cut.staged { 0.56 } else { 0.47 } {
                    let old_guide = Guide {
                        to: Some(cut.to),
                        ..g
                    };
                    let mut old = art.render(cut.outgoing, Some(old_guide));
                    if cut.staged && t >= 0.32 {
                        let new = art.render(sample, Some(g));
                        join(&mut old.pixels, &new.pixels, old.at.eyes[1] + 65.);
                    }
                    self.visible = Some(cut.outgoing);
                    return &self.last.insert(old).pixels;
                }
                guide = Some(g);
            }
        }
        let next = art.render(sample, guide);
        let key = (pose, next.index);
        let changed = self.requested.replace(key) != Some(key);
        if continuous && changed {
            let old = self.last.as_ref().unwrap();
            let change_drawing = old.index != next.index;
            let sitting = |index| matches!(index, 0 | 2 | 3 | 5);
            let staged = art.builtin
                && change_drawing
                && sitting(old.index)
                && sitting(next.index)
                && !matches!(pose, Pose::Land | Pose::Drag);
            let duration = if staged {
                0.288
            } else if matches!(pose, Pose::Drag | Pose::Land) {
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
                staged,
            });
            return &self.last.as_ref().unwrap().pixels;
        }
        self.visible = Some(sample);
        &self.last.insert(next).pixels
    }
}
