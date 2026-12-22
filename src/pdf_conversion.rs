use std::{
    fs,
    path::{Path, PathBuf},
};

use image::{DynamicImage, ImageFormat, RgbaImage};
use lopdf::{Dictionary, Document, Object};
use pdf_render::{
    pdf_interpret::{pdf_syntax::Pdf, InterpreterSettings},
    render, RenderSettings,
};

use crate::capabilities::ImageTarget;

// The product spec promises print-quality page exports. Keep this explicit so
// PNG/JPG output does not silently depend on a renderer default.
const PDF_RENDER_DPI: f32 = 300.0;

pub fn pdf_page_count(source: &Path) -> Result<usize, String> {
    let document =
        Document::load(source).map_err(|error| format!("could not parse PDF: {error}"))?;
    let count = document.get_pages().len();
    if count == 0 {
        return Err("PDF contains no pages".to_string());
    }
    Ok(count)
}

/// Writes the standard PDF Info fields into a new sibling copy. Empty fields
/// are omitted, which also gives the user a way to clear the editable fields.
/// The page/content objects are kept intact; the source is never modified.
pub fn edit_pdf_metadata_to_sibling(
    source: &Path,
    title: &str,
    author: &str,
    subject: &str,
    suffix: &str,
) -> Result<PathBuf, String> {
    for (name, value) in [("Title", title), ("Author", author), ("Subject", subject)] {
        if value.contains('\0') || value.chars().count() > 512 {
            return Err(format!(
                "PDF {name} must be at most 512 characters and contain no NUL"
            ));
        }
    }
    let mut document = Document::load(source)
        .map_err(|error| format!("could not parse PDF metadata source: {error}"))?;
    if document.get_pages().is_empty() {
        return Err("PDF contains no pages".to_string());
    }
    let mut info = Dictionary::new();
    if !title.is_empty() {
        info.set(b"Title", Object::string_literal(title.as_bytes()));
    }
    if !author.is_empty() {
        info.set(b"Author", Object::string_literal(author.as_bytes()));
    }
    if !subject.is_empty() {
        info.set(b"Subject", Object::string_literal(subject.as_bytes()));
    }
    let info_id = document.add_object(Object::Dictionary(info));
    document.trailer.set(b"Info", Object::Reference(info_id));
    let output = reserve_pdf_file(source, suffix)?;
    let temporary = output.with_file_name(format!(
        ".tanjerin-{}-{}-metadata.pdf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or_default()
    ));
    if let Err(error) = document.save(&temporary) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("could not write PDF metadata copy: {error}"));
    }
    fs::rename(&temporary, &output).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("could not finalize PDF metadata copy: {error}")
    })?;
    Ok(output)
}

/// Recompresses eligible PDF stream objects without rasterizing pages. The
/// source is loaded into a new lopdf document and saved beside the original.
pub fn compress_pdf_to_sibling(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let mut document = Document::load(source)
        .map_err(|error| format!("could not parse PDF for compression: {error}"))?;
    if document.get_pages().is_empty() {
        return Err("PDF contains no pages".to_string());
    }
    document.compress();
    let output = reserve_pdf_file(source, suffix)?;
    let temporary = output.with_file_name(format!(
        ".tanjerin-{}-{}-compress.pdf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or_default()
    ));
    if let Err(error) = document.save(&temporary) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("could not write compressed PDF: {error}"));
    }
    fs::rename(&temporary, &output).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("could not finalize compressed PDF: {error}")
    })?;
    Ok(output)
}

pub fn compress_pdf_with_mode_to_sibling(
    source: &Path,
    mode: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    if !mode.is_finite() || mode.fract() != 0.0 || !(0.0..=2.0).contains(&mode) {
        return Err(
            "PDF compression mode must be 0 (lossless), 1 (150 DPI) or 2 (96 DPI)".to_string(),
        );
    }
    match mode as u8 {
        0 => compress_pdf_to_sibling(source, suffix),
        1 => {
            let pages = render_pages_at_dpi(source, 150.0)?;
            crate::image_conversion::write_images_to_pdf(source, &pages, suffix)
        }
        2 => {
            let pages = render_pages_at_dpi(source, 96.0)?;
            crate::image_conversion::write_images_to_pdf(source, &pages, suffix)
        }
        _ => unreachable!(),
    }
}

