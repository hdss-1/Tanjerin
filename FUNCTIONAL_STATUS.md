# Tanjerin — functional status

Updated: 2026-11-12. This is the single up-to-date list; the old "historical"
checklists have been removed. A detailed list of implemented routes with tests is in
[`docs/feature-status.md`](docs/feature-status.md).

Legend: `done` — present in code and working; `partial` — part of the chain;
`not done`; `NOT TESTED ON WINDOWS` — implemented, but no manual test.
Verification = `cargo test` (73 tests pass) + `cargo check`; manual tests
are listed separately below.

## Running

```powershell
# Run from the project root
cargo run --release --bin hybrid_drag_spike
```

`dragdrop_spike` is only a Phase 0 diagnostic prototype.

## Core and Windows integration

- `done` — real OLE drag from Explorer (`CF_HDROP`) + `Shift`; the menu does not
  open without a real file drag.
- `done` — `Esc`, releasing `Shift`, drag cancellation and dropping outside close the menu.
- `done` — `DROPEFFECT_COPY`: the source is neither moved nor deleted.
- `done` — three menu modes: `Shift` — conversion, `Alt+Shift` — tools,
  `Ctrl+Shift` — actions (Copy path, Clipboard copy, Terminal, Move, Share,
  ZIP/TAR/GZIP). Petals 1–6, with pages when there are more options.
- `done` — tray (Open, Settings, History, Quit), background jobs, cancellation,
  retry (Retry), reveal result in Explorer, closing the status card (×).
- `done` — history of the last 20 jobs (without paths and contents).
- `done` — Floating Shelf (COPY-only drag-out, Pin).
- `done` — Explorer fallback: per-user "Send to" + `--convert <file>`.
- `done` — settings: theme, glass petals, autostart (HKCU, opt-in).
- `done` — safe output: next to the original, temp file → rename,
  no overwriting (`name-converted`, `-2`, …).
- `NOT TESTED ON WINDOWS` — DPI 100/150/200%, multiple monitors,
  dragging from the Shelf into a second Explorer window, Explorer restart,
  sleep/resume.

## Design and interface (updated 2026-11-12)

- `done` — new "Citrus Night / Citrus Day" style: shared components in
  `ui/theme.slint` and `ui/controls.slint`, dark and light themes, Segoe UI font.
- `done` — radial menu: petals with equal-width gaps (parallel
  edges), no circular backdrop, wrapping of long labels, orange center.
- `done` — windows without entering "magic" values: sliders, option buttons,
  color palette, selected-area preview, PDF/video page list with
  arrows, rotation, copying and deletion.
- `partial` — these windows compile and tests pass, but they have not been
  **checked manually** for visuals and interactivity (`NOT TESTED ON WINDOWS`).
- `not done` — Redact with multiple masks via the interface (the backend supports it),
  GIF with a specified height (the UI is always auto).

## Images

- `done` — JPG, PNG, WebP, BMP, TIFF, AVIF ↔ each other and to PDF (AVIF input
  goes through local FFmpeg, if it has a demuxer).
- `done` — SVG → PNG/JPG/WebP/BMP/TIFF/AVIF/PDF (`resvg`, no network).
- `done` — RGBA → JPG on a white background; format detection by content.
- `done` — tools: Crop, Collage, Compress, Edit, Background, Redact,
  Annotate, Metadata (PNG), "No metadata".
- `not done` — HEIC (no decoder; the route is hidden), animated WebP,
  ICC/EXIF policy, JPEG/WebP/TIFF metadata.

## Audio and video (requires local FFmpeg)

- `done` — audio: MP3, M4A, WAV, FLAC, OGG, Opus, AIFF, WMA.
- `done` — video: MP4, MOV, MKV, WebM, AVI, WMV, GIF; MP3 from video only with a
  confirmed audio stream (FFprobe).
- `done` — tools: Trim video/audio, Crop, Speed, Join, Frames, Split,
  Redact video, Normalize, Visualizer, Channels, Bleep, GIF.
- `not done` — FFmpeg/FFprobe are **not bundled**: without an installed FFmpeg,
  audio/video do not work. Bundling and a license review are needed.
- `NOT TESTED` — the full codec-pair matrix (smoke: WAV→MP3, MP4→GIF).

## PDF

- `done` — PDF → JPG/PNG (page folder, 150 DPI), TXT, MD, HTML, EPUB,
  XLSX, DOCX, PPTX (text, no layout and no OCR).
- `done` — Merge, Split, Organize (lossless: reorder, duplicate, skip,
  rotate 90/180/270), Compress PDF (lossless and raster modes),
  Create PDF from images, QR reading, PDF metadata.
- `not done` — encrypted PDFs, OCR of scans, PDF → DOCX/PPTX/XLSX with
  structure preserved.

## Documents, spreadsheets, subtitles, archives

- `done` — TXT/MD/HTML/EPUB ↔ each other and PDF; DOCX and PPTX → TXT/PDF.
- `done` — CSV/TSV ↔ XLSX/XLS/ODS, spreadsheets → PDF.
- `done` — SRT ↔ VTT, TXT.
- `done` — ZIP/TAR/GZIP packing and unpacking with protection against traversal, symlinks
  and zip bombs; RAR extraction only when `UnRAR.exe` is installed.
- `not done` — RTF/RTFD/clippings, PAGES, legacy PPT, Office layout without
  LibreOffice.
- `NOT TESTED` — XLS and ODS on real files.

## Specification T01–T26

T01–T25 are done (all image, audio/video and PDF tools). T26 is not named in
the specification, so it was not added.

## What remains

1. Bundle FFmpeg/FFprobe (portable build) and review the license.
2. Manual regression on Windows 11: DPI/monitors, the new editor windows,
   Shelf → Explorer, XLS/ODS, the codec matrix.
3. Release: installer with uninstall, Windows CI (`fmt`, `clippy -D warnings`,
   `test`, release build), `THIRD_PARTY_NOTICES.md`, an updated README.
4. Optional: HEIC, JPEG/WebP metadata, multiple masks in Redact,
   a photo editor with layers.
