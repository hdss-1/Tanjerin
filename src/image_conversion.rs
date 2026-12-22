use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use flate2::{write::ZlibEncoder, Compression};
use image::GenericImageView;

use crate::capabilities::ImageTarget;
use crate::detection::{detect_path, FileKind};

pub fn convert_to_sibling(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
) -> Result<PathBuf, String> {
    if target == ImageTarget::Extract {
        return crate::archive_tools::extract_to_sibling(source, target, suffix);
    }
    if target == ImageTarget::SplitPdf {
        return crate::pdf_conversion::split_pdf_to_folder(source, suffix);
    }
    if target == ImageTarget::CompressPdf {
        return crate::pdf_conversion::compress_pdf_to_sibling(source, suffix);
    }
    if target == ImageTarget::Qr {
        return crate::qr_tools::read_qr_to_sibling(source, suffix);
    }
    if target == ImageTarget::MergePdf {
        return Err("MERGE PDF requires two or more PDF files in one drop".to_string());
    }
    if target == ImageTarget::Crop {
        return crate::image_tools::crop_center_to_sibling(source, suffix);
    }
    match target {
        ImageTarget::Compress => {
            return crate::image_tools::compress_to_sibling(source, suffix);
        }
        ImageTarget::Edit => {
            return crate::image_tools::edit_fixed_to_sibling(source, suffix);
        }
        ImageTarget::Background => {
            return crate::image_tools::add_white_background_to_sibling(source, suffix);
        }
        ImageTarget::Redact => {
            return crate::image_tools::redact_center_to_sibling(source, suffix);
        }
        ImageTarget::Annotate => {
            return crate::image_tools::annotate_frame_to_sibling(source, suffix);
        }
        ImageTarget::StripMetadata => {
            let source_kind = detect_path(source)
                .map_err(|error| format!("could not inspect source: {error}"))?
                .kind;
            if source_kind.is_image() {
                return crate::image_tools::strip_metadata_to_sibling(source, suffix);
            }
            if source_kind.is_audio() || source_kind.is_video() {
                return crate::media_conversion::strip_metadata_to_sibling(source, suffix);
            }
            return Err("metadata stripping supports images, audio and video files".to_string());
        }
        ImageTarget::Metadata => {
            let source_kind = detect_path(source)
                .map_err(|error| format!("could not inspect source: {error}"))?
                .kind;
            return match source_kind {
                FileKind::Png => {
                    crate::image_tools::edit_png_metadata_to_sibling(source, "", "", "", suffix)
                }
                FileKind::Pdf => {
                    crate::pdf_conversion::edit_pdf_metadata_to_sibling(source, "", "", "", suffix)
                }
                _ => Err("metadata editing supports PNG and PDF files".to_string()),
            };
        }
        _ => {}
    }
    if crate::media_conversion::is_media_target(target) {
        return crate::media_conversion::convert_to_sibling(source, target, suffix);
    }
    let source_kind = detect_path(source)
        .map_err(|error| format!("could not inspect source: {error}"))?
        .kind;
    if source_kind == FileKind::Svg
        && matches!(
            target,
            ImageTarget::Jpeg
                | ImageTarget::Png
                | ImageTarget::Webp
                | ImageTarget::Bmp
                | ImageTarget::Tiff
                | ImageTarget::Avif
        )
    {
        return crate::svg_conversion::convert_svg_to_sibling(source, target, suffix);
    }
    if source_kind == FileKind::Heic
        && matches!(
            target,
            ImageTarget::Jpeg
                | ImageTarget::Png
                | ImageTarget::Webp
                | ImageTarget::Bmp
                | ImageTarget::Tiff
                | ImageTarget::Avif
        )
    {
        return crate::media_conversion::convert_heic_to_sibling(source, target, suffix);
    }
    if source_kind == FileKind::Avif {
        if matches!(
            target,
            ImageTarget::Jpeg
                | ImageTarget::Png
                | ImageTarget::Webp
                | ImageTarget::Bmp
                | ImageTarget::Tiff
        ) {
            return crate::media_conversion::convert_avif_to_sibling(source, target, suffix);
        }
        if target == ImageTarget::Pdf {
            let decoded = crate::media_conversion::decode_avif(source)?;
            return write_pdf_sibling(source, &decoded, suffix);
        }
    }
    if target == ImageTarget::Pdf {
        let kind = source_kind;
        if kind == FileKind::Svg {
            let rendered = crate::svg_conversion::render_svg(source)?;
            return write_pdf_sibling(source, &rendered, suffix);
        }
        if matches!(
            kind,
            FileKind::Csv
                | FileKind::Tsv
                | FileKind::Xlsx
                | FileKind::Xls
                | FileKind::Ods
                | FileKind::Txt
                | FileKind::Markdown
                | FileKind::Html
                | FileKind::Docx
                | FileKind::Pptx
                | FileKind::Epub
        ) {
            return crate::office_conversion::convert_to_sibling(source, target, suffix);
        }
    }
    if target == ImageTarget::Collage {
        return Err("COLLAGE requires two or more images in one drop".to_string());
    }
    if matches!(
        target,
        ImageTarget::Srt | ImageTarget::Vtt | ImageTarget::Txt
    ) && matches!(
        detect_path(source)
            .map_err(|error| format!("could not inspect source: {error}"))?
            .kind,
        FileKind::Srt | FileKind::Vtt
    ) {
        return crate::subtitle_conversion::convert_to_sibling(source, target, suffix);
    }
    if matches!(target, ImageTarget::Jpeg | ImageTarget::Png)
        && detect_path(source)
            .map_err(|error| format!("could not inspect source: {error}"))?
            .kind
            == FileKind::Pdf
    {
        return crate::pdf_conversion::convert_pdf_to_images(source, target, suffix);
    }
    if matches!(
        target,
        ImageTarget::Xlsx
            | ImageTarget::Docx
            | ImageTarget::Pptx
            | ImageTarget::Csv
            | ImageTarget::Tsv
            | ImageTarget::Txt
            | ImageTarget::Markdown
            | ImageTarget::Html
            | ImageTarget::Epub
    ) {
        return crate::office_conversion::convert_to_sibling(source, target, suffix);
    }
    let decoded =
        image::open(source).map_err(|error| format!("could not decode image: {error}"))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();

    for number in 1..=1000 {
        let output = sibling_path(source, target.extension(), suffix, number);
        if output.exists() {
            continue;
        }
        let temp = output.with_file_name(format!(
            ".tanjerin-{}-{stamp}-{number}.{}tmp",
            std::process::id(),
            target.extension()
        ));
        let reservation = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|error| format!("could not create temporary output: {error}"))?;
        drop(reservation);

        let result = if target == ImageTarget::Pdf {
            write_pdf(&temp, &decoded)
        } else {
            let format = target
                .image_format()
                .expect("non-PDF target has image format");
            let image = if format == image::ImageFormat::Jpeg {
                crate::image_tools::flatten_on_white(decoded.clone())
            } else {
                decoded.clone()
            };
            image
                .save_with_format(&temp, format)
                .map_err(|error| format!("could not encode output: {error}"))
        };

        if let Err(error) = result {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        match fs::rename(&temp, &output) {
            Ok(()) => return Ok(output),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&temp);
            }
            Err(error) => {
                let _ = fs::remove_file(&temp);
                return Err(format!("could not finalize output: {error}"));
            }
        }
    }

    Err("could not find a free output filename".to_string())
}

