use super::*;
use std::cell::RefCell;
use std::time::{SystemTime, UNIX_EPOCH};

struct Routine {
    random: u64,
    last_clock: u64,
    start: u64,
    span: u64,
    pose: Pose,
    recent: [Pose; 3],
    big_after: u64,
    trip_after: u64,
    nap_after: u64,
    follow: Option<Pose>,
    paired: bool,
}

impl Routine {
    fn new(seed: u64) -> Self {
        Self {
            random: seed | 1,
            last_clock: 0,
            start: 0,
            span: 650,
            pose: Pose::Idle,
            recent: [Pose::Idle; 3],
            big_after: 0,
            trip_after: 11_000,
            nap_after: 43_000,
            follow: None,
            paired: false,
        }
    }

    fn between(&mut self, lo: u64, hi: u64) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        lo + self.random % (hi - lo + 1)
    }

    fn begin_action(&mut self) {
        // Never select a work, approval, or completion gesture spontaneously.
        let mut pool = [
            (Pose::Listen, LISTEN_MS),
            (Pose::Groom, GROOM_MS),
            (Pose::TailTap, TAIL_TAP_MS),
            (Pose::Chase, CHASE_MS),
            (Pose::Bubbles, BUBBLES_MS),
            (Pose::Constellation, CONSTELLATION_MS),
            (Pose::Blossom, BLOSSOM_MS),
            (Pose::Sway, SWAY_MS),
            (Pose::Peek, PEEK_MS),
            (Pose::Hug, HUG_MS),
            (Pose::Heart, HEART_MS),
            (Pose::Drowse, DROWSE_MS),
            (Pose::Stretch, STRETCH_MS),
            (Pose::Wave, WAVE_MS),
            (Pose::Nap, NAP_MS),
            (Pose::Toss, TOSS_MS),
            (Pose::Fly, FLY_MS),
            (Pose::Hop, HOP_MS),
        ];
        let mut count = 0;
        for i in 0..pool.len() {
            let pose = pool[i].0;
            if self.recent.contains(&pose)
                || (self.start < self.big_after && large(pose))
                || (self.start < self.trip_after && matches!(pose, Pose::Fly | Pose::Hop))
                || (self.start < self.nap_after && pose == Pose::Nap)
            {
                continue;
            }
            pool[count] = pool[i];
            count += 1;
        }
        let follow = self
            .follow
            .take()
            .and_then(|next| pool[..count].iter().find(|p| p.0 == next).copied());
        self.paired = follow.is_some();
        (self.pose, self.span) = if let Some(next) = follow {
            next
        } else if self.recent[0] == Pose::Idle && self.start == 650 {
            (Pose::Wave, WAVE_MS)
        } else {
            pool[self.between(0, count as u64 - 1) as usize]
        };
        self.recent.rotate_right(1);
        self.recent[0] = self.pose;
        let end = self.start.saturating_add(self.span);
        if large(self.pose) {
            self.big_after = end.saturating_add(self.between(7800, 13_000));
        }
        if matches!(self.pose, Pose::Fly | Pose::Hop) {
            self.trip_after = end.saturating_add(self.between(20_000, 36_000));
        }
        if self.pose == Pose::Nap {
            self.nap_after = end.saturating_add(self.between(58_000, 110_000));
        }
    }

    // Only one follow-up per scene. The same recent-action and rest filters
    // still apply when we actually start it.
    fn follow_up(&mut self) -> Option<Pose> {
        if self.paired {
            return None;
        }
        let roll = self.between(0, 99);
        match self.pose {
            Pose::Wave if self.recent[1] == Pose::Idle => Some(Pose::Listen),
            Pose::Drowse if roll < 62 && self.start >= self.nap_after => Some(Pose::Nap),
            Pose::Drowse if roll < 78 => Some(Pose::Groom),
            Pose::Nap => Some(if roll < 48 {
                Pose::Stretch
            } else {
                Pose::Groom
            }),
            Pose::Sway if roll < 54 => Some(Pose::TailTap),
            Pose::Listen if roll < 48 => Some(Pose::TailTap),
            Pose::Chase if roll < 57 => Some(Pose::Listen),
            Pose::TailTap if roll < 56 => Some(Pose::Hug),
            Pose::Groom if roll < 33 => Some(Pose::Stretch),
            _ => None,
        }
    }

    fn at(&mut self, ms: u64) -> (Pose, u64) {
        if ms < self.last_clock || ms - self.last_clock > 180_000 {
            // Resume quietly after work or system sleep. Never replay missed actions.
            self.pose = Pose::Idle;
            self.follow = None;
            self.paired = false;
            self.start = ms;
            self.span = self.between(1600, 4400);
            self.big_after = ms.saturating_add(6200);
            self.trip_after = ms.saturating_add(14_000);
            self.nap_after = ms.saturating_add(38_000);
        }
        self.last_clock = ms;
        while ms - self.start >= self.span {
            self.start += self.span;
            if self.pose == Pose::Idle {
                self.begin_action();
            } else {
                self.follow = self.follow_up();
                self.span = match self.between(0, 9) {
                    _ if self.follow.is_some() => self.between(470, 1100),
                    _ if self.paired => self.between(3500, 7300),
                    _ if large(self.pose) => self.between(3700, 7600),
                    0..=2 => self.between(1500, 2900),
                    3..=8 => self.between(3000, 5950),
                    _ => self.between(6800, 11_500),
                };
                self.pose = Pose::Idle;
            }
        }
        (self.pose, ms - self.start)
    }
}

