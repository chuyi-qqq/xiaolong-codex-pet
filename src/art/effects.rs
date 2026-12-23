use super::{bump, smooth, Pose};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use tiny_skia::*;

fn ink(rgb: [u8; 3], opacity: f32, mode: BlendMode) -> Paint<'static> {
    let mut brush = Paint {
        blend_mode: mode,
        ..Default::default()
    };
    brush.set_color_rgba8(rgb[0], rgb[1], rgb[2], (opacity * 255.) as u8);
    brush
}

fn bead(buf: &mut Pixmap, x: f32, y: f32, r: f32, color: [u8; 3], opacity: f32) {
    let n = buf.width() as f32;
    if let Some(disc) = PathBuilder::from_circle(x * n, y * n, r * n) {
        buf.fill_path(
            &disc,
            &ink(color, opacity, BlendMode::SourceAtop),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn heart(buf: &mut Pixmap, x: f32, y: f32, r: f32, opacity: f32) {
    let n = buf.width() as f32;
    let mut p = PathBuilder::new();
    p.move_to(0., 1.);
    p.cubic_to(-1.78, -0.21, -0.67, -1.42, 0., -0.62);
    p.cubic_to(0.67, -1.42, 1.78, -0.21, 0., 1.);
    p.close();
    let path = p.finish().unwrap();
    for (k, rgb) in [(1., [255, 241, 225]), (0.79, [255, 117, 168])] {
        let s = n * r * k;
        buf.fill_path(
            &path,
            &ink(rgb, opacity, BlendMode::SourceAtop),
            FillRule::Winding,
            Transform::from_row(s, 0., 0., s, n * x, n * y),
            None,
        );
    }
    bead(buf, x - 0.30 * r, y - 0.37 * r, r * 0.11, [255; 3], opacity);
}

fn throw_point(u: f32) -> (f32, f32) {
    // A single ballistic arc. The catch is slightly below the launch.
    let v = 1. - u;
    (
        0.355 * v * v + 0.013 * u * v + 0.582 * u * u,
        0.414 * v * v - 0.28 * u * v + 0.482 * u * u,
    )
}

fn tossed_star(buf: &mut Pixmap, ms: u64) {
    let u = (ms as f32 - 700.) / 1110.;
    let (x, y) = throw_point(u);
    let n = buf.width() as f32;
    let r = n * (0.029 + 0.006 * (PI * u).sin());
    for i in 1..=4 {
        let f = i as f32;
        let (a, b) = throw_point((u - 0.027 * f).max(0.));
        bead(
            buf,
            a,
            b,
            0.008 - f * 0.001,
            [255, 230, 149],
            0.83 - f * 0.17,
        );
    }
    for (scale, color) in [
        (1., [181, 93, 44]),
        (0.86, [255, 196, 61]),
        (0.62, [255, 247, 187]),
    ] {
        let mut p = PathBuilder::new();
        for i in 0..10 {
            let angle = (i as f32 / 10. + smooth(u)) * TAU - FRAC_PI_2;
            let len = r * scale * if i % 2 == 0 { 1. } else { 0.54 };
            let (xx, yy) = (x * n + len * angle.cos(), y * n + len * angle.sin());
            if i == 0 {
                p.move_to(xx, yy)
            } else {
                p.line_to(xx, yy)
            }
        }
        p.close();
        buf.fill_path(
            &p.finish().unwrap(),
            &ink(color, 1., BlendMode::SourceOver),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

pub(super) fn draw(buf: &mut Pixmap, pose: Pose, ms: u64, index: usize, builtin: bool) {
    let t = (ms % 120_000) as f32 / 1000.;
    match pose {
        Pose::Pet => {
            for (delay, x0, vx) in [
                (0.03, 0.45, -0.058),
                (0.235, 0.59, 0.071),
                (0.41, 0.524, -0.022),
            ] {
                let u = (t - delay) / 0.68;
                if (0.0..1.).contains(&u) {
                    let life = (u * PI).sin();
                    heart(
                        buf,
                        x0 + vx * u,
                        0.364 - 0.224 * u,
                        0.012 + 0.023 * life,
                        life,
                    );
                }
            }
        }
        Pose::Cheer => {
            for i in 0..5 {
                let u = ((t - 0.18 - 0.056 * i as f32) / 0.76).clamp(0., 1.);
                let f = (u * PI).sin().max(0.);
                if f > 0.01 {
                    let x = 0.5 + (i as f32 - 2.) * (0.06 + u * 0.092);
                    let y = 0.45 - 0.98 * u + 0.74 * u * u;
                    bead(buf, x, y, 0.033 * f, [255, 196, 217], 0.45 * f);
                    bead(buf, x, y, 0.014 * f, [255, 245, 186], f)
                }
            }
        }
        Pose::Think => {
            // A succession of three light beads follows the left wing.
            for i in 0..3 {
                let u = i as f32;
                let p = bump(t % 2.6, 0.42 + 0.32 * u, 0.51);
                let x = 0.213 + u * 0.044;
                let y = 0.518 - u * 0.022 - p * 0.011;
                bead(buf, x, y, 0.013 + p * 0.003, [82, 58, 147], 0.42 + p * 0.33);
                bead(
                    buf,
                    x,
                    y,
                    0.006 + p * 0.004,
                    [255, 243, 194],
                    0.45 + p * 0.54,
                );
            }
        }
        Pose::Type if !builtin && index != 9 => {
            let left = if index == 8 { 0.55 } else { 0.674 };
            let pulse = 0.5 + 0.5 * (t * 19.).sin();
            let x = left + 0.012 * (t * 4.).sin();
            bead(buf, x, 0.64, 0.041, [179, 188, 255], 0.19 + pulse * 0.23);
            bead(buf, x, 0.64, 0.011, [252, 250, 255], 0.58 + pulse * 0.40);
        }
        Pose::Heart if index == 27 => {
            for offset in [0., 0.42] {
                let u = ((t - 0.57 - offset) / 0.76).clamp(0., 1.);
                if u > 0. && u < 1. {
                    heart(
                        buf,
                        0.427 - u * 0.058 - offset * 0.07,
                        0.48 - 0.19 * u,
                        0.024 + 0.019 * u,
                        (u * PI).sin(),
                    );
                }
            }
        }
        Pose::Toss if index == 25 && builtin => tossed_star(buf, ms),
        Pose::Toss if index == 26 => {
            let alpha = bump(t, 1.98, 0.17);
            for radius in [0.065, 0.048, 0.032, 0.021] {
                bead(buf, 0.586, 0.485, radius, [255, 222, 116], 0.077 * alpha);
            }
            let reach = 0.035 + 0.053 * smooth((t - 1.81) / 0.34);
            for direction in [-1., 1.] {
                bead(
                    buf,
                    0.586 + direction * reach,
                    0.485 - 0.46 * reach,
                    0.007,
                    [255, 245, 187],
                    0.93 * alpha,
                );
            }
        }
        Pose::Peek if index == 12 => {
            let blush = bump(t, 1.17, 0.39);
            for (x, y) in [(0.50, 0.427), (0.700, 0.374)] {
                bead(buf, x, y, 0.029, [255, 119, 141], 0.45 * blush);
            }
        }
        _ => {}
    }
}
