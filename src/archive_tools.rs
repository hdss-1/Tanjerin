use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

use std::os::windows::fs::MetadataExt;

use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use tar::{Archive, Builder, Header};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

use crate::{
    capabilities::ImageTarget,
    detection::{detect_path, FileKind},
};

const MAX_ENTRIES: usize = 100_000;
const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// RAR remains provider-gated because the Rust archive stack in this MVP does
/// not include a native RAR decoder. WinRAR's local UnRAR executable is used
/// only when it is already installed (or explicitly supplied by the user).
pub fn rar_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        unrar_command()
            .args(["-?", "-inul"])
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    })
}

pub fn pack_zip(sources: &[PathBuf], suffix: &str) -> Result<PathBuf, String> {
    let output = reserve_archive_output(sources, "zip", suffix)?;
    let file =
        File::create(&output.temp).map_err(|error| format!("could not create ZIP: {error}"))?;
    let mut archive = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut total = 0;
    let mut entries = 0;
    for source in sources {
        let name = archive_root_name(source)?;
        if let Err(error) = append_zip(
            &mut archive,
            source,
            &name,
            options,
            &mut entries,
            &mut total,
        ) {
            let _ = fs::remove_file(&output.temp);
            return Err(error);
        }
    }
    if let Err(error) = archive.finish() {
        let _ = fs::remove_file(&output.temp);
        return Err(format!("could not finish ZIP: {error}"));
    }
    finalize_archive(output)
}

pub fn pack_tar(sources: &[PathBuf], suffix: &str) -> Result<PathBuf, String> {
    let output = reserve_archive_output(sources, "tar", suffix)?;
    let file =
        File::create(&output.temp).map_err(|error| format!("could not create TAR: {error}"))?;
    let mut archive = Builder::new(file);
    let mut total = 0;
    let mut entries = 0;
    for source in sources {
        let name = archive_root_name(source)?;
        if let Err(error) = append_tar(&mut archive, source, &name, &mut entries, &mut total) {
            let _ = fs::remove_file(&output.temp);
            return Err(error);
        }
    }
    if let Err(error) = archive.finish() {
        let _ = fs::remove_file(&output.temp);
        return Err(format!("could not finish TAR: {error}"));
    }
    finalize_archive(output)
}

pub fn pack_gzip(sources: &[PathBuf], suffix: &str) -> Result<PathBuf, String> {
    if sources.len() != 1 || !sources[0].is_file() {
        return Err("GZIP accepts exactly one regular file".to_string());
    }
    let source = &sources[0];
    let output = reserve_archive_output(sources, "gz", suffix)?;
    let mut input =
        File::open(source).map_err(|error| format!("could not open source: {error}"))?;
    let file =
        File::create(&output.temp).map_err(|error| format!("could not create GZIP: {error}"))?;
    let mut encoder = GzEncoder::new(file, Compression::default());
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = input
            .read(&mut buffer)
            .map_err(|error| format!("could not read source: {error}"))?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > MAX_TOTAL_BYTES {
            let _ = fs::remove_file(&output.temp);
            return Err("archive exceeds the 2 GiB safety limit".to_string());
        }
        encoder
            .write_all(&buffer[..read])
            .map_err(|error| format!("could not write GZIP: {error}"))?;
    }
    encoder
        .finish()
        .map_err(|error| format!("could not finish GZIP: {error}"))?;
    finalize_archive(output)
}

struct ReservedArchive {
    final_path: PathBuf,
    temp: PathBuf,
}

fn reserve_archive_output(
    sources: &[PathBuf],
    extension: &str,
    suffix: &str,
) -> Result<ReservedArchive, String> {
    if sources.is_empty() || sources.iter().any(|path| !path.exists()) {
        return Err("no valid local sources were supplied".to_string());
    }
    let first = sources.first().expect("checked above");
    let stem = first
        .file_stem()
        .or_else(|| first.file_name())
        .and_then(|value| value.to_str())
        .unwrap_or("archive");
    let parent = if first.is_dir() {
        first.parent().unwrap_or_else(|| Path::new("."))
    } else {
        first.parent().unwrap_or_else(|| Path::new("."))
    };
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
        let final_path = parent.join(format!("{stem}-{suffix}{number_suffix}.{extension}"));
        if final_path.exists() {
            continue;
        }
        let temp = parent.join(format!(
            ".tanjerin-{}-{stamp}-{number}.{extension}.tmp",
            std::process::id()
        ));
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|error| format!("could not reserve archive output: {error}"))?;
        let _ = fs::remove_file(&temp);
        return Ok(ReservedArchive { final_path, temp });
    }
    Err("could not find a free archive output filename".to_string())
}

