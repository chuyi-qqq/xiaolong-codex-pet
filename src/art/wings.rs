//! The atlas only paints the visible side of each wing. Keep the ribbon, curls and
//! heart in front, and rebuild the concealed membrane before bending the wings.
use super::rig::{triangle, Vertex};
use tiny_skia::{Pixmap, Transform};

const CELL: f32 = 627.;
const COLS: usize = 12;
const ROWS: usize = 8;

#[rustfmt::skip]
const LEFT: &[(i16,i16)] = &[
    (73,361),(73,257),(150,257),(163,244),(176,244),
    (175,249),(171,258),(168,267),(166,279),(166,292),
    (169,291),(183,276),(197,293),(200,290),(200,266),
    (203,248),(207,244),(214,245),(217,251),(219,261),
    (221,274),(225,286),(234,296),(228,307),(216,320),
    (205,330),(195,333),(178,340),(167,347),(160,352),
    (153,352),(149,341),(141,341),(125,343),(113,349),(105,361)
];
#[rustfmt::skip]
const TYPE_LEFT: &[(i16,i16)] = &[
    (68,367),(68,253),(140,252),(162,238),(160,258),(157,269),
    (155,293),(160,289),(176,275),(183,286),(188,293),(189,268),
    (194,254),(201,249),(206,277),(224,296),(216,313),(202,326),
    (196,334),(173,342),(152,352),(144,355),(139,349),(116,345),(100,358)
];
const RIGHT: &[(i16, i16)] = &[
    (474, 291),
    (480, 275),
    (484, 245),
    (537, 242),
    (597, 269),
    (597, 344),
    (573, 344),
    (560, 339),
    (552, 344),
    (544, 348),
    (529, 346),
    (514, 335),
    (501, 325),
    (492, 313),
    (484, 302),
];

fn inside(x: f32, y: f32, outline: &[(i16, i16)]) -> bool {
    let mut covered = false;
    let (mut px, mut py) = outline[outline.len() - 1];
    for &(qx, qy) in outline {
        if (py as f32 > y) != (qy as f32 > y)
            && x < px as f32 + (y - py as f32) * (qx - px) as f32 / (qy - py) as f32
        {
            covered = !covered;
        }
        (px, py) = (qx, qy);
    }
    covered
}

pub(super) struct Wings {
    texture: Pixmap,
}

