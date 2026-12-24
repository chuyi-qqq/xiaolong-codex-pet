//! Draw in a 1000-unit square so the gaze and the moving target share a path.
use super::{smooth, Pose};
use std::f32::consts::TAU;
use tiny_skia::*;

type Point = [f32; 2];
const HEART: [Point; 9] = [
    [177., 277.],
    [77., 192.],
    [65., 125.],
    [115., 94.],
    [173., 132.],
    [226., 87.],
    [280., 113.],
    [273., 178.],
    [177., 277.],
];
const PEARLS: [(f32, f32, f32); 4] = [
    (0.28, 2.42, 63.),
    (0.82, 2.42, 32.),
    (1.21, 2.6, 47.),
    (1.78, 2.23, 23.),
];

fn path_at(t: f32) -> (usize, Point) {
    let steps = (HEART.len() - 1) as f32;
    let f = ((t - 0.51) / 2.94).clamp(0., 1.) * steps;
    let i = (f as usize).min(HEART.len() - 2);
    (
        i,
        std::array::from_fn(|k| HEART[i][k] + (HEART[i + 1][k] - HEART[i][k]) * (f - i as f32)),
    )
}

fn rise(t: f32, i: usize) -> Point {
    let (start, duration, _) = PEARLS[i];
    let u = ((t - start) / duration).clamp(0., 1.);
    let phase = i as f32 * 1.9;
    [
        789. + 56. * (u * 5.3 + phase).sin() + 39. * u,
        480. - 345. * u + 18. * (phase + 6. * u).sin(),
    ]
}

pub(super) fn glance(pose: Pose, t: f32, look: Point) -> Point {
    let ([x, y], opacity) = if pose == Pose::Bubbles {
        (
            rise(t - 0.08, 0),
            smooth((t - 0.2) / 0.58) * smooth((4.23 - t) / 0.87),
        )
    } else {
        (
            path_at(t - 0.09).1,
            smooth(t / 0.75) * smooth((4.91 - t) / 0.89),
        )
    };
    let aim = [
        ((x - 564.) / 412.).clamp(-1., 1.),
        ((y - 333.) / 227.).clamp(-1., 1.),
    ];
    std::array::from_fn(|i| look[i] + (aim[i] - look[i]) * opacity)
}

fn paint(rgb: u32, alpha: f32) -> Paint<'static> {
    let mut ink = Paint::default();
    ink.set_color_rgba8(
        (rgb >> 16) as u8,
        (rgb >> 8) as u8,
        rgb as u8,
        (alpha * 255.) as u8,
    );
    ink
}

