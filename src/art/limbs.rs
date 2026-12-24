//! Articulated pieces cut from the built-in drawings. Coordinates are in the
//! 627-unit atlas. Custom skins never go through these masks.
use super::{bump, smooth, Pose};
use tiny_skia::*;

type Point = (i32, i32);

pub(super) struct Part {
    image: Pixmap,
    origin: (f32, f32),
}
impl Part {
    pub(super) fn cut(source: &Pixmap, points: &[Point]) -> Self {
        let s = source.width() as f32 / 627.;
        let mut b = PathBuilder::new();
        b.move_to(points[0].0 as f32, points[0].1 as f32);
        for &(x, y) in &points[1..] {
            b.line_to(x as f32, y as f32);
        }
        b.close();
        let path = b
            .finish()
            .unwrap()
            .transform(Transform::from_scale(s, s))
            .unwrap();
        let bounds = path.bounds().round_out().unwrap();
        let mut mask = Mask::new(bounds.width(), bounds.height()).unwrap();
        mask.fill_path(
            &path,
            FillRule::Winding,
            true,
            Transform::from_translate(-bounds.x() as f32, -bounds.y() as f32),
        );
        let mut image = source.clone_rect(bounds).unwrap();
        image.apply_mask(&mask);
        Self {
            image,
            origin: (bounds.x() as f32, bounds.y() as f32),
        }
    }
    pub(super) fn draw(&self, out: &mut Pixmap, joint: Transform, opacity: f32) {
        let scale = out.width() as f32 / 627.;
        let mut tr = joint;
        tr.tx *= scale;
        tr.ty *= scale;
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            opacity,
            ..Default::default()
        };
        out.draw_pixmap(
            0,
            0,
            self.image.as_ref(),
            &paint,
            tr.pre_translate(self.origin.0, self.origin.1),
            None,
        );
    }
}

// Both sleeves pivot from the shoulders. Let the second fist catch up just
// after the first, then let the weight of the cuffs pull them home.
pub(super) struct Cheer {
    lap: Part,
    arms: [Part; 2],
}
impl Cheer {
    pub(super) fn new(tile: &Pixmap) -> Self {
        let lap = Part::cut(
            tile,
            &[
                (205, 430),
                (252, 404),
                (314, 363),
                (347, 327),
                (403, 339),
                (435, 341),
                (493, 402),
                (473, 427),
                (407, 418),
                (357, 414),
                (303, 457),
                (235, 448),
            ],
        );
        let left = Part::cut(
            tile,
            &[
                (213, 224),
                (215, 213),
                (221, 201),
                (231, 196),
                (244, 193),
                (257, 196),
                (262, 206),
                (261, 224),
                (276, 228),
                (289, 240),
                (307, 261),
                (319, 285),
                (325, 301),
                (318, 322),
                (305, 334),
                (284, 355),
                (260, 374),
                (250, 375),
                (239, 362),
                (228, 340),
                (223, 312),
                (224, 279),
                (231, 247),
                (217, 236),
            ],
        );
        let right = Part::cut(
            tile,
            &[
                (411, 303),
                (417, 273),
                (436, 245),
                (454, 220),
                (472, 208),
                (474, 196),
                (482, 185),
                (493, 180),
                (505, 184),
                (517, 197),
                (519, 209),
                (510, 222),
                (494, 231),
                (505, 263),
                (505, 305),
                (497, 331),
                (486, 344),
                (472, 342),
                (449, 331),
                (430, 322),
                (414, 321),
            ],
        );
        Self {
            lap,
            arms: [left, right],
        }
    }
    pub(super) fn draw(&self, dest: &mut Pixmap, time: f32) {
        let lap = smooth((time - 0.155) / 0.105) * smooth((1.31 - time) / 0.108);
        if lap <= 0. {
            return;
        }
        self.lap.draw(dest, Transform::from_translate(6., -3.), lap);
        for (i, arm) in self.arms.iter().enumerate() {
            let (x, side) = if i == 0 { (318., -1.) } else { (419., 1.) };
            let t = time - i as f32 * 0.044;
            let up = smooth((t - 0.172) / 0.29) * smooth((1.23 - t) / 0.36);
            let flick = bump(t, 0.46, 0.128) - 0.47 * bump(t, 0.66, 0.16);
            let fold = 1. - smooth((t - 0.142) / 0.183) * smooth((1.303 - t) / 0.225);
            let angle: f32 = side * (66. * (1. - up) + 52. * fold - 6. * flick);
            let (s, c) = angle.to_radians().sin_cos();
            let size = 0.78 + 0.22 * up;
            let a = c * size;
            let b = s * size;
            let tr = Transform::from_row(
                a,
                b,
                -b,
                a,
                x + 7. - side * (17. * (1. - up) + 35. * fold) - a * x + b * 302.,
                302. + 23. * (1. - up) - 16. * fold - b * x - a * 302.,
            );
            arm.draw(
                dest,
                tr,
                smooth((t - 0.143) / 0.063) * smooth((1.267 - t) / 0.061),
            );
        }
    }
}

