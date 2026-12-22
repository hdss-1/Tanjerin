#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(non_snake_case)]
#![allow(dead_code)]

use std::{
    cell::RefCell,
    env,
    ffi::c_void,
    fs::{File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tanjerin_dragdrop_spike::{
    capabilities::{CapabilityRegistry, ImageTarget},
    detection::{detect_paths, summarize_paths},
    file_actions::{self, FileAction},
    history,
    image_conversion::convert_to_sibling,
    image_tools::RedactRegion,
    media_conversion::VideoRedactRegion,
    pdf_conversion::PdfPageSpec,
    radial_geometry::{build_radial_segments, default_radial_config, radial_segment_index},
    settings,
};
use windows::{
    core::{implement, w, Error, Ref, Result},
    Win32::{
        Foundation::{
            COLORREF, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, POINTL,
            RECT, WPARAM,
        },
        Graphics::Gdi::{
            BeginPaint, CreatePen, CreateSolidBrush, DeleteObject, Ellipse, EndPaint, FillRect,
            GetMonitorInfoW, MonitorFromPoint, SelectObject, SetBkMode, SetTextColor, TextOutW,
            MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
        },
        System::{
            Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
            Ole::{
                IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium,
                RevokeDragDrop, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, MK_ALT,
            },
            SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS},
            Threading::GetCurrentThreadId,
        },
        UI::{
            HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            Input::KeyboardAndMouse::{VK_LSHIFT, VK_RSHIFT},
            Shell::{
                DragQueryFileW, Shell_NotifyIconW, HDROP, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD,
                NIM_DELETE, NOTIFYICONDATAW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CallNextHookEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
                DestroyMenu, DestroyWindow, DispatchMessageW, GetAncestor, GetClassNameW,
                GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowRect, KillTimer, LoadIconW,
                PostThreadMessageW, RegisterClassExW, SetForegroundWindow,
                SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos,
                SetWindowsHookExW, ShowWindow, TrackPopupMenu, TranslateMessage,
                UnhookWindowsHookEx, GA_ROOT, GWL_EXSTYLE, HC_ACTION, HWND_MESSAGE, HWND_TOP,
                HWND_TOPMOST, IDI_APPLICATION, LWA_ALPHA, MF_STRING, MSG, SWP_NOACTIVATE,
                SWP_NOMOVE, SWP_NOSENDCHANGING, SWP_NOSIZE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE,
                TPM_RETURNCMD, TPM_RIGHTBUTTON, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP, WM_COMMAND,
                WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
                WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
            },
        },
    },
};

slint::include_modules!();

const HYBRID_MESSAGE: u32 = WM_APP + 1;
const HYBRID_DROP_MESSAGE: u32 = WM_APP + 2;
const TRAY_CALLBACK: u32 = WM_APP + 10;
const TRAY_OPEN_COMMAND: usize = 1;
const TRAY_SETTINGS_COMMAND: usize = 2;
const TRAY_QUIT_COMMAND: usize = 3;
const TRAY_HISTORY_COMMAND: usize = 4;
const TRAY_INSTALL_COMMAND: usize = 5;
const HYBRID_TIMER: usize = 71;
const OVERLAY_SIZE: i32 = 420;
const DRAG_THRESHOLD: i32 = 8;
const DYNAMIC_DRAG_TIMEOUT: Duration = Duration::from_millis(1500);

static HOOK_STATE: OnceLock<Arc<Mutex<HookState>>> = OnceLock::new();
static UI_THREAD_ID: OnceLock<u32> = OnceLock::new();
static MENU_PAGE_REQUEST: AtomicIsize = AtomicIsize::new(0);
static JOB_STATE: OnceLock<Arc<Mutex<JobState>>> = OnceLock::new();
static ESCAPE_CANCEL_SENT: AtomicBool = AtomicBool::new(false);
static TRAY_OPEN_REQUEST: AtomicBool = AtomicBool::new(false);
static TRAY_SETTINGS_REQUEST: AtomicBool = AtomicBool::new(false);
static TRAY_HISTORY_REQUEST: AtomicBool = AtomicBool::new(false);
static TRAY_INSTALL_REQUEST: AtomicBool = AtomicBool::new(false);
static TRAY_QUIT_REQUEST: AtomicBool = AtomicBool::new(false);
static TRAY_MENU_VISIBLE: AtomicBool = AtomicBool::new(false);
static LAST_OUTPUT_PATH: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
static LAST_RETRY_REQUEST: OnceLock<Mutex<Option<RetryRequest>>> = OnceLock::new();
static ORDER_REQUEST: OnceLock<Mutex<Option<MediaToolRequest>>> = OnceLock::new();
static SHELF_REQUEST: OnceLock<Mutex<Option<Vec<PathBuf>>>> = OnceLock::new();
static MEDIA_TOOL_REQUEST: OnceLock<Mutex<Option<MediaToolRequest>>> = OnceLock::new();
static IMAGE_TOOL_REQUEST: OnceLock<Mutex<Option<MediaToolRequest>>> = OnceLock::new();

struct Logger {
    file: Mutex<File>,
}

#[derive(Clone)]
struct MediaToolRequest {
    paths: Vec<PathBuf>,
    target: ImageTarget,
}

struct ParameterizedMediaJob {
    paths: Vec<PathBuf>,
    target: ImageTarget,
    start_seconds: f64,
    duration_seconds: f64,
    speed: f64,
    fourth_value: f64,
    fifth_value: f64,
    video_redact_regions: Option<Vec<VideoRedactRegion>>,
}

struct MetadataJob {
    paths: Vec<PathBuf>,
    title: String,
    author: String,
    comment: String,
}

struct MultiRedactJob {
    paths: Vec<PathBuf>,
    regions: Vec<RedactRegion>,
    mode: f64,
}

impl Logger {
    fn new() -> std::io::Result<Self> {
        let path = env::current_exe()?.with_file_name("hybrid-drag-spike.log");
        Ok(Self {
            file: Mutex::new(OpenOptions::new().create(true).append(true).open(path)?),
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

struct OleGuard;

impl Drop for OleGuard {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::Ole::OleUninitialize() };
    }
}

#[derive(Clone, Copy, Default)]
struct HookState {
    left_down: bool,
    presumed_drag: bool,
    shift_down: bool,
    escape_down: bool,
    point: POINT,
    drag_origin: POINT,
    source_hwnd: isize,
}

struct JobHandle {
    id: u64,
    cancel: Arc<AtomicBool>,
    action: String,
}

#[derive(Clone)]
struct RetryRequest {
    paths: Vec<PathBuf>,
    target: ImageTarget,
}

#[derive(Default)]
struct JobState {
    next_id: u64,
    active: Option<JobHandle>,
    history: Vec<JobRecord>,
}

struct JobRecord {
    id: u64,
    status: &'static str,
    action: String,
    outputs: usize,
    finished_at: Instant,
}

impl Default for JobHandle {
    fn default() -> Self {
        Self {
            id: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            action: String::new(),
        }
    }
}

fn begin_job(jobs: &Arc<Mutex<JobState>>, action: &str) -> std::result::Result<JobHandle, String> {
    let mut state = jobs
        .lock()
        .map_err(|_| "job state is unavailable".to_string())?;
    if state.active.is_some() {
        return Err("another job is still running".to_string());
    }
    state.next_id = state.next_id.saturating_add(1).max(1);
    let handle = JobHandle {
        id: state.next_id,
        cancel: Arc::new(AtomicBool::new(false)),
        action: action.to_string(),
    };
    state.active = Some(JobHandle {
        id: handle.id,
        cancel: Arc::clone(&handle.cancel),
        action: handle.action.clone(),
    });
    Ok(handle)
}

fn finish_job(jobs: &Arc<Mutex<JobState>>, job: &JobHandle, status: &'static str, outputs: usize) {
    if let Ok(mut state) = jobs.lock() {
        if state
            .active
            .as_ref()
            .is_some_and(|active| active.id == job.id)
        {
            state.active = None;
            state.history.push(JobRecord {
                id: job.id,
                status,
                action: job.action.clone(),
                outputs,
                finished_at: Instant::now(),
            });
            if state.history.len() > 20 {
                let excess = state.history.len() - 20;
                state.history.drain(..excess);
            }
        }
    }
    if let Err(error) = history::append(job.id, status, &job.action, outputs) {
        eprintln!("could not persist job history: {error}");
    }
}

fn cancel_active_job(jobs: &Arc<Mutex<JobState>>) -> bool {
    if let Ok(state) = jobs.lock() {
        if let Some(active) = &state.active {
            active.cancel.store(true, Ordering::Release);
            return true;
        }
    }
    false
}

fn job_is_cancelled(job: &JobHandle) -> bool {
    job.cancel.load(Ordering::Acquire)
}

fn last_output() -> &'static Mutex<Option<PathBuf>> {
    LAST_OUTPUT_PATH.get_or_init(|| Mutex::new(None))
}

fn last_retry_request() -> &'static Mutex<Option<RetryRequest>> {
    LAST_RETRY_REQUEST.get_or_init(|| Mutex::new(None))
}

fn remember_retry_request(paths: &[PathBuf], target: ImageTarget) {
    if let Ok(mut request) = last_retry_request().lock() {
        *request = Some(RetryRequest {
            paths: paths.to_vec(),
            target,
        });
    }
}

fn take_retry_request() -> Option<RetryRequest> {
    last_retry_request()
        .lock()
        .ok()
        .and_then(|request| request.clone())
}

fn order_request() -> &'static Mutex<Option<MediaToolRequest>> {
    ORDER_REQUEST.get_or_init(|| Mutex::new(None))
}

fn queue_order(paths: Vec<PathBuf>, target: ImageTarget) {
    if let Ok(mut request) = order_request().lock() {
        *request = Some(MediaToolRequest { paths, target });
    }
}

fn take_order_request() -> Option<MediaToolRequest> {
    order_request()
        .lock()
        .ok()
        .and_then(|mut request| request.take())
}

fn shelf_request() -> &'static Mutex<Option<Vec<PathBuf>>> {
    SHELF_REQUEST.get_or_init(|| Mutex::new(None))
}

fn queue_shelf(paths: Vec<PathBuf>) {
    if let Ok(mut request) = shelf_request().lock() {
        *request = Some(paths);
    }
}

fn take_shelf_request() -> Option<Vec<PathBuf>> {
    shelf_request()
        .lock()
        .ok()
        .and_then(|mut request| request.take())
}

fn media_tool_request() -> &'static Mutex<Option<MediaToolRequest>> {
    MEDIA_TOOL_REQUEST.get_or_init(|| Mutex::new(None))
}

fn queue_media_tool(paths: Vec<PathBuf>, target: ImageTarget) {
    if let Ok(mut request) = media_tool_request().lock() {
        *request = Some(MediaToolRequest { paths, target });
    }
}

fn take_media_tool_request() -> Option<MediaToolRequest> {
    media_tool_request()
        .lock()
        .ok()
        .and_then(|mut request| request.take())
}

fn needs_media_tool_editor(target: ImageTarget) -> bool {
    matches!(
        target,
        ImageTarget::VideoTrim
            | ImageTarget::VideoCrop
            | ImageTarget::VideoSpeed
            | ImageTarget::Gif
            | ImageTarget::VideoRedact
            | ImageTarget::VideoFrames
            | ImageTarget::VideoSplit
            | ImageTarget::AudioTrim
            | ImageTarget::AudioNormalize
            | ImageTarget::AudioChannels
            | ImageTarget::AudioVisualizer
            | ImageTarget::AudioBleep
    )
}

fn image_tool_request() -> &'static Mutex<Option<MediaToolRequest>> {
    IMAGE_TOOL_REQUEST.get_or_init(|| Mutex::new(None))
}

fn queue_image_tool(paths: Vec<PathBuf>, target: ImageTarget) {
    if let Ok(mut request) = image_tool_request().lock() {
        *request = Some(MediaToolRequest { paths, target });
    }
}

fn take_image_tool_request() -> Option<MediaToolRequest> {
    image_tool_request()
        .lock()
        .ok()
        .and_then(|mut request| request.take())
}

static ORGANIZE_TOTAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn pages_to_order(items: &[PageItem]) -> String {
    items
        .iter()
        .map(|item| {
            if item.rotation == 0 {
                item.page.to_string()
            } else {
                format!("{}:{}", item.page, item.rotation)
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Shows `items` in the organize window and keeps the serialized `order`
/// string (what the backend parses) in sync with the visible list.
fn set_page_items(window: &PdfOrganizeWindow, items: Vec<PageItem>) {
    window.set_order(SharedString::from(pages_to_order(&items)));
    window.set_pages(ModelRc::new(VecModel::from(items)));
}

fn set_default_pages(window: &PdfOrganizeWindow, count: usize) {
    ORGANIZE_TOTAL.store(count, Ordering::Release);
    let items = (1..=count)
        .map(|page| PageItem {
            page: page as i32,
            rotation: 0,
        })
        .collect();
    set_page_items(window, items);
}

fn current_page_items(window: &PdfOrganizeWindow) -> Vec<PageItem> {
    window.get_pages().iter().collect()
}

fn to_slint_image(image: &image::RgbaImage) -> slint::Image {
    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        image.as_raw(),
        image.width(),
        image.height(),
    );
    slint::Image::from_rgba8(buffer)
}

fn images_model(images: &[image::RgbaImage]) -> ModelRc<slint::Image> {
    ModelRc::new(VecModel::from(
        images.iter().map(to_slint_image).collect::<Vec<_>>(),
    ))
}

/// Loads PDF page thumbnails off the UI thread, then hands them to the window.
fn start_pdf_thumbnails(window: &PdfOrganizeWindow, source: PathBuf) {
    window.set_thumbs(ModelRc::new(VecModel::<slint::Image>::default()));
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let Ok(pages) = tanjerin_dragdrop_spike::previews::pdf_thumbnails(&source, 120, 80) else {
            return;
        };
        let _ = weak.upgrade_in_event_loop(move |window| {
            window.set_thumbs(images_model(&pages));
        });
    });
}

/// First-frame thumbnails for the video order editor.
fn start_video_thumbnails(window: &PdfOrganizeWindow, paths: Vec<PathBuf>) {
    window.set_thumbs(ModelRc::new(VecModel::<slint::Image>::default()));
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let frames = paths
            .iter()
            .map(|path| {
                tanjerin_dragdrop_spike::previews::video_frame(path, 0.5, 160)
                    .unwrap_or_else(|_| image::RgbaImage::new(1, 1))
            })
            .collect::<Vec<_>>();
        let _ = weak.upgrade_in_event_loop(move |window| {
            window.set_thumbs(images_model(&frames));
        });
    });
}

/// Probes the media file off the UI thread and fills the timeline / frame.
fn start_media_preview(window: &MediaToolWindow, path: PathBuf, target: ImageTarget) {
    window.set_duration(0.0);
    window.set_peaks(ModelRc::new(VecModel::<f32>::default()));
    window.set_thumbs(ModelRc::new(VecModel::<slint::Image>::default()));
    window.set_preview(slint::Image::default());
    let weak = window.as_weak();
    std::thread::spawn(move || {
        use tanjerin_dragdrop_spike::previews;
        let duration = tanjerin_dragdrop_spike::detection::detect_path(&path)
            .ok()
            .and_then(|item| item.media_info)
            .and_then(|info| info.duration_seconds)
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
            .unwrap_or(0.0);
        let peaks = if matches!(target, ImageTarget::AudioTrim | ImageTarget::AudioBleep) {
            previews::audio_waveform(&path, 240).unwrap_or_default()
        } else {
            Vec::new()
        };
        let strip = if target == ImageTarget::VideoTrim {
            previews::video_filmstrip(&path, duration, 12, 160)
        } else {
            Vec::new()
        };
        let frame = if matches!(target, ImageTarget::VideoCrop | ImageTarget::VideoRedact) {
            previews::video_frame(&path, (duration / 2.0).min(5.0), 720).ok()
        } else {
            None
        };
        let _ = weak.upgrade_in_event_loop(move |window| {
            window.set_peaks(ModelRc::new(VecModel::from(peaks)));
            window.set_thumbs(images_model(&strip));
            if let Some(frame) = &frame {
                window.set_preview(to_slint_image(frame));
            }
            if duration > 0.0
                && matches!(
                    target,
                    ImageTarget::VideoTrim | ImageTarget::AudioTrim | ImageTarget::AudioBleep
                )
            {
                // Keep the default selection inside a short file.
                let start = window
                    .get_start_seconds()
                    .parse::<f64>()
                    .unwrap_or(0.0)
                    .clamp(0.0, duration);
                let length = window
                    .get_duration_seconds()
                    .parse::<f64>()
                    .unwrap_or(1.0);
                if start + length > duration {
                    let fitted = ((duration - start) * 10.0).floor() / 10.0;
                    window.set_duration_seconds(SharedString::from(format!(
                        "{}",
                        fitted.max(0.5)
                    )));
                }
            }
            window.set_duration(duration as f32);
        });
    });
}

/// Decodes a preview picture for the crop / redact editors.
fn start_image_preview(window: &ImageToolWindow, path: PathBuf) {
    window.set_preview(slint::Image::default());
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let Ok(preview) = tanjerin_dragdrop_spike::previews::image_preview(&path, 900) else {
            return;
        };
        let _ = weak.upgrade_in_event_loop(move |window| {
            window.set_preview(to_slint_image(&preview));
        });
    });
}

fn needs_image_tool_editor(target: ImageTarget) -> bool {
    matches!(
        target,
        ImageTarget::Collage
            | ImageTarget::Crop
            | ImageTarget::Compress
            | ImageTarget::CompressPdf
            | ImageTarget::Edit
            | ImageTarget::Background
            | ImageTarget::Redact
            | ImageTarget::Annotate
            | ImageTarget::Metadata
    )
}

fn clear_retry_request() {
    if let Ok(mut request) = last_retry_request().lock() {
        *request = None;
    }
}

