//! Layered animation registered to the single keyboard drawing in moon.png.
//! Only the small hand/keyboard rectangles need in-between frames.
use super::{bump, eyes::sample, rig, smooth, wings::Wings, Pose};
use tiny_skia::{IntRect, Pixmap, Transform};

const LIFTS: usize = 12;
const PERIOD: u64 = 8640;
// A note is a contact time and the finger column. The pauses are intentional.
const LEFT: &[(i32, i32)] = &[
    (110, 1),
    (508, 0),
    (802, 2),
    (1194, 1),
    (1468, 2),
    (1936, 0),
    (2220, 1),
    (2534, 2),
    (2880, 1),
    (3554, 0),
    (3856, 1),
    (4132, 2),
    (4520, 1),
    (4850, 0),
    (5160, 2),
    (6480, 1),
    (6816, 0),
    (7220, 2),
    (7670, 0),
    (8002, 1),
    (8360, 2),
];
const RIGHT: &[(i32, i32)] = &[
    (289, 1),
    (649, 2),
    (1016, 0),
    (1328, 1),
    (1682, 2),
    (2072, 1),
    (2394, 0),
    (2712, 2),
    (3136, 1),
    (3700, 2),
    (3992, 1),
    (4286, 0),
    (4704, 2),
    (4990, 1),
    (5368, 0),
    (6300, 2),
    (6630, 0),
    (7054, 1),
    (7470, 2),
    (7832, 0),
    (8150, 1),
    (8512, 2),
];

#[derive(Default, Clone, Copy)]
struct Touch {
    lift: f32,
    light: f32,
    finger: i32,
}
fn touch(t: i32, notes: &[(i32, i32)]) -> Touch {
    let mut note = Touch::default();
    for &(at, finger) in notes {
        let dt = (t - at + PERIOD as i32 / 2).rem_euclid(PERIOD as i32) - PERIOD as i32 / 2;
        let accent = [0.83, 1., 0.71][finger as usize];
        let up = smooth((dt + 204) as f32 / 128.) * (1. - smooth((dt + 76) as f32 / 76.));
        let rebound = 0.19 * bump(dt as f32, 71., 54.);
        note.lift = note.lift.max(accent * (up + rebound));
        if (-24..181).contains(&dt) {
            note.light = smooth((dt + 24) as f32 / 29.) * (1. - smooth((dt - 5) as f32 / 176.));
            note.finger = finger;
        }
    }
    note
}

