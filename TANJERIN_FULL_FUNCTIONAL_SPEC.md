# TANJERIN — full functional plan for a Windows application

> **Purpose:** a single document for the AI coding agent. Implement in **Tanjerin** automatic detection of dragged files, a context-aware conversion menu, file tools and actions. The user-scenario reference is **Tangerine for Mac**: https://tangerineformac.com/  
> **Platform:** Windows 11, native **Rust + Slint + windows-rs** application (Win32/COM). **Offline-first, no Electron, C# or cloud processing.**  
> **Research as of:** 19 October 2026  
> **Status:** product specification + implementation plan. It does **not** assert that unverified conversion routes already exist in Tangerine, or that an API for global DnD in Windows has already been solved.  
> **Relation:** supplements the existing `AGENTS.md`; does not cancel the mandatory feasibility spike for Windows global Drag & Drop.

---

## 0. What is known about the reference, and what is not

**Confirmed by official sources:**

- The reference advertises **275 conversion routes**, **26 advanced file tools** and **6 file actions**. These are marketing totals, **not a published matrix of all 275 exact pairs**.
- When dragging, Shift opens the conversion wheel; in the Mac version Command opens file tools and Control opens actions. The menu shows **only actions matching the file type**.
- Saving the converted/edited **copy next to the source**, local processing with no upload to a server, and support for dragging several compatible files.
- The official `/tools` page **lists 22 tools by name**. The official App Store listing additionally **explicitly mentions** QR code reading, PDF splitting, and building a PDF from images (at least 25 distinguishable functions in total). The names and boundaries of **all 26** cannot be reconstructed unambiguously from public sources. Do not invent an "official 26th tool".
- The Mac App Store additionally mentions a progress window for operations, showing the result in Finder, working from the menu bar, batch operations, a 20-file trial, and a one-time purchase. **Monetization is not required for Tanjerin unless the user requests it.**

**Not confirmed:** the complete item-by-item list of 275 `source -> target` pairs, the exact list of all 26 tools, the specific limitations of each codec, the internal implementation of the Mac application. **Our** capability matrix below is a product plan: routes must be considered implemented **only after real engine verification and tests**.

**Sources:**

1. Official site and supported families: https://tangerineformac.com/
2. Official descriptions of the advanced tools: https://tangerineformac.com/tools
3. Official press kit and menu behavior: https://tangerineformac.com/press
4. Official App Store listing (including additional features): https://apps.apple.com/us/app/tangerine-file-converter/id6813034065?mt=12

**Do not confuse the reference** with unrelated "tangerine-windows" projects and similar domains: their capabilities cannot be attributed to the official Tangerine for Mac.

---

## 1. Target user scenario (mandatory)

1. In Windows Explorer the user **starts a real OLE drag of one or more files**.
2. Tanjerin recognizes the drag session and extracts the list of **local paths** (when available and permitted). A merely held left mouse button or a selected file without dragging **does not count** as a file drag session.
3. The user **presses Shift during the drag** → the **Convert** wheel opens near the cursor. Shift in ordinary work, without dragging a file, **never opens the menu**.
4. The choice of formats is computed **from the content and type of the specific files**. Do not show JPG for an ordinary MP3, and do not offer "convert JPG to JPG".
5. The user hovers over a sector and drops the file onto it → the conversion / tool / action starts.
6. A small progress card opens; the result is created next to the original; there are `Open folder`, `Open output`, `Copy path`, `Retry`.
7. The source is always preserved during conversion and editing. Only the explicitly chosen **Move** action may move the original.
8. `Esc` cancels the wheel; if the drag is cancelled, the wheel is hidden too. On a menu/engine error, do not leave a transparent or gray overlay hanging.

**User requirement for Shift:** the menu does not appear from Shift by itself. For the current implementation we use `hide_on_shift_release = true` (as separately requested). For full compatibility with the Mac reference we add an **optional** setting `sticky_wheel_after_key_release = true` (where the wheel stays until Drop/Esc). Never mix these scenarios implicitly.

### Three context wheels

| Wheel | Proposed Windows shortcut | Contents | When available |
|---|---|---|---|
| **Convert** | `Shift` during drag | Output formats | If there is at least one verified route |
| **Tools** | Configurable, default `Alt+Shift` during drag | Only applicable tools | By type, count, available codecs |
| **Actions** | Configurable, default `Ctrl+Shift` during drag | Copy, Move, Copy Path, Terminal, Float, Windows Share | Files and folders, even of unknown types |

> In Windows, Shift/Ctrl/Alt change the standard drag & drop semantics. **Do not intercept keys blindly and do not promise that the OLE payload is available globally**. First prove stable operation from Explorer on a test prototype. If there are problems: the supported fallback is the Explorer context command **"Convert with Tanjerin"** / `Open with Tanjerin` / a separate drop zone. Neither hooks nor `RegisterDragDrop` alone provide global reading of someone else's drag session.

### Controls and UX

