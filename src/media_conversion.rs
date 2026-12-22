use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{capabilities::ImageTarget, detection::FileKind};
use image::DynamicImage;

pub fn ffmpeg_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| ffmpeg_command().arg("-version").output().is_ok())
}

/// HEIC support is provider-dependent. Keep it out of the capability registry
/// unless the selected local FFmpeg build explicitly exposes a HEIC/HEIF
/// demuxer. This prevents a button that can only fail at conversion time.
pub fn heic_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        ffmpeg_command()
            .args(["-hide_banner", "-formats"])
            .output()
            .map(|output| {
                let text = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                )
                .to_ascii_lowercase();
                output.status.success()
                    && text.lines().any(|line| {
                        let fields = line.split_whitespace().collect::<Vec<_>>();
                        fields
                            .iter()
                            .any(|field| *field == "heic" || *field == "heif")
                    })
            })
            .unwrap_or(false)
    })
}

/// AVIF decoding is provided by the local FFmpeg installation when the Rust
/// image decoder cannot be bundled portably on Windows. Keep this capability
/// provider-gated so the menu never advertises a route that cannot run.
pub fn avif_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        ffmpeg_command()
            .args(["-hide_banner", "-formats"])
            .output()
            .map(|output| {
                let text = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                )
                .to_ascii_lowercase();
                output.status.success()
                    && text
                        .lines()
                        .any(|line| line.split_whitespace().any(|field| field == "avif"))
            })
            .unwrap_or(false)
    })
}

