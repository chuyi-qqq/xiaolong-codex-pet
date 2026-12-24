use std::path::Path;
use tiny_skia::*;

#[path = "art/behavior.rs"]
mod behavior;
#[path = "art/blend.rs"]
mod blend;
pub use blend::Animator;
use blend::{Frame, Guide, Landmarks, Sample};
#[path = "art/blossom.rs"]
mod blossom;
#[path = "art/butterfly.rs"]
mod butterfly;
#[path = "art/desk.rs"]
mod desk;
#[path = "art/effects.rs"]
mod effects;
#[path = "art/eyes.rs"]
mod eyes;
#[path = "art/limbs.rs"]
mod limbs;
#[path = "art/play.rs"]
mod play;
#[path = "art/rig.rs"]
mod rig;
#[path = "art/sky.rs"]
mod sky;
#[cfg(test)]
#[path = "art/stage_tests.rs"]
mod stage_tests;
#[path = "art/wings.rs"]
mod wings;
use behavior::smooth;
pub use behavior::{idle, travel};

const SHEETS: [&[u8]; 7] = [
    include_bytes!(concat!(env!("OUT_DIR"), "/moon.png")),
    include_bytes!(concat!(env!("OUT_DIR"), "/moon-extra.png")),
    include_bytes!(concat!(env!("OUT_DIR"), "/moon-motion.png")),
    include_bytes!(concat!(env!("OUT_DIR"), "/moon-wave.png")),
    include_bytes!("../assets/moon-rest.png"),
    include_bytes!("../assets/moon-fly.png"),
    include_bytes!("../assets/moon-play.png"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pose {
    Idle,
    Think,
    Type,
    Wait,
    Cheer,
    Sad,
    Drag,
    Pet,
    Land,
    Wave,
    Hug,
    Stretch,
    Nap,
    Fly,
    Toss,
    Heart,
    Sway,
    Drowse,
    Peek,
    Hop,
    Chase,
    Blossom,
    Bubbles,
    Constellation,
    Listen,
    Groom,
    TailTap,
}

pub const WAVE_MS: u64 = 2240;
pub const HUG_MS: u64 = 2300;
pub const STRETCH_MS: u64 = 2100;
pub const NAP_MS: u64 = 3800;
pub const FLY_MS: u64 = 4200;
pub const TOSS_MS: u64 = 2900;
pub const HEART_MS: u64 = 2400;
pub const SWAY_MS: u64 = 2500;
pub const DROWSE_MS: u64 = 3100;
pub const PEEK_MS: u64 = 2250;
pub const HOP_MS: u64 = 1650;

pub const BLOSSOM_MS: u64 = 4800;
pub const CHASE_MS: u64 = 6800;
pub const BUBBLES_MS: u64 = 4600;
pub const CONSTELLATION_MS: u64 = 5100;
pub const LISTEN_MS: u64 = 3670;
pub const GROOM_MS: u64 = 3220;
pub const TAIL_TAP_MS: u64 = 3820;
pub const DEMO: [(Pose, u64); 26] = [
    (Pose::Idle, 650),
    (Pose::Wave, WAVE_MS),
    (Pose::Listen, LISTEN_MS),
    (Pose::TailTap, TAIL_TAP_MS),
    (Pose::Groom, GROOM_MS),
    (Pose::Fly, FLY_MS),
    (Pose::Chase, CHASE_MS),
    (Pose::Bubbles, BUBBLES_MS),
    (Pose::Constellation, CONSTELLATION_MS),
    (Pose::Blossom, BLOSSOM_MS),
    (Pose::Sway, SWAY_MS),
    (Pose::Toss, TOSS_MS),
    (Pose::Think, 1300),
    (Pose::Type, 1950),
    (Pose::Wait, 1350),
    (Pose::Cheer, 1550),
    (Pose::Hug, HUG_MS),
    (Pose::Peek, PEEK_MS),
    (Pose::Drag, 1250),
    (Pose::Land, 550),
    (Pose::Pet, 800),
    (Pose::Hop, HOP_MS),
    (Pose::Heart, HEART_MS),
    (Pose::Stretch, STRETCH_MS),
    (Pose::Drowse, DROWSE_MS),
    (Pose::Nap, NAP_MS),
];

pub fn demo(mut ms: u64) -> Option<(Pose, u64)> {
    for (pose, duration) in DEMO {
        if ms < duration {
            return Some((pose, ms));
        }
        ms -= duration;
    }
    None
}

struct Puppet {
    body: Pixmap,
    legs: limbs::Legs,
    wave: limbs::Wave,
    cheer: limbs::Cheer,
    wings: wings::Wings,
    eyes: eyes::Eyes,
}
pub struct Art {
    desk: Option<desk::Desk>,
    puppet: Option<Puppet>,
    size: u32,
    frames: Vec<Pixmap>,
    builtin: bool,
    locks: Vec<Option<(u32, Pixmap)>>,
    yawn: Option<Pixmap>,
}

fn fit(img: &Pixmap, w: u32) -> Pixmap {
    let mut out = Pixmap::new(w, w).unwrap();
    if img.width() == img.height() && img.width() >= w * 2 && img.width() <= 2048 {
        // Downsample fine outlines in premultiplied colour space at load time.
        let n = img.width() as usize;
        let d = w as usize;
        let input = img.data().as_chunks::<4>().0;
        let output = out.data_mut().as_chunks_mut::<4>().0;
        for y in 0..d {
            for x in 0..d {
                let mut sums = [0u32; 4];
                for sy in y * n / d..((y + 1) * n).div_ceil(d) {
                    let h = ((y + 1) * n).min((sy + 1) * d) - (y * n).max(sy * d);
                    for sx in x * n / d..((x + 1) * n).div_ceil(d) {
                        let span = ((x + 1) * n).min((sx + 1) * d) - (x * n).max(sx * d);
                        let weight = (span * h) as u32;
                        for (sum, c) in sums.iter_mut().zip(input[sy * n + sx]) {
                            *sum += weight * c as u32
                        }
                    }
                }
                let area = (n * n) as u32;
                output[y * d + x] = sums.map(|v| ((v + area / 2) / area) as u8);
            }
        }
        return out;
    }
    let s = w as f32 / img.width().max(img.height()) as f32;
    let dx = (w as f32 - img.width() as f32 * s) / 2.;
    let dy = (w as f32 - img.height() as f32 * s) / 2.;
    out.draw_pixmap(
        0,
        0,
        img.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..Default::default()
        },
        Transform::from_row(s, 0., 0., s, dx, dy),
        None,
    );
    for p in out.data_mut().as_chunks_mut::<4>().0 {
        let a = p[3];
        for c in &mut p[..3] {
            *c = (*c).min(a)
        }
    }
    out
}

fn sheet(input: &[u8], size: u32, out: &mut Vec<Pixmap>) -> Option<()> {
    let img = Pixmap::decode_png(input).ok()?;
    let w = img.width() / 2;
    let h = img.height() / 2;
    for i in 0..4 {
        let mut tile = img.clone_rect(IntRect::from_xywh(
            (i % 2 * w) as i32,
            (i / 2 * h) as i32,
            w,
            h,
        )?)?;
        // Anchor both blink frames to the same face centre; remove near-invisible matte noise.
        for pixel in tile.data_mut().as_chunks_mut::<4>().0 {
            if pixel[3] < 30 {
                pixel.fill(0)
            }
        }
        if out.len() == 25 {
            // Replace the detached, painted star with a toy that can actually
            // cross the gap between the throwing and catching hands.
            for (y, row) in tile
                .data_mut()
                .chunks_exact_mut(4 * w as usize)
                .take(156)
                .enumerate()
            {
                let right = if y < 128 { 172 } else { 154 };
                row[..right * 4].fill(0);
            }
        }
        out.push(fit(&tile, size));
    }
    Some(())
}

const NAMES: [&str; 28] = [
    "idle",
    "blink",
    "type",
    "approval",
    "cheer",
    "think",
    "sad",
    "drag",
    "type-a",
    "type-b",
    "drag-a",
    "drag-b",
    "wave-up",
    "wave-in",
    "wave-out",
    "wave-down",
    "stretch",
    "nap",
    "tail",
    "hug",
    "fly-ready",
    "fly-up",
    "fly-glide",
    "fly-down",
    "star-hold",
    "star-throw",
    "star-catch",
    "star-cheek",
];

// The heart-shaped forelock moves independently of the head. The cut ends
// just above the crown in each original 627px tile, leaving a small overlap.
fn forelock(index: usize, image: &mut Pixmap) -> Option<(u32, Pixmap)> {
    let (left, bottom) = match index {
        0 => (266, 57),
        12 => (251, 53),
        16 => (265, 61),
        18 => (257, 58),
        19 => (220, 56),
        20..=23 => (250, 53),
        24..=27 => (248, 52),
        _ => return None,
    };
    let n = image.width();
    let (x, y, w) = (n * left / 627, n * bottom / 627, n * 120 / 627);
    let part = image.clone_rect(IntRect::from_xywh(x as i32, 0, w, y)?)?;
    for row in image
        .data_mut()
        .chunks_exact_mut((4 * n) as usize)
        .take(y.saturating_sub(1) as usize)
    {
        row[(4 * x) as usize..(4 * (x + w)) as usize].fill(0);
    }
    Some((x, part))
}

// Isolate the open mouth from the stretch illustration, so a sleepy yawn
// does not make her arms jump from her lap to above her head.
fn mouth(source: &Pixmap) -> Option<Pixmap> {
    let n = source.width() as f32 / 627.;
    let mut image = source.clone_rect(IntRect::from_xywh(
        (381. * n).round() as i32,
        (194. * n).round() as i32,
        (52. * n).round() as u32,
        (66. * n).round() as u32,
    )?)?;
    let w = image.width() as f32;
    let h = image.height() as f32;
    for (i, px) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let u = 2. * ((i % w as usize) as f32 + 0.5) / w - 1.;
        let v = 2. * ((i / w as usize) as f32 + 0.5) / h - 1.;
        let opacity = smooth((1. - u * u - v * v) * 3.2);
        *px = px.map(|c| (c as f32 * opacity).round() as u8);
    }
    Some(image)
}