fn parse_page_order(value: &str) -> std::result::Result<Vec<u32>, String> {
    let order = value
        .split(|character: char| character == ',' || character == ';' || character.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.parse::<u32>()
                .map_err(|_| format!("invalid page number: {part}"))
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if order.is_empty() {
        return Err("enter at least one page number".to_string());
    }
    Ok(order)
}

fn parse_pdf_page_order(value: &str) -> std::result::Result<Vec<PdfPageSpec>, String> {
    let specs = value
        .split(|character: char| character == ',' || character == ';' || character.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (page_text, rotation_text) = part
                .split_once(':')
                .or_else(|| part.split_once('@'))
                .unwrap_or((part, "0"));
            let page = page_text
                .parse::<u32>()
                .map_err(|_| format!("invalid page number: {page_text}"))?;
            let rotation = rotation_text
                .parse::<i32>()
                .map_err(|_| format!("invalid rotation for page {page_text}: {rotation_text}"))?;
            if !matches!(rotation, 0 | 90 | 180 | 270) {
                return Err(format!(
                    "page rotation must be 0, 90, 180 or 270 degrees: {rotation}"
                ));
            }
            Ok(PdfPageSpec { page, rotation })
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if specs.is_empty() {
        return Err("enter at least one page number".to_string());
    }
    Ok(specs)
}

fn parse_redact_regions(value: &str) -> std::result::Result<Vec<RedactRegion>, String> {
    let regions = value
        .split(';')
        .filter(|part| !part.trim().is_empty())
        .map(|part| {
            let values = part
                .split(|character: char| character == ',' || character.is_whitespace())
                .filter(|value| !value.is_empty())
                .map(|value| {
                    value
                        .parse::<f64>()
                        .map_err(|_| format!("invalid redact coordinate: {value}"))
                })
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if values.len() != 4 || values.iter().any(|value| !value.is_finite()) {
                return Err("each redact mask must be x,y,width,height in percent".to_string());
            }
            Ok(RedactRegion {
                x_percent: values[0],
                y_percent: values[1],
                width_percent: values[2],
                height_percent: values[3],
            })
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if regions.is_empty() {
        return Err("enter at least one redact mask".to_string());
    }
    if regions.len() > 32 {
        return Err("at most 32 redact masks are allowed".to_string());
    }
    Ok(regions)
}

fn parse_video_redact_regions(value: &str) -> std::result::Result<Vec<VideoRedactRegion>, String> {
    parse_redact_regions(value).map(|regions| {
        regions
            .into_iter()
            .map(|region| VideoRedactRegion {
                x_percent: region.x_percent,
                y_percent: region.y_percent,
                width_percent: region.width_percent,
                height_percent: region.height_percent,
            })
            .collect()
    })
}

fn reorder_paths(paths: &[PathBuf], order: &[u32]) -> std::result::Result<Vec<PathBuf>, String> {
    if paths.len() < 2 {
        return Err("at least two source files are required".to_string());
    }
    if order.len() < 2 {
        return Err("order must contain at least two source indexes".to_string());
    }
    order
        .iter()
        .map(|index| {
            paths
                .get(index.saturating_sub(1) as usize)
                .cloned()
                .ok_or_else(|| format!("source index {index} is outside 1..={}", paths.len()))
        })
        .collect()
}

fn shelf_summary(paths: &[PathBuf]) -> String {
    let mut lines = paths
        .iter()
        .take(12)
        .enumerate()
        .map(|(index, path)| format!("{:>2}. {}", index + 1, file_name(path)))
        .collect::<Vec<_>>();
    if paths.len() > 12 {
        lines.push(format!("… and {} more", paths.len() - 12));
    }
    lines.join("\n")
}

fn remember_output(path: &Path) {
    if let Ok(mut output) = last_output().lock() {
        *output = Some(path.to_path_buf());
    }
}

fn clear_last_output() {
    if let Ok(mut output) = last_output().lock() {
        *output = None;
    }
}

fn last_output_exists() -> bool {
    last_output()
        .lock()
        .ok()
        .and_then(|output| output.as_ref().map(|path| path.exists()))
        .unwrap_or(false)
}

#[derive(Default)]
struct HookDiagnostics {
    left_down: Option<bool>,
    shift_down: Option<bool>,
    presumed_drag: Option<bool>,
    shell_source: Option<bool>,
}

#[derive(Default)]
struct DropObservation {
    dynamic_drag_enter: bool,
    confirmed_files: usize,
    drop_received: bool,
    drag_left: bool,
}

#[derive(Default)]
struct DragOverDiagnostics {
    shift: Option<bool>,
    target: Option<i32>,
}

struct Overlay {
    hwnd: HWND,
    _target: IDropTarget,
    observation: Arc<Mutex<DropObservation>>,
    created_at: Instant,
    timeout_logged: bool,
    menu_visible: bool,
}

struct TrayGuard {
    hwnd: HWND,
    data: NOTIFYICONDATAW,
}

impl Drop for TrayGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn tray_command(command: usize) {
    match command {
        TRAY_OPEN_COMMAND => {
            TRAY_MENU_VISIBLE.store(true, Ordering::Release);
            TRAY_OPEN_REQUEST.store(true, Ordering::Release);
        }
        TRAY_SETTINGS_COMMAND => TRAY_SETTINGS_REQUEST.store(true, Ordering::Release),
        TRAY_HISTORY_COMMAND => TRAY_HISTORY_REQUEST.store(true, Ordering::Release),
        TRAY_INSTALL_COMMAND => TRAY_INSTALL_REQUEST.store(true, Ordering::Release),
        TRAY_QUIT_COMMAND => TRAY_QUIT_REQUEST.store(true, Ordering::Release),
        _ => return,
    }
    notify_main_thread(HYBRID_MESSAGE);
}

unsafe fn show_tray_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let _ = AppendMenuW(menu, MF_STRING, TRAY_OPEN_COMMAND, w!("Open"));
    let _ = AppendMenuW(menu, MF_STRING, TRAY_SETTINGS_COMMAND, w!("Settings"));
    let _ = AppendMenuW(menu, MF_STRING, TRAY_HISTORY_COMMAND, w!("History"));
    let _ = AppendMenuW(
        menu,
        MF_STRING,
        TRAY_INSTALL_COMMAND,
        w!("Install Explorer fallback"),
    );
    let _ = AppendMenuW(menu, MF_STRING, TRAY_QUIT_COMMAND, w!("Quit"));
    let mut point = POINT::default();
    let _ = GetCursorPos(&mut point);
    let _ = SetForegroundWindow(hwnd);
    let command = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD,
        point.x,
        point.y,
        Some(0),
        hwnd,
        None,
    )
    .0 as usize;
    let _ = DestroyMenu(menu);
    if command != 0 {
        tray_command(command);
    }
}

unsafe extern "system" fn tray_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        TRAY_CALLBACK if matches!(lparam.0 as u32, WM_RBUTTONUP | WM_LBUTTONUP) => {
            show_tray_menu(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            tray_command(wparam.0 & 0xFFFF);
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

unsafe fn create_tray(logger: &Logger) -> Result<TrayGuard> {
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(tray_window_proc),
        hInstance: HINSTANCE::default(),
        lpszClassName: w!("TanjerinTrayWindow"),
        ..Default::default()
    };
    if RegisterClassExW(&class) == 0 {
        let error = Error::from_thread();
        if error.code().0 as u32 != ERROR_CLASS_ALREADY_EXISTS.0 {
            return Err(error);
        }
    }
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        w!("TanjerinTrayWindow"),
        w!("Tanjerin"),
        WS_POPUP,
        0,
        0,
        0,
        0,
        Some(HWND_MESSAGE),
        None,
        None,
        None,
    )?;
    // Resource id 1 is the tangerine icon embedded by build.rs; fall back to the
    // stock icon if it is somehow missing.
    let icon = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
        .ok()
        .and_then(|module| {
            LoadIconW(Some(HINSTANCE(module.0)), windows::core::PCWSTR(1usize as *const u16)).ok()
        })
        .map_or_else(|| LoadIconW(None, IDI_APPLICATION), Ok)?;
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: TRAY_CALLBACK,
        hIcon: icon,
        ..Default::default()
    };
    let tip: Vec<u16> = "Tanjerin".encode_utf16().collect();
    data.szTip[..tip.len()].copy_from_slice(&tip);
    if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
        let error = Error::from_thread();
        let _ = DestroyWindow(hwnd);
        return Err(error);
    }
    logger.line(
        "tray icon installed; Open/Settings/History/Install Explorer fallback/Quit menu ready",
    );
    Ok(TrayGuard { hwnd, data })
}

fn state() -> Option<&'static Arc<Mutex<HookState>>> {
    HOOK_STATE.get()
}

fn jobs() -> Arc<Mutex<JobState>> {
    Arc::clone(JOB_STATE.get_or_init(|| Arc::new(Mutex::new(JobState::default()))))
}

fn notify_main_thread(message: u32) {
    if let Some(thread_id) = UI_THREAD_ID.get().copied() {
        unsafe {
            let _ = PostThreadMessageW(thread_id, message, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let info = &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::MSLLHOOKSTRUCT);
        if let Some(shared) = state() {
            if let Ok(mut current) = shared.lock() {
                match wparam.0 as u32 {
                    WM_LBUTTONDOWN => {
                        current.left_down = true;
                        current.presumed_drag = false;
                        current.drag_origin = info.pt;
                        current.source_hwnd =
                            windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(info.pt).0
                                as isize;
                    }
                    WM_MOUSEMOVE if current.left_down => {
                        // Compare with the button-down point. Comparing with the previous
                        // mouse event misses normal drags because each individual move is
                        // usually only 1-3 pixels.
                        let dx = info.pt.x - current.drag_origin.x;
                        let dy = info.pt.y - current.drag_origin.y;
                        if dx.abs() >= DRAG_THRESHOLD || dy.abs() >= DRAG_THRESHOLD {
                            current.presumed_drag = true;
                        }
                    }
                    WM_MOUSEWHEEL if current.left_down && current.presumed_drag => {
                        let delta = (info.mouseData >> 16) as i16;
                        if delta != 0 {
                            MENU_PAGE_REQUEST
                                .fetch_add(if delta < 0 { 1 } else { -1 }, Ordering::Relaxed);
                        }
                    }
                    WM_LBUTTONUP => {
                        current.left_down = false;
                        current.presumed_drag = false;
                        current.escape_down = false;
                    }
                    _ => {}
                }
                current.point = info.pt;
            }
        }
        notify_main_thread(HYBRID_MESSAGE);
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let info = &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::KBDLLHOOKSTRUCT);
        if let Some(shared) = state() {
            if let Ok(mut current) = shared.lock() {
                let key_up = info.flags.0 & 0x80 != 0;
                match info.vkCode {
                    code if code == VK_LSHIFT.0 as u32 || code == VK_RSHIFT.0 as u32 => {
                        current.shift_down = !key_up;
                    }
                    0x1B => {
                        current.escape_down = !key_up;
                        if key_up {
                            ESCAPE_CANCEL_SENT.store(false, Ordering::Release);
                        }
                    }
                    _ => {}
                }
            }
        }
        notify_main_thread(HYBRID_MESSAGE);
    }
    CallNextHookEx(None, code, wparam, lparam)
}

fn error_text(error: &Error) -> String {
    format!("0x{:08X}: {}", error.code().0 as u32, error.message())
}

fn extract_hdrop_paths(data_object: &Ref<IDataObject>) -> Result<Vec<PathBuf>> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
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
        paths.push(PathBuf::from(String::from_utf16_lossy(&buffer[..written])));
    }
    unsafe { ReleaseStgMedium(&mut medium) };
    Ok(paths)
}

fn shift_in_drag(key_state: MODIFIERKEYS_FLAGS) -> bool {
    (key_state.0 & MK_SHIFT.0) != 0
}

fn control_in_drag(key_state: MODIFIERKEYS_FLAGS) -> bool {
    (key_state.0 & MK_CONTROL.0) != 0
}

fn alt_in_drag(key_state: MODIFIERKEYS_FLAGS) -> bool {
    (key_state.0 & MK_ALT) != 0
}