// Bend in depth about a fixed knee. Distinct phases leave one foot trailing.
pub(super) struct Legs([Part; 2]);
impl Legs {
    pub(super) fn new(body: &mut Pixmap) -> Self {
        let left = Part::cut(
            body,
            &[
                (337, 469),
                (387, 469),
                (383, 512),
                (383, 532),
                (379, 560),
                (382, 606),
                (319, 606),
                (320, 520),
                (326, 510),
                (332, 510),
            ],
        );
        let right = Part::cut(
            body,
            &[
                (387, 469),
                (435, 469),
                (435, 510),
                (440, 513),
                (442, 542),
                (435, 607),
                (382, 607),
                (379, 560),
                (383, 532),
                (383, 512),
            ],
        );
        // Continue the pleated lining underneath the moving legs. Keep the
        // overlap above the cut so the rotating calf stays attached.
        let n = body.width() as usize;
        let scale = 627. / n as f32;
        for (row, line) in body.data_mut().chunks_exact_mut(n * 4).enumerate() {
            let y = (row as f32 + 0.5) * scale;
            if y < 483. {
                continue;
            }
            for (i, pix) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let x = (i as f32 + 0.5) * scale;
                let (l, r) = if y < 509. { (333., 434.) } else { (323., 439.) };
                if x < l || x > r {
                    continue;
                }
                let fold = 0.5 + 0.5 * ((x - 382.) * 0.19 + (y - 530.) * 0.033).sin();
                let hem = 546. + 4. * ((x - 320.) * 0.127).cos();
                let a = ((hem - y) / scale + 0.5).clamp(0., 1.);
                let light = (0.55 + 0.45 * smooth((y - 486.) / 49.)) * (0.66 + fold * 0.44);
                for (channel, value) in
                    pix.iter_mut()
                        .zip([38. * light, 30. * light, 79. * light, 255.])
                {
                    *channel = (value * a) as u8;
                }
            }
        }
        Self([left, right])
    }

    pub(super) fn draw(&self, out: &mut Pixmap, pose: Pose, t: f32, clock: f32) {
        let rest = 0.06 + 0.15 * bump(clock.rem_euclid(9.8), 5.4, 1.65);
        let (beat, kick, impulse) = match pose {
            Pose::Sway => (t * 5.7, smooth(t / 0.45) * smooth((2.5 - t) / 0.54), 0.),
            Pose::Groom => (t * 4.9, 0.35 * bump(t, 1.56, 1.25), 0.),
            Pose::TailTap => (
                t * 6.4,
                0.57 * bump(t, 2.45, 0.91),
                0.32 * bump(t, 1.46, 0.26),
            ),
            Pose::Listen => (t * 5.2, 0.27 * bump(t, 2.21, 0.7), 0.),
            Pose::Wave => (t * 5.35, 0.53 * bump(t, 1.11, 1.), 0.),
            Pose::Type => (
                clock * 2.63,
                0.18 * bump(t.rem_euclid(8.64), 5.95, 0.68),
                0.,
            ),
            Pose::Cheer => (t * 6.3, 0.67 * bump(t, 0.59, 0.43), bump(t, 0.94, 0.19)),
            Pose::Pet => (clock * 3.2, 0., bump(t, 0.33, 0.27)),
            Pose::Land => (clock * 3.2, 0., bump(t, 0.145, 0.145)),
            _ => (clock * 3.2, 0., 0.),
        };
        let power = rest + (1. - rest) * kick;

        for (i, leg) in self.0.iter().enumerate() {
            let side = if i == 0 { -1. } else { 1. };
            // Blend displacements so the feet never jump to a new clock phase.
            let swing = |offset: f32| {
                let z = offset - i as f32 * 0.87;
                rest * (1. - kick) * (clock * 3.2 + z).sin() + kick * (beat + z).sin()
            };
            let reach = 0.5 * (power + swing(0.7) * side);
            let angle = 0.168 * swing(0.) - side * (power * 0.106 + impulse * 0.104);
            let lift = 1. - 0.26 * reach - 0.055 * impulse;
            let (x, y) = (385. + side * 25., 472.);
            let (s, c) = angle.sin_cos();
            let tr = Transform::from_row(
                c,
                s,
                -s * lift,
                c * lift,
                x - c * x + s * lift * y,
                y - s * x - c * lift * y,
            );
            leg.draw(out, tr, 1.);
        }
    }
}

