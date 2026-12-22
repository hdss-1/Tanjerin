//! Locating the helper programs (FFmpeg / FFprobe).
//!
//! Resolution order: explicit environment variable, then a copy shipped next to
//! the Tanjerin executable (the installer bundles one), then `PATH`.
//! Child processes are started without a console window so a GUI app never
//! flashes a black box.

use std::{env, path::PathBuf, process::Command};

pub fn ffmpeg() -> Command {
    command("TANJERIN_FFMPEG", "ffmpeg.exe", "ffmpeg")
}

pub fn ffprobe() -> Command {
    command("TANJERIN_FFPROBE", "ffprobe.exe", "ffprobe")
}

fn bundled(file_name: &str) -> Option<PathBuf> {
    let path = env::current_exe().ok()?.parent()?.join(file_name);
    path.is_file().then_some(path)
}

fn command(variable: &str, bundled_name: &str, fallback: &str) -> Command {
    let mut command = if let Ok(explicit) = env::var(variable) {
        Command::new(explicit)
    } else if let Some(path) = bundled(bundled_name) {
        Command::new(path)
    } else {
        Command::new(fallback)
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        command.creation_flags(0x0800_0000);
    }
    command
}
