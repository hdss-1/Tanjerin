use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
};

const MAX_PROBE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Jpeg,
    Png,
    Webp,
    Bmp,
    Tiff,
    Avif,
    Heic,
    Svg,
    Mp3,
    Flac,
    M4a,
    Wav,
    Ogg,
    Opus,
    Aiff,
    Wma,
    Mp4,
    Mov,
    Mkv,
    Webm,
    Avi,
    Wmv,
    Gif,
    Pdf,
    Csv,
    Tsv,
    Txt,
    Markdown,
    Srt,
    Vtt,
    Html,
    Epub,
    Tar,
    Gzip,
    Rar,
    Xlsx,
    Xls,
    Ods,
    Docx,
    Pptx,
    Zip,
    Folder,
    Unknown,
}

impl FileKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Jpeg => "JPG",
            Self::Png => "PNG",
            Self::Webp => "WebP",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Avif => "AVIF",
            Self::Heic => "HEIC",
            Self::Svg => "SVG",
            Self::Mp3 => "MP3",
            Self::Flac => "FLAC",
            Self::M4a => "M4A",
            Self::Wav => "WAV",
            Self::Ogg => "OGG",
            Self::Opus => "OPUS",
            Self::Aiff => "AIFF",
            Self::Wma => "WMA",
            Self::Mp4 => "MP4",
            Self::Mov => "MOV",
            Self::Mkv => "MKV",
            Self::Webm => "WebM",
            Self::Avi => "AVI",
            Self::Wmv => "WMV",
            Self::Gif => "GIF",
            Self::Pdf => "PDF",
            Self::Csv => "CSV",
            Self::Tsv => "TSV",
            Self::Txt => "TXT",
            Self::Markdown => "MD",
            Self::Srt => "SRT",
            Self::Vtt => "VTT",
            Self::Html => "HTML",
            Self::Epub => "EPUB",
            Self::Tar => "TAR",
            Self::Gzip => "GZIP",
            Self::Rar => "RAR",
            Self::Xlsx => "XLSX",
            Self::Xls => "XLS",
            Self::Ods => "ODS",
            Self::Docx => "DOCX",
            Self::Pptx => "PPTX",
            Self::Zip => "ZIP",
            Self::Folder => "Folder",
            Self::Unknown => "Unknown",
        }
    }

    pub const fn is_image(self) -> bool {
        matches!(
            self,
            Self::Jpeg | Self::Png | Self::Webp | Self::Bmp | Self::Tiff | Self::Avif
        )
    }

    pub const fn is_audio(self) -> bool {
        matches!(
            self,
            Self::Mp3
                | Self::Flac
                | Self::M4a
                | Self::Wav
                | Self::Ogg
                | Self::Opus
                | Self::Aiff
                | Self::Wma
        )
    }

    pub const fn is_video(self) -> bool {
        matches!(
            self,
            Self::Mp4 | Self::Mov | Self::Mkv | Self::Webm | Self::Avi | Self::Wmv | Self::Gif
        )
    }
}

