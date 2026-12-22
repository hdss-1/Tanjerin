use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

use calamine::{open_workbook_auto, Data, Reader};
use quick_xml::{events::Event, Reader as XmlReader};
use rust_xlsxwriter::Workbook;
use zip::ZipArchive;

use crate::{
    capabilities::ImageTarget,
    detection::{detect_path, FileKind},
};

pub fn convert_to_sibling(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
) -> Result<PathBuf, String> {
    let kind = detect_path(source)
        .map_err(|error| format!("could not inspect source: {error}"))?
        .kind;
    match target {
        ImageTarget::Xlsx | ImageTarget::Csv | ImageTarget::Tsv => {
            let rows = read_table(source, kind)?;
            write_table_safely(source, target, suffix, &rows)
        }
        ImageTarget::Docx | ImageTarget::Pptx if kind == FileKind::Pdf => {
            write_pdf_office_safely(source, target, suffix)
        }
        ImageTarget::Pdf => write_document_pdf_safely(source, kind, suffix),
        ImageTarget::Txt if kind == FileKind::Pdf => write_pdf_text_safely(source, suffix),
        ImageTarget::Txt if matches!(kind, FileKind::Docx | FileKind::Pptx) => {
            write_office_text_safely(source, kind, suffix)
        }
        ImageTarget::Txt
            if matches!(
                kind,
                FileKind::Txt | FileKind::Markdown | FileKind::Html | FileKind::Epub
            ) =>
        {
            write_document_text_safely(source, kind, suffix)
        }
        ImageTarget::Markdown => {
            write_document_safely(source, kind, suffix, DocumentOutput::Markdown)
        }
        ImageTarget::Html => write_document_safely(source, kind, suffix, DocumentOutput::Html),
        ImageTarget::Epub => write_document_safely(source, kind, suffix, DocumentOutput::Epub),
        _ => Err(format!(
            "route {} -> {} is not implemented",
            kind.label(),
            target.label()
        )),
    }
}

fn write_pdf_office_safely(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
) -> Result<PathBuf, String> {
    let text = read_document_text(source, FileKind::Pdf)?;
    reserve_and_write(source, target.extension(), suffix, |temp| match target {
        ImageTarget::Docx => write_docx(temp, &text),
        ImageTarget::Pptx => write_pptx(temp, &text),
        _ => Err("not an Office target".to_string()),
    })
}

/// Returns true only when a local LibreOffice-compatible headless converter
/// can be started. The path can be overridden for portable installations with
/// TANJERIN_SOFFICE; no network or installer lookup is performed.
pub fn layout_engine_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        office_command()
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    })
}

fn office_command() -> Command {
    if let Ok(executable) = std::env::var("TANJERIN_SOFFICE") {
        Command::new(executable)
    } else {
        Command::new("soffice")
    }
}

fn read_table(source: &Path, kind: FileKind) -> Result<Vec<Vec<String>>, String> {
    match kind {
        FileKind::Csv | FileKind::Tsv => read_delimited(source),
        FileKind::Xlsx | FileKind::Xls | FileKind::Ods => read_workbook(source),
        FileKind::Pdf => read_pdf_table(source),
        _ => Err(format!("{} is not a supported table input", kind.label())),
    }
}

