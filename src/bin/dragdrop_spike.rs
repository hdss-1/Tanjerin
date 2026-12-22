#![allow(non_snake_case)]

use std::{
    cell::RefCell,
    env,
    ffi::c_void,
    fs::{File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    ptr::null_mut,
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use slint::{ComponentHandle, SharedString};
use tanjerin_dragdrop_spike::{
    capabilities::{CapabilityRegistry, ImageTarget},
    detection::{detect_paths, summarize_paths},
    image_conversion::convert_to_sibling,
    radial_geometry::{build_radial_segments, default_radial_config, radial_segment_index},
};
use windows::{
    core::{implement, Error, Ref, Result},
    Win32::{
        Foundation::{HWND, POINT, POINTL, RECT},
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        System::{
            Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
            Ole::{
                IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium,
                RevokeDragDrop, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
            },
            SystemServices::{MK_SHIFT, MODIFIERKEYS_FLAGS},
        },
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE},
            Shell::{DragQueryFileW, HDROP},
            WindowsAndMessaging::{
                GetCursorPos, GetWindowRect, SetWindowPos, ShowWindow, HWND_TOPMOST,
                SWP_NOACTIVATE, SWP_NOSENDCHANGING, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
            },
        },
    },
};

slint::include_modules!();

const OVERLAY_SIZE: i32 = 420;

struct Logger {
    file: Mutex<File>,
    include_paths: bool,
}

struct OleGuard;

impl Drop for OleGuard {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::Ole::OleUninitialize() };
    }
}

impl Logger {
    fn new(path: PathBuf) -> std::io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            file: Mutex::new(file),
            include_paths: env::var_os("TANJERIN_SPIKE_LOG_PATHS").is_some(),
        })
    }

    fn line(&self, message: impl AsRef<str>) {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_secs())
            .unwrap_or_default();
        let line = format!("[{timestamp}] {}\r\n", message.as_ref());
        if let Ok(mut file) = self.file.lock() {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
        print!("{line}");
        let _ = std::io::stdout().flush();
    }
}

fn error_text(error: &Error) -> String {
    format!("0x{:08X}: {}", error.code().0 as u32, error.message())
}

fn extract_hdrop_paths(data_object: &Ref<IDataObject>, logger: &Logger) -> Result<Vec<PathBuf>> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let data_object = data_object.ok()?;
    let mut medium = unsafe { data_object.GetData(&format)? };
    let hdrop = unsafe { HDROP(medium.u.hGlobal.0) };
    let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
    let mut paths = Vec::with_capacity(count as usize);

    for index in 0..count {
        let length = unsafe { DragQueryFileW(hdrop, index, None) } as usize;
        let mut buffer = vec![0u16; length.saturating_add(1)];
        let written = unsafe { DragQueryFileW(hdrop, index, Some(&mut buffer)) } as usize;
        let path = PathBuf::from(String::from_utf16_lossy(&buffer[..written]));
        if logger.include_paths {
            logger.line(format!("CF_HDROP path[{index}]={}", path.display()));
        }
        paths.push(path);
    }

    unsafe { ReleaseStgMedium(&mut medium) };
    Ok(paths)
}

fn set_effect(effect: *mut DROPEFFECT, value: DROPEFFECT) {
    if !effect.is_null() {
        unsafe { *effect = value };
    }
}

fn format_name(index: i32) -> &'static str {
    match index {
        0 => "JPG",
        1 => "PNG",
        2 => "WEBP",
        _ => "center",
    }
}

fn convert_one(source: &Path, target: ImageTarget) -> std::result::Result<PathBuf, String> {
    convert_to_sibling(source, target, "converted")
}

fn start_conversion(
    sources: Vec<PathBuf>,
    target: ImageTarget,
    logger: Arc<Logger>,
    ui: slint::Weak<RadialMenu>,
) {
    std::thread::spawn(move || {
        let total = sources.len();
        let mut completed = 0usize;
        let mut failed = 0usize;

        for source in sources {
            match convert_one(&source, target) {
                Ok(output) => {
                    completed += 1;
                    let source_name = source
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("source");
                    let output_name = output
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("output");
                    logger.line(format!(
                        "Converted source={source_name} output={output_name} target={}",
                        target.label()
                    ));
                }
                Err(error) => {
                    failed += 1;
                    let source_name = source
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("source");
                    logger.line(format!("Conversion failed source={source_name}: {error}"));
                }
            }
        }

        let status = if failed == 0 {
            format!(
                "Done • {completed} file{} saved next to original",
                if completed == 1 { "" } else { "s" }
            )
        } else {
            format!(
                "Failed • {completed}/{total} file{} converted",
                if total == 1 { "" } else { "s" }
            )
        };
        let _ = ui.upgrade_in_event_loop(move |ui| {
            ui.set_menu_visible(false);
            ui.set_hovered(-1);
            ui.set_status(SharedString::from(status));
        });
    });
}

