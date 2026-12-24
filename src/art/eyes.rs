use tiny_skia::{IntRect, Pixmap};

// All landmarks are in the original 627 px tile. The face tilts about 18°.
const COS: f32 = 0.9517;
const SIN: f32 = 0.307;
const ORIGINS: [(f32, f32); 2] = [(344., 217.), (422., 192.)];

// Height of the open and closed lash lines, sampled every 8 px along each eye.
const LASHES: [[[f32; 10]; 2]; 2] = [
    [
        [-2., -1., -9., -19., -22., -24., -24., -22., -18., -10.],
        [5., 6., 8., 4., 0., -1., -1., 0., 3., 8.],
    ],
    [
        [-8., -18., -23., -24., -23., -20., -16., -8., -4., -4.],
        [12., 8., 4., 3., 3., 5., 9., 13., 10., 9.],
    ],
];

struct Point {
    eye: usize,
    index: usize,
    x: f32,
    y: f32,
    u: f32,
    v: f32,
    top: f32,
    shut: f32,
    bottom: f32,
    feather: f32,
    pupil: f32,
}

pub(super) struct Eyes {
    open: Pixmap,
    blink: Pixmap,
    points: Vec<Point>,
    scale: f32,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

type Rgb = [f32; 3];

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

pub(super) fn sample(src: &Pixmap, x: f32, y: f32) -> Rgb {
    let stride = src.width() as usize;
    let x = x.clamp(0., src.width() as f32 - 2.);
    let y = y.clamp(0., src.height() as f32 - 2.);
    let i = y as usize * stride + x as usize;
    let row = |i: usize| {
        let rgb = &src.data()[i * 4..][..7];
        std::array::from_fn(|k| rgb[k] as f32 + (rgb[k + 4] as f32 - rgb[k] as f32) * x.fract())
    };
    mix(row(i), row(i + stride), y.fract())
}

impl Eyes {
    pub(super) fn new(open: &Pixmap, blink: &Pixmap) -> Self {
        let n = open.width();
        let scale = n as f32 / 627.;
        let left = (248. * scale) as u32;
        let above = (114. * scale) as u32;
        let width = (252. * scale).ceil() as u32;
        let height = (175. * scale).ceil() as u32;
        let rect = IntRect::from_xywh(left as i32, above as i32, width, height).unwrap();
        let mut points = Vec::new();
        for (eye, (cx, cy)) in ORIGINS.into_iter().enumerate() {
            for y in 0..height {
                for x in 0..width {
                    let dx = ((left + x) as f32 + 0.5) / scale - cx;
                    let dy = ((above + y) as f32 + 0.5) / scale - cy;
                    let u = COS * dx - SIN * dy;
                    let v = SIN * dx + COS * dy;
                    let z = (u + if eye == 0 { 48. } else { 24. }) / 8.;
                    if !(-0.5..9.5).contains(&z) || !(-40.0..28.).contains(&v) {
                        continue;
                    }
                    let i = (z as usize).min(8);
                    let line = |a: [f32; 10]| a[i] + (a[i + 1] - a[i]) * (z - i as f32);
                    let top = line(LASHES[eye][0]);
                    let shut = line(LASHES[eye][1]);
                    let bottom = (21. - u * u * 0.013).max(5.);
                    let feather = smooth((z + 0.5).min(9.5 - z))
                        * smooth((v - top + 16.) / 7.)
                        * smooth((28. - v) / 6.);
                    if feather <= 0. {
                        continue;
                    }
                    let pupil = smooth((23. - u.abs()) / 11.)
                        * smooth((v - top - 4.) / 10.)
                        * smooth((bottom - v) / 9.);
                    points.push(Point {
                        eye,
                        index: ((y + above) * n + x + left) as usize * 4,
                        x: x as f32,
                        y: y as f32,
                        u,
                        v,
                        top,
                        shut,
                        bottom,
                        feather,
                        pupil,
                    });
                }
            }
        }
        Self {
            open: open.clone_rect(rect).unwrap(),
            blink: blink.clone_rect(rect).unwrap(),
            points,
            scale,
        }
    }