#[derive(Debug, Clone)]
pub struct DetectedItem {
    pub path: PathBuf,
    pub kind: FileKind,
    pub readable: bool,
    pub has_audio: Option<bool>,
    pub media_info: Option<MediaInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaInfo {
    pub duration_seconds: Option<f64>,
    pub bitrate_bps: Option<u64>,
    pub channels: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    pub has_audio: Option<bool>,
}

pub fn detect_path(path: &Path) -> io::Result<DetectedItem> {
    let metadata = fs::metadata(path)?;
    if metadata.is_dir() {
        return Ok(DetectedItem {
            path: path.to_path_buf(),
            kind: FileKind::Folder,
            readable: true,
            has_audio: None,
            media_info: None,
        });
    }
    if !metadata.is_file() {
        return Ok(DetectedItem {
            path: path.to_path_buf(),
            kind: FileKind::Unknown,
            readable: false,
            has_audio: None,
            media_info: None,
        });
    }

    let bytes = read_probe(path, metadata.len())?;
    let kind = detect_kind(path, &bytes);
    let media_info = if kind.is_audio() || kind.is_video() {
        probe_media_info(path, kind)
    } else {
        None
    };
    let has_audio = if kind.is_video() {
        media_info
            .as_ref()
            .and_then(|info| info.has_audio)
            .or_else(|| probe_video_has_audio(path))
            .or_else(|| {
                if metadata.len() <= MAX_PROBE_BYTES {
                    Some(contains_box_handler(&bytes, b"soun"))
                } else {
                    // Do not offer audio extraction when a large container was not
                    // fully inspected. A false negative is safer than a fake route.
                    None
                }
            })
    } else {
        None
    };

    Ok(DetectedItem {
        path: path.to_path_buf(),
        kind,
        readable: true,
        has_audio,
        media_info,
    })
}

pub fn detect_paths(paths: &[PathBuf]) -> io::Result<Vec<DetectedItem>> {
    paths.iter().map(|path| detect_path(path)).collect()
}

/// Returns the compact center text used by the radial menu.
///
/// Metadata failures are intentionally ignored here: drag validation still
/// happens through `detect_paths`, while the UI can fall back to a zero-size
/// summary without exposing a private path or blocking the drag loop.
pub fn summarize_paths(paths: &[PathBuf]) -> (String, String) {
    let count = paths.len();
    let count_text = format!("{count} file{}", if count == 1 { "" } else { "s" });
    let total_bytes = paths
        .iter()
        .filter_map(|path| fs::metadata(path).ok())
        .filter(|metadata| metadata.is_file())
        .map(|metadata| metadata.len())
        .sum::<u64>();
    (count_text, format_file_size(total_bytes))
}

fn format_file_size(bytes: u64) -> String {
    const KILOBYTE: f64 = 1_000.0;
    const MEGABYTE: f64 = 1_000_000.0;
    const GIGABYTE: f64 = 1_000_000_000.0;

    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / GIGABYTE)
    } else if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / MEGABYTE)
    } else if bytes >= 1_000 {
        format!("{:.1} KB", bytes as f64 / KILOBYTE)
    } else {
        format!("{bytes} B")
    }
}

fn read_probe(path: &Path, size: u64) -> io::Result<Vec<u8>> {
    let length = size.min(MAX_PROBE_BYTES) as usize;
    let mut file = fs::File::open(path)?;
    let mut bytes = Vec::with_capacity(length);
    file.by_ref().take(length as u64).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn detect_kind(path: &Path, bytes: &[u8]) -> FileKind {
    if bytes.starts_with(b"\xFF\xD8\xFF") {
        return FileKind::Jpeg;
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1A\n") {
        return FileKind::Png;
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return FileKind::Webp;
    }
    if bytes.starts_with(b"BM") {
        return FileKind::Bmp;
    }
    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        return FileKind::Tiff;
    }
    if bytes.starts_with(b"fLaC") {
        return FileKind::Flac;
    }
    if bytes.starts_with(b"RIFF") && bytes.len() >= 12 && &bytes[8..12] == b"WAVE" {
        return FileKind::Wav;
    }
    if bytes.starts_with(b"OggS") {
        return if bytes.windows(8).any(|window| window == b"OpusHead") {
            FileKind::Opus
        } else {
            FileKind::Ogg
        };
    }
    if bytes.starts_with(b"FORM") && bytes.len() >= 12 && &bytes[8..12] == b"AIFF" {
        return FileKind::Aiff;
    }
    if bytes.starts_with(b"\x30\x26\xB2\x75\x8E\x66\xCF\x11") {
        return FileKind::Wma;
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return FileKind::Gif;
    }
    if bytes.starts_with(b"%PDF-") {
        return FileKind::Pdf;
    }
    if bytes.starts_with(b"\x1F\x8B") {
        return FileKind::Gzip;
    }
    if bytes.starts_with(b"Rar!\x1A\x07") {
        return FileKind::Rar;
    }
    if bytes.len() >= 265 && &bytes[257..265] == b"ustar\0" {
        return FileKind::Tar;
    }
    if let Some(kind) = detect_office_or_archive(path, bytes) {
        return kind;
    }
    if is_ftyp_brand(bytes, b"avif") || is_ftyp_brand(bytes, b"avis") {
        return FileKind::Avif;
    }
    if is_ftyp_brand(bytes, b"heic")
        || is_ftyp_brand(bytes, b"heix")
        || is_ftyp_brand(bytes, b"hevc")
        || is_ftyp_brand(bytes, b"hevx")
    {
        return FileKind::Heic;
    }
    if is_ftyp_brand(bytes, b"qt  ") {
        return FileKind::Mov;
    }
    if is_ftyp_brand(bytes, b"M4A ")
        || is_ftyp_brand(bytes, b"M4B ")
        || is_ftyp_brand(bytes, b"mp4a")
    {
        return FileKind::M4a;
    }
    if is_mp4(bytes) {
        return FileKind::Mp4;
    }
    if bytes.starts_with(b"\x1A\x45\xDF\xA3") {
        let lower = String::from_utf8_lossy(bytes).to_ascii_lowercase();
        return if lower.contains("webm") {
            FileKind::Webm
        } else {
            FileKind::Mkv
        };
    }
    if bytes.starts_with(b"RIFF") && bytes.len() >= 12 && &bytes[8..12] == b"AVI " {
        return FileKind::Avi;
    }
    if bytes.starts_with(b"ID3") || looks_like_mp3_frame(bytes) {
        return FileKind::Mp3;
    }
    if looks_like_svg(bytes) {
        return FileKind::Svg;
    }
    if let Some(kind) = detect_text_kind(path, bytes) {
        return kind;
    }
    FileKind::Unknown
}

