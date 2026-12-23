use super::smooth;
use tiny_skia::*;

// Every 400 ms: approach the flower, slip behind the horns, hover by the
// fingertips, then climb away. The two depth crossings are outside the hair.
const ROUTE: [[f32; 2]; 18] = [
    [0.134, 0.617],
    [0.120, 0.428],
    [0.220, 0.311],
    [0.278, 0.271],
    [0.166, 0.228],
    [0.231, 0.137],
    [0.425, 0.105],
    [0.680, 0.127],
    [0.849, 0.194],
    [0.883, 0.322],
    [0.846, 0.495],
    [0.761, 0.612],
    [0.649, 0.559],
    [0.620, 0.565],
    [0.630, 0.541],
    [0.824, 0.509],
    [0.892, 0.260],
    [0.834, 0.125],
];

fn flight(t: f32) -> [f32; 2] {
    let phase = t.clamp(0., 6.8) * 2.5;
    let i = (phase as usize).min(16);
    let u = phase - i as f32;
    let mut point = std::array::from_fn(|axis| {
        let a = ROUTE[i.saturating_sub(1)][axis];
        let b = ROUTE[i][axis];
        let c = ROUTE[i + 1][axis];
        let d = ROUTE[(i + 2).min(17)][axis];
        b + 0.5 * u * (c - a + u * (2. * a - 5. * b + 4. * c - d + u * (3. * (b - c) + d - a)))
    });
    point[1] += 0.007 * (13. * t).sin();
    point
}

fn ink([r, g, b]: [u8; 3], opacity: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(r, g, b, (255. * opacity) as u8);
    p
}

fn glimmer(out: &mut Pixmap, x: f32, y: f32, r: f32, opacity: f32) {
    let mut path = PathBuilder::new();
    path.move_to(0., -1.);
    for (a, b) in [(0.79, 0.), (0., 1.), (-0.79, 0.), (0., -1.)] {
        path.quad_to(0., 0., a, b);
    }
    let path = path.finish().unwrap();
    for (k, color) in [(1., [255, 171, 81]), (0.65, [255, 252, 205])] {
        let s = r * k;
        out.fill_path(
            &path,
            &ink(color, opacity),
            FillRule::Winding,
            Transform::from_row(s, 0., 0., s, x, y),
            None,
        );
    }
}

fn wings(out: &mut Pixmap, pose: Transform, flap: f32, bank: f32, opacity: f32) {
    let mut shape = PathBuilder::new();
    shape.move_to(0., 0.17);
    shape.cubic_to(-0.03, -0.37, 0.67, -0.9, 0.93, -0.82);
    shape.cubic_to(1.11, -0.75, 0.96, -0.17, 0.64, 0.02);
    shape.cubic_to(1.02, 0.29, 0.62, 0.75, 0.38, 0.58);
    shape.quad_to(0.23, 0.52, 0., 0.17);
    shape.close();
    let shape = shape.finish().unwrap();
    let mut petal = PathBuilder::new();
    petal.move_to(0.14, 0.);
    petal.cubic_to(0.31, -0.41, 0.88, -0.74, 0.81, -0.48);
    petal.quad_to(0.73, -0.21, 0.14, 0.);
    let petal = petal.finish().unwrap();
    let dot = PathBuilder::from_circle(0.51, 0.32, 0.132).unwrap();
    let body = PathBuilder::from_circle(0., 0., 1.).unwrap();
    let side = if bank < 0. { -1. } else { 1. };
    for s in [-side, side] {
        // Rotate each wing about the thorax, then project its depth through
        // a tilted camera. A bank foreshortens the near and far wings unequally.
        let (height, span) = (flap + s * bank).sin_cos();
        let wing = pose.pre_concat(Transform::from_row(
            s * span,
            -0.34 * height,
            0.,
            0.94,
            0.,
            0.,
        ));
        let fill = |buf: &mut Pixmap, p: &Path, color, a, xf| {
            buf.fill_path(p, &ink(color, opacity * a), FillRule::Winding, xf, None);
        };
        let mut shadow = ink([65, 24, 90], opacity * 0.21);
        shadow.blend_mode = BlendMode::SourceAtop;
        out.fill_path(
            &shape,
            &shadow,
            FillRule::Winding,
            wing.post_translate(0., out.height() as f32 * 0.013),
            None,
        );
        fill(out, &shape, [100, 45, 116], 1., wing);
        fill(out, &shape, [255, 211, 133], 1., wing.pre_scale(0.91, 0.90));
        fill(out, &shape, [235, 84, 158], 1., wing.pre_scale(0.81, 0.80));
        fill(out, &petal, [255, 213, 217], 1., wing);
        fill(out, &dot, [138, 84, 222], 1., wing);
        fill(out, &dot, [255, 237, 210], 1., wing.pre_scale(0.87, 0.85));
        let feeler = Transform::from_row(0.038, 0., s * 0.12, -0.18, s * 0.13, -0.37);
        fill(out, &body, [119, 54, 99], 1., pose.pre_concat(feeler));
    }
    for (w, h, color) in [(0.11, 0.41, [80, 40, 105]), (0.059, 0.31, [255, 204, 92])] {
        out.fill_path(
            &body,
            &ink(color, opacity),
            FillRule::Winding,
            pose.pre_scale(w, h),
            None,
        );
    }
}

pub(super) fn draw(out: &mut Pixmap, time: f32, behind: bool) -> Option<[f32; 2]> {
    if !(0. < time && time < 6.8) {
        return None;
    }
    let fade = smooth(time / 0.45) * smooth((6.8 - time) / 0.58);
    let n = out.width() as f32;
    let back = |t| (1.6..3.6).contains(&t);
    let [x, y] = flight(time);
    for i in 0..5 {
        let k = i as f32;
        let t = time - 0.082 * (k + 1.);
        if t <= 0. || back(t) != behind {
            continue;
        }
        let [a, b] = flight(t);
        let shimmer = 0.72 + 0.28 * (16. * time + k * 2.3).sin();
        glimmer(
            out,
            (a + 0.013 * (k * 2.4).cos()) * n,
            (b + 0.006 * k) * n,
            n * (0.017 - k * 0.0021) * shimmer,
            fade * (0.96 - k * 0.15),
        );
    }
    if back(time) == behind {
        let dx = (flight(time + 0.08)[0] - flight(time - 0.08)[0]) * 6.5;
        let (sn, cs) = (dx + 0.16 * (time * 5.).sin()).sin_cos();
        let depth = smooth((time - 1.12) / 1.1) * smooth((4.26 - time) / 1.17);
        let phase = time * 24. + 1.23 * (time * 3.36).sin();
        let size = (0.054 - 0.012 * depth) * n;
        let pose = Transform::from_row(cs * size, sn * size, -sn * size, cs * size, x * n, y * n);
        wings(out, pose, 0.56 + 0.61 * phase.sin(), dx * 0.29, fade);
        glimmer(
            out,
            x * n,
            y * n - 0.16 * size,
            size * (0.24 + 0.09 * (phase * 0.5).sin()),
            fade,
        );
    }
    behind.then(|| {
        [
            ((x - 0.58) * 2.9).clamp(-1., 1.) * fade,
            ((y - 0.366) * 3.8).clamp(-1., 1.) * fade,
        ]
    })
}