fn is_tool_target(target: ImageTarget) -> bool {
    matches!(
        target,
        ImageTarget::Crop
            | ImageTarget::Collage
            | ImageTarget::Compress
            | ImageTarget::Edit
            | ImageTarget::Background
            | ImageTarget::Redact
            | ImageTarget::Annotate
            | ImageTarget::StripMetadata
            | ImageTarget::Metadata
            | ImageTarget::CompressPdf
            | ImageTarget::Qr
            | ImageTarget::MergePdf
            | ImageTarget::SplitPdf
            | ImageTarget::OrganizePdf
            | ImageTarget::VideoTrim
            | ImageTarget::VideoCrop
            | ImageTarget::VideoSpeed
            | ImageTarget::Gif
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuRoute {
    Convert(ImageTarget),
    Action(FileAction),
}

impl MenuRoute {
    const fn label(self) -> &'static str {
        match self {
            Self::Convert(target) => target.label(),
            Self::Action(action) => action.label(),
        }
    }
}

#[derive(Clone, Default)]
struct MenuTargets {
    all: Vec<MenuRoute>,
    visible: Vec<MenuRoute>,
    page: usize,
    page_request_seen: isize,
    tool_mode: bool,
    /// Both lists are kept so holding/releasing Alt can swap between them
    /// while the drag is in progress. Empty in Actions (Ctrl) mode.
    convert_all: Vec<MenuRoute>,
    tools_all: Vec<MenuRoute>,
}

impl MenuTargets {
    /// Alt held => tools, Alt released => conversions. Returns true if the
    /// visible route list changed.
    fn sync_mode(&mut self, want_tools: bool) -> bool {
        let wanted = if want_tools {
            &self.tools_all
        } else {
            &self.convert_all
        };
        if wanted.is_empty() || self.tool_mode == want_tools {
            return false;
        }
        self.all = wanted.clone();
        self.visible = routes_for_page(&self.all, 0);
        self.page = 0;
        self.tool_mode = want_tools;
        true
    }
}

#[derive(Default)]
struct FallbackSelection {
    paths: Vec<PathBuf>,
    routes: Vec<MenuRoute>,
}

fn command_line_selection(logger: &Logger) -> FallbackSelection {
    let paths = env::args_os()
        .skip(1)
        .filter(|argument| argument != "--convert")
        .map(PathBuf::from)
        .filter(|path| path.exists())
        .collect::<Vec<_>>();
    if paths.is_empty() {
        return FallbackSelection::default();
    }
    let detected = match detect_paths(&paths) {
        Ok(detected) => detected,
        Err(error) => {
            logger.line(format!("fallback detection failed: {error}"));
            return FallbackSelection::default();
        }
    };
    let routes = CapabilityRegistry::new()
        .image_targets(&detected)
        .into_iter()
        .map(MenuRoute::Convert)
        .collect::<Vec<_>>();
    logger.line(format!(
        "fallback selection received files={} routes={}",
        paths.len(),
        routes.len()
    ));
    FallbackSelection { paths, routes }
}

fn routes_for_page(routes: &[MenuRoute], page: usize) -> Vec<MenuRoute> {
    routes
        .iter()
        .skip(page.saturating_mul(6))
        .take(6)
        .copied()
        .collect()
}

#[implement(IDropTarget)]
struct DropTarget {
    hwnd: HWND,
    logger: Arc<Logger>,
    jobs: Arc<Mutex<JobState>>,
    observation: Arc<Mutex<DropObservation>>,
    thread_id: u32,
    ui: Option<slint::Weak<RadialMenu>>,
    drag_over: Mutex<DragOverDiagnostics>,
    targets: Arc<Mutex<MenuTargets>>,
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
        let paths = extract_hdrop_paths(&data_object);
        let shift = shift_in_drag(key_state);
        let control = control_in_drag(key_state);
        let alt = alt_in_drag(key_state);
        match paths {
            Ok(paths)
                if !paths.is_empty()
                    && paths
                        .iter()
                        .all(|path| path.is_file() || (control && path.is_dir()))
                    && shift =>
            {
                TRAY_MENU_VISIBLE.store(false, Ordering::Release);
                let mut convert_all: Vec<MenuRoute> = Vec::new();
                let mut tools_all: Vec<MenuRoute> = Vec::new();
                let mut start_tools = false;
                let available = if control {
                    let mut actions = vec![
                        MenuRoute::Action(FileAction::CopyPath),
                        MenuRoute::Action(FileAction::Copy),
                        MenuRoute::Action(FileAction::Terminal),
                        MenuRoute::Action(FileAction::Move),
                        MenuRoute::Action(FileAction::Share),
                        MenuRoute::Action(FileAction::Shelf),
                        MenuRoute::Action(FileAction::Zip),
                        MenuRoute::Action(FileAction::Tar),
                    ];
                    if paths.len() == 1 && paths[0].is_file() {
                        actions.push(MenuRoute::Action(FileAction::Gzip));
                    }
                    actions
                } else {
                    let detected = match detect_paths(&paths) {
                        Ok(items) => items,
                        Err(error) => {
                            if let Ok(mut targets) = self.targets.lock() {
                                *targets = MenuTargets::default();
                            }
                            set_effect(effect, DROPEFFECT_NONE);
                            self.logger
                                .line(format!("DYNAMIC DragEnter detection failed: {error}"));
                            return Ok(());
                        }
                    };
                    for target in CapabilityRegistry::new().image_targets(&detected) {
                        if is_tool_target(target) {
                            tools_all.push(MenuRoute::Convert(target));
                        } else {
                            convert_all.push(MenuRoute::Convert(target));
                        }
                    }
                    // Shift alone starts on conversions; Alt held at entry starts
                    // on tools. If the preferred list is empty, use the other.
                    start_tools = if alt {
                        !tools_all.is_empty() || convert_all.is_empty()
                    } else {
                        convert_all.is_empty()
                    };
                    if start_tools {
                        tools_all.clone()
                    } else {
                        convert_all.clone()
                    }
                };
                // Keep all verified routes. The six-sector surface exposes them
                // in pages, switched with the mouse wheel while dragging.
                if available.len() > 6 {
                    self.logger.line(format!(
                        "{} conversion routes available; paging enabled",
                        available.len()
                    ));
                }
                if available.is_empty() {
                    if let Ok(mut targets) = self.targets.lock() {
                        *targets = MenuTargets::default();
                    }
                    set_effect(effect, DROPEFFECT_NONE);
                    self.logger
                        .line("DYNAMIC DragEnter found no implemented route for the dropped files");
                    return Ok(());
                }
                if let Ok(mut targets) = self.targets.lock() {
                    *targets = MenuTargets {
                        all: available.clone(),
                        visible: routes_for_page(&available, 0),
                        page: 0,
                        page_request_seen: MENU_PAGE_REQUEST.load(Ordering::Relaxed),
                        tool_mode: !control && start_tools,
                        convert_all,
                        tools_all,
                    };
                }
                if let Ok(mut observation) = self.observation.lock() {
                    observation.dynamic_drag_enter = true;
                    observation.confirmed_files = paths.len();
                    // Showing/repositioning a layered Slint window can cause
                    // Windows to emit a transient DragLeave followed by a
                    // fresh DragEnter for the same OLE session. A new valid
                    // DragEnter re-arms the observation instead of treating
                    // that transient leave as a terminal cancellation.
                    observation.drag_left = false;
                    observation.drop_received = false;
                }
                set_effect(effect, DROPEFFECT_COPY);
                let visible = routes_for_page(&available, 0);
                let labels: Vec<&'static str> =
                    visible.iter().map(|target| target.label()).collect();
                let (file_count, file_size) = summarize_paths(&paths);
                self.logger.line(format!(
                    "DYNAMIC DragEnter received files={} mode={} types={} MK_SHIFT=true ALT={} CTRL={} point=({}, {}) effect=COPY",
                    paths.len(),
                    if control { "ACTIONS" } else if start_tools { "TOOLS" } else { "CONVERT" },
                    labels.join(","),
                    alt,
                    control,
                    point.x,
                    point.y
                ));
                // Do not wait for the polling timer here. During a fast drag,
                // mouse-up can arrive before the next 20 ms tick and the user
                // would never see the confirmed menu.
                unsafe { show_slint_menu(self.hwnd, &self.logger) };
                if let Some(ui) = &self.ui {
                    let ui = ui.clone();
                    let _ = ui.upgrade_in_event_loop(move |ui| {
                        apply_radial_geometry(&ui, &labels);
                        ui.set_file_count(SharedString::from(file_count));
                        ui.set_file_size(SharedString::from(file_size));
                        ui.set_status_visible(false);
                        ui.set_can_cancel(false);
                        ui.set_progress(0.0);
                        ui.set_menu_visible(true);
                        ui.set_status(SharedString::from("Drop a file here"));
                    });
                }
                notify_main_thread(HYBRID_MESSAGE);
            }
            Ok(paths) => {
                if let Ok(mut targets) = self.targets.lock() {
                    *targets = MenuTargets::default();
                }
                set_effect(effect, DROPEFFECT_NONE);
                self.logger.line(format!(
                    "DragEnter rejected files={} MK_SHIFT={} point=({}, {}) effect=NONE",
                    paths.len(),
                    shift,
                    point.x,
                    point.y
                ));
            }
            Err(error) => {
                if let Ok(mut targets) = self.targets.lock() {
                    *targets = MenuTargets::default();
                }
                set_effect(effect, DROPEFFECT_NONE);
                self.logger.line(format!(
                    "DragEnter without CF_HDROP point=({}, {}) error={}",
                    point.x,
                    point.y,
                    error_text(&error)
                ));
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
        let shift = shift_in_drag(key_state);
        let control = control_in_drag(key_state);
        let alt = alt_in_drag(key_state);
        let (targets, page_changed, page, page_count, tool_mode) =
            if let Ok(mut menu) = self.targets.lock() {
                let requested = MENU_PAGE_REQUEST.load(Ordering::Relaxed);
                // Alt pressed/released mid-drag swaps tools <-> conversions.
                let mut page_changed = menu.sync_mode(alt);
                if requested != menu.page_request_seen && !menu.all.is_empty() {
                    let max_page = menu.all.len().saturating_sub(1) / 6;
                    let delta = requested.saturating_sub(menu.page_request_seen);
                    let next = (menu.page as isize + delta).clamp(0, max_page as isize) as usize;
                    page_changed = page_changed || next != menu.page;
                    menu.page = next;
                    menu.page_request_seen = requested;
                    menu.visible = routes_for_page(&menu.all, menu.page);
                }
                (
                    menu.visible.clone(),
                    page_changed,
                    menu.page,
                    menu.all.len().saturating_add(5) / 6,
                    menu.tool_mode,
                )
            } else {
                (Vec::new(), false, 0, 0, false)
            };
        let action_mode = targets
            .first()
            .is_some_and(|route| matches!(route, MenuRoute::Action(_)));
        let active = shift && (!action_mode || control);
        let target_index = if active {
            target_from_screen(self.hwnd, *point, &targets).unwrap_or(-1)
        } else {
            -1
        };
        let changed = if let Ok(mut diagnostics) = self.drag_over.lock() {
            let changed =
                diagnostics.shift != Some(shift) || diagnostics.target != Some(target_index);
            diagnostics.shift = Some(shift);
            diagnostics.target = Some(target_index);
            changed
        } else {
            true
        };

        if active {
            set_effect(effect, DROPEFFECT_COPY);
        } else {
            set_effect(effect, DROPEFFECT_NONE);
        }

        if changed || page_changed {
            if let Some(ui) = &self.ui {
                let ui = ui.clone();
                let labels = targets
                    .iter()
                    .map(|route| route.label())
                    .collect::<Vec<_>>();
                let _ = ui.upgrade_in_event_loop(move |ui| {
                    if page_changed {
                        apply_radial_geometry(&ui, &labels);
                    }
                    if active {
                        ui.set_hovered(target_index);
                    } else {
                        ui.set_menu_visible(false);
                        ui.set_hovered(-1);
                    }
                });
            }
            self.logger.line(format!(
                "DragOver state changed MK_SHIFT={} ALT={} CTRL={} mode={} target={} point=({}, {}) effect={}",
                shift,
                alt,
                control,
                if action_mode { "ACTIONS" } else if tool_mode { "TOOLS" } else { "CONVERT" },
                target_index,
                point.x,
                point.y,
                if active { "COPY" } else { "NONE" }
            ));
            if page_changed {
                self.logger.line(format!(
                    "menu page changed page={}/{}",
                    page + 1,
                    page_count
                ));
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        TRAY_MENU_VISIBLE.store(false, Ordering::Release);
        if let Ok(mut targets) = self.targets.lock() {
            *targets = MenuTargets::default();
        }
        if let Ok(mut observation) = self.observation.lock() {
            observation.drag_left = true;
        }
        if let Some(ui) = &self.ui {
            let ui = ui.clone();
            let _ = ui.upgrade_in_event_loop(|ui| {
                ui.set_menu_visible(false);
                ui.set_hovered(-1);
            });
        }
        self.logger.line("DragLeave");
        notify_main_thread(HYBRID_MESSAGE);
        Ok(())
    }

    fn Drop(
        &self,
        data_object: Ref<IDataObject>,
        key_state: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let paths = extract_hdrop_paths(&data_object);
        let shift = shift_in_drag(key_state);
        let target_state = self
            .targets
            .lock()
            .map(|mut value| {
                // Apply a last-moment Alt change before resolving the sector.
                value.sync_mode(alt_in_drag(key_state));
                value.clone()
            })
            .unwrap_or_default();
        let targets = target_state.visible;
        let action_mode = targets
            .first()
            .is_some_and(|route| matches!(route, MenuRoute::Action(_)));
        let control = control_in_drag(key_state);
        let alt = alt_in_drag(key_state);
        let target = target_from_screen(self.hwnd, *point, &targets);
        if let Ok(mut current) = self.targets.lock() {
            *current = MenuTargets::default();
        }
        if let Some(ui) = &self.ui {
            let ui = ui.clone();
            let _ = ui.upgrade_in_event_loop(|ui| {
                ui.set_menu_visible(false);
                ui.set_hovered(-1);
            });
        }
        match paths {
            Ok(paths)
                if shift
                    && (!action_mode || control)
                    && target.is_some()
                    && !paths.is_empty()
                    && paths
                        .iter()
                        .all(|path| path.is_file() || (action_mode && path.is_dir())) =>
            {
                TRAY_MENU_VISIBLE.store(false, Ordering::Release);
                set_effect(effect, DROPEFFECT_COPY);
                let route_index = target.expect("checked above") as usize;
                let route = targets[route_index];
                self.logger.line(format!(
                    "Drop confirmed files={} route={} MK_SHIFT=true ALT={} CTRL={} effect=COPY",
                    paths.len(),
                    route.label(),
                    alt,
                    control
                ));
                if let Ok(mut observation) = self.observation.lock() {
                    observation.drop_received = true;
                }
                if let MenuRoute::Convert(ImageTarget::OrganizePdf) = route {
                    queue_order(paths.clone(), ImageTarget::OrganizePdf);
                    self.logger.line(format!(
                        "PDF organize request queued files={} effect=COPY",
                        paths.len()
                    ));
                    notify_main_thread(HYBRID_MESSAGE);
                    return Ok(());
                }
                if let MenuRoute::Convert(ImageTarget::VideoJoin) = route {
                    queue_order(paths.clone(), ImageTarget::VideoJoin);
                    self.logger.line(format!(
                        "Video join order request queued files={} effect=COPY",
                        paths.len()
                    ));
                    notify_main_thread(HYBRID_MESSAGE);
                    return Ok(());
                }
                if let MenuRoute::Action(FileAction::Shelf) = route {
                    queue_shelf(paths.clone());
                    self.logger.line(format!(
                        "Shelf request queued files={} effect=COPY",
                        paths.len()
                    ));
                    notify_main_thread(HYBRID_MESSAGE);
                    return Ok(());
                }
                if let MenuRoute::Convert(target) = route {
                    if needs_media_tool_editor(target) {
                        queue_media_tool(paths.clone(), target);
                        self.logger.line(format!(
                            "Media tool request queued target={} files={} effect=COPY",
                            target.label(),
                            paths.len()
                        ));
                        notify_main_thread(HYBRID_MESSAGE);
                        return Ok(());
                    }
                    if needs_image_tool_editor(target) {
                        queue_image_tool(paths.clone(), target);
                        self.logger.line(format!(
                            "Image tool request queued target={} files={} effect=COPY",
                            target.label(),
                            paths.len()
                        ));
                        notify_main_thread(HYBRID_MESSAGE);
                        return Ok(());
                    }
                }
                let job = match begin_job(&self.jobs, route.label()) {
                    Ok(job) => job,
                    Err(error) => {
                        self.logger.line(format!("Drop rejected: {error}"));
                        set_effect(effect, DROPEFFECT_NONE);
                        return Ok(());
                    }
                };
                if let Some(ui) = &self.ui {
                    publish_job_status(
                        ui,
                        "Preparing job",
                        0.0,
                        format!("{} file(s)", paths.len()),
                        true,
                    );
                }
                let logger = Arc::clone(&self.logger);
                match route {
                    MenuRoute::Convert(target) => {
                        if let Some(ui) = &self.ui {
                            spawn_conversion_job(
                                ui.clone(),
                                Arc::clone(&logger),
                                Arc::clone(&self.jobs),
                                job,
                                paths,
                                target,
                            );
                        } else {
                            finish_job(&self.jobs, &job, "Failed", 0);
                            self.logger.line("conversion job has no UI owner");
                        }
                    }
                    MenuRoute::Action(action) => {
                        if matches!(action, FileAction::Zip | FileAction::Tar | FileAction::Gzip) {
                            if let Some(ui) = &self.ui {
                                spawn_archive_job(
                                    ui.clone(),
                                    Arc::clone(&self.logger),
                                    Arc::clone(&self.jobs),
                                    job,
                                    action,
                                    paths.clone(),
                                );
                            } else {
                                finish_job(&self.jobs, &job, "Failed", 0);
                                self.logger.line("archive job has no UI owner");
                            }
                        } else {
                            let result = match action {
                                FileAction::CopyPath => file_actions::copy_paths_as_text(&paths),
                                FileAction::Copy => file_actions::copy_paths_as_files(&paths),
                                FileAction::Terminal => file_actions::open_terminal(&paths),
                                FileAction::Move => {
                                    file_actions::move_paths_with_picker(self.hwnd, &paths)
                                }
                                FileAction::Share => file_actions::share_paths(self.hwnd, &paths),
                                FileAction::Shelf => unreachable!(),
                                FileAction::Zip | FileAction::Tar | FileAction::Gzip => {
                                    unreachable!()
                                }
                            };
                            match result {
                                Ok(()) => {
                                    finish_job(&self.jobs, &job, "Done", paths.len());
                                    logger.line(format!(
                                        "Action completed action={} files={}",
                                        action.label(),
                                        paths.len()
                                    ));
                                    if let Some(ui) = &self.ui {
                                        publish_job_finished(
                                            ui,
                                            "Done",
                                            format!("{} completed", action.label()),
                                            1.0,
                                        );
                                    }
                                }
                                Err(error) => {
                                    finish_job(&self.jobs, &job, "Failed", 0);
                                    logger.line(format!(
                                        "Action failed action={} error={error}",
                                        action.label()
                                    ));
                                    if let Some(ui) = &self.ui {
                                        publish_job_finished(ui, "Failed", error, 1.0);
                                    }
                                }
                            }
                        }
                    }
                }
                unsafe {
                    let _ = PostThreadMessageW(
                        self.thread_id,
                        HYBRID_DROP_MESSAGE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            Ok(paths) => {
                set_effect(effect, DROPEFFECT_NONE);
                self.logger.line(format!(
                    "Drop rejected files={} route={} MK_SHIFT={} CTRL={} effect=NONE",
                    paths.len(),
                    target
                        .and_then(|index| targets.get(index as usize).map(|route| route.label()))
                        .unwrap_or("outside-menu"),
                    shift,
                    control
                ));
            }
            Err(error) => {
                set_effect(effect, DROPEFFECT_NONE);
                self.logger.line(format!(
                    "Drop rejected: no CF_HDROP MK_SHIFT={} error={}",
                    shift,
                    error_text(&error)
                ));
            }
        }
        Ok(())
    }
}

fn set_effect(effect: *mut DROPEFFECT, value: DROPEFFECT) {
    if !effect.is_null() {
        unsafe { *effect = value };
    }
}

fn apply_radial_geometry(ui: &RadialMenu, labels: &[&str]) {
    let segments = build_radial_segments(labels.len().min(6), default_radial_config());
    ui.set_segment_count(segments.len() as i32);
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

fn publish_job_status(
    ui: &slint::Weak<RadialMenu>,
    status: impl Into<String>,
    progress: f32,
    detail: impl Into<String>,
    can_cancel: bool,
) {
    let status = status.into();
    let detail = detail.into();
    let progress = progress.clamp(0.0, 1.0);
    let _ = ui.upgrade_in_event_loop(move |ui| {
        let _ = ui.show();
        ui.set_menu_visible(false);
        ui.set_status_visible(true);
        ui.set_status(SharedString::from(status));
        ui.set_progress(progress);
        ui.set_file_count(SharedString::from(detail));
        ui.set_can_cancel(can_cancel);
        ui.set_can_reveal(false);
        ui.set_can_retry(false);
    });
}

fn publish_job_finished(
    ui: &slint::Weak<RadialMenu>,
    status: impl Into<String>,
    detail: impl Into<String>,
    progress: f32,
) {
    let status = status.into();
    let detail = detail.into();
    let can_reveal = status == "Done" && last_output_exists();
    let can_retry = status == "Failed" && take_retry_request().is_some();
    let _ = ui.upgrade_in_event_loop(move |ui| {
        let _ = ui.show();
        ui.set_menu_visible(false);
        ui.set_status_visible(true);
        ui.set_status(SharedString::from(status));
        ui.set_progress(progress.clamp(0.0, 1.0));
        ui.set_file_count(SharedString::from(detail));
        ui.set_can_cancel(false);
        ui.set_can_reveal(can_reveal);
        ui.set_can_retry(can_retry);
    });
}

fn spawn_conversion_job(
    ui: slint::Weak<RadialMenu>,
    logger: Arc<Logger>,
    jobs: Arc<Mutex<JobState>>,
    job: JobHandle,
    paths: Vec<PathBuf>,
    target: ImageTarget,
) {
    remember_retry_request(&paths, target);
    std::thread::spawn(move || {
        clear_last_output();
        let total = paths.len().max(1);
        publish_job_status(
            &ui,
            format!("Converting to {}", target.label()),
            0.0,
            format!("0 / {} files", paths.len()),
            true,
        );
        let mut outputs = Vec::new();
        let mut failures = 0usize;

        if target == ImageTarget::VideoJoin && paths.len() > 1 {
            if job_is_cancelled(&job) {
                finish_job(&jobs, &job, "Cancelled", 0);
                publish_job_finished(&ui, "Cancelled", "No output was created", 0.0);
                return;
            }
            match tanjerin_dragdrop_spike::media_conversion::join_videos_to_sibling(
                &paths, "joined",
            ) {
                Ok(output) => {
                    remember_output(&output);
                    logger.line(format!(
                        "Joined videos files={} output={}",
                        paths.len(),
                        file_name(&output)
                    ));
                    outputs.push(output);
                }
                Err(error) => {
                    failures = 1;
                    logger.line(format!("Video join failed error={error}"));
                }
            }
        } else if target == ImageTarget::VideoSplit && paths.len() == 1 {
            if job_is_cancelled(&job) {
                finish_job(&jobs, &job, "Cancelled", 0);
                publish_job_finished(&ui, "Cancelled", "No output was created", 0.0);
                return;
            }
            match tanjerin_dragdrop_spike::media_conversion::split_video_to_sibling(
                &paths[0], "split",
            ) {
                Ok(output) => {
                    logger.line(format!(
                        "Split video output_folder={}",
                        output
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("folder")
                    ));
                    remember_output(&output);
                    outputs.push(output);
                }
                Err(error) => {
                    failures = 1;
                    logger.line(format!("Video split failed error={error}"));
                }
            }
        } else if target == ImageTarget::Collage && paths.len() > 1 {
            if job_is_cancelled(&job) {
                finish_job(&jobs, &job, "Cancelled", 0);
                publish_job_finished(&ui, "Cancelled", "No output was created", 0.0);
                return;
            }
            match tanjerin_dragdrop_spike::image_tools::create_collage_to_sibling(&paths, "collage")
            {
                Ok(output) => {
                    remember_output(&output);
                    logger.line(format!(
                        "Created collage files={} output={}",
                        paths.len(),
                        file_name(&output)
                    ));
                    outputs.push(output);
                }
                Err(error) => {
                    failures = 1;
                    logger.line(format!("Collage failed error={error}"));
                }
            }
        } else if target == ImageTarget::MergePdf && paths.len() > 1 {
            if job_is_cancelled(&job) {
                finish_job(&jobs, &job, "Cancelled", 0);
                publish_job_finished(&ui, "Cancelled", "No output was created", 0.0);
                return;
            }
            match tanjerin_dragdrop_spike::pdf_conversion::merge_pdfs_to_sibling(&paths, "merged") {
                Ok(output) => {
                    remember_output(&output);
                    logger.line(format!(
                        "Merged PDFs files={} output={}",
                        paths.len(),
                        file_name(&output)
                    ));
                    outputs.push(output);
                }
                Err(error) => {
                    failures = 1;
                    logger.line(format!("PDF merge failed error={error}"));
                }
            }
        } else if target == ImageTarget::Pdf
            && paths.len() > 1
            && paths.iter().all(|path| image::open(path).is_ok())
        {
            if job_is_cancelled(&job) {
                finish_job(&jobs, &job, "Cancelled", 0);
                publish_job_finished(&ui, "Cancelled", "No output was created", 0.0);
                return;
            }
            match tanjerin_dragdrop_spike::image_conversion::convert_images_to_pdf(
                &paths,
                "converted",
            ) {
                Ok(output) => {
                    remember_output(&output);
                    logger.line(format!(
                        "Converted batch files={} output={} format=PDF",
                        paths.len(),
                        file_name(&output)
                    ));
                    outputs.push(output);
                }
                Err(error) => {
                    failures = 1;
                    logger.line(format!("Batch PDF conversion failed error={error}"));
                }
            }
        } else {
            for (index, path) in paths.iter().enumerate() {
                if job_is_cancelled(&job) {
                    finish_job(&jobs, &job, "Cancelled", outputs.len());
                    publish_job_finished(
                        &ui,
                        "Cancelled",
                        format!("{} output(s) kept; source files unchanged", outputs.len()),
                        index as f32 / total as f32,
                    );
                    return;
                }
                match convert_to_sibling(path, target, "converted") {
                    Ok(output) => {
                        remember_output(&output);
                        logger.line(format!(
                            "Converted source={} output={} format={}",
                            file_name(path),
                            file_name(&output),
                            target.label()
                        ));
                        outputs.push(output);
                    }
                    Err(error) => {
                        failures = failures.saturating_add(1);
                        logger.line(format!(
                            "Conversion failed source={} error={error}",
                            file_name(path)
                        ));
                    }
                }
                publish_job_status(
                    &ui,
                    format!("Converting to {}", target.label()),
                    (index + 1) as f32 / total as f32,
                    format!("{} / {} files", index + 1, paths.len()),
                    true,
                );
            }
        }

        if failures == 0 {
            finish_job(&jobs, &job, "Done", outputs.len());
            publish_job_finished(
                &ui,
                "Done",
                format!("{} output(s); originals unchanged", outputs.len()),
                1.0,
            );
        } else {
            finish_job(&jobs, &job, "Failed", outputs.len());
            publish_job_finished(
                &ui,
                "Failed",
                format!("{} succeeded, {} failed", outputs.len(), failures),
                1.0,
            );
        }
    });
}

fn spawn_parameterized_media_job(
    ui: slint::Weak<RadialMenu>,
    logger: Arc<Logger>,
    jobs: Arc<Mutex<JobState>>,
    job: JobHandle,
    request: ParameterizedMediaJob,
) {
    std::thread::spawn(move || {
        clear_last_output();
        let ParameterizedMediaJob {
            paths,
            target,
            start_seconds,
            duration_seconds,
            speed,
            fourth_value,
            fifth_value,
            video_redact_regions,
        } = request;
        publish_job_status(
            &ui,
            format!("Preparing {}", target.label()),
            0.0,
            format!("0 / {} files", paths.len()),
            true,
        );
        let total = paths.len().max(1);
        let mut outputs = Vec::new();
        let mut failures = 0usize;
        if target == ImageTarget::Collage {
            if job_is_cancelled(&job) {
                finish_job(&jobs, &job, "Cancelled", 0);
                publish_job_finished(&ui, "Cancelled", "Collage cancelled", 0.0);
                return;
            }
            match tanjerin_dragdrop_spike::image_tools::create_collage_with_layout_to_sibling(
                &paths,
                start_seconds,
                duration_seconds,
                speed,
                fourth_value,
                fifth_value,
                "collage",
            ) {
                Ok(output) => {
                    remember_output(&output);
                    logger.line(format!(
                        "Parameterized collage files={} output={}",
                        paths.len(),
                        file_name(&output)
                    ));
                    outputs.push(output);
                }
                Err(error) => {
                    failures = 1;
                    logger.line(format!("Parameterized collage failed error={error}"));
                }
            }
            if failures == 0 {
                finish_job(&jobs, &job, "Done", 1);
                publish_job_finished(&ui, "Done", "Collage created; originals unchanged", 1.0);
            } else {
                finish_job(&jobs, &job, "Failed", 0);
                publish_job_finished(&ui, "Failed", "Could not create collage", 1.0);
            }
            return;
        }
        for (index, path) in paths.iter().enumerate() {
            if job_is_cancelled(&job) {
                finish_job(&jobs, &job, "Cancelled", outputs.len());
                publish_job_finished(
                    &ui,
                    "Cancelled",
                    format!("{} output(s) kept; source files unchanged", outputs.len()),
                    index as f32 / total as f32,
                );
                return;
            }
            let result = if let Some(regions) = video_redact_regions.as_deref() {
                tanjerin_dragdrop_spike::media_conversion::redact_video_regions_to_sibling(
                    path, regions, "edited",
                )
            } else {
                tanjerin_dragdrop_spike::media_conversion::convert_parameterized_to_sibling(
                    path,
                    target,
                    "edited",
                    start_seconds,
                    duration_seconds,
                    speed,
                    fourth_value,
                )
            };
            match result {
                Ok(output) => {
                    remember_output(&output);
                    logger.line(format!(
                        "Parameterized media source={} output={} target={}",
                        file_name(path),
                        file_name(&output),
                        target.label()
                    ));
                    outputs.push(output);
                }
                Err(error) => {
                    failures = failures.saturating_add(1);
                    logger.line(format!(
                        "Parameterized media failed source={} error={error}",
                        file_name(path)
                    ));
                }
            }
            publish_job_status(
                &ui,
                format!("Processing {}", target.label()),
                (index + 1) as f32 / total as f32,
                format!("{} / {} files", index + 1, paths.len()),
                true,
            );
        }
        if failures == 0 {
            finish_job(&jobs, &job, "Done", outputs.len());
            publish_job_finished(
                &ui,
                "Done",
                format!("{} output(s); originals unchanged", outputs.len()),
                1.0,
            );
        } else {
            finish_job(&jobs, &job, "Failed", outputs.len());
            publish_job_finished(
                &ui,
                "Failed",
                format!("{} succeeded, {} failed", outputs.len(), failures),
                1.0,
            );
        }
    });
}

fn spawn_parameterized_image_job(
    ui: slint::Weak<RadialMenu>,
    logger: Arc<Logger>,
    jobs: Arc<Mutex<JobState>>,
    job: JobHandle,
    request: ParameterizedMediaJob,
) {
    std::thread::spawn(move || {
        clear_last_output();
        let ParameterizedMediaJob {
            paths,
            target,
            start_seconds,
            duration_seconds,
            speed,
            fourth_value,
            fifth_value,
            video_redact_regions: _,
        } = request;
        publish_job_status(
            &ui,
            format!("Preparing {}", target.label()),
            0.0,
            format!("0 / {} files", paths.len()),
            true,
        );
        let total = paths.len().max(1);
        let mut outputs = Vec::new();
        let mut failures = 0usize;
        if target == ImageTarget::Collage {
            if job_is_cancelled(&job) {
                finish_job(&jobs, &job, "Cancelled", 0);
                publish_job_finished(&ui, "Cancelled", "Collage cancelled", 0.0);
                return;
            }
            match tanjerin_dragdrop_spike::image_tools::create_collage_with_layout_to_sibling(
                &paths,
                start_seconds,
                duration_seconds,
                speed,
                fourth_value,
                fifth_value,
                "collage",
            ) {
                Ok(output) => {
                    remember_output(&output);
                    logger.line(format!(
                        "Parameterized collage files={} output={}",
                        paths.len(),
                        file_name(&output)
                    ));
                    outputs.push(output);
                }
                Err(error) => {
                    failures = 1;
                    logger.line(format!("Parameterized collage failed error={error}"));
                }
            }
            if failures == 0 {
                finish_job(&jobs, &job, "Done", 1);
                publish_job_finished(&ui, "Done", "Collage created; originals unchanged", 1.0);
            } else {
                finish_job(&jobs, &job, "Failed", 0);
                publish_job_finished(&ui, "Failed", "Could not create collage", 1.0);
            }
            return;
        }
        for (index, path) in paths.iter().enumerate() {
            if job_is_cancelled(&job) {
                finish_job(&jobs, &job, "Cancelled", outputs.len());
                publish_job_finished(
                    &ui,
                    "Cancelled",
                    format!("{} output(s) kept; source files unchanged", outputs.len()),
                    index as f32 / total as f32,
                );
                return;
            }
            let result = match target {
                ImageTarget::Crop => {
                    tanjerin_dragdrop_spike::image_tools::crop_region_with_aspect_to_sibling(
                        path,
                        start_seconds,
                        duration_seconds,
                        speed,
                        fourth_value,
                        fifth_value,
                        "cropped",
                    )
                }
                ImageTarget::Redact => {
                    tanjerin_dragdrop_spike::image_tools::redact_region_with_mode_to_sibling(
                        path,
                        start_seconds,
                        duration_seconds,
                        speed,
                        fourth_value,
                        fifth_value,
                        "redacted",
                    )
                }
                ImageTarget::Compress => {
                    tanjerin_dragdrop_spike::image_tools::compress_with_parameters_to_sibling(
                        path,
                        start_seconds,
                        duration_seconds,
                        speed,
                        fourth_value,
                        "compressed",
                    )
                }
                ImageTarget::CompressPdf => {
                    tanjerin_dragdrop_spike::pdf_conversion::compress_pdf_with_mode_to_sibling(
                        path,
                        start_seconds,
                        "compressed",
                    )
                }
                ImageTarget::Edit => {
                    tanjerin_dragdrop_spike::image_tools::edit_with_transform_to_sibling(
                        path,
                        start_seconds,
                        duration_seconds,
                        speed,
                        fourth_value,
                        fifth_value,
                        "edited",
                    )
                }
                ImageTarget::Background => {
                    tanjerin_dragdrop_spike::image_tools::add_background_with_mode_to_sibling(
                        path,
                        start_seconds,
                        duration_seconds,
                        speed,
                        fourth_value,
                        fifth_value,
                        "background",
                    )
                }
                ImageTarget::Annotate => {
                    tanjerin_dragdrop_spike::image_tools::annotate_with_mode_to_sibling(
                        path,
                        start_seconds,
                        duration_seconds,
                        speed,
                        fourth_value,
                        fifth_value,
                        "annotated",
                    )
                }
                _ => Err("this image tool does not accept parameters".to_string()),
            };
            match result {
                Ok(output) => {
                    remember_output(&output);
                    logger.line(format!(
                        "Parameterized image source={} output={} target={}",
                        file_name(path),
                        file_name(&output),
                        target.label()
                    ));
                    outputs.push(output);
                }
                Err(error) => {
                    failures = failures.saturating_add(1);
                    logger.line(format!(
                        "Parameterized image failed source={} error={error}",
                        file_name(path)
                    ));
                }
            }
            publish_job_status(
                &ui,
                format!("Processing {}", target.label()),
                (index + 1) as f32 / total as f32,
                format!("{} / {} files", index + 1, paths.len()),
                true,
            );
        }
        if failures == 0 {
            finish_job(&jobs, &job, "Done", outputs.len());
            publish_job_finished(
                &ui,
                "Done",
                format!("{} output(s); originals unchanged", outputs.len()),
                1.0,
            );
        } else {
            finish_job(&jobs, &job, "Failed", outputs.len());
            publish_job_finished(
                &ui,
                "Failed",
                format!("{} succeeded, {} failed", outputs.len(), failures),
                1.0,
            );
        }
    });
}

fn spawn_metadata_image_job(
    ui: slint::Weak<RadialMenu>,
    logger: Arc<Logger>,
    jobs: Arc<Mutex<JobState>>,
    job: JobHandle,
    request: MetadataJob,
) {
    std::thread::spawn(move || {
        clear_last_output();
        let MetadataJob {
            paths,
            title,
            author,
            comment,
        } = request;
        publish_job_status(
            &ui,
            "Writing metadata",
            0.0,
            format!("0 / {} files", paths.len()),
            true,
        );
        let total = paths.len().max(1);
        let mut outputs = Vec::new();
        let mut failures = 0usize;
        for (index, path) in paths.iter().enumerate() {
            if job_is_cancelled(&job) {
                finish_job(&jobs, &job, "Cancelled", outputs.len());
                publish_job_finished(
                    &ui,
                    "Cancelled",
                    format!("{} output(s) kept; source files unchanged", outputs.len()),
                    index as f32 / total as f32,
                );
                return;
            }
            let result =
                match tanjerin_dragdrop_spike::detection::detect_path(path).map(|item| item.kind) {
                    Ok(tanjerin_dragdrop_spike::detection::FileKind::Pdf) => {
                        tanjerin_dragdrop_spike::pdf_conversion::edit_pdf_metadata_to_sibling(
                            path, &title, &author, &comment, "metadata",
                        )
                    }
                    Ok(tanjerin_dragdrop_spike::detection::FileKind::Png) => {
                        tanjerin_dragdrop_spike::image_tools::edit_png_metadata_to_sibling(
                            path, &title, &author, &comment, "metadata",
                        )
                    }
                    Ok(_) => Err("metadata editing supports PNG and PDF files".to_string()),
                    Err(error) => Err(format!("could not inspect source: {error}")),
                };
            match result {
                Ok(output) => {
                    remember_output(&output);
                    logger.line(format!(
                        "metadata source={} output={}",
                        file_name(path),
                        file_name(&output)
                    ));
                    outputs.push(output);
                }
                Err(error) => {
                    failures = failures.saturating_add(1);
                    logger.line(format!(
                        "metadata failed source={} error={error}",
                        file_name(path)
                    ));
                }
            }
            publish_job_status(
                &ui,
                "Writing metadata",
                (index + 1) as f32 / total as f32,
                format!("{} / {} files", index + 1, paths.len()),
                true,
            );
        }
        if failures == 0 {
            finish_job(&jobs, &job, "Done", outputs.len());
            publish_job_finished(
                &ui,
                "Done",
                format!(
                    "{} metadata copy/copies created; originals unchanged",
                    outputs.len()
                ),
                1.0,
            );
        } else {
            finish_job(&jobs, &job, "Failed", outputs.len());
            publish_job_finished(
                &ui,
                "Failed",
                format!("{} succeeded, {} failed", outputs.len(), failures),
                1.0,
            );
        }
    });
}

fn spawn_multi_redact_image_job(
    ui: slint::Weak<RadialMenu>,
    logger: Arc<Logger>,
    jobs: Arc<Mutex<JobState>>,
    job: JobHandle,
    request: MultiRedactJob,
) {
    std::thread::spawn(move || {
        clear_last_output();
        let MultiRedactJob {
            paths,
            regions,
            mode,
        } = request;
        publish_job_status(
            &ui,
            "Redacting image masks",
            0.0,
            format!("0 / {} files", paths.len()),
            true,
        );
        let total = paths.len().max(1);
        let mut outputs = Vec::new();
        let mut failures = 0usize;
        for (index, path) in paths.iter().enumerate() {
            if job_is_cancelled(&job) {
                finish_job(&jobs, &job, "Cancelled", outputs.len());
                publish_job_finished(
                    &ui,
                    "Cancelled",
                    format!("{} output(s) kept; source files unchanged", outputs.len()),
                    index as f32 / total as f32,
                );
                return;
            }
            match tanjerin_dragdrop_spike::image_tools::redact_regions_with_mode_to_sibling(
                path, &regions, mode, "redacted",
            ) {
                Ok(output) => {
                    remember_output(&output);
                    logger.line(format!(
                        "Image masks source={} output={} masks={}",
                        file_name(path),
                        file_name(&output),
                        regions.len()
                    ));
                    outputs.push(output);
                }
                Err(error) => {
                    failures = failures.saturating_add(1);
                    logger.line(format!(
                        "Image masks failed source={} error={error}",
                        file_name(path)
                    ));
                }
            }
            publish_job_status(
                &ui,
                "Redacting image masks",
                (index + 1) as f32 / total as f32,
                format!("{} / {} files", index + 1, paths.len()),
                true,
            );
        }
        if failures == 0 {
            finish_job(&jobs, &job, "Done", outputs.len());
            publish_job_finished(
                &ui,
                "Done",
                format!(
                    "{} output(s); {} masks baked into pixels",
                    outputs.len(),
                    regions.len()
                ),
                1.0,
            );
        } else {
            finish_job(&jobs, &job, "Failed", outputs.len());
            publish_job_finished(
                &ui,
                "Failed",
                format!("{} succeeded, {} failed", outputs.len(), failures),
                1.0,
            );
        }
    });
}

fn spawn_pdf_organize_job(
    ui: slint::Weak<RadialMenu>,
    logger: Arc<Logger>,
    jobs: Arc<Mutex<JobState>>,
    job: JobHandle,
    source: PathBuf,
    order: Vec<PdfPageSpec>,
) {
    std::thread::spawn(move || {
        publish_job_status(
            &ui,
            "Organizing PDF",
            0.0,
            format!("{} page position(s)", order.len()),
            true,
        );
        if job_is_cancelled(&job) {
            finish_job(&jobs, &job, "Cancelled", 0);
            publish_job_finished(&ui, "Cancelled", "No output was created", 0.0);
            return;
        }
        match tanjerin_dragdrop_spike::pdf_conversion::organize_pdf_with_specs_to_sibling(
            &source,
            &order,
            "organized",
        ) {
            Ok(output) => {
                remember_output(&output);
                finish_job(&jobs, &job, "Done", 1);
                logger.line(format!(
                    "Organized PDF pages={} output={}",
                    order.len(),
                    file_name(&output)
                ));
                publish_job_finished(&ui, "Done", "PDF copy created", 1.0);
            }
            Err(error) => {
                finish_job(&jobs, &job, "Failed", 0);
                logger.line(format!("PDF organize failed error={error}"));
                publish_job_finished(&ui, "Failed", error, 1.0);
            }
        }
    });
}

fn spawn_archive_job(
    ui: slint::Weak<RadialMenu>,
    logger: Arc<Logger>,
    jobs: Arc<Mutex<JobState>>,
    job: JobHandle,
    action: FileAction,
    paths: Vec<PathBuf>,
) {
    std::thread::spawn(move || {
        publish_job_status(
            &ui,
            format!("Creating {}", action.label()),
            0.15,
            "Preparing archive".to_string(),
            true,
        );
        if job_is_cancelled(&job) {
            finish_job(&jobs, &job, "Cancelled", 0);
            publish_job_finished(&ui, "Cancelled", "No archive was created", 0.0);
            return;
        }
        let result = match action {
            FileAction::Zip => tanjerin_dragdrop_spike::archive_tools::pack_zip(&paths, "archive"),
            FileAction::Tar => tanjerin_dragdrop_spike::archive_tools::pack_tar(&paths, "archive"),
            FileAction::Gzip => {
                tanjerin_dragdrop_spike::archive_tools::pack_gzip(&paths, "archive")
            }
            _ => Err("not an archive action".to_string()),
        };
        match result {
            Ok(output) => {
                remember_output(&output);
                logger.line(format!(
                    "Archive created action={} output={}",
                    action.label(),
                    file_name(&output)
                ));
                finish_job(&jobs, &job, "Done", 1);
                publish_job_finished(
                    &ui,
                    "Done",
                    format!("{} created; originals unchanged", file_name(&output)),
                    1.0,
                );
            }
            Err(error) => {
                logger.line(format!(
                    "Archive failed action={} error={error}",
                    action.label()
                ));
                finish_job(&jobs, &job, "Failed", 0);
                publish_job_finished(&ui, "Failed", error, 1.0);
            }
        }
    });
}

fn target_from_screen(hwnd: HWND, point: POINTL, targets: &[MenuRoute]) -> Option<i32> {
    if targets.is_empty() {
        return None;
    }
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return None;
    }
    let x = point.x - rect.left - OVERLAY_SIZE / 2;
    let y = point.y - rect.top - OVERLAY_SIZE / 2;
    let radius = ((x * x + y * y) as f64).sqrt();
    let angle = (y as f64).atan2(x as f64).to_degrees();
    let count = targets.len().min(6);
    let index = radial_segment_index(angle, radius, count, default_radial_config());
    if index < 0 {
        return None;
    }
    targets.get(index as usize)?;
    Some(index)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file")
        .to_string()
}

fn overlay_position(point: POINT) -> (i32, i32) {
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
        return (point.x - OVERLAY_SIZE / 2, point.y - OVERLAY_SIZE / 2);
    }
    let work = info.rcWork;
    (
        (point.x - OVERLAY_SIZE / 2)
            .min(work.right - OVERLAY_SIZE)
            .max(work.left),
        (point.y - OVERLAY_SIZE / 2)
            .min(work.bottom - OVERLAY_SIZE)
            .max(work.top),
    )
}

unsafe extern "system" fn overlay_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_NCHITTEST => LRESULT(1),
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut paint);
            let background = CreateSolidBrush(COLORREF(0x00192711));
            FillRect(hdc, &paint.rcPaint, background);
            let _ = DeleteObject(background.into());

            let pen = CreatePen(PS_SOLID, 2, COLORREF(0x005B6F8F));
            let old_pen = SelectObject(hdc, pen.into());
            let brush = CreateSolidBrush(COLORREF(0x00111B2A));
            let old_brush = SelectObject(hdc, brush.into());
            let _ = Ellipse(hdc, 12, 12, OVERLAY_SIZE - 12, OVERLAY_SIZE - 12);
            let _ = SelectObject(hdc, old_brush);
            let _ = SelectObject(hdc, old_pen);
            let _ = DeleteObject(brush.into());
            let _ = DeleteObject(pen.into());

            let _ = SetBkMode(hdc, TRANSPARENT);
            let _ = SetTextColor(hdc, COLORREF(0x00F5F6FA));
            draw_text(hdc, "JPG", 134, 62);
            draw_text(hdc, "PNG", 62, 205);
            draw_text(hdc, "WEBP", 224, 205);
            let _ = SetTextColor(hdc, COLORREF(0x00FF652B));
            draw_text(hdc, "TANJERIN", 116, 140);
            let _ = SetTextColor(hdc, COLORREF(0x00FFFFFF));
            draw_text(hdc, "HYBRID", 124, 164);
            let _ = EndPaint(hwnd, &paint);
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

unsafe fn draw_text(hdc: windows::Win32::Graphics::Gdi::HDC, text: &str, x: i32, y: i32) {
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let _ = TextOutW(hdc, x, y, &utf16);
}

unsafe fn register_overlay_class() -> Result<()> {
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(overlay_window_proc),
        hInstance: HINSTANCE::default(),
        lpszClassName: w!("TanjerinHybridDragProbe"),
        ..Default::default()
    };
    if RegisterClassExW(&class) == 0 {
        let error = windows::core::Error::from_thread();
        if error.code().0 as u32 != ERROR_CLASS_ALREADY_EXISTS.0 {
            return Err(error);
        }
    }
    Ok(())
}

unsafe fn create_overlay(point: POINT, logger: Arc<Logger>, thread_id: u32) -> Result<Overlay> {
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
        w!("TanjerinHybridDragProbe"),
        w!("Tanjerin Hybrid Drag Probe"),
        WS_POPUP,
        overlay_position(point).0,
        overlay_position(point).1,
        OVERLAY_SIZE,
        OVERLAY_SIZE,
        None,
        None,
        None,
        None,
    )?;
    let (x, y) = overlay_position(point);
    SetWindowPos(
        hwnd,
        Some(HWND_TOPMOST),
        x,
        y,
        OVERLAY_SIZE,
        OVERLAY_SIZE,
        SWP_NOACTIVATE | SWP_NOSENDCHANGING | SWP_SHOWWINDOW,
    )?;
    SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA)?;
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    let observation = Arc::new(Mutex::new(DropObservation::default()));
    let target: IDropTarget = DropTarget {
        hwnd,
        logger: Arc::clone(&logger),
        jobs: jobs(),
        observation: Arc::clone(&observation),
        thread_id,
        ui: None,
        drag_over: Mutex::new(DragOverDiagnostics::default()),
        targets: Arc::new(Mutex::new(MenuTargets::default())),
    }
    .into();
    RegisterDragDrop(hwnd, &target)?;
    logger.line(format!(
        "probe-created hwnd=0x{:X} point=({}, {}) alpha=1; waiting for dynamic DragEnter",
        hwnd.0 as usize, point.x, point.y
    ));
    Ok(Overlay {
        hwnd,
        _target: target,
        observation,
        created_at: Instant::now(),
        timeout_logged: false,
        menu_visible: false,
    })
}

unsafe fn destroy_overlay(overlay: Overlay, logger: &Logger) {
    let _ = RevokeDragDrop(overlay.hwnd);
    let _ = KillTimer(None, HYBRID_TIMER);
    let _ = DestroyWindow(overlay.hwnd);
    logger.line("probe-destroyed; drag/drop resources released");
}

unsafe fn show_confirmed_menu(overlay: &mut Overlay, logger: &Logger) {
    if overlay.menu_visible {
        return;
    }
    // The probe starts almost invisible so it does not disturb Explorer while
    // OLE is deciding whether to send DragEnter. Once CF_HDROP is confirmed,
    // the real menu must be fully opaque at the window level. Per-petal glass
    // is rendered by Slint; a layered alpha here would make every petal look
    // washed out and would also tint the active solid sector.
    if let Err(error) = SetLayeredWindowAttributes(overlay.hwnd, COLORREF(0), 255, LWA_ALPHA) {
        logger.line(format!("menu-visual-show failed: {}", error_text(&error)));
        return;
    }
    // The probe was initially shown with alpha=1. Reassert visibility after
    // changing the layered alpha so DWM refreshes the popup immediately.
    let _ = ShowWindow(overlay.hwnd, SW_SHOWNOACTIVATE);
    overlay.menu_visible = true;
    logger.line("CF_HDROP + MK_SHIFT confirmed; radial probe menu visible");
}

unsafe fn move_overlay(overlay: &Overlay, point: POINT) {
    let (x, y) = overlay_position(point);
    let _ = SetWindowPos(
        overlay.hwnd,
        Some(HWND_TOPMOST),
        x,
        y,
        OVERLAY_SIZE,
        OVERLAY_SIZE,
        SWP_NOACTIVATE | SWP_NOSENDCHANGING | SWP_SHOWWINDOW,
    );
}

fn source_is_windows_shell(hwnd_value: isize) -> bool {
    matches!(
        source_class_name(hwnd_value).as_deref(),
        Some("CabinetWClass" | "ExploreWClass" | "Progman" | "WorkerW")
    )
}

fn source_class_name(hwnd_value: isize) -> Option<String> {
    if hwnd_value == 0 {
        return None;
    }
    let hwnd = HWND(hwnd_value as *mut c_void);
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    if root.0.is_null() {
        return None;
    }
    let mut buffer = [0u16; 128];
    let length = unsafe { GetClassNameW(root, &mut buffer) } as usize;
    Some(String::from_utf16_lossy(&buffer[..length]))
}

fn log_hook_transitions(
    shared: &Arc<Mutex<HookState>>,
    logger: &Logger,
    diagnostics: &mut HookDiagnostics,
) {
    let snapshot = shared.lock().map(|state| *state).unwrap_or_default();
    if diagnostics.left_down != Some(snapshot.left_down) {
        diagnostics.left_down = Some(snapshot.left_down);
        logger.line(format!(
            "hook LButtonDown={} point=({}, {}) source=0x{:X} class={}",
            snapshot.left_down,
            snapshot.point.x,
            snapshot.point.y,
            snapshot.source_hwnd as usize,
            source_class_name(snapshot.source_hwnd)
                .as_deref()
                .unwrap_or("unknown")
        ));
    }
    if diagnostics.shift_down != Some(snapshot.shift_down) {
        diagnostics.shift_down = Some(snapshot.shift_down);
        logger.line(format!("hook ShiftDown={}", snapshot.shift_down));
    }
    if diagnostics.presumed_drag != Some(snapshot.presumed_drag) {
        diagnostics.presumed_drag = Some(snapshot.presumed_drag);
        logger.line(format!(
            "hook presumed_drag={} origin=({}, {}) current=({}, {})",
            snapshot.presumed_drag,
            snapshot.drag_origin.x,
            snapshot.drag_origin.y,
            snapshot.point.x,
            snapshot.point.y
        ));
    }
    if snapshot.presumed_drag {
        let shell = source_is_windows_shell(snapshot.source_hwnd);
        if diagnostics.shell_source != Some(shell) {
            diagnostics.shell_source = Some(shell);
            logger.line(format!(
                "hook WindowsShellSource={} class={}",
                shell,
                source_class_name(snapshot.source_hwnd)
                    .as_deref()
                    .unwrap_or("unknown")
            ));
        }
    } else {
        diagnostics.shell_source = None;
    }
}

unsafe fn reconcile(
    shared: &Arc<Mutex<HookState>>,
    overlay: &mut Option<Overlay>,
    logger: &Arc<Logger>,
    thread_id: u32,
) {
    let snapshot = shared.lock().map(|state| *state).unwrap_or_default();
    let explorer_drag = snapshot.left_down
        && snapshot.presumed_drag
        && source_is_windows_shell(snapshot.source_hwnd);
    let should_arm = explorer_drag && snapshot.shift_down && !snapshot.escape_down;
    let (menu_visible, drag_left) = overlay
        .as_ref()
        .map(|current| {
            let drag_left = current
                .observation
                .lock()
                .map(|observation| observation.drag_left)
                .unwrap_or(false);
            (current.menu_visible, drag_left)
        })
        .unwrap_or((false, false));
    let cancelled = snapshot.escape_down
        || !snapshot.shift_down
        || drag_left
        || (!snapshot.left_down && !menu_visible);

    if !should_arm && cancelled {
        if let Some(current) = overlay.take() {
            destroy_overlay(current, logger);
        }
        return;
    }

    if overlay.is_none() {
        match create_overlay(snapshot.point, Arc::clone(logger), thread_id) {
            Ok(current) => {
                let _ = SetTimer(None, HYBRID_TIMER, 50, None);
                *overlay = Some(current);
            }
            Err(error) => logger.line(format!("probe-create failed: {}", error_text(&error))),
        }
        return;
    }

    let current = overlay.as_mut().expect("overlay exists");
    let confirmed = current
        .observation
        .lock()
        .map(|observation| observation.dynamic_drag_enter)
        .unwrap_or(false);
    if confirmed {
        show_confirmed_menu(current, logger);
    } else {
        // Follow the pointer only while waiting for OLE to hand the active drag
        // over to the temporary target. Once confirmed, keep the menu fixed so
        // the pointer can move into a selected petal.
        move_overlay(current, snapshot.point);
    }
    if !confirmed && !current.timeout_logged && current.created_at.elapsed() >= DYNAMIC_DRAG_TIMEOUT
    {
        current.timeout_logged = true;
        logger.line(
            "NO dynamic DragEnter observed after temporary target creation; mechanism is not proven",
        );
    }
}

fn run_native_diagnostic() -> Result<()> {
    let logger = Arc::new(Logger::new().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?);
    logger.line("startup; hybrid WH_MOUSE_LL + WH_KEYBOARD_LL proof-of-concept");
    logger.line("hooks are observational only; CallNextHookEx is always called");

    unsafe { OleInitialize(None)? };
    let _ole_guard = OleGuard;
    match unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } {
        Ok(()) => logger.line("DPI awareness: per-monitor V2"),
        Err(error) => logger.line(format!("DPI awareness unavailable: {}", error_text(&error))),
    }
    let thread_id = unsafe { GetCurrentThreadId() };
    let _ = UI_THREAD_ID.set(thread_id);
    let shared = Arc::new(Mutex::new(HookState::default()));
    let _ = HOOK_STATE.set(Arc::clone(&shared));

    unsafe { register_overlay_class()? };
    let mouse = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), None, 0)? };
    let keyboard = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0)? };
    logger.line("WH_MOUSE_LL and WH_KEYBOARD_LL installed");

    let mut overlay: Option<Overlay> = None;
    let mut diagnostics = HookDiagnostics::default();
    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if result.0 == 0 {
            break;
        }
        if message.message == HYBRID_MESSAGE
            || message.message == HYBRID_DROP_MESSAGE
            || message.message == WM_TIMER
        {
            if message.message == HYBRID_MESSAGE {
                log_hook_transitions(&shared, &logger, &mut diagnostics);
            }
            unsafe { reconcile(&shared, &mut overlay, &logger, thread_id) };
        }
        if message.message == HYBRID_DROP_MESSAGE {
            if let Some(current) = overlay.take() {
                unsafe { destroy_overlay(current, &logger) };
            }
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    if let Some(current) = overlay.take() {
        unsafe { destroy_overlay(current, &logger) };
    }
    unsafe {
        let _ = UnhookWindowsHookEx(mouse);
        let _ = UnhookWindowsHookEx(keyboard);
        let _ = KillTimer(None, HYBRID_TIMER);
    }
    logger.line("shutdown; hooks removed without suppressing input");
    Ok(())
}

