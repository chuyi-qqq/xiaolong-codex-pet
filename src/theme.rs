//! Only native UI primitives use this palette. Character pixels stay untouched.
use std::cell::Cell;
thread_local! { static NIGHT: Cell<bool> = const { Cell::new(false) }; }

pub(super) fn set(night: bool) {
    NIGHT.set(night)
}
pub(super) fn pick(day: u32, night: u32) -> u32 {
    if NIGHT.get() {
        night
    } else {
        day
    }
}

pub(super) fn surface(c: u32) -> u32 {
    if !NIGHT.get() {
        return c;
    }
    match c {
        0x322051 | 0x432767 | 0x37255d | 0x342453 => 0x090712,
        0xe5dcff | 0xf6f1ff | 0xf5f0ff | 0xf8f5ff => 0x302b49,
        0xfffffe | 0xf8f6ff => 0x211f35,
        0xfffcfd | 0xfffafd => 0x262239,
        0xffedf5 | 0xffeff7 | 0xffecf3 => 0x39273e,
        0xe4d9fb => 0x514371,
        0xffead1 | 0xffecd5 => 0x50382e,
        0xe3edfe => 0x303f62,
        0xd9f7ee => 0x20453f,
        0xffe4ea => 0x53344e,
        0xeeeaf5 => 0x37304c,
        0xfbe5ef | 0xffe9f0 | 0xf7e2ef | 0xfce6ef | 0xf8e3f0 => 0x53344e,
        0xfff1f6 | 0xfff5f6 | 0xf3e7f7 => 0x3c293f,
        0xf6f3ff | 0xfbf6ff | 0xf1edf6 | 0xf2edfc => 0x302d47,
        0xeee8ff | 0xf0eaff | 0xf0ebff | 0xeee6ff | 0xeee7ff | 0xeee8fa | 0xeee9fa | 0xeee5fc
        | 0xeae4f7 | 0xebe6f9 => 0x3d345b,
        0xd2c3eb | 0xc0a4ec | 0xd9ccf3 | 0xe0d1f8 | 0xd5caee => 0x776297,
        0xf3d0dd | 0xf3b8cf | 0xeeb4cf | 0xeebed3 => 0x95607f,
        0xf4dce9 => 0x644363,
        0xe4dcec | 0xe4ddee | 0xe3dcee | 0xe6def4 | 0xe4dbee | 0xe6dff2 | 0xded5f0 | 0xecdff1
        | 0xece7f6 | 0xe6d9ee | 0xded6ed | 0xe0d4ed => 0x514666,
        0xd5cfe2 | 0xeae7f6 | 0xe9e5f2 | 0xe7dff5 | 0xeae5f1 => 0x504762,
        0x685f84 | 0x9b91b1 => 0xc8bfdd,
        0x526fbc => 0xa8caff,
        0x7450b6 | 0x7050bf | 0x8857c7 | 0x8355c2 | 0x905aa1 | 0x926ac8 | 0x8463bb | 0x7752c6 => {
            0xc1a2ff
        }
        0xc34378 | 0xd9598f | 0xcf4d82 | 0xcb427f | 0xb24267 => 0xff96be,
        _ => c,
    }
}

pub(super) fn ink([r, g, b]: [u8; 3]) -> [u8; 3] {
    if !NIGHT.get() {
        return [r, g, b];
    }
    let rgb = match u32::from_be_bytes([0, r, g, b]) {
        0x2a2345 | 0x2d2649 => 0xf6f2ffu32,
        0x554c6f | 0x685f84 => 0xcec6e2,
        0x6444a1 | 0x7050bf => 0xceb4ff,
        0xa33665 | 0xc34378 | 0xb24267 => 0xff9cc6,
        0x126652 => 0x92ebd2,
        0x914d0c | 0x8f4e0d | 0x8e470f => 0xffc47e,
        c => surface(c),
    };
    let [_, r, g, b] = rgb.to_be_bytes();
    [r, g, b]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_palettes_keep_body_and_minor_text_legible() {
        let luma = |rgb: [u8; 3]| {
            let [r, g, b] = rgb.map(|v| {
                let v = v as f32 / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        for night in [false, true] {
            set(night);
            for (bg, fg) in [
                (0xd9f7ee, [18, 102, 82]),
                (0xffe4ea, [163, 54, 101]),
                (0xeeeaf5, [85, 76, 111]),
            ] {
                let [_, r, g, b] = surface(bg).to_be_bytes();
                let a = luma([r, g, b]);
                let b = luma(ink(fg));
                assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
            }
            for bg in [0xfffffe, 0xf8f5ff, 0xffedf5] {
                let [_, r, g, b] = surface(bg).to_be_bytes();
                let a = luma([r, g, b]);
                for color in [[42, 35, 69], [85, 76, 111], [100, 68, 161], [163, 54, 101]] {
                    let b = luma(ink(color));
                    assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5)
                }
            }
        }
        set(false)
    }
}