fn read_pdf_table(source: &Path) -> Result<Vec<Vec<String>>, String> {
    let source_name = source.to_string_lossy();
    let text = pdf_extract::extract_text(source_name.as_ref())
        .map_err(|error| format!("could not extract PDF text: {error}"))?;
    let rows = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let tabbed = line
                .split('\t')
                .map(str::trim)
                .filter(|cell| !cell.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>();
            if tabbed.len() > 1 {
                return tabbed;
            }
            let spaced = line
                .split("  ")
                .map(str::trim)
                .filter(|cell| !cell.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>();
            if spaced.len() > 1 {
                spaced
            } else {
                vec![line.to_string()]
            }
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        return Err("PDF contains no extractable text rows".to_string());
    }
    Ok(rows)
}

fn read_delimited(source: &Path) -> Result<Vec<Vec<String>>, String> {
    let bytes = fs::read(source).map_err(|error| format!("could not read table: {error}"))?;
    let text = decode_text(&bytes)?;
    let delimiter = choose_delimiter(source, &text);
    Ok(parse_delimited(&text, delimiter))
}

fn choose_delimiter(source: &Path, text: &str) -> char {
    if source
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("tsv"))
    {
        return '\t';
    }
    let first = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();
    if first.matches('\t').count() > first.matches(',').count() {
        '\t'
    } else {
        ','
    }
}

fn parse_delimited(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            value if value == delimiter && !quoted => {
                row.push(std::mem::take(&mut cell));
            }
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                if row.iter().any(|value| !value.is_empty()) {
                    rows.push(std::mem::take(&mut row));
                }
            }
            '\r' if !quoted => {}
            value => cell.push(value),
        }
    }
    row.push(cell);
    if row.iter().any(|value| !value.is_empty()) {
        rows.push(row);
    }
    rows
}

fn read_workbook(source: &Path) -> Result<Vec<Vec<String>>, String> {
    let mut workbook =
        open_workbook_auto(source).map_err(|error| format!("could not open workbook: {error}"))?;
    let range = workbook
        .worksheet_range_at(0)
        .ok_or_else(|| "workbook has no worksheets".to_string())?
        .map_err(|error| format!("could not read first worksheet: {error}"))?;
    Ok(range
        .rows()
        .map(|row| row.iter().map(cell_text).collect())
        .collect())
}

fn cell_text(value: &Data) -> String {
    match value {
        Data::Empty => String::new(),
        _ => value.to_string(),
    }
}

fn write_table_safely(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
    rows: &[Vec<String>],
) -> Result<PathBuf, String> {
    reserve_and_write(source, target.extension(), suffix, |temp| match target {
        ImageTarget::Xlsx => write_xlsx(temp, rows),
        ImageTarget::Csv => write_delimited(temp, rows, ','),
        ImageTarget::Tsv => write_delimited(temp, rows, '\t'),
        _ => Err("not a table target".to_string()),
    })
}

fn write_xlsx(path: &Path, rows: &[Vec<String>]) -> Result<(), String> {
    let mut workbook = Workbook::new();
    let worksheet = workbook.add_worksheet();
    for (row_index, row) in rows.iter().enumerate() {
        for (column_index, value) in row.iter().enumerate() {
            worksheet
                .write_string(row_index as u32, column_index as u16, value)
                .map_err(|error| format!("could not write XLSX cell: {error}"))?;
        }
    }
    workbook
        .save(path)
        .map_err(|error| format!("could not save XLSX: {error}"))
}

fn write_delimited(path: &Path, rows: &[Vec<String>], delimiter: char) -> Result<(), String> {
    let mut file =
        fs::File::create(path).map_err(|error| format!("could not create table: {error}"))?;
    for row in rows {
        for (index, value) in row.iter().enumerate() {
            if index > 0 {
                write!(file, "{delimiter}").map_err(io_error)?;
            }
            let needs_quotes = value.contains(delimiter)
                || value.contains('"')
                || value.contains('\n')
                || value.contains('\r');
            if needs_quotes {
                write!(file, "\"{}\"", value.replace('"', "\"\"")).map_err(io_error)?;
            } else {
                write!(file, "{value}").map_err(io_error)?;
            }
        }
        file.write_all(b"\r\n").map_err(io_error)?;
    }
    Ok(())
}

fn write_pdf_text_safely(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let source_name = source.to_string_lossy();
    let text = pdf_extract::extract_text(source_name.as_ref())
        .map_err(|error| format!("could not extract PDF text: {error}"))?;
    reserve_and_write(source, "txt", suffix, |temp| {
        fs::write(temp, text.as_bytes()).map_err(|error| format!("could not write TXT: {error}"))
    })
}

