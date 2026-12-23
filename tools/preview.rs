//! Run from the project root with --sheet and a new PNG filename, or FFmpeg and a GIF filename.
#[allow(dead_code)]
#[path = "../src/art.rs"]
mod art;

use art::{Art, Pose};
use std::env;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use tiny_skia::{Pixmap, PixmapPaint, Transform};

const SIDE: u32 = 376;
const PET: u32 = 352;
const FPS: u32 = 20;
const FRAME_MS: u64 = 1000 / FPS as u64;

// An opaque twilight backdrop keeps the renderer's premultiplied edges intact in GIF.
fn backdrop() -> Pixmap {
    let mut image = Pixmap::new(SIDE, SIDE).unwrap();
    for (i, rgba) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let x = (i as u32 % SIDE) as f32 / SIDE as f32;
        let y = (i as u32 / SIDE) as f32 / SIDE as f32;
        let soft = |cx: f32, cy: f32, w: f32, h: f32| {
            (-((x - cx) / w).powi(2) - ((y - cy) / h).powi(2)).exp()
        };
        let violet = soft(0.56, 0.48, 0.48, 0.49);
        let blue = soft(0.19, 0.1, 0.37, 0.59);
        let pink = soft(0.61, 0.8, 0.40, 0.24);
        let shadow = soft(0.50, 0.895, 0.23, 0.032);
        rgba.copy_from_slice(&[
            (13. + 39. * violet + 5. * blue + 31. * pink - 20. * shadow) as u8,
            (13. + 24. * violet + 16. * blue + 8. * pink - 12. * shadow) as u8,
            (33. + 50. * violet + 33. * blue + 15. * pink - 21. * shadow) as u8,
            255,
        ]);
    }
    image
}

fn stars(image: &mut Pixmap, cycle: f32) {
    let dots = [
        (0.083, 0.262, 0.9),
        (0.169, 0.168, 3.5),
        (0.285, 0.099, 1.0),
        (0.673, 0.069, 1.0),
        (0.914, 0.113, 0.8),
        (0.827, 0.224, 2.1),
        (0.930, 0.435, 0.9),
        (0.886, 0.734, 3.2),
        (0.940, 0.854, 0.9),
        (0.755, 0.917, 0.8),
        (0.236, 0.905, 1.0),
        (0.098, 0.776, 2.2),
        (0.147, 0.671, 0.8),
        (0.051, 0.514, 0.7),
    ];
    for (index, (x, y, radius)) in dots.into_iter().enumerate() {
        let cx = (x * SIDE as f32) as i32;
        let cy = (y * SIDE as f32) as i32;
        let phase = std::f32::consts::TAU * (cycle * 3. + 0.37 * index as f32);
        let intensity = 0.61 + 0.25 * phase.sin();
        let large = radius > 1.5;
        let color = if large {
            [255., 222., 189.]
        } else {
            [193., 201., 255.]
        };
        let range = if large { 11 } else { 2 };
        for dy in -range..=range {
            for dx in -range..=range {
                let u = dx as f32 / radius;
                let v = dy as f32 / radius;
                let r2 = u * u + v * v;
                let strength = if large {
                    let ray = 1. - (u.abs().sqrt() + (0.78 * v).abs().sqrt()).powi(2);
                    ray.max(0.) + 0.28 * (-r2 * 0.78).exp()
                } else {
                    0.7 * (-r2 * 1.5).exp()
                };
                let idx = 4 * ((cy + dy) * SIDE as i32 + cx + dx) as usize;
                let rgb = &mut image.data_mut()[idx..idx + 3];
                for (channel, target) in rgb.iter_mut().zip(color) {
                    let src = *channel as f32;
                    *channel = (src + (target - src) * (strength * intensity).min(1.)) as u8;
                }
            }
        }
    }
}