pub(super) struct Wave {
    lap: Part,
    folded: Part,
    sleeve: Part,
    palm: Part,
    fist: Part,
    right_lap: Part,
}
impl Wave {
    pub(super) fn new(frames: &[Pixmap]) -> Self {
        let lap = Part::cut(
            &frames[14],
            &[
                (204, 449),
                (234, 397),
                (294, 362),
                (323, 326),
                (351, 333),
                (375, 357),
                (407, 362),
                (410, 401),
                (353, 409),
                (302, 443),
                (235, 458),
            ],
        );
        let sleeve = Part::cut(
            &frames[13],
            &[
                (232, 224),
                (256, 210),
                (267, 230),
                (277, 235),
                (295, 249),
                (306, 263),
                (325, 285),
                (338, 303),
                (335, 326),
                (322, 332),
                (314, 327),
                (297, 331),
                (270, 350),
                (246, 371),
                (224, 381),
                (207, 376),
                (198, 359),
                (197, 343),
                (204, 317),
                (217, 294),
                (237, 261),
                (242, 248),
            ],
        );
        let palm = Part::cut(
            &frames[13],
            &[
                (238, 246),
                (233, 232),
                (226, 228),
                (205, 217),
                (205, 211),
                (211, 209),
                (227, 216),
                (207, 198),
                (208, 192),
                (213, 191),
                (232, 207),
                (217, 185),
                (219, 179),
                (225, 178),
                (243, 201),
                (233, 183),
                (235, 177),
                (241, 176),
                (256, 201),
                (257, 192),
                (262, 188),
                (267, 192),
                (268, 212),
                (264, 229),
                (270, 241),
                (255, 253),
            ],
        );
        let folded = Part::cut(
            &frames[12],
            &[
                (301, 317),
                (324, 327),
                (340, 358),
                (334, 388),
                (308, 426),
                (266, 445),
                (239, 441),
                (258, 409),
                (263, 376),
                (281, 331),
            ],
        );
        Self {
            lap,
            sleeve,
            palm,
            folded,
            fist: Part::cut(
                &frames[4],
                &[
                    (214, 227),
                    (214, 214),
                    (220, 202),
                    (234, 195),
                    (244, 193),
                    (257, 197),
                    (261, 205),
                    (261, 222),
                    (269, 235),
                    (258, 256),
                    (237, 243),
                    (221, 238),
                ],
            ),
            right_lap: Part::cut(
                &frames[4],
                &[
                    (399, 356),
                    (405, 328),
                    (426, 325),
                    (459, 338),
                    (481, 375),
                    (504, 416),
                    (459, 402),
                    (414, 383),
                    (393, 382),
                ],
            ),
        }
    }
    pub(super) fn groom(&self, face: &mut Pixmap, act: super::play::Acting) {
        let f = act.reach;
        if f <= 0. {
            return;
        }
        let rub = act.wrist;
        let x = 365. - 42. * f - 11. * rub - 25. * (f * std::f32::consts::PI).sin();
        let y = 372. - 94. * f - 35. * rub;
        let alpha = smooth((f - 0.035) / 0.045);
        let cuff = Transform::from_translate(x - 303., y - 321.).pre_concat(
            Transform::from_rotate_at(-23. + 13. * f + 9. * rub, 303., 327.),
        );
        let fist = Transform::from_translate(x - 249., y - 239.).pre_concat(
            Transform::from_rotate_at(54. - 25. * f - 13. * rub, 249., 239.),
        );
        self.lap.draw(face, Transform::identity(), alpha);
        self.folded.draw(face, cuff, alpha);
        self.fist.draw(face, fist, alpha);
    }
    pub(super) fn tap_tail(&self, face: &mut Pixmap, act: super::play::Acting) {
        let f = act.reach;
        if f <= 0. {
            return;
        }
        let tap = act.wrist;
        let x = 424. + 57. * f + 20. * tap;
        let y = 366. - 69. * f + 39. * tap;
        let alpha = smooth((f - 0.035) / 0.045);
        let mirror = |origin: (f32, f32), angle: f32, scale: f32| {
            let (s, c) = angle.to_radians().sin_cos();
            let (a, b) = (-scale * c, -scale * s);
            Transform::from_row(
                a,
                b,
                b,
                -a,
                x - a * origin.0 - b * origin.1,
                y - b * origin.0 + a * origin.1,
            )
        };
        self.right_lap
            .draw(face, Transform::from_translate(4., -3.), alpha);
        self.folded.draw(
            face,
            mirror((302., 320.), 21. + 41. * f + 16. * tap, 0.93),
            alpha,
        );
        self.palm.draw(
            face,
            mirror((251., 232.), 107. - 54. * f + 36. * tap, 0.89),
            alpha,
        );
    }
    pub(super) fn peek(&self, face: &mut Pixmap, t: f32) {
        let rise = smooth((t - 0.11) / 0.5) * smooth((2.08 - t) / 0.53);
        if rise <= 0. {
            return;
        }
        let reach = rise - 0.09 * bump(t, 1.33, 0.28);
        let (x, y) = (
            361. + 3. * reach - 7. * bump(t, 1.41, 0.4),
            372. - 108. * reach,
        );
        let show = smooth((rise - 0.045) / 0.055);
        let wrist = Transform::from_translate(x - 251., y - 232.).pre_concat(
            Transform::from_rotate_at(39. + 21. * rise + 8. * bump(t, 1.4, 0.35), 251., 232.),
        );
        let cuff = Transform::from_translate(x - 303., y - 327. + 10.)
            .pre_concat(Transform::from_rotate_at(12. + 6. * rise, 303., 327.));
        self.lap.draw(face, Transform::identity(), show);
        self.folded.draw(face, cuff, show);
        self.palm.draw(face, wrist, show);
    }
    pub(super) fn draw(&self, face: &mut Pixmap, t: f32) {
        let up = smooth((t - 0.10) / 0.41) * smooth((2.12 - t) / 0.42);
        if up == 0. {
            return;
        }
        let beat = (t - 0.48) * 11.6;
        let energy = smooth((t - 0.35) / 0.22) * smooth((1.85 - t) / 0.35);
        let x = 251. + 109. * (1. - up).powi(3) - 26. * (up * std::f32::consts::PI).sin()
            + energy * 7. * beat.sin();
        let y = 232. + 144. * (1. - up) - energy * 6. * beat.sin();
        // Direct the sleeve from shoulder to wrist. Its hem hangs down even
        // while the elbow is bent and the palm is travelling up from the lap.
        let a = (325. - x) / 74.;
        let b = (306. - y) / 74.;
        let c = 1.08 - 0.55 * (1. - up);
        let d = 0.92 + 0.11 * (1. - up);
        let (xx, xy, yx, yy) = ((a + c) * 0.5, (a - c) * 0.5, (b - d) * 0.5, (b + d) * 0.5);
        let sleeve = Transform::from_row(
            xx,
            yx,
            xy,
            yy,
            x - xx * 251. - xy * 232.,
            y - yx * 251. - yy * 232.,
        );
        let roll = energy * (23. * (beat - 0.62).sin() + 4. * (beat * 2.).sin()) + (1. - up) * 68.;
        let wrist = Transform::from_translate(x - 251., y - 232.)
            .pre_concat(Transform::from_rotate_at(roll, 251., 232.));
        let open = smooth((up - 0.045) / 0.055);
        self.lap.draw(face, Transform::identity(), open);
        let extend = smooth((up - 0.25) / 0.22);
        self.folded.draw(
            face,
            Transform::from_translate((x - 293.) * 0.66, (y - 335.) * 0.42),
            open * (1. - extend),
        );
        self.sleeve.draw(face, sleeve, extend);
        self.palm.draw(face, wrist, open);
    }
}