fn write_pdf_sibling(
    source: &Path,
    image: &image::DynamicImage,
    suffix: &str,
) -> Result<PathBuf, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    for number in 1..=1000 {
        let output = sibling_path(source, "pdf", suffix, number);
        if output.exists() {
            continue;
        }
        let temp = output.with_file_name(format!(
            ".tanjerin-{}-{stamp}-{number}.pdftmp",
            std::process::id()
        ));
        let reservation = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|error| format!("could not create temporary output: {error}"))?;
        drop(reservation);
        if let Err(error) = write_pdf(&temp, image) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        match fs::rename(&temp, &output) {
            Ok(()) => return Ok(output),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&temp);
            }
            Err(error) => {
                let _ = fs::remove_file(&temp);
                return Err(format!("could not finalize PDF: {error}"));
            }
        }
    }
    Err("could not find a free PDF filename".to_string())
}

pub fn convert_images_to_pdf(sources: &[PathBuf], suffix: &str) -> Result<PathBuf, String> {
    if sources.is_empty() {
        return Err("no images were supplied".to_string());
    }
    let mut images = Vec::with_capacity(sources.len());
    for source in sources {
        images
            .push(image::open(source).map_err(|error| {
                format!("could not decode image {}: {error}", source.display())
            })?);
    }
    let first = sources
        .first()
        .ok_or_else(|| "no images were supplied".to_string())?;
    write_images_to_pdf(first, &images, suffix)
}

