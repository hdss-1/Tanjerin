use crate::detection::{DetectedItem, FileKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageTarget {
    Jpeg,
    Png,
    Webp,
    Bmp,
    Tiff,
    Avif,
    Crop,
    Collage,
    Compress,
    Edit,
    Background,
    Redact,
    Annotate,
    StripMetadata,
    Metadata,
    Pdf,
    CompressPdf,
    Qr,
    MergePdf,
    SplitPdf,
    OrganizePdf,
    Xlsx,
    Docx,
    Pptx,
    Csv,
    Tsv,
    Txt,
    Srt,
    Vtt,
    Markdown,
    Html,
    Epub,
    Extract,
    Mp3,
    M4a,
    Wav,
    Flac,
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
    VideoTrim,
    VideoCrop,
    VideoSpeed,
    VideoJoin,
    VideoFrames,
    VideoSplit,
    VideoRedact,
    AudioNormalize,
    AudioVisualizer,
    AudioTrim,
    AudioChannels,
    AudioBleep,
}

impl ImageTarget {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Jpeg => "JPG",
            Self::Png => "PNG",
            Self::Webp => "WEBP",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Avif => "AVIF",
            Self::Crop => "CROP",
            Self::Collage => "COLLAGE",
            Self::Compress => "COMPRESS",
            Self::Edit => "EDIT",
            Self::Background => "BACKGROUND",
            Self::Redact => "REDACT",
            Self::Annotate => "ANNOTATE",
            Self::StripMetadata => "NO METADATA",
            Self::Metadata => "METADATA",
            Self::Pdf => "PDF",
            Self::CompressPdf => "COMPRESS PDF",
            Self::Qr => "QR",
            Self::MergePdf => "MERGE PDF",
            Self::SplitPdf => "SPLIT PDF",
            Self::OrganizePdf => "ORGANIZE PDF",
            Self::Xlsx => "XLSX",
            Self::Docx => "DOCX",
            Self::Pptx => "PPTX",
            Self::Csv => "CSV",
            Self::Tsv => "TSV",
            Self::Txt => "TXT",
            Self::Srt => "SRT",
            Self::Vtt => "VTT",
            Self::Markdown => "MD",
            Self::Html => "HTML",
            Self::Epub => "EPUB",
            Self::Extract => "UNPACK",
            Self::Mp3 => "MP3",
            Self::M4a => "M4A",
            Self::Wav => "WAV",
            Self::Flac => "FLAC",
            Self::Ogg => "OGG",
            Self::Opus => "OPUS",
            Self::Aiff => "AIFF",
            Self::Wma => "WMA",
            Self::Mp4 => "MP4",
            Self::Mov => "MOV",
            Self::Mkv => "MKV",
            Self::Webm => "WEBM",
            Self::Avi => "AVI",
            Self::Wmv => "WMV",
            Self::Gif => "GIF",
            Self::VideoTrim => "TRIM VIDEO",
            Self::VideoCrop => "CROP VIDEO",
            Self::VideoSpeed => "SPEED VIDEO",
            Self::VideoJoin => "JOIN VIDEO",
            Self::VideoFrames => "VIDEO FRAME",
            Self::VideoSplit => "SPLIT VIDEO",
            Self::VideoRedact => "REDACT VIDEO",
            Self::AudioNormalize => "NORMALIZE",
            Self::AudioVisualizer => "VISUALIZER",
            Self::AudioTrim => "TRIM AUDIO",
            Self::AudioChannels => "CHANNELS",
            Self::AudioBleep => "BLEEP",
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
            Self::Avif => "avif",
            Self::Crop
            | Self::Collage
            | Self::Edit
            | Self::Background
            | Self::Redact
            | Self::Annotate
            | Self::StripMetadata => "png",
            Self::Metadata => "png",
            Self::Compress => "webp",
            Self::Pdf => "pdf",
            Self::Qr => "txt",
            Self::CompressPdf | Self::MergePdf | Self::SplitPdf | Self::OrganizePdf => "pdf",
            Self::Xlsx => "xlsx",
            Self::Docx => "docx",
            Self::Pptx => "pptx",
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Txt => "txt",
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Markdown => "md",
            Self::Html => "html",
            Self::Epub => "epub",
            Self::Extract => "folder",
            Self::Mp3 => "mp3",
            Self::M4a => "m4a",
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
            Self::Aiff => "aiff",
            Self::Wma => "wma",
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
            Self::Avi => "avi",
            Self::Wmv => "wmv",
            Self::Gif => "gif",
            Self::VideoTrim | Self::VideoCrop | Self::VideoSpeed | Self::VideoJoin => "mp4",
            Self::VideoFrames => "png",
            Self::VideoSplit | Self::VideoRedact => "mp4",
            Self::AudioNormalize | Self::AudioTrim | Self::AudioChannels | Self::AudioBleep => {
                "mp3"
            }
            Self::AudioVisualizer => "mp4",
        }
    }

    pub fn accepts(self, source: FileKind) -> bool {
        let raster_source = matches!(
            source,
            FileKind::Jpeg
                | FileKind::Png
                | FileKind::Webp
                | FileKind::Bmp
                | FileKind::Tiff
                | FileKind::Svg
        );
        let avif_source = source == FileKind::Avif;
        match self {
            Self::Jpeg | Self::Png => {
                ((raster_source || avif_source) && self.source_kind() != Some(source))
                    || source == FileKind::Pdf
            }
            Self::Webp | Self::Bmp | Self::Tiff | Self::Avif => {
                (raster_source || avif_source) && self.source_kind() != Some(source)
            }
            Self::Crop
            | Self::Collage
            | Self::Compress
            | Self::Edit
            | Self::Background
            | Self::Redact
            | Self::Annotate => raster_source,
            Self::StripMetadata => raster_source || source.is_audio() || source.is_video(),
            Self::Metadata => matches!(source, FileKind::Png | FileKind::Pdf),
            Self::Pdf => {
                raster_source
                    || avif_source
                    || matches!(
                        source,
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
                            | FileKind::Svg
                    )
            }
            Self::CompressPdf => source == FileKind::Pdf,
            Self::Qr => matches!(
                source,
                FileKind::Jpeg
                    | FileKind::Png
                    | FileKind::Webp
                    | FileKind::Bmp
                    | FileKind::Tiff
                    | FileKind::Pdf
            ),
            Self::MergePdf | Self::SplitPdf | Self::OrganizePdf => source == FileKind::Pdf,
            Self::Xlsx => matches!(
                source,
                FileKind::Csv | FileKind::Tsv | FileKind::Xls | FileKind::Ods | FileKind::Pdf
            ),
            Self::Docx | Self::Pptx => source == FileKind::Pdf,
            Self::Csv => matches!(
                source,
                FileKind::Tsv | FileKind::Xlsx | FileKind::Xls | FileKind::Ods
            ),
            Self::Tsv => matches!(
                source,
                FileKind::Csv | FileKind::Xlsx | FileKind::Xls | FileKind::Ods
            ),
            Self::Txt => matches!(
                source,
                FileKind::Pdf
                    | FileKind::Docx
                    | FileKind::Pptx
                    | FileKind::Srt
                    | FileKind::Vtt
                    | FileKind::Markdown
                    | FileKind::Html
                    | FileKind::Epub
            ),
            Self::Srt => source == FileKind::Vtt,
            Self::Vtt => source == FileKind::Srt,
            Self::Markdown => matches!(
                source,
                FileKind::Txt
                    | FileKind::Html
                    | FileKind::Docx
                    | FileKind::Pptx
                    | FileKind::Pdf
                    | FileKind::Epub
            ),
            Self::Html => matches!(
                source,
                FileKind::Txt
                    | FileKind::Markdown
                    | FileKind::Docx
                    | FileKind::Pptx
                    | FileKind::Pdf
                    | FileKind::Epub
            ),
            Self::Epub => matches!(
                source,
                FileKind::Txt
                    | FileKind::Markdown
                    | FileKind::Html
                    | FileKind::Pdf
                    | FileKind::Docx
                    | FileKind::Pptx
            ),
            Self::Extract => {
                matches!(source, FileKind::Zip | FileKind::Tar | FileKind::Gzip)
                    || (source == FileKind::Rar && crate::archive_tools::rar_available())
            }
            Self::VideoTrim
            | Self::VideoCrop
            | Self::VideoSpeed
            | Self::VideoFrames
            | Self::VideoSplit
            | Self::VideoRedact => source.is_video(),
            Self::VideoJoin => source.is_video(),
            Self::AudioNormalize
            | Self::AudioVisualizer
            | Self::AudioTrim
            | Self::AudioChannels
            | Self::AudioBleep => source.is_audio(),
            _ => crate::media_conversion::accepts(self, source, None),
        }
    }

    pub const fn source_kind(self) -> Option<FileKind> {
        match self {
            Self::Jpeg => Some(FileKind::Jpeg),
            Self::Png => Some(FileKind::Png),
            Self::Webp => Some(FileKind::Webp),
            Self::Bmp => Some(FileKind::Bmp),
            Self::Tiff => Some(FileKind::Tiff),
            Self::Avif => Some(FileKind::Avif),
            Self::Crop
            | Self::Collage
            | Self::Compress
            | Self::Edit
            | Self::Background
            | Self::Redact
            | Self::Annotate
            | Self::StripMetadata => None,
            Self::Pdf
            | Self::CompressPdf
            | Self::Qr
            | Self::MergePdf
            | Self::SplitPdf
            | Self::OrganizePdf => None,
            Self::Xlsx | Self::Docx | Self::Pptx | Self::Csv | Self::Tsv | Self::Txt => None,
            Self::Metadata => None,
            Self::Srt => Some(FileKind::Srt),
            Self::Vtt => Some(FileKind::Vtt),
            Self::Markdown => Some(FileKind::Markdown),
            Self::Html => Some(FileKind::Html),
            Self::Epub => Some(FileKind::Epub),
            Self::Extract => None,
            Self::Mp3 => Some(FileKind::Mp3),
            Self::M4a => Some(FileKind::M4a),
            Self::Wav => Some(FileKind::Wav),
            Self::Flac => Some(FileKind::Flac),
            Self::Ogg => Some(FileKind::Ogg),
            Self::Opus => Some(FileKind::Opus),
            Self::Aiff => Some(FileKind::Aiff),
            Self::Wma => Some(FileKind::Wma),
            Self::Mp4 => Some(FileKind::Mp4),
            Self::Mov => Some(FileKind::Mov),
            Self::Mkv => Some(FileKind::Mkv),
            Self::Webm => Some(FileKind::Webm),
            Self::Avi => Some(FileKind::Avi),
            Self::Wmv => Some(FileKind::Wmv),
            Self::Gif => Some(FileKind::Gif),
            Self::VideoTrim
            | Self::VideoCrop
            | Self::VideoSpeed
            | Self::VideoJoin
            | Self::VideoFrames
            | Self::VideoSplit
            | Self::VideoRedact
            | Self::AudioNormalize
            | Self::AudioVisualizer
            | Self::AudioTrim
            | Self::AudioChannels
            | Self::AudioBleep => None,
        }
    }

    pub const fn image_format(self) -> Option<image::ImageFormat> {
        match self {
            Self::Jpeg => Some(image::ImageFormat::Jpeg),
            Self::Png => Some(image::ImageFormat::Png),
            Self::Webp => Some(image::ImageFormat::WebP),
            Self::Bmp => Some(image::ImageFormat::Bmp),
            Self::Tiff => Some(image::ImageFormat::Tiff),
            Self::Avif => Some(image::ImageFormat::Avif),
            Self::Crop | Self::Collage => None,
            Self::Pdf | Self::CompressPdf => None,
            Self::Xlsx
            | Self::Csv
            | Self::Tsv
            | Self::Txt
            | Self::Srt
            | Self::Vtt
            | Self::Markdown
            | Self::Html
            | Self::Epub
            | Self::Extract => None,
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversionCapability {
    pub id: &'static str,
    pub target: ImageTarget,
    pub can_batch: bool,
}

pub struct CapabilityRegistry;

impl Default for CapabilityRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl CapabilityRegistry {
    pub const fn new() -> Self {
        Self
    }

    pub fn conversion_capabilities(&self, items: &[DetectedItem]) -> Vec<ConversionCapability> {
        if items.is_empty() || items.iter().any(|item| !item.readable) {
            return Vec::new();
        }

        [
            ImageTarget::Jpeg,
            ImageTarget::Png,
            ImageTarget::Webp,
            ImageTarget::Bmp,
            ImageTarget::Tiff,
            ImageTarget::Avif,
            ImageTarget::Crop,
            ImageTarget::Collage,
            ImageTarget::Compress,
            ImageTarget::Edit,
            ImageTarget::Background,
            ImageTarget::Redact,
            ImageTarget::Annotate,
            ImageTarget::StripMetadata,
            ImageTarget::Metadata,
            ImageTarget::Pdf,
            ImageTarget::CompressPdf,
            ImageTarget::Qr,
            ImageTarget::MergePdf,
            ImageTarget::SplitPdf,
            ImageTarget::OrganizePdf,
            ImageTarget::Xlsx,
            ImageTarget::Docx,
            ImageTarget::Pptx,
            ImageTarget::Csv,
            ImageTarget::Tsv,
            ImageTarget::Txt,
            ImageTarget::Srt,
            ImageTarget::Vtt,
            ImageTarget::Markdown,
            ImageTarget::Html,
            ImageTarget::Epub,
            ImageTarget::Extract,
            ImageTarget::Mp3,
            ImageTarget::M4a,
            ImageTarget::Wav,
            ImageTarget::Flac,
            ImageTarget::Ogg,
            ImageTarget::Opus,
            ImageTarget::Aiff,
            ImageTarget::Wma,
            ImageTarget::Mp4,
            ImageTarget::Mov,
            ImageTarget::Mkv,
            ImageTarget::Webm,
            ImageTarget::Avi,
            ImageTarget::Wmv,
            ImageTarget::Gif,
            ImageTarget::VideoTrim,
            ImageTarget::VideoCrop,
            ImageTarget::VideoSpeed,
            ImageTarget::VideoJoin,
            ImageTarget::VideoFrames,
            ImageTarget::VideoSplit,
            ImageTarget::VideoRedact,
            ImageTarget::AudioNormalize,
            ImageTarget::AudioVisualizer,
            ImageTarget::AudioTrim,
            ImageTarget::AudioChannels,
            ImageTarget::AudioBleep,
        ]
        .into_iter()
        .filter(|target| {
            let target = *target;
            if target == ImageTarget::Qr {
                return items.len() == 1
                    && items.iter().all(|item| {
                        matches!(
                            item.kind,
                            FileKind::Jpeg
                                | FileKind::Png
                                | FileKind::Webp
                                | FileKind::Bmp
                                | FileKind::Tiff
                                | FileKind::Pdf
                        )
                    });
            }
            if matches!(
                target,
                ImageTarget::Crop
                    | ImageTarget::Collage
                    | ImageTarget::Compress
                    | ImageTarget::Edit
                    | ImageTarget::Background
                    | ImageTarget::Redact
                    | ImageTarget::Annotate
            ) {
                let count_ok = !matches!(target, ImageTarget::Collage) || items.len() > 1;
                return count_ok
                    && items
                        .iter()
                        .all(|item| item.kind.is_image() && item.kind != FileKind::Avif);
            }
            if target == ImageTarget::StripMetadata {
                return items.iter().all(|item| {
                    item.kind.is_image() || item.kind.is_audio() || item.kind.is_video()
                });
            }
            if items.iter().any(|item| item.kind == FileKind::Heic) {
                return crate::media_conversion::heic_available()
                    && items.iter().all(|item| {
                        item.kind == FileKind::Heic
                            && matches!(
                                target,
                                ImageTarget::Jpeg
                                    | ImageTarget::Png
                                    | ImageTarget::Webp
                                    | ImageTarget::Bmp
                                    | ImageTarget::Tiff
                                    | ImageTarget::Avif
                            )
                    });
            }
            if items.iter().any(|item| item.kind == FileKind::Avif)
                && (!crate::media_conversion::avif_available()
                    || !matches!(
                        target,
                        ImageTarget::Jpeg
                            | ImageTarget::Png
                            | ImageTarget::Webp
                            | ImageTarget::Bmp
                            | ImageTarget::Tiff
                            | ImageTarget::Pdf
                    ))
            {
                return false;
            }
            if matches!(
                target,
                ImageTarget::MergePdf | ImageTarget::SplitPdf | ImageTarget::OrganizePdf
            ) {
                let count_ok = match target {
                    ImageTarget::MergePdf => items.len() > 1,
                    ImageTarget::SplitPdf => items.len() == 1,
                    ImageTarget::OrganizePdf => items.len() == 1,
                    _ => false,
                };
                return count_ok && items.iter().all(|item| item.kind == FileKind::Pdf);
            }
            if target == ImageTarget::VideoJoin && items.len() < 2 {
                return false;
            }
            if target == ImageTarget::VideoSplit && items.len() != 1 {
                return false;
            }
            items.iter().all(|item| match target {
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
                | ImageTarget::AudioBleep => {
                    crate::media_conversion::accepts(target, item.kind, item.has_audio)
                }
                _ => target.accepts(item.kind),
            })
        })
        .map(|target| ConversionCapability {
            id: match target {
                ImageTarget::Jpeg => "image.to_jpg",
                ImageTarget::Png => "image.to_png",
                ImageTarget::Webp => "image.to_webp",
                ImageTarget::Bmp => "image.to_bmp",
                ImageTarget::Tiff => "image.to_tiff",
                ImageTarget::Avif => "image.to_avif",
                ImageTarget::Crop => "image.crop_center",
                ImageTarget::Collage => "image.collage",
                ImageTarget::Compress => "image.compress",
                ImageTarget::Edit => "image.edit",
                ImageTarget::Background => "image.background",
                ImageTarget::Redact => "image.redact",
                ImageTarget::Annotate => "image.annotate",
                ImageTarget::StripMetadata => "image.strip_metadata",
                ImageTarget::Metadata => "image.metadata",
                ImageTarget::Pdf => "image.to_pdf",
                ImageTarget::CompressPdf => "pdf.compress",
                ImageTarget::Qr => "qr.read",
                ImageTarget::MergePdf => "pdf.merge",
                ImageTarget::SplitPdf => "pdf.split",
                ImageTarget::OrganizePdf => "pdf.organize",
                ImageTarget::Xlsx => "table.to_xlsx",
                ImageTarget::Docx => "pdf.to_docx",
                ImageTarget::Pptx => "pdf.to_pptx",
                ImageTarget::Csv => "table.to_csv",
                ImageTarget::Tsv => "table.to_tsv",
                ImageTarget::Txt => "document.to_txt",
                ImageTarget::Srt => "subtitle.to_srt",
                ImageTarget::Vtt => "subtitle.to_vtt",
                ImageTarget::Markdown => "document.to_markdown",
                ImageTarget::Html => "document.to_html",
                ImageTarget::Epub => "document.to_epub",
                ImageTarget::Extract => "archive.extract",
                ImageTarget::Mp3 => "audio.to_mp3",
                ImageTarget::M4a => "audio.to_m4a",
                ImageTarget::Wav => "audio.to_wav",
                ImageTarget::Flac => "audio.to_flac",
                ImageTarget::Ogg => "audio.to_ogg",
                ImageTarget::Opus => "audio.to_opus",
                ImageTarget::Aiff => "audio.to_aiff",
                ImageTarget::Wma => "audio.to_wma",
                ImageTarget::Mp4 => "video.to_mp4",
                ImageTarget::Mov => "video.to_mov",
                ImageTarget::Mkv => "video.to_mkv",
                ImageTarget::Webm => "video.to_webm",
                ImageTarget::Avi => "video.to_avi",
                ImageTarget::Wmv => "video.to_wmv",
                ImageTarget::Gif => "video.to_gif",
                ImageTarget::VideoTrim => "video.trim",
                ImageTarget::VideoCrop => "video.crop",
                ImageTarget::VideoSpeed => "video.speed",
                ImageTarget::VideoJoin => "video.join",
                ImageTarget::VideoFrames => "video.frames",
                ImageTarget::VideoSplit => "video.split",
                ImageTarget::VideoRedact => "video.redact",
                ImageTarget::AudioNormalize => "audio.normalize",
                ImageTarget::AudioVisualizer => "audio.visualizer",
                ImageTarget::AudioTrim => "audio.trim",
                ImageTarget::AudioChannels => "audio.channels",
                ImageTarget::AudioBleep => "audio.bleep",
            },
            target,
            can_batch: items.len() > 1,
        })
        .collect()
    }

    pub fn image_targets(&self, items: &[DetectedItem]) -> Vec<ImageTarget> {
        self.conversion_capabilities(items)
            .into_iter()
            .map(|capability| capability.target)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn item(kind: FileKind) -> DetectedItem {
        DetectedItem {
            path: PathBuf::from("fixture"),
            kind,
            readable: true,
            has_audio: None,
            media_info: None,
        }
    }

    #[test]
    fn single_image_excludes_same_format() {
        let registry = CapabilityRegistry::new();
        let targets = registry.image_targets(&[item(FileKind::Jpeg)]);
        assert_eq!(
            targets,
            vec![
                ImageTarget::Png,
                ImageTarget::Webp,
                ImageTarget::Bmp,
                ImageTarget::Tiff,
                ImageTarget::Avif,
                ImageTarget::Crop,
                ImageTarget::Compress,
                ImageTarget::Edit,
                ImageTarget::Background,
                ImageTarget::Redact,
                ImageTarget::Annotate,
                ImageTarget::StripMetadata,
                ImageTarget::Pdf,
                ImageTarget::Qr,
            ]
        );
    }

    #[test]
    fn mixed_images_use_intersection() {
        let registry = CapabilityRegistry::new();
        let targets = registry.image_targets(&[item(FileKind::Jpeg), item(FileKind::Png)]);
        assert_eq!(
            targets,
            vec![
                ImageTarget::Webp,
                ImageTarget::Bmp,
                ImageTarget::Tiff,
                ImageTarget::Avif,
                ImageTarget::Crop,
                ImageTarget::Collage,
                ImageTarget::Compress,
                ImageTarget::Edit,
                ImageTarget::Background,
                ImageTarget::Redact,
                ImageTarget::Annotate,
                ImageTarget::StripMetadata,
                ImageTarget::Pdf,
            ]
        );
    }

    #[test]
    fn png_alone_exposes_the_png_metadata_editor() {
        let registry = CapabilityRegistry::new();
        let targets = registry.image_targets(&[item(FileKind::Png)]);
        assert!(targets.contains(&ImageTarget::Metadata));
        assert!(!registry
            .image_targets(&[item(FileKind::Jpeg)])
            .contains(&ImageTarget::Metadata));
    }

    #[test]
    fn pdf_alone_exposes_the_pdf_metadata_editor() {
        let registry = CapabilityRegistry::new();
        assert!(registry
            .image_targets(&[item(FileKind::Pdf)])
            .contains(&ImageTarget::Metadata));
    }

    #[test]
    fn rar_unpack_is_exposed_only_with_a_local_provider() {
        let registry = CapabilityRegistry::new();
        let targets = registry.image_targets(&[item(FileKind::Rar)]);
        if crate::archive_tools::rar_available() {
            assert!(targets.contains(&ImageTarget::Extract));
        } else {
            assert!(!targets.contains(&ImageTarget::Extract));
        }
    }

    #[test]
    fn avif_routes_are_only_exposed_when_the_local_provider_is_available() {
        let registry = CapabilityRegistry::new();
        let targets = registry.image_targets(&[item(FileKind::Avif)]);
        if crate::media_conversion::avif_available() {
            assert!(targets.contains(&ImageTarget::Png));
            assert!(targets.contains(&ImageTarget::Jpeg));
            assert!(targets.contains(&ImageTarget::Pdf));
            assert!(!targets.contains(&ImageTarget::Crop));
        } else {
            assert!(targets.is_empty());
        }
    }

    #[test]
    fn svg_exposes_only_real_raster_and_pdf_outputs() {
        let registry = CapabilityRegistry::new();
        assert_eq!(
            registry.image_targets(&[item(FileKind::Svg)]),
            vec![
                ImageTarget::Jpeg,
                ImageTarget::Png,
                ImageTarget::Webp,
                ImageTarget::Bmp,
                ImageTarget::Tiff,
                ImageTarget::Avif,
                ImageTarget::Pdf,
            ]
        );
    }

    #[test]
    fn unsupported_types_do_not_get_fake_conversion_buttons() {
        let registry = CapabilityRegistry::new();
        assert_eq!(
            registry.image_targets(&[item(FileKind::Pdf)]),
            vec![
                ImageTarget::Jpeg,
                ImageTarget::Png,
                ImageTarget::Metadata,
                ImageTarget::CompressPdf,
                ImageTarget::Qr,
                ImageTarget::SplitPdf,
                ImageTarget::OrganizePdf,
                ImageTarget::Xlsx,
                ImageTarget::Docx,
                ImageTarget::Pptx,
                ImageTarget::Txt,
                ImageTarget::Markdown,
                ImageTarget::Html,
                ImageTarget::Epub,
            ]
        );
        let video_targets = registry.image_targets(&[item(FileKind::Mp4)]);
        if crate::media_conversion::ffmpeg_available() {
            assert!(video_targets.contains(&ImageTarget::Gif));
            assert!(video_targets.contains(&ImageTarget::VideoTrim));
            assert!(video_targets.contains(&ImageTarget::VideoCrop));
            assert!(video_targets.contains(&ImageTarget::VideoFrames));
            assert!(video_targets.contains(&ImageTarget::VideoSplit));
            assert!(video_targets.contains(&ImageTarget::VideoRedact));
            assert!(video_targets.contains(&ImageTarget::StripMetadata));
            assert!(!video_targets.contains(&ImageTarget::Mp3));
        } else {
            assert!(video_targets.is_empty());
        }
        let audio_targets = registry.image_targets(&[item(FileKind::Wav)]);
        if crate::media_conversion::ffmpeg_available() {
            assert!(audio_targets.contains(&ImageTarget::AudioNormalize));
            assert!(audio_targets.contains(&ImageTarget::AudioVisualizer));
            assert!(audio_targets.contains(&ImageTarget::AudioTrim));
            assert!(audio_targets.contains(&ImageTarget::AudioChannels));
            assert!(audio_targets.contains(&ImageTarget::StripMetadata));
        }
    }
}
