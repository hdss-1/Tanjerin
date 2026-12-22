//! Small, local previews for the editor windows: image thumbnails, PDF page
//! thumbnails, video frames and audio waveforms.
//!
//! Everything here is best-effort and read-only. A missing FFmpeg or an
//! unreadable file simply yields no preview; the editors still work without.

use std::{
    path::Path,
    process::{Command, Stdio},
};

use image::RgbaImage;

use crate::pdf_conversion;

/// Decodes `path` and scales it to fit in `max_dim` x `max_dim`.
pub fn image_preview(path: &Path, max_dim: u32) -> Result<RgbaImage, String> {
    let image = image::open(path).map_err(|error| format!("could not decode image: {error}"))?;
    Ok(image.thumbnail(max_dim, max_dim).to_rgba8())
}

/// Thumbnails for the first `max_pages` PDF pages, each at most `width` wide.
pub fn pdf_thumbnails(
    source: &Path,
    width: u32,
    max_pages: usize,
) -> Result<Vec<RgbaImage>, String> {
    let pages = pdf_conversion::render_thumbnails(source, 36.0, max_pages)?;
    Ok(pages
        .into_iter()
        .map(|page| page.thumbnail(width, width * 2).to_rgba8())
        .collect())
}

/// One video frame at `seconds`, scaled to `width` pixels wide.
pub fn video_frame(path: &Path, seconds: f64, width: u32) -> Result<RgbaImage, String> {
    if !seconds.is_finite() || seconds < 0.0 {
        return Err("frame time must be >= 0".to_string());
    }
    let scale = format!("scale={}:-2", width.clamp(16, 2048));
    let output = ffmpeg()
        .args(["-v", "error", "-nostdin", "-ss"])
        .arg(format!("{seconds:.3}"))
        .arg("-i")
        .arg(path)
        .args(["-frames:v", "1", "-vf"])
        .arg(scale)
        .args(["-f", "image2pipe", "-vcodec", "png", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("could not start ffmpeg: {error}"))?;
    if !output.status.success() || output.stdout.is_empty() {
        return Err("ffmpeg returned no frame".to_string());
    }
    image::load_from_memory(&output.stdout)
        .map(|image| image.to_rgba8())
        .map_err(|error| format!("could not decode frame: {error}"))
}

/// `count` evenly spaced frames across `duration_seconds`.
pub fn video_filmstrip(
    path: &Path,
    duration_seconds: f64,
    count: usize,
    width: u32,
) -> Vec<RgbaImage> {
    if !duration_seconds.is_finite() || duration_seconds <= 0.0 || count == 0 {
        return Vec::new();
    }
    (0..count)
        .filter_map(|index| {
            let at = duration_seconds * (index as f64 + 0.5) / count as f64;
            video_frame(path, at, width).ok()
        })
        .collect()
}

/// Normalised peak levels (0..1), `buckets` of them, for drawing a waveform.
pub fn audio_waveform(path: &Path, buckets: usize) -> Result<Vec<f32>, String> {
    let output = ffmpeg()
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-vn", "-ac", "1", "-ar", "4000", "-t", "7200", "-f", "s16le", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("could not start ffmpeg: {error}"))?;
    if !output.status.success() {
        return Err("ffmpeg could not decode the audio".to_string());
    }
    let samples = output
        .stdout
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
        .collect::<Vec<_>>();
    Ok(peaks_from_samples(&samples, buckets))
}

pub fn peaks_from_samples(samples: &[i16], buckets: usize) -> Vec<f32> {
    if samples.is_empty() || buckets == 0 {
        return Vec::new();
    }
    let per_bucket = samples.len().div_ceil(buckets).max(1);
    let mut peaks = samples
        .chunks(per_bucket)
        .map(|chunk| {
            chunk
                .iter()
                .map(|sample| (*sample as i32).unsigned_abs() as f32 / 32768.0)
                .fold(0.0_f32, f32::max)
        })
        .collect::<Vec<_>>();
    let loudest = peaks.iter().copied().fold(0.0_f32, f32::max);
    if loudest > 0.0 {
        for peak in &mut peaks {
            *peak = (*peak / loudest).sqrt();
        }
    }
    peaks
}

fn ffmpeg() -> Command {
    crate::tools::ffmpeg()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_are_bucketed_and_normalised() {
        let mut samples = vec![0_i16; 400];
        samples[250] = 16_000;
        samples[10] = -8_000;
        let peaks = peaks_from_samples(&samples, 4);
        assert_eq!(peaks.len(), 4);
        assert!((peaks[2] - 1.0).abs() < 1e-6, "loudest bucket is 1.0");
        assert!(peaks[0] > 0.0 && peaks[0] < 1.0);
        assert_eq!(peaks[3], 0.0);
    }

    #[test]
    fn empty_audio_has_no_peaks() {
        assert!(peaks_from_samples(&[], 10).is_empty());
        assert!(peaks_from_samples(&[1, 2, 3], 0).is_empty());
    }

    #[test]
    fn missing_files_give_no_preview() {
        assert!(image_preview(Path::new("definitely-missing.png"), 64).is_err());
        assert!(pdf_thumbnails(Path::new("definitely-missing.pdf"), 64, 3).is_err());
    }
}