pub fn write_images_to_pdf(
    source: &Path,
    images: &[image::DynamicImage],
    suffix: &str,
) -> Result<PathBuf, String> {
    if images.is_empty() {
        return Err("no images were supplied".to_string());
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    for number in 1..=1000 {
        let output = sibling_path(source, "pdf", suffix, number);
        if output.exists() {
            continue;
        }
        let temp = output.with_file_name(format!(
            ".tanjerin-{}-{stamp}-{number}.pdf.tmp",
            std::process::id()
        ));
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|error| format!("could not create temporary PDF: {error}"))?;
        if let Err(error) = write_multi_page_pdf(&temp, images) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        match fs::rename(&temp, &output) {
            Ok(()) => return Ok(output),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&temp);
            }
            Err(error) => {
                let _ = fs::remove_file(&temp);
                return Err(format!("could not finalize PDF: {error}"));
            }
        }
    }
    Err("could not find a free PDF filename".to_string())
}

pub(crate) fn sibling_path(source: &Path, extension: &str, suffix: &str, number: u32) -> PathBuf {
    let stem = source
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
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

fn write_pdf(path: &Path, image: &image::DynamicImage) -> Result<(), String> {
    let rgb = image.to_rgb8();
    let (width, height) = rgb.dimensions();
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(rgb.as_raw())
        .map_err(|error| format!("could not compress PDF image: {error}"))?;
    let compressed = encoder
        .finish()
        .map_err(|error| format!("could not finish PDF image: {error}"))?;

    let mut pdf = b"%PDF-1.4\n%\xFF\xFF\xFF\xFF\n".to_vec();
    let mut offsets = Vec::new();
    push_object(&mut pdf, &mut offsets, b"<< /Type /Catalog /Pages 2 0 R >>");
    push_object(
        &mut pdf,
        &mut offsets,
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    );
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>"
    );
    push_object(&mut pdf, &mut offsets, page.as_bytes());
    let image_header = format!(
        "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
        compressed.len()
    );
    push_stream_object(&mut pdf, &mut offsets, image_header.as_bytes(), &compressed);
    let content = format!("q\n{width} 0 0 {height} 0 0 cm\n/Im0 Do\nQ\n");
    let content_header = format!("<< /Length {} >>\nstream\n", content.len());
    push_stream_object(
        &mut pdf,
        &mut offsets,
        content_header.as_bytes(),
        content.as_bytes(),
    );

    let xref_offset = pdf.len();
    write!(pdf, "xref\n0 {}\n", offsets.len() + 1).map_err(pdf_error)?;
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets {
        writeln!(pdf, "{offset:010} 00000 n ").map_err(pdf_error)?;
    }
    write!(
        pdf,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
        offsets.len() + 1
    )
    .map_err(pdf_error)?;
    fs::write(path, pdf).map_err(|error| format!("could not write PDF: {error}"))
}