fn apply_radial_geometry(ui: &RadialMenu, labels: &[&str]) {
    let count = labels.len().min(6);
    let segments = build_radial_segments(count, default_radial_config());
    ui.set_segment_count(count as i32);

    for index in 0..6 {
        let (path, label, x, y) = if let Some(segment) = segments.get(index) {
            (
                SharedString::from(segment.path.clone()),
                SharedString::from(labels.get(index).copied().unwrap_or("")),
                segment.label_x,
                segment.label_y,
            )
        } else {
            (SharedString::default(), SharedString::default(), 0.0, 0.0)
        };
        match index {
            0 => {
                ui.set_segment0_path(path);
                ui.set_segment0_label(label);
                ui.set_label0_x(x);
                ui.set_label0_y(y);
            }
            1 => {
                ui.set_segment1_path(path);
                ui.set_segment1_label(label);
                ui.set_label1_x(x);
                ui.set_label1_y(y);
            }
            2 => {
                ui.set_segment2_path(path);
                ui.set_segment2_label(label);
                ui.set_label2_x(x);
                ui.set_label2_y(y);
            }
            3 => {
                ui.set_segment3_path(path);
                ui.set_segment3_label(label);
                ui.set_label3_x(x);
                ui.set_label3_y(y);
            }
            4 => {
                ui.set_segment4_path(path);
                ui.set_segment4_label(label);
                ui.set_label4_x(x);
                ui.set_label4_y(y);
            }
            5 => {
                ui.set_segment5_path(path);
                ui.set_segment5_label(label);
                ui.set_label5_x(x);
                ui.set_label5_y(y);
            }
            _ => unreachable!(),
        }
    }
}