pub fn decode_avif(source: &Path) -> Result<DynamicImage, String> {
    if !avif_available() {
        return Err("the installed FFmpeg build has no AVIF decoder".to_string());
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    let temporary =
        std::env::temp_dir().join(format!("tanjerin-avif-{}-{stamp}.png", std::process::id()));
    fs::File::create_new(&temporary)
        .map_err(|error| format!("could not reserve temporary AVIF decode: {error}"))?;
    let mut command = ffmpeg_command();
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
    command.arg(source);
    command.args(["-frames:v", "1"]);
    command.arg(&temporary);
    let result = command.output();
    let decoded = match result {
        Ok(output) if output.status.success() => image::open(&temporary)
            .map_err(|error| format!("could not decode AVIF through FFmpeg: {error}")),
        Ok(output) => {
            let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(if message.is_empty() {
                format!("FFmpeg failed to decode AVIF with status {}", output.status)
            } else {
                message
            })
        }
        Err(error) => Err(format!("could not start FFmpeg for AVIF: {error}")),
    };
    let _ = fs::remove_file(&temporary);
    decoded
}

pub fn convert_avif_to_sibling(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
) -> Result<PathBuf, String> {
    if !avif_available() {
        return Err("the installed FFmpeg build has no AVIF decoder".to_string());
    }
    if !matches!(
        target,
        ImageTarget::Jpeg
            | ImageTarget::Png
            | ImageTarget::Webp
            | ImageTarget::Bmp
            | ImageTarget::Tiff
    ) {
        return Err("AVIF supports raster image outputs only".to_string());
    }
    let output = reserve_output(source, target.extension(), suffix)?;
    let mut command = ffmpeg_command();
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
    command.arg(source);
    command.args(["-frames:v", "1"]);
    match target {
        ImageTarget::Jpeg => command.args(["-c:v", "mjpeg", "-q:v", "2"]),
        ImageTarget::Png => command.args(["-c:v", "png"]),
        ImageTarget::Webp => command.args(["-c:v", "libwebp", "-q:v", "90"]),
        ImageTarget::Bmp => command.args(["-c:v", "bmp"]),
        ImageTarget::Tiff => command.args(["-c:v", "tiff"]),
        _ => unreachable!(),
    };
    command.arg(&output.temp);
    run_ffmpeg(command, &output.temp, &output.final_path)
}

pub fn convert_heic_to_sibling(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
) -> Result<PathBuf, String> {
    if !heic_available() {
        return Err("the installed FFmpeg build has no HEIC/HEIF decoder".to_string());
    }
    if !matches!(
        target,
        ImageTarget::Jpeg
            | ImageTarget::Png
            | ImageTarget::Webp
            | ImageTarget::Bmp
            | ImageTarget::Tiff
            | ImageTarget::Avif
    ) {
        return Err("HEIC supports raster image outputs only".to_string());
    }
    let output = reserve_output(source, target.extension(), suffix)?;
    let mut command = ffmpeg_command();
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
    command.arg(source);
    command.args(["-frames:v", "1"]);
    match target {
        ImageTarget::Jpeg => command.args(["-c:v", "mjpeg", "-q:v", "2"]),
        ImageTarget::Png => command.args(["-c:v", "png"]),
        ImageTarget::Webp => command.args(["-c:v", "libwebp", "-q:v", "90"]),
        ImageTarget::Bmp => command.args(["-c:v", "bmp"]),
        ImageTarget::Tiff => command.args(["-c:v", "tiff"]),
        ImageTarget::Avif => command.args(["-c:v", "libaom-av1", "-still-picture", "1"]),
        _ => unreachable!(),
    };
    command.arg(&output.temp);
    run_ffmpeg(command, &output.temp, &output.final_path)
}

pub fn strip_metadata_to_sibling(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    if !ffmpeg_available() {
        return Err("FFmpeg is not installed or not available on PATH".to_string());
    }
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("bin");
    let output = reserve_output(source, extension, suffix)?;
    let mut command = ffmpeg_command();
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
    command.arg(source);
    command.args(["-map", "0", "-map_metadata", "-1", "-c", "copy"]);
    command.arg(&output.temp);
    run_ffmpeg(command, &output.temp, &output.final_path)
}

pub fn is_media_target(target: ImageTarget) -> bool {
    matches!(
        target,
        ImageTarget::Mp3
            | ImageTarget::M4a
            | ImageTarget::Wav
            | ImageTarget::Flac
            | ImageTarget::Ogg
            | ImageTarget::Opus
            | ImageTarget::Aiff
            | ImageTarget::Wma
            | ImageTarget::Mp4
            | ImageTarget::Mov
            | ImageTarget::Mkv
            | ImageTarget::Webm
            | ImageTarget::Avi
            | ImageTarget::Wmv
            | ImageTarget::Gif
            | ImageTarget::VideoTrim
            | ImageTarget::VideoCrop
            | ImageTarget::VideoSpeed
            | ImageTarget::VideoJoin
            | ImageTarget::VideoFrames
            | ImageTarget::VideoSplit
            | ImageTarget::VideoRedact
            | ImageTarget::AudioNormalize
            | ImageTarget::AudioVisualizer
            | ImageTarget::AudioTrim
            | ImageTarget::AudioChannels
            | ImageTarget::AudioBleep
    )
}

pub fn accepts(target: ImageTarget, source: FileKind, has_audio: Option<bool>) -> bool {
    if !ffmpeg_available() {
        return false;
    }
    if matches!(
        target,
        ImageTarget::VideoTrim
            | ImageTarget::VideoCrop
            | ImageTarget::VideoSpeed
            | ImageTarget::VideoJoin
            | ImageTarget::VideoFrames
            | ImageTarget::VideoSplit
            | ImageTarget::VideoRedact
    ) {
        return source.is_video();
    }
    if matches!(
        target,
        ImageTarget::AudioNormalize
            | ImageTarget::AudioVisualizer
            | ImageTarget::AudioTrim
            | ImageTarget::AudioChannels
            | ImageTarget::AudioBleep
    ) {
        return source.is_audio();
    }
    let audio_source = source.is_audio();
    let video_source = source.is_video();
    let audio_target = matches!(
        target,
        ImageTarget::Mp3
            | ImageTarget::M4a
            | ImageTarget::Wav
            | ImageTarget::Flac
            | ImageTarget::Ogg
            | ImageTarget::Opus
            | ImageTarget::Aiff
            | ImageTarget::Wma
    );
    let video_target = matches!(
        target,
        ImageTarget::Mp4
            | ImageTarget::Mov
            | ImageTarget::Mkv
            | ImageTarget::Webm
            | ImageTarget::Avi
            | ImageTarget::Wmv
            | ImageTarget::Gif
    );
    let same_format = target.source_kind() == Some(source);
    if same_format {
        return false;
    }
    if audio_target {
        return audio_source || (video_source && has_audio == Some(true));
    }
    video_target && video_source
}

pub fn convert_to_sibling(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
) -> Result<PathBuf, String> {
    if matches!(
        target,
        ImageTarget::VideoTrim
            | ImageTarget::VideoCrop
            | ImageTarget::VideoSpeed
            | ImageTarget::VideoFrames
            | ImageTarget::VideoRedact
            | ImageTarget::AudioNormalize
            | ImageTarget::AudioVisualizer
            | ImageTarget::AudioTrim
            | ImageTarget::AudioChannels
            | ImageTarget::AudioBleep
    ) {
        return convert_advanced_to_sibling(source, target, suffix);
    }
    if !ffmpeg_available() {
        return Err("FFmpeg is not installed or not available on PATH".to_string());
    }
    let output = reserve_output(source, target.extension(), suffix)?;
    let mut command = ffmpeg_command();
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
    command.arg(source);
    command.args(codec_args(target));
    command.arg(&output.temp);
    let result = command
        .output()
        .map_err(|error| format!("could not start FFmpeg: {error}"))?;
    if !result.status.success() {
        let _ = fs::remove_file(&output.temp);
        let message = String::from_utf8_lossy(&result.stderr).trim().to_string();
        return Err(if message.is_empty() {
            format!("FFmpeg failed with status {}", result.status)
        } else {
            message
        });
    }
    fs::rename(&output.temp, &output.final_path).map_err(|error| {
        let _ = fs::remove_file(&output.temp);
        format!("could not finalize media output: {error}")
    })?;
    Ok(output.final_path)
}

pub fn convert_advanced_to_sibling(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
) -> Result<PathBuf, String> {
    if !ffmpeg_available() {
        return Err("FFmpeg is not installed or not available on PATH".to_string());
    }
    let output = reserve_output(source, target.extension(), suffix)?;
    let mut command = ffmpeg_command();
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
    command.arg(source);
    command.args(advanced_args(target));
    command.arg(&output.temp);
    run_ffmpeg(command, &output.temp, &output.final_path)
}

/// Runs a user-parameterized subset of the media tools. Values are passed as
/// individual FFmpeg arguments; no shell interpolation is used.
pub fn convert_parameterized_to_sibling(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
    start_seconds: f64,
    duration_seconds: f64,
    speed: f64,
    fourth_value: f64,
) -> Result<PathBuf, String> {
    if !ffmpeg_available() {
        return Err("FFmpeg is not installed or not available on PATH".to_string());
    }

    if target == ImageTarget::Gif {
        if !start_seconds.is_finite()
            || start_seconds.fract() != 0.0
            || !(1.0..=60.0).contains(&start_seconds)
            || !duration_seconds.is_finite()
            || duration_seconds.fract() != 0.0
            || !(64.0..=3840.0).contains(&duration_seconds)
            || !speed.is_finite()
            || speed.fract() != 0.0
            || !(0.0..=2160.0).contains(&speed)
            || !fourth_value.is_finite()
            || fourth_value.fract() != 0.0
            || !(0.0..=1000.0).contains(&fourth_value)
        {
            return Err(
                "GIF expects FPS 1..60, width 64..3840, height 0..2160 and loop 0..1000"
                    .to_string(),
            );
        }
        let output = reserve_output(source, "gif", suffix)?;
        let width = duration_seconds as u32;
        let scale = if speed == 0.0 {
            format!("scale={width}:-1:flags=lanczos")
        } else {
            format!(
                "scale={width}:{:.0}:force_original_aspect_ratio=decrease:flags=lanczos",
                speed
            )
        };
        let mut command = ffmpeg_command();
        command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
        command.arg(source);
        command.args(["-vf", &format!("fps={:.0},{scale}", start_seconds)]);
        command.args(["-loop", &format!("{:.0}", fourth_value)]);
        command.arg(&output.temp);
        return run_ffmpeg(command, &output.temp, &output.final_path);
    }

    if target == ImageTarget::VideoFrames {
        if !start_seconds.is_finite() || start_seconds < 0.0 {
            return Err("video frame time must be >= 0 seconds".to_string());
        }
        if duration_seconds.is_finite()
            && duration_seconds > 0.0
            && speed.is_finite()
            && speed.fract() == 0.0
            && (1.0..=1000.0).contains(&speed)
        {
            return export_video_frames_to_directory(
                source,
                start_seconds,
                duration_seconds,
                speed as u32,
                suffix,
            );
        }
        let output = reserve_output(source, target.extension(), suffix)?;
        let mut command = ffmpeg_command();
        command.args(["-hide_banner", "-loglevel", "error", "-y", "-ss"]);
        command.arg(format!("{start_seconds:.3}"));
        command.args(["-i"]);
        command.arg(source);
        command.args(["-map", "0:v:0?", "-frames:v", "1", "-c:v", "png"]);
        command.arg(&output.temp);
        return run_ffmpeg(command, &output.temp, &output.final_path);
    }

    if target == ImageTarget::VideoSplit {
        return split_video_with_duration_to_sibling(source, start_seconds, suffix);
    }

    if target == ImageTarget::VideoCrop {
        if !start_seconds.is_finite()
            || !duration_seconds.is_finite()
            || !(1.0..=100.0).contains(&start_seconds)
            || !(1.0..=100.0).contains(&duration_seconds)
        {
            return Err("video crop width and height must be between 1% and 100%".to_string());
        }
        let width = start_seconds / 100.0;
        let height = duration_seconds / 100.0;
        let output = reserve_output(source, target.extension(), suffix)?;
        let mut command = ffmpeg_command();
        command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
        command.arg(source);
        command.args([
            "-vf",
            &format!("crop=iw*{width:.6}:ih*{height:.6}:iw*(1-{width:.6})/2:ih*(1-{height:.6})/2"),
            "-map",
            "0:v:0?",
            "-map",
            "0:a:0?",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
        ]);
        command.arg(&output.temp);
        return run_ffmpeg(command, &output.temp, &output.final_path);
    }

    if target == ImageTarget::VideoRedact {
        if !start_seconds.is_finite()
            || !duration_seconds.is_finite()
            || !speed.is_finite()
            || !fourth_value.is_finite()
            || !(0.0..=100.0).contains(&start_seconds)
            || !(0.0..=100.0).contains(&duration_seconds)
            || !(1.0..=100.0).contains(&speed)
            || !(1.0..=100.0).contains(&fourth_value)
            || start_seconds + speed > 100.0
            || duration_seconds + fourth_value > 100.0
        {
            return Err("redact region must stay inside 0..100%".to_string());
        }
        let x = start_seconds / 100.0;
        let y = duration_seconds / 100.0;
        let width = speed / 100.0;
        let height = fourth_value / 100.0;
        let output = reserve_output(source, target.extension(), suffix)?;
        let mut command = ffmpeg_command();
        command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
        command.arg(source);
        command.args([
            "-vf",
            &format!(
                "drawbox=x=iw*{x:.6}:y=ih*{y:.6}:w=iw*{width:.6}:h=ih*{height:.6}:color=black@1:t=fill"
            ),
            "-map",
            "0:v:0?",
            "-map",
            "0:a:0?",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
        ]);
        command.arg(&output.temp);
        return run_ffmpeg(command, &output.temp, &output.final_path);
    }

    if target == ImageTarget::AudioNormalize {
        if !start_seconds.is_finite()
            || !duration_seconds.is_finite()
            || !speed.is_finite()
            || !(-40.0..=0.0).contains(&start_seconds)
            || !(-10.0..=0.0).contains(&duration_seconds)
            || !(1.0..=50.0).contains(&speed)
        {
            return Err(
                "normalize expects loudness -40..0 LUFS, true peak -10..0 dBTP and LRA 1..50"
                    .to_string(),
            );
        }
        let output = reserve_output(source, target.extension(), suffix)?;
        let mut command = ffmpeg_command();
        command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
        command.arg(source);
        command.args([
            "-vn",
            "-map",
            "0:a:0?",
            "-af",
            &format!(
                "loudnorm=I={:.2}:TP={:.2}:LRA={:.2}",
                start_seconds, duration_seconds, speed
            ),
            "-c:a",
            "libmp3lame",
            "-q:a",
            "2",
        ]);
        command.arg(&output.temp);
        return run_ffmpeg(command, &output.temp, &output.final_path);
    }

    if target == ImageTarget::AudioVisualizer {
        if !start_seconds.is_finite()
            || !duration_seconds.is_finite()
            || !speed.is_finite()
            || start_seconds.fract() != 0.0
            || duration_seconds.fract() != 0.0
            || !(128.0..=3840.0).contains(&start_seconds)
            || !(128.0..=2160.0).contains(&duration_seconds)
            || speed.fract() != 0.0
            || !(1.0..=60.0).contains(&speed)
        {
            return Err(
                "visualizer expects width 128..3840, height 128..2160 and FPS 1..60".to_string(),
            );
        }
        let output = reserve_output(source, target.extension(), suffix)?;
        let mut command = ffmpeg_command();
        command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
        command.arg(source);
        command.args([
            "-filter_complex",
            &format!(
                "[0:a]showwaves=s={:.0}x{:.0}:mode=line:rate={:.0},format=yuv420p[v]",
                start_seconds, duration_seconds, speed
            ),
            "-map",
            "[v]",
            "-map",
            "0:a:0?",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-shortest",
        ]);
        command.arg(&output.temp);
        return run_ffmpeg(command, &output.temp, &output.final_path);
    }

    if target == ImageTarget::AudioBleep {
        if !start_seconds.is_finite()
            || !duration_seconds.is_finite()
            || start_seconds < 0.0
            || !(0.1..=60.0).contains(&duration_seconds)
        {
            return Err(
                "bleep start must be >= 0 and duration must be 0.1..60 seconds".to_string(),
            );
        }
        let output = reserve_output(source, target.extension(), suffix)?;
        let delay_ms = (start_seconds * 1000.0).round();
        let end = start_seconds + duration_seconds;
        let mut command = ffmpeg_command();
        command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
        command.arg(source);
        command.args([
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=1000:duration={duration_seconds:.3}"),
            "-filter_complex",
            &format!(
                "[0:a]volume=enable='between(t,{start_seconds:.3},{end:.3})':volume=0[a0];[1:a]adelay={delay_ms}|{delay_ms}[beep];[a0][beep]amix=inputs=2:duration=first[a]"
            ),
            "-map",
            "[a]",
            "-c:a",
            "libmp3lame",
            "-q:a",
            "2",
        ]);
        command.arg(&output.temp);
        return run_ffmpeg(command, &output.temp, &output.final_path);
    }

    if target == ImageTarget::AudioChannels {
        if !start_seconds.is_finite()
            || start_seconds.fract() != 0.0
            || !(1.0..=8.0).contains(&start_seconds)
        {
            return Err("channel count must be an integer from 1 to 8".to_string());
        }
        let channels = format!("{:.0}", start_seconds);
        let output = reserve_output(source, target.extension(), suffix)?;
        let mut command = ffmpeg_command();
        command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
        command.arg(source);
        command.args([
            "-vn",
            "-map",
            "0:a:0?",
            "-ac",
            &channels,
            "-c:a",
            "libmp3lame",
            "-q:a",
            "2",
        ]);
        command.arg(&output.temp);
        return run_ffmpeg(command, &output.temp, &output.final_path);
    }

    if !start_seconds.is_finite()
        || !duration_seconds.is_finite()
        || !speed.is_finite()
        || start_seconds < 0.0
        || duration_seconds <= 0.0
    {
        return Err("start must be >= 0 and duration must be > 0".to_string());
    }
    if target == ImageTarget::VideoSpeed && !(0.25..=4.0).contains(&speed) {
        return Err("video speed must be between 0.25x and 4x".to_string());
    }
    if !matches!(
        target,
        ImageTarget::VideoTrim | ImageTarget::VideoSpeed | ImageTarget::AudioTrim
    ) {
        return Err("this tool does not accept parameters".to_string());
    }

    let output = reserve_output(source, target.extension(), suffix)?;
    let mut command = ffmpeg_command();
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
    command.arg(source);
    command.args([
        "-ss",
        &format!("{:.3}", start_seconds),
        "-t",
        &format!("{:.3}", duration_seconds),
    ]);
    match target {
        ImageTarget::VideoTrim => {
            command.args([
                "-map", "0:v:0?", "-map", "0:a:0?", "-c:v", "libx264", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-b:a", "192k",
            ]);
        }
        ImageTarget::VideoSpeed => {
            let inverse = 1.0 / speed;
            command.args(["-filter:v", &format!("setpts={:.6}*PTS", inverse)]);
            command.args(["-filter:a", &audio_tempo_filter(speed)]);
            command.args([
                "-map", "0:v:0?", "-map", "0:a:0?", "-c:v", "libx264", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-b:a", "192k",
            ]);
        }
        ImageTarget::AudioTrim => {
            command.args(["-vn", "-map", "0:a:0?", "-c:a", "libmp3lame", "-q:a", "2"]);
        }
        _ => unreachable!(),
    }
    command.arg(&output.temp);
    run_ffmpeg(command, &output.temp, &output.final_path)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoRedactRegion {
    pub x_percent: f64,
    pub y_percent: f64,
    pub width_percent: f64,
    pub height_percent: f64,
}

pub fn redact_video_regions_to_sibling(
    source: &Path,
    regions: &[VideoRedactRegion],
    suffix: &str,
) -> Result<PathBuf, String> {
    if regions.is_empty() || regions.len() > 32 {
        return Err("video redact requires between 1 and 32 masks".to_string());
    }
    let mut filters = Vec::with_capacity(regions.len());
    for region in regions {
        if ![
            region.x_percent,
            region.y_percent,
            region.width_percent,
            region.height_percent,
        ]
        .iter()
        .all(|value| value.is_finite())
            || !(0.0..=100.0).contains(&region.x_percent)
            || !(0.0..=100.0).contains(&region.y_percent)
            || !(1.0..=100.0).contains(&region.width_percent)
            || !(1.0..=100.0).contains(&region.height_percent)
            || region.x_percent + region.width_percent > 100.0
            || region.y_percent + region.height_percent > 100.0
        {
            return Err("every video redact mask must stay inside 0..100%".to_string());
        }
        filters.push(format!(
            "drawbox=x=iw*{:.6}:y=ih*{:.6}:w=iw*{:.6}:h=ih*{:.6}:color=black@1:t=fill",
            region.x_percent / 100.0,
            region.y_percent / 100.0,
            region.width_percent / 100.0,
            region.height_percent / 100.0
        ));
    }
    if !ffmpeg_available() {
        return Err("FFmpeg is not installed or not available on PATH".to_string());
    }
    let output = reserve_output(source, "mp4", suffix)?;
    let mut command = ffmpeg_command();
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
    command.arg(source);
    command.args([
        "-vf",
        &filters.join(","),
        "-map",
        "0:v:0?",
        "-map",
        "0:a:0?",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-b:a",
        "192k",
    ]);
    command.arg(&output.temp);
    run_ffmpeg(command, &output.temp, &output.final_path)
}

fn export_video_frames_to_directory(
    source: &Path,
    start_seconds: f64,
    interval_seconds: f64,
    frame_count: u32,
    suffix: &str,
) -> Result<PathBuf, String> {
    if !interval_seconds.is_finite() || !(0.05..=3600.0).contains(&interval_seconds) {
        return Err("frame interval must be between 0.05 and 3600 seconds".to_string());
    }
    if !(1..=1000).contains(&frame_count) {
        return Err("frame count must be between 1 and 1000".to_string());
    }
    let folder = reserve_directory(source, suffix)?;
    let pattern = folder.join("frame-%03d.png");
    let mut command = ffmpeg_command();
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-ss"]);
    command.arg(format!("{start_seconds:.3}"));
    command.args(["-i"]);
    command.arg(source);
    command.args([
        "-vf",
        &format!("fps=1/{interval_seconds:.6}"),
        "-frames:v",
        &frame_count.to_string(),
        "-vsync",
        "0",
    ]);
    command.arg(&pattern);
    let result = command
        .output()
        .map_err(|error| format!("could not start FFmpeg: {error}"))?;
    if !result.status.success() {
        let _ = fs::remove_dir_all(&folder);
        let message = String::from_utf8_lossy(&result.stderr).trim().to_string();
        return Err(if message.is_empty() {
            format!("FFmpeg failed with status {}", result.status)
        } else {
            message
        });
    }
    let produced = fs::read_dir(&folder)
        .map_err(|error| format!("could not inspect frame output: {error}"))?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "png"))
        .count();
    if produced == 0 {
        let _ = fs::remove_dir_all(&folder);
        return Err("FFmpeg produced no video frames".to_string());
    }
    Ok(folder)
}