- A window without a frame and without an opaque rectangular background, adapting to DPI and multiple monitors.
- Selection by mouse and, in keyboard mode, by arrows; Enter — apply; Esc — cancel.
- Do not block Explorer's main drag operation if the menu is not selected.
- Highlight a sector only if a really supported handler exists.
- Too many actions: show the first useful group + `More`, rather than creating 20 unreadable petals.
- Marking complex tools (`Trim video`, `Edit photo`) opens a **real settings window** before rendering the result.
- Show the name/number of files, the actually detected format, and an estimate of size/time for heavy tasks.
- Keep a stable item order during the drag; do not rearrange petals under the cursor.

---

## 2. Critical: automatic file detection

**Tanjerin's core value:** the menu depends on recognized content, not on a hardcoded `[JPG, PNG, WEBP]` array.

### 2.1 Input object

```rust
struct DragPayload {
    files: Vec<DetectedItem>,
    origin: DragOrigin,
    drag_session_id: u64,
}

struct DetectedItem {
    path: std::path::PathBuf,
    kind: FileKind,               // Image, Audio, Video, PDF, Document, ...
    format: FileFormat,           // Jpeg, Png, Mp3, ...
    is_directory: bool,
    size_bytes: Option<u64>,
    verified: bool,               // parsed/magic/header validated
    capabilities: Vec<ActionId>, // registry-derived, not guessed
}
```

This is a **proposed** model, not a ready API.

### 2.2 Detection order

1. Verify that the source is a real file drag and safely obtain real file system paths. If only virtual shell objects or file descriptors are present, **do not claim support** until it is explicitly implemented.
2. Separate folders, regular files, links, inaccessible items, network and cloud-placeholder files.
3. Determine the format by extension as a quick **preliminary** signal: `.jpg/.jpeg`, `.tif/.tiff`, `.md/.markdown`, `.heic/.heif`, etc.
4. Refine by **magic bytes / container / MIME / header** and validate with a parser: JPEG/PNG/PDF, RIFF, Matroska/WebM, ISO BMFF (`mp4`, `mov`, `heic`, `m4a`), ZIP/Office, OGG, FLAC, WAV, archives, etc.
5. For `.docx/.xlsx/.pptx/.epub`, parse the **ZIP container** structure rather than accepting any ZIP as Office.
6. For `.csv/.tsv/.txt/.md/.srt/.vtt`, determine the encoding/text and format by content; for CSV check delimiters, quoting and BOM. CSV/TSV cannot be reliably recognized from a single line.
7. For video/audio, probe with FFprobe (stream metadata). An MP4 without an audio track **must not** offer "Extract MP3".
8. For PDF, check encryption, page count, restrictions, and renderer availability.
9. For unknown/corrupted files, hide unsupported conversion but keep suitable `Actions`.
10. Cache information only for the duration of the drag/job (without persisting private content).

### 2.3 Capability Registry — the source of truth for the menu

```rust
struct ConversionCapability {
    id: &'static str,          // "image.jpeg.to.webp"
    source: FileFormat,
    target: FileFormat,
    min_items: usize,
    max_items: Option<usize>,
    can_batch: bool,
    engine: EngineId,
    readiness: Readiness,     // Implemented / Experimental / Unavailable
    conditions: Vec<Rule>,   // audio stream, password, dependencies, etc.
}
```

**Mandatory:** `show_in_menu = readiness == Implemented && can_run(payload)`. Do not add potential formats just because an enum is written. Every converter has `probe`, `validate`, `execute`, `progress`, `cancel`, `verify_output`.

**For batch**, by default show the **intersection** of conversions that suit *all* selected files. An alternative `partial batch` is allowed only after an explicit warning "7 of 10 will be processed"; incompatible files must never be renamed or deleted. Example: `.heic + .png` at the same time → JPG (both support JPG); `.mp3 + .docx` → no false common format.

### 2.4 Dynamic menu examples

| Dragging | Convert: expected available targets after tests | Tools | Actions |
|---|---|---|---|
| `photo.jpg` | PNG, WEBP, HEIC, AVIF, TIFF, BMP, PDF | Compress, Edit, Annotate, Background, Crop, Redact, Metadata | all suitable |
| `picture.svg` | JPG, PNG, WEBP, PDF, etc. if a renderer is present | only verified image tools | all |
| `song.flac` | MP3, M4A, WAV, OGG, OPUS, AIFF, WMA | Normalize, Trim, Channels, Bleep, Visualizer, Compress | all |
| `movie.mov` | MP4, MKV, WEBM, AVI, WMV, GIF, MP3 **if there is audio** | Trim, Crop, Speed, Split, Frames, Redact, Compress | all |
| `file.pdf` | DOCX, PPTX, XLSX, JPG, PNG, EPUB, TXT, MD; PAGES if separately implemented | Merge (multiple), Organize, Split, Compress, Metadata | all |
| `sheet.csv` | XLSX, ODS, TSV, PDF if verified implementation | Metadata/Compress only if valid for text | all |
| `deck.pptx` | PDF, JPG, PNG | only those implemented for this kind | all |
| `captions.srt` | VTT, TXT | — | all |
| `archive.rar` | ZIP/TAR if correct unpacking and repacking | Extract (proposed feature) | all |
| `Folder/` | — | — | Copy, Move, Copy Path, Terminal, Float, Share |
| `unknown.xyz` | — | — | Copy, Move, Copy Path, Terminal, Float, Share |

