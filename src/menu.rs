//! Non-modal popup. All actions are dispatched by the normal desktop message pump.
use super::*;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, SpreadMode,
    Stroke, Transform,
};
const WIDTH: f32 = 340.;
const HEIGHT: f32 = 441.;

pub(super) fn meter(line: &str) -> Option<(&str, u8, &str)> {
    let (label, data) = line.split_once(" 余 ")?;
    let (pct, reset) = data.split_once("% · ")?;
    let pct = pct.parse::<u8>().ok()?;
    (pct <= 100).then_some((label, pct, reset))
}

fn time_left(value: &str) -> String {
    let Some((h, mmss)) = value.split_once(':') else {
        return tr("时间未知", "Unknown").into();
    };
    let Some((m, _)) = mmss.split_once(':') else {
        return tr("时间未知", "Unknown").into();
    };
    match h.parse::<u32>() {
        Ok(hours @ 24..) => tr_format!("{}天 {}时{}分", "{}d {}h {}m", hours / 24, hours % 24, m),
        Ok(_) => value.into(),
        Err(_) => tr("时间未知", "Unknown").into(),
    }
}
const DARK: u32 = 0x2d2649;
const FADE: u32 = 0x685f84;
const VIOLET: u32 = 0x7050bf;
const PINK: u32 = 0xc34378;
pub(super) const CLOSE: u32 = WM_APP + 52;

#[derive(Clone, Copy)]
struct Hit {
    id: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}