impl Wings {
    pub(super) fn new(body: &mut Pixmap) -> Self {
        Self::extract(body, false)
    }
    pub(super) fn desk(body: &mut Pixmap) -> Self {
        Self::extract(body, true)
    }
    fn extract(body: &mut Pixmap, typing: bool) -> Self {
        let n = body.width() as usize;
        let scale = n as f32 / CELL;
        let mut texture = Pixmap::new(body.width(), body.height()).unwrap();
        let tex = texture.data_mut().as_chunks_mut::<4>().0;
        let pixels = body.data_mut().as_chunks_mut::<4>().0;
        for y in (237. * scale) as usize..(364. * scale).ceil() as usize {
            let v = (y as f32 + 0.5) / scale;
            for (lo, hi, outline) in [(70., 243., LEFT), (454., 600., RIGHT)] {
                for x in (lo * scale) as usize..(hi * scale).ceil() as usize {
                    let u = (x as f32 + 0.5) / scale;
                    let i = y * n + x;
                    let bias = if typing {
                        if u < 300. {
                            7.
                        } else {
                            8.
                        }
                    } else {
                        0.
                    };
                    if if typing && u < 300. {
                        inside(u, v, TYPE_LEFT)
                    } else {
                        inside(u + bias, v - if typing { 2. } else { 0. }, outline)
                    } {
                        tex[i] = std::mem::take(&mut pixels[i]);
                    }
                    if (158.0..208.).contains(&(u + bias)) && (242.0..298.).contains(&v) {
                        // The opposite wing has an unobstructed silver leading edge.
                        let mx = (500. - bias + 0.88 * (200. - u - bias)) * scale;
                        let my = (v + 2. + 0.12 * (200. - u)) * scale;
                        let patch = pixels[my as usize * n + mx as usize];
                        let mix =
                            ((u + bias - 158.).min(208. - u - bias).min(298. - v) / 6.).min(1.);
                        for (to, from) in tex[i].iter_mut().zip(patch) {
                            *to = (*to as f32 * (1. - mix) + from as f32 * mix + 0.5) as u8;
                        }
                    }
                }
            }
        }
        if typing {
            // Keep a small overlap behind the floating ribbon on the upstroke.
            for y in (244. * scale) as usize..(309. * scale) as usize {
                for x in (162. * scale) as usize..(201. * scale) as usize {
                    let i = y * n + x;
                    if tex[i][3] < 125 {
                        let row = (y as f32 / scale).max(270.);
                        tex[i] = pixels[(row * scale) as usize * n + (530. * scale) as usize];
                        if tex[i][3] < 125 {
                            tex[i] = [155, 125, 212, 255]
                        }
                    }
                }
            }
        }
        // Extend the shoulder into the hair so a head turn never exposes the cut.
        for y in (286. * scale) as usize..(326. * scale) as usize {
            let row = &mut tex[y * n..(y + 1) * n];
            for &(x0, step) in &[(250., -1isize), (450., 1)] {
                let mut x = (x0 * scale) as isize;
                let stop = ((x0 + step as f32 * 65.) * scale) as isize;
                while x != stop && row[x as usize][3] < 180 {
                    x += step
                }
                if x == stop {
                    continue;
                }
                let color = row[x as usize];
                for _ in 0..(18. * scale).ceil() as usize {
                    x -= step;
                    row[x as usize] = color;
                }
            }
        }
        // Bicubic resampling may leave nonzero RGB at zero alpha.
        for p in tex {
            if p[3] == 0 {
                p.fill(0)
            }
        }
        Self { texture }
    }