**Important:** this is the **expected Tanjerin design**, not proof that the Mac application has each specific arrow. Show only tested routes.

---

## 3. Conversion — full coverage of the official site's categories

### 3.1 Images

**Officially listed:** input/output `JPG/JPEG`, `PNG`, `WebP`, `HEIC`, `TIFF`, `AVIF`, `BMP`; **PDF — export**; **SVG — input only**. The site does not state that SVG is saved as a target format.

**Implementation tasks:**

- Detect `.jpg/.jpeg`, `.png`, `.webp`, `.heic/.heif`, `.tif/.tiff`, `.avif`, `.bmp`, `.svg`.
- Routes between supported raster formats — according to the codecs actually available. Never include a `source == target` option as a "conversion".
- Image → PDF (one page for a single image; **several images → a single PDF** as a separate operation).
- Parameters as needed: `quality`, `lossless`, dimensions, alpha policy, color profile/ICC, EXIF orientation, multi-page TIFF, WebP/AVIF animation (if unsupported — warn).
- Missing alpha in JPG: an explicit background color, no black artifacts.
- SVG: a safe parser, limits on external resources and raster size; no network downloads.

**Special verification:** HEIC/AVIF encoding, library licenses, and correctness of animated and multi-page images.

### 3.2 Audio

**Officially listed:** `MP3`, `M4A`, `WAV`, `FLAC`, `OGG`, `Opus`, `AIFF`, `WMA`.

- Convert between the listed formats **only for codec/container combinations that are actually supported**.
- Input: recognize the format/codec, duration, channels, sample rate, bitrate, embedded cover/metadata.
- Settings: quality/bitrate, sample rate, mono/stereo, keeping/clearing metadata, cover art, lossless mode, gapless support where applicable.
- `OGG` is a container, `Opus` is a codec; `M4A` is a container. Do not confuse the container and the content.
- Cancellation of large operations, clipping control, preparing adequate defaults.

### 3.3 Video

**Officially listed:** `MP4`, `MOV`, `MKV`, `WebM`, `AVI`, `WMV`, `GIF`; **MP3 export** as audio extraction from video.

- Remuxing (`stream copy`) where the target container allows; otherwise transcoding.
- Video → MP3 only if an audio stream is present.
- Video → GIF with control of FPS, size, palette, and limits on duration/memory.
- Presets for quality, resolution, FPS, H.264/H.265/AV1 (only where licensed codecs are available), transfer of subtitles/chapters when compatible.
- Support for GIF input and its conversion to video is a **separate Tanjerin decision**; the official site places GIF in the Video section, but a detailed two-way matrix is not published.
- In the UI, explain when a conversion is lossy or when the video will become much larger.

### 3.4 PDF — source file

**Official list of targets:** `DOCX`, `PAGES`, `PPTX`, `XLSX`, `JPG`, `PNG`, `EPUB`, `TXT`, `MD`.

- `PDF -> JPG/PNG`: **all pages**, images with a target of **300 DPI** per the reference, names like `name-page-001.png`, and an output folder for a multi-page document.
- `PDF -> DOCX/Pages/PPTX/XLSX`: do not simply swap the extension. This will need extraction of structure/text/tables and/or OCR, quality checks, and warnings about layout changes.
- `PDF -> TXT/MD/EPUB`: text PDFs separately from scans; for scans explicitly offer local OCR (if installed) or report the limitation.
- `PDF -> PAGES` is a macOS-specific target: for Windows **defer** until a real reliable local converter exists; do not show a fake item.
- Encrypted PDF: ask for the password via a local dialog; do not log the password.
- Implement `PDF -> PNG/JPG/TXT` first, then Office and EPUB.

### 3.5 Documents and e-books

**Officially listed:** `DOCX`, `PAGES`, `Markdown/MD`, `TXT`, `EPUB`; `RTF`, `RTFD`, text clippings — **input only**; `HTML` — **export**.

- Create a registry of supported pairs based on the real engine; **do not automatically promise any pair between formats**.
- `DOCX -> PDF`, `TXT/MD/RTF -> PDF/HTML`, `DOCX -> TXT/HTML`, `EPUB -> TXT/HTML` — Tanjerin candidates, enable only after tests.
- `PAGES`, `RTFD`, macOS text clipping are complex Apple formats; in Windows explicitly mark them as **best effort / unsupported** until there is a reliable local implementation.
- Check UTF-8/UTF-16/BOM, lists, tables, images, footnotes and encodings separately.
- Separate the modes: preserving formatting (layout fidelity) and text extraction.

