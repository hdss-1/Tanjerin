//! Dev tool: turns assets/logo.png (cleaned, square, transparent 1024px source)
//! into assets/logo-256.png and a multi-size assets/tanjerin.ico
//! (PNG-compressed entries). Run from the project root:
//! `cargo run --example make_icon`

use std::{fs, io::Cursor};

use image::{imageops::FilterType, ImageFormat};

const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

fn main() {
    let source = image::open("assets/logo.png")
        .expect("assets/logo.png")
        .to_rgba8();

    let pngs: Vec<(u32, Vec<u8>)> = SIZES
        .iter()
        .map(|&size| {
            let resized = image::imageops::resize(&source, size, size, FilterType::Lanczos3);
            let mut bytes = Vec::new();
            image::DynamicImage::ImageRgba8(resized)
                .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
                .expect("png");
            (size, bytes)
        })
        .collect();
    fs::write("assets/logo-256.png", &pngs.last().unwrap().1).unwrap();

    // ICO: ICONDIR + ICONDIRENTRY[] + PNG blobs.
    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&(pngs.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * pngs.len() as u32;
    for (size, png) in &pngs {
        let dimension = if *size >= 256 { 0 } else { *size as u8 };
        ico.push(dimension);
        ico.push(dimension);
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in &pngs {
        ico.extend_from_slice(png);
    }
    fs::write("assets/tanjerin.ico", ico).unwrap();
    println!("wrote assets/logo-256.png and assets/tanjerin.ico ({} sizes)", SIZES.len());
}
