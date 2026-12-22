# Tanjerin — local converter for Windows

The current product path is `hybrid_drag_spike.exe`: an offline converter written
in Rust and Slint with real OLE `CF_HDROP` drag and drop from Explorer. The
minimal `dragdrop_spike.exe` is kept separately as a diagnostic Phase 0 PoC.

## Running on Windows

You need Rust stable with the `x86_64-pc-windows-msvc` target and Windows 11. From the project root:

```powershell
cargo run --release --bin dragdrop_spike
```

The program creates `dragdrop-spike.log` next to the `.exe`. Full paths are intentionally not written. To log paths for a one-off diagnostic run:

```powershell
$env:TANJERIN_SPIKE_LOG_PATHS = "1"
cargo run --release --bin dragdrop_spike
```

The manual verification procedure is described in [`docs/dragdrop-feasibility.md`](docs/dragdrop-feasibility.md).

## Product UI and functionality

The release binary includes a Slint radial menu with symmetric geometry,
context-dependent format and tool sectors, a flat dark style, and an optional
glass mode in Settings. Source files are always preserved; results are created
next to them with collision-safe names.

To run an already built `.exe` from PowerShell:

```powershell
& .\target\release\dragdrop_spike.exe
```

The current hybrid release is:

```powershell
& .\target\release\hybrid_drag_spike.exe
```

The hybrid release includes local image, document, archive, audio/video and PDF
routes, a six-sector paged radial menu, background jobs with cancellation and
retry, persistent history, PDF page organization, a 300-DPI PDF raster export,
SVG rendering, Floating Shelf COPY drag-out, parameter editors for image
tools, video tools and audio tools, and an opt-in per-user `Launch at login`
setting.

For the safe Explorer fallback, right-click Tanjerin's tray icon and choose
`Install Explorer fallback`. Explorer then adds a per-user `Tanjerin` item under
`Send to` and a `Convert with Tanjerin` file context-menu command; both open
the same capability-driven radial menu.
The equivalent direct invocation is:

```powershell
& .\target\release\hybrid_drag_spike.exe --convert "C:\path\to\file.png"
```

Next, drag a local file out of Explorer, hold `Shift`, hover over a sector and
release the file. `Esc` or releasing `Shift` hides the menu.

## Installer packaging

`python dist/build_installer.py` packages `dist/TanjerinSetup.exe`. It expects the release binaries `target/release/tanjerin_setup.exe` and `target/release/hybrid_drag_spike.exe`, plus `ffmpeg.exe`, `ffprobe.exe`, `uninstall.cmd`, `FFMPEG_LICENSE.txt`, and `FFMPEG_NOTICE.txt` in `dist/staging/`. The staging directory and generated installer are not included in the repository.
