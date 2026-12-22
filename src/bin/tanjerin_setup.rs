#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(dead_code)]

//! Tanjerin installer. A zip payload (Tanjerin.exe, FFmpeg, uninstall script,
//! licences) is appended to this executable; the installer opens its own file
//! as a zip archive (self-extracting layout) and unpacks it per user, with no
//! administrator rights. For development: `tanjerin_setup --payload <file.zip>`.

use std::{
    env,
    fs::{self, File},
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use slint::{ComponentHandle, SharedString};
use tanjerin_dragdrop_spike::{file_actions, settings};
use windows::{
    core::GUID,
    Win32::{
        System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED},
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_SendTo, SHGetKnownFolderPath,
            KNOWN_FOLDER_FLAG,
        },
    },
};
use zip::ZipArchive;

slint::include_modules!();

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;
const APP_EXE: &str = "Tanjerin.exe";

#[derive(Clone, Copy)]
struct Options {
    desktop: bool,
    start_menu: bool,
    autostart: bool,
    context_menu: bool,
}

fn payload_path() -> PathBuf {
    let mut args = env::args_os().skip(1);
    while let Some(argument) = args.next() {
        if argument == "--payload" {
            if let Some(path) = args.next() {
                return PathBuf::from(path);
            }
        }
    }
    env::current_exe().unwrap_or_default()
}

fn install_dir() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("Programs")
        .join("Tanjerin")
}

fn open_payload(path: &Path) -> Result<ZipArchive<File>, String> {
    let file = File::open(path).map_err(|error| format!("could not open the installer: {error}"))?;
    ZipArchive::new(file).map_err(|_| "The installer package is damaged or incomplete.".to_string())
}

fn payload_size(archive: &mut ZipArchive<File>) -> u64 {
    (0..archive.len())
        .filter_map(|index| archive.by_index(index).ok().map(|entry| entry.size()))
        .sum()
}

fn hidden(program: &str) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text.map(PathBuf::from)
    }
}

fn run_install(
    payload: &Path,
    dest: &Path,
    options: Options,
    report: &dyn Fn(f32, &str),
) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    report(0.02, "Closing the running copy...");
    let _ = hidden("taskkill").args(["/IM", APP_EXE, "/F"]).status();
    std::thread::sleep(Duration::from_millis(700));

    fs::create_dir_all(dest).map_err(|error| format!("could not create {}: {error}", dest.display()))?;

    let mut archive = open_payload(payload)?;
    let total = payload_size(&mut archive).max(1);
    let mut done: u64 = 0;
    let mut buffer = vec![0u8; 1 << 20];
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("could not read the package: {error}"))?;
        if entry.is_dir() {
            continue;
        }
        // Flat layout only: never trust paths stored in the archive.
        let name = entry
            .enclosed_name()
            .and_then(|path| path.file_name().map(|name| name.to_owned()))
            .ok_or_else(|| "the package contains an invalid file name".to_string())?;
        let label = name.to_string_lossy().to_string();
        let target = dest.join(&name);
        let temp = dest.join(format!("{label}.part"));
        {
            let mut output = File::create(&temp)
                .map_err(|error| format!("could not write {label}: {error}"))?;
            loop {
                let read = entry
                    .read(&mut buffer)
                    .map_err(|error| format!("could not unpack {label}: {error}"))?;
                if read == 0 {
                    break;
                }
                output
                    .write_all(&buffer[..read])
                    .map_err(|error| format!("could not write {label}: {error}"))?;
                done += read as u64;
                report(
                    0.05 + 0.80 * (done as f32 / total as f32),
                    &format!("Copying {label}"),
                );
            }
        }
        let _ = fs::remove_file(&target);
        fs::rename(&temp, &target).map_err(|error| {
            let _ = fs::remove_file(&temp);
            format!("could not replace {label} (is it still running?): {error}")
        })?;
    }

    let exe = dest.join(APP_EXE);
    if !exe.is_file() {
        return Err("Tanjerin.exe is missing from the installer package.".to_string());
    }

    report(0.88, "Creating shortcuts...");
    if options.desktop {
        if let Some(desktop) = known_folder(&FOLDERID_Desktop) {
            file_actions::create_shortcut(
                &desktop.join("Tanjerin.lnk"),
                &exe,
                "",
                "Tanjerin file converter",
            )?;
        }
    }
    if options.start_menu {
        if let Some(programs) = known_folder(&FOLDERID_Programs) {
            file_actions::create_shortcut(
                &programs.join("Tanjerin.lnk"),
                &exe,
                "",
                "Tanjerin file converter",
            )?;
        }
    }

    report(0.93, "Adding Explorer integration...");
    if options.context_menu {
        file_actions::install_explorer_context_menu_for(&exe)?;
        if let Some(send_to) = known_folder(&FOLDERID_SendTo) {
            file_actions::create_shortcut(
                &send_to.join("Tanjerin.lnk"),
                &exe,
                "--convert",
                "Open selected files with Tanjerin",
            )?;
        }
    }

    report(0.96, "Registering the app...");
    file_actions::set_launch_at_login_for(&exe, options.autostart)?;
    let mut app_settings = settings::load();
    app_settings.launch_at_login = options.autostart;
    let _ = settings::save(&app_settings);

    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Tanjerin";
    let uninstall = format!("\"{}\"", dest.join("uninstall.cmd").display());
    for (name, kind, value) in [
        ("DisplayName", "REG_SZ", "Tanjerin".to_string()),
        ("Publisher", "REG_SZ", "Tanjerin".to_string()),
        ("DisplayVersion", "REG_SZ", env!("CARGO_PKG_VERSION").to_string()),
        ("DisplayIcon", "REG_SZ", exe.display().to_string()),
        ("InstallLocation", "REG_SZ", dest.display().to_string()),
        ("UninstallString", "REG_SZ", uninstall),
        ("NoModify", "REG_DWORD", "1".to_string()),
        ("NoRepair", "REG_DWORD", "1".to_string()),
    ] {
        let _ = hidden("reg")
            .args(["add", key, "/v", name, "/t", kind, "/d", &value, "/f"])
            .status();
    }

    report(1.0, "Done");
    Ok(())
}