struct Sky<'a> {
    buf: &'a mut Pixmap,
    scale: Transform,
}
impl Sky<'_> {
    fn disk(&mut self, [x, y]: Point, r: f32, color: u32, alpha: f32) {
        if let Some(path) = PathBuilder::from_circle(x, y, r) {
            self.buf.fill_path(
                &path,
                &paint(color, alpha),
                FillRule::Winding,
                self.scale,
                None,
            );
        }
    }
    fn trace(&mut self, path: &Path, width: f32, color: u32, alpha: f32) {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        self.buf
            .stroke_path(path, &paint(color, alpha), &stroke, self.scale, None);
    }
    fn star(&mut self, [x, y]: Point, r: f32, a: f32) {
        let mut b = PathBuilder::new();
        b.move_to(x, y - r);
        b.quad_to(x, y, x + r * 0.82, y);
        b.quad_to(x, y, x, y + r);
        b.quad_to(x, y, x - r * 0.82, y);
        b.quad_to(x, y, x, y - r);
        b.close();
        let path = b.finish().unwrap();
        self.trace(&path, 5., 0xd46a9e, a);
        self.buf.fill_path(
            &path,
            &paint(0xffdd86, a),
            FillRule::Winding,
            self.scale,
            None,
        );
        self.disk([x, y], r * 0.23, 0xfffcee, a);
    }
    fn bubbles(&mut self, t: f32) {
        for (i, (start, duration, radius)) in PEARLS.into_iter().enumerate() {
            let age = t - start;
            let burst = (age - duration) / 0.34;
            if age <= 0. || burst >= 1. {
                continue;
            }
            let [x, y] = rise(t, i);
            if burst >= 0. {
                let spread = radius * (0.77 + 0.66 * (1. - (1. - burst).powi(3)));
                for k in 0..7 {
                    let (s, c) = (0.14 + TAU * k as f32 / 7.).sin_cos();
                    let at = [x + spread * c, y + spread * s + 27. * burst * burst];
                    self.disk(
                        at,
                        7. - 4. * burst,
                        if k % 2 == 0 { 0xffb5d3 } else { 0xb3aeff },
                        1. - burst,
                    );
                }
                self.star([x, y], 18., 1. - burst);
                continue;
            }
            let a = smooth(age / 0.32);
            let r = radius * (0.34 + 0.66 * a) * (1. + 0.09 * smooth(1. + burst * 2.));
            self.disk([x, y], r, 0xdacbff, 0.23 * a);
            self.trace(
                &PathBuilder::from_circle(x, y, r).unwrap(),
                5.,
                0xb8aeff,
                0.9 * a,
            );
            for (from, to, color, weight) in
                [(3.45, 4.88, 0xfffffe, 0.10), (0.22, 1.86, 0xffb6dc, 0.14)]
            {
                let mut b = PathBuilder::new();
                for k in 0..=14 {
                    let theta: f32 = from + (to - from) * k as f32 / 14. + 0.21 * (t * 2.8).sin();
                    let (s, c) = theta.sin_cos();
                    let (u, v) = (x + 0.88 * r * c, y + 0.88 * r * s);
                    if k == 0 {
                        b.move_to(u, v)
                    } else {
                        b.line_to(u, v)
                    }
                }
                self.trace(&b.finish().unwrap(), r * weight, color, a);
            }
            self.disk([x - 0.34 * r, y - 0.44 * r], r * 0.13, 0xffffff, a);
            if i == 0 {
                self.star([x + r * 0.68, y - r * 0.65], 15. + 4. * (age * 6.).sin(), a);
            }
        }
    }
    fn stars(&mut self, t: f32) {
        let a = smooth((t - 0.22) / 0.29) * smooth((4.92 - t) / 0.84);
        if a <= 0. {
            return;
        }
        let (i, head) = path_at(t);
        let mut b = PathBuilder::new();
        b.move_to(HEART[0][0], HEART[0][1]);
        for &[x, y] in &HEART[1..=i] {
            b.line_to(x, y);
        }
        b.line_to(head[0], head[1]);
        if let Some(path) = b.finish() {
            self.trace(&path, 10., 0x9964ce, 0.43 * a);
            self.trace(&path, 4., 0xffdaef, a);
        }
        for (j, &p) in HEART[..=i].iter().enumerate() {
            let pulse = (t * 5. - j as f32 * 0.85).sin();
            self.disk(p, 20. + pulse * 4., 0xffc0df, 0.26 * a);
            self.star(p, 11. + pulse * 3., a);
        }
        self.star(head, 26., a);
        let flash = super::bump(t, 3.8, 0.45);
        if flash > 0. {
            self.disk([173., 183.], 50., 0xffb0e3, 0.28 * flash);
            self.star([173., 183.], 38. * flash, flash);
        }
    }
}
pub(super) fn draw(buf: &mut Pixmap, pose: Pose, t: f32) {
    let factor = buf.width() as f32 / 1000.;
    let mut sky = Sky {
        buf,
        scale: Transform::from_scale(factor, factor),
    };
    if pose == Pose::Bubbles {
        sky.bubbles(t)
    } else {
        sky.stars(t)
    }
}

#[test]
fn no_clipping_or_residue() {
    for (pose, end) in [(Pose::Constellation, 5100), (Pose::Bubbles, 4600)] {
        let mut layer = Pixmap::new(188, 188).unwrap();
        for ms in (0..=end).step_by(20) {
            let t = ms as f32 / 1000.;
            layer.fill(Color::TRANSPARENT);
            draw(&mut layer, pose, t);
            assert!(
                layer
                    .pixels()
                    .iter()
                    .enumerate()
                    .all(|(i, p)| p.alpha() == 0
                        || ((1..187).contains(&(i % 188)) && (1..187).contains(&(i / 188)))),
                "{pose:?} {ms}"
            );
            if ms == 0 || ms == end {
                assert!(layer.data().iter().all(|v| *v == 0));
                assert_eq!(glance(pose, t, [0.4, 0.2]), [0.4, 0.2]);
            }
        }
    }
}