fn write_office_text_safely(
    source: &Path,
    kind: FileKind,
    suffix: &str,
) -> Result<PathBuf, String> {
    let text = extract_office_text(source, kind)?;
    reserve_and_write(source, "txt", suffix, |temp| {
        fs::write(temp, text.as_bytes()).map_err(|error| format!("could not write TXT: {error}"))
    })
}

fn write_document_text_safely(
    source: &Path,
    kind: FileKind,
    suffix: &str,
) -> Result<PathBuf, String> {
    let text = read_document_text(source, kind)?;
    reserve_and_write(source, "txt", suffix, |temp| {
        fs::write(temp, text.as_bytes()).map_err(|error| format!("could not write TXT: {error}"))
    })
}

#[derive(Clone, Copy)]
enum DocumentOutput {
    Markdown,
    Html,
    Epub,
}

fn write_document_safely(
    source: &Path,
    kind: FileKind,
    suffix: &str,
    output: DocumentOutput,
) -> Result<PathBuf, String> {
    let text = read_document_text(source, kind)?;
    reserve_and_write(
        source,
        output_extension(output),
        suffix,
        |temp| match output {
            DocumentOutput::Markdown => fs::write(temp, text.as_bytes())
                .map_err(|error| format!("could not write Markdown: {error}")),
            DocumentOutput::Html => {
                let html = text_to_html(&text);
                fs::write(temp, html.as_bytes())
                    .map_err(|error| format!("could not write HTML: {error}"))
            }
            DocumentOutput::Epub => write_epub(temp, &text),
        },
    )
}

fn output_extension(output: DocumentOutput) -> &'static str {
    match output {
        DocumentOutput::Markdown => "md",
        DocumentOutput::Html => "html",
        DocumentOutput::Epub => "epub",
    }
}

fn read_document_text(source: &Path, kind: FileKind) -> Result<String, String> {
    match kind {
        FileKind::Csv | FileKind::Tsv | FileKind::Xlsx | FileKind::Xls | FileKind::Ods => {
            let rows = read_table(source, kind)?;
            Ok(rows
                .into_iter()
                .map(|row| row.join(" | "))
                .collect::<Vec<_>>()
                .join("\n")
                + "\n")
        }
        FileKind::Pdf => {
            let source_name = source.to_string_lossy();
            pdf_extract::extract_text(source_name.as_ref())
                .map_err(|error| format!("could not extract PDF text: {error}"))
        }
        FileKind::Docx | FileKind::Pptx => extract_office_text(source, kind),
        FileKind::Html => {
            let bytes =
                fs::read(source).map_err(|error| format!("could not read HTML: {error}"))?;
            Ok(strip_html(&decode_text(&bytes)?))
        }
        FileKind::Epub => extract_epub_text(source),
        FileKind::Txt | FileKind::Markdown | FileKind::Srt | FileKind::Vtt => {
            let bytes =
                fs::read(source).map_err(|error| format!("could not read document: {error}"))?;
            decode_text(&bytes)
        }
        _ => Err(format!(
            "{} is not a supported document input",
            kind.label()
        )),
    }
}

fn write_document_pdf_safely(
    source: &Path,
    kind: FileKind,
    suffix: &str,
) -> Result<PathBuf, String> {
    if layout_engine_available()
        && matches!(
            kind,
            FileKind::Docx | FileKind::Pptx | FileKind::Xlsx | FileKind::Xls | FileKind::Ods
        )
    {
        return write_layout_pdf_safely(source, suffix);
    }
    let text = read_document_text(source, kind)?;
    reserve_and_write(source, "pdf", suffix, |temp| write_text_pdf(temp, &text))
}

