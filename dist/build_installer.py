"""Builds dist/TanjerinSetup.exe.

TanjerinSetup.exe = target/release/tanjerin_setup.exe + a zip payload appended
to it (self-extracting layout; the installer reads its own file as a zip).

Payload files come from dist/staging/ (ffmpeg.exe, ffprobe.exe, licence files,
uninstall.cmd) plus the freshly built target/release/hybrid_drag_spike.exe,
stored as Tanjerin.exe.

Run from anywhere: python dist/build_installer.py
"""
import os
import zipfile

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
staging = os.path.join(root, "dist", "staging")
release = os.path.join(root, "target", "release")
setup_stub = os.path.join(release, "tanjerin_setup.exe")
app_exe = os.path.join(release, "hybrid_drag_spike.exe")
out_exe = os.path.join(root, "dist", "TanjerinSetup.exe")
payload_zip = os.path.join(root, "dist", "payload.zip")

files = {
    "Tanjerin.exe": app_exe,
    "ffmpeg.exe": os.path.join(staging, "ffmpeg.exe"),
    "ffprobe.exe": os.path.join(staging, "ffprobe.exe"),
    "uninstall.cmd": os.path.join(staging, "uninstall.cmd"),
    "FFMPEG_LICENSE.txt": os.path.join(staging, "FFMPEG_LICENSE.txt"),
    "FFMPEG_NOTICE.txt": os.path.join(staging, "FFMPEG_NOTICE.txt"),
}
for name, path in files.items():
    if not os.path.isfile(path):
        raise SystemExit(f"missing {name}: {path}")
if not os.path.isfile(setup_stub):
    raise SystemExit(f"missing installer stub: {setup_stub}")

with zipfile.ZipFile(payload_zip, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
    for name, path in files.items():
        archive.write(path, name)

with open(out_exe, "wb") as out:
    with open(setup_stub, "rb") as stub:
        out.write(stub.read())
    with open(payload_zip, "rb") as payload:
        out.write(payload.read())
os.remove(payload_zip)
print(f"wrote {out_exe} ({os.path.getsize(out_exe) / 1048576:.1f} MB)")