struct Arm {
    x: u32,
    y: u32,
    frames: Vec<Pixmap>,
    right: bool,
}
impl Arm {
    fn new(base: &Pixmap, other: &Pixmap, right: bool) -> Self {
        let s = base.width() as f32 / 627.;
        let (l, r) = if right { (389., 485.) } else { (239., 375.) };
        let x0 = (l * s) as u32;
        let y0 = (290. * s) as u32;
        let w = (r * s).ceil() as u32 - x0;
        let h = (404. * s).ceil() as u32 - y0;
        let rect = IntRect::from_xywh(x0 as i32, y0 as i32, w, h).unwrap();
        let mut frames = vec![base.clone_rect(rect).unwrap()];
        // Each arm has its own cuff hinge and finger trajectory. The back
        // row of keys appears under the fingertips as they curl upward.
        for j in 1..=LIFTS {
            let v = j as f32 / LIFTS as f32;
            let mut patch = frames[0].clone();
            for (idx, pixel) in patch
                .data_mut()
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                let i = x0 + idx as u32 % w;
                let k = y0 + idx as u32 / w;
                let x = (i as f32 + 0.5) / s;
                let y = (k as f32 + 0.5) / s;
                let (pivot, top, bottom, dir, raise) = if right {
                    (400., 305., 366., 1., 17.)
                } else {
                    (263., 300., 371., -1., 24.)
                };
                let edge = smooth((x - l).min(r - x) / 15.);
                let weight = smooth((y - top) / 40.) * edge;
                let reach = if right {
                    smooth((483. - x) / 38.)
                } else {
                    smooth((x - pivot) / 58.)
                };
                let dy = v * raise * weight * (0.31 + 0.69 * reach);
                let dx = v * (4.3 * dir - 3. * (x - pivot) * 0.024) * weight;
                let column = if right {
                    (x - 441.).abs()
                } else {
                    (x - 337.).abs()
                };
                let fingers = 1. - smooth((column - 24.) / 12.);
                let hinge = smooth((y - 335.) / 24.) * fingers;
                let ty = y + dy + (v * std::f32::consts::PI).sin() * hinge * 3.4;
                let wrist = sample(base, (x - dx) * s - 0.5, ty * s - 0.5);
                let key = sample(base, (x + 4.) * s - 0.5, (y + 14.) * s - 0.5);
                let lining = sample(
                    other,
                    if right {
                        (399. - (x - 418.) * 0.18) * s
                    } else {
                        (373. + (x - 333.) * 0.38) * s
                    },
                    (y + 5.) * s - 0.5,
                );
                let base_y = bottom - (x - pivot) * 0.026;
                let edge_y = if right {
                    375. - 0.023 * (x - 444.).powi(2)
                } else {
                    379. - 0.020 * (x - 339.).powi(2)
                };
                let bottom_line = base_y + (edge_y - base_y).max(-1.) * fingers;
                let border = smooth((ty - bottom_line + 2.) / 2.7);
                let back = smooth((y - base_y + 1.) / 2.);
                let blend = smooth((y - base_y - 5.) / 6.);
                let mask = (1. - blend) * smooth(weight * 3.);
                for c in 0..3 {
                    let orig = pixel[c] as f32;
                    let fill =
                        lining[c] * 0.79 * (1. - back) + ((key[c] - orig) * fingers + orig) * back;
                    let under = orig + (fill - orig) * smooth(v * 9.) * fingers;
                    let color = wrist[c] * (1. - border) + under * border;
                    pixel[c] = (orig + (color - orig) * mask)
                        .round()
                        .clamp(0., pixel[3] as f32) as u8;
                }
            }
            frames.push(patch)
        }
        Self {
            x: x0,
            y: y0,
            frames,
            right,
        }
    }

    fn apply(&self, body: &mut Pixmap, touch: Touch) {
        let patch = &self.frames[(touch.lift * LIFTS as f32).round() as usize];
        let n = body.width() as usize;
        let w = patch.width() as usize;
        let dest = body.data_mut();
        for (y, row) in patch.data().chunks_exact(4 * w).enumerate() {
            let i = ((self.y as usize + y) * n + self.x as usize) * 4;
            dest[i..i + 4 * w].copy_from_slice(row);
        }
        if touch.light < 0.002 {
            return;
        }
        let s = n as f32 / 627.;
        let (x, y) = if self.right {
            (421. + touch.finger as f32 * 20., 380.)
        } else {
            (313. + touch.finger as f32 * 22., 384.)
        };
        for iy in ((y - 10.) * s) as usize..((y + 10.) * s).ceil() as usize {
            for ix in ((x - 13.) * s) as usize..((x + 13.) * s).ceil() as usize {
                let a = ((ix as f32 + 0.5) / s - x) / 11.;
                let b = ((iy as f32 + 0.5) / s - y) / 7.;
                let i = 4 * (iy * n + ix);
                let px = &mut dest[i..i + 4];
                let key = smooth((px[2] as f32 - px[0] as f32 + 8.) / 34.);
                let f =
                    smooth((1. - a.abs()) * 4.) * smooth((1. - b.abs()) * 3.) * touch.light * key;
                if f == 0. {
                    continue;
                }
                let color = if b < -0.47 {
                    [88., 49., 170.]
                } else {
                    [255., 204., 253.]
                };
                for c in 0..3 {
                    px[c] = (px[c] as f32 + (color[c] - px[c] as f32) * f * 0.85)
                        .round()
                        .min(px[3] as f32) as u8
                }
            }
        }
    }
}

pub(super) struct Desk {
    legs: super::limbs::Legs,
    body: Pixmap,
    closed: Pixmap,
    wings: Wings,
    arms: [Arm; 2],
    board: super::limbs::Part,
}
impl Desk {
    pub(super) fn new(base: &Pixmap, closed: &Pixmap, other: &Pixmap) -> Self {
        let mut body = base.clone();
        let wings = Wings::desk(&mut body);
        let legs = super::limbs::Legs::new(&mut body);
        Self {
            legs,
            closed: closed.clone(),
            board: super::limbs::Part::cut(
                base,
                &[
                    (276, 389),
                    (297, 375),
                    (353, 380),
                    (379, 371),
                    (432, 370),
                    (458, 375),
                    (477, 368),
                    (510, 396),
                    (510, 413),
                    (293, 424),
                    (276, 409),
                ],
            ),
            arms: [Arm::new(&body, other, false), Arm::new(&body, other, true)],
            body,
            wings,
        }
    }

    pub(super) fn unfold(&self, out: &mut Pixmap, t: f32) {
        if t <= 0. {
            return;
        }
        let x = 0.91 * t;
        let y = 0.78 * t;
        let tr = Transform::from_row(x, 0., 0., y, 381. - 392. * x, 427. - 424. * y - 9. * t);
        self.board.draw(out, tr, 1.);
    }