fn write_layout_pdf_safely(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let source_stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("document");
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    let temporary_directory =
        std::env::temp_dir().join(format!("tanjerin-office-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&temporary_directory)
        .map_err(|error| format!("could not create Office conversion directory: {error}"))?;
    let result = reserve_and_write(source, "pdf", suffix, |temp| {
        let output = temporary_directory.join(format!("{source_stem}.pdf"));
        let command = office_command()
            .args(["--headless", "--convert-to", "pdf", "--outdir"])
            .arg(&temporary_directory)
            .arg(source)
            .output()
            .map_err(|error| format!("could not start LibreOffice: {error}"))?;
        if !command.status.success() || !output.is_file() {
            let stderr = String::from_utf8_lossy(&command.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&command.stdout).trim().to_string();
            return Err(if !stderr.is_empty() {
                format!("LibreOffice conversion failed: {stderr}")
            } else if !stdout.is_empty() {
                format!("LibreOffice conversion failed: {stdout}")
            } else {
                format!(
                    "LibreOffice conversion failed with status {}",
                    command.status
                )
            });
        }
        fs::copy(&output, temp)
            .map_err(|error| format!("could not stage Office PDF output: {error}"))?;
        Ok(())
    });
    let _ = fs::remove_dir_all(&temporary_directory);
    result
}

fn write_text_pdf(path: &Path, text: &str) -> Result<(), String> {
    let mut pages = Vec::new();
    let mut page = Vec::new();
    for line in text.lines() {
        let wrapped = if line.chars().count() > 92 {
            line.chars()
                .collect::<Vec<_>>()
                .chunks(92)
                .map(|chunk| chunk.iter().collect::<String>())
                .collect::<Vec<_>>()
        } else {
            vec![line.to_string()]
        };
        for line in wrapped {
            page.push(line);
            if page.len() == 48 {
                pages.push(std::mem::take(&mut page));
            }
        }
    }
    if !page.is_empty() || pages.is_empty() {
        pages.push(page);
    }

    let page_count = pages.len();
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
    let font_object = 3 + page_count * 2;
    for (index, _lines) in pages.iter().enumerate() {
        let content_object = 3 + page_count + index;
        let page_object = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 {font_object} 0 R >> >> /Contents {content_object} 0 R >>"
        );
        push_object(&mut pdf, &mut offsets, page_object.as_bytes());
    }
    for lines in &pages {
        let mut content = String::from("BT\n/F1 10 Tf\n50 790 Td\n");
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                content.push_str("0 -14 Td\n");
            }
            content.push('(');
            for character in line.chars() {
                if character.is_ascii() {
                    if matches!(character, '\\' | '(' | ')') {
                        content.push('\\');
                    }
                    content.push(character);
                } else {
                    content.push('?');
                }
            }
            content.push_str(") Tj\n");
        }
        content.push_str("ET\n");
        let header = format!("<< /Length {} >>\nstream\n", content.len());
        push_stream_object(
            &mut pdf,
            &mut offsets,
            header.as_bytes(),
            content.as_bytes(),
        );
    }
    push_object(
        &mut pdf,
        &mut offsets,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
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

fn strip_html(text: &str) -> String {
    let mut output = String::new();
    let mut in_tag = false;
    for character in text.chars() {
        match character {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                output.push(' ');
            }
            value if !in_tag => output.push(value),
            _ => {}
        }
    }
    html_unescape(output.trim()).trim().to_string() + "\n"
}