fn audio_tempo_filter(speed: f64) -> String {
    let mut remaining = speed;
    let mut filters = Vec::new();
    while remaining > 2.0 {
        filters.push("atempo=2.0".to_string());
        remaining /= 2.0;
    }
    while remaining < 0.5 {
        filters.push("atempo=0.5".to_string());
        remaining /= 0.5;
    }
    filters.push(format!("atempo={:.6}", remaining));
    filters.join(",")
}

pub fn join_videos_to_sibling(sources: &[PathBuf], suffix: &str) -> Result<PathBuf, String> {
    if sources.len() < 2 {
        return Err("JOIN VIDEO requires at least two video files".to_string());
    }
    if !ffmpeg_available() {
        return Err("FFmpeg is not installed or not available on PATH".to_string());
    }
    let first = sources
        .first()
        .ok_or_else(|| "missing first video".to_string())?;
    let output = reserve_output(first, "mp4", suffix)?;
    let list = output.temp.with_extension("concat.txt");
    let list_text = sources
        .iter()
        .map(|path| {
            let value = path.to_string_lossy().replace('\'', "'\\''");
            format!("file '{value}'")
        })
        .collect::<Vec<_>>()
        .join("\n");
    if let Err(error) = fs::write(&list, format!("{list_text}\n")) {
        let _ = fs::remove_file(&output.temp);
        return Err(format!("could not create join manifest: {error}"));
    }
    let mut command = ffmpeg_command();
    command.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "concat",
        "-safe",
        "0",
        "-i",
    ]);
    command.arg(&list);
    command.args([
        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k",
    ]);
    command.arg(&output.temp);
    let result = run_ffmpeg(command, &output.temp, &output.final_path);
    let _ = fs::remove_file(list);
    result
}