fn detect_office_or_archive(path: &Path, bytes: &[u8]) -> Option<FileKind> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is_zip = bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(b"PK\x05\x06")
        || bytes.starts_with(b"PK\x07\x08");
    if is_zip {
        let has = |marker: &[u8]| bytes.windows(marker.len()).any(|window| window == marker);
        if has(b"application/epub+zip") || extension == "epub" {
            return Some(FileKind::Epub);
        }
        if has(b"xl/") || extension == "xlsx" || extension == "xlsm" {
            return Some(FileKind::Xlsx);
        }
        if has(b"word/") || extension == "docx" {
            return Some(FileKind::Docx);
        }
        if has(b"ppt/") || extension == "pptx" {
            return Some(FileKind::Pptx);
        }
        if has(b"mimetypeapplication/vnd.oasis.opendocument.spreadsheet") || extension == "ods" {
            return Some(FileKind::Ods);
        }
        return Some(FileKind::Zip);
    }

    if bytes.starts_with(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1") && extension == "xls" {
        return Some(FileKind::Xls);
    }
    None
}

fn detect_text_kind(path: &Path, bytes: &[u8]) -> Option<FileKind> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    if extension.eq_ignore_ascii_case("tsv") && looks_like_delimited_text(path, bytes) {
        return Some(FileKind::Tsv);
    }
    if extension.eq_ignore_ascii_case("txt") && looks_like_text(bytes) {
        return Some(FileKind::Txt);
    }
    if extension.eq_ignore_ascii_case("srt") && looks_like_srt(bytes) {
        return Some(FileKind::Srt);
    }
    if extension.eq_ignore_ascii_case("vtt") && looks_like_vtt(bytes) {
        return Some(FileKind::Vtt);
    }
    if (extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm"))
        && looks_like_html(bytes)
    {
        return Some(FileKind::Html);
    }
    if (extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown"))
        && looks_like_text(bytes)
    {
        return Some(FileKind::Markdown);
    }
    if looks_like_delimited_text(path, bytes) {
        return Some(FileKind::Csv);
    }
    None
}

fn looks_like_html(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    trimmed.starts_with("<!doctype html")
        || trimmed.starts_with("<html")
        || trimmed.contains("<body")
}

fn looks_like_srt(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    text.lines()
        .any(|line| line.contains(" --> ") && line.contains(','))
}

fn looks_like_vtt(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    text.trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("WEBVTT")
        || text
            .lines()
            .any(|line| line.contains(" --> ") && line.contains('.'))
}

fn looks_like_text(bytes: &[u8]) -> bool {
    if bytes.contains(&0) {
        return false;
    }
    std::str::from_utf8(bytes).is_ok()
}

fn is_mp4(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[4..8] == b"ftyp"
}

fn is_ftyp_brand(bytes: &[u8], brand: &[u8; 4]) -> bool {
    bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && bytes[8..32.min(bytes.len())]
            .windows(4)
            .any(|window| window == brand)
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && trimmed.contains("<svg"))
}

fn contains_box_handler(bytes: &[u8], handler: &[u8; 4]) -> bool {
    bytes.windows(handler.len()).any(|window| window == handler)
}

fn probe_video_has_audio(path: &Path) -> Option<bool> {
    let output = ffprobe_command()
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_type",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(!String::from_utf8_lossy(&output.stdout).trim().is_empty())
}

