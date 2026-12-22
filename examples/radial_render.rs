//! Dev tool: draws the radial menu petals for N sectors into a PNG (no screen
//! capture involved). `cargo run --example radial_render -- <count> <out.png>`

use tanjerin_dragdrop_spike::radial_geometry::{build_radial_segments, default_radial_config};

fn main() {
    let count: usize = std::env::args().nth(1).and_then(|v| v.parse().ok()).unwrap_or(1);
    let out = std::env::args().nth(2).unwrap_or_else(|| "radial.png".into());
    let segments = build_radial_segments(count, default_radial_config());
    let mut svg = String::from(
        "<svg xmlns='http://www.w3.org/2000/svg' width='420' height='420' viewBox='0 0 420 420'><rect width='420' height='420' fill='#0f1722'/>",
    );
    for (i, seg) in segments.iter().enumerate() {
        let fill = if i == 0 { "#FF7A2F" } else { "#2E2419" };
        svg.push_str(&format!(
            "<path d='{}' fill='{}' stroke='#4B3B2B' stroke-width='1'/>",
            seg.path, fill
        ));
    }
    svg.push_str("<circle cx='210' cy='210' r='30' fill='#FF7A2F'/></svg>");
    let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(420, 420).unwrap();
    resvg::render(&tree, resvg::tiny_skia::Transform::default(), &mut pixmap.as_mut());
    pixmap.save_png(&out).unwrap();
}
