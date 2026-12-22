use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    capabilities::ImageTarget,
    detection::{detect_path, FileKind},
};

pub fn convert_to_sibling(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
) -> Result<PathBuf, String> {
    let detected =
        detect_path(source).map_err(|error| format!("could not inspect subtitle: {error}"))?;
    if !matches!(detected.kind, FileKind::Srt | FileKind::Vtt) {
        return Err("subtitle conversion requires a valid SRT or VTT file".to_string());
    }
    if !matches!(
        target,
        ImageTarget::Srt | ImageTarget::Vtt | ImageTarget::Txt
    ) {
        return Err("unsupported subtitle output".to_string());
    }

    let bytes = fs::read(source).map_err(|error| format!("could not read subtitle: {error}"))?;
    let text = decode_text(&bytes)?;
    let output_text = match target {
        ImageTarget::Srt => to_srt(&text),
        ImageTarget::Vtt => to_vtt(&text),
        ImageTarget::Txt => to_plain_text(&text),
        _ => unreachable!(),
    };
    write_safely(source, target.extension(), suffix, output_text.as_bytes())
}

fn to_srt(text: &str) -> String {
    let mut output = Vec::new();
    for line in normalized_lines(text).lines() {
        if line.trim().eq_ignore_ascii_case("webvtt") || line.starts_with("NOTE") {
            continue;
        }
        output.push(convert_timestamp(line, '.', ','));
    }
    ensure_trailing_newline(output.join("\n"))
}

fn to_vtt(text: &str) -> String {
    let mut output = vec!["WEBVTT".to_string(), String::new()];
    for line in normalized_lines(text).lines() {
        if line.trim().eq_ignore_ascii_case("webvtt") {
            continue;
        }
        output.push(convert_timestamp(line, ',', '.'));
    }
    ensure_trailing_newline(output.join("\n"))
}

fn to_plain_text(text: &str) -> String {
    let mut output = Vec::new();
    for line in normalized_lines(text).lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("webvtt")
            || trimmed.starts_with("NOTE")
            || trimmed.chars().all(|character| character.is_ascii_digit())
            || trimmed.contains(" --> ")
        {
            if trimmed.is_empty()
                && output
                    .last()
                    .is_some_and(|value: &String| !value.is_empty())
            {
                output.push(String::new());
            }
            continue;
        }
        output.push(trimmed.to_string());
    }
    while output.last().is_some_and(String::is_empty) {
        output.pop();
    }
    ensure_trailing_newline(output.join("\n"))
}

fn convert_timestamp(line: &str, from: char, to: char) -> String {
    if !line.contains(" --> ") {
        return line.to_string();
    }
    line.replace(from, &to.to_string())
}

fn normalized_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn decode_text(bytes: &[u8]) -> Result<String, String> {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units = bytes[2..]
            .chunks(2)
            .filter(|pair| pair.len() == 2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>();
        return Ok(String::from_utf16_lossy(&units));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units = bytes[2..]
            .chunks(2)
            .filter(|pair| pair.len() == 2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>();
        return Ok(String::from_utf16_lossy(&units));
    }
    String::from_utf8(bytes.to_vec())
        .map_err(|error| format!("unsupported subtitle encoding: {error}"))
}

fn ensure_trailing_newline(mut text: String) -> String {
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

fn write_safely(
    source: &Path,
    extension: &str,
    suffix: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    let stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("file");
    let parent = source.parent().unwrap_or_else(|| Path::new("."));

    for number in 1..=1000 {
        let number_suffix = if number == 1 {
            String::new()
        } else {
            format!("-{number}")
        };
        let output = parent.join(format!("{stem}-{suffix}{number_suffix}.{extension}"));
        if output.exists() {
            continue;
        }
        let temp = parent.join(format!(
            ".tanjerin-{}-{stamp}-{number}.{extension}.tmp",
            std::process::id()
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|error| format!("could not create temporary subtitle output: {error}"))?;
        if let Err(error) = file.write_all(bytes).and_then(|_| file.flush()) {
            let _ = fs::remove_file(&temp);
            return Err(format!("could not write subtitle: {error}"));
        }
        match fs::rename(&temp, &output) {
            Ok(()) => return Ok(output),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&temp);
            }
            Err(error) => {
                let _ = fs::remove_file(&temp);
                return Err(format!("could not finalize subtitle output: {error}"));
            }
        }
    }
    Err("could not find a free subtitle output filename".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn converts_srt_to_vtt_and_plain_text() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-subtitle-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("captions.srt");
        fs::write(
            &source,
            "1\n00:00:01,000 --> 00:00:02,500\nHello\n\n2\n00:00:03,000 --> 00:00:04,000\nWorld\n",
        )
        .unwrap();

        let vtt = convert_to_sibling(&source, ImageTarget::Vtt, "converted").unwrap();
        let vtt_text = fs::read_to_string(&vtt).unwrap();
        assert!(vtt_text.starts_with("WEBVTT\n"));
        assert!(vtt_text.contains("00:00:01.000 --> 00:00:02.500"));

        let txt = convert_to_sibling(&source, ImageTarget::Txt, "text").unwrap();
        assert_eq!(fs::read_to_string(txt).unwrap(), "Hello\n\nWorld\n");
        assert!(source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn converts_vtt_to_srt() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-vtt-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("captions.vtt");
        fs::write(&source, "WEBVTT\n\n00:00:01.000 --> 00:00:02.500\nHello\n").unwrap();
        let srt = convert_to_sibling(&source, ImageTarget::Srt, "converted").unwrap();
        let srt_text = fs::read_to_string(srt).unwrap();
        assert!(srt_text.contains("00:00:01,000 --> 00:00:02,500"));
        assert!(source.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