fn hwnd_from_component<T: ComponentHandle>(component: &T) -> Result<HWND> {
    let handle = component.window().window_handle();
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

fn hwnd_from_ui(ui: &RadialMenu) -> Result<HWND> {
    hwnd_from_component(ui)
}

fn set_shelf_pin(window: &ShelfWindow, pinned: bool) {
    let Ok(hwnd) = hwnd_from_component(window) else {
        return;
    };

    unsafe {
        if pinned {
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return;
            }

            let shelf_width = 390;
            let shelf_height = 300;
            let work = info.rcWork;
            let x = work.right - shelf_width - 18;
            let y = work.top + ((work.bottom - work.top - shelf_height) / 2).max(18);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                shelf_width,
                shelf_height,
                SWP_NOACTIVATE | SWP_NOSENDCHANGING | SWP_SHOWWINDOW,
            );
        } else {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSENDCHANGING | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }
}

unsafe fn show_slint_overlay(hwnd: HWND, point: POINT) {
    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA);
    let (x, y) = overlay_position(point);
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

unsafe fn show_slint_menu(hwnd: HWND, logger: &Logger) {
    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
    if let Err(error) = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) {
        logger.line(format!("slint menu alpha failed: {}", error_text(&error)));
    }
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
}

unsafe fn revoke_slint_overlay(
    overlay: Overlay,
    ui: &RadialMenu,
    logger: &Logger,
    jobs: &Arc<Mutex<JobState>>,
) {
    let _ = RevokeDragDrop(overlay.hwnd);
    ui.set_menu_visible(false);
    let active = jobs
        .lock()
        .map(|state| state.active.is_some())
        .unwrap_or(false);
    if active {
        let _ = ui.show();
    } else {
        let _ = ui.hide();
    }
    logger.line("slint probe-destroyed; drag/drop resources released");
}