/// Reorders PDF page references without rendering them. The supplied order is
/// one-based and may repeat or omit page numbers, which also supports a simple
/// duplicate/delete workflow while preserving the original page objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfPageSpec {
    pub page: u32,
    pub rotation: i32,
}

pub fn organize_pdf_to_sibling(
    source: &Path,
    order: &[u32],
    suffix: &str,
) -> Result<PathBuf, String> {
    let specs = order
        .iter()
        .copied()
        .map(|page| PdfPageSpec { page, rotation: 0 })
        .collect::<Vec<_>>();
    organize_pdf_with_specs_to_sibling(source, &specs, suffix)
}

/// Reorders, duplicates, omits and rotates PDF pages without rasterizing them.
/// Rotation is clockwise and must be one of 0, 90, 180 or 270 degrees. Each
/// occurrence receives its own page dictionary so repeated pages can use
/// different rotations without mutating the source object.
pub fn organize_pdf_with_specs_to_sibling(
    source: &Path,
    specs: &[PdfPageSpec],
    suffix: &str,
) -> Result<PathBuf, String> {
    if specs.is_empty() {
        return Err("page order cannot be empty".to_string());
    }
    if specs
        .iter()
        .any(|spec| !matches!(spec.rotation, 0 | 90 | 180 | 270))
    {
        return Err("page rotation must be 0, 90, 180 or 270 degrees".to_string());
    }
    let mut document =
        Document::load(source).map_err(|error| format!("could not parse PDF: {error}"))?;
    let pages = document.get_pages();
    if pages.is_empty() {
        return Err("PDF contains no pages".to_string());
    }
    let page_ids = specs
        .iter()
        .map(|spec| {
            pages.get(&spec.page).copied().ok_or_else(|| {
                format!(
                    "page {} is outside the PDF page range 1..={}",
                    spec.page,
                    pages.len()
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let pages_root = document
        .catalog()
        .map_err(|error| format!("could not read PDF catalog: {error}"))?
        .get(b"Pages")
        .and_then(Object::as_reference)
        .map_err(|error| format!("PDF catalog has no page tree: {error}"))?;
    let output_page_ids = specs
        .iter()
        .zip(page_ids.iter().copied())
        .map(|(spec, page_id)| {
            if spec.rotation == 0 {
                return Ok(page_id);
            }
            let mut page = document
                .get_dictionary(page_id)
                .map_err(|error| format!("could not read PDF page dictionary: {error}"))?
                .clone();
            page.set("Parent", Object::Reference(pages_root));
            page.set("Rotate", Object::Integer(i64::from(spec.rotation)));
            let output_id = document.new_object_id();
            document.objects.insert(output_id, Object::Dictionary(page));
            Ok(output_id)
        })
        .collect::<Result<Vec<_>, String>>()?;
    {
        let page_tree = document
            .get_dictionary_mut(pages_root)
            .map_err(|error| format!("could not update PDF page tree: {error}"))?;
        page_tree.set(
            "Kids",
            Object::Array(
                output_page_ids
                    .iter()
                    .copied()
                    .map(Object::Reference)
                    .collect(),
            ),
        );
        page_tree.set("Count", Object::Integer(specs.len() as i64));
    }

    let output = reserve_pdf_file(source, suffix)?;
    let temporary = output.with_file_name(format!(
        ".tanjerin-{}-{}-organize.pdf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or_default()
    ));
    if let Err(error) = document.save(&temporary) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("could not write organized PDF: {error}"));
    }
    fs::rename(&temporary, &output).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("could not finalize organized PDF: {error}")
    })?;
    Ok(output)
}

fn reserve_pdf_file(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("document");
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    for number in 1..=1000 {
        let number_suffix = if number == 1 {
            String::new()
        } else {
            format!("-{number}")
        };
        let output = parent.join(format!("{stem}-{suffix}{number_suffix}.pdf"));
        if !output.exists() {
            return Ok(output);
        }
    }
    Err("could not find a free organized PDF filename".to_string())
}

pub fn merge_pdfs_to_sibling(sources: &[PathBuf], suffix: &str) -> Result<PathBuf, String> {
    if sources.len() < 2 {
        return Err("MERGE PDF requires at least two PDF files".to_string());
    }
    let mut pages = Vec::new();
    for source in sources {
        let detected = crate::detection::detect_path(source)
            .map_err(|error| format!("could not inspect PDF: {error}"))?;
        if detected.kind != crate::detection::FileKind::Pdf {
            return Err("all files in a PDF merge must be valid PDFs".to_string());
        }
        pages.extend(render_pages(source)?);
    }
    crate::image_conversion::write_images_to_pdf(
        sources
            .first()
            .ok_or_else(|| "no PDF sources".to_string())?,
        &pages,
        suffix,
    )
}

pub fn split_pdf_to_folder(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let pages = render_pages(source)?;
    if pages.is_empty() {
        return Err("PDF contains no pages".to_string());
    }
    let output_dir = reserve_output_dir(source, "pdf", suffix)?;
    for (index, image) in pages.iter().enumerate() {
        let name = output_dir.join(format!("page-{:03}.pdf", index + 1));
        let helper_source = output_dir.join(format!("page-{:03}", index + 1));
        if let Err(error) = crate::image_conversion::write_images_to_pdf(
            &helper_source,
            std::slice::from_ref(image),
            "page",
        ) {
            let _ = fs::remove_dir_all(&output_dir);
            return Err(error);
        }
        let generated = output_dir.join(format!("page-{:03}-page.pdf", index + 1));
        if generated.exists() {
            fs::rename(&generated, &name)
                .map_err(|error| format!("could not finalize split page: {error}"))?;
        } else {
            // The helper reserves beside its source; this branch is kept as a
            // clear failure instead of silently writing outside the split folder.
            let _ = fs::remove_dir_all(&output_dir);
            return Err("could not finalize split PDF page".to_string());
        }
    }
    Ok(output_dir)
}

pub(crate) fn render_pages(source: &Path) -> Result<Vec<DynamicImage>, String> {
    render_pages_at_dpi(source, PDF_RENDER_DPI as f64)
}

/// Renders at most `max_pages` pages at a low DPI for on-screen thumbnails.
pub fn render_thumbnails(
    source: &Path,
    dpi: f64,
    max_pages: usize,
) -> Result<Vec<DynamicImage>, String> {
    render_pages_limited(source, dpi, max_pages)
}

fn render_pages_at_dpi(source: &Path, dpi: f64) -> Result<Vec<DynamicImage>, String> {
    render_pages_limited(source, dpi, usize::MAX)
}

fn render_pages_limited(
    source: &Path,
    dpi: f64,
    max_pages: usize,
) -> Result<Vec<DynamicImage>, String> {
    if !dpi.is_finite() || !(36.0..=600.0).contains(&dpi) {
        return Err("PDF render DPI must be between 36 and 600".to_string());
    }
    let bytes = fs::read(source).map_err(|error| format!("could not read PDF: {error}"))?;
    let pdf = Pdf::new(bytes).map_err(|error| format!("could not parse PDF: {error:?}"))?;
    let pages = pdf.pages();
    if pages.is_empty() {
        return Err("PDF contains no pages".to_string());
    }
    let scale = dpi as f32 / 72.0;
    let settings = RenderSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: pdf_render::vello_cpu::color::palette::css::WHITE,
        ..Default::default()
    };
    let interpreter_settings = InterpreterSettings::default();
    pages
        .iter()
        .take(max_pages)
        .enumerate()
        .map(|(index, page)| {
            let pixmap = render(page, &interpreter_settings, &settings);
            RgbaImage::from_raw(
                pixmap.width() as u32,
                pixmap.height() as u32,
                pixmap.data_as_u8_slice().to_vec(),
            )
            .map(DynamicImage::ImageRgba8)
            .ok_or_else(|| format!("renderer returned invalid pixels for page {}", index + 1))
        })
        .collect()
}