fn html_unescape(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn text_to_html(text: &str) -> String {
    let paragraphs = text
        .lines()
        .map(|line| format!("<p>{}</p>", html_escape(line)))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Tanjerin document</title></head><body>\n{paragraphs}\n</body></html>\n"
    )
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn write_docx(path: &Path, text: &str) -> Result<(), String> {
    let file = fs::File::create(path).map_err(|error| format!("could not create DOCX: {error}"))?;
    let mut archive = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut document = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#,
    );
    for line in text.lines() {
        document.push_str("<w:p><w:r><w:t xml:space=\"preserve\">");
        document.push_str(&xml_escape(line));
        document.push_str("</w:t></w:r></w:p>");
    }
    document.push_str(
        r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr></w:body></w:document>"#,
    );
    let entries = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        (
            "word/_rels/document.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#,
        ),
        (
            "word/styles.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults/></w:styles>"#,
        ),
    ];
    for (name, body) in entries {
        archive
            .start_file(name, options)
            .map_err(|error| format!("could not start DOCX entry: {error}"))?;
        archive
            .write_all(body.as_bytes())
            .map_err(|error| format!("could not write DOCX entry: {error}"))?;
    }
    archive
        .start_file("word/document.xml", options)
        .map_err(|error| format!("could not start DOCX document: {error}"))?;
    archive
        .write_all(document.as_bytes())
        .map_err(|error| format!("could not write DOCX document: {error}"))?;
    archive
        .finish()
        .map_err(|error| format!("could not finalize DOCX: {error}"))?;
    Ok(())
}

fn write_pptx(path: &Path, text: &str) -> Result<(), String> {
    let file = fs::File::create(path).map_err(|error| format!("could not create PPTX: {error}"))?;
    let mut archive = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let slide_text = text
        .lines()
        .map(|line| {
            format!(
                "<a:p><a:r><a:rPr lang=\"en-US\"/><a:t>{}</a:t></a:r><a:endParaRPr lang=\"en-US\"/></a:p>",
                xml_escape(line)
            )
        })
        .collect::<String>();
    let slide = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Text"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{slide_text}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#
    );
    let entries = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/><Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#,
        ),
        (
            "ppt/presentation.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:presentation xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#,
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="slideMasters/slideMaster1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/></Relationships>"#,
        ),
        (
            "ppt/slideMasters/slideMaster1.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sldMaster xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="1" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>"#,
        ),
        (
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="../theme/theme1.xml"/></Relationships>"#,
        ),
        (
            "ppt/slideLayouts/slideLayout1.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sldLayout xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" type="blank"><p:cSld name="Blank"><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#,
        ),
        (
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>"#,
        ),
        (
            "ppt/theme/theme1.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Tanjerin"><a:themeElements><a:clrScheme name="Tanjerin"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F1F1F"/></a:dk2><a:lt2><a:srgbClr val="F7F7F7"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Tanjerin"><a:majorFont><a:latin typeface="Aptos Display"/></a:majorFont><a:minorFont><a:latin typeface="Aptos"/></a:minorFont></a:fontScheme><a:fmtScheme name="Tanjerin"><a:fillStyleLst/><a:lnStyleLst/><a:effectStyleLst/><a:bgFillStyleLst/></a:fmtScheme></a:themeElements></a:theme>"#,
        ),
        (
            "ppt/slides/_rels/slide1.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#,
        ),
    ];
    for (name, body) in entries {
        archive
            .start_file(name, options)
            .map_err(|error| format!("could not start PPTX entry: {error}"))?;
        archive
            .write_all(body.as_bytes())
            .map_err(|error| format!("could not write PPTX entry: {error}"))?;
    }
    archive
        .start_file("ppt/slides/slide1.xml", options)
        .map_err(|error| format!("could not start PPTX slide: {error}"))?;
    archive
        .write_all(slide.as_bytes())
        .map_err(|error| format!("could not write PPTX slide: {error}"))?;
    archive
        .finish()
        .map_err(|error| format!("could not finalize PPTX: {error}"))?;
    Ok(())
}

