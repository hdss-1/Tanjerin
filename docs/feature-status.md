# Tanjerin feature status

This file records only functionality that has a real local implementation and
an automated test. A format is not listed as supported merely because its
extension is recognized.

## Implemented

- Explorer file drag + Shift activation through the verified OLE CF_HDROP
  path; the overlay uses DROPEFFECT_COPY and never moves the source.
- Content-first detection for raster images, audio/video containers, PDF,
  Office ZIP containers, CSV/TSV/TXT/Markdown, SRT/VTT, HTML, and EPUB.
- Video audio-stream detection uses local FFprobe when available, with a
  conservative byte-scan fallback; MP4/MOV/MKV containers are prioritized over
  MP3 frame heuristics to avoid false format matches.
- Detected local media now carries optional duration, bitrate, channel count,
  sample rate and audio-stream metadata for future status/preview surfaces;
  missing provider data stays `None` and never blocks a valid drag.
- Raster conversion through the image decoder/encoder: JPG, PNG, WebP, BMP,
  TIFF and AVIF routes that the installed codec supports.
- AVIF input conversion is provider-gated through local FFmpeg: JPG, PNG,
  WebP, BMP, TIFF and PDF are offered only when the installed FFmpeg exposes
  an AVIF demuxer; the AVIF source remains unchanged.
- SVG is parsed and rasterized locally with `resvg` into PNG, JPG, WebP, BMP,
  TIFF, AVIF and PDF copies. External resources are not fetched, and a
  100-megapixel render budget prevents oversized SVG allocations.
- Image tools `CROP` (percentage region), parameterized `COLLAGE` (multi-image
  PNG grid), `BACKGROUND` (solid/vertical gradient RGB fill plus padding),
  `REDACT` (solid or blur region), and `COMPRESS` (quality, optional resize,
  WebP/JPG output) are real local routes, registry-gated by input count/type;
  RGBA to JPG uses an explicit white background.
- `ANNOTATE` supports frame, arrow and highlight modes with configurable
  thickness/RGB color; these are rendered into a new PNG copy.
- `REDACT` supports one or up to 32 percentage masks in solid-white or blur
  mode (`x,y,w,h;x,y,w,h` syntax), baking the result into a new PNG copy.
- Default image-tool routes `COMPRESS`, `EDIT`, `BACKGROUND`, `REDACT`,
  `ANNOTATE` and `NO METADATA` are real local routes. They decode and re-encode
  to new sibling outputs; metadata stripping intentionally keeps pixels while
  dropping metadata represented outside the decoded image buffer.
- `METADATA` is a local editor for PNG Title/Author/Comment iTXt fields and PDF
  Title/Author/Subject Info fields. It writes a new collision-safe sibling
  file and leaves the source unchanged; JPEG/WebP/TIFF/HEIC EXIF/XMP remains
  provider-dependent.
- `NO METADATA` also strips container metadata from local audio/video through
  FFmpeg stream copy when FFmpeg is available; the original media file stays in
  place.
- Image to single-PDF export, multi-image to one multi-page PDF export, PDF
  merge, selectable lossless/150-DPI/96-DPI PDF compression, and 300-DPI PDF to PNG/JPG page
  rendering into a new sibling folder.
- PDF split creates one PDF per rendered page in a new sibling folder.
- PDF organize opens a local page-order editor and rewrites only the PDF page
  tree, preserving page objects, with support for reordering, duplication and
  omission in a new sibling PDF. Page entries may also use `:90`, `:180` or
  `:270` for independent lossless rotation.
- QR payloads can be decoded from supported raster images and PDF pages into a
  collision-safe sibling TXT file.
- PDF, DOCX and PPTX text extraction to TXT.
- PDF text extraction to genuine DOCX and PPTX packages (text-only fallback;
  layout, embedded media and editable page objects are not reconstructed).
- CSV/TSV/XLSX/XLS/ODS table reading and CSV/TSV/XLSX writing.
- Local text/table document export to a real single/multi-page PDF
  (TXT/Markdown/HTML/EPUB, DOCX/PPTX text, CSV/TSV/XLSX/XLS/ODS).
- PDF text/table extraction to XLSX is available as a clearly limited route:
  extracted rows become a new workbook; page layout, formulas and styling are
  not reconstructed.
- Layout-preserving Office-to-PDF export is implemented behind a local
  LibreOffice/`soffice` capability gate (`TANJERIN_SOFFICE` can point to a
  portable install). When the engine is unavailable, Tanjerin keeps the
  tested text/layout-light PDF route instead of claiming fidelity.
- FFmpeg-backed audio/video conversion routes, including video-to-MP3 when an
  audio stream is detected and video-to-GIF.
