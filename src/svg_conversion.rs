use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use image::DynamicImage;

use crate::capabilities::ImageTarget;

const MAX_RENDER_PIXELS: u64 = 100_000_000;

/// Render a static, local SVG into an image buffer without a browser or shell
/// process. External resources are not resolved by default.
pub fn render_svg(source: &Path) -> Result<DynamicImage, String> {
    let data = fs::read(source).map_err(|error| format!("could not read SVG: {error}"))?;
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(&data, &options)
        .map_err(|error| format!("could not parse SVG: {error}"))?;
    let size = tree.size().to_int_size();
    let pixels = u64::from(size.width())
        .checked_mul(u64::from(size.height()))
        .ok_or_else(|| "SVG dimensions overflow the render budget".to_string())?;
    if size.width() == 0 || size.height() == 0 || pixels > MAX_RENDER_PIXELS {
        return Err(format!(
            "SVG render size {}x{} exceeds the safe limit",
            size.width(),
            size.height()
        ));
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height())
        .ok_or_else(|| "could not allocate SVG render surface".to_string())?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::default(),
        &mut pixmap.as_mut(),
    );

    let mut rgba = pixmap.data().to_vec();
    unpremultiply_rgba(&mut rgba);
    let image = image::RgbaImage::from_raw(size.width(), size.height(), rgba)
        .ok_or_else(|| "SVG renderer returned an invalid pixel buffer".to_string())?;
    Ok(DynamicImage::ImageRgba8(image))
}

pub fn convert_svg_to_sibling(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
) -> Result<PathBuf, String> {
    let rendered = render_svg(source)?;
    let format = target
        .image_format()
        .ok_or_else(|| format!("{target:?} is not a raster output"))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();

    for number in 1..=1000 {
        let output =
            crate::image_conversion::sibling_path(source, target.extension(), suffix, number);
        if output.exists() {
            continue;
        }
        let temp = output.with_file_name(format!(
            ".tanjerin-{}-{stamp}-{number}.{}tmp",
            std::process::id(),
            target.extension()
        ));
        let reservation = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|error| format!("could not create temporary output: {error}"))?;
        drop(reservation);

        let encoded = if format == image::ImageFormat::Jpeg {
            crate::image_tools::flatten_on_white(rendered.clone())
        } else {
            rendered.clone()
        }
        .save_with_format(&temp, format);
        if let Err(error) = encoded {
            let _ = fs::remove_file(&temp);
            return Err(format!("could not encode SVG output: {error}"));
        }
        match fs::rename(&temp, &output) {
            Ok(()) => return Ok(output),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&temp);
            }
            Err(error) => {
                let _ = fs::remove_file(&temp);
                return Err(format!("could not finalize SVG output: {error}"));
            }
        }
    }
    Err("could not find a free SVG output filename".to_string())
}

fn unpremultiply_rgba(bytes: &mut [u8]) {
    let (pixels, _) = bytes.as_chunks_mut::<4>();
    for pixel in pixels {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 || alpha == 255 {
            continue;
        }
        for channel in &mut pixel[..3] {
            *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn renders_svg_to_real_png_without_touching_source() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-svg-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock before epoch")
                .as_nanos()
        ));
        fs::create_dir_all(&root).expect("create fixture directory");
        let source = root.join("badge.svg");
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="20"><rect width="32" height="20" fill="#ff652b"/><circle cx="10" cy="10" r="5" fill="#ffffff"/></svg>"##;
        fs::write(&source, svg).expect("write SVG fixture");

        let output =
            convert_svg_to_sibling(&source, ImageTarget::Png, "converted").expect("render SVG");
        let decoded = image::open(&output).expect("decode PNG output");
        assert_eq!((decoded.width(), decoded.height()), (32, 20));
        assert_eq!(fs::read(&source).expect("read source"), svg);
    }
}