fn extract_epub_text(source: &Path) -> Result<String, String> {
    let file = fs::File::open(source).map_err(|error| format!("could not open EPUB: {error}"))?;
    let mut archive =
        ZipArchive::new(file).map_err(|error| format!("invalid EPUB archive: {error}"))?;
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|error| format!("could not inspect EPUB: {error}"))?;
        let name = entry
            .name()
            .map_err(|error| format!("could not read EPUB entry name: {error}"))?
            .to_string();
        if (name.ends_with(".xhtml") || name.ends_with(".html")) && !name.contains("toc") {
            names.push(name);
        }
    }
    names.sort();
    let mut output = String::new();
    for name in names {
        let mut entry = archive
            .by_name(&name)
            .map_err(|error| format!("could not read EPUB entry {name}: {error}"))?;
        let mut html = String::new();
        entry
            .read_to_string(&mut html)
            .map_err(|error| format!("could not decode EPUB entry {name}: {error}"))?;
        output.push_str(strip_html(&html).trim());
        output.push_str("\n\n");
    }
    if output.trim().is_empty() {
        return Err("EPUB contains no readable chapters".to_string());
    }
    Ok(output.trim().to_string() + "\n")
}

fn write_epub(path: &Path, text: &str) -> Result<(), String> {
    let file = fs::File::create(path).map_err(|error| format!("could not create EPUB: {error}"))?;
    let mut archive = zip::ZipWriter::new(file);
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    archive
        .start_file("mimetype", stored)
        .map_err(|error| format!("could not start EPUB mimetype: {error}"))?;
    archive
        .write_all(b"application/epub+zip")
        .map_err(|error| format!("could not write EPUB mimetype: {error}"))?;
    archive
        .start_file("META-INF/container.xml", deflated)
        .map_err(|error| format!("could not start EPUB container: {error}"))?;
    archive
        .write_all(
            br#"<?xml version="1.0" encoding="UTF-8"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        )
        .map_err(|error| format!("could not write EPUB container: {error}"))?;
    archive
        .start_file("OEBPS/content.xhtml", deflated)
        .map_err(|error| format!("could not start EPUB chapter: {error}"))?;
    archive
        .write_all(text_to_html(text).as_bytes())
        .map_err(|error| format!("could not write EPUB chapter: {error}"))?;
    archive
        .start_file("OEBPS/content.opf", deflated)
        .map_err(|error| format!("could not start EPUB package: {error}"))?;
    archive
        .write_all(
            br#"<?xml version="1.0" encoding="UTF-8"?><package version="3.0" xmlns="http://www.idpf.org/2007/opf" unique-identifier="book-id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="book-id">tanjerin-local-document</dc:identifier><dc:title>Tanjerin document</dc:title><dc:language>en</dc:language></metadata><manifest><item id="chapter" href="content.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="chapter"/></spine></package>"#,
        )
        .map_err(|error| format!("could not write EPUB package: {error}"))?;
    archive
        .finish()
        .map_err(|error| format!("could not finalize EPUB: {error}"))?;
    Ok(())
}

fn extract_office_text(source: &Path, kind: FileKind) -> Result<String, String> {
    let file =
        fs::File::open(source).map_err(|error| format!("could not open Office file: {error}"))?;
    let mut archive =
        ZipArchive::new(file).map_err(|error| format!("invalid Office ZIP: {error}"))?;
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|error| format!("could not inspect Office ZIP: {error}"))?;
        let name = entry
            .name()
            .map_err(|error| format!("could not read Office ZIP entry name: {error}"))?
            .to_string();
        let accepted = match kind {
            FileKind::Docx => name == "word/document.xml",
            FileKind::Pptx => name.starts_with("ppt/slides/slide") && name.ends_with(".xml"),
            _ => false,
        };
        if accepted {
            names.push(name);
        }
    }
    names.sort();
    if names.is_empty() {
        return Err("Office document contains no readable text parts".to_string());
    }

    let mut output = String::new();
    for name in names {
        let mut entry = archive
            .by_name(&name)
            .map_err(|error| format!("could not read {name}: {error}"))?;
        let mut xml = String::new();
        entry
            .read_to_string(&mut xml)
            .map_err(|error| format!("could not decode {name}: {error}"))?;
        let part = xml_text(&xml)?;
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(part.trim());
        output.push('\n');
    }
    Ok(output.trim_end().to_string() + "\n")
}

