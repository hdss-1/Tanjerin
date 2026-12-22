# Phase 0 — Explorer → Shift → overlay → drop

Decision status: `GO_WITH_FALLBACK`.

A manual smoke test on Windows was performed: Explorer passed one file to the overlay, a real `CF_HDROP` was received, and the result was accepted as `DROPEFFECT_COPY`. We still keep the fallback for cases where the overlay cannot reliably capture an already started drag session.

So far confirmed: launching the Win32 window, OLE STA, `IDropTarget` registration, and one actual `DragEnter`/`Drop` from Explorer. Stability across the whole scenario matrix has not yet been confirmed.

### Actual manual result

- `Drop files=1 key_state=0x4 point=(1851, 968) effect=COPY`
- `DragEnter files=1 key_state=0x5 point=(378, 262) effect=COPY`

Full paths were not revealed in the log. `effect=COPY` confirms the safe mode, with no deletion or moving of the original.

Verified automatically on the Windows host: the release process keeps running after start, and the local log shows `OLE STA initialized` and `IDropTarget registered`. This is a startup smoke test, not an Explorer drag/drop test.

## What the PoC verifies

- STA/OLE via `OleInitialize` on the main thread.
- A topmost Win32 overlay window. The menu is shown only after a confirmed `IDropTarget::DragEnter` with a non-empty local `CF_HDROP` and `MK_SHIFT` in the OLE `key_state`. `GetAsyncKeyState` is used only for `Esc`; no keyboard hook and no event suppression are used.
- `RegisterDragDrop` with a real `IDropTarget` and a symmetric `RevokeDragDrop`.
- The `DragEnter`, `DragOver`, `DragLeave`, `Drop` events.
- Obtaining `CF_HDROP` via `IDataObject::GetData` and counting files via `DragQueryFileW`.
- `DROPEFFECT_COPY` only; source files are not modified or deleted.
- `dragdrop-spike.log` without full paths by default. Full paths are enabled only by the environment variable `TANJERIN_SPIKE_LOG_PATHS=1`.

## How to verify manually on Windows 11 x64

1. Install Rust stable MSVC and open PowerShell in the project root.
2. Run `cargo run --release --bin dragdrop_spike`.
3. Open a local folder in Explorer and start dragging a single file.
4. Without releasing the left button, press `Shift`. The menu may appear only after an actual `DragEnter` into the registered overlay window.
5. Move the cursor over the overlay and release the file.
6. Stop the process with `Ctrl+C` in the console and check `dragdrop-spike.log`.

Minimum matrix:

| Scenario | Expected result |
| --- | --- |
| Shift without drag | Nothing happens |
| Drag without Shift | Nothing happens; the drop effect is not accepted |
| Drag a file + Shift | The menu is shown only after a confirmed `CF_HDROP` |
| One local file from Explorer | `DragEnter`, one or more `DragOver`, `Drop files=1` |
| Multiple files | `Drop files=N`, where N matches the number of files |
| Drop outside the overlay | `DragLeave` or no drop events, sources unchanged |
| Esc during drag | The overlay hides; the system drag must not turn into a Move |
| Releasing Shift | The overlay hides; the system drag must not break |
| Unicode/emoji in the name | The counter works; the full path is visible only with opt-in |
| 100/150/200% DPI and two monitors | The overlay stays near the cursor and inside the monitor's work area |

For each run, record the actual Windows edition/build, DPI, number of monitors, and the log lines. Do not treat Linux/Wine as proof of Windows drag-and-drop.

## Decision

`GO_WITH_FALLBACK`: the basic end-to-end drop from Explorer is confirmed by a single manual smoke test. Before implementing the large UI, the matrix of DPI, two monitors, multiple files, Esc, drop outside, and cancellation must be run separately; the fallback must not be removed from the plan.

## PoC limitations

- A false opening on a lone `Shift` has been eliminated. However, `RegisterDragDrop` delivers events only when the window is actually under the cursor; Windows does not provide a global `IDataObject` for an already started drag. So a fully seamless zero-click scenario remains a limitation of the current overlay PoC and requires a safe fallback/separate shell integration.
- `RegisterDragDrop` registers only this window; the PoC checks whether it receives events if the overlay appears in the middle of someone else's OLE drag session.
- No tray, conversion, shell command, or installer.

## UI follow-up

At the user's request, a Slint prototype of a round radial menu was added, with three
sectors JPG / PNG / WebP, hover highlighting, and a central cancel zone.
The visual prototype is already connected to the same `IDropTarget`; conversion is not
implemented yet.

After connecting the UI, a separate manual drop was confirmed:

- `DragEnter files=1 target=center ... effect=COPY`
- `Drop files=1 target=WEBP ... effect=COPY`

The full matrix of DPI, multiple monitors, Esc and multiple files has still not
been run.
