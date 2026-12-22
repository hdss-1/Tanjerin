use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use image::DynamicImage;

use crate::detection::{detect_path, FileKind};

/// Decode every QR code found in a local raster image or rendered PDF page and
/// write the decoded payloads to a sibling TXT file.
pub fn read_qr_to_sibling(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let kind = detect_path(source)
        .map_err(|error| format!("could not inspect QR source: {error}"))?
        .kind;
    let images = if kind == FileKind::Pdf {
        crate::pdf_conversion::render_pages(source)?
    } else if matches!(
        kind,
        FileKind::Jpeg | FileKind::Png | FileKind::Webp | FileKind::Bmp | FileKind::Tiff
    ) {
        vec![image::open(source).map_err(|error| format!("could not decode QR source: {error}"))?]
    } else {
        return Err("QR reading supports raster images and PDF files only".to_string());
    };

    let mut values = Vec::new();
    for image in images {
        for value in decode_image(&image) {
            if !values.iter().any(|existing| existing == &value) {
                values.push(value);
            }
        }
    }
    if values.is_empty() {
        return Err("no readable QR code was found".to_string());
    }
    write_safely(source, suffix, &(values.join("\r\n") + "\r\n"))
}

fn decode_image(image: &DynamicImage) -> Vec<String> {
    let mut prepared = rqrr::PreparedImage::prepare(image.to_luma8());
    prepared
        .detect_grids()
        .into_iter()
        .filter_map(|grid| grid.decode().ok().map(|(_, content)| content))
        .collect()
}

fn write_safely(source: &Path, suffix: &str, text: &str) -> Result<PathBuf, String> {
    let stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("file");
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    for number in 1..=1000 {
        let number_suffix = if number == 1 {
            String::new()
        } else {
            format!("-{number}")
        };
        let output = parent.join(format!("{stem}-{suffix}{number_suffix}.txt"));
        if output.exists() {
            continue;
        }
        let temporary = parent.join(format!(
            ".tanjerin-{}-{stamp}-{number}.txt.tmp",
            std::process::id()
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| format!("could not create QR output: {error}"))?;
        if let Err(error) = file.write_all(text.as_bytes()).and_then(|_| file.flush()) {
            let _ = fs::remove_file(&temporary);
            return Err(format!("could not write QR output: {error}"));
        }
        match fs::rename(&temporary, &output) {
            Ok(()) => return Ok(output),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&temporary);
            }
            Err(error) => {
                let _ = fs::remove_file(&temporary);
                return Err(format!("could not finalize QR output: {error}"));
            }
        }
    }
    Err("could not find a free QR output filename".to_string())
}

#[cfg(test)]
mod tests {
    use super::read_qr_to_sibling;
    use image::{DynamicImage, ImageFormat, Luma};
    use qrcode::QrCode;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn rejects_a_raster_without_a_qr_code() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-qr-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("plain.png");
        DynamicImage::new_rgb8(32, 32)
            .save_with_format(&source, ImageFormat::Png)
            .unwrap();
        let error = read_qr_to_sibling(&source, "qr").expect_err("blank image has no QR");
        assert!(error.contains("no readable QR"));
        assert!(source.is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn decodes_a_real_qr_and_writes_a_sibling_text_file() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-qr-real-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("qr.png");
        let image = QrCode::new(b"tanjerin://local-test")
            .unwrap()
            .render::<Luma<u8>>()
            .module_dimensions(8, 8)
            .build();
        image.save_with_format(&source, ImageFormat::Png).unwrap();
        let output = read_qr_to_sibling(&source, "qr").unwrap();
        assert_eq!(
            std::fs::read_to_string(output).unwrap().trim(),
            "tanjerin://local-test"
        );
        assert!(source.is_file());
        std::fs::remove_dir_all(root).unwrap();
    }
}