### 3.6 Presentations

**Officially:** `PPT/PPTX -> PDF, JPG, PNG`, where **PPT is input only**; also `PDF -> PPTX`.

- For PPTX: export all slides (as PDF or a JPG/PNG sequence); configurable resolution and slide naming.
- PPT (`.ppt`) is read only; do not create `.ppt` as output.
- PDF -> PPTX may create page images on slides or try to restore editable elements — **choose the mode separately and explain the difference**.
- Check for font availability and do not launch a GUI Office in the background automatically without consent.

### 3.7 Spreadsheets

**Officially:** `XLSX`, `ODS`, `CSV`, `TSV`; `XLS` — **input only**; `PDF` — **export**.

- Conversions between XLSX/ODS/CSV/TSV via the engines actually available; XLS is read but not offered as an output.
- In CSV/TSV: choice of sheet, delimiter, encoding, quote policy, locale, decimal separator.
- Warn about loss of formulas, formatting, charts and multiple sheets when going to CSV/TSV.
- XLSX/ODS -> PDF with a choice of sheets and fit-to-page.
- Check date and number types, leading zeros and BOM.

### 3.8 Subtitles

**Officially:** `SRT`, `VTT`, **TXT export**.

- `SRT <-> VTT`, `SRT/VTT -> TXT`.
- Preserve timings and positions, convert style syntax only according to the format rules.
- TXT export — decide in the UI: text only or text with timestamps.

### 3.9 Archives

**Officially:** `ZIP`, `TAR`, `GZIP`; `RAR` — **input only**.

- Creating ZIP/TAR/GZIP where applicable; reading/extracting ZIP/TAR/GZIP/RAR (if a verified local decoder is present).
- RAR **must never be shown as a target format** if no implementation exists.
- `GZIP` compresses a stream/single file, `TAR` bundles a set of files; for directories use TAR.GZ rather than presenting `.gz` as a universal ZIP archive.
- For `RAR -> ZIP`: temporarily extract to a safe folder, then pack; check size, count and paths.
- Protection against zip-slip (`../`), symlink escape, archive bombs and huge attachments; resource limits.

### 3.10 Summary matrix of directions (a plan, not a list of the official 275 pairs)

| Source family | Target family / formats from the public reference | Caveat |
|---|---|---|
| Images | JPG, PNG, WebP, HEIC, TIFF, AVIF, BMP; PDF | SVG input only, PDF output only in the image flow |
| Audio | MP3, M4A, WAV, FLAC, OGG, Opus, AIFF, WMA | Real pairs depend on codecs |
| Video | MP4, MOV, MKV, WebM, AVI, WMV, GIF; MP3 | MP3 only with audio |
| PDF | DOCX, PAGES, PPTX, XLSX, JPG, PNG, EPUB, TXT, MD | 300 DPI for page images |
| Documents | DOCX, PAGES, MD, TXT, EPUB; HTML export | RTF/RTFD/clippings — input |
| Slides | PPT/PPTX -> PDF/JPG/PNG | PPT input only |
| Sheets | XLSX, ODS, CSV, TSV; PDF export | XLS input only |
| Subtitles | SRT, VTT; TXT export | Explicit timestamps |
| Archives | ZIP, TAR, GZIP | RAR input only |

**Completeness criterion:** not "reach the number 275 at any cost", but to have a trustworthy registry of verified `source -> target` pairs that can be counted automatically. Show the number of Tanjerin-supported pairs in the interface only from the tested registry; do not copy the figure 275 until actual coverage is reached.

---

## 4. Advanced file tools — everything publicly identified

Below are the **22 tools explicitly listed on the official `/tools`**, with their exact purpose. These are not just button names: each interactive tool must have a working settings window, a preview, and saving of a **new copy**.

### 4.1 General tools (2)

**T01 — Compress** `[official /tools]`
- For images, video, audio, PDF where an applicable handler exists; the App Store confirms these classes.
- Presets, target file size, reduction percentage; for images — the option to resize.
- Show an estimate of the result, keep the original, report if reduction is impossible.

**T02 — Edit metadata** `[official /tools]`
- Read, search, change and delete available metadata: EXIF/GPS, camera, date, author, tags, track/chapter metadata.
- An option `Remove all privacy metadata` with confirmation and a preview of the fields that will be removed.
- Do not promise editing of all unknown metadata fields.

### 4.2 Images (6)

**T03 — Edit photos**
- Live preview, exposure/brightness, contrast, highlights/shadows, saturation, temperature, tint, sharpness/detail, clarity, dehaze, grain, noise reduction, and effects/presets.
- Undo/reset, export of a copy.

**T04 — Annotate photos**
- Arrows, lines, text, shapes, markers, numbered callouts, magnifiers/loupes, image insertion, freehand drawing, highlighting.
- Drag handles, layer editing, Undo/Redo, export.

**T05 — Add a background**
- Place the photo on a solid color, gradient or another image; canvas size, aspect ratio, padding, corners, shadow, blur.
- Export as a single new image.