fn safe_png(path: &Path) -> Option<Pixmap> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 8 * 1024 * 1024 {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    if data.get(..8)? != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    for chunk in data.get(16..24)?.as_chunks::<4>().0 {
        if !(16..=2048).contains(&u32::from_be_bytes(*chunk)) {
            return None;
        }
    }
    Pixmap::decode_png(&data).ok()
}

impl Art {
    pub fn is_builtin(&self) -> bool {
        self.builtin
    }
    pub fn new(size: u32) -> Self {
        let mut frames = Vec::with_capacity(NAMES.len());
        for png in SHEETS {
            if sheet(png, size, &mut frames).is_none() {
                return Self::fallback(size);
            }
        }
        let desk = Some(desk::Desk::new(&frames[2], &frames[1], &frames[8]));
        let yawn = mouth(&frames[16]);
        let locks = frames
            .iter_mut()
            .enumerate()
            .map(|(i, f)| forelock(i, f))
            .collect();
        let mut body = frames[0].clone();
        let legs = limbs::Legs::new(&mut body);
        let wave = limbs::Wave::new(&frames);
        let eyes = eyes::Eyes::new(&body, &frames[1]);
        let wings = wings::Wings::new(&mut body);
        let cheer = limbs::Cheer::new(&frames[4]);
        // Free the source cells once their animated parts have been extracted.
        for i in [0, 1, 2, 4, 8, 9, 13, 14, 15] {
            frames[i] = Pixmap::new(1, 1).unwrap();
        }
        Self {
            desk,
            puppet: Some(Puppet {
                body,
                eyes,
                wings,
                legs,
                wave,
                cheer,
            }),
            size,
            frames,
            builtin: true,
            yawn,
            locks,
        }
    }

