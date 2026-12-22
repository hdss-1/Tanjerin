# AGENTS.md — Tanjerin for Windows

> Instructions for the AI coding agent. This document is the source of truth for the MVP implementation.  
> Working name: **Tanjerin** (do not use other people's names, logos or assets in the product).

## 1. Context and references

We are building a **fully offline file converter for Windows 11** with quick interaction right from Explorer. The user-scenario reference is **Tangerine for Mac**:

- **Reference project:** https://tangerineformac.com/
- Scenario described by the reference: the user starts dragging a file, presses `Shift`, a format menu appears, and the user drops the file onto the desired format.
- **Important:** this is a *UX reference*, not a technical specification for Windows. Do not copy the brand, source code, illustrations or interface pixel-for-pixel.

Technical sources:

- Slint: https://slint.dev/ and https://docs.slint.dev/latest/docs/slint/
- Rust for Windows: https://github.com/microsoft/windows-rs
- Windows OLE Drag & Drop: https://learn.microsoft.com/en-us/windows/win32/shell/dragdrop
- `IDropTarget`: https://learn.microsoft.com/en-us/windows/win32/api/oleidl/nn-oleidl-idroptarget
- Shell Clipboard Formats (`CF_HDROP`): https://learn.microsoft.com/en-us/windows/win32/shell/clipboard
- Low-level keyboard hook: https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc

**MVP goal:** the user can safely convert JPG / PNG / WebP files in 2–3 actions without uploading data to the internet, with a native `.exe` that works from the system tray.

## 2. Stack — do not change without documented justification

| Layer | Choice |
| --- | --- |
| Language and core | **Rust**, stable toolchain, edition per the currently supported version |
| UI | **Slint**, separate `.slint` components, GPU acceleration when the system supports it |
| Windows integration | **windows-rs** (`windows`/addressed crates as needed), Win32 + COM/OLE |
| MVP image conversion | Rust `image` crate, if the chosen codecs are supported with good quality; confirm with tests |
| Asynchronous work | Background Rust worker threads / channels; never block the UI |
| Settings | Local JSON with a versioned schema; SQLite is **not needed** for the MVP |
| Build | Cargo, `.exe`; add an installer only after a working MVP |
| CI | GitHub Actions on Windows, if the repository uses GitHub |

**Forbidden without approval:** C#, .NET, Electron, React/WebView, cloud conversion, analytics SDKs, requiring user registration, a mandatory online account.

## 3. Key technical risk: global Drag & Drop

The riskiest feature is the appearance of the radial menu **during an already started file drag from Explorer**.

- `RegisterDragDrop` + `IDropTarget` let *our window* accept an OLE drop, **but do not give global access to all current drag sessions**.
- Slint Drag & Drop inside its own window **does not replace** system integration with Explorer.
- `WH_KEYBOARD_LL` can report a `Shift` press, **but does not report the `IDataObject` and does not prove that a file is being dragged in the system**.
- An overlay window that appears in the middle of someone else's OLE drag session may not receive the needed events. This is a **hypothesis to verify**, not a ready architectural solution.
- Take into account DPI, multiple monitors, `Shift` as a standard Explorer modifier, process rights, key auto-repeat, `Esc` cancellation, and the absence of side effects for the original drag.

**Hard rule:** before implementing the large UI and many converters, perform **Phase 0: Windows feasibility spike**. Do not imitate "working" with an animation effect without a real `IDropTarget::Drop`.

### Safe fallback if zero-click cannot be implemented reliably

1. A **"Convert with Tanjerin"** command in the Explorer context menu / "Send to" (per-user integration, no admin rights, files passed via arguments).
2. Our own compact drop window or drag-to-tray/drop-zone.
3. File selection via the system dialog if shell integration is unavailable.

If the PoC fails, write up `docs/dragdrop-feasibility.md`: what was checked, on which Windows version, the actual limitations, and why the fallback was chosen. **Do not use DLL injection into Explorer, system patches, or UAC bypasses.**

## 4. Product requirements

### Must have (MVP)

- Windows 11 x64; Windows 10 — only after a compatibility check.
- Runs in the background, system tray with `Open`, `Settings`, `Quit` items.
- A separate stylish radial menu with `JPG`, `PNG`, `WebP` options.
- Conversion of one or more local JPG/PNG/WebP files.
- Strictly local processing with no uploading/transmitting files over the network.
- Do not modify or delete the sources. Save the result next to the original or in a directory chosen by the user.
- On a name collision, generate a safe non-overwriting name (`name-converted.webp`, `name-converted-2.webp`, ...).
- Notifications: `Converting…`, `Done`, `Failed`, with a clear reason for the error.
- Non-blocking UI, ability to cancel an operation, support for long paths and Unicode.
- Light and dark themes, correct High DPI / multi-monitor layout.
- An accessible conversion fallback scenario regardless of whether the global overlay succeeds.

### Not part of the MVP

Video/audio, PDF, OCR, HEIC/AVIF, large batch queues, accounts, payments, subscriptions, auto-updates, network integrations, Mac/Linux versions, 275 formats.

### UX rules

- Do not show unnecessary settings on screen during ordinary conversion.
- `Esc` closes the menu with no side effects.
- Selecting an unsupported format is impossible; an invalid drop is rejected gracefully.
- Errors do not reveal full paths to private files in telemetry/external services (there is no telemetry at all in the MVP).
- Background operations must not stop cursor movement and animations.

## 5. Project architecture

Create a Cargo workspace (or a single crate with clear modules, if a workspace is premature). Target structure:

```text
Tanjerin/
├── AGENTS.md
├── README.md
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── crates/
│   ├── app/                 # bootstrap, lifecycle, settings, orchestration
│   ├── win_integration/     # hotkey/hook, COM, native overlay window, shell
│   ├── converter_core/     # formats, validation, queue, output policy
│   └── image_converter/    # JPG/PNG/WebP conversion
├── ui/
│   ├── app.slint
│   ├── radial_menu.slint
│   └── settings.slint
├── assets/                 # our own assets only
├── docs/
│   ├── architecture.md
│   ├── dragdrop-feasibility.md
│   └── decisions/
├── tests/
│   └── fixtures/           # small test images
└── .github/workflows/
    └── windows.yml
```

Principle: `converter_core` **knows nothing about Win32 and Slint**. `win_integration` emits an event with a verified list of files, the selected action, and coordinates. The UI sends a command to the application layer through a channel. Win32/COM threads have explicit initialization and lifetime rules.

**Event model (a guideline, not a mandatory API):**

```rust
enum AppCommand {
    Convert { sources: Vec<PathBuf>, target: ImageFormat },
    Cancel { job_id: u64 },
    OpenSettings,
    Quit,
}

enum JobEvent {
    Started { job_id: u64 },
    Completed { job_id: u64, outputs: Vec<PathBuf> },
    Failed { job_id: u64, message: String },
    Cancelled { job_id: u64 },
}
```

Update the UI only from the main UI event loop; background worker threads must not touch Slint components directly. Use `slint::invoke_from_event_loop` or the documented mechanism for the chosen Slint version.

## 6. Step-by-step development plan

### Phase 0 — Feasibility spike: Explorer → Shift → Overlay → Drop

**Priority P0. Do not move on to the next phases until the result is recorded.**

- [ ] Create a minimal Rust Win32 prototype (`examples/dragdrop_spike.rs` or a separate bin).
- [ ] Implement a topmost overlay window that can be shown near the cursor during an active drag in Explorer.
- [ ] Add diagnostic detection of `Shift` (a hook or another safe mechanism) without suppressing system events.
- [ ] Correctly create an STA/OLE thread (`OleInitialize`), register a drop target, and guarantee `RevokeDragDrop`/resource release.
- [ ] Verify receiving a *real* `IDataObject` in `IDropTarget::DragEnter` / `Drop`, and extracting local paths via `CF_HDROP`.
- [ ] Test dragging from Explorer for one and several files, cancel, drop outside, switching monitors and DPI 100/150/200%.
- [ ] Verify there is no unwanted **Move** of the originals: only `DROPEFFECT_COPY` / safe actions. Do not delete source files.
- [ ] If the overlay does not reliably capture the active drag session, choose a fallback with evidence; record the limitations and an ADR.
- [ ] Produce a short video/screenshot demonstration and `docs/dragdrop-feasibility.md` with a results matrix.

**Gate:** there is a reproducible end-to-end demonstration of a real drop and transfer of file paths **or** a documented failure plus a verified fallback that works from Explorer. Do not claim zero-click is ready without a real test on Windows.

### Phase 1 — Skeleton + UI

- [ ] Set up the workspace, formatter, lint, tests and a `cargo build` on Windows.
- [ ] A Slint application with a tray icon, minimal settings, and lifecycle management.
- [ ] Create a transparent/semi-transparent radial menu with 3 sectors; the corresponding Win32 windows/their HWND — only through a confirmed API/backend, if needed.
- [ ] Support the Windows scale factor, monitor coordinates, safe area, dark/light theme, and keyboard closing.
- [ ] Connect the working mechanism for passing input files from Phase 0 (or the fallback) to the model/UI.

**Gate:** the application starts without a console in release, sits in the tray, the menu is shown and closed, and selecting a format starts a test job.

### Phase 2 — Real image conversion

- [ ] Define `ImageFormat`, a registry of supported conversion paths, and input validation by content/decoder (not only by extension).
- [ ] Implement JPG ↔ PNG, JPG ↔ WebP, PNG ↔ WebP with test images.
- [ ] Handle JPEG without alpha correctly; for RGBA→JPEG define a background (e.g. white) and document the setting.
- [ ] Save the result via a temporary file **in the same directory**, then a safe rename without overwriting other people's files.
- [ ] On error, delete our own temporary files, but never touch the source.
- [ ] Background tasks, cancel, progress messages, multiple input files in a queue.
- [ ] Anticipate large files, corrupted images, read-only directories, a busy file, non-standard names, and Unicode.
- [ ] Verify the quality of the resulting files by decoding and comparing sizes/metadata where applicable.

**Gate:** conversion of real files passes end-to-end, the source is unchanged, there is no silent overwrite, and no garbage is left on errors.

### Phase 3 — Windows polish and accessibility

- [ ] Smooth appearance animation and sector selection, without constant heavy redrawing when idle.
- [ ] System notifications/local statuses, clear errors, cancellation, opening the folder with the result.
- [ ] Shell fallback: per-user context menu **or** "Send to", without admin permissions; correct support for paths with spaces and multiple selection.
- [ ] Autostart — opt-in only, managed through settings.
- [ ] Behavior on Explorer restart, sleep/resume, multiple monitors, non-standard DPI, minimizing/exiting.
- [ ] Accessibility: focus, keyboard control, contrast, reduced motion where possible.

**Gate:** on a clean Windows 11 the scenario is understandable without instructions and stable after reopening the application.

### Phase 4 — Release readiness

- [ ] Windows CI: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, release build.
- [ ] Build a portable `.exe` with the needed runtime/asset resources; later — an installer with a correct uninstall.
- [ ] Check the licenses of Slint and every runtime/dependency; prepare `THIRD_PARTY_NOTICES.md` before publishing.
- [ ] Verify there are no network calls during conversion; any update check only separate and opt-in in a future version.
- [ ] A step-by-step README: running, system requirements, features, known limitations, supported formats.
- [ ] Pass the manual regression checklist on a real Windows 11 x64.

**Gate:** a clean build, a reproducible installer/portable package, no critical defects and no hidden network dependencies.

## 7. Test matrix (mandatory)

1. Sources: Explorer (local folder), Desktop, a folder with Unicode/emoji, a long path, an OneDrive placeholder (if not downloaded — show an error, do not initiate hidden network access), a network drive (if supported).
2. Files: JPG, PNG with alpha, WebP, a corrupted file, an empty file, 50+ files, an unsupported type.
3. Actions: drag → Shift → drop, releasing Shift, `Esc`, drop outside, quick repeated operations, double press.
4. Monitors: 100%, 150%, 200%, negative virtual-screen coordinates, moving the menu across the border of two displays.
5. System: Explorer restart, sleep/wake, a regular user without admin, theme changes, high-contrast.
6. Reliability: cancel during conversion, read-only output, collision, disk full, process exit while converting.

If there is no physical Windows machine for a scenario, explicitly mark the status `NOT TESTED`; do not treat Linux/Wine as proof that Windows drag-and-drop works.

## 8. Security, privacy, licensing

- The application is **offline-first**: no account, no cloud APIs, no sending of files/metadata.
- Do not run `cmd /c` or shell commands based on a file name. In the future, run external converters only with escaped arguments through a safe process API.
- Do not require UAC/admin rights; do not inject into Explorer, install drivers, or global DLL hooks.
- Treat file paths as untrusted input: Unicode, symlinks, permissions, race conditions, invalid names, empty files.
- By default, logs must not include document contents or users' full paths; debug logs are opt-in.
- Conversion must never delete the original. For name conflicts — only a new path or explicit consent to replace in a future version.
- Do not promise PDF/video/HEIC support until codecs and tests exist; when adding FFmpeg/other engines, separately check the licensing and distribution terms.

## 9. AI agent working rules

1. **First** read this document and the reference. Do not start with designing a marketing landing page.
2. Check the API documentation and crate versions before changing dependencies. Pin compatible versions in `Cargo.lock`.
3. Start with **Phase 0**, because global drag-and-drop is the project's central risk.
4. Make small, verifiable changes. After each stage run the available checks (`cargo fmt`, `cargo clippy`, `cargo test`, `cargo build`).
5. Do not claim that a Windows feature has been verified if you have no Windows environment: write `NOT TESTED ON WINDOWS`.
6. Do not replace system Drag & Drop with reading the Clipboard or the current Explorer selection without explaining the UX change to the user.
7. On a technical blocker, document the exact limitation, the minimal experiment, and a safe fallback. Do not invent a successful result.
8. Do not add functionality beyond the MVP until the gates of the previous phases are passed.
9. At the end of each work step, report: **what was done**, **what was actually verified**, **what was not verified**, **what the next step is**.
10. Keep in mind that Slint is its own UI toolkit; "native application" here means a desktop `.exe` using Windows APIs, **not** standard WinUI controls.

## 10. The agent's first task — perform now

**Task P0-001: Verify system Drag & Drop from Explorer into a window shown during the drag.**

Result of the task:

- a minimal compilable Rust PoC with a Win32 message loop, STA/OLE and `IDropTarget`;
- on `Shift` during a potential drag session, an attempt to show a target overlay near the cursor;
- output to a local diagnostic log of the result of `DragEnter` / `DragOver` / `Drop`, and on a successful `CF_HDROP` — the number of files received (full paths — only in opt-in mode);
- instructions for manual verification on Windows 11;
- the document `docs/dragdrop-feasibility.md` with the actual results and a decision: `GO` / `GO_WITH_FALLBACK` / `BLOCKED`.

**Do not start implementing conversion until the decision on Task P0-001 is made.**