pub fn split_video_to_sibling(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    split_video_with_duration_to_sibling(source, 30.0, suffix)
}

pub fn split_video_with_duration_to_sibling(
    source: &Path,
    segment_seconds: f64,
    suffix: &str,
) -> Result<PathBuf, String> {
    if !ffmpeg_available() {
        return Err("FFmpeg is not installed or not available on PATH".to_string());
    }
    if !segment_seconds.is_finite() || !(1.0..=3600.0).contains(&segment_seconds) {
        return Err("video split duration must be between 1 and 3600 seconds".to_string());
    }
    let folder = reserve_directory(source, suffix)?;
    let pattern = folder.join("part-%03d.mp4");
    let mut command = ffmpeg_command();
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
    command.arg(source);
    command.args(["-c", "copy", "-f", "segment", "-segment_time"]);
    command.arg(format!("{segment_seconds:.3}"));
    command.args(["-reset_timestamps", "1"]);
    command.arg(&pattern);
    let output = command
        .output()
        .map_err(|error| format!("could not start FFmpeg: {error}"))?;
    if !output.status.success() {
        let _ = fs::remove_dir_all(&folder);
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() {
            format!("FFmpeg failed with status {}", output.status)
        } else {
            message
        });
    }
    Ok(folder)
}

fn advanced_args(target: ImageTarget) -> Vec<&'static str> {
    match target {
        ImageTarget::VideoTrim => vec![
            "-t", "30", "-map", "0:v:0?", "-map", "0:a:0?", "-c:v", "libx264", "-pix_fmt",
            "yuv420p", "-c:a", "aac", "-b:a", "192k",
        ],
        ImageTarget::VideoCrop => vec![
            "-vf", "crop=iw*0.8:ih*0.8:iw*0.1:ih*0.1", "-map", "0:v:0?", "-map", "0:a:0?",
            "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k",
        ],
        ImageTarget::VideoSpeed => vec![
            "-filter:v", "setpts=0.5*PTS", "-filter:a", "atempo=2.0", "-map", "0:v:0?", "-map",
            "0:a:0?", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k",
        ],
        ImageTarget::VideoFrames => vec!["-map", "0:v:0?", "-vf", "fps=1", "-frames:v", "1"],
        ImageTarget::VideoRedact => vec![
            "-vf",
            "drawbox=x=iw/3:y=ih/3:w=iw/3:h=ih/3:color=black@1:t=fill",
            "-map",
            "0:v:0?",
            "-map",
            "0:a:0?",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
        ],
        ImageTarget::AudioNormalize => vec![
            "-vn", "-map", "0:a:0?", "-af", "loudnorm=I=-16:TP=-1.5:LRA=11", "-c:a",
            "libmp3lame", "-q:a", "2",
        ],
        ImageTarget::AudioVisualizer => vec![
            "-filter_complex",
            "[0:a]showwaves=s=1280x720:mode=line:rate=25,format=yuv420p[v]",
            "-map",
            "[v]",
            "-map",
            "0:a:0?",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-shortest",
        ],
        ImageTarget::AudioTrim => vec!["-t", "30", "-vn", "-map", "0:a:0?", "-c:a", "libmp3lame", "-q:a", "2"],
        ImageTarget::AudioChannels => vec!["-vn", "-map", "0:a:0?", "-ac", "2", "-c:a", "libmp3lame", "-q:a", "2"],
        ImageTarget::AudioBleep => vec![
            "-f", "lavfi", "-i", "sine=frequency=1000:duration=1", "-filter_complex",
            "[0:a]volume=enable='between(t,0,1)':volume=0[a0];[1:a]adelay=0|0[beep];[a0][beep]amix=inputs=2:duration=first[a]",
            "-map", "[a]", "-c:a", "libmp3lame", "-q:a", "2",
        ],
        _ => Vec::new(),
    }
}

