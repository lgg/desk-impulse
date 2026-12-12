use std::{fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-changed=../../assets/logo.svg");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let svg = include_str!("../../assets/logo.svg");
    let tree =
        resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).expect("valid logo SVG");
    let mut pix = resvg::tiny_skia::Pixmap::new(128, 128).expect("icon buffer");
    let scale = 128.0 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pix.as_mut(),
    );
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut rgba = pix.data().to_vec();
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        for x in &mut p[..3] {
            if let Some(value) = (u32::from(*x) * 255 + a / 2).checked_div(a) {
                *x = value.min(255) as u8;
            }
        }
    }
    fs::write(out.join("icon.rgba"), rgba).unwrap();
    let png = pix.encode_png().expect("PNG icon");
    let mut ico = vec![0, 0, 1, 0, 1, 0, 128, 128, 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend(png);
    let path = out.join("DeskImpulse.ico");
    fs::write(&path, ico).unwrap();
    if std::env::var("HOST")
        .unwrap_or_default()
        .contains("windows")
    {
        winres::WindowsResource::new()
            .set_icon(path.to_str().unwrap())
            .compile()
            .expect("Windows resource compilation");
    }
}
