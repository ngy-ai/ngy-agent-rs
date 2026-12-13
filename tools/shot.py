"""Capture a window's pixels on Windows with nothing but ctypes.

`Add-Type` is blocked in this sandbox and Pillow is not installed, so the Win32
calls are made directly and the image is encoded by hand: PrintWindow with
PW_RENDERFULLCONTENT (gpui draws through the GPU; a plain BitBlt of the window
DC comes back black), GetDIBits into a buffer, then a PNG (or a 24-bit BMP).

Two things the first version got wrong, worth keeping:

- Declare DPI awareness up front. Without it a 125% display hands back
  virtualised rects and a resampled bitmap, so a 1618x1047 window is read as
  1294x838 and every "column is cut off" is an artefact of the screenshot.
- A whole window at 1618 px is wider than the image viewer keeps, so pass
  `--scale 0.62` for a full-window look and `--crop` for 1:1 detail.

usage: python tools/shot.py <exe-name-or-title-substring> <out.png>
                             [--crop x,y,w,h] [--scale 0.62] [--wait 8] [--pid N]
"""

import ctypes
import struct
import sys
import time
import zlib
from ctypes import wintypes

# Without this a 125% display virtualises every rect and the bitmap comes back
# both cropped and resampled: the app is DPI-aware, the screenshotter was not.
try:
    ctypes.WinDLL("user32").SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
except Exception:  # pragma: no cover - older Windows
    pass

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)

PW_RENDERFULLCONTENT = 0x00000002
DIB_RGB_COLORS = 0


class RECT(ctypes.Structure):
    _fields_ = [("left", ctypes.c_long), ("top", ctypes.c_long),
                ("right", ctypes.c_long), ("bottom", ctypes.c_long)]


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [("biSize", ctypes.c_uint32), ("biWidth", ctypes.c_long),
                ("biHeight", ctypes.c_long), ("biPlanes", ctypes.c_uint16),
                ("biBitCount", ctypes.c_uint16), ("biCompression", ctypes.c_uint32),
                ("biSizeImage", ctypes.c_uint32), ("biXPelsPerMeter", ctypes.c_long),
                ("biYPelsPerMeter", ctypes.c_long), ("biClrUsed", ctypes.c_uint32),
                ("biClrImportant", ctypes.c_uint32)]


class BITMAPINFO(ctypes.Structure):
    _fields_ = [("bmiHeader", BITMAPINFOHEADER), ("bmiColors", ctypes.c_uint32 * 3)]


def windows():
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def callback(hwnd, _):
        length = user32.GetWindowTextLengthW(hwnd)
        title = ctypes.create_unicode_buffer(length + 1)
        user32.GetWindowTextW(hwnd, title, length + 1)
        pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if user32.IsWindowVisible(hwnd) and title.value:
            found.append((hwnd, pid.value, title.value))
        return True

    user32.EnumWindows(callback, 0)
    return found


def process_names():
    import subprocess

    out = subprocess.run(
        ["tasklist", "/FO", "CSV", "/NH"], capture_output=True, text=True
    ).stdout
    names = {}
    for line in out.splitlines():
        parts = [p.strip('"') for p in line.split('","')]
        if len(parts) >= 2:
            names[int(parts[1])] = parts[0]
    return names


