# Hybrid Global Drag Detection PoC

Binary: `target\release\hybrid_drag_spike.exe`

This is an isolated experiment. It does not replace `dragdrop_spike.exe` and does not use DLL injection or suppress input. Its temporary target intentionally uses a small native diagnostic renderer; the production visual design remains in the Slint `dragdrop_spike.exe` binary until the feasibility gate is closed.

## What it observes

- `WH_MOUSE_LL`: left-button down, movement threshold, and left-button up.
- `WH_KEYBOARD_LL`: left/right Shift and Esc.
- The source window at mouse-down must resolve to a Windows shell root class: Explorer (`CabinetWClass` or `ExploreWClass`) or Desktop (`Progman`/`WorkerW`).
- The hooks always call `CallNextHookEx`.

The mouse and keyboard hooks only produce a presumed state. They are not treated as proof of a file drag.

## Experimental sequence

1. Start `hybrid_drag_spike.exe`.
2. In Explorer, press and hold the left mouse button on a local image file.
3. Move the pointer several pixels so the mouse hook marks a presumed drag.
4. Hold Shift.
5. The PoC creates a temporary topmost 320×320 target near the pointer and registers it with `RegisterDragDrop`.
6. Before `CF_HDROP` is confirmed the target is almost invisible. It becomes visible only after `IDropTarget::DragEnter` receives local file paths and `MK_SHIFT`.
7. Drop on one of the three diagnostic sectors (`JPG`, `PNG`, `WEBP`). The output is written beside the source as a new `*-hybrid` file; the source is never moved or deleted.

## Log

The binary writes `hybrid-drag-spike.log` beside the executable. The important outcomes are:

- `probe-created ... waiting for dynamic DragEnter`
- `DYNAMIC DragEnter received ...` — Windows delivered `IDataObject` to the target created after the drag started.
- `NO dynamic DragEnter observed ...` — the experiment did not prove dynamic handoff for that run.
- `Drop confirmed ... effect=COPY`
- `probe-destroyed; drag/drop resources released`

## Interpretation

The hooks cannot prove that a drag contains a file. Only `IDropTarget::DragEnter` plus `CF_HDROP` does that. They are used only to decide when to create the temporary target.

If repeated Explorer runs produce `NO dynamic DragEnter observed`, the hybrid mechanism is not a reliable zero-click solution. The safe fallback is a small explicit activation/drop zone or an Explorer per-user command. The PoC must not be promoted to the main UX based on mouse-hook heuristics alone.

## Current local result

Observed on Windows during the current proof-of-concept run:

- `CabinetWClass` and `Progman` sources were detected by the low-level hooks.
- One run produced `NO dynamic DragEnter observed` after the target was created.
- A subsequent run produced `DYNAMIC DragEnter received files=1 MK_SHIFT=true` and the menu became visible.
- Releasing the mouse outside the menu produced `probe-destroyed`; no `Drop confirmed` conversion was recorded yet.

Decision: `GO_WITH_FALLBACK`. Dynamic handoff is possible in this environment, but the experiment is not yet stable enough to replace the explicit fallback. The product now separates Conversion (`Shift`), Tools (`Alt+Shift`) and Actions (`Ctrl+Shift`) from the OLE modifier state. The full one-/multi-file, Shift release, Esc, DPI, and multi-monitor matrix remains `NOT TESTED`.
