use std::{env, fs, path::PathBuf};
use tiny_skia::{FillRule, FilterQuality, Mask, PathBuilder, Pixmap, PixmapPaint, Transform};

const SIZES: [u32; 4] = [16, 32, 48, 256];
const MASTER: u32 = 768;

// Built-in puppets use only the lids, cuffs and lining from these tiles.
// Keep sampling margins for all desktop scales. Original art stays intact.
fn pack_parts(root: &std::path::Path) {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (sheet, name) in [
        "moon.png",
        "moon-extra.png",
        "moon-motion.png",
        "moon-wave.png",
    ]
    .iter()
    .enumerate()
    {
        let path = root.join("assets").join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let mut reader = png::Decoder::new(fs::File::open(path).unwrap())
            .read_info()
            .unwrap();
        let mut rgba = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut rgba).unwrap();
        assert_eq!(
            (info.width, info.height, info.color_type, info.bit_depth),
            (1254, 1254, png::ColorType::Rgba, png::BitDepth::Eight)
        );
        for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (i % 1254, i / 1254);
            let tile = 4 * sheet + x / 627 + 2 * (y / 627);
            let area = match tile {
                1 => (205..530, 80..322),
                4 => (163..556, 143..498),
                8 => (295..445, 258..444),
                13 => (158..375, 140..422),
                14 => (167..453, 286..496),
                9 | 15 => (0..0, 0..0),
                _ => continue,
            };
            if !area.0.contains(&(x % 627)) || !area.1.contains(&(y % 627)) {
                px.fill(0);
            }
        }
        let mut enc = png::Encoder::new(fs::File::create(out.join(name)).unwrap(), 1254, 1254);
        enc.set_color(png::ColorType::Rgba);
        enc.set_compression(png::Compression::Best);
        enc.set_adaptive_filter(png::AdaptiveFilterType::Adaptive);
        enc.write_header().unwrap().write_image_data(&rgba).unwrap();
    }
}

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let source = root.join("assets/moon.png");
    pack_parts(&root);
    println!("cargo:rerun-if-changed={}", root.join("build.rs").display());
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let image = Pixmap::load_png(source).expect("cannot load moon.png");
    let face = portrait(image);
    let bundle = icon_resources(&face);
    shrink(&face, 192)
        .save_png(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("face.png"))
        .expect("menu portrait");
    let dest = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("moon-icon.res");
    fs::write(&dest, bundle).expect("cannot write generated icon resource");
    println!("cargo:rustc-link-arg-bins={}", dest.display());
}

fn portrait(mut sheet: Pixmap) -> Pixmap {
    // The first 627px tile contains the open-eyed pose. Preserve the hair and
    // horns above the ears, then taper the collar into a rounded silhouette.
    assert_eq!((sheet.width(), sheet.height()), (1254, 1254));
    for px in sheet.data_mut().as_chunks_mut::<4>().0 {
        if px[3] < 28 {
            px.fill(0);
        }
    }
    let scale = MASTER as f32 / 408.;
    let map = Transform::from_row(scale, 0., 0., scale, -126. * scale, 16. * scale);
    let mut outline = PathBuilder::new();
    outline.move_to(130., 0.);
    outline.line_to(530., 0.);
    outline.line_to(530., 172.);
    outline.cubic_to(530., 282., 441., 372., 330., 372.);
    outline.cubic_to(219., 372., 130., 282., 130., 172.);
    outline.close();
    let mut mask = Mask::new(MASTER, MASTER).unwrap();
    mask.fill_path(&outline.finish().unwrap(), FillRule::Winding, true, map);
    let mut face = Pixmap::new(MASTER, MASTER).unwrap();
    let paint = PixmapPaint {
        quality: FilterQuality::Bicubic,
        ..Default::default()
    };
    face.draw_pixmap(0, 0, sheet.as_ref(), &paint, map, Some(&mask));
    face
}

fn shrink(face: &Pixmap, side: u32) -> Pixmap {
    // All four icon sizes evenly divide the master. Average premultiplied
    // samples so transparent edges retain their original colour.
    let stride = MASTER as usize;
    let width = side as usize;
    let block = stride / width;
    let area = (block * block) as u32;
    let mut out = Pixmap::new(side, side).unwrap();
    let pixels = face.data().as_chunks::<4>().0;
    for (i, pixel) in out.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let first = (i / width * stride + i % width) * block;
        let mut sum = [0u32; 4];
        for y in 0..block {
            let start = first + y * stride;
            for sample in &pixels[start..start + block] {
                for (channel, &value) in sum.iter_mut().zip(sample) {
                    *channel += u32::from(value);
                }
            }
        }
        *pixel = sum.map(|c| ((c + area / 2) / area) as u8);
    }
    out
}

fn record(res: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes());
    let flags = if kind == 0 { 0 } else { 0x1030 };
    for field in [0xffff, kind, 0xffff, id, 0, 0, flags, 0, 0, 0, 0, 0] {
        res.extend(field.to_le_bytes());
    }
    res.extend(data);
    res.resize(res.len().next_multiple_of(4), 0);
}

fn icon_resources(face: &Pixmap) -> Vec<u8> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    let mut res = Vec::new();
    record(&mut res, 0, 0, &[]); // Win32 .res signature
    let mut group = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    for (i, side) in SIZES.into_iter().enumerate() {
        let png = shrink(face, side).encode_png().expect("icon PNG encoding");
        let id = (i + 1) as u16;
        record(&mut res, RT_ICON, id, &png);
        // GRPICONDIRENTRY uses zero to represent a 256px dimension.
        group.extend([side as u8, side as u8, 0, 0, 1, 0, 32, 0]);
        group.extend((png.len() as u32).to_le_bytes());
        group.extend(id.to_le_bytes());
    }
    record(&mut res, RT_GROUP_ICON, 1, &group);
    res
}