/// Render every PDF page into a sibling directory and return that directory.
///
/// The directory is reserved with `create_dir`, so an existing result is never
/// overwritten. If a later page fails, only the directory created by this call
/// is removed.
pub fn convert_pdf_to_images(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
) -> Result<PathBuf, String> {
    let format = match target {
        ImageTarget::Png => ImageFormat::Png,
        ImageTarget::Jpeg => ImageFormat::Jpeg,
        _ => return Err("PDF rasterization supports PNG and JPG only".to_string()),
    };
    let bytes = fs::read(source).map_err(|error| format!("could not read PDF: {error}"))?;
    let pdf = Pdf::new(bytes).map_err(|error| format!("could not parse PDF: {error:?}"))?;
    let pages = pdf.pages();
    if pages.is_empty() {
        return Err("PDF contains no pages".to_string());
    }

    let output_dir = reserve_output_dir(source, target.extension(), suffix)?;
    let scale = PDF_RENDER_DPI / 72.0;
    let settings = RenderSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: pdf_render::vello_cpu::color::palette::css::WHITE,
        ..Default::default()
    };
    let interpreter_settings = InterpreterSettings::default();

    for (index, page) in pages.iter().enumerate() {
        let pixmap = render(page, &interpreter_settings, &settings);
        let image = RgbaImage::from_raw(
            pixmap.width() as u32,
            pixmap.height() as u32,
            pixmap.data_as_u8_slice().to_vec(),
        )
        .ok_or_else(|| format!("renderer returned invalid pixels for page {}", index + 1))?;
        let image = if format == ImageFormat::Jpeg {
            DynamicImage::ImageRgba8(image).to_rgb8().into()
        } else {
            DynamicImage::ImageRgba8(image)
        };
        let path = output_dir.join(format!("page-{:03}.{}", index + 1, target.extension()));
        if let Err(error) = image.save_with_format(&path, format) {
            let _ = fs::remove_dir_all(&output_dir);
            return Err(format!("could not write page {}: {error}", index + 1));
        }
    }

    Ok(output_dir)
}