def box_scale(rows, width, height, factor):
    """Average `factor`-sized boxes down; whole-window shots are 1618 px wide and
    the viewer crops anything past ~1085, so a full window has to be one image."""
    out_w, out_h = int(width / factor), int(height / factor)
    out = []
    for y in range(out_h):
        y0, y1 = int(y * factor), max(int((y + 1) * factor), int(y * factor) + 1)
        row = bytearray(out_w * 3)
        for x in range(out_w):
            x0, x1 = int(x * factor), max(int((x + 1) * factor), int(x * factor) + 1)
            r = g = b = 0
            count = 0
            for sy in range(y0, min(y1, height)):
                source = rows[sy]
                for sx in range(x0, min(x1, width)):
                    r += source[sx * 3]
                    g += source[sx * 3 + 1]
                    b += source[sx * 3 + 2]
                    count += 1
            row[x * 3:x * 3 + 3] = bytes((r // count, g // count, b // count))
        out.append(bytes(row))
    return out_w, out_h, out


def crop(rows, width, height, box):
    left, top, box_w, box_h = box
    left = max(0, min(left, width - 1))
    top = max(0, min(top, height - 1))
    box_w = min(box_w, width - left)
    box_h = min(box_h, height - top)
    return [
        bytes(rows[y][left * 3:(left + box_w) * 3]) for y in range(top, top + box_h)
    ], box_w, box_h


def capture(hwnd, out_path, box=None, factor=1.0):
    rect = RECT()
    if not user32.GetWindowRect(hwnd, ctypes.byref(rect)):
        raise OSError(ctypes.get_last_error(), "GetWindowRect")
    width, height = rect.right - rect.left, rect.bottom - rect.top
    screen = user32.GetDC(0)
    mem = gdi32.CreateCompatibleDC(screen)
    bitmap = gdi32.CreateCompatibleBitmap(screen, width, height)
    gdi32.SelectObject(mem, bitmap)
    ok = user32.PrintWindow(hwnd, mem, PW_RENDERFULLCONTENT)
    info = BITMAPINFO()
    info.bmiHeader.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    info.bmiHeader.biWidth = width
    info.bmiHeader.biHeight = -height  # top-down
    info.bmiHeader.biPlanes = 1
    info.bmiHeader.biBitCount = 32
    info.bmiHeader.biCompression = 0
    buffer = ctypes.create_string_buffer(width * height * 4)
    lines = gdi32.GetDIBits(mem, bitmap, 0, height, buffer, ctypes.byref(info),
                            DIB_RGB_COLORS)
    gdi32.DeleteObject(bitmap)
    gdi32.DeleteDC(mem)
    user32.ReleaseDC(0, screen)
    if not ok:
        raise OSError(ctypes.get_last_error(), "PrintWindow")
    if lines != height:
        raise OSError(ctypes.get_last_error(), f"GetDIBits copied {lines}/{height}")

    stride = (width * 3 + 3) & ~3
    rows = []
    for y in range(height):
        row = buffer.raw[y * width * 4:(y + 1) * width * 4]
        rgb = bytearray(width * 3)
        for x in range(width):
            b, g, r = row[x * 4], row[x * 4 + 1], row[x * 4 + 2]
            rgb[x * 3:x * 3 + 3] = bytes((r, g, b))
        rows.append(bytes(rgb))

    if out_path.lower().endswith(".png"):
        if box is not None:
            rows, width, height = crop(rows, width, height, box)
        if factor != 1.0:
            width, height, rows = box_scale(rows, width, height, 1.0 / factor)
        write_png(out_path, width, height, rows)
        return width, height

    padded = []
    for rgb in reversed(rows):  # BMP is bottom-up
        padded.append(rgb + b"\x00" * (stride - width * 3))
    pixels = b"".join(padded)
    header = struct.pack("<2sIHHI", b"BM", 54 + len(pixels), 0, 0, 54)
    info_header = struct.pack(
        "<IiiHHIIiiII", 40, width, height, 1, 24, 0, len(pixels), 2835, 2835, 0, 0
    )
    with open(out_path, "wb") as handle:
        handle.write(header)
        handle.write(info_header)
        handle.write(pixels)
    return width, height


def write_png(out_path, width, height, rows):
    """A truecolour PNG: filter 0 per row, one zlib stream, no palette."""

    def chunk(tag, payload):
        body = tag + payload
        return struct.pack(">I", len(payload)) + body + struct.pack(
            ">I", zlib.crc32(body) & 0xFFFFFFFF
        )

    raw = b"".join(b"\x00" + bytes(row) for row in rows)
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    with open(out_path, "wb") as handle:
        handle.write(b"\x89PNG\r\n\x1a\n")
        handle.write(chunk(b"IHDR", header))
        handle.write(chunk(b"IDAT", zlib.compress(raw, 6)))
        handle.write(chunk(b"IEND", b""))


def main():
    if len(sys.argv) < 3:
        print(__doc__.strip())
        return 2
    target, out_path = sys.argv[1], sys.argv[2]
    rest = sys.argv[3:]
    pid = None
    box = None
    factor = 1.0
    deadline = time.time() + 8
    while rest:
        flag = rest.pop(0)
        if flag == "--pid":
            pid = int(rest.pop(0))
        elif flag == "--wait":
            deadline = time.time() + float(rest.pop(0))
        elif flag == "--crop":
            box = tuple(int(part) for part in rest.pop(0).split(","))
        elif flag == "--scale":
            factor = float(rest.pop(0))
        else:
            raise SystemExit(f"unknown option {flag}")
    names = process_names()
    while True:
        for hwnd, window_pid, title in windows():
            exe = names.get(window_pid, "")
            if pid is not None:
                hit = window_pid == pid
            else:
                hit = target.lower() in exe.lower() or target.lower() in title.lower()
            if not hit:
                continue
            print(f"hwnd={hwnd} pid={window_pid} exe={exe} title={title!r}")
            print("size=%dx%d" % capture(hwnd, out_path, box, factor))
            print(f"saved={out_path}")
            return 0
        if time.time() >= deadline:
            print(f"no visible window matching {target!r}")
            return 1
        time.sleep(0.2)


if __name__ == "__main__":
    sys.exit(main())