fn render(art: &Art, mut frame: Pixmap, tick: u32, count: u32) -> Pixmap {
    let (pose, elapsed) = art::demo(u64::from(tick) * FRAME_MS).unwrap();
    let mut x = (SIDE - PET) as i32 / 2;
    let mut y = x + 5;
    if matches!(pose, Pose::Drag) {
        let duration = art::DEMO.iter().find(|(p, _)| *p == pose).unwrap().1;
        let t = elapsed as f32 / duration as f32;
        let lift = (std::f32::consts::PI * t).sin();
        y -= (15. * lift).round() as i32;
        x += (10. * (t * std::f32::consts::TAU).sin() * lift).round() as i32;
    }
    let (dx, dy) = art::travel(pose, elapsed);
    x += (dx * 12.).round() as i32;
    y += (dy * 25.).round() as i32;
    let pet = art.draw(pose, elapsed);
    assert_eq!((pet.width(), pet.height()), (PET, PET));
    assert!(x >= 0 && y >= 0 && x + PET as i32 <= SIDE as i32 && y + PET as i32 <= SIDE as i32);
    stars(&mut frame, tick as f32 / count as f32);
    frame.draw_pixmap(
        x,
        y,
        pet.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    frame
}

fn contact_sheet(output: &Path, spontaneous: bool) -> io::Result<()> {
    use Pose::*;
    let samples = [
        (Idle, 0),
        (Wave, 440),
        (Wave, 1040),
        (Peek, 1210),
        (Sway, 1000),
        (Heart, 960),
        (Fly, 370),
        (Fly, 580),
        (Fly, 1100),
        (Fly, 1940),
        (Fly, 2940),
        (Hop, 1400),
        (Toss, 460),
        (Toss, 740),
        (Toss, 1180),
        (Toss, 1610),
        (Toss, 1920),
        (Toss, 2690),
        (Think, 1080),
        (Type, 120),
        (Type, 220),
        (Type, 3890),
        (Drowse, 1600),
        (Nap, 1200),
    ];
    let art = Art::new(208);
    let mut out = Pixmap::new(224 * 6, 224 * 4).unwrap();
    out.fill(tiny_skia::Color::from_rgba8(36, 32, 62, 255));
    for (i, (pose, ms)) in samples.into_iter().enumerate() {
        let (pose, ms) = if spontaneous {
            art::idle(i as u64 * 1800)
        } else {
            (pose, ms)
        };
        let image = art.draw(pose, ms);
        out.draw_pixmap(
            (i % 6) as i32 * 224 + 8,
            (i / 6) as i32 * 224 + 8,
            image.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    let png = out.encode_png().map_err(io::Error::other)?;
    File::create_new(output)?.write_all(&png)
}

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let ffmpeg = args
        .next()
        .ok_or_else(|| io::Error::other("Expected FFmpeg path"))?;
    let sheet = ffmpeg == "--sheet" || ffmpeg == "--idle-sheet";
    let extension = if sheet { "png" } else { "gif" };
    let file = args
        .next()
        .unwrap_or_else(|| format!("moon-v3.{extension}").into());
    let filename = Path::new(&file);
    if filename.file_name() != Some(file.as_os_str())
        || filename.extension() != Some(extension.as_ref())
    {
        return Err(io::Error::other(
            "Expected a new output filename under _drafts",
        ));
    }
    let destination = Path::new("_drafts").join(filename);
    if sheet {
        return contact_sheet(&destination, ffmpeg == "--idle-sheet");
    }
    let output = File::create_new(&destination)?;
    let mut encoder = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-f", "rawvideo", "-pix_fmt", "rgba"])
        .args(["-video_size", &format!("{SIDE}x{SIDE}"), "-framerate", &FPS.to_string(), "-i", "pipe:0"])
        .args(["-filter_complex", "split[a][b];[a]palettegen=stats_mode=full[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle"])
        .args(["-loop", "0", "-f", "gif", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(output)
        .spawn()?;
    let art = Art::new(PET);
    let base = backdrop();
    let frames = art::DEMO
        .iter()
        .map(|(_, ms)| *ms)
        .sum::<u64>()
        .div_ceil(FRAME_MS) as u32;
    let mut stream = encoder.stdin.take().unwrap();
    let result = (0..frames).try_for_each(|tick| {
        let frame = render(&art, base.clone(), tick, frames);
        stream.write_all(frame.data())
    });
    drop(stream);
    let status = encoder.wait()?;
    result?;
    if !status.success() {
        return Err(io::Error::other(format!("GIF encoding failed ({status})")));
    }
    println!(
        "{}  {frames} frames  {SIDE}x{SIDE}  {FPS} fps",
        destination.display()
    );
    Ok(())
}