fn write_multi_page_pdf(path: &Path, images: &[image::DynamicImage]) -> Result<(), String> {
    let page_count = images.len();
    let mut pdf = b"%PDF-1.4\n%\xFF\xFF\xFF\xFF\n".to_vec();
    let mut offsets = Vec::new();
    push_object(&mut pdf, &mut offsets, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids = (0..page_count)
        .map(|index| format!("{} 0 R", 3 + index))
        .collect::<Vec<_>>()
        .join(" ");
    push_object(
        &mut pdf,
        &mut offsets,
        format!("<< /Type /Pages /Kids [{kids}] /Count {page_count} >>").as_bytes(),
    );

    let image_start = 3 + page_count;
    let content_start = image_start + page_count;
    for (index, image) in images.iter().enumerate() {
        let (width, height) = image.dimensions();
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>",
            image_start + index,
            content_start + index
        );
        push_object(&mut pdf, &mut offsets, page.as_bytes());
    }
    for image in images {
        let rgb = image.to_rgb8();
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(rgb.as_raw())
            .map_err(|error| format!("could not compress PDF image: {error}"))?;
        let compressed = encoder
            .finish()
            .map_err(|error| format!("could not finish PDF image: {error}"))?;
        let (width, height) = rgb.dimensions();
        let image_header = format!(
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            compressed.len()
        );
        push_stream_object(&mut pdf, &mut offsets, image_header.as_bytes(), &compressed);
    }
    for image in images {
        let (width, height) = image.dimensions();
        let content = format!("q\n{width} 0 0 {height} 0 0 cm\n/Im0 Do\nQ\n");
        let content_header = format!("<< /Length {} >>\nstream\n", content.len());
        push_stream_object(
            &mut pdf,
            &mut offsets,
            content_header.as_bytes(),
            content.as_bytes(),
        );
    }

    let xref_offset = pdf.len();
    write!(pdf, "xref\n0 {}\n", offsets.len() + 1).map_err(pdf_error)?;
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets {
        writeln!(pdf, "{offset:010} 00000 n ").map_err(pdf_error)?;
    }
    write!(
        pdf,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
        offsets.len() + 1
    )
    .map_err(pdf_error)?;
    fs::write(path, pdf).map_err(|error| format!("could not write PDF: {error}"))
}

fn push_object(pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, body: &[u8]) {
    let number = offsets.len() + 1;
    offsets.push(pdf.len());
    writeln!(pdf, "{number} 0 obj").expect("Vec write cannot fail");
    pdf.extend_from_slice(body);
    pdf.extend_from_slice(b"\nendobj\n");
}

fn push_stream_object(pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, header: &[u8], data: &[u8]) {
    let number = offsets.len() + 1;
    offsets.push(pdf.len());
    writeln!(pdf, "{number} 0 obj").expect("Vec write cannot fail");
    pdf.extend_from_slice(header);
    pdf.extend_from_slice(data);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");
}

fn pdf_error(error: std::io::Error) -> String {
    format!("could not build PDF: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn raster_targets_and_pdf_export_produce_real_files() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-image-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock before epoch")
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).expect("create fixture directory");
        let source = root.join("sample.png");
        image::DynamicImage::new_rgba8(4, 3)
            .save_with_format(&source, image::ImageFormat::Png)
            .expect("write fixture");

        for target in [
            ImageTarget::Bmp,
            ImageTarget::Tiff,
            ImageTarget::Avif,
            ImageTarget::Pdf,
        ] {
            let output = convert_to_sibling(&source, target, "converted")
                .unwrap_or_else(|error| panic!("{target:?} conversion failed: {error}"));
            assert!(output.exists());
            let bytes = std::fs::read(&output).expect("read output");
            match target {
                ImageTarget::Pdf => assert!(bytes.starts_with(b"%PDF-1.4")),
                ImageTarget::Avif => assert!(bytes.windows(8).any(|window| window == b"ftypavif")),
                _ => {
                    image::open(&output).unwrap_or_else(|error| panic!("decode failed: {error}"));
                }
            }
        }
        assert!(source.exists());
        std::fs::remove_dir_all(root).expect("remove fixture directory");
    }

    #[test]
    fn combines_multiple_images_into_one_pdf() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-multi-pdf-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock before epoch")
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).expect("create fixture directory");
        let first = root.join("first.png");
        let second = root.join("second.png");
        image::DynamicImage::new_rgb8(4, 3)
            .save_with_format(&first, image::ImageFormat::Png)
            .expect("write first fixture");
        image::DynamicImage::new_rgb8(7, 5)
            .save_with_format(&second, image::ImageFormat::Png)
            .expect("write second fixture");

        let output = convert_images_to_pdf(&[first.clone(), second.clone()], "converted")
            .expect("combine images");
        let bytes = std::fs::read(&output).expect("read combined PDF");
        assert!(bytes.starts_with(b"%PDF-1.4"));
        assert!(bytes.windows(8).any(|window| window == b"/Count 2"));
        assert!(first.exists() && second.exists());
        std::fs::remove_dir_all(root).expect("remove fixture directory");
    }
}