fn run_ffmpeg(mut command: Command, temp: &Path, final_path: &Path) -> Result<PathBuf, String> {
    let result = command
        .output()
        .map_err(|error| format!("could not start FFmpeg: {error}"))?;
    if !result.status.success() {
        let _ = fs::remove_file(temp);
        let message = String::from_utf8_lossy(&result.stderr).trim().to_string();
        return Err(if message.is_empty() {
            format!("FFmpeg failed with status {}", result.status)
        } else {
            message
        });
    }
    fs::rename(temp, final_path).map_err(|error| {
        let _ = fs::remove_file(temp);
        format!("could not finalize media output: {error}")
    })?;
    Ok(final_path.to_path_buf())
}

fn ffmpeg_command() -> Command {
    crate::tools::ffmpeg()
}

fn codec_args(target: ImageTarget) -> Vec<&'static str> {
    match target {
        ImageTarget::Mp3 => vec!["-map", "0:a:0?", "-vn", "-c:a", "libmp3lame", "-q:a", "2"],
        ImageTarget::M4a => vec!["-map", "0:a:0?", "-vn", "-c:a", "aac", "-b:a", "192k"],
        ImageTarget::Wav => vec!["-map", "0:a:0?", "-vn", "-c:a", "pcm_s16le"],
        ImageTarget::Flac => vec!["-map", "0:a:0?", "-vn", "-c:a", "flac"],
        ImageTarget::Ogg => vec!["-map", "0:a:0?", "-vn", "-c:a", "libvorbis", "-q:a", "5"],
        ImageTarget::Opus => vec!["-map", "0:a:0?", "-vn", "-c:a", "libopus", "-b:a", "128k"],
        ImageTarget::Aiff => vec!["-map", "0:a:0?", "-vn", "-c:a", "pcm_s16be"],
        ImageTarget::Wma => vec!["-map", "0:a:0?", "-vn", "-c:a", "wmav2", "-b:a", "192k"],
        ImageTarget::Mp4 | ImageTarget::Mov | ImageTarget::Mkv => vec![
            "-map", "0:v:0?", "-map", "0:a:0?", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a",
            "aac", "-b:a", "192k",
        ],
        ImageTarget::Webm => vec![
            "-map",
            "0:v:0?",
            "-map",
            "0:a:0?",
            "-c:v",
            "libvpx-vp9",
            "-c:a",
            "libopus",
            "-b:a",
            "128k",
        ],
        ImageTarget::Avi => vec![
            "-map",
            "0:v:0?",
            "-map",
            "0:a:0?",
            "-c:v",
            "mpeg4",
            "-q:v",
            "5",
            "-c:a",
            "libmp3lame",
            "-q:a",
            "4",
        ],
        ImageTarget::Wmv => vec![
            "-map",
            "0:v:0?",
            "-map",
            "0:a:0?",
            "-c:v",
            "msmpeg4v2",
            "-c:a",
            "wmav2",
            "-b:a",
            "192k",
        ],
        ImageTarget::Gif => vec![
            "-map",
            "0:v:0?",
            "-vf",
            "fps=15,scale=iw:-1:flags=lanczos",
            "-loop",
            "0",
        ],
        _ => Vec::new(),
    }
}