fn finalize_archive(output: ReservedArchive) -> Result<PathBuf, String> {
    match fs::rename(&output.temp, &output.final_path) {
        Ok(()) => Ok(output.final_path),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let _ = fs::remove_file(&output.temp);
            Err("archive output appeared during creation; retry the operation".to_string())
        }
        Err(error) => {
            let _ = fs::remove_file(&output.temp);
            Err(format!("could not finalize archive: {error}"))
        }
    }
}

fn archive_root_name(source: &Path) -> Result<PathBuf, String> {
    source
        .file_name()
        .map(PathBuf::from)
        .ok_or_else(|| format!("could not name archive entry: {}", source.display()))
}

fn append_zip(
    archive: &mut ZipWriter<File>,
    source: &Path,
    name: &Path,
    options: SimpleFileOptions,
    entries: &mut usize,
    total: &mut u64,
) -> Result<(), String> {
    let metadata = fs::symlink_metadata(source)
        .map_err(|error| format!("could not inspect {}: {error}", source.display()))?;
    if metadata.file_type().is_symlink() {
        return Err(format!("symlinks are not packed: {}", source.display()));
    }
    *entries += 1;
    if *entries > MAX_ENTRIES {
        return Err("archive contains too many entries".to_string());
    }
    let entry_name = name.to_string_lossy().replace('\\', "/");
    if metadata.is_dir() {
        archive
            .add_directory(format!("{entry_name}/"), options)
            .map_err(|error| format!("could not write ZIP directory: {error}"))?;
        let mut children = fs::read_dir(source)
            .map_err(|error| format!("could not read directory: {error}"))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect::<Vec<_>>();
        children.sort();
        for child in children {
            let child_name = name.join(
                child
                    .file_name()
                    .ok_or_else(|| "could not name ZIP child".to_string())?,
            );
            append_zip(archive, &child, &child_name, options, entries, total)?;
        }
    } else if metadata.is_file() {
        *total = total.saturating_add(metadata.len());
        if *total > MAX_TOTAL_BYTES {
            return Err("archive exceeds the 2 GiB safety limit".to_string());
        }
        archive
            .start_file(entry_name, options)
            .map_err(|error| format!("could not start ZIP file: {error}"))?;
        let mut file = File::open(source)
            .map_err(|error| format!("could not open {}: {error}", source.display()))?;
        io::copy(&mut file, archive)
            .map_err(|error| format!("could not write ZIP file: {error}"))?;
    }
    Ok(())
}

fn append_tar(
    archive: &mut Builder<File>,
    source: &Path,
    name: &Path,
    entries: &mut usize,
    total: &mut u64,
) -> Result<(), String> {
    let metadata = fs::symlink_metadata(source)
        .map_err(|error| format!("could not inspect {}: {error}", source.display()))?;
    if metadata.file_type().is_symlink() {
        return Err(format!("symlinks are not packed: {}", source.display()));
    }
    *entries += 1;
    if *entries > MAX_ENTRIES {
        return Err("archive contains too many entries".to_string());
    }
    let entry_name = name.to_string_lossy().replace('\\', "/");
    if metadata.is_dir() {
        archive
            .append_dir(&entry_name, source)
            .map_err(|error| format!("could not write TAR directory: {error}"))?;
        let mut children = fs::read_dir(source)
            .map_err(|error| format!("could not read directory: {error}"))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect::<Vec<_>>();
        children.sort();
        for child in children {
            let child_name = name.join(
                child
                    .file_name()
                    .ok_or_else(|| "could not name TAR child".to_string())?,
            );
            append_tar(archive, &child, &child_name, entries, total)?;
        }
    } else if metadata.is_file() {
        *total = total.saturating_add(metadata.len());
        if *total > MAX_TOTAL_BYTES {
            return Err("archive exceeds the 2 GiB safety limit".to_string());
        }
        let mut header = Header::new_gnu();
        header
            .set_path(&entry_name)
            .map_err(|error| format!("could not set TAR path: {error}"))?;
        header.set_size(metadata.len());
        header.set_mode(0o644);
        header.set_cksum();
        let mut file = File::open(source)
            .map_err(|error| format!("could not open {}: {error}", source.display()))?;
        archive
            .append(&header, &mut file)
            .map_err(|error| format!("could not write TAR file: {error}"))?;
    }
    Ok(())
}