unsafe fn reconcile_slint(
    shared: &Arc<Mutex<HookState>>,
    overlay: &mut Option<Overlay>,
    ui: &RadialMenu,
    logger: &Arc<Logger>,
    jobs: &Arc<Mutex<JobState>>,
    thread_id: u32,
) {
    let snapshot = shared.lock().map(|state| *state).unwrap_or_default();
    if snapshot.escape_down
        && !ESCAPE_CANCEL_SENT.swap(true, Ordering::AcqRel)
        && cancel_active_job(jobs)
    {
        publish_job_status(
            &ui.as_weak(),
            "Cancelling",
            0.0,
            "Waiting for the current step",
            false,
        );
    }
    if snapshot.escape_down {
        TRAY_MENU_VISIBLE.store(false, Ordering::Release);
    }
    let shell_drag = snapshot.left_down
        && snapshot.presumed_drag
        && source_is_windows_shell(snapshot.source_hwnd);
    let should_arm = shell_drag && snapshot.shift_down && !snapshot.escape_down;
    let manual_visible = TRAY_MENU_VISIBLE.load(Ordering::Acquire);
    let (confirmed, drag_left, drop_received) = overlay
        .as_ref()
        .map(|current| {
            current
                .observation
                .lock()
                .map(|observation| {
                    (
                        observation.dynamic_drag_enter,
                        observation.drag_left,
                        observation.drop_received,
                    )
                })
                .unwrap_or((false, false, false))
        })
        .unwrap_or((false, false, false));

    let cancelled = snapshot.escape_down
        || !snapshot.shift_down
        || drag_left
        || drop_received
        || (!manual_visible && !snapshot.left_down && !confirmed);
    if !should_arm && cancelled {
        if let Some(current) = overlay.take() {
            revoke_slint_overlay(current, ui, logger, jobs);
        } else {
            ui.set_menu_visible(false);
        }
        return;
    }

    if overlay.is_none() && should_arm {
        let hwnd = match hwnd_from_ui(ui) {
            Ok(hwnd) => hwnd,
            Err(error) => {
                logger.line(format!("slint hwnd failed: {}", error_text(&error)));
                return;
            }
        };
        if let Err(error) = ui.show() {
            logger.line(format!("slint show failed: {error}"));
            return;
        }
        unsafe { show_slint_overlay(hwnd, snapshot.point) };
        let observation = Arc::new(Mutex::new(DropObservation::default()));
        let targets = Arc::new(Mutex::new(MenuTargets::default()));
        let target: IDropTarget = DropTarget {
            hwnd,
            logger: Arc::clone(logger),
            jobs: Arc::clone(jobs),
            observation: Arc::clone(&observation),
            thread_id,
            ui: Some(ui.as_weak()),
            drag_over: Mutex::new(DragOverDiagnostics::default()),
            targets,
        }
        .into();
        // Slint/Windows backends can leave an OLE target registration on the
        // realized HWND. Revoke is harmless when none exists and makes this
        // transition idempotent before installing the temporary Hybrid target.
        let _ = unsafe { RevokeDragDrop(hwnd) };
        if let Err(error) = unsafe { RegisterDragDrop(hwnd, &target) } {
            logger.line(format!(
                "slint RegisterDragDrop failed: {}",
                error_text(&error)
            ));
            ui.set_menu_visible(false);
            let _ = ui.hide();
            return;
        }
        logger.line(format!(
            "slint probe-created hwnd=0x{:X} point=({}, {}) waiting for dynamic DragEnter",
            hwnd.0 as usize, snapshot.point.x, snapshot.point.y
        ));
        *overlay = Some(Overlay {
            hwnd,
            _target: target,
            observation,
            created_at: Instant::now(),
            timeout_logged: false,
            menu_visible: false,
        });
        return;
    }

    if let Some(current) = overlay.as_mut() {
        if confirmed {
            if !current.menu_visible {
                current.menu_visible = true;
                ui.set_menu_visible(true);
                show_slint_menu(current.hwnd, logger);
                logger.line("CF_HDROP + MK_SHIFT confirmed; Slint radial menu visible");
            }
        } else {
            move_overlay(current, snapshot.point);
            ui.set_menu_visible(false);
        }
        if !confirmed
            && !current.timeout_logged
            && current.created_at.elapsed() >= DYNAMIC_DRAG_TIMEOUT
        {
            current.timeout_logged = true;
            logger.line(
                "NO dynamic DragEnter observed after temporary Slint target creation; mechanism is not proven",
            );
        }
    }
}

