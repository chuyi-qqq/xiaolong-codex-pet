//! A falling blossom catches her eye. The little wing beat sends it back up.
use super::{bump, smooth};
use tiny_skia::*;

fn flight(t: f32) -> (f32, f32, f32) {
    let fall = smooth(t / 2.28);
    let wind = 1. - (1. - ((t - 2.61) / 1.9).clamp(0., 1.)).powi(2);
    let sway = (t * 4.4).sin() * (1. - fall);
    let x = 0.808 - 0.139 * fall + 0.106 * sway - 0.48 * wind;
    let y = 0.103 + 0.348 * fall + 0.021 * sway - 0.34 * wind + 0.062 * bump(t, 4.12, 0.53);
    let visible = smooth(t / 0.31) * smooth((4.56 - t) / 0.55);
    (x, y, visible)
}
pub(super) fn glance(t: f32, look: [f32; 2]) -> [f32; 2] {
    let (x, y, vis) = flight(t);
    let fix = vis * smooth((t - 0.14) / 0.32);
    let aim = [
        ((x - 0.57) * 4.4).clamp(-1., 1.),
        ((y - 0.358) * 5.2).clamp(-1., 1.),
    ];
    std::array::from_fn(|i| look[i] + (aim[i] - look[i]) * fix)
}

fn petal(out: &mut Pixmap, at: [f32; 2], scale: f32, angle: f32, alpha: f32) {
    if alpha < 0.01 {
        return;
    }
    let size = out.width() as f32;
    let height = size * scale;
    let width = height * (0.48 + 0.52 * (angle * 1.82).cos().abs());
    let (sn, cs) = angle.sin_cos();
    let tr = Transform::from_row(
        width * cs,
        width * sn,
        -height * sn,
        height * cs,
        at[0] * size,
        at[1] * size,
    );
    let mut b = PathBuilder::new();
    b.move_to(0., 0.96);
    b.cubic_to(-0.85, 0.19, -0.88, -1.22, -0.16, -1.);
    b.line_to(0., -0.78);
    b.line_to(0.22, -1.);
    b.cubic_to(1., -1.1, 0.66, 0.48, 0., 0.96);
    let path = b.finish().unwrap();
    let mut paint = Paint::default();
    paint.set_color_rgba8(158, 56, 115, (alpha * 219.) as u8);
    out.stroke_path(
        &path,
        &paint,
        &Stroke {
            width: 0.17,
            ..Default::default()
        },
        tr,
        None,
    );
    let opacity = (alpha * 255.) as u8;
    paint.shader = LinearGradient::new(
        Point::from_xy(-0.36, -0.8),
        Point::from_xy(0.3, 0.7),
        vec![
            GradientStop::new(0., Color::from_rgba8(255, 248, 241, opacity)),
            GradientStop::new(0.44, Color::from_rgba8(255, 178, 206, opacity)),
            GradientStop::new(1., Color::from_rgba8(226, 91, 159, opacity)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    out.fill_path(&path, &paint, FillRule::Winding, tr, None);
}
pub(super) fn draw(out: &mut Pixmap, t: f32) {
    let (x, y, visible) = flight(t);
    let lift = smooth((t - 2.58) / 1.61);
    petal(
        out,
        [x, y],
        0.025,
        0.39 + 0.84 * (t * 3.).sin() - lift * 5.1,
        visible,
    );
    for i in 0..5 {
        let k = i as f32;
        let u = ((t - 2.58 - 0.081 * k) / (1.21 + 0.116 * k)).clamp(0., 1.);
        let a = (1. - (1. - u).powi(2)) * (0.22 + 0.026 * k);
        let dir = if i % 2 == 0 { -1. } else { 1. };
        let p = [
            0.615 + dir * a,
            0.48 - (0.73 + 0.079 * k) * u + 0.82 * u * u,
        ];
        petal(
            out,
            p,
            0.013 + k * 0.002,
            k + dir * 5. * u,
            smooth(u * 5.) * smooth((1. - u) * 3.7),
        )
    }
}
#[test]
fn petals_stay_inside_and_return_control_to_cursor() {
    for i in 0..=144 {
        let t = i as f32 / 30.;
        let mut pix = Pixmap::new(168, 168).unwrap();
        draw(&mut pix, t);
        for (i, p) in pix.pixels().iter().enumerate() {
            if i % 168 == 0 || i % 168 == 167 || !(168..167 * 168).contains(&i) {
                assert_eq!(p.alpha(), 0);
            }
        }
        if i == 0 || i == 144 {
            assert_eq!(glance(t, [0.7, 0.3]), [0.7, 0.3]);
            assert!(pix.data().iter().all(|v| *v == 0));
        }
    }
}