    pub(super) fn draw(&self, out: &mut Pixmap, transform: Transform, time: f32, excitement: f32) {
        let n = out.width() as usize;
        debug_assert_eq!(out.width(), self.texture.width());
        let scale = n as f32 / CELL;
        let target = out.data_mut().as_chunks_mut::<4>().0;
        let mut texture = self.texture.clone();
        let src = texture.data_mut().as_chunks_mut::<4>().0;
        let energy = excitement.clamp(0., 1.);
        let burst = energy * energy * (3. - 2. * energy);
        for (side, anchor, span) in [(-1., 236., 153.), (1., 471., 116.)] {
            // Mix continuous clocks so changing excitement cannot reset the stroke.
            let phase = |lag: f32| {
                let offset = 0.055 * side - lag;
                (1. - burst) * (time * 2.42 + offset).sin()
                    + burst * (time * std::f32::consts::TAU + offset).sin()
            };
            let (x0, x1) = if side < 0. { (65., 262.) } else { (442., 605.) };
            let light = phase(0.7);
            for x in (x0 * scale) as usize..(x1 * scale).ceil() as usize {
                let r = ((x as f32 / scale - anchor) * side / span).clamp(0., 1.);
                let gloss = (1. - (r - 0.52 - 0.36 * light).abs() * 4.).max(0.).powi(2);
                let gain = 0.97 + (0.048 + 0.062 * burst) * light + (0.06 + 0.11 * burst) * gloss;
                for y in (235. * scale) as usize..(365. * scale).ceil() as usize {
                    let p = &mut src[y * n + x];
                    if p[3] != 0 {
                        let alpha = p[3];
                        for channel in &mut p[..3] {
                            *channel = ((*channel as f32 * gain + 0.5) as u8).min(alpha);
                        }
                    }
                }
            }
            // The wrist leads the tips. A bowed membrane trails the rigid spars
            // through the upstroke and folds back in depth on the downstroke.
            let row = |j: usize| -> [Vertex; COLS + 1] {
                let v = 233. + 134. * j as f32 / ROWS as f32;
                std::array::from_fn(|i| {
                    let u = x0 + (x1 - x0) * i as f32 / COLS as f32;
                    let reach = (u - anchor) * side;
                    let r = (reach / span).clamp(0., 1.);
                    let h = v - 301.;
                    let membrane = ((v - 260.) / 84.).clamp(0., 1.);
                    let lag = 0.58 * r + 0.23 * membrane;
                    let stroke = phase(lag);
                    let lift =
                        (0.04 + 0.22 * burst + (0.115 + 0.34 * burst) * stroke) * (0.5 + 0.5 * r);
                    let fold = 0.31 + 0.13 * burst - (0.19 + 0.29 * burst) * phase(lag + 0.58);
                    let (sl, cl) = lift.sin_cos();
                    let (sf, cf) = fold.sin_cos();
                    let bow = 4. * r * (1. - r) * membrane * (10. + 13. * phase(lag + 0.95));
                    let spread = reach * cl + h * sl;
                    let depth = bow * cf - spread * sf;
                    let perspective = 1024. / (1024. - depth);
                    let x = (anchor + side * (spread * cf + bow * sf) * perspective) * scale;
                    let y = (301. + (h * cl - reach * sl) * perspective) * scale;
                    Vertex {
                        x: transform.sx * x + transform.kx * y + transform.tx,
                        y: transform.ky * x + transform.sy * y + transform.ty,
                        u: u * scale - 0.5,
                        v: v * scale - 0.5,
                    }
                })
            };
            let mut top = row(0);
            for j in 1..=ROWS {
                let bottom = row(j);
                for i in 0..COLS {
                    triangle(target, src, n, [top[i], top[i + 1], bottom[i]]);
                    triangle(target, src, n, [top[i + 1], bottom[i + 1], bottom[i]]);
                }
                top = bottom;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::{FilterQuality, IntRect, PixmapPaint};

    #[test]
    fn wing_masks_keep_ribbon_hair_and_heart_and_match_the_full_stroke() {
        let tile = Pixmap::decode_png(include_bytes!("../../assets/moon.png"))
            .unwrap()
            .clone_rect(IntRect::from_xywh(0, 0, 627, 627).unwrap())
            .unwrap();
        for n in [208, 312] {
            let mut body = Pixmap::new(n, n).unwrap();
            let s = n as f32 / CELL;
            let paint = PixmapPaint {
                quality: FilterQuality::Bicubic,
                ..Default::default()
            };
            body.draw_pixmap(
                0,
                0,
                tile.as_ref(),
                &paint,
                Transform::from_scale(s, s),
                None,
            );
            let original = body.clone();
            let wings = Wings::new(&mut body);
            let at = |x: f32, y: f32| (x * s) as usize + (y * s) as usize * n as usize;
            for (x, y) in [
                (183., 259.),
                (140., 349.),
                (223., 328.),
                (480., 310.),
                (545., 366.),
            ] {
                let i = at(x, y);
                assert_eq!(body.pixels()[i], original.pixels()[i]);
            }
            for (x, y) in [(142., 301.), (543., 302.)] {
                assert_eq!(body.pixels()[at(x, y)].alpha(), 0);
            }
            let mut out = Pixmap::new(n, n).unwrap();
            let mut max = 0;
            let mut min = u32::MAX;
            let mut last = 0u32;
            for frame in 0..60 {
                out.data_mut().fill(0);
                wings.draw(&mut out, Transform::identity(), frame as f32 / 60., 1.);
                let mut area = 0;
                for &[r, g, b, a] in out.data().as_chunks::<4>().0 {
                    assert!(r.max(g).max(b) <= a);
                    area += a as u32;
                }
                assert!(last == 0 || area.abs_diff(last) < last / 12);
                max = max.max(area);
                min = min.min(area);
                last = area;
            }
            assert!(min > 0 && max > min * 3 / 2);
        }
    }
}