fn format_index_from_screen(hwnd: HWND, point: POINTL, count: usize) -> i32 {
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return -1;
    }

    let x = point.x - rect.left;
    let y = point.y - rect.top;
    let dx = x - OVERLAY_SIZE / 2;
    let dy = y - OVERLAY_SIZE / 2;
    let radius = ((dx * dx + dy * dy) as f64).sqrt();
    let angle = (dy as f64).atan2(dx as f64).to_degrees();
    radial_segment_index(angle, radius, count, default_radial_config())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> tanjerin_dragdrop_spike::radial_geometry::RadialConfig {
        default_radial_config()
    }

    #[test]
    fn builds_three_to_six_independent_rounded_paths() {
        for count in 3..=6 {
            let segments = build_radial_segments(count, config());
            assert_eq!(segments.len(), count);
            for segment in segments {
                assert_eq!(segment.path.matches(" A ").count(), 2);
                assert_eq!(segment.path.matches(" C ").count(), 4);
                assert!(segment.path.ends_with(" Z"));
            }
        }
    }

    #[test]
    fn hit_test_rejects_center_and_equal_angle_gaps() {
        let config = config();
        assert_eq!(radial_segment_index(-90.0, 37.0, 3, config), -1);
        assert_eq!(radial_segment_index(-90.0, 42.0, 3, config), -1);
        assert_eq!(radial_segment_index(-90.0, 43.0, 3, config), 0);
        assert_eq!(radial_segment_index(-90.0, 90.0, 3, config), 0);
        assert_eq!(radial_segment_index(-30.0, 90.0, 3, config), -1);
        assert_eq!(radial_segment_index(30.0, 90.0, 3, config), 1);
        assert_eq!(radial_segment_index(150.0, 90.0, 3, config), 2);
    }

    #[test]
    fn menu_activation_requires_a_valid_file_drag_and_shift() {
        let state = Arc::new(Mutex::new(DragState::default()));
        let initial = read_drag_state(&state);
        assert!(!initial.active_file_drag);
        assert!(!initial.shift_down);

        set_drag_state(
            &state,
            true,
            shift_pressed_during_drag(MODIFIERKEYS_FLAGS(0)),
        );
        let drag_without_shift = read_drag_state(&state);
        assert!(drag_without_shift.active_file_drag);
        assert!(!drag_without_shift.shift_down);

        set_drag_state(&state, true, shift_pressed_during_drag(MK_SHIFT));
        let armed = read_drag_state(&state);
        assert!(armed.active_file_drag);
        assert!(armed.shift_down);

        set_drag_state(&state, false, false);
        let after_drop = read_drag_state(&state);
        assert!(!after_drop.active_file_drag);
        assert!(!after_drop.shift_down);
    }

    #[test]
    fn conversion_creates_sibling_without_overwriting_source() {
        let root = std::env::temp_dir().join(format!(
            "tanjerin-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("sample.png");
        image::DynamicImage::new_rgba8(2, 2)
            .save_with_format(&source, image::ImageFormat::Png)
            .unwrap();

        let first = convert_one(&source, ImageTarget::Jpeg).unwrap();
        let second = convert_one(&source, ImageTarget::Jpeg).unwrap();
        assert_eq!(first.file_name().unwrap(), "sample-converted.jpg");
        assert_eq!(second.file_name().unwrap(), "sample-converted-2.jpg");
        assert!(source.exists());
        assert!(first.exists());
        assert!(second.exists());

        std::fs::remove_dir_all(root).unwrap();
    }
}

fn update_hover(ui: &slint::Weak<RadialMenu>, index: i32) {
    let _ = ui.upgrade_in_event_loop(move |ui| ui.set_hovered(index));
}

#[derive(Clone, Copy, Default)]
struct DragState {
    active_file_drag: bool,
    shift_down: bool,
}

fn shift_pressed_during_drag(key_state: MODIFIERKEYS_FLAGS) -> bool {
    (key_state.0 & MK_SHIFT.0) != 0
}

fn set_drag_state(state: &Arc<Mutex<DragState>>, active_file_drag: bool, shift_down: bool) {
    if let Ok(mut current) = state.lock() {
        current.active_file_drag = active_file_drag;
        current.shift_down = shift_down;
    }
}

fn read_drag_state(state: &Arc<Mutex<DragState>>) -> DragState {
    state.lock().map(|current| *current).unwrap_or_default()
}

fn close_menu(hwnd: HWND, ui: &slint::Weak<RadialMenu>) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    let _ = ui.upgrade_in_event_loop(|ui| {
        ui.set_menu_visible(false);
        ui.set_hovered(-1);
    });
}

#[implement(IDropTarget)]
struct DropTarget {
    hwnd: HWND,
    logger: Arc<Logger>,
    ui: slint::Weak<RadialMenu>,
    drag_state: Arc<Mutex<DragState>>,
    targets: Arc<Mutex<Vec<ImageTarget>>>,
}

fn target_snapshot(targets: &Arc<Mutex<Vec<ImageTarget>>>) -> Vec<ImageTarget> {
    targets
        .lock()
        .map(|value| value.clone())
        .unwrap_or_default()
}

fn set_targets(targets: &Arc<Mutex<Vec<ImageTarget>>>, value: Vec<ImageTarget>) {
    if let Ok(mut current) = targets.lock() {
        *current = value;
    }
}

fn apply_targets(ui: &slint::Weak<RadialMenu>, targets: &[ImageTarget]) {
    let labels: Vec<&'static str> = targets.iter().map(|target| target.label()).collect();
    let _ = ui.upgrade_in_event_loop(move |ui| apply_radial_geometry(&ui, &labels));
}

