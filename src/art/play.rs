//! Short idle performances. Eyes anticipate the movement, the ears and tail
//! respond on their own beats, and each track comes to rest before the end.
use super::{bump, smooth, Pose};

#[derive(Clone, Copy, Default)]
pub(super) struct Acting {
    pub tilt: f32,
    pub lift: f32,
    pub ear: [f32; 2],
    pub tail: f32,
    pub wing: f32,
    pub eyes: [f32; 2],
    pub focus: f32,
    pub blink: f32,
    pub wrist: f32,
    pub reach: f32,
}
impl Acting {
    pub fn at(pose: Pose, t: f32) -> Self {
        let mut a = Self::default();
        let beat = |at, width| bump(t, at, width);
        let hold = |start, attack, end, release| {
            smooth((t - start) / attack) * smooth((end - t) / release)
        };
        match pose {
            Pose::Listen => {
                let first = hold(0.09, 0.12, 1.63, 0.34);
                let second = hold(1.48, 0.14, 3.47, 0.53);
                a.focus = first.max(second);
                a.eyes = [-0.94 * first + 0.86 * second, -0.62 * first - 0.1 * second];
                a.ear = [
                    beat(0.23, 0.17) + 0.69 * beat(0.58, 0.13),
                    beat(1.67, 0.15) + 0.56 * beat(1.97, 0.18),
                ];
                a.tilt = -0.19 * hold(0.26, 0.42, 1.86, 0.49) + 0.15 * hold(1.73, 0.47, 3.54, 0.5);
                a.lift = 7. * beat(0.68, 0.56) + 4. * beat(2.11, 0.52) - 6. * beat(2.84, 0.27);
                a.wing = 0.38 * beat(0.47, 0.36) + 0.63 * beat(2.22, 0.45);
                a.tail = 0.22 * beat(2.49, 0.4) - 0.19 * beat(2.81, 0.28);
                a.blink = beat(1.46, 0.114).max(beat(2.84, 0.164));
            }
            Pose::Groom => {
                a.reach = hold(0.23, 0.53, 2.66, 0.58);
                let rub = beat(0.94, 0.31) + 0.91 * beat(1.5, 0.30) + 0.66 * beat(1.94, 0.22);
                a.wrist = rub;
                a.focus = hold(0.04, 0.22, 2.83, 0.35);
                a.eyes = [-0.70, 0.91];
                a.blink = hold(0.56, 0.16, 2.28, 0.32).max(beat(2.80, 0.13));
                a.tilt = -0.078 * a.reach - 0.054 * rub + 0.08 * beat(2.63, 0.36);
                a.lift = -7. * a.reach + 9. * rub;
                a.ear = [0.76 * beat(1.21, 0.19), 0.69 * beat(2.32, 0.2)];
                a.wing = 0.45 * beat(2.71, 0.44);
            }
            Pose::TailTap => {
                a.focus = hold(0.12, 0.2, 3.57, 0.49);
                a.eyes = [1., 0.85 - 0.64 * beat(1.76, 0.32) - 0.68 * beat(2.62, 0.34)];
                a.reach = hold(0.55, 0.7, 3.16, 0.49);
                let tap = beat(1.4, 0.28) + beat(2.28, 0.31);
                a.wrist = tap;
                a.tail = -0.31 * beat(0.36, 0.35) + 0.18 * beat(0.69, 0.29) - 0.26 * a.reach
                    + 0.62 * beat(1.59, 0.28)
                    + 0.64 * beat(2.47, 0.33)
                    - 0.17 * beat(2.94, 0.26);
                a.tilt = 0.135 * hold(0.3, 0.58, 3.63, 0.7) - 0.06 * tap;
                a.lift = -9. * a.reach - 6. * tap + 7. * beat(2.68, 0.21);
                a.blink = beat(0.46, 0.105).max(beat(2.66, 0.16));
                a.wing = 0.56 * beat(2.72, 0.39);
            }
            _ => (),
        }
        a
    }
}