**T06 — Crop images**
- Free-form frame, aspect ratio presets, custom ratio, exact pixel dimensions, batch mode where permissible.

**T07 — Redact photos**
- Cover private areas with color or blur; several movable masks.
- Local face and text detection **only if an on-device model/OCR is present**; no network.
- **Verify** that redacted pixels are irreversibly baked into the export and that the original data is not retained in metadata/thumbnails.

**T08 — Create a collage**
- Several images: grid, row, column, featured, manual ordering; spacing, background, rounded corners, final dimensions.

### 4.3 Video (7)

**T09 — Trim video**
- Choose exact `start/end`, frame stepping, preview, save a new clip.

**T10 — Crop video**
- Frame + exact dimensions, preserve original audio, preview of the final frame.

**T11 — Change video speed**
- Slow down/speed up, optional pitch preservation, support for silent video.

**T12 — Join videos**
- Several clips (MP4/MOV/MKV are officially stated): reordering, a single MP4, canvas based on the first clip; report FPS/size/codec mismatches.

**T13 — Save video frames**
- Selecting specific frames and exporting full-size PNGs, frame stepping.

**T14 — Split video**
- Cut at points or into equal parts, each fragment as a separate file in a shared output folder.

**T15 — Redact video**
- Several blur/color masks, a time interval for each, preview, render without keeping unmasked frames in the output.

### 4.4 Audio (5)

**T16 — Normalize volume**
- Target loudness/LUFS, loudness range, true peak, input/output comparison, a new file.

**T17 — Create an audio visualizer**
- From audio produce an MP4 with an animated waveform or a static picture; landscape/portrait/square.

**T18 — Trim audio**
- Waveform editor, exact start/end, trimming silence **at the edges only**, interactive listening.

**T19 — Convert audio channels**
- Mono/stereo, independent left/right levels, listening to each channel, correct downmixing.

**T20 — Bleep audio**
- Insert a replacement tone into marked intervals, move and change boundaries, A/B preview; the result is baked into the file.

### 4.5 PDF (2)

**T21 — Merge PDFs**
- Several documents, order from the file selection, drag-reorder, merge into a PDF.

**T22 — Organize PDF pages**
- Page thumbnail view, moving, rotating, duplicating, deleting, export of a new copy.

### 4.6 Additionally explicitly mentioned in official sources (3 more)

**T23 — Create a PDF from images** `[official site + App Store]`
- Several images of different formats → a single PDF, one page per image; sorting and choosing the order.

**T24 — Split PDFs** `[official App Store]`
- Splitting a PDF into individual pages or by ranges; a separate action from reorder/organize.

**T25 — Read QR codes** `[official App Store]`
- Extract text/URL from a QR code locally from an image/PDF (the latter — when PDF rendering is supported); show the content, **do not open links automatically**.

### 4.7 Unconfirmed remainder up to the advertised "26"

**T26 — unknown for now.** The official main page claims 26, but the public detailed pages + the App Store description allow us to unambiguously name **25 distinct capabilities**, listed above. **Do not present an invented 26th item as a Tangerine feature.**

**A proposal solely for Tanjerin:** `Extract archive` for ZIP/TAR/GZIP/RAR (useful and follows from archive support), but **mark it as `Tanjerin extension`**, not "official tool #26". **Remove audio from video** can also be added as our own improvement, but we have no official confirmation of this as a separate tool.

---

## 5. File Actions — 6 actions and Windows equivalents

File actions must work **with folders, unknown formats, single and mixed selections**, even if there are no conversions.