struct ReservedOutput {
    final_path: PathBuf,
    temp: PathBuf,
}

fn reserve_output(source: &Path, extension: &str, suffix: &str) -> Result<ReservedOutput, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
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
        let final_path = parent.join(format!("{stem}-{suffix}{number_suffix}.{extension}"));
        if final_path.exists() {
            continue;
        }
        let temp = parent.join(format!(
            ".tanjerin-{}-{stamp}-{number}.{extension}",
            std::process::id()
        ));
        fs::File::create_new(&temp)
            .map_err(|error| format!("could not reserve media output: {error}"))?;
        return Ok(ReservedOutput { final_path, temp });
    }
    Err("could not find a free media output filename".to_string())
}

fn reserve_directory(source: &Path, suffix: &str) -> Result<PathBuf, String> {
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
        let folder = parent.join(format!("{stem}-{suffix}{number_suffix}"));
        if folder.exists() {
            continue;
        }
        fs::create_dir(&folder)
            .map_err(|error| format!("could not reserve media output folder: {error}"))?;
        return Ok(folder);
    }
    Err("could not find a free media output folder name".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn converts_generated_wav_to_mp3_when_ffmpeg_is_available() {
        if !ffmpeg_available() {
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "tanjerin-audio-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let wav = root.join("tone.wav");
        let status = ffmpeg_command()
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=1000:duration=0.1",
                "-ar",
                "8000",
                "-ac",
                "1",
            ])
            .arg(&wav)
            .status()
            .unwrap();
        assert!(status.success());
        let output = convert_to_sibling(&wav, ImageTarget::Mp3, "converted").unwrap();
        assert!(output.is_file());
        let clean = strip_metadata_to_sibling(&wav, "clean").unwrap();
        assert_eq!(
            clean.extension().and_then(|value| value.to_str()),
            Some("wav")
        );
        assert!(clean.is_file());
        assert!(wav.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn converts_generated_mp4_to_gif_when_ffmpeg_is_available() {
        if !ffmpeg_available() {
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "tanjerin-video-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let mp4 = root.join("clip.mp4");
        let status = ffmpeg_command()
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=16x16:d=0.1",
                "-an",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&mp4)
            .status()
            .unwrap();
        assert!(status.success());
        let output = convert_to_sibling(&mp4, ImageTarget::Gif, "converted").unwrap();
        assert!(output.is_file());
        assert!(mp4.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn converts_generated_avif_through_the_local_provider_when_available() {
        if !avif_available() {
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "tanjerin-avif-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let avif = root.join("sample.avif");
        let status = ffmpeg_command()
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=orange:s=16x16:d=0.1",
                "-frames:v",
                "1",
                "-c:v",
                "libaom-av1",
                "-still-picture",
                "1",
                "-f",
                "avif",
            ])
            .arg(&avif)
            .status()
            .unwrap();
        assert!(status.success());
        let decoded = decode_avif(&avif).unwrap();
        assert_eq!(decoded.dimensions(), (16, 16));
        let output = convert_avif_to_sibling(&avif, ImageTarget::Png, "converted").unwrap();
        assert_eq!(image::open(&output).unwrap().dimensions(), (16, 16));
        let pdf =
            crate::image_conversion::convert_to_sibling(&avif, ImageTarget::Pdf, "pdf").unwrap();
        assert!(pdf.is_file());
        assert!(avif.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn fixed_preset_media_tools_create_new_outputs() {
        if !ffmpeg_available() {
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "tanjerin-advanced-media-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let video = root.join("clip.mp4");
        let audio = root.join("tone.wav");
        let video_status = ffmpeg_command()
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=32x32:d=0.3",
                "-an",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&video)
            .status()
            .unwrap();
        assert!(video_status.success());
        let audio_status = ffmpeg_command()
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=0.3",
                "-ar",
                "8000",
                "-ac",
                "1",
            ])
            .arg(&audio)
            .status()
            .unwrap();
        assert!(audio_status.success());

        for target in [
            ImageTarget::VideoTrim,
            ImageTarget::VideoCrop,
            ImageTarget::VideoSpeed,
            ImageTarget::VideoFrames,
            ImageTarget::VideoRedact,
        ] {
            let output = convert_to_sibling(&video, target, "tool").unwrap();
            assert!(output.is_file(), "missing output for {}", target.label());
        }
        let joined = join_videos_to_sibling(&[video.clone(), video.clone()], "joined").unwrap();
        assert!(joined.is_file());
        let split = split_video_to_sibling(&video, "split").unwrap();
        assert!(split.join("part-000.mp4").is_file());
        let frame = convert_parameterized_to_sibling(
            &video,
            ImageTarget::VideoFrames,
            "frame-parameterized",
            0.1,
            0.0,
            0.0,
            0.0,
        )
        .unwrap();
        assert!(frame.is_file());
        let frame_sequence = convert_parameterized_to_sibling(
            &video,
            ImageTarget::VideoFrames,
            "frame-sequence",
            0.0,
            0.05,
            2.0,
            0.0,
        )
        .unwrap();
        assert!(frame_sequence.is_dir());
        assert!(fs::read_dir(&frame_sequence)
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| entry.path().extension().is_some_and(|ext| ext == "png")));
        let gif = convert_parameterized_to_sibling(
            &video,
            ImageTarget::Gif,
            "gif-parameterized",
            10.0,
            64.0,
            0.0,
            0.0,
        )
        .unwrap();
        assert!(gif.is_file());
        let split_parameterized = convert_parameterized_to_sibling(
            &video,
            ImageTarget::VideoSplit,
            "split-parameterized",
            1.0,
            0.0,
            0.0,
            0.0,
        )
        .unwrap();
        assert!(split_parameterized.join("part-000.mp4").is_file());

        for target in [
            ImageTarget::AudioNormalize,
            ImageTarget::AudioTrim,
            ImageTarget::AudioChannels,
            ImageTarget::AudioBleep,
        ] {
            let output = convert_to_sibling(&audio, target, "tool").unwrap();
            assert!(output.is_file(), "missing output for {}", target.label());
        }
        let visualizer = convert_to_sibling(&audio, ImageTarget::AudioVisualizer, "visualizer");
        assert!(
            visualizer.is_ok(),
            "audio visualizer failed: {visualizer:?}"
        );
        let parameterized_audio = convert_parameterized_to_sibling(
            &audio,
            ImageTarget::AudioTrim,
            "parameterized",
            0.05,
            0.1,
            1.0,
            0.0,
        )
        .unwrap();
        assert!(parameterized_audio.is_file());
        let normalized_audio = convert_parameterized_to_sibling(
            &audio,
            ImageTarget::AudioNormalize,
            "normalized",
            -16.0,
            -1.5,
            11.0,
            0.0,
        )
        .unwrap();
        assert!(normalized_audio.is_file());
        let channel_audio = convert_parameterized_to_sibling(
            &audio,
            ImageTarget::AudioChannels,
            "channels",
            2.0,
            30.0,
            1.0,
            0.0,
        )
        .unwrap();
        assert!(channel_audio.is_file());
        let parameterized_video = convert_parameterized_to_sibling(
            &video,
            ImageTarget::VideoTrim,
            "parameterized",
            0.05,
            0.1,
            1.0,
            0.0,
        )
        .unwrap();
        assert!(parameterized_video.is_file());
        let cropped_video = convert_parameterized_to_sibling(
            &video,
            ImageTarget::VideoCrop,
            "parameterized-crop",
            80.0,
            80.0,
            1.0,
            0.0,
        )
        .unwrap();
        assert!(cropped_video.is_file());
        let redacted_video = convert_parameterized_to_sibling(
            &video,
            ImageTarget::VideoRedact,
            "parameterized-redact",
            25.0,
            25.0,
            50.0,
            50.0,
        )
        .unwrap();
        assert!(redacted_video.is_file());
        let visualized_audio = convert_parameterized_to_sibling(
            &audio,
            ImageTarget::AudioVisualizer,
            "parameterized-visualizer",
            320.0,
            180.0,
            10.0,
            0.0,
        )
        .unwrap();
        assert!(visualized_audio.is_file());
        let bleeped_audio = convert_parameterized_to_sibling(
            &audio,
            ImageTarget::AudioBleep,
            "parameterized-bleep",
            0.05,
            0.1,
            1.0,
            0.0,
        )
        .unwrap();
        assert!(bleeped_audio.is_file());
        assert!(audio.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn video_redact_supports_multiple_masks() {
        if !ffmpeg_available() {
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "tanjerin-video-redact-masks-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let video = root.join("clip.mp4");
        let status = ffmpeg_command()
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=32x32:d=0.3",
                "-an",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&video)
            .status()
            .unwrap();
        assert!(status.success());
        let output = redact_video_regions_to_sibling(
            &video,
            &[
                VideoRedactRegion {
                    x_percent: 0.0,
                    y_percent: 0.0,
                    width_percent: 20.0,
                    height_percent: 100.0,
                },
                VideoRedactRegion {
                    x_percent: 80.0,
                    y_percent: 0.0,
                    width_percent: 20.0,
                    height_percent: 100.0,
                },
            ],
            "multi-redacted",
        )
        .unwrap();
        assert!(output.is_file());
        assert!(video.is_file());
        fs::remove_dir_all(root).unwrap();
    }
}