    pub fn fallback(size: u32) -> Self {
        Self {
            size,
            builtin: false,
            desk: None,
            puppet: None,
            yawn: None,
            frames: (0..NAMES.len()).map(|i| vector(size, i)).collect(),
            locks: Vec::new(),
        }
    }

    pub fn skin(size: u32, dir: &Path) -> Option<Self> {
        if dir.symlink_metadata().ok()?.file_type().is_symlink() {
            return None;
        }
        let mut frames = Vec::new();
        for (i, base) in NAMES.iter().enumerate() {
            let path = dir.join(format!("{base}.png"));
            if i > 0 && !path.exists() {
                let source = match i {
                    8 | 9 => 2,
                    10 | 11 => 7,
                    13 | 14 => 12,
                    15..=17 => 1,
                    19 => 18,
                    21..=23 => 20,
                    25 | 26 => 24,
                    27 => 1,
                    _ => 0,
                };
                let pix: &Pixmap = &frames[source];
                frames.push(pix.clone());
                continue;
            }
            let pix = safe_png(&path)?;
            if !pix.pixels().iter().any(|p| p.alpha() > 100)
                || pix.pixels().iter().all(|p| p.alpha() > 0)
            {
                return None;
            }
            frames.push(fit(&pix, size));
        }
        Some(Self {
            size,
            frames,
            builtin: false,
            desk: None,
            puppet: None,
            yawn: None,
            locks: Vec::new(),
        })
    }

