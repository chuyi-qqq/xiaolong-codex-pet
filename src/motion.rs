//! Short non-blocking transitions on the existing Win32 message loop.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Effect {
    Open,
    Into,
    Back,
    Close,
}

#[derive(Default)]
pub(super) struct Motion {
    active: Option<(Effect, Instant)>,
}

impl Motion {
    pub fn begin(&mut self, fx: Effect) {
        self.active = Some((fx, Instant::now()));
    }
    pub fn reset(&mut self) {
        self.active = None;
    }
    pub fn moving(&self) -> bool {
        self.active.is_some()
    }
    pub fn closing(&self) -> bool {
        matches!(self.active, Some((Effect::Close, _)))
    }
    pub fn frame(&mut self, base: POINT, scale: f32) -> (POINT, u8) {
        let Some((fx, start)) = self.active else {
            return (base, 255);
        };
        let (pt, alpha, done) = interpolate(fx, base, scale, start.elapsed().as_millis());
        if done {
            self.reset()
        }
        (pt, alpha)
    }
}

#[derive(Default)]
pub(super) struct Swing {
    sample: Option<(POINT, Instant)>,
    travel: f32,
    tilt: f32,
    speed: f32,
}

impl Swing {
    pub fn start(&mut self, c: POINT) {
        *self = Self {
            sample: Some((c, Instant::now())),
            ..Default::default()
        };
    }
    pub fn follow(&mut self, c: POINT, span: i32) {
        if let Some((prev, _)) = &mut self.sample {
            self.travel += (c.x - prev.x) as f32 / span.max(1) as f32;
            *prev = c;
        }
    }
    pub fn angle(&mut self, held: bool) -> f32 {
        let Some((_, start)) = &mut self.sample else {
            return 0.;
        };
        let now = Instant::now();
        let dt = now.duration_since(*start).as_secs_f32();
        if dt < 0.001 {
            return self.tilt;
        }
        *start = now;
        self.advance(dt, held);
        if !held && self.tilt.abs() < 0.004 && self.speed.abs() < 0.05 {
            *self = Self::default();
        }
        self.tilt
    }
    // Exact solution of a damped spring. Splitting one movement across many
    // mouse messages has no effect on the pose at the next rendered frame.
    fn advance(&mut self, dt: f32, held: bool) {
        let drag = std::mem::take(&mut self.travel);
        let goal = if held {
            (drag / (dt * 4.8)).clamp(-1., 1.)
        } else {
            0.
        };
        let (k, w) = (10.5f32, 17.5f32);
        let decay = (-k * dt).exp();
        let (s, c) = (w * dt).sin_cos();
        let x = self.tilt - goal;
        let y = (self.speed + k * x) / w;
        self.tilt = (goal + decay * (c * x + s * y)).clamp(-1.1, 1.1);
        self.speed = decay * (c * self.speed - s * (w * x + k * y));
    }
}

#[test]
fn releases_both_ways_without_oscillating_forever() {
    for dir in [-1., 1.] {
        let mut spring = Swing::default();
        for _ in 0..9 {
            spring.travel = dir * 0.14;
            spring.advance(0.016, true);
        }
        assert!(spring.tilt * dir > 0.65);
        for _ in 0..40 {
            spring.advance(0.016, false);
        }
        assert!(spring.tilt.abs() < 0.005);
        spring.advance(3600., false);
        assert_eq!(spring.tilt, 0.);
    }
}

fn interpolate(fx: Effect, mut pt: POINT, scale: f32, ms: u128) -> (POINT, u8, bool) {
    let (duration, dx, dy, low) = match fx {
        Effect::Open => (155, 0., 10., 40.),
        Effect::Close => (112, 0., 7., 0.),
        Effect::Into => (145, 13., 0., 110.),
        Effect::Back => (145, -13., 0., 110.),
    };
    let t = (ms as f32 / duration as f32).clamp(0., 1.);
    let amount = if fx == Effect::Close {
        t * t
    } else {
        (1. - t).powi(3)
    };
    pt.x += (dx * scale * amount).round() as i32;
    pt.y += (dy * scale * amount).round() as i32;
    (
        pt,
        (255. - (255. - low) * amount).round() as u8,
        ms >= duration,
    )
}

pub(super) fn enabled() -> bool {
    let mut on = 1i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut on as *mut i32).cast(),
            0,
        );
    }
    on != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transitions_settle_exactly_and_reverse_direction() {
        let p = POINT { x: -500, y: 800 };
        for fx in [Effect::Open, Effect::Into, Effect::Back, Effect::Close] {
            let (a, first, _) = interpolate(fx, p, 1.5, 0);
            let (mid, alpha, done) = interpolate(fx, p, 1.5, 50);
            let (b, last, end) = interpolate(fx, p, 1.5, 500);
            assert!(!done && end);
            if fx == Effect::Close {
                assert!(first > alpha && alpha > last && last == 0);
            } else {
                assert!(first < alpha && alpha < last && last == 255);
                assert_eq!((b.x, b.y), (p.x, p.y));
            }
            if fx == Effect::Into {
                assert!(a.x > mid.x && mid.x >= b.x)
            }
            if fx == Effect::Back {
                assert!(a.x < mid.x && mid.x <= b.x)
            }
        }
    }
    #[test]
    fn interrupted_close_can_be_reopened() {
        let mut m = Motion::default();
        m.begin(Effect::Close);
        assert!(m.closing());
        m.begin(Effect::Open);
        assert!(m.moving() && !m.closing());
        m.reset();
        assert!(!m.moving());
    }
}
