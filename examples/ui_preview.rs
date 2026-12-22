//! Visual smoke test: `cargo run --example ui_preview -- pdf|trim|region|crop`
//! Opens one editor window with synthetic data so its layout can be inspected.

use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};

slint::include_modules!();

fn gradient(w: u32, h: u32, seed: u32) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let pixels = buffer.make_mut_slice();
    for y in 0..h {
        for x in 0..w {
            let t = x as f32 / w as f32;
            let u = y as f32 / h as f32;
            pixels[(y * w + x) as usize] = Rgba8Pixel {
                r: (60.0 + 180.0 * t) as u8,
                g: (40 + seed * 40 % 160) as u8 + (u * 60.0) as u8,
                b: (200.0 - 150.0 * u) as u8,
                a: 255,
            };
        }
    }
    Image::from_rgba8(buffer)
}

fn main() {
    let which = std::env::args().nth(1).unwrap_or_else(|| "pdf".into());
    match which.as_str() {
        "pdf" => {
            let w = PdfOrganizeWindow::new().unwrap();
            let items: Vec<PageItem> = (1..=9)
                .map(|p| PageItem { page: p, rotation: if p == 3 { 90 } else { 0 } })
                .collect();
            w.set_pages(ModelRc::new(VecModel::from(items)));
            w.set_thumbs(ModelRc::new(VecModel::from(
                (0..9).map(|i| gradient(100, 140, i)).collect::<Vec<_>>(),
            )));
            w.set_source_summary("demo.pdf — 9 page(s)".into());
            w.set_order_help("Reorder, rotate, copy or remove pages.".into());
            w.run().unwrap();
        }
        "trim" | "bleep" => {
            let w = MediaToolWindow::new().unwrap();
            w.set_tool_title(SharedString::from(if which == "trim" { "TRIM AUDIO" } else { "BLEEP" }));
            w.set_source_summary("1 file(s): song.mp3".into());
            w.set_duration(94.0);
            let peaks: Vec<f32> = (0..240)
                .map(|i| ((i as f32 * 0.21).sin().abs() * 0.7 + (i as f32 * 0.05).cos().abs() * 0.3).min(1.0))
                .collect();
            w.set_peaks(ModelRc::new(VecModel::from(peaks)));
            w.set_start_seconds("12".into());
            w.set_duration_seconds("30".into());
            w.run().unwrap();
        }
        "filmstrip" => {
            let w = MediaToolWindow::new().unwrap();
            w.set_tool_title("TRIM VIDEO".into());
            w.set_duration(120.0);
            w.set_thumbs(ModelRc::new(VecModel::from(
                (0..12).map(|i| gradient(160, 90, i)).collect::<Vec<_>>(),
            )));
            w.set_start_seconds("20".into());
            w.set_duration_seconds("40".into());
            w.run().unwrap();
        }
        "crop" => {
            let w = ImageToolWindow::new().unwrap();
            w.set_mode("region".into());
            w.set_tool_title("CROP".into());
            w.set_preview(gradient(640, 400, 3));
            w.set_value1("10".into());
            w.set_value2("15".into());
            w.set_value3("60".into());
            w.set_value4("55".into());
            w.set_value5("0".into());
            w.run().unwrap();
        }
        "redactvideo" => {
            let w = MediaToolWindow::new().unwrap();
            w.set_tool_title("REDACT VIDEO".into());
            w.set_preview(gradient(640, 360, 5));
            w.set_start_seconds("33".into());
            w.set_duration_seconds("33".into());
            w.set_speed("34".into());
            w.set_fourth_value("34".into());
            w.run().unwrap();
        }
        _ => eprintln!("unknown preview"),
    }
}