    pub(super) fn draw(
        &self,
        out: &mut Pixmap,
        tr: Transform,
        sample: super::Sample,
        guide: Option<super::Guide>,
    ) -> super::Landmarks {
        let super::Sample {
            ms, clock, gaze, ..
        } = sample;
        let t = (ms % PERIOD) as i32;
        let glance = smooth((t - 5400) as f32 / 345.) * (1. - smooth((t - 5910) as f32 / 386.));
        let check = smooth((t - 3030) as f32 / 170.) * (1. - smooth((t - 3290) as f32 / 240.));
        let blink = [
            (1730, 1.),
            (3380, 0.74),
            (5490, 0.96),
            (6980, 0.93),
            (7250, 0.62),
        ]
        .into_iter()
        .map(|(at, amount)| {
            let dt = (t - at) as f32;
            amount * smooth((dt + 96.) / 82.) * (1. - smooth((dt - 21.) / 128.))
        })
        .fold(0f32, f32::max);
        let look = [
            gaze[0] * (0.49 + 0.45 * glance)
                + 0.20 * (t as f32 * (8. * std::f32::consts::TAU / PERIOD as f32)).sin()
                - 0.33 * check,
            0.43 + 0.15 * gaze[1] - 1.37 * glance - 0.6 * check,
        ];
        let mut body = self.body.clone();
        self.arms[0].apply(&mut body, touch(t, LEFT));
        self.arms[1].apply(&mut body, touch(t, RIGHT));
        self.legs
            .draw(&mut body, Pose::Type, t as f32 * 0.001, clock);
        self.eyes(
            &mut body,
            look,
            blink.max(guide.map_or(0., super::Guide::blink)),
            glance,
        );
        self.wings
            .draw(out, tr, clock, 0.25 + 0.56 * glance + 0.19 * check);
        rig::draw(out, &body, tr, sample, look, guide)
    }

    fn eyes(&self, body: &mut Pixmap, look: [f32; 2], blink: f32, glance: f32) {
        let n = body.width() as usize;
        let s = n as f32 / 627.;
        let pixels = body.data_mut().as_chunks_mut::<4>().0;
        for (cx, cy, dir) in [(335., 242., -1.), (415., 230., 1.)] {
            for j in ((cy - 39.) * s) as usize..((cy + 29.) * s).ceil() as usize {
                for i in ((cx - 49.) * s) as usize..((cx + 49.) * s).ceil() as usize {
                    let u = ((i as f32 + 0.5) / s - cx) * dir;
                    let v = (j as f32 + 0.5) / s - cy;
                    let upper = if dir < 0. {
                        -17. - 0.04 * u + 0.003 * u * u
                    } else {
                        -15. - 0.44 * u + 0.002 * u * u
                    };
                    let bottom = if dir < 0. {
                        17. + 0.025 * u - 0.012 * u * u
                    } else {
                        16. - 0.37 * u - 0.011 * u * u
                    };
                    let across = smooth((u + 25.) / 6.) * (1. - smooth((u - 30.) / 12.));
                    if across == 0. || v < upper - 11. || v > bottom + 7. {
                        continue;
                    }
                    let lid = if dir < 0. {
                        2. - 0.028 * u + 0.007 * u * u
                    } else {
                        2. - 0.32 * u + 0.006 * u * u
                    };
                    let drop = (lid - upper) * blink - 2. * glance * (1. - blink);
                    let rise = (bottom - lid) * blink;
                    let iris = smooth((v - upper - 3.) / 5.)
                        * smooth((bottom - v) / 6.)
                        * smooth((22. - u.abs()) / 9.)
                        * (1. - blink);
                    let part = smooth((v - upper + 10.) / 6.) * smooth((bottom + 7. - v) / 8.);
                    let fall = upper + drop;
                    let offset = drop
                        * smooth((v - upper + 11.) / (11. + drop))
                        * (1. - smooth((v - fall - 1.) / 6.));
                    let color = sample(
                        &self.body,
                        i as f32 - s * look[0] * iris * 4.0,
                        j as f32 - s * (offset + look[1] * iris * 2.8),
                    );
                    let dst = &mut pixels[j * n + i];
                    let orig_lash = if dir < 0. { (317., 216.) } else { (396., 194.) };
                    let reveal = smooth(blink * 1.8);
                    let sleeve =
                        smooth((fall + 5. - v) / 3.8).max(smooth((v - bottom + rise + 2.) / 3.));
                    let pt_y = if dir < 0. { v + 0.28 * u } else { v - 0.05 * u };
                    let shutter = sample(
                        &self.closed,
                        (orig_lash.0 + u * dir * 0.97) * s - 0.5,
                        (orig_lash.1
                            + pt_y
                            + (lid - fall) * smooth((v - upper + 10.) / (11. + drop)))
                            * s
                            - 0.5,
                    );
                    for c in 0..3 {
                        let paint = color[c] + (shutter[c] - color[c]) * reveal * sleeve;
                        let orig = dst[c] as f32;
                        dst[c] = (orig + across * part * (paint - orig))
                            .round()
                            .clamp(0., dst[3] as f32) as u8;
                    }
                }
            }
        }
    }
}
