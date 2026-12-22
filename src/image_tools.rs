use std::{
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use image::{codecs::jpeg::JpegEncoder, imageops, DynamicImage, ImageBuffer, Rgba};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RedactRegion {
    pub x_percent: f64,
    pub y_percent: f64,
    pub width_percent: f64,
    pub height_percent: f64,
}

pub fn crop_center_to_sibling(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    let size = image.width().min(image.height());
    let left = (image.width() - size) / 2;
    let top = (image.height() - size) / 2;
    let cropped = image.crop_imm(left, top, size, size);
    let output = reserve_path(&sibling_path(source, "png", suffix, 1))?;
    save_atomic(&cropped, &output, image::ImageFormat::Png)?;
    Ok(output)
}

pub fn crop_region_to_sibling(
    source: &Path,
    x_percent: f64,
    y_percent: f64,
    width_percent: f64,
    height_percent: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    crop_region_with_aspect_to_sibling(
        source,
        x_percent,
        y_percent,
        width_percent,
        height_percent,
        0.0,
        suffix,
    )
}

pub fn crop_region_with_aspect_to_sibling(
    source: &Path,
    x_percent: f64,
    y_percent: f64,
    width_percent: f64,
    height_percent: f64,
    aspect_mode: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    if !aspect_mode.is_finite() || aspect_mode.fract() != 0.0 || !(0.0..=3.0).contains(&aspect_mode)
    {
        return Err("crop aspect must be 0 (free), 1 (square), 2 (16:9) or 3 (4:3)".to_string());
    }
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    let (mut left, mut top, mut width, mut height) = region_bounds(
        image.width(),
        image.height(),
        x_percent,
        y_percent,
        width_percent,
        height_percent,
    )?;
    if aspect_mode != 0.0 {
        let desired = match aspect_mode as u8 {
            1 => 1.0,
            2 => 16.0 / 9.0,
            3 => 4.0 / 3.0,
            _ => unreachable!(),
        };
        let current = width as f64 / height as f64;
        if current > desired {
            width = (height as f64 * desired).round().max(1.0) as u32;
        } else {
            height = (width as f64 / desired).round().max(1.0) as u32;
        }
        let center_x = left.saturating_add(width).min(image.width()) / 2;
        let center_y = top.saturating_add(height).min(image.height()) / 2;
        left = center_x.saturating_sub(width / 2);
        top = center_y.saturating_sub(height / 2);
        if left.saturating_add(width) > image.width() {
            left = image.width().saturating_sub(width);
        }
        if top.saturating_add(height) > image.height() {
            top = image.height().saturating_sub(height);
        }
    }
    let cropped = image.crop_imm(left, top, width, height);
    let output = reserve_path(&sibling_path(source, "png", suffix, 1))?;
    save_atomic(&cropped, &output, image::ImageFormat::Png)?;
    Ok(output)
}

pub fn edit_with_parameters_to_sibling(
    source: &Path,
    brightness: f64,
    contrast: f64,
    hue: f64,
    saturation: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    edit_with_transform_to_sibling(source, brightness, contrast, hue, saturation, 0.0, suffix)
}

/// Applies the existing color adjustments and one optional transform.
///
/// Mode 0 keeps the image orientation, 1 applies grayscale, 2 inverts the
/// colors, 3/4 flip horizontally/vertically, and 5/6/7 rotate by 90/180/270
/// degrees. The result is always a new PNG sibling; the source is untouched.
pub fn edit_with_transform_to_sibling(
    source: &Path,
    brightness: f64,
    contrast: f64,
    hue: f64,
    saturation: f64,
    mode: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    if !brightness.is_finite()
        || !contrast.is_finite()
        || !hue.is_finite()
        || !saturation.is_finite()
        || !(-100.0..=100.0).contains(&brightness)
        || !(-100.0..=100.0).contains(&contrast)
        || !(-180.0..=180.0).contains(&hue)
        || !(-100.0..=100.0).contains(&saturation)
        || !mode.is_finite()
        || mode.fract() != 0.0
        || !(0.0..=7.0).contains(&mode)
    {
        return Err(
            "brightness/contrast/saturation must be -100..100, hue -180..180 and mode 0..7"
                .to_string(),
        );
    }
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    let mut edited = image
        .brighten(brightness.round() as i32)
        .adjust_contrast(contrast as f32)
        .huerotate(hue.round() as i32);
    let mut pixels = edited.to_rgba8();
    let saturation_factor = 1.0 + saturation / 100.0;
    for pixel in pixels.pixels_mut() {
        let [red, green, blue, alpha] = pixel.0;
        let luminance = 0.299 * f64::from(red) + 0.587 * f64::from(green) + 0.114 * f64::from(blue);
        pixel.0 = [
            scale_channel(red, luminance, saturation_factor),
            scale_channel(green, luminance, saturation_factor),
            scale_channel(blue, luminance, saturation_factor),
            alpha,
        ];
    }
    if mode == 2.0 {
        for pixel in pixels.pixels_mut() {
            pixel.0[0] = 255u8.saturating_sub(pixel.0[0]);
            pixel.0[1] = 255u8.saturating_sub(pixel.0[1]);
            pixel.0[2] = 255u8.saturating_sub(pixel.0[2]);
        }
    }
    edited = match mode as u8 {
        0..=2 => DynamicImage::ImageRgba8(pixels),
        3 => DynamicImage::ImageRgba8(imageops::flip_horizontal(&pixels)),
        4 => DynamicImage::ImageRgba8(imageops::flip_vertical(&pixels)),
        5 => DynamicImage::ImageRgba8(pixels).rotate90(),
        6 => DynamicImage::ImageRgba8(pixels).rotate180(),
        7 => DynamicImage::ImageRgba8(pixels).rotate270(),
        _ => unreachable!(),
    };
    if mode == 1.0 {
        edited = edited.grayscale();
    }
    save_png_tool(source, edited, suffix)
}

fn scale_channel(channel: u8, center: f64, factor: f64) -> u8 {
    (center + (f64::from(channel) - center) * factor)
        .round()
        .clamp(0.0, 255.0) as u8
}

pub fn redact_region_to_sibling(
    source: &Path,
    x_percent: f64,
    y_percent: f64,
    width_percent: f64,
    height_percent: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    redact_region_with_mode_to_sibling(
        source,
        x_percent,
        y_percent,
        width_percent,
        height_percent,
        0.0,
        suffix,
    )
}

pub fn redact_region_with_mode_to_sibling(
    source: &Path,
    x_percent: f64,
    y_percent: f64,
    width_percent: f64,
    height_percent: f64,
    mode: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    redact_regions_with_mode_to_sibling(
        source,
        &[RedactRegion {
            x_percent,
            y_percent,
            width_percent,
            height_percent,
        }],
        mode,
        suffix,
    )
}

pub fn redact_regions_with_mode_to_sibling(
    source: &Path,
    regions: &[RedactRegion],
    mode: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    if !mode.is_finite() || mode.fract() != 0.0 || !(0.0..=1.0).contains(&mode) {
        return Err("redact mode must be 0 (solid) or 1 (blur)".to_string());
    }
    if regions.is_empty() || regions.len() > 32 {
        return Err("redact requires between 1 and 32 masks".to_string());
    }
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    let mut canvas = image.to_rgba8();
    for redact in regions {
        let (left, top, width, height) = region_bounds(
            image.width(),
            image.height(),
            redact.x_percent,
            redact.y_percent,
            redact.width_percent,
            redact.height_percent,
        )?;
        if mode == 1.0 {
            let region = image.crop_imm(left, top, width, height);
            let sigma = (width.min(height) as f32 / 12.0).clamp(2.0, 32.0);
            imageops::overlay(
                &mut canvas,
                &region.blur(sigma).to_rgba8(),
                i64::from(left),
                i64::from(top),
            );
        } else {
            for y in top..top.saturating_add(height) {
                for x in left..left.saturating_add(width) {
                    canvas.put_pixel(x, y, Rgba([255, 255, 255, 255]));
                }
            }
        }
    }
    save_png_tool(source, DynamicImage::ImageRgba8(canvas), suffix)
}

pub fn create_collage_to_sibling(sources: &[PathBuf], suffix: &str) -> Result<PathBuf, String> {
    create_collage_with_layout_to_sibling(sources, 0.0, 320.0, 0.0, 245.0, 0.0, suffix)
}

pub fn create_collage_with_parameters_to_sibling(
    sources: &[PathBuf],
    columns: f64,
    cell_size: f64,
    gap: f64,
    background: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    create_collage_with_layout_to_sibling(sources, columns, cell_size, gap, background, 0.0, suffix)
}

pub fn create_collage_with_layout_to_sibling(
    sources: &[PathBuf],
    columns: f64,
    cell_size: f64,
    gap: f64,
    background: f64,
    layout: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    if sources.len() < 2 {
        return Err("COLLAGE requires at least two images".to_string());
    }
    if [columns, cell_size, gap, background]
        .iter()
        .any(|value| !value.is_finite())
        || (columns != 0.0 && (columns.fract() != 0.0 || !(1.0..=8.0).contains(&columns)))
        || cell_size.fract() != 0.0
        || !(64.0..=1024.0).contains(&cell_size)
        || gap.fract() != 0.0
        || !(0.0..=100.0).contains(&gap)
        || background.fract() != 0.0
        || !(0.0..=255.0).contains(&background)
        || layout.fract() != 0.0
        || !(0.0..=2.0).contains(&layout)
    {
        return Err(
            "collage expects columns 1..8, cell size 64..1024, gap 0..100, background 0..255 and layout 0..2"
                .to_string(),
        );
    }
    let images = sources
        .iter()
        .map(|source| {
            image::open(source).map_err(|error| format!("could not decode image: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let cell = cell_size as u32;
    let columns = if layout == 1.0 {
        images.len() as u32
    } else if layout == 2.0 {
        1
    } else if columns == 0.0 {
        (images.len() as f32).sqrt().ceil() as u32
    } else {
        columns as u32
    }
    .min(images.len() as u32)
    .max(1);
    let gap = gap as u32;
    let rows = (images.len() as u32).div_ceil(columns);
    let width = columns
        .checked_mul(cell)
        .and_then(|value| value.checked_add((columns + 1).checked_mul(gap)?))
        .ok_or_else(|| "collage dimensions are too large".to_string())?;
    let height = rows
        .checked_mul(cell)
        .and_then(|value| value.checked_add((rows + 1).checked_mul(gap)?))
        .ok_or_else(|| "collage dimensions are too large".to_string())?;
    let background = background.round() as u8;
    let mut canvas = ImageBuffer::from_pixel(
        width,
        height,
        Rgba([background, background, background, 255]),
    );
    for (index, image) in images.iter().enumerate() {
        let inner = cell.saturating_sub(gap.saturating_mul(2));
        let thumbnail = image.thumbnail(inner.max(1), inner.max(1)).to_rgba8();
        let x = gap
            .saturating_add((index as u32 % columns).saturating_mul(cell))
            .saturating_add((cell.saturating_sub(thumbnail.width())) / 2);
        let y = gap
            .saturating_add((index as u32 / columns).saturating_mul(cell))
            .saturating_add((cell.saturating_sub(thumbnail.height())) / 2);
        imageops::overlay(&mut canvas, &thumbnail, i64::from(x), i64::from(y));
    }
    let source = sources
        .first()
        .ok_or_else(|| "no collage sources".to_string())?;
    let output = reserve_path(&sibling_path(source, "png", suffix, 1))?;
    save_atomic(
        &DynamicImage::ImageRgba8(canvas),
        &output,
        image::ImageFormat::Png,
    )?;
    Ok(output)
}

pub fn compress_to_sibling(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    let output = reserve_path(&sibling_path(source, "webp", suffix, 1))?;
    save_atomic(&image, &output, image::ImageFormat::WebP)?;
    Ok(output)
}

pub fn compress_with_parameters_to_sibling(
    source: &Path,
    quality: f64,
    max_width: f64,
    max_height: f64,
    format: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    if [quality, max_width, max_height, format]
        .iter()
        .any(|value| !value.is_finite())
        || quality.fract() != 0.0
        || !(1.0..=100.0).contains(&quality)
        || max_width.fract() != 0.0
        || !(0.0..=8192.0).contains(&max_width)
        || max_height.fract() != 0.0
        || !(0.0..=8192.0).contains(&max_height)
        || format.fract() != 0.0
        || !(0.0..=1.0).contains(&format)
    {
        return Err(
            "compress expects quality 1..100, max dimensions 0..8192 and format 0 (WebP) or 1 (JPG)"
                .to_string(),
        );
    }
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    let max_width = if max_width == 0.0 {
        image.width()
    } else {
        max_width as u32
    };
    let max_height = if max_height == 0.0 {
        image.height()
    } else {
        max_height as u32
    };
    let image = if image.width() > max_width || image.height() > max_height {
        image.thumbnail(max_width.max(1), max_height.max(1))
    } else {
        image
    };
    if format == 1.0 {
        let output = reserve_path(&sibling_path(source, "jpg", suffix, 1))?;
        save_jpeg_atomic(&flatten_on_white(image), &output, quality as u8)?;
        Ok(output)
    } else {
        let output = reserve_path(&sibling_path(source, "webp", suffix, 1))?;
        save_atomic(&image, &output, image::ImageFormat::WebP)?;
        Ok(output)
    }
}

pub fn edit_fixed_to_sibling(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    let edited = image.brighten(8).adjust_contrast(8.0).huerotate(2);
    save_png_tool(source, edited, suffix)
}

pub fn add_white_background_to_sibling(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    save_png_tool(source, flatten_on_white(image), suffix)
}

pub fn add_background_with_parameters_to_sibling(
    source: &Path,
    red: f64,
    green: f64,
    blue: f64,
    padding_percent: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    add_background_with_mode_to_sibling(source, red, green, blue, padding_percent, 0.0, suffix)
}

pub fn add_background_with_mode_to_sibling(
    source: &Path,
    red: f64,
    green: f64,
    blue: f64,
    padding_percent: f64,
    mode: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    let values = [red, green, blue, padding_percent];
    if values.iter().any(|value| !value.is_finite())
        || !values[..3]
            .iter()
            .all(|value| (0.0..=255.0).contains(value))
        || !(0.0..=100.0).contains(&padding_percent)
        || !mode.is_finite()
        || mode.fract() != 0.0
        || !(0.0..=1.0).contains(&mode)
    {
        return Err(
            "background RGB must be 0..255, padding 0..100% and mode 0 (solid) or 1 (gradient)"
                .to_string(),
        );
    }
    let source_path = source;
    let image =
        image::open(source_path).map_err(|error| format!("could not decode image: {error}"))?;
    let source_image = image.to_rgba8();
    let pad_x = (f64::from(source_image.width()) * padding_percent / 100.0).round() as u32;
    let pad_y = (f64::from(source_image.height()) * padding_percent / 100.0).round() as u32;
    let width = source_image
        .width()
        .checked_add(pad_x.saturating_mul(2))
        .ok_or_else(|| "background canvas is too large".to_string())?;
    let height = source_image
        .height()
        .checked_add(pad_y.saturating_mul(2))
        .ok_or_else(|| "background canvas is too large".to_string())?;
    let mut canvas = ImageBuffer::from_pixel(width, height, Rgba([0, 0, 0, 255]));
    for y in 0..height {
        let factor = if mode == 1.0 {
            y as f64 / height.saturating_sub(1).max(1) as f64
        } else {
            0.0
        };
        let color = Rgba([
            blend_to_white(red, factor),
            blend_to_white(green, factor),
            blend_to_white(blue, factor),
            255,
        ]);
        for x in 0..width {
            canvas.put_pixel(x, y, color);
        }
    }
    imageops::overlay(
        &mut canvas,
        &source_image,
        i64::from(pad_x),
        i64::from(pad_y),
    );
    save_png_tool(source_path, DynamicImage::ImageRgba8(canvas), suffix)
}

fn blend_to_white(value: f64, factor: f64) -> u8 {
    (value + (255.0 - value) * factor).round().clamp(0.0, 255.0) as u8
}

pub fn redact_center_to_sibling(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    let mut canvas = image.to_rgba8();
    let left = canvas.width() / 3;
    let top = canvas.height() / 3;
    let right = canvas.width().saturating_sub(left);
    let bottom = canvas.height().saturating_sub(top);
    for y in top..bottom {
        for x in left..right {
            canvas.put_pixel(x, y, Rgba([255, 255, 255, 255]));
        }
    }
    save_png_tool(source, DynamicImage::ImageRgba8(canvas), suffix)
}

pub fn annotate_frame_to_sibling(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    annotate_with_mode_to_sibling(source, 6.0, 255.0, 78.0, 72.0, 0.0, suffix)
}

pub fn annotate_frame_with_parameters_to_sibling(
    source: &Path,
    thickness: f64,
    red: f64,
    green: f64,
    blue: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    annotate_with_mode_to_sibling(source, thickness, red, green, blue, 0.0, suffix)
}

pub fn annotate_with_mode_to_sibling(
    source: &Path,
    thickness: f64,
    red: f64,
    green: f64,
    blue: f64,
    mode: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    if ![thickness, red, green, blue]
        .iter()
        .all(|value| value.is_finite())
        || !(1.0..=100.0).contains(&thickness)
        || ![red, green, blue]
            .iter()
            .all(|value| (0.0..=255.0).contains(value))
        || !mode.is_finite()
        || mode.fract() != 0.0
        || !(0.0..=2.0).contains(&mode)
    {
        return Err(
            "thickness must be 1..100, RGB channels 0..255 and mode 0 (frame), 1 (arrow) or 2 (highlight)"
                .to_string(),
        );
    }
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    let mut canvas = image.to_rgba8();
    let thickness = (thickness.round() as u32).min(canvas.width().min(canvas.height()).max(1));
    let color = Rgba([
        red.round() as u8,
        green.round() as u8,
        blue.round() as u8,
        255,
    ]);
    match mode as u8 {
        0 => {
            for y in 0..canvas.height() {
                for x in 0..canvas.width() {
                    if x < thickness
                        || y < thickness
                        || x >= canvas.width().saturating_sub(thickness)
                        || y >= canvas.height().saturating_sub(thickness)
                    {
                        canvas.put_pixel(x, y, color);
                    }
                }
            }
        }
        1 => {
            let start = (thickness, canvas.height().saturating_sub(thickness + 1));
            let end = (canvas.width().saturating_sub(thickness + 1), thickness);
            draw_line(&mut canvas, start, end, color, thickness);
            let head = thickness
                .saturating_mul(2)
                .min(canvas.width().min(canvas.height()).max(1));
            draw_line(
                &mut canvas,
                end,
                (end.0.saturating_sub(head), end.1.saturating_add(head)),
                color,
                thickness,
            );
            draw_line(
                &mut canvas,
                end,
                (end.0.saturating_sub(head / 2), end.1.saturating_add(head)),
                color,
                thickness,
            );
        }
        2 => {
            let highlight = Rgba([color[0], color[1], color[2], 96]);
            let left = canvas.width() / 4;
            let top = canvas.height() / 4;
            let right = canvas.width().saturating_mul(3) / 4;
            let bottom = canvas.height().saturating_mul(3) / 4;
            for y in top..bottom {
                for x in left..right {
                    let base = *canvas.get_pixel(x, y);
                    canvas.put_pixel(x, y, alpha_over(base, highlight));
                }
            }
        }
        _ => unreachable!(),
    }
    save_png_tool(source, DynamicImage::ImageRgba8(canvas), suffix)
}

fn draw_line(
    canvas: &mut ImageBuffer<Rgba<u8>, Vec<u8>>,
    start: (u32, u32),
    end: (u32, u32),
    color: Rgba<u8>,
    thickness: u32,
) {
    let mut x0 = start.0 as i64;
    let mut y0 = start.1 as i64;
    let x1 = end.0 as i64;
    let y1 = end.1 as i64;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    loop {
        stamp(canvas, x0, y0, color, thickness);
        if x0 == x1 && y0 == y1 {
            break;
        }
        let twice = 2 * error;
        if twice >= dy {
            error += dy;
            x0 += sx;
        }
        if twice <= dx {
            error += dx;
            y0 += sy;
        }
    }
}

fn stamp(canvas: &mut ImageBuffer<Rgba<u8>, Vec<u8>>, x: i64, y: i64, color: Rgba<u8>, size: u32) {
    let radius = i64::from(size.max(1) / 2);
    for yy in y - radius..=y + radius {
        for xx in x - radius..=x + radius {
            if xx >= 0 && yy >= 0 && (xx as u32) < canvas.width() && (yy as u32) < canvas.height() {
                canvas.put_pixel(xx as u32, yy as u32, color);
            }
        }
    }
}

fn alpha_over(base: Rgba<u8>, overlay: Rgba<u8>) -> Rgba<u8> {
    let alpha = f64::from(overlay[3]) / 255.0;
    Rgba([
        (f64::from(overlay[0]) * alpha + f64::from(base[0]) * (1.0 - alpha)).round() as u8,
        (f64::from(overlay[1]) * alpha + f64::from(base[1]) * (1.0 - alpha)).round() as u8,
        (f64::from(overlay[2]) * alpha + f64::from(base[2]) * (1.0 - alpha)).round() as u8,
        255,
    ])
}

pub fn strip_metadata_to_sibling(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    // Decoding and re-encoding through the image crate intentionally drops
    // EXIF/XMP chunks that are not represented in the pixel buffer.
    save_png_tool(source, image, suffix)
}

pub fn edit_png_metadata_to_sibling(
    source: &Path,
    title: &str,
    author: &str,
    comment: &str,
    suffix: &str,
) -> Result<PathBuf, String> {
    for (name, value) in [("Title", title), ("Author", author), ("Comment", comment)] {
        if value.contains('\0') || value.chars().count() > 512 {
            return Err(format!(
                "PNG {name} metadata must be at most 512 characters and contain no NUL"
            ));
        }
    }
    let image = image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    let rgba = image.to_rgba8();
    let output = reserve_path(&sibling_path(source, "png", suffix, 1))?;
    let temporary = output.with_extension("png-tmp");
    let result = (|| {
        let file = fs::File::create(&temporary)
            .map_err(|error| format!("could not create temporary metadata PNG: {error}"))?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), rgba.width(), rgba.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        if !title.is_empty() {
            encoder
                .add_itxt_chunk("Title".to_string(), title.to_string())
                .map_err(|error| format!("could not write PNG title metadata: {error}"))?;
        }
        if !author.is_empty() {
            encoder
                .add_itxt_chunk("Author".to_string(), author.to_string())
                .map_err(|error| format!("could not write PNG author metadata: {error}"))?;
        }
        if !comment.is_empty() {
            encoder
                .add_itxt_chunk("Comment".to_string(), comment.to_string())
                .map_err(|error| format!("could not write PNG comment metadata: {error}"))?;
        }
        let mut writer = encoder
            .write_header()
            .map_err(|error| format!("could not start metadata PNG: {error}"))?;
        writer
            .write_image_data(rgba.as_raw())
            .map_err(|error| format!("could not write metadata PNG pixels: {error}"))?;
        writer
            .finish()
            .map_err(|error| format!("could not finish metadata PNG: {error}"))?;
        fs::rename(&temporary, &output)
            .map_err(|error| format!("could not finalize metadata PNG: {error}"))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map(|()| output)
}

pub fn flatten_on_white(image: DynamicImage) -> DynamicImage {
    let rgba = image.to_rgba8();
    let mut canvas =
        ImageBuffer::from_pixel(rgba.width(), rgba.height(), Rgba([255, 255, 255, 255]));
    imageops::overlay(&mut canvas, &rgba, 0, 0);
    DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(canvas).to_rgb8())
}

fn save_atomic(
    image: &DynamicImage,
    output: &Path,
    format: image::ImageFormat,
) -> Result<(), String> {
    let temporary = output.with_extension(format!(
        "{}tmp",
        output
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("png")
    ));
    image
        .save_with_format(&temporary, format)
        .map_err(|error| format!("could not encode image: {error}"))?;
    fs::rename(&temporary, output).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("could not finalize image output: {error}")
    })
}

fn save_jpeg_atomic(image: &DynamicImage, output: &Path, quality: u8) -> Result<(), String> {
    let temporary = output.with_extension("jpg-tmp");
    let result = (|| {
        let mut file = fs::File::create(&temporary)
            .map_err(|error| format!("could not create temporary JPEG: {error}"))?;
        let rgb = image.to_rgb8();
        let mut encoder = JpegEncoder::new_with_quality(&mut file, quality);
        encoder
            .encode_image(&rgb)
            .map_err(|error| format!("could not encode JPEG: {error}"))?;
        file.flush()
            .map_err(|error| format!("could not flush temporary JPEG: {error}"))?;
        fs::rename(&temporary, output)
            .map_err(|error| format!("could not finalize image output: {error}"))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn save_png_tool(source: &Path, image: DynamicImage, suffix: &str) -> Result<PathBuf, String> {
    let output = reserve_path(&sibling_path(source, "png", suffix, 1))?;
    save_atomic(&image, &output, image::ImageFormat::Png)?;
    Ok(output)
}

fn region_bounds(
    image_width: u32,
    image_height: u32,
    x_percent: f64,
    y_percent: f64,
    width_percent: f64,
    height_percent: f64,
) -> Result<(u32, u32, u32, u32), String> {
    let values = [x_percent, y_percent, width_percent, height_percent];
    if values
        .iter()
        .any(|value| !value.is_finite() || *value < 0.0 || *value > 100.0)
        || width_percent <= 0.0
        || height_percent <= 0.0
        || x_percent + width_percent > 100.0
        || y_percent + height_percent > 100.0
    {
        return Err("region values must stay inside 0..100 percent".to_string());
    }
    let left = ((image_width as f64 * x_percent / 100.0).round() as u32)
        .min(image_width.saturating_sub(1));
    let top = ((image_height as f64 * y_percent / 100.0).round() as u32)
        .min(image_height.saturating_sub(1));
    let right = ((image_width as f64 * (x_percent + width_percent) / 100.0).round() as u32)
        .min(image_width);
    let bottom = ((image_height as f64 * (y_percent + height_percent) / 100.0).round() as u32)
        .min(image_height);
    let width = right.saturating_sub(left).max(1);
    let height = bottom.saturating_sub(top).max(1);
    Ok((left, top, width, height))
}

fn reserve_path(candidate: &Path) -> Result<PathBuf, String> {
    if !candidate.exists() {
        return Ok(candidate.to_path_buf());
    }
    let stem = candidate
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("image");
    let extension = candidate
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("png");
    for index in 2..=1000 {
        let path = candidate
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(format!("{stem}-{index}.{extension}"));
        if !path.exists() {
            return Ok(path);
        }
    }
    Err("could not find a free image-tool output filename".to_string())
}

fn sibling_path(source: &Path, extension: &str, suffix: &str, number: u32) -> PathBuf {
    let stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("image");
    let number_suffix = if number == 1 {
        String::new()
    } else {
        format!("-{number}")
    };
    source
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!("{stem}-{suffix}{number_suffix}.{extension}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn root() -> PathBuf {
        std::env::temp_dir().join(format!(
            "tanjerin-image-tools-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn crop_writes_square_png_without_touching_source() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("source.png");
        let image =
            DynamicImage::ImageRgba8(ImageBuffer::from_pixel(12, 8, Rgba([10, 20, 30, 255])));
        image.save(&source).unwrap();
        let output = crop_center_to_sibling(&source, "cropped").unwrap();
        assert_eq!(image::open(&output).unwrap().dimensions(), (8, 8));
        assert!(source.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn crop_aspect_presets_keep_the_requested_contour() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("aspect.png");
        DynamicImage::ImageRgba8(ImageBuffer::from_pixel(160, 100, Rgba([10, 20, 30, 255])))
            .save(&source)
            .unwrap();
        let square =
            crop_region_with_aspect_to_sibling(&source, 0.0, 0.0, 100.0, 100.0, 1.0, "square")
                .unwrap();
        let square_size = image::open(square).unwrap().dimensions();
        assert_eq!(square_size.0, square_size.1);
        let wide = crop_region_with_aspect_to_sibling(&source, 0.0, 0.0, 100.0, 100.0, 2.0, "wide")
            .unwrap();
        let wide_size = image::open(wide).unwrap().dimensions();
        assert!((wide_size.0 as f64 / wide_size.1 as f64 - 16.0 / 9.0).abs() < 0.03);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn collage_writes_a_decodable_grid() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let mut sources = Vec::new();
        for index in 0..2 {
            let source = root.join(format!("{index}.png"));
            DynamicImage::ImageRgb8(ImageBuffer::from_pixel(
                8,
                8,
                image::Rgb([index * 20, 0, 0]),
            ))
            .save(&source)
            .unwrap();
            sources.push(source);
        }
        let output = create_collage_to_sibling(&sources, "collage").unwrap();
        assert_eq!(image::open(&output).unwrap().dimensions(), (640, 320));
        assert!(sources.iter().all(|source| source.is_file()));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parameterized_collage_uses_layout_values_and_preserves_sources() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let mut sources = Vec::new();
        for index in 0..2 {
            let source = root.join(format!("parameterized-{index}.png"));
            DynamicImage::ImageRgb8(ImageBuffer::from_pixel(
                8,
                8,
                image::Rgb([index * 20, 0, 0]),
            ))
            .save(&source)
            .unwrap();
            sources.push(source);
        }
        let output = create_collage_with_parameters_to_sibling(
            &sources,
            1.0,
            64.0,
            8.0,
            12.0,
            "collage-parameterized",
        )
        .unwrap();
        assert_eq!(image::open(&output).unwrap().dimensions(), (80, 152));
        assert!(sources.iter().all(|source| source.is_file()));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn collage_row_and_column_layouts_are_real_outputs() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let mut sources = Vec::new();
        for index in 0..3 {
            let source = root.join(format!("layout-{index}.png"));
            DynamicImage::ImageRgb8(ImageBuffer::from_pixel(
                8,
                8,
                image::Rgb([index * 20, 0, 0]),
            ))
            .save(&source)
            .unwrap();
            sources.push(source);
        }
        let row = create_collage_with_layout_to_sibling(&sources, 2.0, 64.0, 4.0, 0.0, 1.0, "row")
            .unwrap();
        assert_eq!(image::open(row).unwrap().dimensions(), (208, 72));
        let column =
            create_collage_with_layout_to_sibling(&sources, 2.0, 64.0, 4.0, 0.0, 2.0, "column")
                .unwrap();
        assert_eq!(image::open(column).unwrap().dimensions(), (72, 208));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn compression_parameters_resize_and_encode_jpeg_without_touching_source() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("large.png");
        DynamicImage::ImageRgba8(ImageBuffer::from_pixel(120, 80, Rgba([40, 90, 160, 255])))
            .save(&source)
            .unwrap();
        let output =
            compress_with_parameters_to_sibling(&source, 82.0, 60.0, 60.0, 1.0, "small").unwrap();
        assert_eq!(image::open(&output).unwrap().dimensions(), (60, 40));
        assert_eq!(
            output.extension().and_then(|value| value.to_str()),
            Some("jpg")
        );
        assert!(source.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn redact_blur_writes_a_new_decodable_copy() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("redact.png");
        let mut image = ImageBuffer::from_pixel(20, 20, Rgba([0, 0, 0, 255]));
        image.put_pixel(10, 10, Rgba([255, 255, 255, 255]));
        DynamicImage::ImageRgba8(image).save(&source).unwrap();
        let output =
            redact_region_with_mode_to_sibling(&source, 25.0, 25.0, 50.0, 50.0, 1.0, "blurred")
                .unwrap();
        let decoded = image::open(&output).unwrap();
        assert_eq!(decoded.dimensions(), (20, 20));
        assert!(source.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn redact_supports_multiple_masks_and_preserves_source() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("multi-redact.png");
        let original =
            DynamicImage::ImageRgba8(ImageBuffer::from_pixel(20, 10, Rgba([10, 20, 30, 255])));
        original.save(&source).unwrap();
        let output = redact_regions_with_mode_to_sibling(
            &source,
            &[
                RedactRegion {
                    x_percent: 0.0,
                    y_percent: 0.0,
                    width_percent: 20.0,
                    height_percent: 100.0,
                },
                RedactRegion {
                    x_percent: 80.0,
                    y_percent: 0.0,
                    width_percent: 20.0,
                    height_percent: 100.0,
                },
            ],
            0.0,
            "multi-redacted",
        )
        .unwrap();
        let result = image::open(&output).unwrap().to_rgba8();
        assert_eq!(*result.get_pixel(1, 5), Rgba([255, 255, 255, 255]));
        assert_eq!(*result.get_pixel(18, 5), Rgba([255, 255, 255, 255]));
        assert_eq!(*result.get_pixel(10, 5), Rgba([10, 20, 30, 255]));
        assert_eq!(
            image::open(&source).unwrap().to_rgba8(),
            original.to_rgba8()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn fixed_image_tools_write_copies_without_touching_source() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("source.png");
        DynamicImage::ImageRgba8(ImageBuffer::from_pixel(12, 8, Rgba([10, 20, 30, 120])))
            .save(&source)
            .unwrap();
        for output in [
            compress_to_sibling(&source, "compressed").unwrap(),
            edit_fixed_to_sibling(&source, "edited").unwrap(),
            add_white_background_to_sibling(&source, "background").unwrap(),
            redact_center_to_sibling(&source, "redacted").unwrap(),
            annotate_frame_to_sibling(&source, "annotated").unwrap(),
            strip_metadata_to_sibling(&source, "clean").unwrap(),
        ] {
            assert!(output.is_file());
            assert!(image::open(output).is_ok());
        }
        assert!(source.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn png_metadata_editor_writes_itxt_and_preserves_source() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("metadata.png");
        DynamicImage::ImageRgba8(ImageBuffer::from_pixel(4, 3, Rgba([12, 34, 56, 255])))
            .save(&source)
            .unwrap();
        let original = fs::read(&source).unwrap();
        let output = edit_png_metadata_to_sibling(
            &source,
            "Sample title",
            "Tanjerin",
            "Offline copy",
            "metadata",
        )
        .unwrap();
        let decoder = png::Decoder::new(std::io::BufReader::new(fs::File::open(&output).unwrap()));
        let reader = decoder.read_info().unwrap();
        let entries = &reader.info().utf8_text;
        assert!(entries.iter().any(|entry| {
            entry.keyword == "Title" && entry.get_text().unwrap() == "Sample title"
        }));
        assert!(entries
            .iter()
            .any(|entry| { entry.keyword == "Author" && entry.get_text().unwrap() == "Tanjerin" }));
        assert!(entries.iter().any(|entry| {
            entry.keyword == "Comment" && entry.get_text().unwrap() == "Offline copy"
        }));
        assert_eq!(fs::read(&source).unwrap(), original);
        assert!(output.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parameterized_image_tools_use_regions_and_preserve_source() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("source.png");
        let original =
            DynamicImage::ImageRgba8(ImageBuffer::from_pixel(20, 10, Rgba([10, 20, 30, 255])));
        original.save(&source).unwrap();
        let cropped = crop_region_to_sibling(&source, 25.0, 10.0, 50.0, 60.0, "crop").unwrap();
        assert_eq!(image::open(&cropped).unwrap().dimensions(), (10, 6));
        let edited =
            edit_with_parameters_to_sibling(&source, 10.0, 5.0, 2.0, 25.0, "edit").unwrap();
        assert!(edited.is_file());
        let grayscale =
            edit_with_parameters_to_sibling(&source, 0.0, 0.0, 0.0, -100.0, "grayscale").unwrap();
        let grayscale_pixel = image::open(&grayscale)
            .unwrap()
            .to_rgba8()
            .get_pixel(0, 0)
            .0;
        assert_eq!(grayscale_pixel[0], grayscale_pixel[1]);
        assert_eq!(grayscale_pixel[1], grayscale_pixel[2]);
        let background = add_background_with_parameters_to_sibling(
            &source,
            1.0,
            2.0,
            3.0,
            50.0,
            "background-parameterized",
        )
        .unwrap();
        let background_image = image::open(&background).unwrap().to_rgba8();
        assert_eq!(background_image.dimensions(), (40, 20));
        assert_eq!(*background_image.get_pixel(0, 0), Rgba([1, 2, 3, 255]));
        let gradient = add_background_with_mode_to_sibling(
            &source,
            1.0,
            2.0,
            3.0,
            50.0,
            1.0,
            "background-gradient",
        )
        .unwrap();
        let gradient_image = image::open(&gradient).unwrap().to_rgba8();
        assert!(gradient_image.get_pixel(0, 0).0[0] < gradient_image.get_pixel(0, 19).0[0]);
        let redacted = redact_region_to_sibling(&source, 25.0, 0.0, 50.0, 100.0, "redact").unwrap();
        let redacted_image = image::open(&redacted).unwrap().to_rgba8();
        assert_eq!(*redacted_image.get_pixel(10, 5), Rgba([255, 255, 255, 255]));
        let annotated = annotate_frame_with_parameters_to_sibling(
            &source,
            2.0,
            10.0,
            20.0,
            30.0,
            "annotated-parameterized",
        )
        .unwrap();
        assert_eq!(
            *image::open(&annotated).unwrap().to_rgba8().get_pixel(0, 0),
            Rgba([10, 20, 30, 255])
        );
        let arrow =
            annotate_with_mode_to_sibling(&source, 2.0, 255.0, 0.0, 0.0, 1.0, "arrow").unwrap();
        assert!(image::open(&arrow).is_ok());
        let highlight =
            annotate_with_mode_to_sibling(&source, 2.0, 255.0, 0.0, 0.0, 2.0, "highlight").unwrap();
        assert!(image::open(&highlight).is_ok());
        assert_eq!(image::open(&source).unwrap().dimensions(), (20, 10));
        assert_eq!(
            image::open(&source).unwrap().to_rgba8(),
            original.to_rgba8()
        );
        assert!(region_bounds(20, 10, 90.0, 0.0, 20.0, 10.0).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn image_edit_transform_modes_change_orientation_without_touching_source() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("transform.png");
        let mut pixels = ImageBuffer::from_pixel(3, 2, Rgba([0, 0, 0, 255]));
        pixels.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        pixels.put_pixel(2, 1, Rgba([0, 255, 0, 255]));
        DynamicImage::ImageRgba8(pixels).save(&source).unwrap();
        let original = fs::read(&source).unwrap();

        let flipped =
            edit_with_transform_to_sibling(&source, 0.0, 0.0, 0.0, 0.0, 3.0, "flip").unwrap();
        assert_eq!(image::open(&flipped).unwrap().dimensions(), (3, 2));
        assert_eq!(
            image::open(&flipped).unwrap().to_rgba8().get_pixel(2, 0),
            &Rgba([255, 0, 0, 255])
        );

        let rotated =
            edit_with_transform_to_sibling(&source, 0.0, 0.0, 0.0, 0.0, 5.0, "rotate").unwrap();
        assert_eq!(image::open(&rotated).unwrap().dimensions(), (2, 3));
        assert_eq!(fs::read(&source).unwrap(), original);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn image_edit_rejects_unknown_transform_mode() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("invalid-mode.png");
        DynamicImage::ImageRgba8(ImageBuffer::from_pixel(2, 2, Rgba([1, 2, 3, 255])))
            .save(&source)
            .unwrap();
        let error =
            edit_with_transform_to_sibling(&source, 0.0, 0.0, 0.0, 0.0, 8.0, "bad").unwrap_err();
        assert!(error.contains("mode 0..7"));
        fs::remove_dir_all(root).unwrap();
    }
}