fn probe_media_info(path: &Path, kind: FileKind) -> Option<MediaInfo> {
    let output = ffprobe_command()
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration,bit_rate:stream=codec_type,channels,sample_rate,bit_rate",
            "-of",
            "default=nw=1",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let mut duration_seconds = None;
    let mut bitrate_bps = None;
    let mut channels = None;
    let mut sample_rate_hz = None;
    let mut saw_stream = false;
    let mut saw_audio = false;
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "duration" => duration_seconds = value.parse::<f64>().ok().filter(|v| v.is_finite()),
            "bit_rate" => bitrate_bps = value.parse::<u64>().ok().or(bitrate_bps),
            "codec_type" => {
                saw_stream = true;
                if value.eq_ignore_ascii_case("audio") {
                    saw_audio = true;
                }
            }
            "channels" => channels = value.parse::<u32>().ok(),
            "sample_rate" => sample_rate_hz = value.parse::<u32>().ok(),
            _ => {}
        }
    }
    if !saw_stream && duration_seconds.is_none() && bitrate_bps.is_none() {
        return None;
    }
    Some(MediaInfo {
        duration_seconds,
        bitrate_bps,
        channels,
        sample_rate_hz,
        has_audio: if kind.is_video() || kind.is_audio() {
            Some(saw_audio || kind.is_audio())
        } else {
            None
        },
    })
}

fn ffprobe_command() -> Command {
    crate::tools::ffprobe()
}

fn looks_like_mp3_frame(bytes: &[u8]) -> bool {
    bytes.windows(4).any(|window| {
        let bitrate_index = window[2] >> 4;
        let sample_rate_index = (window[2] >> 2) & 0x03;
        window[0] == 0xFF
            && (window[1] & 0xE0) == 0xE0
            && (window[1] & 0x06) != 0
            && bitrate_index != 0
            && bitrate_index != 0x0F
            && sample_rate_index != 0x03
    })
}