| Mac original | What it does | Tanjerin implementation for Windows |
|---|---|---|
| **AirDrop** | Sends a file/folder to another device through the macOS picker | **Windows Share / Nearby sharing** (if the system interface is available) instead of AirDrop; do not promise an API until integrated |
| **Float** | A floating shelf, pinned to a screen edge; transferring files into another application | A compact **Floating Shelf** that keeps references to files, with drag-out, pin/unpin, and closing |
| **Copy** | Copy file objects to the clipboard for Paste in Finder | Put **file-drop** objects on the Windows clipboard (`CF_HDROP`/Shell IDataObject), not just path strings |
| **Move** | Choose a destination and move the originals | Directory selection, conflict/ACL checks, move via the file API, an error report; explicit confirmation |
| **Copy Path** | Full paths as text, one per line | UTF-16/Unicode-text clipboard, several files separated by `\r\n`, quotes per setting |
| **Terminal** | Open the folder (or the file's parent directory) in Terminal / iTerm2 | Open Windows Terminal / PowerShell / CMD in the target directory; handle special characters correctly |

**System integration:** do not pretend AirDrop exists on Windows. If there is no system share/nearby API in a specific Windows version, hide the unavailable item or use an honestly named replacement. `Float` does not copy the file itself until the user performs an explicit operation; the drop-out must go through a real OLE mechanism.

---

## 6. Item visibility logic — NOT hardcoded by extension

**Algorithm:**

```text
on_drag_begin(shell_data):
  files = safely_resolve_local_file_paths(shell_data)
  if files.empty: no_menu
  detected = parallel_probe(files, bounded_worker_pool)
  capability_set = capability_registry.filter(enabled && probe_ok)

on_shift_during_real_drag:
  menu = list_conversions_applicable_to_all_files(detected)
  if menu.empty: show_no_conversions_or_do_nothing
  else: show_menu_at_cursor(menu)

on_tools_shortcut_during_real_drag:
  menu = list_tools_applicable_to_selection(detected)

on_actions_shortcut_during_real_drag:
  menu = list_file_actions(detected)

on_drop_on_enabled_segment(segment_id):
  validate_all_sources_still_exist()
  create_job_from_registered_action(segment_id, selection)
  execute_in_background_with_progress()
  write_to_temp_then_atomically_commit_where_possible()
  show_result_and_reveal_in_explorer()

on_drag_cancel_or_escape:
  close_overlay_without_processing()
```

### Conditional availability requirements

- `Join videos`: only if **>= 2 videos**, all compatible/normalizable.
- `Merge PDFs`: only if **>= 2 PDFs**.
- `Create PDF from images`: for **>= 2 images** (for one — an ordinary image -> PDF).
- `Create collage`: for **>= 2 images**.
- `Compress`: only if the selected engine can compress this format; no "ZIP for any media" passed off as quality compression.
- `Redact`/`Crop`/`Edit photo`: images, not arbitrary documents.
- `Extract MP3`: only if the video really has an audio stream.
- Folders: do not show Convert, keep File Actions; plus our own Extract/Archive mode once implemented.
- Several mixed files: use an **intersection of capabilities**; allow special aggregate tools only for suitable combinations.
- On a type-detection error, do not impose a wrong format on the user.
- Do not show a disabled/unverified function as clickable just for a pretty screenshot.

**UI examples:**

```text
Drag photo.png    -> Shift: JPG · WEBP · AVIF · HEIC · TIFF · BMP · PDF
Drag track.flac   -> Shift: MP3 · M4A · WAV · OGG · OPUS · AIFF · WMA
Drag movie.mp4    -> Shift: MOV · MKV · WEBM · AVI · WMV · GIF · MP3(if audio)
Drag table.csv    -> Shift: XLSX · ODS · TSV · PDF (only if implemented)
Drag 3 photos     -> Shift: common image outputs + Create PDF
Drag 2 PDFs       -> Tools: Merge PDFs · Organize · Split · Compress
Drag unknown.bin  -> Shift: none; Actions: Copy · Move · Copy Path · Terminal · Float · Share
```

These lines **demonstrate the rules**. The real list is built from the registry, not copied from this block.

---

## 7. Tool windows and the common UX contract

- **Convert wheel:** quick formats; quality settings are available through an icon/an extra step, but the basic Drop is a single gesture.
- **Tools wheel:** opens a clear settings dialog for the specific operation (live preview, sliders and exact values, `Apply`, `Cancel`).
- **Actions wheel:** quick actions, a separate dialog only when a destination/confirmation is needed.
- **Progress card:** file name, source -> target, progress/time estimate if available, cancel, per-file errors, `Reveal in Explorer`.
- **Batch:** a list of input/output files, processed/total, how many were skipped and why.
- **Tray:** works in the background, hotkey settings, automatic launch, theme, output/quality settings, a log of recent jobs, Pause/Exit.
- **Keyboard:** Esc, Enter, arrows in keyboard fallback; conflicts with the standard DnD semantics are tested separately.
- **Safe output:** do not overwrite the original by default; name conflict -> `photo (converted).webp`, `photo (converted 2).webp`; atomic write via temp; do not leave "broken successful files".
- **High-DPI:** 100/125/150/200%, secondary monitors with negative coordinates, edge-of-screen menu repositioning.
- **Accessibility:** readable contrast, scalable typography, reduced motion, on-screen keyboard where possible.

---

## 8. Processing technologies (candidates, verify licenses)

| Subsystem | Possible libraries/utilities | What to verify |
|---|---|---|
| Windows Integration | `windows-rs`, Win32/COM/OLE, shell clipboard | Data object availability during someone else's drag, `IDataObject`, `CF_HDROP`, Explorer permissions |
| UI | Slint; additional Win32/Composition layers if needed | Overlay transparency, hit testing, GPU, DPI |
| Images | Rust `image`; libvips; ImageMagick/libheif/libavif as needed | HEIC/AVIF encode/decode, animated input, ICC, licenses |
| Audio & Video | FFmpeg + FFprobe | Bundling GPL/LGPL, codecs/patents, quality, hardware acceleration, progress |
| PDF render/split/merge | PDFium, MuPDF, pdfium-render, qpdf or verified Rust modules | License, encrypted PDF, fonts, 300 DPI, security |
| Office docs/slides/sheets | LibreOffice headless CLI or other local engines | Installation/bundling reliability, licenses, layout fidelity |
| Text/EPUB/Markdown | Markdown/HTML/EPUB parsers, Pandoc if distribution allows | Editability, templates, security, encodings |
| Archives | Rust zip/tar/flate2, a separate RAR decoder | Native binaries, GPL/UnRAR terms, zip-slip, archive bombs |
| QR/OCR/faces | ZXing/quircs, Windows OCR/Tesseract, a local face detection model | Offline, accuracy, security, distribution size |
| Metadata | EXIF libs, ExifTool (if applicable), FFprobe/FFmpeg | Preserving needed fields, complete removal of private data |

- Run every external utility with an **argument array**, not by concatenating shell strings.
- Limits on time, memory, CPU, size, number of files and image resolution.
- No telemetry and no API for conversion; the only exception is an explicit user request to check for updates.
- Correct termination of processes on Cancel and exit, cleanup of temporary files.
- Document the licenses of third-party codecs **before release**; do not pull in forbidden binaries automatically.

---

## 9. Proposed code structure

```text
src/
  platform/
    drag_session.rs        # Only proven real file drag sessions
    ole_drop_target.rs      # Receiving drops, if actually applicable
    shell_integration.rs    # Explorer context menu / fallback
    hotkeys.rs
    clipboard.rs
    share.rs
    overlay.rs
  detection/
    mod.rs
    headers.rs             # Magic/container sniffing
    media_probe.rs
    pdf_probe.rs
    office_probe.rs
    batch.rs
  capabilities/
    registry.rs            # Real routes / conditions / availability
    conversions.rs
    tools.rs
    actions.rs
  jobs/
    scheduler.rs
    progress.rs
    cancellation.rs
    safe_output.rs
  converters/
    images.rs
    audio.rs
    video.rs
    pdf.rs
    documents.rs
    slides.rs
    spreadsheets.rs
    subtitles.rs
    archives.rs
  tools/
    compress.rs
    metadata.rs
    image_edit.rs
    annotate.rs
    background.rs
    crop.rs
    redact.rs
    collage.rs
    video_edit.rs
    audio_edit.rs
    pdf_edit.rs
    qr.rs
  actions/
    copy.rs
    move_file.rs
    copy_path.rs
    terminal.rs
    float_shelf.rs
    windows_share.rs
ui/
  radial_menu.slint
  conversion_progress.slint
  tools_dialogs/
  settings.slint
```

**Do not rewrite** existing working modules to match the tree: adapt to the real repository structure, keep the API and tests.

---

## 10. Implementation order for the agent

### Phase 0 — mandatory Windows feasibility gate

- [ ] A file is dragged in Explorer; Tanjerin really receives the file payload within the supported scenario.
- [ ] Shift outside a file drag does not trigger the menu.
- [ ] A drop onto a sector leads to **real** receipt of the source path, not just an animation.
- [ ] Esc/releasing Shift/drag cancellation close the menu correctly per the configured semantics.
- [ ] There is no opaque gray rectangle around the radial overlay.
- [ ] If global DnD is unreliable — do not hide the problem; implement the Explorer context-menu fallback.

### Phase 1 — detection, registry and basic formats

- [ ] `DetectedItem` implemented with extension + header + probe, and `CapabilityRegistry`.
- [ ] Converters JPG/PNG/WebP, then AVIF/BMP/TIFF/SVG input/HEIC as they become ready.
- [ ] A JPG+PNG -> WebP/JPG batch handles only the applicable pairs correctly.
- [ ] Checks for output/collisions/cancellation, the UI shows only real functionality.

### Phase 2 — audio, video, PDF, Office, spreadsheets

- [ ] Audio: the 8 listed formats (real tested pairs).
- [ ] Video: the 7 listed formats + MP3 extraction and GIF output.
- [ ] PDF -> images, TXT; then DOCX/PPTX/XLSX/EPUB/MD.
- [ ] Documents, presentations, spreadsheets, subtitles and archives with input-only limitations.
- [ ] An automatic `supported_route_count()` from the registry; do not hardcode 275.

### Phase 3 — 25 by-name confirmed file tools

- [ ] T01–T02 general.
- [ ] T03–T08 image.
- [ ] T09–T15 video.
- [ ] T16–T20 audio.
- [ ] T21–T22 PDF.
- [ ] T23–T25 PDF from images, Split PDFs, Read QR.
- [ ] Functions outside the list are marked as `Tanjerin extension`, not as a verified clone.

### Phase 4 — 6 file actions, polished UX

- [ ] Clipboard File Copy (not only Copy Path), Move, Copy Path, Terminal.
- [ ] Float shelf + Windows Share/Nearby sharing via a supported API.
- [ ] Settings, Windows tray, progress, batch, live preview, DPI, keyboard.
- [ ] An offline test without network, a report on function coverage and limitations.

---

## 11. Acceptance tests: how to verify "shows only what is possible"

| Test ID | Source/scenario | Expected behavior |
|---|---|---|
| DND-01 | Shift without dragging | The menu **does not open** |
| DND-02 | Left button held, but the drag payload is not a file | The menu **does not open** |
| DND-03 | A real file drag + Shift | The menu opens, real routes are available |
| DND-04 | Drag cancelled via Esc | The menu disappears, no work/change to the original |
| DND-05 | Drop onto an unsupported sector | Launch is **impossible**, the source is unchanged |
| DET-01 | A JPEG with a `.png` extension | Check the content; do not trust the suffix alone |
| DET-02 | A folder/unknown extension | Only applicable File Actions |
| DET-03 | An MP4 without an audio stream | No MP3 extraction item |
| DET-04 | A DOCX disguised as ZIP | Correctly detected by structure |
| BATCH-01 | JPEG + HEIC | Offer only common implemented formats |
| BATCH-02 | MP3 + DOCX | No false common conversion |
| BATCH-03 | 2 PDFs | Show Merge PDFs |
| BATCH-04 | 3 images | Show Create PDF / Collage |
| OUT-01 | The target file already exists | Do not overwrite, create a unique name |
| OUT-02 | Process cancel, partial output | Delete the temp file, the original intact |
| SEC-01 | A ZIP with `../../escape` | Refusal with no writing outside the directory |
| SEC-02 | An unparseable PDF/media | No crash; a safe error |
| OFF-01 | The internet fully disabled | All local conversions/tools work |
| UI-01 | 125/150/200% DPI + multi-monitor | Sectors and hit-testing match, window without a gray rectangle |
| UI-02 | A selected file without a real drag | Must not wrongly "detect the currently selected file" from a Shift alone |
| UI-03 | A long operation and Explorer in the foreground | Progress does not block Explorer, cancellation is possible |

**Test on real files**, not on empty files that were simply given a different extension. Create fixtures for all types, as well as corrupted/encrypted/polyglot/huge inputs. For every registered pair, write a smoke test from one real sample and a check of the output format.

---

## 12. Mandatory rules for the agent (follow on every change)

1. **No stubs:** if a handler does not work, do not show the button in the production UI.
2. **Do not rely on the extension:** a real signature + content probe before offering an action.
3. **Do not replace offline conversion with the cloud:** not a single upload API.
4. **Do not delete/damage the original:** except for an explicit `Move` with confirmation.
5. **Do not claim "we support 275"** until verified pairs from the registry are counted.
6. **Do not declare the full list of 26 tools recovered:** open sources confirm 25 by name, the remainder is unknown.
7. **Do not break the current Rust + Slint UI:** make incremental changes with visual confirmation.
8. **First study the current repository and `AGENTS.md`**, then give a short plan and implement the narrowest working vertical slice.
9. **Every new menu item** must pass `can_run`, `execute`, `cancel`, `verify_output`, and an integration test.
10. For Windows native APIs use official Microsoft documents and verifiable interfaces; do not invent the existence of a "global OLE drag event".
11. Test on a real Windows 11; do not treat a mockup/screenshot as proof of operation.
12. On completion output a table: `Function / Implemented / Tested / Blocked / Reason`.

### First concrete task for the agent

> Read this file and the existing `AGENTS.md`. Check Tanjerin's real architecture, **without changing the design for now**. Implement `FileDetector + CapabilityRegistry` and connect the radial menu construction to real file recognition. Start with JPG, PNG, WEBP, MP3, FLAC, MP4 (with an audio presence check), PDF, CSV and an unknown file. Verify that Shift without a drag opens nothing; for each test file only the set of **actually supported** conversions/tools is shown. After that, successively add the backend converters from Sections 3–5 and their tests.

---

## 13. Official sources and confidence level

| Information | Source | Level |
|---|---|---|
| 275 routes / 26 tools / 6 actions | https://tangerineformac.com/ | Official **aggregate figure** |
| Families and input-only limitations | https://tangerineformac.com/ | Official public list |
| 22 tools with descriptions | https://tangerineformac.com/tools | Official detailed catalog |
| Create PDF, Split PDFs, Read QR | https://tangerineformac.com/ ; https://apps.apple.com/us/app/tangerine-file-converter/id6813034065?mt=12 | Official mentions, but not separate cards on `/tools` |
| Context-awareness, next to the source, drag shortcuts | https://tangerineformac.com/press | Official product description |
| Batch, progress, tray, trial, versions | https://apps.apple.com/us/app/tangerine-file-converter/id6813034065?mt=12 | Official app listing |
| The full 275 pairs and the unknown 26th tool | **Not published by name** | Require verification in the Mac application itself / with the developer |
| Windows API/engines/mathematical availability rules | Tanjerin proposal | **Our specification, not a Tangerine quote** |

**Final goal:** Tanjerin must embody the same principle of **"dragged a file → the program understood its type → showed only the applicable conversions, tools and actions → processed locally"**, while keeping its own design, code and Windows-specific implementation.