fn large(pose: Pose) -> bool {
    matches!(
        pose,
        Pose::Chase
            | Pose::Blossom
            | Pose::Bubbles
            | Pose::Constellation
            | Pose::Toss
            | Pose::Fly
            | Pose::Hop
            | Pose::Wave
    )
}

pub fn idle(ms: u64) -> (Pose, u64) {
    thread_local! {
        static BEHAVIOR: RefCell<Routine> = RefCell::new(Routine::new(
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64
        ));
    }
    BEHAVIOR.with_borrow_mut(|behavior| behavior.at(ms))
}

pub(super) fn smooth(u: f32) -> f32 {
    let u = u.clamp(0., 1.);
    u * u * (3. - 2. * u)
}

/// Offsets are relative to a stable desktop anchor, measured in window widths.
pub fn travel(pose: Pose, elapsed: u64) -> (f32, f32) {
    let t = elapsed as f32;
    match pose {
        Pose::Fly if (260..3770).contains(&elapsed) => {
            let out = smooth((t - 260.) / 1460.);
            let back = smooth((t - 1930.) / 1840.);
            let lift = smooth((t - 260.) / 1060.) * (1. - smooth((t - 2400.) / 1370.));
            let wingbeat = (t * 0.014).sin();
            (
                -0.92 * (out - back),
                -(0.50 + 0.036 * wingbeat + 0.058 * (t * 0.003).sin()) * lift,
            )
        }
        Pose::Hop if (250..1330).contains(&elapsed) => {
            let u = (t - 250.) / 1080.;
            let h = if u < 0.58 {
                u / 0.58
            } else {
                (u - 0.58) / 0.42
            };
            let height = if u < 0.58 { 0.265 } else { 0.119 };
            let x = if u < 0.58 { smooth(h) } else { 1. - smooth(h) };
            (x * 0.25, -4. * height * h * (1. - h))
        }
        Pose::Peek if (180..2050).contains(&elapsed) => {
            let peek = smooth((t - 180.) / 650.) * (1. - smooth((t - 1430.) / 620.));
            (0.105 * peek, -0.026 * peek)
        }
        _ => (0., 0.),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routine_rests_between_actions_and_avoids_repetition() {
        let mut behavior = Routine::new(133);
        let mut recent = [Pose::Idle; 3];
        let mut last = Pose::Idle;
        let mut starts = Vec::new();
        let mut trip_after = 0;
        for t in (0..420_000).step_by(25) {
            let (pose, step) = behavior.at(t);
            assert_eq!(behavior.at(t), (pose, step));
            if pose != Pose::Idle && pose != last {
                assert_eq!(last, Pose::Idle);
                assert!(!recent.contains(&pose));
                assert!(!matches!(
                    pose,
                    Pose::Type | Pose::Think | Pose::Wait | Pose::Cheer
                ));
                assert!(step < 25);
                if matches!(pose, Pose::Fly | Pose::Hop) {
                    assert!(t >= trip_after);
                    trip_after = t + 19_900;
                }
                recent.rotate_right(1);
                recent[0] = pose;
                starts.push(t);
            }
            last = pose;
        }
        assert_eq!(starts[0], 650);
        assert!(starts.windows(2).any(|p| p[1] - p[0] >= 9000));
        assert_eq!(behavior.at(0), (Pose::Idle, 0));
        assert_eq!(behavior.at(u64::MAX), (Pose::Idle, 0));
    }

    #[test]
    fn paired_actions_pause_and_cancel_when_interrupted() {
        let mut r = Routine::new(743);
        assert_eq!(r.at(650), (Pose::Wave, 0));
        assert_eq!(r.at(650 + WAVE_MS), (Pose::Idle, 0));
        assert_eq!(r.follow, Some(Pose::Listen));
        let then = r.start + r.span;
        assert_eq!(r.at(then), (Pose::Listen, 0));
        assert_eq!(r.at(then + LISTEN_MS), (Pose::Idle, 0));
        assert!(r.follow.is_none());
        r.follow = Some(Pose::TailTap);
        assert_eq!(r.at(0), (Pose::Idle, 0));
        assert!(r.follow.is_none());
    }

    #[test]
    fn trips_return_to_the_exact_home_position() {
        for (pose, duration) in [
            (Pose::Fly, FLY_MS),
            (Pose::Peek, PEEK_MS),
            (Pose::Hop, HOP_MS),
        ] {
            let mut last = (0., 0.);
            assert_eq!(travel(pose, 0), last);
            for t in 1..=duration {
                let (x, y) = travel(pose, t);
                assert!(x.abs() <= 1.2 && y.abs() <= 0.65);
                assert!((last.0 - x).abs() < 0.003 && (last.1 - y).abs() < 0.003);
                last = (x, y);
            }
            assert_eq!(last, (0., 0.));
        }
    }
}