fn looks_like_delimited_text(path: &Path, bytes: &[u8]) -> bool {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    let explicit_delimited_extension =
        extension.eq_ignore_ascii_case("csv") || extension.eq_ignore_ascii_case("tsv");

    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        decode_utf16(bytes, true)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        decode_utf16(bytes, false)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .take(8)
        .collect();
    if lines.len() < 2 {
        return false;
    }

    let comma_counts: Vec<usize> = lines.iter().map(|line| line.matches(',').count()).collect();
    let tab_counts: Vec<usize> = lines
        .iter()
        .map(|line| line.matches('\t').count())
        .collect();
    let comma_table =
        comma_counts[0] > 0 && comma_counts.iter().all(|count| *count == comma_counts[0]);
    let tab_table = tab_counts[0] > 0 && tab_counts.iter().all(|count| *count == tab_counts[0]);
    explicit_delimited_extension && (comma_table || tab_table) || comma_table || tab_table
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes[2..].chunks(2) {
        if pair.len() != 2 {
            continue;
        }
        let value = if little_endian {
            u16::from_le_bytes([pair[0], pair[1]])
        } else {
            u16::from_be_bytes([pair[0], pair[1]])
        };
        units.push(value);
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_signatures_before_extensions() {
        let jpeg = detect_kind(Path::new("wrong.png"), b"\xFF\xD8\xFF\xE0");
        let png = detect_kind(Path::new("wrong.jpg"), b"\x89PNG\r\n\x1A\n");
        assert_eq!(jpeg, FileKind::Jpeg);
        assert_eq!(png, FileKind::Png);
    }

    #[test]
    fn detects_initial_spec_formats() {
        assert_eq!(
            detect_kind(Path::new("a.webp"), b"RIFFxxxxWEBP"),
            FileKind::Webp
        );
        assert_eq!(
            detect_kind(Path::new("a.bmp"), b"BM\x00\x00"),
            FileKind::Bmp
        );
        assert_eq!(
            detect_kind(Path::new("a.tiff"), b"II*\0\x08\0"),
            FileKind::Tiff
        );
        assert_eq!(
            detect_kind(Path::new("a.avif"), b"\0\0\0\x18ftypavif"),
            FileKind::Avif
        );
        assert_eq!(
            detect_kind(Path::new("a.heic"), b"\0\0\0\x18ftypheic"),
            FileKind::Heic
        );
        assert_eq!(
            detect_kind(Path::new("a.svg"), b"<svg viewBox='0 0 1 1'>"),
            FileKind::Svg
        );
        assert_eq!(
            detect_kind(Path::new("a.flac"), b"fLaC\0\0"),
            FileKind::Flac
        );
        assert_eq!(
            detect_kind(Path::new("a.wav"), b"RIFFxxxxWAVEfmt "),
            FileKind::Wav
        );
        assert_eq!(
            detect_kind(Path::new("a.ogg"), b"OggSxxxxvorbis"),
            FileKind::Ogg
        );
        assert_eq!(
            detect_kind(Path::new("a.opus"), b"OggSxxxxOpusHead"),
            FileKind::Opus
        );
        assert_eq!(detect_kind(Path::new("a.gif"), b"GIF89a"), FileKind::Gif);
        assert_eq!(detect_kind(Path::new("a.mp3"), b"ID3\0\0"), FileKind::Mp3);
        assert_eq!(
            detect_kind(Path::new("a.mp4"), b"\0\0\0\x18ftypisom"),
            FileKind::Mp4
        );
        assert_eq!(detect_kind(Path::new("a.pdf"), b"%PDF-1.7"), FileKind::Pdf);
        assert_eq!(
            detect_kind(Path::new("a.csv"), b"name,value\nA,1\n"),
            FileKind::Csv
        );
        assert_eq!(
            detect_kind(Path::new("a.tsv"), b"name\tvalue\nA\t1\n"),
            FileKind::Tsv
        );
        assert_eq!(
            detect_kind(Path::new("a.xlsx"), b"PK\x03\x04...xl/workbook.xml"),
            FileKind::Xlsx
        );
        assert_eq!(
            detect_kind(Path::new("a.docx"), b"PK\x03\x04...word/document.xml"),
            FileKind::Docx
        );
        assert_eq!(
            detect_kind(Path::new("a.xls"), b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1"),
            FileKind::Xls
        );
        assert_eq!(
            detect_kind(
                Path::new("a.srt"),
                b"1\n00:00:01,000 --> 00:00:02,000\nHello\n"
            ),
            FileKind::Srt
        );
        assert_eq!(
            detect_kind(
                Path::new("a.vtt"),
                b"WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHello\n"
            ),
            FileKind::Vtt
        );
        assert_eq!(
            detect_kind(
                Path::new("a.html"),
                b"<!doctype html><html><body>Hello</body></html>"
            ),
            FileKind::Html
        );
        assert_eq!(
            detect_kind(Path::new("a.gz"), b"\x1F\x8B\x08\x00"),
            FileKind::Gzip
        );
        assert_eq!(
            detect_kind(Path::new("a.rar"), b"Rar!\x1A\x07\x00"),
            FileKind::Rar
        );
    }

    #[test]
    fn detects_mp4_audio_only_when_handler_is_present() {
        let mut mp4 = b"\0\0\0\x18ftypisom moov trak mdia hdlr soun".to_vec();
        assert_eq!(detect_kind(Path::new("a.mp4"), &mp4), FileKind::Mp4);
        assert!(contains_box_handler(&mp4, b"soun"));
        mp4.truncate(mp4.len() - 4);
        assert!(!contains_box_handler(&mp4, b"soun"));
    }

    #[test]
    fn uses_ffprobe_for_real_video_audio_streams_when_available() {
        if ffprobe_command().arg("-version").output().is_err()
            || ffmpeg_command().arg("-version").output().is_err()
        {
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "tanjerin-detection-probe-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let silent = root.join("silent.mp4");
        let with_audio = root.join("with-audio.mp4");
        let silent_status = ffmpeg_command()
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=16x16:d=0.2",
                "-an",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&silent)
            .status()
            .unwrap();
        let audio_status = ffmpeg_command()
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=16x16:d=0.2",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=0.2",
                "-shortest",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ])
            .arg(&with_audio)
            .status()
            .unwrap();
        if !silent_status.success() || !audio_status.success() {
            let _ = fs::remove_dir_all(root);
            return;
        }
        let silent_item = detect_path(&silent).unwrap();
        let audio_item = detect_path(&with_audio).unwrap();
        assert_eq!(silent_item.has_audio, Some(false));
        assert_eq!(audio_item.has_audio, Some(true));
        assert!(audio_item
            .media_info
            .and_then(|info| info.duration_seconds)
            .is_some_and(|duration| duration > 0.0));
        assert!(audio_item
            .media_info
            .and_then(|info| info.channels)
            .is_some_and(|channels| channels >= 1));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn formats_file_summary_without_paths() {
        assert_eq!(format_file_size(0), "0 B");
        assert_eq!(format_file_size(1_600_000), "1.6 MB");
        assert_eq!(format_file_size(2_500), "2.5 KB");
    }

    fn ffmpeg_command() -> Command {
        crate::tools::ffmpeg()
    }
}