    pub fn draw(&self, pose: Pose, ms: u64) -> Pixmap {
        let t = if DEMO.iter().any(|p| p.0 == pose && p.1 == ms) {
            0.
        } else {
            ms as f32 * 0.001
        };
        self.draw_live(pose, ms, t, [0.; 2])
    }
    pub fn draw_live(&self, pose: Pose, ms: u64, clock: f32, gaze: [f32; 2]) -> Pixmap {
        self.draw_motion(pose, ms, clock, gaze, 0.)
    }
    pub fn draw_motion(
        &self,
        pose: Pose,
        ms: u64,
        clock: f32,
        gaze: [f32; 2],
        inertia: f32,
    ) -> Pixmap {
        self.render(
            Sample {
                pose,
                ms,
                clock,
                gaze,
                lag: [0.; 2],
                inertia,
            },
            None,
        )
        .pixels
    }
    fn render(&self, sample: Sample, guide: Option<Guide>) -> Frame {
        let Sample {
            pose,
            ms,
            clock,
            mut gaze,
            lag,
            inertia,
        } = sample;
        let n = self.size;
        let size = n as f32;
        let t = (ms % 120000) as f32 / 1000.;
        let mut buf = Pixmap::new(n, n).unwrap();
        let (mut dx, mut dy, mut angle) = (0f32, 0f32, 0f32);
        let mut swing = (t * 3.4).sin() * 0.062;
        let mut spark = None;
        let envelope = |duration: u64| {
            (std::f32::consts::PI * ms.min(duration) as f32 / duration as f32)
                .sin()
                .max(0.)
        };
        let act = play::Acting::at(pose, t);
        let mut index = match pose {
            Pose::Listen | Pose::TailTap | Pose::Groom => {
                gaze = std::array::from_fn(|i| gaze[i] + (act.eyes[i] - gaze[i]) * act.focus);
                angle = act.tilt * if self.puppet.is_some() { 8. } else { 36. };
                swing = 0.7 * act.tilt + 0.19 * (act.ear[0] - act.ear[1]);
                dx = 0.038 * act.tilt;
                dy = -act.lift / 1170.;
                if act.blink > 0.55 {
                    1
                } else {
                    0
                }
            }
            Pose::Fly => {
                let ease = envelope(FLY_MS);
                let bank = smooth((t - 0.32) / 0.7) - 2. * smooth((t - 1.55) / 0.76)
                    + smooth((t - 3.) / 0.78);
                let wing = (t * 14.).sin();
                angle = 5.6 * bank + 0.75 * wing * ease;
                swing = (0.22 * bank + 0.14 * (t * 14. - 0.8).sin()) * ease;
                dy = 0.014 * (bump(t, 0.18, 0.18) + bump(t, 3.79, 0.19));
                match ms {
                    0..115 | 4070.. => 0,
                    115..240 | 3810..4070 => 1,
                    240..440 | 3500..3810 => 20,
                    440..760 | 1350..1570 | 2750..3020 | 3320..3500 => 21,
                    1760..2020 => 23,
                    _ => 22,
                }
            }
            Pose::Hop => {
                let e = envelope(HOP_MS);
                angle = -4.3 * e * (t * 5.25).sin();
                swing = (9.2 * t - 0.6).sin() * 0.25 * e;
                dy = 0.016 * (bump(t, 0.21, 0.17) + bump(t, 0.882, 0.105) + bump(t, 1.32, 0.13));
                match ms {
                    0..100 | 1490.. => 0,
                    100..255 | 1340..1490 => 1,
                    255..415 | 750..1030 | 1230..1340 => 20,
                    415..750 => 21,
                    _ => 23,
                }
            }
            Pose::Toss => {
                let e = envelope(TOSS_MS);
                angle = (3. * bump(t, 0.48, 0.37) - 3.3 * bump(t, 1.22, 0.52)
                    + 2. * bump(t, 1.90, 0.24))
                    * e;
                dy = 0.012 * bump(t, 0.55, 0.28) - 0.022 * bump(t, 0.91, 0.32)
                    + 0.018 * bump(t, 1.85, 0.18);
                swing = 0.22 * (7.9 * t).sin() * e;
                match ms {
                    0..125 | 2760.. => 0,
                    125..270 | 2610..2760 => 12,
                    270..700 | 2390..2610 => 24,
                    700..1810 => 25,
                    _ => 26,
                }
            }
            Pose::Heart => {
                let e = envelope(HEART_MS);
                angle = e * (2.2 + 2.4 * (t * 5.3).sin());
                swing = e * 0.15 * (t * 5.3 - 0.65).sin();
                dy = e * (0.006 * (t * 10.).cos() - 0.01);
                match ms {
                    0..130 | 2240.. => 0,
                    130..570 | 1760..2090 => 26,
                    2090..2240 => 1,
                    _ => 27,
                }
            }
            Pose::Sway => {
                let e = envelope(SWAY_MS);
                let phase = t * 5.05;
                angle = e * (phase - 0.19).sin() * 1.6;
                dy = -0.009 * e * phase.cos().abs();
                swing = e * (phase - 0.92).sin() * 0.25;
                if (850..1130).contains(&ms) || (1820..1970).contains(&ms) {
                    1
                } else {
                    0
                }
            }
            Pose::Drowse => {
                let e = envelope(DROWSE_MS);
                let nod = bump(t, 0.83, 0.5) + bump(t, 2.17, 0.61);
                angle = e * 2.35 + 3.4 * nod;
                dy = 0.018 * nod - 0.012 * bump(t, 1.51, 0.35);
                swing = e * (t * 4.).sin() * 0.12;
                match ms {
                    0..365 | 940..1100 | 2570..2690 | 2830.. => 0,
                    1260..1830 if !self.builtin => 16,
                    _ => 1,
                }
            }
            Pose::Peek if self.puppet.is_some() => {
                let shy = smooth((t - 0.06) / 0.55) * smooth((2.23 - t) / 0.59);
                angle = 3.6 * shy - 2.8 * bump(t, 1.34, 0.46);
                dy = 0.012 * shy - 0.014 * bump(t, 1.26, 0.52);
                gaze[0] = gaze[0] * (1. - shy) + shy * (-0.69 + 1.3 * bump(t, 1.36, 0.54));
                swing = 0.13 * shy * (4.6 * t - 0.56).sin();
                0
            }
            Pose::Peek => {
                let e = envelope(PEEK_MS);
                angle = (5. * smooth(t / 0.73) - 3.2 * smooth((t - 1.15) / 0.51)) * e;
                dy = 0.019 * bump(t, 0.58, 0.35) + 0.009 * bump(t, 1.84, 0.33);
                swing = 0.15 * (t * 6.4).sin() * e;
                match ms {
                    0..220 | 2040.. => 0,
                    220..410 | 1850..2040 => 1,
                    410..830 | 1590..1850 => 15,
                    _ => 12,
                }
            }
            Pose::Wave if self.puppet.is_some() => {
                let lift = smooth((t - 0.06) / 0.43) * smooth((2.21 - t) / 0.51);
                let shoulder = (t * 5.8 - 0.8).sin();
                angle = lift * (1.65 + 0.86 * shoulder);
                dy = -0.008 * lift + 0.011 * bump(t, 0.17, 0.15);
                swing = 0.16 * lift * (t * 5.8 - 1.4).sin();
                0
            }
            Pose::Wave => {
                let ease = envelope(WAVE_MS);
                let phase = (t - 0.29) * 7.6;
                angle = (2.25 * phase.cos() - 1.1) * ease;
                dy = -0.018 * ease * (0.53 + 0.47 * (phase - 0.45).sin());
                swing = 0.22 * (phase - 1.1).sin() * ease;
                let frame = match ms {
                    0..80 | 1790.. => 0,
                    80..315 | 1270..1470 => 12,
                    315..650 => 13,
                    650..1270 => 14,
                    1470..1680 => 15,
                    _ => 1,
                };
                if matches!(frame, 13 | 14) {
                    let y = if frame == 13 { 0.31 } else { 0.38 };
                    spark = Some((0.346 + 0.046 * phase.cos(), y, 0.020));
                }
                frame
            }
            Pose::Hug => {
                let ease = envelope(HUG_MS);
                angle = ease * (2. + 4.5 * (t * 5.45).sin());
                dy = ease * (0.009 * (t * 9.).cos() - 0.006);
                swing = 0.19 * (t * 5.45 - 1.).sin() * ease;
                match ms {
                    0..110 | 2220.. => 0,
                    110..570 | 1780..2050 => {
                        spark = Some((0.65, 0.50, 0.024));
                        18
                    }
                    570..1780 => {
                        spark = Some((0.74, 0.39, 0.028));
                        19
                    }
                    _ => 1,
                }
            }
            Pose::Stretch => {
                let reach = envelope(STRETCH_MS).powi(2);
                angle = reach * 3.5 * (4.3 * t).sin();
                dy = reach * (-0.040 + 0.006 * (t * 9.).sin());
                swing = 0.22 * (5.3 * t - 0.4).sin() * reach;
                match ms {
                    0..80 | 1970.. => 0,
                    80..310 | 1680..1970 => 1,
                    _ => {
                        spark = Some((0.355, 0.26, 0.019));
                        16
                    }
                }
            }
            Pose::Nap => {
                let breath = (t * 4.1 - 0.6).sin();
                swing *= envelope(NAP_MS);
                angle = envelope(NAP_MS) * (1.3 + 1.6 * breath);
                dy = envelope(NAP_MS) * (0.006 + 0.009 * breath);
                match ms {
                    0..90 | 3690.. => 0,
                    90..310 | 3440..3690 => 1,
                    310..590 | 3190..3440 => 19,
                    _ => 17,
                }
            }
            Pose::Bubbles => {
                gaze = sky::glance(pose, t, gaze);
                let pop = bump(t, 2.81, 0.21);
                let follow = envelope(BUBBLES_MS);
                angle = 2.35 * follow - 3.2 * pop;
                swing = follow * 0.16 * (t * 4.5).sin() + 0.19 * pop;
                dy = -0.013 * follow + 0.021 * pop - 0.007 * bump(t, 3.09, 0.25);
                0
            }
            Pose::Constellation => {
                gaze = sky::glance(pose, t, gaze);
                let lift = smooth(t / 1.3) * smooth((5.1 - t) / 1.3);
                angle = -2.45 * lift + 1.05 * bump(t, 3.52, 0.43);
                dy = -0.016 * lift + 0.009 * bump(t, 3.94, 0.35);
                swing = 0.19 * lift * (t * 3.9).sin();
                0
            }
            Pose::Blossom => {
                gaze = blossom::glance(t, gaze);
                let inhale = bump(t, 2.38, 0.35);
                let puff = bump(t, 2.73, 0.18);
                let recover = bump(t, 3.04, 0.22);
                angle = -1.6 * inhale + 2.85 * puff - 1.2 * recover;
                swing = 0.08 * (t * 3.5).sin() + 0.29 * puff - 0.16 * recover;
                dy = -0.011 * inhale + 0.022 * puff - 0.009 * recover;
                if (2.64..2.88).contains(&t) {
                    1
                } else {
                    0
                }
            }
            Pose::Chase => {
                swing = 0.12 * (clock * 3.9).sin();
                if let Some(motion) = butterfly::draw(&mut buf, t, true) {
                    gaze = motion;
                }
                0
            }
            Pose::Idle => {
                let tick = ms % 10350;
                dy = (clock * 1.95).sin() * 0.003;
                swing = 0.082 * (clock * 3.9).sin() + 0.031 * (clock * 5.7).sin();
                if (1080..1230).contains(&tick)
                    || (3140..3270).contains(&tick)
                    || (3520..3650).contains(&tick)
                    || (6260..6420).contains(&tick)
                    || (9270..9410).contains(&tick)
                {
                    1
                } else {
                    0
                }
            }
            Pose::Think => {
                let nod = bump(t % 5.8, 3.7, 0.48);
                angle = 1.5 * (t * 2.2).sin() - 2.8 * nod;
                dy = -0.006 * (t * 2.6).sin() + 0.011 * nod;
                5
            }
            Pose::Type if self.desk.is_some() => 2,
            Pose::Type => {
                let key = ms % 5240;
                let pause = bump(key as f32, 3980., 570.);
                dy = 0.003 * (t * 16.).sin() - 0.014 * pause;
                angle = -1.4 * pause;
                match key {
                    3690..4310 => 9,
                    160..305
                    | 480..700
                    | 976..1200
                    | 1370..1580
                    | 1970..2120
                    | 2410..2610
                    | 2760..2970
                    | 3100..3420
                    | 4530..4680
                    | 4900..5110 => 8,
                    _ => 2,
                }
            }
            Pose::Wait => {
                angle = 1.1 * (t * 2.1).sin();
                dy = 0.008 * (t * 3.).sin();
                3
            }
            Pose::Cheer => {
                let hop = t.rem_euclid(1.55);
                // Load the shoulders, lift, cushion the landing and recover.
                let air = bump(hop, 0.525, 0.349);
                dy = 0.012 * bump(hop, 0.155, 0.125) - 0.038 * air + 0.013 * bump(hop, 0.94, 0.117)
                    - 0.007 * bump(hop, 1.12, 0.14);
                angle = 1.85 * air - 1.31 * bump(hop, 0.87, 0.26);
                if self.puppet.is_some() {
                    0
                } else {
                    match hop {
                        0.17..1.045 => 4,
                        0.07..1.26 => 1,
                        _ => 0,
                    }
                }
            }
            Pose::Sad => {
                dy = (t * 2.8).sin() * 0.006;
                6
            }
            Pose::Drag => {
                angle = 8.1 * inertia + 1.55 * (t * 4.3).sin();
                dx = -0.033 * inertia;
                dy = 0.007 * (t * 6.2).sin();
                swing += 0.18 * inertia;
                if inertia.abs() > 0.72 {
                    if inertia > 0. {
                        10
                    } else {
                        11
                    }
                } else {
                    7
                }
            }
            Pose::Pet => {
                let response = bump(t, 0.27, 0.27) + 0.46 * bump(t, 0.78, 0.23);
                angle = -2.65 * response;
                dx = -0.009 * response;
                dy = 0.006 * response;
                gaze[1] = (gaze[1] + 1.1 * response - 0.5 * bump(t, 0.61, 0.25)).clamp(-1., 1.);
                swing += 0.16 * (t * 14.).sin() * (-2.4 * t).exp();
                if (65..810).contains(&ms) {
                    1
                } else {
                    0
                }
            }
            Pose::Land => {
                let u = t.min(0.55) / 0.55;
                angle = 7.2 * inertia;
                dy = -0.038 * bump(u, 0.46, 0.25) - 0.008 * bump(u, 0.84, 0.14);
                if u < 0.36 {
                    1
                } else {
                    0
                }
            }
        };
        let seated = self.puppet.is_some() && index <= 1;
        let shut = index == 1 && !matches!(pose, Pose::Idle);
        if seated {
            index = 0;
        }
        // Each cell in the built-in atlas is 627px. Align the boot anchors across cuts.
        if self.builtin {
            dx += [
                -12., 14., -5., 15., -12., 13., -5., 0., -5., 13., 0., 0., -10., 3., -17., -8.,
                -16., 8., -14., 4., -12., -8., -15., -12., -3., -3., -8., -9.,
            ][index]
                / 627.;
            if index >= 12 {
                dy += [
                    -5., -5., 3., -4., -4., -6., -3., 9., 0., -5., -5., -5., -5., -1., -4., -4.,
                ][index - 12]
                    / 627.;
            }
        }
        let squeeze = match pose {
            Pose::Pet => {
                0.058 * bump(t, 0.123, 0.123) - 0.023 * bump(t, 0.338, 0.135)
                    + 0.009 * bump(t, 0.549, 0.138)
            }
            Pose::Land => {
                0.075 * bump(t, 0.096, 0.096) - 0.029 * bump(t, 0.235, 0.127)
                    + 0.014 * bump(t, 0.388, 0.086)
            }
            _ => 0.,
        };
        let factor = 0.91;
        let (sin, cos) = angle.to_radians().sin_cos();
        let (a, b) = (factor * cos, factor * sin);
        let transform = Transform::from_row(
            a * (1. + 0.45 * squeeze),
            b,
            -b,
            a * (1. - squeeze),
            size * (0.5 + dx - 0.5 * a * (1. + 0.45 * squeeze) + 0.5 * b),
            size * (0.525 + dy - 0.5 * a - 0.5 * b + 0.93 * a * squeeze),
        );
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..Default::default()
        };
        if pose == Pose::Type {
            if let Some(desk) = &self.desk {
                let at = desk.draw(&mut buf, transform, sample, guide);
                return Frame {
                    pixels: buf,
                    index,
                    at,
                };
            }
        }
        let rigged =
            seated || (self.builtin && matches!(pose, Pose::Type | Pose::Think | Pose::Wait));
        let mut model = if rigged || guide.is_some() {
            Some(Pixmap::new(n, n).unwrap())
        } else {
            None
        };
        let local = if model.is_some() {
            Transform::identity()
        } else {
            transform
        };
        let target = model.as_mut().unwrap_or(&mut buf);
        if let Some(Some((x, lock))) = self.locks.get(index) {
            let hinge = Transform::from_row(
                1.,
                0.,
                swing,
                1.,
                *x as f32 - swing * lock.height() as f32,
                0.,
            );
            target.draw_pixmap(0, 0, lock.as_ref(), &paint, local.pre_concat(hinge), None);
        }
        if let Some(puppet) = self.puppet.as_ref().filter(|_| seated) {
            let mut face = puppet.body.clone();
            puppet.legs.draw(&mut face, pose, t, clock);
            let blink = if matches!(pose, Pose::Listen | Pose::TailTap | Pose::Groom) {
                act.blink
            } else if pose == Pose::Cheer {
                smooth((t - 0.095) / 0.122) * smooth((1.28 - t) / 0.225)
            } else if pose == Pose::Peek {
                smooth((t - 0.17) / 0.18) * smooth((0.99 - t) / 0.21)
            } else if pose == Pose::Wave {
                bump(t, 0.19, 0.125)
            } else if pose == Pose::Sway {
                bump(t, 0.98, 0.18).max(bump(t, 1.89, 0.12))
            } else if pose == Pose::Bubbles {
                bump(t, 2.78, 0.14).max(bump(t, 3.13, 0.11))
            } else if pose == Pose::Constellation {
                bump(t, 0.47, 0.11).max(bump(t, 3.97, 0.145))
            } else if pose == Pose::Blossom {
                bump(t, 1.42, 0.117).max(smooth((t - 2.55) / 0.103) * smooth((2.98 - t) / 0.18))
            } else if pose == Pose::Pet {
                smooth(t / 0.102) * (1. - smooth((t - 0.54) / 0.23))
            } else if pose == Pose::Land {
                smooth(t / 0.064) * (1. - smooth((t - 0.129) / 0.14))
            } else if pose == Pose::Drowse {
                (smooth((t - 0.32) / 0.24) - smooth((t - 0.75) / 0.2))
                    .max(smooth((t - 1.03) / 0.32) - smooth((t - 2.35) / 0.29))
            } else if shut {
                1.
            } else {
                let at = clock.rem_euclid(12.7);
                [1.5, 4.64, 5.03, 8.48, 11.1]
                    .into_iter()
                    .map(|center| smooth((0.152 - (at - center).abs()) / 0.102))
                    .fold(0.0f32, f32::max)
            };
            let blink = blink.max(guide.map_or(0., Guide::blink));
            let wink = if pose == Pose::Peek {
                smooth((t - 0.24) / 0.12) * smooth((1.48 - t) / 0.26)
            } else if pose == Pose::Wave {
                smooth((t - 0.67) / 0.1) * smooth((1.27 - t) / 0.21)
            } else {
                0.
            };
            puppet
                .eyes
                .apply(&mut face, gaze, [blink.max(wink), blink], clock);
            if pose == Pose::Groom {
                puppet.wave.groom(&mut face, act);
            } else if pose == Pose::TailTap {
                puppet.wave.tap_tail(&mut face, act);
            } else if pose == Pose::Wave {
                puppet.wave.draw(&mut face, t);
            } else if pose == Pose::Peek {
                puppet.wave.peek(&mut face, t);
            } else if pose == Pose::Cheer {
                puppet.cheer.draw(&mut face, t);
            }
            if pose == Pose::Drowse && (1120..2010).contains(&ms) {
                if let Some(yawn) = &self.yawn {
                    let open = smooth((t - 1.12) / 0.29) * smooth((2.01 - t) / 0.30);
                    let height = 0.45 + open * 0.43;
                    let pivot = Transform::from_row(
                        1.,
                        0.,
                        0.,
                        height,
                        size * 399. / 627. - yawn.width() as f32 * 0.5,
                        size * (238. - open * 6.) / 627. - yawn.height() as f32 * height * 0.5,
                    );
                    let jaw = PixmapPaint {
                        opacity: (open * 2.3).min(1.),
                        ..paint
                    };
                    face.draw_pixmap(0, 0, yawn.as_ref(), &jaw, pivot, None);
                }
            }
            target.draw_pixmap(0, 0, face.as_ref(), &paint, local, None);
            let flutter = if pose == Pose::Bubbles {
                0.16 + 0.84 * bump(t, 2.97, 0.63)
            } else if pose == Pose::Constellation {
                0.16 + 0.72 * bump(t, 3.49, 0.96)
            } else if pose == Pose::Blossom {
                0.18 + 0.82 * bump(t, 2.85, 0.57)
            } else if pose == Pose::Chase {
                0.16 + 0.84 * envelope(CHASE_MS)
            } else if pose == Pose::Pet {
                0.16 + 0.79 * bump(t, 0.41, 0.41)
            } else if pose == Pose::Wave {
                0.16 + 0.55 * bump(t, 0.7, 0.57)
            } else if pose == Pose::Cheer {
                0.16 + 0.84 * bump(t, 0.43, 0.41)
            } else {
                0.16 + 0.65 * bump(clock.rem_euclid(10.1), 3.1, 1.4)
            };
            puppet
                .wings
                .draw(&mut buf, transform, clock, flutter + act.wing);
        } else {
            target.draw_pixmap(0, 0, self.frames[index].as_ref(), &paint, local, None);
        }
        let at = if let Some(model) = model {
            let neck = std::array::from_fn(|i| (gaze[i] + lag[i]).clamp(-1., 1.));
            if rigged {
                rig::draw(&mut buf, &model, transform, sample, neck, guide)
            } else {
                rig::flat(&mut buf, &model, transform, index, guide.unwrap())
            }
        } else {
            Landmarks::flat(index, transform, size)
        };
        if let (Some(desk), Some(g)) = (&self.desk, guide) {
            desk.unfold(&mut buf, g.board());
        }
        if pose == Pose::Chase {
            butterfly::draw(&mut buf, t, false);
        }
        if pose == Pose::Blossom {
            blossom::draw(&mut buf, t)
        }
        if matches!(pose, Pose::Bubbles | Pose::Constellation) {
            sky::draw(&mut buf, pose, t);
        }
        effects::draw(&mut buf, pose, ms, index, self.builtin);
        if index == 17 {
            sleeping(&mut buf, t);
        }
        let glint = match pose {
            Pose::Wait => Some((0.528, 0.54, 0.05)),
            Pose::Cheer | Pose::Pet => Some((
                0.35 + 0.25 * (t * 6.).sin(),
                0.30 + 0.15 * (t * 4.).cos(),
                0.027,
            )),
            _ => spark,
        };
        if let Some((x, y, k)) = glint {
            // Glints stay inside the silhouette, so they add no new hit area.
            let r = k * (0.68 + 0.31 * (7. * t).cos()) * size;
            let (x, y) = (x * size, y * size);
            let mut star = PathBuilder::new();
            for i in 0..8 {
                let theta = i as f32 * std::f32::consts::FRAC_PI_4;
                let s = if i % 2 == 0 { r } else { r * 0.25 };
                let (x, y) = (x + theta.cos() * s, y + theta.sin() * s);
                if i == 0 {
                    star.move_to(x, y)
                } else {
                    star.line_to(x, y)
                }
            }
            star.close();
            let mut paint = Paint {
                blend_mode: BlendMode::SourceAtop,
                ..Default::default()
            };
            paint.set_color_rgba8(255, 245, 197, 240);
            buf.fill_path(
                &star.finish().unwrap(),
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        for px in buf.data_mut().as_chunks_mut::<4>().0 {
            if px[3] < 15 {
                px.fill(0)
            }
        }
        Frame {
            pixels: buf,
            index,
            at,
        }
    }
}

fn bump(time: f32, peak: f32, span: f32) -> f32 {
    smooth(1. - (time - peak).abs() / span)
}

fn sleeping(buf: &mut Pixmap, t: f32) {
    let size = buf.width() as f32;
    for offset in [0., 0.5] {
        let phase = (t * 0.58 + offset).fract();
        let x = size * (0.31 - phase * 0.093);
        let y = size * (0.55 - phase * 0.19);
        let w = size * (0.024 + phase * 0.02);
        let mut z = PathBuilder::new();
        z.move_to(x, y);
        z.line_to(x + w, y - 0.18 * w);
        z.line_to(x + 0.15 * w, y + w);
        z.line_to(x + 1.11 * w, y + 0.85 * w);
        let z = z.finish().unwrap();
        let alpha = (std::f32::consts::PI * phase).sin();
        for (width, color) in [(0.38, [66, 52, 110]), (0.21, [255, 248, 217])] {
            let mut paint = Paint {
                blend_mode: BlendMode::SourceAtop,
                ..Default::default()
            };
            paint.set_color_rgba8(color[0], color[1], color[2], (240. * alpha) as u8);
            let stroke = Stroke {
                width: width * w,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            buf.stroke_path(&z, &paint, &stroke, Transform::identity(), None);
        }
    }
}

fn vector(n: u32, i: usize) -> Pixmap {
    let mut p = Pixmap::new(n, n).unwrap();
    let tr = Transform::from_scale(n as f32 / 200., n as f32 / 200.);
    let mut dot = |x: f32, y: f32, rx: f32, ry: f32, c: u32| {
        let mut path = PathBuilder::new();
        path.push_oval(Rect::from_xywh(x - rx, y - ry, rx * 2., ry * 2.).unwrap());
        let mut paint = Paint::default();
        paint.set_color_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255);
        p.fill_path(&path.finish().unwrap(), &paint, FillRule::Winding, tr, None)
    };
    for d in [-1., 1.] {
        dot(100. + d * 60., 112., 26., 29., 0xb69ced);
        dot(100. + d * 18., 171., 13., 12., 0x373153);
        dot(100. + d * 41., 38., 10., 23., 0x9982d7);
    }
    dot(100., 85., 66., 63., 0x575278);
    dot(100., 85., 63., 60., 0xe9e6ff);
    dot(100., 138., 38., 33., 0x5b4a89);
    dot(100., 91., 51., 39., 0xffe0d1);
    dot(100., 58., 51., 18., 0xf8f7ff);
    dot(55., 56., 13., 13., 0xf99bb6);
    dot(55., 56., 5., 5., 0xffdf83);
    for d in [-1., 1.] {
        let x = 100. + d * 21.;
        let closed = matches!(i, 1 | 4 | 15..=17 | 19) || (i == 13 && d < 0.);
        dot(x, 92., 7., if closed { 1.8 } else { 10. }, 0x533373);
        if !closed {
            dot(x - 2., 88., 2.5, 2.5, 0xffffff)
        }
        dot(x + d * 9., 106., 6., 3., 0xffafae);
        let (arm, height) = match i {
            4 => (38., 108.),
            12 | 15 if d < 0. => (48., 121.),
            13 if d < 0. => (51., 93.),
            14 if d < 0. => (70., 105.),
            16 => (68., 72.),
            17..=19 => (15., 131.),
            _ => (38., 137.),
        };
        dot(100. + d * arm, height, 11., 10., 0xffefe5);
    }
    dot(100., 109., 4., if i == 6 { 1. } else { 3. }, 0xb35466);
    dot(144., 153., 24., 12., 0xbaaadf);
    if matches!(i, 18 | 19) {
        dot(100., 129., 12., 10., 0xf796bc);
    }
    if i == 3 {
        dot(100., 137., 12., 12., 0xfec54e)
    }
    if matches!(i, 2 | 8 | 9) {
        dot(100., 149., 41., 8., 0x9896dd)
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_actions_have_a_neutral_landing() {
        for art in [Art::new(128), Art::fallback(128)] {
            for (pose, duration) in [
                (Pose::Wave, WAVE_MS),
                (Pose::Listen, LISTEN_MS),
                (Pose::Groom, GROOM_MS),
                (Pose::TailTap, TAIL_TAP_MS),
                (Pose::Hug, HUG_MS),
                (Pose::Stretch, STRETCH_MS),
                (Pose::Nap, NAP_MS),
                (Pose::Fly, FLY_MS),
                (Pose::Hop, HOP_MS),
                (Pose::Sway, SWAY_MS),
                (Pose::Drowse, DROWSE_MS),
                (Pose::Peek, PEEK_MS),
                (Pose::Heart, HEART_MS),
                (Pose::Toss, TOSS_MS),
                (Pose::Bubbles, BUBBLES_MS),
                (Pose::Constellation, CONSTELLATION_MS),
                (Pose::Chase, CHASE_MS),
            ] {
                let neutral = art.draw(Pose::Idle, 0);
                let end = art.draw(pose, duration);
                assert_ne!(art.draw(pose, duration / 2).data(), neutral.data());
                assert!(end.data() == neutral.data(), "{pose:?}");
            }
        }
    }
    #[test]
    fn atlas_motion_and_edges() {
        let a = Art::new(192);
        for (pose, duration) in DEMO {
            let img = a.draw(pose, 35);
            assert!(img.pixels().iter().filter(|p| p.alpha() > 160).count() > 7000);
            assert_eq!(img.pixel(0, 0).unwrap().alpha(), 0);
            assert_ne!(img.data(), a.draw(pose, duration / 2).data());
        }
        assert_eq!(demo(DEMO.iter().map(|(_, ms)| *ms).sum()), None);
    }
}