pub fn extract_to_sibling(
    source: &Path,
    target: ImageTarget,
    suffix: &str,
) -> Result<PathBuf, String> {
    if target != ImageTarget::Extract {
        return Err("archive extractor requires the UNPACK target".to_string());
    }
    let kind = detect_path(source)
        .map_err(|error| format!("could not inspect archive: {error}"))?
        .kind;
    if !matches!(
        kind,
        FileKind::Zip | FileKind::Tar | FileKind::Gzip | FileKind::Rar
    ) {
        return Err(
            "only ZIP, TAR, GZIP and provider-backed RAR archives can be extracted locally"
                .to_string(),
        );
    }
    if kind == FileKind::Rar && !rar_available() {
        return Err(
            "RAR extraction requires a local WinRAR UnRAR provider (set TANJERIN_UNRAR if needed)"
                .to_string(),
        );
    }
    let output = reserve_directory(source, suffix)?;
    let result = match kind {
        FileKind::Zip => extract_zip(source, &output),
        FileKind::Tar => extract_tar(source, &output),
        FileKind::Gzip => extract_gzip(source, &output),
        FileKind::Rar => extract_rar(source, &output),
        _ => unreachable!(),
    };
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&output);
        return Err(error);
    }
    Ok(output)
}

fn extract_rar(source: &Path, root: &Path) -> Result<(), String> {
    let entries = list_rar_entries(source)?;
    validate_archive_names(&entries)?;
    let mut command = unrar_command();
    command.args(["x", "-y", "-o+", "-inul", "-scuc"]);
    command.arg(source);
    command.arg(root);
    let output = command
        .output()
        .map_err(|error| format!("could not start local UnRAR provider: {error}"))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() {
            format!("UnRAR failed with status {}", output.status)
        } else {
            message
        });
    }
    validate_extracted_tree(root)
}

fn list_rar_entries(source: &Path) -> Result<Vec<String>, String> {
    let mut command = unrar_command();
    command.args(["lb", "-scuc"]);
    command.arg(source);
    let output = command
        .output()
        .map_err(|error| format!("could not start local UnRAR provider: {error}"))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() {
            format!(
                "UnRAR could not list the archive (status {})",
                output.status
            )
        } else {
            message
        });
    }
    let entries = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    if entries.is_empty() {
        return Err("RAR archive contains no entries".to_string());
    }
    Ok(entries)
}

fn validate_archive_names(entries: &[String]) -> Result<(), String> {
    if entries.len() > MAX_ENTRIES {
        return Err("RAR contains too many entries".to_string());
    }
    for entry in entries {
        let normalized = entry.replace('/', "\\");
        let candidate = Path::new(&normalized);
        if candidate.components().any(|component| {
            matches!(
                component,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        }) {
            return Err(format!("RAR entry escapes extraction folder: {entry}"));
        }
    }
    Ok(())
}

fn validate_extracted_tree(root: &Path) -> Result<(), String> {
    let canonical_root = root
        .canonicalize()
        .map_err(|error| format!("could not inspect extracted RAR folder: {error}"))?;
    let mut entries = 0usize;
    let mut total = 0u64;
    validate_extracted_directory(root, &canonical_root, &mut entries, &mut total)
}

fn validate_extracted_directory(
    directory: &Path,
    canonical_root: &Path,
    entries: &mut usize,
    total: &mut u64,
) -> Result<(), String> {
    for item in fs::read_dir(directory)
        .map_err(|error| format!("could not inspect extracted RAR folder: {error}"))?
    {
        let item =
            item.map_err(|error| format!("could not inspect extracted RAR entry: {error}"))?;
        let path = item.path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("could not inspect extracted RAR entry: {error}"))?;
        *entries = entries.saturating_add(1);
        if *entries > MAX_ENTRIES {
            return Err("RAR contains too many extracted entries".to_string());
        }
        if metadata.file_type().is_symlink() || (metadata.file_attributes() & 0x0400) != 0 {
            return Err("RAR extraction produced a symlink or reparse point".to_string());
        }
        let canonical = path
            .canonicalize()
            .map_err(|error| format!("could not resolve extracted RAR entry: {error}"))?;
        if !canonical.starts_with(canonical_root) {
            return Err("RAR extraction escaped its destination folder".to_string());
        }
        if metadata.is_dir() {
            validate_extracted_directory(&path, canonical_root, entries, total)?;
        } else if metadata.is_file() {
            *total = total.saturating_add(metadata.len());
            if *total > MAX_TOTAL_BYTES {
                return Err("RAR expands beyond the 2 GiB safety limit".to_string());
            }
        }
    }
    Ok(())
}