fn run_slint_hybrid() -> Result<()> {
    let logger = Arc::new(Logger::new().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?);
    logger
        .line("startup; hybrid hooks with Slint radial menu; geometry=rounded-petal-v2 alpha=255");
    let fallback_selection = Arc::new(Mutex::new(command_line_selection(&logger)));
    unsafe { OleInitialize(None)? };
    let _ole_guard = OleGuard;
    match unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } {
        Ok(()) => logger.line("DPI awareness: per-monitor V2"),
        Err(error) => logger.line(format!("DPI awareness unavailable: {}", error_text(&error))),
    }

    let thread_id = unsafe { GetCurrentThreadId() };
    let _ = UI_THREAD_ID.set(thread_id);
    let shared = Arc::new(Mutex::new(HookState::default()));
    let _ = HOOK_STATE.set(Arc::clone(&shared));
    let mouse = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), None, 0)? };
    let keyboard = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0)? };
    logger.line("WH_MOUSE_LL and WH_KEYBOARD_LL installed; Slint window ready");

    let app_settings = settings::load();
    if app_settings.launch_at_login {
        if let Err(error) = file_actions::set_launch_at_login(true) {
            logger.line(format!("startup setting could not be refreshed: {error}"));
        }
    }
    let ui = RadialMenu::new().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    let job_state = jobs();
    let pdf_organize_ui = PdfOrganizeWindow::new().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    pdf_organize_ui.set_dark_mode(app_settings.dark_mode);
    pdf_organize_ui.set_window_title(SharedString::from("Tanjerin PDF Organize"));
    pdf_organize_ui.hide().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    let pdf_organize_paths = Arc::new(Mutex::new(None::<Vec<PathBuf>>));
    let pdf_organize_target = Arc::new(Mutex::new(None::<ImageTarget>));
    let close_pdf_organize_ui = pdf_organize_ui.as_weak();
    let close_pdf_organize_paths = Arc::clone(&pdf_organize_paths);
    let close_pdf_organize_target = Arc::clone(&pdf_organize_target);
    pdf_organize_ui.on_close_window(move || {
        if let Ok(mut paths) = close_pdf_organize_paths.lock() {
            *paths = None;
        }
        if let Ok(mut target) = close_pdf_organize_target.lock() {
            *target = None;
        }
        if let Some(window) = close_pdf_organize_ui.upgrade() {
            let _ = window.hide();
        }
    });
    let apply_pdf_organize_paths = Arc::clone(&pdf_organize_paths);
    let apply_pdf_organize_target = Arc::clone(&pdf_organize_target);
    let apply_pdf_organize_jobs = Arc::clone(&job_state);
    let apply_pdf_organize_ui = ui.as_weak();
    let apply_pdf_organize_window = pdf_organize_ui.as_weak();
    let apply_pdf_organize_logger = Arc::clone(&logger);
    {
        let weak = pdf_organize_ui.as_weak();
        pdf_organize_ui.on_move_item(move |from, to| {
            if let Some(window) = weak.upgrade() {
                let mut items = current_page_items(&window);
                let (from, to) = (from as usize, to as usize);
                if from < items.len() && to < items.len() && from != to {
                    let item = items.remove(from);
                    items.insert(to, item);
                    set_page_items(&window, items);
                }
            }
        });
        let weak = pdf_organize_ui.as_weak();
        pdf_organize_ui.on_rotate_item(move |index| {
            if let Some(window) = weak.upgrade() {
                let mut items = current_page_items(&window);
                if let Some(item) = items.get_mut(index as usize) {
                    item.rotation = (item.rotation + 90) % 360;
                    set_page_items(&window, items);
                }
            }
        });
        let weak = pdf_organize_ui.as_weak();
        pdf_organize_ui.on_duplicate_item(move |index| {
            if let Some(window) = weak.upgrade() {
                let mut items = current_page_items(&window);
                if let Some(item) = items.get(index as usize).cloned() {
                    items.insert(index as usize + 1, item);
                    set_page_items(&window, items);
                }
            }
        });
        let weak = pdf_organize_ui.as_weak();
        pdf_organize_ui.on_remove_item(move |index| {
            if let Some(window) = weak.upgrade() {
                let mut items = current_page_items(&window);
                if (index as usize) < items.len() {
                    items.remove(index as usize);
                    set_page_items(&window, items);
                }
            }
        });
        let weak = pdf_organize_ui.as_weak();
        pdf_organize_ui.on_reset_items(move || {
            if let Some(window) = weak.upgrade() {
                let total = ORGANIZE_TOTAL.load(Ordering::Acquire);
                set_default_pages(&window, total);
            }
        });
    }
    pdf_organize_ui.on_apply(move |order_text| {
        let Some(paths) = apply_pdf_organize_paths
            .lock()
            .ok()
            .and_then(|mut paths| paths.take())
        else {
            publish_job_finished(
                &apply_pdf_organize_ui,
                "Order unavailable",
                "The order request is no longer available",
                0.0,
            );
            return;
        };
        let target = apply_pdf_organize_target
            .lock()
            .ok()
            .and_then(|mut target| target.take())
            .unwrap_or(ImageTarget::OrganizePdf);
        if target == ImageTarget::OrganizePdf {
            let order = match parse_pdf_page_order(order_text.as_str()) {
                Ok(order) => order,
                Err(error) => {
                    publish_job_finished(&apply_pdf_organize_ui, "Invalid order", error, 0.0);
                    return;
                }
            };
            let Some(source) = paths.into_iter().next() else {
                publish_job_finished(
                    &apply_pdf_organize_ui,
                    "Organize unavailable",
                    "No PDF selected",
                    0.0,
                );
                return;
            };
            clear_retry_request();
            let job = match begin_job(&apply_pdf_organize_jobs, target.label()) {
                Ok(job) => job,
                Err(error) => {
                    publish_job_finished(&apply_pdf_organize_ui, "Busy", error, 0.0);
                    return;
                }
            };
            if let Some(window) = apply_pdf_organize_window.upgrade() {
                let _ = window.hide();
            }
            TRAY_MENU_VISIBLE.store(false, Ordering::Release);
            spawn_pdf_organize_job(
                apply_pdf_organize_ui.clone(),
                Arc::clone(&apply_pdf_organize_logger),
                Arc::clone(&apply_pdf_organize_jobs),
                job,
                source,
                order,
            );
            return;
        }
        if target == ImageTarget::VideoJoin {
            let order = match parse_page_order(order_text.as_str()) {
                Ok(order) => order,
                Err(error) => {
                    publish_job_finished(&apply_pdf_organize_ui, "Invalid order", error, 0.0);
                    return;
                }
            };
            if paths.len() < 2 {
                publish_job_finished(
                    &apply_pdf_organize_ui,
                    "Invalid video order",
                    "Join requires at least two videos",
                    0.0,
                );
                return;
            }
            let ordered = reorder_paths(&paths, &order);
            let Ok(ordered) = ordered else {
                publish_job_finished(
                    &apply_pdf_organize_ui,
                    "Invalid video order",
                    "Every index must refer to a dropped video and the order must contain at least two items",
                    0.0,
                );
                return;
            };
            clear_retry_request();
            let job = match begin_job(&apply_pdf_organize_jobs, target.label()) {
                Ok(job) => job,
                Err(error) => {
                    publish_job_finished(&apply_pdf_organize_ui, "Busy", error, 0.0);
                    return;
                }
            };
            if let Some(window) = apply_pdf_organize_window.upgrade() {
                let _ = window.hide();
            }
            TRAY_MENU_VISIBLE.store(false, Ordering::Release);
            spawn_conversion_job(
                apply_pdf_organize_ui.clone(),
                Arc::clone(&apply_pdf_organize_logger),
                Arc::clone(&apply_pdf_organize_jobs),
                job,
                ordered,
                target,
            );
        }
    });
    let shelf_ui = ShelfWindow::new().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    shelf_ui.set_dark_mode(app_settings.dark_mode);
    shelf_ui.set_pinned(false);
    shelf_ui.hide().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    let shelf_paths = Arc::new(Mutex::new(None::<Vec<PathBuf>>));
    let close_shelf_ui = shelf_ui.as_weak();
    let close_shelf_paths = Arc::clone(&shelf_paths);
    shelf_ui.on_close_window(move || {
        if let Ok(mut paths) = close_shelf_paths.lock() {
            *paths = None;
        }
        if let Some(window) = close_shelf_ui.upgrade() {
            let _ = window.hide();
        }
    });
    let pin_shelf_ui = shelf_ui.as_weak();
    shelf_ui.on_pin(move |pinned| {
        if let Some(window) = pin_shelf_ui.upgrade() {
            window.set_pinned(pinned);
            set_shelf_pin(&window, pinned);
        }
    });
    let drag_shelf_paths = Arc::clone(&shelf_paths);
    let drag_shelf_ui = ui.as_weak();
    let drag_shelf_logger = Arc::clone(&logger);
    shelf_ui.on_drag_out(move || {
        let Some(paths) = drag_shelf_paths.lock().ok().and_then(|paths| paths.clone()) else {
            publish_job_finished(
                &drag_shelf_ui,
                "Shelf empty",
                "No local files are pinned",
                0.0,
            );
            return;
        };
        match file_actions::drag_out_paths(&paths) {
            Ok(()) => {
                drag_shelf_logger.line(format!("Shelf drag-out completed files={}", paths.len()));
                publish_job_finished(
                    &drag_shelf_ui,
                    "Shelf drag-out",
                    format!("{} file(s) offered as COPY", paths.len()),
                    1.0,
                );
            }
            Err(error) => {
                drag_shelf_logger.line(format!("Shelf drag-out failed error={error}"));
                publish_job_finished(&drag_shelf_ui, "Shelf drag-out failed", error, 0.0);
            }
        }
    });
    let media_tool_ui = MediaToolWindow::new().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    media_tool_ui.set_dark_mode(app_settings.dark_mode);
    media_tool_ui.hide().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    let media_tool_paths = Arc::new(Mutex::new(None::<Vec<PathBuf>>));
    let media_tool_target = Arc::new(Mutex::new(None::<ImageTarget>));
    let close_media_tool_ui = media_tool_ui.as_weak();
    let close_media_tool_paths = Arc::clone(&media_tool_paths);
    let close_media_tool_target = Arc::clone(&media_tool_target);
    media_tool_ui.on_close_window(move || {
        if let Ok(mut paths) = close_media_tool_paths.lock() {
            *paths = None;
        }
        if let Ok(mut target) = close_media_tool_target.lock() {
            *target = None;
        }
        if let Some(window) = close_media_tool_ui.upgrade() {
            let _ = window.hide();
        }
    });
    let apply_media_tool_paths = Arc::clone(&media_tool_paths);
    let apply_media_tool_target = Arc::clone(&media_tool_target);
    let apply_media_tool_jobs = Arc::clone(&job_state);
    let apply_media_tool_ui = ui.as_weak();
    let apply_media_tool_window = media_tool_ui.as_weak();
    let apply_media_tool_logger = Arc::clone(&logger);
    media_tool_ui.on_apply(move |start_text, duration_text, speed_text, fourth_text| {
        let Some(paths) = apply_media_tool_paths
            .lock()
            .ok()
            .and_then(|mut paths| paths.take())
        else {
            publish_job_finished(
                &apply_media_tool_ui,
                "Tool unavailable",
                "The media request is no longer available",
                0.0,
            );
            return;
        };
        let target = apply_media_tool_target
            .lock()
            .ok()
            .and_then(|mut target| target.take());
        let Some(target) = target else {
            publish_job_finished(
                &apply_media_tool_ui,
                "Tool unavailable",
                "No media tool was selected",
                0.0,
            );
            return;
        };
        if target == ImageTarget::VideoRedact && start_text.contains(';') {
            let regions = match parse_video_redact_regions(start_text.as_str()) {
                Ok(regions) => regions,
                Err(error) => {
                    publish_job_finished(&apply_media_tool_ui, "Invalid masks", error, 0.0);
                    return;
                }
            };
            if paths.is_empty() {
                publish_job_finished(
                    &apply_media_tool_ui,
                    "Tool unavailable",
                    "No video selected",
                    0.0,
                );
                return;
            }
            let job = match begin_job(&apply_media_tool_jobs, target.label()) {
                Ok(job) => job,
                Err(error) => {
                    publish_job_finished(&apply_media_tool_ui, "Busy", error, 0.0);
                    return;
                }
            };
            if let Some(window) = apply_media_tool_window.upgrade() {
                let _ = window.hide();
            }
            clear_retry_request();
            TRAY_MENU_VISIBLE.store(false, Ordering::Release);
            spawn_parameterized_media_job(
                apply_media_tool_ui.clone(),
                Arc::clone(&apply_media_tool_logger),
                Arc::clone(&apply_media_tool_jobs),
                job,
                ParameterizedMediaJob {
                    paths,
                    target,
                    start_seconds: 0.0,
                    duration_seconds: 0.0,
                    speed: 0.0,
                    fourth_value: 0.0,
                    fifth_value: 0.0,
                    video_redact_regions: Some(regions),
                },
            );
            return;
        }
        let parse_value = |value: &SharedString, name: &str| {
            value
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("{name} must be a number"))
        };
        let start = match parse_value(&start_text, "Start") {
            Ok(value) => value,
            Err(error) => {
                publish_job_finished(&apply_media_tool_ui, "Invalid value", error, 0.0);
                return;
            }
        };
        let duration = match parse_value(&duration_text, "Duration") {
            Ok(value) => value,
            Err(error) => {
                publish_job_finished(&apply_media_tool_ui, "Invalid value", error, 0.0);
                return;
            }
        };
        let speed = match parse_value(&speed_text, "Speed") {
            Ok(value) => value,
            Err(error) => {
                publish_job_finished(&apply_media_tool_ui, "Invalid value", error, 0.0);
                return;
            }
        };
        let fourth = match parse_value(&fourth_text, "Fourth value") {
            Ok(value) => value,
            Err(error) => {
                publish_job_finished(&apply_media_tool_ui, "Invalid value", error, 0.0);
                return;
            }
        };
        if paths.is_empty() {
            publish_job_finished(
                &apply_media_tool_ui,
                "Tool unavailable",
                "No media selected",
                0.0,
            );
            return;
        }
        let validation_error = match target {
            ImageTarget::VideoCrop
                if !start.is_finite()
                    || !duration.is_finite()
                    || !(1.0..=100.0).contains(&start)
                    || !(1.0..=100.0).contains(&duration) =>
            {
                Some("Video crop width and height must be between 1% and 100%")
            }
            ImageTarget::VideoRedact
                if !start.is_finite()
                    || !duration.is_finite()
                    || !speed.is_finite()
                    || !fourth.is_finite()
                    || !(0.0..=100.0).contains(&start)
                    || !(0.0..=100.0).contains(&duration)
                    || !(1.0..=100.0).contains(&speed)
                    || !(1.0..=100.0).contains(&fourth)
                    || start + speed > 100.0
                    || duration + fourth > 100.0 =>
            {
                Some("Redact region must stay inside 0..100%")
            }
            ImageTarget::VideoFrames if !start.is_finite() || start < 0.0 => {
                Some("Frame time must be >= 0 seconds")
            }
            ImageTarget::VideoFrames
                if !duration.is_finite()
                    || !(0.05..=3600.0).contains(&duration)
                    || !speed.is_finite()
                    || speed.fract() != 0.0
                    || !(1.0..=1000.0).contains(&speed) =>
            {
                Some("Frame interval must be 0.05..3600 seconds and count 1..1000")
            }
            ImageTarget::Gif
                if !start.is_finite()
                    || start.fract() != 0.0
                    || !(1.0..=60.0).contains(&start)
                    || !duration.is_finite()
                    || duration.fract() != 0.0
                    || !(64.0..=3840.0).contains(&duration)
                    || !speed.is_finite()
                    || speed.fract() != 0.0
                    || !(0.0..=2160.0).contains(&speed)
                    || !fourth.is_finite()
                    || fourth.fract() != 0.0
                    || !(0.0..=1000.0).contains(&fourth) =>
            {
                Some("GIF expects FPS 1..60, width 64..3840, height 0..2160 and loop 0..1000")
            }
            ImageTarget::VideoSplit if !start.is_finite() || !(1.0..=3600.0).contains(&start) => {
                Some("Split duration must be between 1 and 3600 seconds")
            }
            ImageTarget::AudioNormalize
                if !(-40.0..=0.0).contains(&start)
                    || !(-10.0..=0.0).contains(&duration)
                    || !(1.0..=50.0).contains(&speed) =>
            {
                Some("Normalize expects loudness -40..0 LUFS, true peak -10..0 dBTP and LRA 1..50")
            }
            ImageTarget::AudioChannels
                if !start.is_finite() || start.fract() != 0.0 || !(1.0..=8.0).contains(&start) =>
            {
                Some("Channel count must be an integer from 1 to 8")
            }
            ImageTarget::AudioVisualizer
                if !start.is_finite()
                    || !duration.is_finite()
                    || !speed.is_finite()
                    || start.fract() != 0.0
                    || duration.fract() != 0.0
                    || !(128.0..=3840.0).contains(&start)
                    || !(128.0..=2160.0).contains(&duration)
                    || speed.fract() != 0.0
                    || !(1.0..=60.0).contains(&speed) =>
            {
                Some("Visualizer expects width 128..3840, height 128..2160 and FPS 1..60")
            }
            ImageTarget::AudioBleep
                if !start.is_finite()
                    || !duration.is_finite()
                    || start < 0.0
                    || !(0.1..=60.0).contains(&duration) =>
            {
                Some("Bleep start must be >= 0 and duration must be 0.1..60 seconds")
            }
            _ if !matches!(
                target,
                ImageTarget::AudioNormalize | ImageTarget::VideoRedact
            ) && (start < 0.0
                || duration <= 0.0
                || !start.is_finite()
                || !duration.is_finite()) =>
            {
                Some("Start must be >= 0 and duration must be > 0")
            }
            ImageTarget::VideoSpeed if !(0.25..=4.0).contains(&speed) || !speed.is_finite() => {
                Some("Speed must be between 0.25x and 4x")
            }
            _ => None,
        };
        if let Some(error) = validation_error {
            publish_job_finished(&apply_media_tool_ui, "Invalid value", error, 0.0);
            return;
        }
        let job = match begin_job(&apply_media_tool_jobs, target.label()) {
            Ok(job) => job,
            Err(error) => {
                publish_job_finished(&apply_media_tool_ui, "Busy", error, 0.0);
                return;
            }
        };
        if let Some(window) = apply_media_tool_window.upgrade() {
            let _ = window.hide();
        }
        clear_retry_request();
        TRAY_MENU_VISIBLE.store(false, Ordering::Release);
        spawn_parameterized_media_job(
            apply_media_tool_ui.clone(),
            Arc::clone(&apply_media_tool_logger),
            Arc::clone(&apply_media_tool_jobs),
            job,
            ParameterizedMediaJob {
                paths,
                target,
                start_seconds: start,
                duration_seconds: duration,
                speed,
                fourth_value: fourth,
                fifth_value: 0.0,
                video_redact_regions: None,
            },
        );
    });
    let image_tool_ui = ImageToolWindow::new().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    image_tool_ui.set_dark_mode(app_settings.dark_mode);
    image_tool_ui.hide().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    let image_tool_paths = Arc::new(Mutex::new(None::<Vec<PathBuf>>));
    let image_tool_target = Arc::new(Mutex::new(None::<ImageTarget>));
    let close_image_tool_ui = image_tool_ui.as_weak();
    let close_image_tool_paths = Arc::clone(&image_tool_paths);
    let close_image_tool_target = Arc::clone(&image_tool_target);
    image_tool_ui.on_close_window(move || {
        if let Ok(mut paths) = close_image_tool_paths.lock() {
            *paths = None;
        }
        if let Ok(mut target) = close_image_tool_target.lock() {
            *target = None;
        }
        if let Some(window) = close_image_tool_ui.upgrade() {
            let _ = window.hide();
        }
    });
    let apply_image_tool_paths = Arc::clone(&image_tool_paths);
    let apply_image_tool_target = Arc::clone(&image_tool_target);
    let apply_image_tool_jobs = Arc::clone(&job_state);
    let apply_image_tool_ui = ui.as_weak();
    let apply_image_tool_window = image_tool_ui.as_weak();
    let apply_image_tool_logger = Arc::clone(&logger);
    image_tool_ui.on_apply(move |value1, value2, value3, value4, value5| {
        let Some(paths) = apply_image_tool_paths
            .lock()
            .ok()
            .and_then(|mut paths| paths.take())
        else {
            publish_job_finished(
                &apply_image_tool_ui,
                "Tool unavailable",
                "The image request is no longer available",
                0.0,
            );
            return;
        };
        let target = apply_image_tool_target
            .lock()
            .ok()
            .and_then(|mut target| target.take());
        let Some(target) = target else {
            publish_job_finished(
                &apply_image_tool_ui,
                "Tool unavailable",
                "No image tool was selected",
                0.0,
            );
            return;
        };
        if target == ImageTarget::Redact && value1.contains(';') {
            let regions = match parse_redact_regions(value1.as_str()) {
                Ok(regions) => regions,
                Err(error) => {
                    publish_job_finished(&apply_image_tool_ui, "Invalid masks", error, 0.0);
                    return;
                }
            };
            let mode = match value5.trim().parse::<f64>() {
                Ok(mode) if mode.is_finite() && mode.fract() == 0.0 && (0.0..=1.0).contains(&mode) => mode,
                _ => {
                    publish_job_finished(
                        &apply_image_tool_ui,
                        "Invalid masks",
                        "Redact mode must be 0 (solid white) or 1 (blur)",
                        0.0,
                    );
                    return;
                }
            };
            if paths.is_empty() {
                publish_job_finished(
                    &apply_image_tool_ui,
                    "Tool unavailable",
                    "No image selected",
                    0.0,
                );
                return;
            }
            let job = match begin_job(&apply_image_tool_jobs, target.label()) {
                Ok(job) => job,
                Err(error) => {
                    publish_job_finished(&apply_image_tool_ui, "Busy", error, 0.0);
                    return;
                }
            };
            if let Some(window) = apply_image_tool_window.upgrade() {
                let _ = window.hide();
            }
            clear_retry_request();
            TRAY_MENU_VISIBLE.store(false, Ordering::Release);
            spawn_multi_redact_image_job(
                apply_image_tool_ui.clone(),
                Arc::clone(&apply_image_tool_logger),
                Arc::clone(&apply_image_tool_jobs),
                job,
                MultiRedactJob {
                    paths,
                    regions,
                    mode,
                },
            );
            return;
        }
        if target == ImageTarget::Metadata {
            let fields = [
                value1.trim().to_string(),
                value2.trim().to_string(),
                value3.trim().to_string(),
            ];
            if fields
                .iter()
                .any(|value| value.contains('\0') || value.chars().count() > 512)
            {
                publish_job_finished(
                    &apply_image_tool_ui,
                    "Invalid metadata",
                    "Title, author and comment must be at most 512 characters and contain no NUL bytes",
                    0.0,
                );
                return;
            }
            if paths.is_empty() {
                publish_job_finished(
                    &apply_image_tool_ui,
                    "Tool unavailable",
                    "No PNG image selected",
                    0.0,
                );
                return;
            }
            let job = match begin_job(&apply_image_tool_jobs, target.label()) {
                Ok(job) => job,
                Err(error) => {
                    publish_job_finished(&apply_image_tool_ui, "Busy", error, 0.0);
                    return;
                }
            };
            if let Some(window) = apply_image_tool_window.upgrade() {
                let _ = window.hide();
            }
            clear_retry_request();
            TRAY_MENU_VISIBLE.store(false, Ordering::Release);
            spawn_metadata_image_job(
                apply_image_tool_ui.clone(),
                Arc::clone(&apply_image_tool_logger),
                Arc::clone(&apply_image_tool_jobs),
                job,
                MetadataJob {
                    paths,
                    title: fields[0].clone(),
                    author: fields[1].clone(),
                    comment: fields[2].clone(),
                },
            );
            return;
        }
        let parse_value = |value: &SharedString, name: &str| {
            value
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("{name} must be a number"))
        };
        let values = [
            parse_value(&value1, "Value 1"),
            parse_value(&value2, "Value 2"),
            parse_value(&value3, "Value 3"),
            parse_value(&value4, "Value 4"),
            parse_value(&value5, "Value 5"),
        ];
        let mut parsed = [0.0; 5];
        for (index, value) in values.into_iter().enumerate() {
            match value {
                Ok(value) if value.is_finite() => parsed[index] = value,
                Ok(_) => {
                    publish_job_finished(
                        &apply_image_tool_ui,
                        "Invalid value",
                        "Values must be finite numbers",
                        0.0,
                    );
                    return;
                }
                Err(error) => {
                    publish_job_finished(&apply_image_tool_ui, "Invalid value", error, 0.0);
                    return;
                }
            }
        }
        let validation_error = match target {
            ImageTarget::Edit
                if !(-100.0..=100.0).contains(&parsed[0])
                    || !(-100.0..=100.0).contains(&parsed[1])
                    || !(-180.0..=180.0).contains(&parsed[2])
                    || !(-100.0..=100.0).contains(&parsed[3])
                    || parsed[4].fract() != 0.0
                    || !(0.0..=7.0).contains(&parsed[4]) =>
            {
                Some("Edit expects brightness/contrast/saturation -100..100, hue -180..180 and mode 0..7")
            }
            ImageTarget::Background
                if !parsed[..3]
                    .iter()
                    .all(|value| (0.0..=255.0).contains(value))
                    || !(0.0..=100.0).contains(&parsed[3])
                    || parsed[4].fract() != 0.0
                    || !(0.0..=1.0).contains(&parsed[4]) =>
            {
                Some("Background expects RGB 0..255, padding 0..100% and mode 0/1")
            }
            ImageTarget::Annotate
                if parsed[4].fract() != 0.0 || !(0.0..=2.0).contains(&parsed[4]) =>
            {
                Some("Annotate mode must be 0 (frame), 1 (arrow) or 2 (highlight)")
            }
            ImageTarget::Collage
                if parsed[0].fract() != 0.0
                    || !(1.0..=8.0).contains(&parsed[0])
                    || parsed[1].fract() != 0.0
                    || !(64.0..=1024.0).contains(&parsed[1])
                    || parsed[2].fract() != 0.0
                    || !(0.0..=100.0).contains(&parsed[2])
                    || parsed[3].fract() != 0.0
                    || !(0.0..=255.0).contains(&parsed[3])
                    || parsed[4].fract() != 0.0
                    || !(0.0..=2.0).contains(&parsed[4]) =>
            {
                Some(
                    "Collage expects columns 1..8, cell 64..1024, gap 0..100, background 0..255 and layout 0..2",
                )
            }
            ImageTarget::Crop
                if parsed[4].fract() != 0.0 || !(0.0..=3.0).contains(&parsed[4]) =>
            {
                Some("Crop aspect must be 0 (free), 1 (square), 2 (16:9) or 3 (4:3)")
            }
            ImageTarget::Compress
                if parsed[0].fract() != 0.0
                    || !(1.0..=100.0).contains(&parsed[0])
                    || parsed[1].fract() != 0.0
                    || !(0.0..=8192.0).contains(&parsed[1])
                    || parsed[2].fract() != 0.0
                    || !(0.0..=8192.0).contains(&parsed[2])
                    || parsed[3].fract() != 0.0
                    || !(0.0..=1.0).contains(&parsed[3])
                    =>
            {
                Some("Compress expects quality 1..100, dimensions 0..8192 and format 0 (WebP) or 1 (JPG)")
            }
            ImageTarget::CompressPdf
                if parsed[0].fract() != 0.0 || !(0.0..=2.0).contains(&parsed[0]) =>
            {
                Some("PDF compression mode must be 0 (lossless), 1 (150 DPI) or 2 (96 DPI)")
            }
            ImageTarget::Redact
                if parsed[4].fract() != 0.0 || !(0.0..=1.0).contains(&parsed[4]) =>
            {
                Some("Redact mode must be 0 (solid white) or 1 (blur)")
            }
            _ => None,
        };
        if let Some(error) = validation_error {
            publish_job_finished(&apply_image_tool_ui, "Invalid value", error, 0.0);
            return;
        }
        if paths.is_empty() {
            publish_job_finished(
                &apply_image_tool_ui,
                "Tool unavailable",
                "No image selected",
                0.0,
            );
            return;
        }
        let job = match begin_job(&apply_image_tool_jobs, target.label()) {
            Ok(job) => job,
            Err(error) => {
                publish_job_finished(&apply_image_tool_ui, "Busy", error, 0.0);
                return;
            }
        };
        if let Some(window) = apply_image_tool_window.upgrade() {
            let _ = window.hide();
        }
        clear_retry_request();
        TRAY_MENU_VISIBLE.store(false, Ordering::Release);
        spawn_parameterized_image_job(
            apply_image_tool_ui.clone(),
            Arc::clone(&apply_image_tool_logger),
            Arc::clone(&apply_image_tool_jobs),
            job,
            ParameterizedMediaJob {
                paths,
                target,
                start_seconds: parsed[0],
                duration_seconds: parsed[1],
                speed: parsed[2],
                fourth_value: parsed[3],
                fifth_value: parsed[4],
                video_redact_regions: None,
            },
        );
    });
    let fallback_click_state = Arc::clone(&fallback_selection);
    let fallback_click_jobs = Arc::clone(&job_state);
    let fallback_click_ui = ui.as_weak();
    let fallback_click_logger = Arc::clone(&logger);
    let fallback_click_pdf_ui = pdf_organize_ui.as_weak();
    let fallback_click_pdf_paths = Arc::clone(&pdf_organize_paths);
    ui.on_format_clicked(move |index| {
        let selection = fallback_click_state.lock().ok().and_then(|state| {
            state
                .routes
                .get(index as usize)
                .copied()
                .map(|route| (state.paths.clone(), route))
        });
        let Some((paths, MenuRoute::Convert(target))) = selection else {
            return;
        };
        if target == ImageTarget::OrganizePdf {
            if paths.len() != 1 {
                publish_job_finished(
                    &fallback_click_ui,
                    "Organize unavailable",
                    "Drop exactly one PDF to organize pages",
                    0.0,
                );
                return;
            }
            let Some(source) = paths.first() else {
                return;
            };
            match tanjerin_dragdrop_spike::pdf_conversion::pdf_page_count(source) {
                Ok(page_count) => {
                    if let Ok(mut pending) = fallback_click_pdf_paths.lock() {
                        *pending = Some(paths.clone());
                    }
                    if let Some(window) = fallback_click_pdf_ui.upgrade() {
                        window.set_dark_mode(settings::load().dark_mode);
                        window.set_source_summary(SharedString::from(format!(
                            "{} — {} page(s)",
                            file_name(source),
                            page_count
                        )));
                        set_default_pages(&window, page_count as usize);
                        start_pdf_thumbnails(&window, source.to_path_buf());
                        window.set_item_noun(SharedString::from("Page"));
                        window.set_rotatable(true);
                        window.set_heading(SharedString::from("Organize PDF pages"));
                        window.set_order_help(SharedString::from("Reorder, rotate, copy or remove pages. The result is a new lossless PDF; the source is preserved."));
                        window.set_apply_label(SharedString::from("Create copy"));
                        let _ = window.show();
                        fallback_click_logger.line("PDF organize window opened from fallback");
                    }
                }
                Err(error) => publish_job_finished(&fallback_click_ui, "Invalid PDF", error, 0.0),
            }
            return;
        }
        if needs_media_tool_editor(target) {
            queue_media_tool(paths, target);
            TRAY_MENU_VISIBLE.store(false, Ordering::Release);
            fallback_click_logger.line(format!(
                "Media tool request queued from fallback target={}",
                target.label()
            ));
            return;
        }
        if needs_image_tool_editor(target) {
            queue_image_tool(paths, target);
            TRAY_MENU_VISIBLE.store(false, Ordering::Release);
            fallback_click_logger.line(format!(
                "Image tool request queued from fallback target={}",
                target.label()
            ));
            return;
        }
        let job = match begin_job(&fallback_click_jobs, target.label()) {
            Ok(job) => job,
            Err(error) => {
                fallback_click_logger.line(format!("fallback click rejected: {error}"));
                publish_job_finished(&fallback_click_ui, "Busy", error, 0.0);
                return;
            }
        };
        TRAY_MENU_VISIBLE.store(false, Ordering::Release);
        publish_job_status(
            &fallback_click_ui,
            format!("Converting to {}", target.label()),
            0.0,
            format!("0 / {} files", paths.len()),
            true,
        );
        spawn_conversion_job(
            fallback_click_ui.clone(),
            Arc::clone(&fallback_click_logger),
            Arc::clone(&fallback_click_jobs),
            job,
            paths,
            target,
        );
    });
    let cancel_jobs = Arc::clone(&job_state);
    let cancel_ui = ui.as_weak();
    ui.on_cancel_job(move || {
        if cancel_active_job(&cancel_jobs) {
            publish_job_status(
                &cancel_ui,
                "Cancelling",
                0.0,
                "Waiting for the current step",
                false,
            );
        }
    });
    let retry_jobs = Arc::clone(&job_state);
    let retry_ui = ui.as_weak();
    let retry_logger = Arc::clone(&logger);
    ui.on_retry(move || {
        let Some(request) = take_retry_request() else {
            publish_job_finished(
                &retry_ui,
                "Retry unavailable",
                "The previous request is gone",
                0.0,
            );
            return;
        };
        let job = match begin_job(&retry_jobs, request.target.label()) {
            Ok(job) => job,
            Err(error) => {
                retry_logger.line(format!("retry rejected: {error}"));
                publish_job_finished(&retry_ui, "Busy", error, 0.0);
                return;
            }
        };
        TRAY_MENU_VISIBLE.store(false, Ordering::Release);
        retry_logger.line(format!(
            "retry started files={} target={}",
            request.paths.len(),
            request.target.label()
        ));
        publish_job_status(
            &retry_ui,
            format!("Converting to {}", request.target.label()),
            0.0,
            format!("0 / {} files", request.paths.len()),
            true,
        );
        spawn_conversion_job(
            retry_ui.clone(),
            Arc::clone(&retry_logger),
            Arc::clone(&retry_jobs),
            job,
            request.paths,
            request.target,
        );
    });
    let dismiss_ui = ui.as_weak();
    let dismiss_jobs = Arc::clone(&job_state);
    ui.on_dismiss(move || {
        if let Some(ui) = dismiss_ui.upgrade() {
            ui.set_status_visible(false);
            ui.set_menu_visible(false);
            let running = dismiss_jobs
                .lock()
                .map(|state| state.active.is_some())
                .unwrap_or(false);
            if !running {
                let _ = ui.hide();
            }
        }
    });
    let reveal_ui = ui.as_weak();
    let reveal_logger = Arc::clone(&logger);
    ui.on_reveal_output(move || {
        let path = last_output().lock().ok().and_then(|output| output.clone());
        match path {
            Some(path) => match file_actions::reveal_in_explorer(&path) {
                Ok(()) => reveal_logger.line(format!("revealed output={}", file_name(&path))),
                Err(error) => {
                    reveal_logger.line(format!("reveal failed error={error}"));
                    publish_job_finished(&reveal_ui, "Open failed", error, 1.0);
                }
            },
            None => publish_job_finished(
                &reveal_ui,
                "No output",
                "There is no completed output to open",
                0.0,
            ),
        }
    });
    ui.set_dark_mode(app_settings.dark_mode);
    // Glass is retained in Slint as a future Settings option, but the default
    // settings file keeps the current menu opaque and flat.
    ui.set_glass_enabled(app_settings.glass_enabled);
    ui.set_menu_visible(false);
    ui.set_hovered(-1);
    ui.set_status_visible(false);
    ui.set_can_cancel(false);
    ui.set_can_reveal(false);
    ui.set_can_retry(false);
    ui.set_progress(0.0);
    ui.set_status(SharedString::from("Drop a file here"));
    ui.set_file_count(SharedString::from("1 file"));
    ui.set_file_size(SharedString::default());
    apply_radial_geometry(&ui, &["JPG", "PNG", "WEBP"]);
    ui.show().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    ui.hide().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;

    if let Ok(selection) = fallback_selection.lock() {
        if !selection.routes.is_empty() {
            TRAY_MENU_VISIBLE.store(true, Ordering::Release);
            let labels = selection
                .routes
                .iter()
                .map(|route| route.label())
                .collect::<Vec<_>>();
            let (file_count, file_size) = summarize_paths(&selection.paths);
            apply_radial_geometry(&ui, &labels);
            ui.set_file_count(SharedString::from(file_count));
            ui.set_file_size(SharedString::from(file_size));
            ui.set_status_visible(false);
            ui.set_menu_visible(true);
            if let Ok(hwnd) = hwnd_from_ui(&ui) {
                let mut point = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut point);
                    let (x, y) = overlay_position(point);
                    let _ = SetWindowPos(
                        hwnd,
                        Some(HWND_TOPMOST),
                        x,
                        y,
                        OVERLAY_SIZE,
                        OVERLAY_SIZE,
                        SWP_NOACTIVATE | SWP_NOSENDCHANGING | SWP_SHOWWINDOW,
                    );
                }
                unsafe { show_slint_menu(hwnd, &logger) };
            }
            logger.line("fallback radial menu shown from command-line file selection");
        }
    }

    let settings_ui = SettingsWindow::new().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    settings_ui.set_dark_mode(app_settings.dark_mode);
    settings_ui.set_glass_enabled(app_settings.glass_enabled);
    settings_ui.set_launch_at_login(app_settings.launch_at_login);
    settings_ui.hide().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;

    let save_ui = ui.as_weak();
    let save_logger = Arc::clone(&logger);
    let save_settings_ui = settings_ui.as_weak();
    settings_ui.on_save(move |dark_mode, glass_enabled, launch_at_login| {
        if let Err(error) = file_actions::set_launch_at_login(launch_at_login) {
            save_logger.line(format!("startup setting failed: {error}"));
            if let Some(radial) = save_ui.upgrade() {
                publish_job_finished(&radial.as_weak(), "Settings failed", error, 0.0);
            }
            return;
        }
        let updated = settings::Settings {
            version: 2,
            dark_mode,
            glass_enabled,
            launch_at_login,
        };
        match settings::save(&updated) {
            Ok(()) => {
                save_logger.line(format!(
                    "settings saved dark_mode={} glass_enabled={} launch_at_login={}",
                    dark_mode, glass_enabled, launch_at_login
                ));
                if let Some(radial) = save_ui.upgrade() {
                    radial.set_dark_mode(dark_mode);
                    radial.set_glass_enabled(glass_enabled);
                    publish_job_finished(
                        &radial.as_weak(),
                        "Settings saved",
                        "Appearance updated locally",
                        1.0,
                    );
                }
            }
            Err(error) => {
                save_logger.line(format!("settings save failed: {error}"));
                if let Some(radial) = save_ui.upgrade() {
                    publish_job_finished(&radial.as_weak(), "Settings failed", &error, 0.0);
                }
            }
        }
        if let Some(settings_window) = save_settings_ui.upgrade() {
            let _ = settings_window.hide();
        }
    });
    let close_settings_ui = settings_ui.as_weak();
    settings_ui.on_close_window(move || {
        if let Some(settings_window) = close_settings_ui.upgrade() {
            let _ = settings_window.hide();
        }
    });

    let history_ui = HistoryWindow::new().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    history_ui.set_dark_mode(app_settings.dark_mode);
    history_ui.set_summary(SharedString::from(history::summary(&history::load())));
    history_ui.hide().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    })?;
    let close_history_ui = history_ui.as_weak();
    history_ui.on_close_window(move || {
        if let Some(history_window) = close_history_ui.upgrade() {
            let _ = history_window.hide();
        }
    });

    let _tray_guard = match unsafe { create_tray(&logger) } {
        Ok(tray) => Some(tray),
        Err(error) => {
            logger.line(format!("tray icon unavailable: {}", error_text(&error)));
            None
        }
    };

    let overlay = std::rc::Rc::new(RefCell::new(None::<Overlay>));
    let timer_overlay = std::rc::Rc::clone(&overlay);
    let timer_ui = ui.as_weak();
    let timer_settings_ui = settings_ui.as_weak();
    let timer_history_ui = history_ui.as_weak();
    let timer_pdf_organize_ui = pdf_organize_ui.as_weak();
    let timer_pdf_organize_paths = Arc::clone(&pdf_organize_paths);
    let timer_pdf_organize_target = Arc::clone(&pdf_organize_target);
    let timer_shelf_ui = shelf_ui.as_weak();
    let timer_shelf_paths = Arc::clone(&shelf_paths);
    let timer_media_tool_ui = media_tool_ui.as_weak();
    let timer_media_tool_paths = Arc::clone(&media_tool_paths);
    let timer_media_tool_target = Arc::clone(&media_tool_target);
    let timer_image_tool_ui = image_tool_ui.as_weak();
    let timer_image_tool_paths = Arc::clone(&image_tool_paths);
    let timer_image_tool_target = Arc::clone(&image_tool_target);
    let timer_logger = Arc::clone(&logger);
    let timer_jobs = jobs();
    let cleanup_jobs = Arc::clone(&timer_jobs);
    let timer_shared = Arc::clone(&shared);
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(20),
        move || {
            if let Some(ui) = timer_ui.upgrade() {
                if let Some(request) = take_media_tool_request() {
                    let target = request.target;
                    if let Ok(mut pending) = timer_media_tool_paths.lock() {
                        *pending = Some(request.paths.clone());
                    }
                    if let Ok(mut pending) = timer_media_tool_target.lock() {
                        *pending = Some(target);
                    }
                    if let Some(window) = timer_media_tool_ui.upgrade() {
                        window.set_dark_mode(settings::load().dark_mode);
                        window.set_tool_title(SharedString::from(target.label()));
                        window.set_source_summary(SharedString::from(format!(
                            "{} file(s): {}",
                            request.paths.len(),
                            shelf_summary(&request.paths)
                                .lines()
                                .next()
                                .unwrap_or("local media")
                        )));
                        window.set_speed_visible(matches!(
                            target,
                            ImageTarget::VideoSpeed
                                | ImageTarget::AudioNormalize
                                | ImageTarget::AudioVisualizer
                                | ImageTarget::Gif
                        ));
                        window.set_duration_visible(
                            target != ImageTarget::AudioChannels
                                && target != ImageTarget::VideoSplit,
                        );
                        window.set_speed_visible(matches!(
                            target,
                            ImageTarget::VideoSpeed
                                | ImageTarget::AudioNormalize
                                | ImageTarget::AudioVisualizer
                                | ImageTarget::VideoFrames
                                | ImageTarget::Gif
                        ));
                        window.set_fourth_visible(matches!(
                            target,
                            ImageTarget::VideoRedact | ImageTarget::Gif
                        ));
                        window.set_start_label(SharedString::from(match target {
                            ImageTarget::VideoCrop => "Crop width (%)",
                            ImageTarget::VideoRedact => "X (%) or masks",
                            ImageTarget::VideoFrames => "Time (seconds)",
                            ImageTarget::VideoSplit => "Seconds per part",
                            ImageTarget::Gif => "FPS",
                            ImageTarget::AudioVisualizer => "Width (px)",
                            ImageTarget::AudioNormalize => "Target loudness (LUFS)",
                            ImageTarget::AudioChannels => "Channel count",
                            _ => "Start (seconds)",
                        }));
                        window.set_duration_label(SharedString::from(match target {
                            ImageTarget::VideoCrop => "Crop height (%)",
                            ImageTarget::VideoRedact => "Y (%)",
                            ImageTarget::VideoFrames => "Interval (seconds)",
                            ImageTarget::Gif => "Max width (px)",
                            ImageTarget::AudioVisualizer => "Height (px)",
                            ImageTarget::AudioNormalize => "True peak (dBTP)",
                            _ => "Duration (seconds)",
                        }));
                        window.set_speed_label(SharedString::from(match target {
                            ImageTarget::VideoRedact => "Width (%)",
                            ImageTarget::AudioVisualizer => "FPS",
                            ImageTarget::VideoFrames => "Frame count",
                            ImageTarget::Gif => "Max height (0=auto)",
                            ImageTarget::AudioNormalize => "Loudness range (LU)",
                            _ => "Speed multiplier",
                        }));
                        window.set_fourth_label(SharedString::from(match target {
                            ImageTarget::VideoRedact => "Height (%)",
                            ImageTarget::Gif => "Loop count (0=infinite)",
                            _ => "Fourth value",
                        }));
                        window.set_hint(SharedString::from(match target {
                            ImageTarget::VideoCrop => {
                                "The crop is centered; audio is preserved in the new MP4 copy."
                            }
                            ImageTarget::VideoRedact => {
                                "Single mask: X/Y/W/H. Multiple: x,y,w,h;x,y,w,h in the first field. Masks are burned into the new MP4; source is preserved."
                            }
                            ImageTarget::AudioNormalize => {
                                "Normalize creates an MP3 copy with the selected loudness profile."
                            }
                            ImageTarget::AudioVisualizer => {
                                "Creates a new MP4 waveform video with the selected canvas and FPS."
                            }
                            ImageTarget::AudioBleep => {
                                "Silences the selected interval and mixes a deterministic 1 kHz bleep."
                            }
                            ImageTarget::VideoFrames => {
                                "Exports a numbered PNG frame sequence into a new sibling folder."
                            }
                            ImageTarget::Gif => {
                                "Creates a GIF copy with controlled FPS, size and looping."
                            }
                            ImageTarget::VideoSplit => {
                                "Splits into MP4 parts in a new sibling folder."
                            }
                            ImageTarget::AudioChannels => {
                                "1 = mono, 2 = stereo; choose up to 8 output channels."
                            }
                            ImageTarget::VideoSpeed => "Video speed accepts 0.25x-4x.",
                            _ => "The source is preserved; output is a new sibling file.",
                        }));
                        window.set_start_seconds(SharedString::from(match target {
                            ImageTarget::VideoCrop => "80",
                            ImageTarget::VideoRedact => "33",
                            ImageTarget::AudioVisualizer => "1280",
                            ImageTarget::AudioNormalize => "-16",
                            ImageTarget::AudioChannels => "2",
                            ImageTarget::VideoSplit => "30",
                            ImageTarget::Gif => "15",
                            _ => "0",
                        }));
                        window.set_duration_seconds(SharedString::from(match target {
                            ImageTarget::VideoCrop => "80",
                            ImageTarget::VideoRedact => "33",
                            ImageTarget::AudioVisualizer => "720",
                            ImageTarget::AudioBleep => "1",
                            ImageTarget::VideoFrames => "1",
                            ImageTarget::Gif => "640",
                            ImageTarget::AudioNormalize => "-1.5",
                            _ => "30",
                        }));
                        window.set_speed(SharedString::from(match target {
                            ImageTarget::VideoSpeed => "2",
                            ImageTarget::VideoRedact => "34",
                            ImageTarget::AudioVisualizer => "25",
                            ImageTarget::AudioNormalize => "11",
                            ImageTarget::VideoFrames => "1",
                            ImageTarget::Gif => "0",
                            _ => "1",
                        }));
                        window.set_fourth_value(SharedString::from(match target {
                            ImageTarget::VideoRedact => "34",
                            ImageTarget::Gif => "0",
                            _ => "0",
                        }));
                        if let Some(first) = request.paths.first() {
                            start_media_preview(&window, first.clone(), target);
                        }
                        let _ = window.show();
                        timer_logger.line(format!(
                            "Media tool window opened target={} files={}",
                            target.label(),
                            request.paths.len()
                        ));
                    }
                }
                if let Some(request) = take_image_tool_request() {
                    let target = request.target;
                    if let Ok(mut pending) = timer_image_tool_paths.lock() {
                        *pending = Some(request.paths.clone());
                    }
                    if let Ok(mut pending) = timer_image_tool_target.lock() {
                        *pending = Some(target);
                    }
                    if let Some(window) = timer_image_tool_ui.upgrade() {
                        window.set_dark_mode(settings::load().dark_mode);
                        window.set_fifth_visible(false);
                        window.set_second_visible(true);
                        window.set_third_visible(true);
                        window.set_label5(SharedString::from("Fifth value"));
                        window.set_value5(SharedString::from("0"));
                        window.set_tool_title(SharedString::from(target.label()));
                        window.set_source_summary(SharedString::from(format!(
                            "{} image(s): {}",
                            request.paths.len(),
                            shelf_summary(&request.paths)
                                .lines()
                                .next()
                                .unwrap_or("local image")
                        )));
                        match target {
                            ImageTarget::Edit => {
                                window.set_mode(SharedString::from("edit"));
                                window.set_label1(SharedString::from("Brightness"));
                                window.set_label2(SharedString::from("Contrast"));
                                window.set_label3(SharedString::from("Hue"));
                                window.set_label4(SharedString::from("Saturation"));
                                window.set_fourth_visible(true);
                                window.set_label5(SharedString::from("Mode (0 color, 1 gray, 2 invert, 3 H-flip, 4 V-flip, 5/6/7 rotate)"));
                                window.set_fifth_visible(true);
                                window.set_value1(SharedString::from("8"));
                                window.set_value2(SharedString::from("8"));
                                window.set_value3(SharedString::from("2"));
                                window.set_value4(SharedString::from("0"));
                                window.set_value5(SharedString::from("0"));
                            }
                            ImageTarget::Compress => {
                                window.set_mode(SharedString::from("compress"));
                                window.set_label1(SharedString::from("Quality (1..100)"));
                                window.set_label2(SharedString::from("Max width (0=keep)"));
                                window.set_label3(SharedString::from("Max height (0=keep)"));
                                window.set_label4(SharedString::from("Format (0 WebP, 1 JPG)"));
                                window.set_fourth_visible(true);
                                window.set_value1(SharedString::from("82"));
                                window.set_value2(SharedString::from("0"));
                                window.set_value3(SharedString::from("0"));
                                window.set_value4(SharedString::from("0"));
                            }
                            ImageTarget::CompressPdf => {
                                window.set_mode(SharedString::from("compress-pdf"));
                                window.set_label1(SharedString::from("Mode (0 lossless)"));
                                window.set_label2(SharedString::from("150 DPI (1)"));
                                window.set_label3(SharedString::from("96 DPI (2)"));
                                window.set_label4(SharedString::from("Unused"));
                                window.set_fourth_visible(false);
                                window.set_second_visible(false);
                                window.set_third_visible(false);
                                window.set_value1(SharedString::from("0"));
                                window.set_value2(SharedString::from("0"));
                                window.set_value3(SharedString::from("0"));
                                window.set_value4(SharedString::from("0"));
                            }
                            ImageTarget::Collage => {
                                window.set_mode(SharedString::from("collage"));
                                window.set_label1(SharedString::from("Columns (1..8)"));
                                window.set_label2(SharedString::from("Cell size (px)"));
                                window.set_label3(SharedString::from("Gap (px)"));
                                window.set_label4(SharedString::from("Background (0..255)"));
                                window.set_fourth_visible(true);
                                window.set_value1(SharedString::from("2"));
                                window.set_value2(SharedString::from("320"));
                                window.set_value3(SharedString::from("16"));
                                window.set_value4(SharedString::from("245"));
                                window.set_label5(SharedString::from("Layout (0 grid, 1 row, 2 column)"));
                                window.set_fifth_visible(true);
                                window.set_value5(SharedString::from("0"));
                            }
                            ImageTarget::Background => {
                                window.set_mode(SharedString::from("background"));
                                window.set_label1(SharedString::from("Red (0..255)"));
                                window.set_label2(SharedString::from("Green (0..255)"));
                                window.set_label3(SharedString::from("Blue (0..255)"));
                                window.set_label4(SharedString::from("Padding (%)"));
                                window.set_fourth_visible(true);
                                window.set_value1(SharedString::from("24"));
                                window.set_value2(SharedString::from("32"));
                                window.set_value3(SharedString::from("48"));
                                window.set_value4(SharedString::from("8"));
                                window.set_label5(SharedString::from("Mode (0 solid, 1 gradient)"));
                                window.set_fifth_visible(true);
                                window.set_value5(SharedString::from("0"));
                            }
                            ImageTarget::Redact => {
                                window.set_mode(SharedString::from("redact"));
                                window.set_label1(SharedString::from("X (%) or masks"));
                                window.set_label2(SharedString::from("Y (%)"));
                                window.set_label3(SharedString::from("Width (%)"));
                                window.set_label4(SharedString::from("Height (%)"));
                                window.set_fourth_visible(true);
                                window.set_value1(SharedString::from("33"));
                                window.set_value2(SharedString::from("33"));
                                window.set_value3(SharedString::from("34"));
                                window.set_value4(SharedString::from("34"));
                                window.set_label5(SharedString::from("Mode (0 solid, 1 blur)"));
                                window.set_fifth_visible(true);
                                window.set_value5(SharedString::from("1"));
                            }
                            ImageTarget::Crop => {
                                window.set_mode(SharedString::from("region"));
                                window.set_label1(SharedString::from("X (%)"));
                                window.set_label2(SharedString::from("Y (%)"));
                                window.set_label3(SharedString::from("Width (%)"));
                                window.set_label4(SharedString::from("Height (%)"));
                                window.set_fourth_visible(true);
                                window.set_value1(SharedString::from("10"));
                                window.set_value2(SharedString::from("10"));
                                window.set_value3(SharedString::from("80"));
                                window.set_value4(SharedString::from("80"));
                                window.set_label5(SharedString::from("Aspect (0 free, 1 square, 2 16:9, 3 4:3)"));
                                window.set_fifth_visible(true);
                                window.set_value5(SharedString::from("0"));
                            }
                            ImageTarget::Annotate => {
                                window.set_mode(SharedString::from("annotate"));
                                window.set_label1(SharedString::from("Thickness (px)"));
                                window.set_label2(SharedString::from("Red (0..255)"));
                                window.set_label3(SharedString::from("Green (0..255)"));
                                window.set_label4(SharedString::from("Blue (0..255)"));
                                window.set_fourth_visible(true);
                                window.set_value1(SharedString::from("6"));
                                window.set_value2(SharedString::from("255"));
                                window.set_value3(SharedString::from("78"));
                                window.set_value4(SharedString::from("72"));
                                window.set_label5(SharedString::from("Mode (0 frame, 1 arrow, 2 highlight)"));
                                window.set_fifth_visible(true);
                                window.set_value5(SharedString::from("1"));
                            }
                            ImageTarget::Metadata => {
                                window.set_mode(SharedString::from("metadata"));
                                window.set_label1(SharedString::from("Title"));
                                window.set_label2(SharedString::from("Author"));
                                window.set_label3(SharedString::from("Comment"));
                                window.set_label4(SharedString::from("Unused"));
                                window.set_fourth_visible(false);
                                window.set_fifth_visible(false);
                                window.set_second_visible(true);
                                window.set_third_visible(true);
                                window.set_value1(SharedString::from(""));
                                window.set_value2(SharedString::from(""));
                                window.set_value3(SharedString::from(""));
                                window.set_value4(SharedString::from("0"));
                            }
                            _ => {}
                        }
                        if let Some(first) = request.paths.first() {
                            start_image_preview(&window, first.clone());
                        }
                        let _ = window.show();
                        timer_logger.line(format!(
                            "Image tool window opened target={} files={}",
                            target.label(),
                            request.paths.len()
                        ));
                    }
                }
                if let Some(paths) = take_shelf_request() {
                    if let Ok(mut pending) = timer_shelf_paths.lock() {
                        *pending = Some(paths.clone());
                    }
                    if let Some(window) = timer_shelf_ui.upgrade() {
                        window.set_dark_mode(settings::load().dark_mode);
                        window.set_items_summary(SharedString::from(shelf_summary(&paths)));
                        let _ = window.show();
                        timer_logger.line(format!("Shelf window opened files={}", paths.len()));
                    }
                }
                if let Some(request) = take_order_request() {
                    let target = request.target;
                    let paths = request.paths;
                    if target == ImageTarget::OrganizePdf {
                    if paths.len() != 1 {
                        publish_job_finished(
                            &ui.as_weak(),
                            "Organize unavailable",
                            "Drop exactly one PDF to organize pages",
                            0.0,
                        );
                    } else if let Some(source) = paths.first() {
                        match tanjerin_dragdrop_spike::pdf_conversion::pdf_page_count(source) {
                            Ok(page_count) => {
                                if let Ok(mut pending) = timer_pdf_organize_paths.lock() {
                                    *pending = Some(paths.clone());
                                }
                                if let Ok(mut pending) = timer_pdf_organize_target.lock() {
                                    *pending = Some(target);
                                }
                                if let Some(window) = timer_pdf_organize_ui.upgrade() {
                                    window.set_dark_mode(settings::load().dark_mode);
                                    window.set_window_title(SharedString::from("Tanjerin PDF Organize"));
                                    window.set_heading(SharedString::from("Organize PDF pages"));
                                    window.set_item_noun(SharedString::from("Page"));
                                    window.set_rotatable(true);
                                    window.set_order_label(SharedString::from("Page order (3,1:90,2). Add :90, :180 or :270 to rotate a page."));
                                    window.set_order_help(SharedString::from("Repeat or omit pages; output is a new lossless PDF and the source is preserved."));
                                    window.set_apply_label(SharedString::from("Create copy"));
                                    window.set_source_summary(SharedString::from(format!(
                                        "{} — {} page(s)",
                                        file_name(source),
                                        page_count
                                    )));
                                    set_default_pages(&window, page_count as usize);
                        start_pdf_thumbnails(&window, source.to_path_buf());
                                    let _ = window.show();
                                    timer_logger.line("PDF organize window opened");
                                }
                            }
                            Err(error) => {
                                timer_logger
                                    .line(format!("PDF organize request rejected error={error}"));
                                publish_job_finished(&ui.as_weak(), "Invalid PDF", error, 0.0);
                            }
                        }
                    }
                    }
                    if target == ImageTarget::VideoJoin {
                        if paths.len() < 2 {
                            publish_job_finished(
                                &ui.as_weak(),
                                "Join unavailable",
                                "Drop at least two videos to join",
                                0.0,
                            );
                        } else {
                            if let Ok(mut pending) = timer_pdf_organize_paths.lock() {
                                *pending = Some(paths.clone());
                            }
                            if let Ok(mut pending) = timer_pdf_organize_target.lock() {
                                *pending = Some(target);
                            }
                            if let Some(window) = timer_pdf_organize_ui.upgrade() {
                                window.set_dark_mode(settings::load().dark_mode);
                                window.set_window_title(SharedString::from("Tanjerin Video Join"));
                                window.set_heading(SharedString::from("Join videos"));
                                window.set_order_label(SharedString::from("Video order (for example: 3,1,2). You may repeat or omit videos."));
                                window.set_order_help(SharedString::from("The output is a new MP4; the source videos are preserved."));
                                window.set_apply_label(SharedString::from("Join videos"));
                                window.set_source_summary(SharedString::from(format!("{} video(s): {}", paths.len(), file_name(&paths[0]))));
                                set_default_pages(&window, paths.len());
                                start_video_thumbnails(&window, paths.clone());
                                window.set_item_noun(SharedString::from("Video"));
                                window.set_rotatable(false);
                                let _ = window.show();
                                timer_logger.line(format!("Video join order window opened files={}", paths.len()));
                            }
                        }
                    }
                }
                if TRAY_OPEN_REQUEST.swap(false, Ordering::AcqRel) {
                    ui.set_menu_visible(true);
                    ui.set_status_visible(false);
                    ui.set_hovered(-1);
                    apply_radial_geometry(&ui, &["JPG", "PNG", "WEBP"]);
                    if let Ok(hwnd) = hwnd_from_ui(&ui) {
                        let mut point = POINT::default();
                        unsafe {
                            let _ =
                                windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point);
                            let (x, y) = overlay_position(point);
                            let _ = SetWindowPos(
                                hwnd,
                                Some(HWND_TOPMOST),
                                x,
                                y,
                                OVERLAY_SIZE,
                                OVERLAY_SIZE,
                                SWP_NOACTIVATE | SWP_NOSENDCHANGING | SWP_SHOWWINDOW,
                            );
                            show_slint_menu(hwnd, &timer_logger);
                        }
                    }
                }
                if TRAY_SETTINGS_REQUEST.swap(false, Ordering::AcqRel) {
                    if let Some(settings_window) = timer_settings_ui.upgrade() {
                        let current = settings::load();
                        settings_window.set_dark_mode(current.dark_mode);
                        settings_window.set_glass_enabled(current.glass_enabled);
                        settings_window.set_launch_at_login(current.launch_at_login);
                        let _ = settings_window.show();
                        timer_logger.line("settings window opened from tray");
                    }
                }
                if TRAY_HISTORY_REQUEST.swap(false, Ordering::AcqRel) {
                    if let Some(history_window) = timer_history_ui.upgrade() {
                        history_window.set_dark_mode(settings::load().dark_mode);
                        history_window
                            .set_summary(SharedString::from(history::summary(&history::load())));
                        let _ = history_window.show();
                        timer_logger.line("history window opened from tray");
                    }
                }
                if TRAY_INSTALL_REQUEST.swap(false, Ordering::AcqRel) {
                    match file_actions::install_send_to_shortcut() {
                        Ok(()) => {
                            match file_actions::install_explorer_context_menu() {
                                Ok(()) => timer_logger.line(
                                    "Explorer SendTo and per-user context-menu fallbacks installed",
                                ),
                                Err(error) => timer_logger.line(format!(
                                    "Explorer context-menu fallback unavailable; SendTo remains installed error={error}"
                                )),
                            }
                            publish_job_finished(
                                &ui.as_weak(),
                                "Fallback ready",
                                "Tanjerin is available in Explorer Send To and file context menu",
                                1.0,
                            );
                        }
                        Err(error) => {
                            timer_logger.line(format!("SendTo install failed error={error}"));
                            publish_job_finished(&ui.as_weak(), "Fallback failed", error, 0.0);
                        }
                    }
                }
                if TRAY_QUIT_REQUEST.swap(false, Ordering::AcqRel) {
                    slint::quit_event_loop().ok();
                }
                if let Ok(mut current) = timer_overlay.try_borrow_mut() {
                    unsafe {
                        reconcile_slint(
                            &timer_shared,
                            &mut current,
                            &ui,
                            &timer_logger,
                            &timer_jobs,
                            thread_id,
                        )
                    };
                }
            }
        },
    );

    let result = slint::run_event_loop_until_quit().map_err(|error| {
        Error::new(
            windows::core::HRESULT(0x80004005u32 as i32),
            error.to_string(),
        )
    });
    timer.stop();
    if let Ok(mut current) = overlay.try_borrow_mut() {
        if let Some(value) = current.take() {
            unsafe { revoke_slint_overlay(value, &ui, &logger, &cleanup_jobs) };
        }
    }
    unsafe {
        let _ = UnhookWindowsHookEx(mouse);
        let _ = UnhookWindowsHookEx(keyboard);
    }
    logger.line("shutdown; hooks removed without suppressing input");
    result
}