fn reserve_output_dir(source: &Path, extension: &str, suffix: &str) -> Result<PathBuf, String> {
    let stem = source
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    for number in 1..=1000 {
        let number_suffix = if number == 1 {
            String::new()
        } else {
            format!("-{number}")
        };
        let directory = parent.join(format!("{stem}-{suffix}-{extension}{number_suffix}"));
        match fs::create_dir(&directory) {
            Ok(()) => return Ok(directory),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("could not create output folder: {error}")),
        }
    }
    Err("could not find a free output folder".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_conversion;
    use image::GenericImageView;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn renders_pdf_pages_into_a_sibling_folder_without_overwriting_source() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-pdf-images-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source_image = root.join("source.png");
        image::DynamicImage::new_rgb8(8, 6)
            .save_with_format(&source_image, ImageFormat::Png)
            .unwrap();
        let source_pdf =
            image_conversion::convert_to_sibling(&source_image, ImageTarget::Pdf, "source")
                .unwrap();

        let png_dir = convert_pdf_to_images(&source_pdf, ImageTarget::Png, "converted").unwrap();
        let png = png_dir.join("page-001.png");
        assert!(png_dir.is_dir());
        let (width, height) = image::open(&png).unwrap().dimensions();
        assert!(width >= 8 && height >= 6);

        let jpg_dir = convert_pdf_to_images(&source_pdf, ImageTarget::Jpeg, "converted").unwrap();
        assert!(jpg_dir.is_dir());
        assert!(jpg_dir.join("page-001.jpg").is_file());
        assert!(source_pdf.is_file());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn merges_and_splits_pdf_pages_without_touching_sources() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-pdf-tools-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let first_image = root.join("first.png");
        let second_image = root.join("second.png");
        DynamicImage::new_rgb8(12, 8)
            .save_with_format(&first_image, ImageFormat::Png)
            .unwrap();
        DynamicImage::new_rgb8(9, 11)
            .save_with_format(&second_image, ImageFormat::Png)
            .unwrap();
        let first_pdf =
            image_conversion::convert_to_sibling(&first_image, ImageTarget::Pdf, "source").unwrap();
        let second_pdf =
            image_conversion::convert_to_sibling(&second_image, ImageTarget::Pdf, "source")
                .unwrap();
        let merged =
            merge_pdfs_to_sibling(&[first_pdf.clone(), second_pdf.clone()], "merged").unwrap();
        assert_eq!(
            Pdf::new(fs::read(&merged).unwrap()).unwrap().pages().len(),
            2
        );
        let split = split_pdf_to_folder(&merged, "split").unwrap();
        assert!(split.join("page-001.pdf").is_file());
        assert!(split.join("page-002.pdf").is_file());
        let compressed = compress_pdf_to_sibling(&merged, "compressed").unwrap();
        assert!(compressed.is_file());
        assert_eq!(
            Pdf::new(fs::read(&compressed).unwrap())
                .unwrap()
                .pages()
                .len(),
            2
        );
        let raster_compressed =
            compress_pdf_with_mode_to_sibling(&merged, 1.0, "compressed-150").unwrap();
        assert_eq!(
            Pdf::new(fs::read(&raster_compressed).unwrap())
                .unwrap()
                .pages()
                .len(),
            2
        );
        assert!(first_pdf.is_file() && second_pdf.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn organizes_pdf_page_tree_without_rasterizing_or_touching_source() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-pdf-organize-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let mut images = Vec::new();
        for index in 0..2 {
            let image_path = root.join(format!("page-{index}.png"));
            DynamicImage::new_rgb8(10 + index, 10 + index)
                .save_with_format(&image_path, ImageFormat::Png)
                .unwrap();
            images.push(image_path);
        }
        let pdfs = images
            .iter()
            .map(|image| image_conversion::convert_to_sibling(image, ImageTarget::Pdf, "source"))
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let source = merge_pdfs_to_sibling(&pdfs, "source-merged").unwrap();
        let before = Document::load(&source).unwrap();
        let before_pages = before.get_pages();
        let output = organize_pdf_to_sibling(&source, &[2, 1, 2], "organized").unwrap();
        let organized = Document::load(&output).unwrap();
        let after_pages = organized.get_pages();
        assert_eq!(after_pages.len(), 3);
        assert_eq!(after_pages.get(&1), before_pages.get(&2));
        assert_eq!(after_pages.get(&2), before_pages.get(&1));
        assert_eq!(after_pages.get(&3), before_pages.get(&2));
        assert!(source.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn organizes_pdf_pages_with_independent_rotations() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-pdf-rotation-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source_image = root.join("page.png");
        DynamicImage::new_rgb8(12, 8)
            .save_with_format(&source_image, ImageFormat::Png)
            .unwrap();
        let source =
            image_conversion::convert_to_sibling(&source_image, ImageTarget::Pdf, "source")
                .unwrap();
        let output = organize_pdf_with_specs_to_sibling(
            &source,
            &[
                PdfPageSpec {
                    page: 1,
                    rotation: 90,
                },
                PdfPageSpec {
                    page: 1,
                    rotation: 270,
                },
            ],
            "rotated",
        )
        .unwrap();
        let document = Document::load(&output).unwrap();
        let pages = document.get_pages();
        assert_eq!(pages.len(), 2);
        assert_eq!(
            document
                .get_dictionary(*pages.get(&1).unwrap())
                .unwrap()
                .get(b"Rotate")
                .unwrap()
                .as_i64()
                .unwrap(),
            90
        );
        assert_eq!(
            document
                .get_dictionary(*pages.get(&2).unwrap())
                .unwrap()
                .get(b"Rotate")
                .unwrap()
                .as_i64()
                .unwrap(),
            270
        );
        assert!(source.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn edits_pdf_metadata_without_touching_source() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-pdf-metadata-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let image = root.join("page.png");
        DynamicImage::new_rgb8(8, 6)
            .save_with_format(&image, ImageFormat::Png)
            .unwrap();
        let source =
            image_conversion::convert_to_sibling(&image, ImageTarget::Pdf, "source").unwrap();
        let original = fs::read(&source).unwrap();
        let output = edit_pdf_metadata_to_sibling(
            &source,
            "Tanjerin title",
            "Tanjerin",
            "Offline copy",
            "metadata",
        )
        .unwrap();
        let document = Document::load(&output).unwrap();
        let info_id = document
            .trailer
            .get(b"Info")
            .unwrap()
            .as_reference()
            .unwrap();
        let info = document.get_dictionary(info_id).unwrap();
        assert_eq!(
            info.get(b"Title").unwrap().as_str().unwrap(),
            b"Tanjerin title"
        );
        assert_eq!(info.get(b"Author").unwrap().as_str().unwrap(), b"Tanjerin");
        assert_eq!(
            info.get(b"Subject").unwrap().as_str().unwrap(),
            b"Offline copy"
        );
        assert_eq!(fs::read(&source).unwrap(), original);
        fs::remove_dir_all(root).unwrap();
    }
}