/// `--silent [--no-launch]`: install with the default options and no window.
fn silent_install(payload: &Path, dest: &Path) -> i32 {
    let options = Options {
        desktop: true,
        start_menu: true,
        autostart: false,
        context_menu: true,
    };
    match run_install(payload, dest, options, &|_, _| {}) {
        Ok(()) => {
            if !env::args().any(|argument| argument == "--no-launch") {
                let _ = Command::new(dest.join(APP_EXE))
                    .current_dir(dest)
                    .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)
                    .spawn();
            }
            0
        }
        Err(_) => 1,
    }
}

fn main() {
    if env::args().any(|argument| argument == "--silent" || argument == "/S") {
        std::process::exit(silent_install(&payload_path(), &install_dir()));
    }
    let ui = SetupWindow::new().expect("could not create the installer window");
    let payload = payload_path();
    let dest = install_dir();

    ui.set_install_dir(SharedString::from(dest.display().to_string()));
    ui.set_version(SharedString::from(env!("CARGO_PKG_VERSION")));
    ui.set_updating(dest.join(APP_EXE).is_file());
    match open_payload(&payload) {
        Ok(mut archive) => {
            let megabytes = payload_size(&mut archive) as f64 / 1_048_576.0;
            ui.set_size_text(SharedString::from(format!("{megabytes:.0} MB on disk")));
        }
        Err(error) => {
            ui.set_error(SharedString::from(error));
            ui.set_page(4);
        }
    }

    // Dev aid for screenshots: `--page N` opens a given screen.
    let args: Vec<String> = env::args().collect();
    if let Some(position) = args.iter().position(|argument| argument == "--page") {
        if let Some(page) = args.get(position + 1).and_then(|value| value.parse::<i32>().ok()) {
            ui.set_page(page);
            ui.set_progress(0.62);
            ui.set_status(SharedString::from("Copying ffmpeg.exe"));
            ui.set_error(SharedString::from("Example error message."));
        }
    }

    let weak = ui.as_weak();
    let install_payload = payload.clone();
    let install_dest = dest.clone();
    ui.on_install(move || {
        let Some(window) = weak.upgrade() else { return };
        let options = Options {
            desktop: window.get_desktop_shortcut(),
            start_menu: window.get_start_menu(),
            autostart: window.get_autostart(),
            context_menu: window.get_context_menu(),
        };
        window.set_progress(0.0);
        window.set_status(SharedString::from("Preparing..."));
        window.set_page(2);

        let weak = window.as_weak();
        let payload = install_payload.clone();
        let dest = install_dest.clone();
        std::thread::spawn(move || {
            let progress_weak = weak.clone();
            let report = move |value: f32, text: &str| {
                let text = text.to_string();
                let _ = progress_weak.upgrade_in_event_loop(move |window| {
                    window.set_progress(value);
                    window.set_status(SharedString::from(text));
                });
            };
            let result = run_install(&payload, &dest, options, &report);
            let _ = weak.upgrade_in_event_loop(move |window| match result {
                Ok(()) => window.set_page(3),
                Err(error) => {
                    window.set_error(SharedString::from(error));
                    window.set_page(4);
                }
            });
        });
    });

    let finish_dest = dest.clone();
    ui.on_finish(move |launch| {
        if launch {
            let _ = Command::new(finish_dest.join(APP_EXE))
                .current_dir(&finish_dest)
                .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)
                .spawn();
        }
        let _ = slint::quit_event_loop();
    });
    ui.on_close_window(|| {
        let _ = slint::quit_event_loop();
    });

    ui.run().expect("installer window failed");
}