fn run() -> Result<()> {
    run_slint_hybrid()
}

fn main() {
    if let Err(error) = run() {
        eprintln!("hybrid_drag_spike failed: {error:?}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_swaps_between_conversions_and_tools_mid_drag() {
        let convert = vec![MenuRoute::Convert(ImageTarget::Png)];
        let tools = vec![MenuRoute::Convert(ImageTarget::Crop)];
        let mut menu = MenuTargets {
            all: convert.clone(),
            visible: convert.clone(),
            convert_all: convert.clone(),
            tools_all: tools.clone(),
            ..MenuTargets::default()
        };
        assert!(!menu.sync_mode(false), "Shift alone keeps conversions");
        assert!(menu.sync_mode(true), "Alt switches to tools");
        assert_eq!(menu.visible, tools);
        assert!(!menu.sync_mode(true), "already in tools");
        assert!(menu.sync_mode(false), "releasing Alt returns to conversions");
        assert_eq!(menu.visible, convert);
    }

    #[test]
    fn alt_does_not_empty_the_menu_when_there_are_no_tools() {
        let convert = vec![MenuRoute::Convert(ImageTarget::Png)];
        let mut menu = MenuTargets {
            all: convert.clone(),
            visible: convert.clone(),
            convert_all: convert.clone(),
            ..MenuTargets::default()
        };
        assert!(!menu.sync_mode(true));
        assert_eq!(menu.visible, convert);
    }

    #[test]
    fn video_order_reorders_and_allows_repeats() {
        let paths = vec![
            PathBuf::from("one.mp4"),
            PathBuf::from("two.mp4"),
            PathBuf::from("three.mp4"),
        ];
        let ordered = reorder_paths(&paths, &[3, 1, 2, 1]).unwrap();
        assert_eq!(
            ordered,
            vec![
                paths[2].clone(),
                paths[0].clone(),
                paths[1].clone(),
                paths[0].clone()
            ]
        );
    }

    #[test]
    fn video_order_rejects_out_of_range_indexes() {
        let paths = vec![PathBuf::from("one.mp4"), PathBuf::from("two.mp4")];
        assert!(reorder_paths(&paths, &[1, 3]).is_err());
        assert!(reorder_paths(&paths, &[1]).is_err());
    }

    #[test]
    fn pdf_order_parser_accepts_rotation_suffixes() {
        assert_eq!(
            parse_pdf_page_order("3,1:90,2@270").unwrap(),
            vec![
                PdfPageSpec {
                    page: 3,
                    rotation: 0,
                },
                PdfPageSpec {
                    page: 1,
                    rotation: 90,
                },
                PdfPageSpec {
                    page: 2,
                    rotation: 270,
                },
            ]
        );
        assert!(parse_pdf_page_order("1:45").is_err());
    }

    #[test]
    fn redact_parser_accepts_multiple_masks() {
        let masks = parse_redact_regions("0,0,10,20;80 70 15 25").unwrap();
        assert_eq!(masks.len(), 2);
        assert_eq!(masks[1].width_percent, 15.0);
        assert!(parse_redact_regions("0,0,10").is_err());
    }
}
