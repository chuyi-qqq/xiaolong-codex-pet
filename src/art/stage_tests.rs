use super::*;

fn scene(i: usize) -> (Pose, u64, f32) {
    let ms = i as u64 * 1000 / 30;
    if std::env::var_os("XL_SKY").is_some() {
        return match ms {
            0..4600 => (Pose::Bubbles, ms, 0.),
            4600..9700 => (Pose::Constellation, ms - 4600, 0.),
            _ => (Pose::Idle, ms - 9700, 0.),
        };
    }
    if std::env::var_os("XL_SHOWCASE").is_some() {
        return match ms {
            0..4800 => (Pose::Blossom, ms, 0.),
            4800..13440 => (Pose::Type, ms - 4800, 0.),
            13440..14940 => (Pose::Wait, ms - 13440, 0.),
            14940..16500 => (Pose::Cheer, ms - 14940, 0.),
            _ => (Pose::Pet, ms - 16500, 0.),
        };
    }
    match ms {
        0..9000 => (Pose::Type, ms, 0.),
        9000..10600 => (Pose::Wait, ms - 9000, 0.),
        10600..12150 => (Pose::Cheer, ms - 10600, 0.),
        12150..13800 => (Pose::Pet, ms - 12150, 0.),
        13800..15200 => (
            Pose::Drag,
            ms - 13800,
            0.73 * ((ms - 13800) as f32 * 0.005).sin(),
        ),
        15200..15760 => (
            Pose::Land,
            ms - 15200,
            0.45 * (-0.010 * (ms - 15200) as f32).exp(),
        ),
        _ => (Pose::Idle, ms - 15760, 0.),
    }
}

#[test]
fn desk_anchor_and_clickthrough() {
    let art = Art::new(168);
    let base = art.draw_live(Pose::Type, 0, 0., [0.; 2]);
    for t in [0, 110, 190, 440, 1730, 3390, 5490, 5760, 8410, 8640] {
        let frame = art.draw_live(Pose::Type, t, 0., [0.; 2]);
        for y in 0..168 {
            for x in 0..168 {
                let i = (y * 168 + x) * 4;
                if !(1..167).contains(&x) || !(1..167).contains(&y) {
                    assert_eq!(frame.data()[i + 3], 0, "{x} {y} at {t}")
                }
                if (91..118).contains(&x) && (116..=119).contains(&y) {
                    assert_eq!(
                        base.data()[i..i + 4],
                        frame.data()[i..i + 4],
                        "keyboard at {t}"
                    );
                }
            }
        }
        if t == 8640 {
            assert_eq!(base.data(), frame.data())
        }
    }
}
#[test]
fn render_2d_gallery() {
    let path = std::env::var("XL_STAGE").ok();
    let root = path
        .as_ref()
        .map(|path| std::path::Path::new("_drafts/temp").join(path));
    if let Some(root) = &root {
        assert!(path.as_deref().is_some_and(
            |p| !p.is_empty() && p.bytes().all(|v| v.is_ascii_alphanumeric() || v == b'-')
        ));
        std::fs::create_dir(root).unwrap();
    }
    let n = if root.is_some() { 480 } else { 128 };
    let art = Art::new(n);
    let frames = if root.is_none() {
        28
    } else if std::env::var_os("XL_SKY").is_some() {
        300
    } else {
        540
    };
    let mut actor = Animator::default();
    for i in 0..frames {
        let at = if root.is_some() { i } else { i * 19 };
        let f = at as f32 / 30.;
        let (pose, t, swing) = scene(at);
        let image = actor.draw(
            &art,
            pose,
            t,
            f,
            [(f * 1.44).sin() * 0.54, (f * 1.22).cos() * 0.32],
            swing,
        );
        let edge = image
            .pixels()
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                i % n as usize == 0
                    || i % n as usize == n as usize - 1
                    || *i < n as usize
                    || *i >= ((n - 1) * n) as usize
            })
            .map(|(_, p)| p.alpha())
            .max()
            .unwrap_or(0);
        assert!(edge < 16, "{at} {pose:?} clipped alpha={edge}");
        let opaque = image.pixels().iter().filter(|p| p.alpha() >= 250).count();
        assert!(
            opaque > n as usize * n as usize / 5,
            "{at} {pose:?} {opaque} max alpha {:?}",
            image.pixels().iter().map(|p| p.alpha()).max()
        );
        assert!(image
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[..3].iter().all(|v| *v <= p[3])));
        if let Some(root) = &root {
            image
                .save_png(root.join(format!("work{i:04}.png")))
                .unwrap();
        }
    }
}

#[test]
fn interrupted_pose_begins_on_the_visible_frame_and_settles() {
    let art = Art::new(172);
    let mut actor = Animator::default();
    let mut t = 0.01;
    let mut last = actor.draw(&art, Pose::Idle, 0, t, [0.; 2], 0.).clone();
    for pose in [
        Pose::Type,
        Pose::Wait,
        Pose::Wave,
        Pose::Drag,
        Pose::Land,
        Pose::Think,
    ] {
        t += 0.025;
        let start = actor.draw(&art, pose, 0, t, [0.; 2], 0.);
        assert!(last.data() == start.data());
        assert!(actor.transitioning());
        for ms in [25, 50, 75] {
            t += 0.025;
            last = actor.draw(&art, pose, ms, t, [0.; 2], 0.).clone();
            assert!(last
                .pixels()
                .iter()
                .all(|p| p.red() <= p.alpha() && p.blue() <= p.alpha() && p.green() <= p.alpha()));
            assert_eq!(last.pixel(0, 0).unwrap().alpha(), 0);
        }
    }
    t += 0.22;
    let end = actor.draw(&art, Pose::Think, 295, t, [0.; 2], 0.);
    assert!(end.data() == art.draw_live(Pose::Think, 295, t, [0.; 2]).data());
    assert!(!actor.transitioning());
    let smaller = Art::fallback(96);
    assert_eq!(
        actor
            .draw(&smaller, Pose::Idle, 0, t + 0.01, [0.; 2], 0.)
            .width(),
        96
    );
    assert!(!actor.transitioning());
}

#[test]
fn pose_changes_do_not_replay_after_a_pause() {
    let art = Art::new(128);
    let mut a = Animator::default();
    a.draw(&art, Pose::Idle, 0, 0., [0.; 2], 0.);
    a.draw(&art, Pose::Wave, 650, 0.05, [0.2, -0.2], 0.);
    let f = a.draw(&art, Pose::Wait, 100, 4., [0.; 2], 0.);
    assert!(f.data() == art.draw_live(Pose::Wait, 100, 4., [0.; 2]).data());
    assert!(!a.transitioning());
}

#[test]
fn seated_gestures_keep_the_same_anchor_and_atlas_cell() {
    let art = Art::new(160);
    for (pose, length) in [
        (Pose::Wave, WAVE_MS),
        (Pose::Peek, PEEK_MS),
        (Pose::Cheer, 1550),
        (Pose::Sway, SWAY_MS),
    ] {
        for ms in (0..length).step_by(37) {
            let frame = art.render(pose, ms, ms as f32 * 0.001, [0.; 2], [0.; 2], 0.);
            assert_eq!(frame.index, 0, "{pose:?} at {ms}");
            let image = frame.pixels;
            for i in 0..160 {
                for (x, y) in [(i, 0), (i, 159), (0, i), (159, i)] {
                    assert!(
                        image.pixel(x, y).unwrap().alpha() < 16,
                        "{pose:?} at {ms} clipped"
                    );
                }
            }
        }
    }
}