// Arrow keys follow the visual grid. Prefer a target in the same row
// or column even if a diagonal neighbour is a little closer.
fn neighbor(hits: &[Hit], current: u32, key: u16) -> Option<u32> {
    let Some(start) = hits.iter().find(|v| v.id == current) else {
        return hits
            .iter()
            .find(|h| !matches!(h.id, 98 | 100))
            .map(|h| h.id);
    };
    let center = |h: &Hit| (h.x + h.w * 0.5, h.y + h.h * 0.5);
    let (x, y) = center(start);
    hits.iter()
        .filter_map(|h| {
            let (u, v) = center(h);
            let (forward, across) = match key {
                VK_LEFT => (x - u, y - v),
                VK_RIGHT => (u - x, y - v),
                VK_UP => (y - v, x - u),
                _ => (v - y, x - u),
            };
            if forward < 1.
                || (matches!(key, VK_LEFT | VK_RIGHT) && across.abs() > 0.46 * (start.h + h.h))
            {
                return None;
            }
            let gap = if matches!(key, VK_UP | VK_DOWN) {
                (across.abs() - (start.w + h.w) * 0.5).max(0.)
            } else {
                across.abs()
            };
            Some((h.id, forward + gap * 3. + across.abs() * 0.17))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|a| a.0)
}
struct Sheet {
    px: Pixmap,
    scale: f32,
    active: u32,
    targets: Vec<Hit>,
}
fn paint(c: u32, alpha: u8) -> Paint<'static> {
    let c = theme::surface(c);
    let mut p = Paint::default();
    p.set_color_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, alpha);
    p
}
fn round([x, y, w, h]: [f32; 4], r: f32) -> tiny_skia::Path {
    let (u, v) = (x + w, y + h);
    let mut b = PathBuilder::new();
    let k = r * 0.448;
    b.move_to(x + r, y);
    b.line_to(u - r, y);
    b.cubic_to(u - k, y, u, y + k, u, y + r);
    b.line_to(u, v - r);
    b.cubic_to(u, v - k, u - k, v, u - r, v);
    b.line_to(x + r, v);
    b.cubic_to(x + k, v, x, v - k, x, v - r);
    b.line_to(x, y + r);
    b.cubic_to(x, y + k, x + k, y, x + r, y);
    b.close();
    b.finish().unwrap()
}
fn arc(center: [f32; 2], r: f32, start: f32, sweep: f32) -> Vec<[f32; 2]> {
    let [x, y] = center;
    (0..=60)
        .map(|i| {
            let a = (start + sweep * i as f32 / 60.).to_radians();
            [x + r * a.cos(), y + r * a.sin()]
        })
        .collect()
}
impl Sheet {
    fn canvas(scale: f32, active: u32) -> Self {
        let mut ui = Self {
            px: Pixmap::new(
                (WIDTH * scale).ceil() as u32,
                (HEIGHT * scale).ceil() as u32,
            )
            .unwrap(),
            scale,
            active,
            targets: Vec::new(),
        };
        for k in (0..11).rev() {
            let d = k as f32;
            ui.boxed(
                [12. - d, 15. - d, 316. + 2. * d, 414. + 2. * d],
                24. + d,
                0x322051,
                (17 - k) as u8,
            );
        }
        ui.boxed(
            [11., 10., 318., 416.],
            24.,
            theme::pick(0xffffff, 0x796699),
            250,
        );
        let stop = |at, c| {
            let [_, r, g, b] = theme::surface(c).to_be_bytes();
            GradientStop::new(at, Color::from_rgba8(r, g, b, 255))
        };
        let shader = LinearGradient::new(
            Point::from_xy(46., -40.),
            Point::from_xy(280., 418.),
            vec![
                stop(0., 0xe5dcff),
                stop(0.33, 0xf8f6ff),
                stop(0.77, 0xfffcfd),
                stop(1., 0xffecf3),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        ui.fill(
            &round([12.5, 11.5, 315., 413.], 23.),
            &Paint {
                shader,
                ..Default::default()
            },
        );
        ui
    }
    fn fill(&mut self, path: &tiny_skia::Path, color: &Paint) {
        self.px.fill_path(
            path,
            color,
            FillRule::Winding,
            Transform::from_scale(self.scale, self.scale),
            None,
        );
    }
    fn boxed(&mut self, rect: [f32; 4], r: f32, c: u32, a: u8) {
        self.fill(&round(rect, r), &paint(c, a))
    }
    fn dot(&mut self, x: f32, y: f32, r: f32, c: u32) {
        self.fill(&PathBuilder::from_circle(x, y, r).unwrap(), &paint(c, 255))
    }
    fn line(&mut self, points: &[[f32; 2]], c: u32, weight: f32) {
        let mut b = PathBuilder::new();
        b.move_to(points[0][0], points[0][1]);
        for [x, y] in points.iter().skip(1) {
            b.line_to(*x, *y)
        }
        self.px.stroke_path(
            &b.finish().unwrap(),
            &paint(c, 255),
            &Stroke {
                width: weight,
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Default::default()
            },
            Transform::from_scale(self.scale, self.scale),
            None,
        );
    }
    fn txt(&mut self, text: &str, x: f32, y: f32, px: f32, bold: bool, c: u32) {
        let s = self.scale;
        panel::text(
            &mut self.px,
            text,
            x * s,
            y * s,
            px * s,
            bold,
            [(c >> 16) as u8, (c >> 8) as u8, c as u8],
        )
    }
    fn star(&mut self, x: f32, y: f32, r: f32, c: u32) {
        let mut b = PathBuilder::new();
        b.move_to(x, y - r);
        b.quad_to(x, y, x + r, y);
        b.quad_to(x, y, x, y + r);
        b.quad_to(x, y, x - r, y);
        b.quad_to(x, y, x, y - r);
        b.close();
        self.fill(&b.finish().unwrap(), &paint(c, 255))
    }
    fn hit(&mut self, id: u32, rect: [f32; 4], r: f32) {
        let [x, y, w, h] = rect;
        self.targets.push(Hit { id, x, y, w, h });
        if id == self.active {
            self.boxed(rect, r, 0xe4d9fb, 224)
        }
    }
    fn ring(&mut self, x: f32, label: &str, percent: u8, wide: bool) {
        let y = 155.;
        let (label, color) = match label {
            "7 天" | "7天" | "周" => (tr("周额度", "Weekly"), PINK),
            "5 小时" => (tr("5 小时", "5h"), VIOLET),
            text => (text, VIOLET),
        };
        let r = if wide { 19. } else { 15. };
        self.line(&arc([x, y], r, -90., 360.), 0xeae7f6, 3.5);
        if percent > 0 {
            self.line(&arc([x, y], r, -90., 3.6 * percent as f32), color, 3.5);
        }
        self.star(x, y, r * 0.42, color);
        let left = x + r + 11.;
        self.txt(
            &tr_format!("{label}剩余", "{label}"),
            left,
            y - 19.,
            12.,
            false,
            FADE,
        );
        self.txt(
            &tr_format!("{percent}%", "{percent}% left"),
            left,
            y - 3.,
            if english() {
                if wide {
                    18.
                } else {
                    16.
                }
            } else if wide {
                21.
            } else {
                18.
            },
            true,
            color,
        )
    }
    fn back(&mut self, title: &str, subtitle: &str) {
        self.hit(100, [24., 25., 40., 42.], 15.);
        self.line(&[[48., 38.], [41., 45.], [48., 52.]], VIOLET, 2.4);
        self.txt(title, 74., 27., 19., true, DARK);
        self.txt(subtitle, 74., 55., 12., false, FADE);
        self.close();
    }
    fn close(&mut self) {
        self.hit(98, [279., 24., 34., 34.], 16.);
        self.line(&[[292., 37.], [301., 46.]], FADE, 1.65);
        self.line(&[[301., 37.], [292., 46.]], FADE, 1.65);
    }
    fn switch(&mut self, y: f32, on: bool) {
        self.boxed(
            [258., y - 10., 36., 20.],
            10.,
            if on { 0x865bd1 } else { 0xd5cfe2 },
            255,
        );
        self.dot(if on { 284. } else { 268. }, y, 7., 0xffffff)
    }
    fn row(&mut self, id: u32, y: f32, label: &str, on: Option<bool>) {
        self.row_hit(id, y, label, on, 38.);
    }
    fn row_hit(&mut self, id: u32, y: f32, label: &str, on: Option<bool>, height: f32) {
        self.hit(id, [26., y - height / 2., 288., height], 11.);
        self.txt(label, 45., y - 7., 14., false, DARK);
        if let Some(enabled) = on {
            self.switch(y, enabled)
        } else {
            self.line(&[[284., y - 4.], [288., y], [284., y + 4.]], 0x9b91b1, 1.5)
        }
    }
    fn home(&mut self, p: &Prefs, face: &Pixmap, mood: Mood, lines: &[String], task: &str) {
        self.dot(61., 54., 31., theme::pick(0xffffff, 0xa28bca));
        self.dot(61., 54., 28.5, 0xf8e3f0);
        let s = self.scale;
        let z = s * 63. / face.width() as f32;
        self.px.draw_pixmap(
            0,
            0,
            face.as_ref(),
            &tiny_skia::PixmapPaint {
                quality: tiny_skia::FilterQuality::Bicubic,
                ..Default::default()
            },
            Transform::from_row(z, 0., 0., z, 30. * s, 21. * s),
            None,
        );
        self.txt(
            tr("小珑", "XiaoLong"),
            105.,
            31.,
            if english() { 17. } else { 20. },
            true,
            DARK,
        );
        if !english() {
            self.star(158., 39., 5., 0xe6a64a);
            self.star(165., 45., 3., 0xc29ee6);
        }
        self.boxed([201., 27., 69., 28.], 12., 0xeee8fa, 235);
        self.hit(54, [201., 27., 69., 28.], 12.);
        self.line(&[[212., 38.], [216., 42.], [220., 38.]], VIOLET, 1.65);
        self.line(&[[212., 45.], [220., 45.]], VIOLET, 1.4);
        self.txt(tr("收起", "Hide"), 228., 35., 12., true, VIOLET);
        let msg = match mood {
            Mood::Idle if p.lively => tr("自在玩耍中", "At play"),
            Mood::Idle => tr("安静陪伴中", "By your side"),
            Mood::Working => tr("正在敲键盘", "Typing"),
            Mood::Thinking => tr("正在思考", "Thinking"),
            Mood::Approval => tr("等你确认", "Needs approval"),
            Mood::Done => tr("本轮已结束", "Turn ended"),
            Mood::Error => tr("请求遇到问题", "Request error"),
            Mood::Unknown => tr("状态待确认", "Status unknown"),
            Mood::Interrupted => tr("本轮已暂停", "Paused"),
        };
        self.txt(
            if task.is_empty() || task == "暂无任务" {
                msg
            } else {
                status(task)
            },
            106.,
            60.,
            12.5,
            false,
            FADE,
        );
        let lock = [221., 59., 91., 26.];
        self.boxed(lock, 12., if p.private { 0xfad9e8 } else { 0xeee8fa }, 235);
        self.hit(58, lock, 12.);
        let ink = if p.private { 0xb83368 } else { VIOLET };
        self.line(
            &arc([237., 70.], 3.5, 180., if p.private { 180. } else { 136. }),
            ink,
            1.5,
        );
        self.boxed([231.5, 70., 11., 7.5], 2., ink, 255);
        self.txt(tr("隐私模式", "Privacy"), 249., 65., 12., true, ink);
        self.close();
        self.boxed([28., 97., 284., 98.], 17., 0xded5f0, 170);
        self.boxed(
            [28., 95., 284., 98.],
            17.,
            theme::pick(0xffffff, 0x39334f),
            235,
        );
        if p.private {
            self.dot(68., 144., 24., 0xeee8fa);
            self.line(
                &[
                    [56., 136.],
                    [68., 130.],
                    [80., 136.],
                    [79., 146.],
                    [75., 153.],
                    [68., 158.],
                    [61., 153.],
                    [57., 146.],
                    [56., 136.],
                ],
                VIOLET,
                2.,
            );
            self.line(&[[63., 144.], [67., 148.], [74., 139.]], VIOLET, 2.);
            self.txt(
                tr("隐私模式已开启", "Privacy mode is on"),
                105.,
                120.,
                16.,
                true,
                DARK,
            );
            self.txt(
                tr("已隐藏会话名、额度和用量", "Names and usage are hidden"),
                105.,
                149.,
                12.,
                false,
                FADE,
            );
        } else {
            self.hit(1, [28., 95., 284., 98.], 17.);
            let first = lines
                .first()
                .map(String::as_str)
                .unwrap_or(tr("正在读取用量", "Reading usage…"));
            let token = lines.get(1).map(String::as_str).unwrap_or("");
            let detail = lines.get(2).map(String::as_str).unwrap_or("");
            self.txt(&heading(first), 44., 109., 12.5, true, FADE);
            self.line(&[[284., 111.], [288., 115.], [284., 119.]], FADE, 1.5);
            match (meter(token), meter(detail)) {
                (Some((short, a, _)), Some((long, b, _))) => {
                    self.line(&[[162., 137.], [162., 173.]], 0xece7f6, 1.);
                    self.ring(62., short, a, false);
                    self.ring(193., long, b, false);
                }
                (Some((label, pct, remaining)), _) | (None, Some((label, pct, remaining))) => {
                    self.ring(66., label, pct, true);
                    self.line(&[[177., 137.], [177., 173.]], 0xece7f6, 1.);
                    self.txt(tr("距离重置", "Resets in"), 195., 136., 12., false, FADE);
                    self.txt(&time_left(remaining), 195., 155., 14., true, DARK);
                }
                _ => {
                    let mut text;
                    let shown = if english() && token.ends_with(" Token") {
                        text = token.trim_end_matches(" Token").to_string();
                        text.push_str(if text == "1" { " token" } else { " tokens" });
                        text.as_str()
                    } else {
                        token
                    };
                    self.txt(
                        shown,
                        44.,
                        133.,
                        if english() && shown.len() > 23 {
                            13.
                        } else {
                            17.
                        },
                        true,
                        VIOLET,
                    );
                    self.txt(detail, 44., 161., 12., false, FADE);
                }
            }
        }
        for (i, (id, name)) in [
            (101, tr("动作与陪伴", "Activities")),
            (102, tr("外观与大小", "Appearance")),
            (103, tr("Codex 联动", "Codex")),
            (104, tr("桌面与常驻", "Desktop")),
        ]
        .iter()
        .enumerate()
        {
            let y = 213. + i as f32 * 35.;
            self.hit(*id, [26., y - 17., 288., 34.], 11.);
            let c = [0xcf4d82, 0x8355c2, 0x526fbc, 0x905aa1][i];
            self.boxed(
                [39., y - 13., 27., 27.],
                9.,
                [0xfce6ef, 0xeee5fc, 0xe3edfe, 0xf3e7f7][i],
                255,
            );
            match i {
                0 => {
                    self.star(51., y, 8., c);
                    self.star(59., y - 5., 3., c)
                }
                1 => {
                    self.line(&[[45., y - 3.], [60., y - 3.]], c, 1.55);
                    self.line(&[[45., y + 4.], [60., y + 4.]], c, 1.55);
                    self.dot(49., y - 3., 2.65, c);
                    self.dot(56., y + 4., 2.65, c)
                }
                2 => {
                    self.line(&[[47., y - 4.], [51., y], [47., y + 4.]], c, 1.8);
                    self.line(&[[53., y + 4.], [59., y + 4.]], c, 1.8)
                }
                _ => {
                    self.line(&arc([52., y], 6., 0., 360.), c, 1.65);
                    self.dot(52., y, 2., c);
                    for (x, dy) in [(0., 8.), (0., -8.), (8., 0.), (-8., 0.)] {
                        self.line(
                            &[[52. + x, y + dy], [52. + x * 0.65, y + dy * 0.65]],
                            c,
                            1.5,
                        )
                    }
                }
            }
            self.txt(name, 79., y - 7., 14., true, DARK);
            if i == 3 {
                self.txt(
                    if p.topmost {
                        tr("已置顶", "On top")
                    } else {
                        tr("跟随窗口", "Normal")
                    },
                    217.,
                    y - 6.,
                    12.,
                    false,
                    FADE,
                )
            }
            if i == 1 {
                self.txt(&format!("{} px", p.scale), 222., y - 6., 12., false, FADE)
            }
            self.line(&[[284., y - 4.], [288., y], [284., y + 4.]], 0x9b91b1, 1.5);
        }
        self.boxed([30., 339., 280., 32.], 12., 0xebe6f9, 185);
        for (i, (lang, caption)) in [
            (Language::System, tr("跟随系统", "System")),
            (Language::Zh, "简体中文"),
            (Language::En, "English"),
        ]
        .iter()
        .enumerate()
        {
            let x = 33. + i as f32 * 92.;
            let selected = p.language == *lang;
            let id = 70 + i as u32;
            let rect = [x, 342., 90., 26.];
            if selected {
                self.boxed(rect, 10., 0x8057c8, 255);
            }
            self.hit(id, rect, 10.);
            let offset = match i {
                2 => 24.,
                0 if english() => 23.,
                _ => 20.,
            };
            self.txt(
                caption,
                x + offset,
                349.,
                12.5,
                true,
                if selected && self.active != id {
                    0xffffff
                } else {
                    DARK
                },
            );
        }

        for (i, (id, title)) in [
            (
                4,
                if p.mute {
                    tr("已静音", "Muted")
                } else {
                    tr("有声音", "Sound on")
                },
            ),
            (
                5,
                if p.locked {
                    tr("已穿透", "Unlock")
                } else {
                    tr("鼠标穿透", "Click-through")
                },
            ),
            (99, tr("退出", "Quit")),
        ]
        .iter()
        .enumerate()
        {
            let x = [27., 121., 225.][i];
            let y = 395.;
            self.hit(*id, [x, 377., if i == 1 { 99. } else { 86. }, 35.], 12.);
            let col = if i == 2 { 0xb24267 } else { FADE };
            match i {
                0 => {
                    self.line(
                        &[
                            [x + 10., y - 2.],
                            [x + 13., y - 2.],
                            [x + 17., y - 6.],
                            [x + 17., y + 6.],
                            [x + 13., y + 2.],
                            [x + 10., y + 2.],
                            [x + 10., y - 2.],
                        ],
                        col,
                        1.35,
                    );
                    if p.mute {
                        self.line(&[[x + 20., y - 2.], [x + 24., y + 2.]], col, 1.4);
                        self.line(&[[x + 24., y - 2.], [x + 20., y + 2.]], col, 1.4)
                    } else {
                        self.line(&arc([x + 17., y], 6., -45., 90.), col, 1.5)
                    }
                }
                1 => self.line(
                    &[
                        [x + 11., y - 6.],
                        [x + 15., y + 6.],
                        [x + 18., y + 2.],
                        [x + 23., y],
                        [x + 11., y - 6.],
                    ],
                    col,
                    1.55,
                ),
                _ => {
                    self.line(&arc([x + 22., y], 6., -50., 280.), col, 1.65);
                    self.line(&[[x + 22., y - 7.], [x + 22., y]], col, 1.5)
                }
            }
            self.txt(
                title,
                x + if i == 2 {
                    37.
                } else if english() {
                    26.
                } else {
                    31.
                },
                y - 6.,
                if english() { 11.5 } else { 12.5 },
                true,
                col,
            )
        }
    }

    fn page(&mut self, tab: u32, p: &Prefs, watch: bool) {
        match tab {
            101 => {
                self.back(
                    tr("动作与陪伴", "Activities"),
                    tr(
                        "待机时，挥过龙角或悬停在爱心尾尖",
                        "Wave above horns or hover over tail",
                    ),
                );
                self.row(
                    25,
                    98.,
                    tr("日常自主动作", "Idle animations"),
                    Some(p.lively),
                );
                self.row(
                    29,
                    136.,
                    tr("允许自主移动与飞行", "Roam and fly"),
                    Some(p.roam),
                );
                self.boxed([35., 161., 270., 37.], 12., 0x815ccb, 255);
                self.hit(3, [35., 161., 270., 37.], 12.);
                self.txt(
                    tr("播放一轮动作", "Play all animations"),
                    125.,
                    172.,
                    15.,
                    true,
                    if self.active == 3 { VIOLET } else { 0xffffff },
                );
                for (i, (id, s)) in [
                    (64, tr("侧耳听", "Listen")),
                    (65, tr("揉揉脸", "Face rub")),
                    (66, tr("逗尾巴", "Tail tap")),
                    (56, tr("追泡泡", "Bubbles")),
                    (57, tr("画星座", "Starlight")),
                    (49, tr("吹樱花", "Petals")),
                    (41, tr("飞一圈", "Fly")),
                    (42, tr("玩星星", "Star toss")),
                    (48, tr("追蝴蝶", "Butterfly")),
                    (47, tr("跳一跳", "Hop")),
                    (44, tr("晃晃脚", "Swing")),
                    (46, tr("躲猫猫", "Peekaboo")),
                    (37, tr("挥挥手", "Wave")),
                    (38, tr("抱尾巴", "Tail hug")),
                    (39, tr("伸懒腰", "Stretch")),
                    (45, tr("打哈欠", "Yawn")),
                    (40, tr("打瞌睡", "Nap")),
                    (36, tr("摸摸头", "Head pat")),
                    (30, tr("想一想", "Think")),
                    (31, tr("敲键盘", "Type")),
                    (32, tr("捧星星", "Hold star")),
                    (33, tr("庆祝啦", "Cheer")),
                    (35, tr("拎起来", "Lift")),
                    (43, tr("比个心", "Heart")),
                ]
                .iter()
                .enumerate()
                {
                    let x = 34. + (i % 3) as f32 * 92.;
                    let y = 204. + (i / 3) as f32 * 26.8;
                    self.boxed(
                        [x, y, 86., 24.8],
                        10.,
                        if i < 6 { 0xf7e2ef } else { 0xebe6f9 },
                        190,
                    );
                    self.hit(*id, [x, y, 86., 24.8], 10.);
                    self.star(
                        x + 14.,
                        y + 13.,
                        4.,
                        if i < 6 { 0xd9598f } else { 0x926ac8 },
                    );
                    self.txt(
                        s,
                        x + if english() { 21. } else { 26. },
                        y + 5.5,
                        if english() { 12. } else { 13.5 },
                        false,
                        DARK,
                    );
                }
            }
            102 => {
                self.back(
                    tr("外观与大小", "Appearance"),
                    tr("调整桌面占用与互动方式", "Size, theme and custom art"),
                );
                self.txt(tr("显示尺寸", "Size"), 42., 94., 13., true, FADE);
                for (i, n) in SIZES.iter().enumerate() {
                    let x = 37. + i as f32 * 54.;
                    let selected = p.scale == *n;
                    self.boxed(
                        [x, 120., 49., 34.],
                        11.,
                        if selected { 0x8057c8 } else { 0xeae4f7 },
                        255,
                    );
                    self.hit(10 + i as u32, [x, 120., 49., 34.], 11.);
                    self.txt(
                        &n.to_string(),
                        x + 12.,
                        130.,
                        14.,
                        true,
                        if selected && self.active != i as u32 + 10 {
                            0xffffff
                        } else {
                            DARK
                        },
                    )
                }
                self.row(
                    6,
                    179.,
                    tr("靠边探头", "Peek from screen edges"),
                    Some(p.edge),
                );
                self.row(55, 217., tr("月夜模式", "Night mode"), Some(p.night));
                self.txt(tr("龙娘皮肤", "Skin"), 42., 242., 13., true, FADE);
                for (i, s) in [
                    tr("月白樱花", "Moon blossom"),
                    tr("内置矢量版", "Vector"),
                    tr("自定义皮肤", "Custom"),
                ]
                .iter()
                .enumerate()
                {
                    self.row(20 + i as u32, 280. + i as f32 * 38., s, None);
                    if p.skin as usize == i {
                        self.txt(
                            tr("使用中", "Active"),
                            221.,
                            274. + i as f32 * 38.,
                            12.,
                            true,
                            VIOLET,
                        )
                    }
                }
                self.row(23, 395., tr("打开皮肤目录", "Open skin folder"), None);
            }
            104 => {
                self.back(
                    tr("桌面与常驻", "Desktop"),
                    tr(
                        "收起后，左击托盘图标即可恢复",
                        "Click the tray icon to bring me back",
                    ),
                );
                self.row(
                    50,
                    101.,
                    tr("保持窗口置顶", "Always on top"),
                    Some(p.topmost),
                );
                self.row(
                    51,
                    141.,
                    if !p.avoid_fullscreen {
                        tr("全屏时 · 保持原样", "Full screen · Unchanged")
                    } else if p.fade_fullscreen {
                        tr("全屏时 · 淡显穿透", "Full screen · Fade and pass clicks")
                    } else {
                        tr("全屏时 · 自动隐藏", "Full screen · Hide")
                    },
                    None,
                );
                self.row(52, 181., tr("节能动画", "Save power"), Some(p.eco));
                self.line(&[[39., 207.], [297., 207.]], 0xe6def4, 1.);
                self.txt(tr("角色不透明度", "Opacity"), 44., 225., 14., true, DARK);
                self.txt(
                    tr("靠近时恢复清晰", "Full on hover"),
                    205.,
                    226.,
                    11.,
                    false,
                    FADE,
                );
                for (i, level) in desktop::OPACITY.iter().enumerate() {
                    let id = 60 + i as u32;
                    let x = 38. + i as f32 * 67.;
                    let selected = p.opacity == *level;
                    let rect = [x, 255., 61., 33.];
                    self.boxed(rect, 11., if selected { 0x8057c8 } else { 0xeee9fa }, 255);
                    self.hit(id, rect, 11.);
                    self.txt(
                        &format!("{level}%"),
                        x + if *level == 100 { 11. } else { 15. },
                        265.,
                        13.,
                        true,
                        if selected && self.active != id {
                            0xffffff
                        } else {
                            DARK
                        },
                    );
                }
                self.row(
                    59,
                    312.,
                    tr("游戏模式 · 本次运行", "Game mode · This session"),
                    Some(p.game),
                );
                self.row(7, 352., tr("回到主屏幕", "Return to main screen"), None);
                self.row(54, 392., tr("收进托盘", "Hide in tray"), None);
            }
            _ => {
                let subtitle = if p.sidebar && !(p.local && p.titles_enabled()) {
                    tr(
                        "核对已暂停 · 检查读取与隐私设置",
                        "Checks paused · Check privacy",
                    )
                } else {
                    tr(
                        "仅读取本机状态，无需登录",
                        "Local status · No extra sign-in",
                    )
                };
                self.back(tr("Codex 联动", "Codex"), subtitle);
                let rows = [
                    (9, tr("随 Codex 启动", "Launch with Codex"), Some(watch)),
                    (
                        73,
                        tr("随 Codex 退出", "Quit with Codex"),
                        Some(p.quit_with_codex),
                    ),
                    (
                        26,
                        tr("读取近期任务与用量", "Read recent tasks and usage"),
                        Some(p.local),
                    ),
                    (
                        74,
                        tr("侧栏与后台核对", "Sidebar and background"),
                        Some(p.sidebar),
                    ),
                    (
                        27,
                        tr("头顶显示剩余额度", "Show quota above pet"),
                        Some(p.show_quota),
                    ),
                    (
                        28,
                        tr("头顶显示任务状态", "Show status above pet"),
                        Some(p.show_task),
                    ),
                    (
                        53,
                        tr("显示任务会话名", "Show session names"),
                        Some(p.show_names),
                    ),
                    (1, tr("额度与 Token 用量", "Quota and token usage"), None),
                    (2, tr("刷新用量", "Refresh usage"), None),
                    (8, tr("打开 Codex", "Open Codex"), None),
                ];
                for (i, (id, label, state)) in rows.into_iter().enumerate() {
                    let y = 89. + i as f32 * 35.;
                    if matches!(id, 27 | 1) {
                        self.line(&[[39., y - 17.5], [297., y - 17.5]], 0xe6def4, 1.);
                    }
                    self.row_hit(id, y, label, state, 34.);
                }
            }
        }
    }
}
unsafe extern "system" fn popup_proc(h: HWND, m: u32, a: usize, b: isize) -> isize {
    match m {
        WM_CLOSE | WM_CANCELMODE | WM_KILLFOCUS => {
            PostMessageW(h, CLOSE, 0, 0);
            0
        }
        WM_ACTIVATE if a & 0xffff == 0 => {
            PostMessageW(h, CLOSE, 0, 0);
            0
        }
        _ => DefWindowProcW(h, m, a, b),
    }
}

pub(super) struct Popup {
    pub hwnd: HWND,
    tab: u32,
    selected: u32,
    pressed: u32,
    hits: Vec<Hit>,
    scale: f32,
    face: Pixmap,
    position: POINT,
    active: bool,
    watch: bool,
    stamp: Instant,
    view: Vec<String>,
    task: String,
    mood: Mood,
    image: Option<Surface>,
    motion: motion::Motion,
    animate: bool,
}
fn portrait() -> Pixmap {
    Pixmap::decode_png(include_bytes!(concat!(env!("OUT_DIR"), "/face.png"))).unwrap()
}
fn coords(m: isize, s: f32) -> (f32, f32) {
    ((m as i16) as f32 / s, ((m >> 16) as i16) as f32 / s)
}
impl Popup {
    pub fn new(owner: HWND) -> Self {
        let hwnd = unsafe {
            let class = windows_sys::w!("XiaoLong.Menu.02");
            let module = GetModuleHandleW(null());
            RegisterClassW(&WNDCLASSW {
                lpszClassName: class,
                hInstance: module,
                lpfnWndProc: Some(popup_proc),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            });
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class,
                w(tr("小珑 · 菜单", "XiaoLong · Menu")).as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                owner,
                null_mut(),
                module,
                null(),
            )
        };
        Self {
            hwnd,
            tab: 100,
            selected: 0,
            pressed: 0,
            hits: vec![],
            scale: 1.,
            face: portrait(),
            position: POINT::default(),
            active: false,
            watch: false,
            stamp: Instant::now(),
            view: vec![],
            task: String::new(),
            mood: Mood::Idle,
            image: None,
            motion: motion::Motion::default(),
            animate: true,
        }
    }
    pub fn is_open(&self) -> bool {
        self.active
    }
    pub fn open(
        &mut self,
        p: &Prefs,
        pet: RECT,
        dpi: u32,
        snap: bridge::Snapshot,
        from_tray: bool,
    ) {
        if self.hwnd.is_null() {
            return;
        }
        if self.active {
            self.hide();
            return;
        }
        self.selected = 0;
        self.pressed = 0;
        self.tab = 100;
        self.active = true;
        self.animate = !p.eco && motion::enabled();
        self.motion.reset();
        toggle_pass(self.hwnd, false);
        self.view = snap.lines;
        self.task = snap.task;
        self.mood = snap.mood;
        self.watch = launch::login_watch_enabled();
        let c = cursor();
        let work = screen(c);
        let w = work.right - work.left;
        let h = work.bottom - work.top;
        let mut monitor_dpi = dpi;
        if from_tray {
            let mut y = dpi;
            unsafe {
                GetDpiForMonitor(
                    MonitorFromPoint(c, MONITOR_DEFAULTTONEAREST),
                    MDT_EFFECTIVE_DPI,
                    &mut monitor_dpi,
                    &mut y,
                );
            }
        }
        self.scale = (monitor_dpi as f32 / 96.)
            .min((h - 4) as f32 / HEIGHT)
            .min((w - 4) as f32 / WIDTH)
            .max(0.55);
        let sw = (WIDTH * self.scale).ceil() as i32;
        let sh = (HEIGHT * self.scale).ceil() as i32;
        let (x, y) = if from_tray {
            (c.x - sw / 2, c.y - sh + 10)
        } else {
            let x = if pet.left - sw >= work.left {
                pet.left - sw + 10
            } else {
                pet.right - 10
            };
            (x, pet.bottom - sh + 4)
        };
        self.position = POINT {
            x: x.clamp(work.left, (work.right - sw).max(work.left)),
            y: y.clamp(work.top, (work.bottom - sh).max(work.top)),
        };
        if self.animate {
            self.motion.begin(motion::Effect::Open);
        }
        self.draw(p);
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
            SetFocus(self.hwnd);
        }
    }
    pub fn moving(&self) -> bool {
        self.motion.moving()
    }
    fn dismiss(&mut self) {
        if self.animate && self.image.is_some() {
            self.active = false;
            self.pressed = 0;
            toggle_pass(self.hwnd, true);
            self.motion.begin(motion::Effect::Close);
        } else {
            self.hide()
        }
    }
    pub fn tick(&mut self) {
        let (pt, a) = self.motion.frame(self.position, self.scale);
        if !self.active && !self.moving() {
            self.hide();
            return;
        }
        if let Some(s) = &self.image {
            s.display_alpha(self.hwnd, pt, a);
        }
    }
    pub fn hide(&mut self) {
        if self.active || self.image.is_some() {
            self.motion.reset();
            self.image = None;
            self.active = false;
            self.pressed = 0;
            self.selected = 0;
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
    pub fn update(&mut self, p: &Prefs, snap: &bridge::Snapshot) {
        if self.active && self.tab == 100 && self.stamp.elapsed().as_millis() >= 800 {
            self.stamp = Instant::now();
            if self.mood != snap.mood || self.view != snap.lines || self.task != snap.task {
                self.view.clone_from(&snap.lines);
                self.task.clone_from(&snap.task);
                self.mood = snap.mood;
                self.draw(p)
            }
        }
    }
    pub fn refresh_content(&mut self, snap: bridge::Snapshot) {
        self.mood = snap.mood;
        self.view = snap.lines;
        self.task = snap.task;
        unsafe {
            SetWindowTextW(self.hwnd, w(tr("小珑 · 菜单", "XiaoLong · Menu")).as_ptr());
        }
    }
    pub fn redraw(&mut self, p: &Prefs) {
        if self.active {
            if p.eco {
                self.motion.reset();
            }
            self.animate = !p.eco && motion::enabled();
            self.draw(p)
        }
    }
    fn draw(&mut self, p: &Prefs) {
        let mut skin = Sheet::canvas(self.scale, self.selected);
        if self.tab == 100 {
            skin.home(p, &self.face, self.mood, &self.view, &self.task)
        } else {
            skin.page(self.tab, p, self.watch)
        }
        self.hits = skin.targets;
        if let Ok(surface) = Surface::rectangular(skin.px.width(), skin.px.height()) {
            surface.upload(&skin.px);
            self.image = Some(surface);
            self.tick();
        }
    }
    fn id_at(&self, param: isize) -> u32 {
        let (x, y) = coords(param, self.scale);
        self.hits
            .iter()
            .find(|h| x >= h.x && y >= h.y && x < h.x + h.w && y < h.y + h.h)
            .map_or(0, |h| h.id)
    }
    pub fn event(&mut self, m: &MSG, p: &Prefs) -> Option<u32> {
        if !self.active {
            return None;
        }
        let action = match m.message {
            CLOSE => 98,
            WM_MOUSEMOVE => {
                let id = self.id_at(m.lParam);
                if id != self.selected {
                    self.selected = id;
                    self.draw(p)
                }
                unsafe {
                    SetCursor(LoadCursorW(
                        null_mut(),
                        if id != 0 { IDC_HAND } else { IDC_ARROW },
                    ));
                }
                return None;
            }
            WM_LBUTTONDOWN => {
                self.pressed = self.id_at(m.lParam);
                return None;
            }
            WM_LBUTTONUP => {
                let id = self.id_at(m.lParam);
                if id != std::mem::take(&mut self.pressed) || id == 0 {
                    return None;
                }
                id
            }
            WM_RBUTTONUP => {
                if self.tab == 100 {
                    98
                } else {
                    100
                }
            }
            WM_KEYDOWN => match m.wParam as u16 {
                VK_ESCAPE => 98,
                VK_BACK => 100,
                key @ (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) => {
                    if let Some(id) = neighbor(&self.hits, self.selected, key) {
                        self.selected = id;
                        self.draw(p);
                        return None;
                    } else if key == VK_LEFT && self.tab != 100 {
                        100
                    } else if key == VK_RIGHT && (101..=104).contains(&self.selected) {
                        self.selected
                    } else {
                        return None;
                    }
                }
                VK_TAB => {
                    let reverse = unsafe { GetKeyState(VK_SHIFT.into()) < 0 };
                    let len = self.hits.len();
                    if len == 0 {
                        return None;
                    }
                    let at = self
                        .hits
                        .iter()
                        .position(|v| v.id == self.selected)
                        .unwrap_or(if reverse { 0 } else { len - 1 });
                    let next = if reverse {
                        (at + len - 1) % len
                    } else {
                        (at + 1) % len
                    };
                    self.selected = self.hits[next].id;
                    self.draw(p);
                    return None;
                }
                VK_RETURN | VK_SPACE => self.selected,
                _ => return None,
            },
            _ => return None,
        };
        match action {
            0 => None,
            98 => {
                self.dismiss();
                None
            }
            100..=104 => {
                if action != self.tab && self.animate && !p.eco {
                    self.motion.begin(if action == 100 {
                        motion::Effect::Back
                    } else {
                        motion::Effect::Into
                    })
                }
                self.selected = if action == 100 && m.message == WM_KEYDOWN && self.tab != 100 {
                    self.tab
                } else {
                    0
                };
                self.tab = action;
                self.draw(p);
                None
            }
            4 | 6 | 25..=29 | 50..=53 | 55 | 58..=63 | 70..=74 => Some(action),
            _ => {
                self.hide();
                Some(action)
            }
        }
    }
}
impl Drop for Popup {
    fn drop(&mut self) {
        if !self.hwnd.is_null() {
            unsafe {
                DestroyWindow(self.hwnd);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_uses_only_observed_values() {
        assert!(meter("5 小时 · 未提供").is_none());
        assert_eq!(
            meter("7 天 余 75% · 48:30:00"),
            Some(("7 天", 75, "48:30:00"))
        );
        assert_eq!(time_left("48:30:00"), "2天 0时30分");
        assert_eq!(time_left("0:01:10"), "0:01:10");
    }
    #[test]
    fn page_navigation_and_switches_do_not_close_the_menu() {
        let mut popup = Popup::new(null_mut());
        let mut p = Prefs::default();
        popup.active = true;
        popup.animate = false;
        popup.draw(&p);
        let click = |popup: &mut Popup, id: u32, p: &Prefs| {
            let h = popup.hits.iter().find(|v| v.id == id).unwrap();
            let mut m = MSG {
                message: WM_LBUTTONDOWN,
                lParam: (((h.y + h.h / 2.) as isize) << 16) | ((h.x + h.w / 2.) as isize),
                ..Default::default()
            };
            assert_eq!(popup.event(&m, p), None);
            m.message = WM_LBUTTONUP;
            popup.event(&m, p)
        };
        for enabled in [true, false] {
            assert_eq!(click(&mut popup, 58, &p), Some(58));
            p.private = enabled;
            popup.redraw(&p);
            assert!(popup.active);
            assert_eq!(popup.hits.iter().any(|h| h.id == 1), !enabled);
        }
        for id in [72, 71, 70] {
            assert_eq!(click(&mut popup, id, &p), Some(id));
            assert!(popup.active);
        }
        for _ in 0..3 {
            assert_eq!(click(&mut popup, 104, &p), None);
            assert_eq!(popup.tab, 104);
            for id in [50, 51, 52, 59, 60, 61, 62, 63] {
                assert_eq!(click(&mut popup, id, &p), Some(id));
                assert!(popup.active);
            }
            assert_eq!(click(&mut popup, 100, &p), None);
            assert_eq!(click(&mut popup, 103, &p), None);
            assert_eq!(click(&mut popup, 74, &p), Some(74));
            assert_eq!(click(&mut popup, 73, &p), Some(73));
            p.quit_with_codex = !p.quit_with_codex;
            popup.redraw(&p);
            assert!(popup.active);
            assert_eq!(click(&mut popup, 27, &p), Some(27));
            p.show_quota = !p.show_quota;
            popup.redraw(&p);
            assert_eq!(click(&mut popup, 28, &p), Some(28));
            assert!(popup.active);
            click(&mut popup, 100, &p);
        }
        assert_eq!(click(&mut popup, 54, &p), Some(54));
        assert!(!popup.active);
    }
    #[test]
    fn direction_keys_follow_the_activity_grid() {
        let mut sheet = Sheet::canvas(1.5, 0);
        sheet.page(101, &Prefs::default(), true);
        let nav = |id, key| neighbor(&sheet.targets, id, key);
        assert_eq!(nav(65, VK_DOWN), Some(57));
        assert_eq!(nav(49, VK_UP), Some(66));
        assert_eq!(nav(56, VK_RIGHT), Some(57));
        assert_eq!(nav(57, VK_DOWN), Some(42));
        assert_eq!(nav(42, VK_UP), Some(57));
        assert_eq!(nav(57, VK_LEFT), Some(56));
        assert_eq!(nav(56, VK_LEFT), None);
        assert_eq!(nav(43, VK_DOWN), None);
    }
    #[test]
    fn no_overlapping_menu_rows() {
        if std::env::var_os("XL_EN").is_some() {
            Language::En.apply();
        }
        let p = Prefs {
            night: std::env::var_os("XL_NIGHT").is_some(),
            private: std::env::var_os("XL_PRIVATE").is_some(),
            language: if english() {
                Language::En
            } else {
                Language::Zh
            },
            ..Prefs::default()
        };
        theme::set(p.night);
        let portrait = portrait();
        for page in 100..=104 {
            let mut sheet = Sheet::canvas(1.5, 0);
            if page == 100 {
                sheet.home(
                    &p,
                    &portrait,
                    Mood::Idle,
                    &["Codex 快照 · 刚刚".into(), "7 天 余 75% · 48:30:00".into()],
                    "任务已完成",
                );
            } else {
                sheet.page(page, &p, true)
            }
            if page == 100 {
                assert!(sheet.targets.iter().any(|h| h.id == 58));
                assert_eq!(sheet.targets.iter().any(|h| h.id == 1), !p.private);
            }
            for (i, h) in sheet.targets.iter().enumerate() {
                assert!(h.x >= 0. && h.y >= 0. && h.x + h.w <= WIDTH && h.y + h.h <= HEIGHT);
                for k in &sheet.targets[..i] {
                    assert!(
                        h.x >= k.x + k.w
                            || h.y >= k.y + k.h
                            || k.x >= h.x + h.w
                            || k.y >= h.y + h.h
                    )
                }
            }
            if std::env::var_os("XL_PREVIEW_MENU").is_some() {
                let out = format!("_drafts/temp/menu-{}-{page}.png", std::process::id());
                sheet.px.save_png(out).unwrap();
            }
        }
    }
}