fn unrar_command() -> Command {
    if let Ok(executable) = std::env::var("TANJERIN_UNRAR") {
        return Command::new(executable);
    }
    for path in [
        PathBuf::from(r"C:\Program Files\WinRAR\UnRAR.exe"),
        PathBuf::from(r"C:\Program Files (x86)\WinRAR\UnRAR.exe"),
    ] {
        if path.is_file() {
            return Command::new(path);
        }
    }
    Command::new("UnRAR.exe")
}

#[cfg(test)]
fn rar_packer_path() -> Option<PathBuf> {
    if let Ok(executable) = std::env::var("TANJERIN_RAR") {
        let path = PathBuf::from(executable);
        return path.is_file().then_some(path);
    }
    [
        PathBuf::from(r"C:\Program Files\WinRAR\Rar.exe"),
        PathBuf::from(r"C:\Program Files (x86)\WinRAR\Rar.exe"),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

fn reserve_directory(source: &Path, suffix: &str) -> Result<PathBuf, String> {
    let stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("archive");
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    for number in 1..=1000 {
        let number_suffix = if number == 1 {
            String::new()
        } else {
            format!("-{number}")
        };
        let output = parent.join(format!("{stem}-{suffix}{number_suffix}"));
        match fs::create_dir(&output) {
            Ok(()) => return Ok(output),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("could not create extraction folder: {error}")),
        }
    }
    Err("could not find a free extraction folder".to_string())
}

fn safe_path(root: &Path, candidate: &Path) -> Result<PathBuf, String> {
    if candidate.is_absolute()
        || candidate.components().any(|component| {
            matches!(
                component,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        })
    {
        return Err(format!(
            "archive entry escapes extraction folder: {}",
            candidate.display()
        ));
    }
    Ok(root.join(candidate))
}

fn extract_zip(source: &Path, root: &Path) -> Result<(), String> {
    let file = File::open(source).map_err(|error| format!("could not open ZIP: {error}"))?;
    let mut archive =
        ZipArchive::new(file).map_err(|error| format!("invalid ZIP archive: {error}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err("ZIP contains too many entries".to_string());
    }
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("could not read ZIP entry: {error}"))?;
        let relative = PathBuf::from(
            entry
                .name()
                .map_err(|error| format!("could not read ZIP entry name: {error}"))?
                .as_ref(),
        );
        let destination = safe_path(root, &relative)?;
        if entry.is_dir() {
            fs::create_dir_all(&destination)
                .map_err(|error| format!("could not create extracted folder: {error}"))?;
            continue;
        }
        total = total.saturating_add(entry.size());
        if total > MAX_TOTAL_BYTES {
            return Err("archive expands beyond the 2 GiB safety limit".to_string());
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("could not create extracted parent: {error}"))?;
        }
        let mut output = File::create(&destination)
            .map_err(|error| format!("could not create extracted file: {error}"))?;
        io::copy(&mut entry, &mut output)
            .map_err(|error| format!("could not extract ZIP entry: {error}"))?;
    }
    Ok(())
}

fn extract_tar(source: &Path, root: &Path) -> Result<(), String> {
    let file = File::open(source).map_err(|error| format!("could not open TAR: {error}"))?;
    let mut archive = Archive::new(file);
    let entries = archive
        .entries()
        .map_err(|error| format!("could not read TAR entries: {error}"))?;
    let mut total = 0u64;
    for (index, entry) in entries.enumerate() {
        if index >= MAX_ENTRIES {
            return Err("TAR contains too many entries".to_string());
        }
        let mut entry = entry.map_err(|error| format!("could not read TAR entry: {error}"))?;
        let entry_type = entry.header().entry_type();
        if !entry_type.is_file() && !entry_type.is_dir() {
            return Err("TAR symlinks and special files are not extracted".to_string());
        }
        let relative = entry
            .path()
            .map_err(|error| format!("could not read TAR path: {error}"))?
            .into_owned();
        let destination = safe_path(root, &relative)?;
        if entry_type.is_dir() {
            fs::create_dir_all(&destination)
                .map_err(|error| format!("could not create extracted folder: {error}"))?;
            continue;
        }
        total = total.saturating_add(entry.header().size().unwrap_or(0));
        if total > MAX_TOTAL_BYTES {
            return Err("archive expands beyond the 2 GiB safety limit".to_string());
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("could not create extracted parent: {error}"))?;
        }
        let mut output = File::create(&destination)
            .map_err(|error| format!("could not create extracted file: {error}"))?;
        io::copy(&mut entry, &mut output)
            .map_err(|error| format!("could not extract TAR entry: {error}"))?;
    }
    Ok(())
}