fn apply_file_summary(ui: &slint::Weak<RadialMenu>, paths: &[PathBuf]) {
    let (file_count, file_size) = summarize_paths(paths);
    let _ = ui.upgrade_in_event_loop(move |ui| {
        ui.set_file_count(SharedString::from(file_count));
        ui.set_file_size(SharedString::from(file_size));
    });
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(
        &self,
        data_object: Ref<IDataObject>,
        key_state: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        match extract_hdrop_paths(&data_object, &self.logger) {
            Ok(paths) if !paths.is_empty() && paths.iter().all(|path| path.is_file()) => {
                let detected = match detect_paths(&paths) {
                    Ok(items) => items,
                    Err(error) => {
                        set_drag_state(&self.drag_state, false, false);
                        set_targets(&self.targets, Vec::new());
                        set_effect(effect, DROPEFFECT_NONE);
                        close_menu(self.hwnd, &self.ui);
                        self.logger
                            .line(format!("DragEnter detection failed: {error}"));
                        return Ok(());
                    }
                };
                let available = CapabilityRegistry::new().image_targets(&detected);
                if available.is_empty() {
                    set_drag_state(&self.drag_state, false, false);
                    set_targets(&self.targets, Vec::new());
                    set_effect(effect, DROPEFFECT_NONE);
                    close_menu(self.hwnd, &self.ui);
                    self.logger.line(format!(
                        "DragEnter recognized {} but no implemented conversion route",
                        detected
                            .iter()
                            .map(|item| item.kind.label())
                            .collect::<Vec<_>>()
                            .join(",")
                    ));
                    return Ok(());
                }
                let target = format_index_from_screen(self.hwnd, *point, available.len());
                let shift_down = shift_pressed_during_drag(key_state);
                set_drag_state(&self.drag_state, true, shift_down);
                set_targets(&self.targets, available.clone());
                apply_targets(&self.ui, &available);
                apply_file_summary(&self.ui, &paths);
                set_effect(
                    effect,
                    if shift_down {
                        DROPEFFECT_COPY
                    } else {
                        DROPEFFECT_NONE
                    },
                );
                update_hover(&self.ui, if shift_down { target } else { -1 });
                self.logger.line(format!(
                    "DragEnter actual-file-drag files={} shift={} target={} key_state=0x{:X} point=({}, {}) effect={}",
                    paths.len(),
                    shift_down,
                    if target >= 0 {
                        available
                            .get(target as usize)
                            .map(|value| value.label())
                            .unwrap_or("gap")
                    } else {
                        "gap"
                    },
                    key_state.0,
                    point.x,
                    point.y,
                    if shift_down { "COPY" } else { "NONE" }
                ));
            }
            Ok(paths) => {
                set_drag_state(&self.drag_state, false, false);
                set_targets(&self.targets, Vec::new());
                set_effect(effect, DROPEFFECT_NONE);
                close_menu(self.hwnd, &self.ui);
                self.logger.line(format!(
                    "DragEnter rejected: CF_HDROP contained no local files count={} key_state=0x{:X} point=({}, {})",
                    paths.len(), key_state.0, point.x, point.y
                ));
            }
            Err(error) => {
                set_drag_state(&self.drag_state, false, false);
                set_targets(&self.targets, Vec::new());
                set_effect(effect, DROPEFFECT_NONE);
                close_menu(self.hwnd, &self.ui);
                self.logger.line(format!(
                    "DragEnter rejected: CF_HDROP unavailable key_state=0x{:X} point=({}, {}) error={}",
                    key_state.0,
                    point.x,
                    point.y,
                    error_text(&error)
                ))
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        key_state: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let current = read_drag_state(&self.drag_state);
        let shift_down = shift_pressed_during_drag(key_state);
        let targets = target_snapshot(&self.targets);
        if current.active_file_drag && shift_down {
            set_drag_state(&self.drag_state, true, true);
            set_effect(effect, DROPEFFECT_COPY);
            update_hover(
                &self.ui,
                format_index_from_screen(self.hwnd, *point, targets.len()),
            );
        } else {
            set_drag_state(&self.drag_state, current.active_file_drag, false);
            set_effect(effect, DROPEFFECT_NONE);
            update_hover(&self.ui, -1);
            close_menu(self.hwnd, &self.ui);
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        set_drag_state(&self.drag_state, false, false);
        set_targets(&self.targets, Vec::new());
        close_menu(self.hwnd, &self.ui);
        self.logger.line("DragLeave");
        Ok(())
    }

    fn Drop(
        &self,
        data_object: Ref<IDataObject>,
        key_state: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let current = read_drag_state(&self.drag_state);
        let armed = current.active_file_drag && shift_pressed_during_drag(key_state);
        let targets = target_snapshot(&self.targets);
        set_drag_state(&self.drag_state, false, false);
        set_targets(&self.targets, Vec::new());
        close_menu(self.hwnd, &self.ui);
        let target = format_index_from_screen(self.hwnd, *point, targets.len());
        match extract_hdrop_paths(&data_object, &self.logger) {
            Ok(paths)
                if armed
                    && target >= 0
                    && !paths.is_empty()
                    && paths.iter().all(|path| path.is_file()) =>
            {
                set_effect(effect, DROPEFFECT_COPY);
                self.logger.line(format!(
                    "Drop actual-file-drag files={} target={} key_state=0x{:X} point=({}, {}) effect=COPY",
                    paths.len(),
                    targets.get(target as usize).map(|value| value.label()).unwrap_or("gap"),
                    key_state.0,
                    point.x,
                    point.y
                ));
                let count = paths.len();
                let ui_for_conversion = self.ui.clone();
                let logger_for_conversion = Arc::clone(&self.logger);
                let _ = self.ui.upgrade_in_event_loop(move |ui| {
                    ui.set_hovered(target);
                    ui.set_status(SharedString::from(format!(
                        "Converting {count} file{} • {}",
                        if count == 1 { "" } else { "s" },
                        format_name(target)
                    )));
                });
                let target = targets[target as usize];
                start_conversion(paths, target, logger_for_conversion, ui_for_conversion);
            }
            Ok(paths) => {
                set_effect(effect, DROPEFFECT_NONE);
                self.logger.line(format!(
                    "Drop rejected: drag was not armed or target/files invalid files={} target={} key_state=0x{:X} point=({}, {})",
                    paths.len(),
                    format_name(target),
                    key_state.0,
                    point.x,
                    point.y
                ));
            }
            Err(error) => {
                set_effect(effect, DROPEFFECT_NONE);
                self.logger.line(format!(
                    "Drop rejected: actual file drag unavailable key_state=0x{:X} point=({}, {}) error={}",
                    key_state.0,
                    point.x,
                    point.y,
                    error_text(&error)
                ));
            }
        }
        Ok(())
    }
}

fn clamp_overlay_position(point: POINT) -> (i32, i32) {
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
        return (point.x + 18, point.y + 18);
    }

    let work = info.rcWork;
    (
        (point.x + 18).min(work.right - OVERLAY_SIZE).max(work.left),
        (point.y + 18).min(work.bottom - OVERLAY_SIZE).max(work.top),
    )
}

unsafe fn hwnd_from_ui(ui: &RadialMenu) -> Result<HWND> {
    let handle = ui.window().window_handle();
    let native = handle.window_handle().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    match native.as_raw() {
        RawWindowHandle::Win32(raw) => Ok(HWND(raw.hwnd.get() as *mut c_void)),
        _ => Err(Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            "Tanjerin requires a Win32 Slint window",
        )),
    }
}

unsafe fn show_overlay(hwnd: HWND) {
    let mut point = POINT::default();
    if GetCursorPos(&mut point).is_err() {
        return;
    }
    let (x, y) = clamp_overlay_position(point);
    let _ = SetWindowPos(
        hwnd,
        Some(HWND_TOPMOST),
        x,
        y,
        OVERLAY_SIZE,
        OVERLAY_SIZE,
        SWP_NOACTIVATE | SWP_NOSENDCHANGING | SWP_SHOWWINDOW,
    );
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
}

fn run() -> Result<()> {
    let log_path = env::current_exe()
        .map_err(|error| {
            Error::new(
                windows::core::HRESULT(0x80004005u32 as i32),
                error.to_string(),
            )
        })?
        .with_file_name("dragdrop-spike.log");
    let logger = Arc::new(Logger::new(log_path).map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?);
    logger.line(format!(
        "startup; full_paths_opt_in={}; slint_radial_menu=true",
        logger.include_paths
    ));

    unsafe { OleInitialize(None)? };
    let _ole_guard = OleGuard;

    let ui = RadialMenu::new().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    ui.set_dark_mode(true);
    ui.set_glass_enabled(true);
    ui.set_menu_visible(false);
    ui.set_hovered(-1);
    ui.set_status(SharedString::from("Drop a file here"));
    ui.set_file_count(SharedString::from("1 file"));
    ui.set_file_size(SharedString::default());
    apply_radial_geometry(&ui, &["JPG", "PNG", "WEBP"]);
    let hwnd_cell: Rc<RefCell<Option<HWND>>> = Rc::new(RefCell::new(None));
    let target_holder: Rc<RefCell<Option<IDropTarget>>> = Rc::new(RefCell::new(None));
    let drag_state = Arc::new(Mutex::new(DragState::default()));
    let targets = Arc::new(Mutex::new(Vec::<ImageTarget>::new()));

    let logger_for_click = Arc::clone(&logger);
    let ui_for_click = ui.as_weak();
    ui.on_format_clicked(move |index| {
        logger_for_click.line(format!("UI format-clicked target={}", format_name(index)));
        if let Some(ui) = ui_for_click.upgrade() {
            ui.set_hovered(index);
            ui.set_status(SharedString::from(format!(
                "Ready to convert • {}",
                format_name(index)
            )));
        }
    });

    let logger_for_cancel = Arc::clone(&logger);
    let ui_for_cancel = ui.as_weak();
    let cancel_hwnd = Rc::clone(&hwnd_cell);
    ui.on_cancel(move || {
        logger_for_cancel.line("UI cancel");
        if let Some(hwnd) = *cancel_hwnd.borrow() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        if let Some(ui) = ui_for_cancel.upgrade() {
            ui.set_menu_visible(false);
            ui.set_hovered(-1);
        }
    });

    let visibility = Arc::new(Mutex::new(false));
    let timer = slint::Timer::default();
    let timer_visibility = Arc::clone(&visibility);
    let timer_ui = ui.as_weak();
    let timer_hwnd = Rc::clone(&hwnd_cell);
    let timer_target = Rc::clone(&target_holder);
    let timer_logger = Arc::clone(&logger);
    let timer_target_ui = ui.as_weak();
    let timer_ui_strong = ui.as_weak();
    let timer_drag_state = Arc::clone(&drag_state);
    let timer_targets = Arc::clone(&targets);
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(30),
        move || {
            if timer_hwnd.borrow().is_none() {
                let ui = match timer_ui_strong.upgrade() {
                    Some(ui) => ui,
                    None => return,
                };
                let hwnd = match unsafe { hwnd_from_ui(&ui) } {
                    Ok(hwnd) => hwnd,
                    Err(_) => return,
                };
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    // Some Slint/Windows backends can leave a native drop-target
                    // registration behind while the window is being realized.
                    // Revoke is harmless when nothing was registered and makes
                    // this initialization idempotent.
                    let _ = RevokeDragDrop(hwnd);
                }
                let target: IDropTarget = DropTarget {
                    hwnd,
                    logger: Arc::clone(&timer_logger),
                    ui: timer_target_ui.clone(),
                    drag_state: Arc::clone(&timer_drag_state),
                    targets: Arc::clone(&timer_targets),
                }
                .into();
                if let Err(error) = unsafe { RegisterDragDrop(hwnd, &target) } {
                    timer_logger.line(format!(
                        "RegisterDragDrop failed: {}",
                        error_text(&error)
                    ));
                    return;
                }
                timer_target.replace(Some(target));
                *timer_hwnd.borrow_mut() = Some(hwnd);
                timer_logger.line(format!(
                    "ready; hwnd=0x{:X}; OLE STA initialized; IDropTarget registered; Slint radial menu ready",
                    hwnd.0 as usize
                ));
                timer_logger.line(
                    "hold Shift while dragging, then release over a highlighted sector; Esc cancels",
                );
            }

            let hwnd = match *timer_hwnd.borrow() {
                Some(hwnd) => hwnd,
                None => return,
            };
            let escape_down =
                (unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } as u16 & 0x8000) != 0;
            let drag = read_drag_state(&timer_drag_state);
            let mut visible = timer_visibility.lock().expect("visibility mutex poisoned");

            if escape_down || !drag.active_file_drag || !drag.shift_down {
                if *visible {
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_HIDE);
                    }
                    *visible = false;
                }
                if let Some(ui) = timer_ui.upgrade() {
                    ui.set_menu_visible(false);
                    ui.set_hovered(-1);
                }
            } else if !*visible {
                unsafe { show_overlay(hwnd) };
                *visible = true;
                if let Some(ui) = timer_ui.upgrade() {
                    ui.set_menu_visible(true);
                    ui.set_status(SharedString::from("Drop a file here"));
                }
            }
        },
    );

    ui.show().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;

    slint::run_event_loop_until_quit().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;

    timer.stop();
    if let Some(hwnd) = *hwnd_cell.borrow() {
        unsafe {
            let revoke_result = RevokeDragDrop(hwnd);
            logger.line(format!("RevokeDragDrop result={revoke_result:?}"));
        }
    }
    logger.line("shutdown");
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("dragdrop_spike failed: {error:?}");
        std::process::exit(1);
    }
}