- FFmpeg-backed baseline tools are now real local routes: trim video/audio,
  parameterized centered video crop, parameterized video redaction, video
  speed, orderable join video files, export the first video frame, split video into
  30-second parts, parameterized audio normalization, parameterized audio
  visualizer MP4, parameterized frame capture/sequence export and split duration,
  parameterized GIF export, parameterized channel conversion, and parameterized
  bleep/mix. Frame sequences are written as numbered PNGs into a new sibling
  folder.
  All produce new sibling files/folders and never modify the source.
- Video redaction also accepts up to 32 percentage masks in one request and
  burns every mask into the output frame with source-safe FFmpeg encoding.
- SRT to VTT, VTT to SRT, and subtitle-to-TXT conversion.
- TXT/Markdown/HTML/PDF/Office/EPUB text routes to Markdown, HTML or a
  minimal valid EPUB package.
- ZIP/TAR/GZIP extraction through the UNPACK extension with traversal,
  symlink/special-file and expansion-size protections. RAR remains
  provider-gated input and is extracted through a local WinRAR `UnRAR.exe`
  when available; entry paths, reparse points, entry count and expansion size
  are validated before/after extraction.
- ZIP/TAR/GZIP packing is available from the Actions wheel with collision-safe
  outputs, symlink rejection and a 2 GiB safety limit.
- Collision-safe sibling output names and temporary-file finalization;
  originals are preserved.
- Versioned local settings JSON is available for dark mode and the future glass
  toggle; the default keeps glass disabled.
- A per-user Windows tray icon is installed with Open, Settings and Quit
  commands; Open restores the radial surface and Settings opens a real local
  appearance window.
- The tray can install a per-user `Tanjerin.lnk` in Explorer's `SendTo`
  folder. It passes selected paths to the same capability-driven fallback
  menu through `--convert`, without registry changes or administrator rights.
- The same tray command also installs a per-user `Convert with Tanjerin`
  file context-menu command under HKCU. It passes `%*` to `--convert`, never
  touches HKLM, and keeps SendTo as a working fallback if registry writing is
  unavailable.
- Settings include an opt-in per-user `Launch at login` switch. It writes only
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, never requests UAC,
  and removes the value when disabled.
- Background jobs now expose a compact Slint status card with progress,
  Done/Failed/Cancelled states, one-shot Esc/button cancellation between file
  steps, a Retry action for the last failed conversion request, and a local
  history of the last 20 jobs.
- The tray `History` command opens a local summary window; it records only
  action/status/output count and never stores paths or file contents.
- Completed outputs can be revealed directly in Explorer with the `OPEN`
  action; the remembered output path is process-local and source files remain
  unchanged.
- Shared rotation-based radial geometry with mathematical symmetry tests for
  three through six petals.
- Actions wheel on Ctrl+Shift during the same verified file drag:
  COPY PATH writes Unicode text to the clipboard, COPY writes real
  CF_HDROP file objects to the Windows clipboard, TERMINAL opens Windows
  Terminal in the source directory, and MOVE opens a native destination
  picker before using a collision-safe file-system rename. SHARE uses the
  Windows DataTransferManager with real StorageItems. The first three actions
  accept arbitrary local files; archive actions are conditional on the payload,
  and MOVE is the only action that can intentionally change the source location.
- Contexts are separated at the real OLE modifier level: `Shift` shows verified
  conversions, `Alt+Shift` shows only file tools, and `Ctrl+Shift` shows only
  file actions. Each context still uses the same six-sector paged geometry.

## Still required for full specification coverage

- Floating Shelf and its Windows Share wiring are implemented; Nearby Share
  still depends on Windows' installed share providers. The shelf drag-out and
  the complete multi-monitor/DPI matrix still need a physical regression pass.
- `CROP`, `EDIT` (brightness, contrast, hue, saturation, grayscale, invert,
  flip and rotate), `BACKGROUND`, `REDACT`, `COMPRESS`, `ANNOTATE`, `TRIM VIDEO`, `TRIM AUDIO`,
  `CROP VIDEO`, `REDACT VIDEO`, `SPEED VIDEO`, `NORMALIZE`, `CHANNELS`,
  `VISUALIZER`, and `BLEEP` open Slint parameter editors and pass validated
  values to the local backend. The other baseline FFmpeg/image tools remain
  fixed presets until their dedicated editors exist.
- HEIC conversion is provider-gated: the FFmpeg route is implemented, but this
  machine's FFmpeg build does not expose a HEIC/HEIF demuxer, so the capability
  remains hidden. SVG rasterization
  is implemented; SVG feature coverage still needs a manual fixture pass for
  fonts, embedded images and complex filters.
- Layout-preserving Office/PPTX exports require a local LibreOffice-compatible
  engine; the provider-gated backend is present, but `soffice` is not installed
  in the current test environment.
- Full photo editor layers, advanced background canvas controls, metadata
  editing beyond PNG/PDF fields, and target-size PDF/media compression remain.
  Conversion, Tools
  and Actions now have separate modifier contexts and each pages across the
  six-sector wheel with the mouse wheel during drag.

The pending items are intentionally not advertised as working routes in the
radial menu.