fn extract_gzip(source: &Path, root: &Path) -> Result<(), String> {
    let file = File::open(source).map_err(|error| format!("could not open GZIP: {error}"))?;
    let mut decoder = GzDecoder::new(file);
    let stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("decompressed");
    let destination = safe_path(root, Path::new(stem))?;
    let mut output = File::create(&destination)
        .map_err(|error| format!("could not create decompressed file: {error}"))?;
    let copied = io::copy(&mut decoder, &mut output)
        .map_err(|error| format!("could not decompress GZIP: {error}"))?;
    if copied > MAX_TOTAL_BYTES {
        let _ = fs::remove_file(destination);
        return Err("GZIP expands beyond the 2 GiB safety limit".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};
    use zip::write::SimpleFileOptions;

    #[test]
    fn extracts_zip_without_path_escape() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-archive-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("sample.zip");
        let file = File::create(&source).unwrap();
        let mut archive = zip::ZipWriter::new(file);
        archive
            .start_file("nested/hello.txt", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"hello").unwrap();
        archive.finish().unwrap();

        let output = extract_to_sibling(&source, ImageTarget::Extract, "extracted").unwrap();
        assert_eq!(
            fs::read_to_string(output.join("nested").join("hello.txt")).unwrap(),
            "hello"
        );
        assert!(source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_parent_escape() {
        let root = PathBuf::from("root");
        assert!(safe_path(&root, Path::new("../outside")).is_err());
        assert!(safe_path(&root, Path::new("C:\\outside")).is_err());
    }

    #[test]
    fn packs_zip_tar_and_gzip_without_touching_sources() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-archive-pack-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("folder")).unwrap();
        let source = root.join("folder").join("hello.txt");
        fs::write(&source, b"hello tanjerin").unwrap();

        let zip_path = pack_zip(&[root.join("folder")], "archive").unwrap();
        let zip_file = File::open(&zip_path).unwrap();
        let mut zip = ZipArchive::new(zip_file).unwrap();
        assert!(zip.by_name("folder/hello.txt").is_ok());

        let tar_path = pack_tar(&[root.join("folder")], "archive").unwrap();
        let tar_file = File::open(&tar_path).unwrap();
        let mut tar = Archive::new(tar_file);
        let names = tar
            .entries()
            .unwrap()
            .map(|entry| entry.unwrap().path().unwrap().to_path_buf())
            .collect::<Vec<_>>();
        assert!(names
            .iter()
            .any(|name| name == Path::new("folder/hello.txt")));

        let gzip_path = pack_gzip(std::slice::from_ref(&source), "archive").unwrap();
        let mut decoder = GzDecoder::new(File::open(gzip_path).unwrap());
        let mut decoded = String::new();
        decoder.read_to_string(&mut decoded).unwrap();
        assert_eq!(decoded, "hello tanjerin");
        assert!(source.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn extracts_rar_through_the_local_provider_when_available() {
        if !rar_available() {
            return;
        }
        let Some(rar) = rar_packer_path() else {
            return;
        };
        let root = std::env::temp_dir().join(format!(
            "tanjerin-rar-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let payload = root.join("payload.txt");
        fs::write(&payload, b"local RAR provider").unwrap();
        let archive = root.join("sample.rar");
        let status = Command::new(&rar)
            .current_dir(&root)
            .args(["a", "-inul", "-ep1", "sample.rar", "payload.txt"])
            .status()
            .unwrap();
        assert!(status.success());
        let output = extract_to_sibling(&archive, ImageTarget::Extract, "unpacked").unwrap();
        assert_eq!(
            fs::read(output.join("payload.txt")).unwrap(),
            b"local RAR provider"
        );
        assert!(archive.is_file() && payload.is_file());
        fs::remove_dir_all(root).unwrap();
    }
}