fn xml_text(xml: &str) -> Result<String, String> {
    let mut reader = XmlReader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut output = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(Event::Text(text)) => {
                let value = text.as_ref();
                if !output.is_empty() && !output.ends_with(' ') && !output.ends_with('\n') {
                    output.push(' ');
                }
                output.push_str(value);
            }
            Ok(Event::CData(text)) => {
                if !output.is_empty() && !output.ends_with(' ') && !output.ends_with('\n') {
                    output.push(' ');
                }
                output.push_str(text.as_ref());
            }
            Ok(Event::Start(start)) if start.local_name().as_ref() == "p" => {
                if !output.is_empty() && !output.ends_with('\n') {
                    output.push('\n');
                }
            }
            Ok(Event::End(end)) if end.local_name().as_ref() == "p" => {
                if !output.ends_with('\n') {
                    output.push('\n');
                }
            }
            Ok(_) => {}
            Err(error) => return Err(format!("invalid Office XML: {error}")),
        }
    }
    Ok(output)
}

fn reserve_and_write<F>(
    source: &Path,
    extension: &str,
    suffix: &str,
    writer: F,
) -> Result<PathBuf, String>
where
    F: Fn(&Path) -> Result<(), String>,
{
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    for number in 1..=1000 {
        let output = sibling_path(source, extension, suffix, number);
        if output.exists() {
            continue;
        }
        let temp = output.with_file_name(format!(
            ".tanjerin-{}-{stamp}-{number}.{}tmp",
            std::process::id(),
            extension
        ));
        fs::File::create_new(&temp)
            .map_err(|error| format!("could not reserve temporary output: {error}"))?;
        if let Err(error) = writer(&temp) {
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

fn sibling_path(source: &Path, extension: &str, suffix: &str, number: u32) -> PathBuf {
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
        .map_err(|error| format!("unsupported table encoding: {error}"))
}

fn io_error(error: std::io::Error) -> String {
    format!("could not write table: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_conversion;
    use std::io::Cursor;
    use zip::write::SimpleFileOptions;

    #[test]
    fn parses_quoted_csv() {
        let rows = parse_delimited("name,value\n\"A,B\",2\n", ',');
        assert_eq!(rows, vec![vec!["name", "value"], vec!["A,B", "2"]]);
    }

    #[test]
    fn converts_text_to_html_and_epub_without_overwriting_source() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-document-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("notes.txt");
        fs::write(&source, "Hello <Tanjerin>\nSecond line\n").unwrap();

        let html = convert_to_sibling(&source, ImageTarget::Html, "converted").unwrap();
        let html_text = fs::read_to_string(&html).unwrap();
        assert!(html_text.contains("Hello &lt;Tanjerin&gt;"));

        let epub = convert_to_sibling(&source, ImageTarget::Epub, "book").unwrap();
        let file = fs::File::open(&epub).unwrap();
        let mut archive = ZipArchive::new(file).unwrap();
        assert!(archive.by_name("mimetype").is_ok());
        assert!(archive.by_name("OEBPS/content.xhtml").is_ok());
        assert!(source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn converts_csv_to_xlsx_and_back_without_overwriting_source() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-table-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("table.csv");
        fs::write(&source, "name,value\nA,1\nB,2\n").unwrap();

        let xlsx = convert_to_sibling(&source, ImageTarget::Xlsx, "converted").unwrap();
        let roundtrip = convert_to_sibling(&xlsx, ImageTarget::Csv, "roundtrip").unwrap();
        assert_eq!(
            fs::read_to_string(roundtrip).unwrap(),
            "name,value\r\nA,1\r\nB,2\r\n"
        );
        assert!(source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exports_table_to_real_pdf_without_overwriting_source() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-table-pdf-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("table.csv");
        fs::write(&source, "name,value\nA,1\nB,2\n").unwrap();

        let output = convert_to_sibling(&source, ImageTarget::Pdf, "converted").unwrap();
        assert!(fs::read(&output).unwrap().starts_with(b"%PDF-1.4"));
        assert!(source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn converts_generated_pdf_to_txt_route() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-pdf-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let image = root.join("source.png");
        image::DynamicImage::new_rgb8(2, 2)
            .save_with_format(&image, image::ImageFormat::Png)
            .unwrap();
        let pdf =
            image_conversion::convert_to_sibling(&image, ImageTarget::Pdf, "converted").unwrap();
        let text = convert_to_sibling(&pdf, ImageTarget::Txt, "text").unwrap();
        assert!(text.exists());
        assert!(image.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn converts_generated_text_pdf_to_xlsx_without_overwriting_source() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-pdf-xlsx-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("table.pdf");
        write_text_pdf(&source, "name  value\nA     1\nB     2\n").unwrap();
        let output = convert_to_sibling(&source, ImageTarget::Xlsx, "converted").unwrap();
        assert!(output.is_file());
        let rows = read_workbook(&output).unwrap();
        assert_eq!(rows[0], vec!["name", "value"]);
        assert!(source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn converts_generated_text_pdf_to_docx_and_pptx_packages() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-pdf-office-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("document.pdf");
        write_text_pdf(&source, "Hello Tanjerin\nSecond line\n").unwrap();

        let docx = convert_to_sibling(&source, ImageTarget::Docx, "converted").unwrap();
        let mut docx_archive = ZipArchive::new(fs::File::open(&docx).unwrap()).unwrap();
        let mut document_xml = String::new();
        docx_archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document_xml)
            .unwrap();
        assert!(document_xml.contains("Hello Tanjerin"));

        let pptx = convert_to_sibling(&source, ImageTarget::Pptx, "converted").unwrap();
        let mut pptx_archive = ZipArchive::new(fs::File::open(&pptx).unwrap()).unwrap();
        let mut slide_xml = String::new();
        pptx_archive
            .by_name("ppt/slides/slide1.xml")
            .unwrap()
            .read_to_string(&mut slide_xml)
            .unwrap();
        assert!(slide_xml.contains("Hello Tanjerin"));
        assert!(source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn extracts_docx_text_to_txt_without_overwriting_source() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-docx-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("document.docx");
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        archive
            .start_file("word/document.xml", SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(
                br#"<w:document xmlns:w="urn"><w:body><w:p><w:r><w:t>Hello Tanjerin</w:t></w:r></w:p></w:body></w:document>"#,
            )
            .unwrap();
        let bytes = archive.finish().unwrap().into_inner();
        fs::write(&source, bytes).unwrap();

        let output = convert_to_sibling(&source, ImageTarget::Txt, "converted").unwrap();
        assert_eq!(fs::read_to_string(output).unwrap(), "Hello Tanjerin\n");
        assert!(source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn extracts_pptx_slide_text_in_slide_order() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-pptx-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("deck.pptx");
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        archive
            .start_file("ppt/slides/slide2.xml", SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(br#"<p:sld xmlns:a="urn"><a:t>Second slide</a:t></p:sld>"#)
            .unwrap();
        archive
            .start_file("ppt/slides/slide1.xml", SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(br#"<p:sld xmlns:a="urn"><a:t>First slide</a:t></p:sld>"#)
            .unwrap();
        let bytes = archive.finish().unwrap().into_inner();
        fs::write(&source, bytes).unwrap();

        let output = convert_to_sibling(&source, ImageTarget::Txt, "converted").unwrap();
        assert_eq!(
            fs::read_to_string(output).unwrap(),
            "First slide\nSecond slide\n"
        );
        assert!(source.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