    pub(super) fn apply(&self, face: &mut Pixmap, look: [f32; 2], blink: [f32; 2], time: f32) {
        let s = self.scale;
        let radius = look[0].hypot(look[1]).max(1.);
        let dx = look[0] * 5.3 / radius;
        let dy = look[1] * 3.5 / radius;
        let shimmer = (time * 2.4).sin();
        let data = face.data_mut();
        for p in &self.points {
            let t = blink[p.eye].clamp(0., 1.);
            let raise = t * (0.35 + t * 0.65);
            if t == 0. && p.pupil == 0. {
                continue;
            }
            let mut color = sample(&self.open, p.x - dx * p.pupil * s, p.y - dy * p.pupil * s);
            // The corneal reflection travels less than the iris beneath it.
            let du = p.u + 7. - dx * 0.45 + shimmer * 0.9;
            let dv = p.v + 4. - dy * 0.45;
            let gleam = smooth(1. - (du * du + dv * dv) / 9.) * (0.49 + 0.15 * shimmer);
            color = mix(color, [252., 235., 255.], gleam);
            if t > 0. {
                // Match the two lash arcs before blending. They slide over a full-size
                // iris, so the pupil disappears behind the lid without flattening.
                let lid = p.top + (p.shut - p.top) * t;
                let lower = p.bottom + (p.shut + 0.5 - p.bottom) * raise;
                let upper_mask = smooth((lid + 6. - p.v) / 3.);
                let lower_mask = smooth((p.v - lower + 2.) / 4.) * smooth(t * 4.);
                let mask = upper_mask.max(lower_mask);
                if mask > 0. {
                    // Pin fringe and cheeks outside the moving lids.
                    let weight = ((p.v - p.top + 13.) / (lid - p.top + 7.))
                        .min((26. - p.v) / (21. - lid))
                        .clamp(0., 1.);
                    let along = |src: &Pixmap, shift: f32, offset: f32| {
                        let shift = shift * weight;
                        sample(src, p.x + (SIN * shift + offset) * s, p.y + COS * shift * s)
                    };
                    let a = along(&self.open, p.top - lid, 0.);
                    let b = along(&self.blink, p.shut - lid, -26.);
                    let skin = mix(a, b, (t * (2. - t)).max(lower_mask));
                    color = mix(color, skin, mask);
                    let crease = smooth(1. - (p.v - lower).abs() / 2.3)
                        * (1. - upper_mask)
                        * smooth(t * 5.)
                        * smooth((28. - p.u.abs()) / 10.);
                    color = mix(color, [164., 82., 91.], crease * 0.36);
                }
            }
            let out = &mut data[p.index..][..4];
            for k in 0..3 {
                let old = out[k] as f32;
                out[k] = ((old + (color[k] - old) * p.feather).round() as u8).min(out[3]);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn blinking_preserves_silhouette_and_hides_gaze() {
    let mut frames = Vec::new();
    super::sheet(super::SHEETS[0], 192, &mut frames).unwrap();
    let base = &frames[0];
    let eyes = Eyes::new(base, &frames[1]);
    let render = |look, t, time| {
        let mut face = base.clone();
        eyes.apply(&mut face, look, [t, t], time);
        for (i, (a, b)) in base.pixels().iter().zip(face.pixels()).enumerate() {
            assert_eq!(a.alpha(), b.alpha());
            if !(87..147).contains(&(i % 192)) || !(45..80).contains(&(i / 192)) {
                assert_eq!(a, b);
            }
        }
        face
    };
    let left = render([-1., 0.], 0., 0.);
    let right = render([1., 0.], 0., 0.);
    let middle = render([1., 0.], 0.5, 0.);
    let shut = render([1., 0.], 1., 0.);
    assert!(left != right && right != middle && middle != shut);
    assert!(shut == render([-1., 1.], 1., 1.));
}
