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

Three coordinate spaces, two of them one constant apart — worth stating, because
reading a coordinate off a scaled shot and pasting it into `--click` looks right
and lands a few rows away (2026-12-13: that "click offset" was this, not the app):

- point flags (`--hover`, `--click`, `--probe`, `--press`) take **client logical
  pixels**: the app's own units, the same ones as `WINDOW_SIZE` and the column
  widths, mapped to the screen through the window's DPI.
- `--crop` takes physical pixels **of the whole window bitmap**, which starts at
  the window edge and therefore includes the title bar and borders.
- `--from-shot K` says "every pixel argument here was read off a shot taken with
  `--scale K`" and converts them, using the measured `client_origin`. For a
  0.62 shot: `image_y = 0.62 * (38 + 1.25 * client_y)`.

usage: python tools/shot.py <exe-name-or-title-substring> <out.png>
                             [--crop x,y,w,h] [--scale 0.62] [--from-shot 0.62]
                             [--wait 8] [--pid N] [--resize 1024x800]
                             [--hover x,y] [--click x,y] [--probe x,y] [--press x,y]
                             [--wheel notches] [--type TEXT]
                             [--pixel x,y ...] [--bitmap-pixel x,y ...]

`--resize WxH` sets the **client** area before capturing, in app-logical pixels: the
only way to look at the narrow-window layout instead of arguing about it from the
source. `SetWindowPos` sizes the whole window, so the frame is measured and added
back; the window's own minimum (`window_min_size`) still wins, and the tool prints
what it actually got.

`--wheel N` sends N wheel notches (positive = up) over the `--hover` point (or the
client centre) after the other actions. A vertical wheel over a container that only
scrolls sideways is mapped onto that axis by gpui, so this is how "can the clipped
column be reached at all" gets answered with pixels rather than with a promise.

`--pixel x,y` prints the colour at a client logical point — the check a contrast
or theme assertion actually needs, in the same units as the click. `--bitmap-pixel`
does the same in window-bitmap pixels, which is the only way to read the title bar
(it sits outside the client area, so a client point cannot name it).

`--probe x,y` captures, moves the pointer onto x,y, captures again, and prints
how much of the window changed — the difference between "hover is wired up" and
"hover looks wired up in the source".

`--type TEXT` posts the characters to the window after `--click` has put the caret
in a field, so a form's filled-in state can be photographed the way a user sees it
(placeholders gone, values in place, submit buttons enabled). Typing is what proves
an input is wired, not that it renders.

Point actions raise the window first and then **verify the point belongs to it**.
A capture does not need this (PrintWindow reads an occluded window fine) but a
click does: it lands on whatever is topmost at that screen point. 2026-12-13 two
clicks meant for the sidebar went into the host IDE instead, changed nothing, and
the screenshots looked correct throughout. If the point belongs to another
window the tool refuses and says whose it is.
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
MOUSEEVENTF_LEFTDOWN = 0x0002
MOUSEEVENTF_LEFTUP = 0x0004
MOUSEEVENTF_WHEEL = 0x0800
WM_CHAR = 0x0102
# 一个像素的 RGB 三通道差之和小于它就算没变：125% 缩放下同一块颜色在不同帧里
# 会有一级左右的量化抖动，不设容忍会把整块背景判成「变了」。
PIXEL_EPSILON = 3


class RECT(ctypes.Structure):
    _fields_ = [("left", ctypes.c_long), ("top", ctypes.c_long),
                ("right", ctypes.c_long), ("bottom", ctypes.c_long)]


class POINT(ctypes.Structure):
    _fields_ = [("x", ctypes.c_long), ("y", ctypes.c_long)]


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
        ["tasklist", "/FO", "CSV", "/NH"],
        capture_output=True,
        text=True,
        errors="replace",
    ).stdout
    names = {}
    for line in out.splitlines():
        parts = [p.strip('"') for p in line.split('","')]
        if len(parts) >= 2:
            names[int(parts[1])] = parts[0]
    return names


def dpi_of(hwnd):
    """The window's own scale. 96 means 100%; this display is 125%."""
    try:
        return user32.GetDpiForWindow(hwnd) or 96
    except AttributeError:  # pragma: no cover - Windows 7
        return 96


def to_screen(hwnd, x, y):
    """App-logical client point -> screen pixel, through the window's DPI."""
    scale = dpi_of(hwnd) / 96.0
    point = POINT(int(round(x * scale)), int(round(y * scale)))
    if not user32.ClientToScreen(hwnd, ctypes.byref(point)):
        raise OSError(ctypes.get_last_error(), "ClientToScreen")
    return point.x, point.y


def pointer_to(hwnd, x, y, settle=0.5):
    """Put the pointer on an app-logical client point and let gpui see the move."""
    screen_x, screen_y = to_screen(hwnd, x, y)
    if not user32.SetCursorPos(screen_x, screen_y):
        raise OSError(ctypes.get_last_error(), "SetCursorPos")
    time.sleep(settle)
    return screen_x, screen_y


def client_size(hwnd):
    """The client area in the app's own pixels."""
    rect = RECT()
    if not user32.GetClientRect(hwnd, ctypes.byref(rect)):
        raise OSError(ctypes.get_last_error(), "GetClientRect")
    scale = dpi_of(hwnd) / 96.0
    return rect.right / scale, rect.bottom / scale


def non_client_origin(hwnd):
    """Where the client area starts inside the window bitmap, in physical pixels.

    `grab()` captures `GetWindowRect`, so the bitmap begins at the window edge
    (title bar, left border) while the pointer flags begin at the client edge.
    The two spaces are exactly this far apart — measure it, never assume 0.
    """
    window = RECT()
    if not user32.GetWindowRect(hwnd, ctypes.byref(window)):
        raise OSError(ctypes.get_last_error(), "GetWindowRect")
    corner = POINT(0, 0)
    if not user32.ClientToScreen(hwnd, ctypes.byref(corner)):
        raise OSError(ctypes.get_last_error(), "ClientToScreen")
    return corner.x - window.left, corner.y - window.top


def resize_client(hwnd, width, height):
    """Set the **client** area to width x height app-logical pixels.

    `SetWindowPos` sizes the whole window (title bar + borders), so the frame is
    measured first and added back. Resizing needs the window to be resizable at
    all: the app leaves `window_min_size` unset, so this is the only thing that
    lets the narrow-window layout be looked at instead of guessed at.
    """
    window, client = RECT(), RECT()
    if not user32.GetWindowRect(hwnd, ctypes.byref(window)):
        raise OSError(ctypes.get_last_error(), "GetWindowRect")
    if not user32.GetClientRect(hwnd, ctypes.byref(client)):
        raise OSError(ctypes.get_last_error(), "GetClientRect")
    frame_w = (window.right - window.left) - client.right
    frame_h = (window.bottom - window.top) - client.bottom
    scale = dpi_of(hwnd) / 96.0
    want_w = int(round(width * scale)) + frame_w
    want_h = int(round(height * scale)) + frame_h
    SWP_NOMOVE, SWP_NOZORDER, SWP_NOACTIVATE = 0x0002, 0x0004, 0x0010
    if not user32.SetWindowPos(hwnd, 0, 0, 0, want_w, want_h,
                               SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE):
        raise OSError(ctypes.get_last_error(), "SetWindowPos")
    time.sleep(0.8)
    return client_size(hwnd)


def raise_window(hwnd):
    """Put the window on top, returning the window that now owns the foreground.

    `SetForegroundWindow` is refused for a process that is not already foreground,
    so fall back to a topmost/normal bounce: the window ends up raised even when
    the foreground lock stays where it was, and a click only needs the window to be
    topmost *at the point*.
    """
    user32.SetForegroundWindow(hwnd)
    time.sleep(0.2)
    if user32.GetForegroundWindow() == hwnd:
        return hwnd
    HWND_TOPMOST, HWND_NOTOPMOST = -1, -2
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOACTIVATE = 0x0002, 0x0001, 0x0010
    user32.SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
    user32.SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
    time.sleep(0.2)
    return user32.GetForegroundWindow()


def window_at(hwnd, x, y):
    """Which top-level window a click at this client point would land on."""
    screen_x, screen_y = to_screen(hwnd, x, y)
    point = POINT(screen_x, screen_y)
    return user32.GetAncestor(user32.WindowFromPoint(point), 2)  # GA_ROOT


def describe(hwnd):
    length = user32.GetWindowTextLengthW(hwnd)
    title = ctypes.create_unicode_buffer(length + 1)
    user32.GetWindowTextW(hwnd, title, length + 1)
    pid = wintypes.DWORD()
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    exe = process_names().get(pid.value, "?")
    return f"{exe} (hwnd {hwnd}, {title.value!r})"


def pointer_park(hwnd):
    """Move the pointer somewhere inert *inside* the window, and let it repaint.

    Not outside the window: a move outside sends the window no mouse message, so
    nothing repaints and PrintWindow keeps handing back the frame that still has
    the last hovered row shaded. The baseline then carries a hover of its own and
    the diff blames it on the new position. The client's top-right corner is
    padding around a page title — no target can be there.
    """
    width, height = client_size(hwnd)
    return pointer_to(hwnd, width - 10, 10, settle=0.6)


def click_at(hwnd, x, y):
    pointer_to(hwnd, x, y, settle=0.2)
    user32.mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0)
    time.sleep(0.05)
    user32.mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0)
    # 0.4 s 不够：整页重排的那一帧有时还没合成，PrintWindow 交回的是点击前的画面
    # （2026-12-13 深色走查里，切页后的截图连着两张还是旧页）。宁可多等半秒。
    time.sleep(0.9)


def type_text(hwnd, text):
    """Type into whatever has focus, as `WM_CHAR` (UTF-16 code units).

    `SendKeys` is not reachable from this Python and `keybd_event` types into
    whatever window the *user* has in front, which is not what a capture wants.
    Posting the characters to the app's hwnd goes through the same handler the
    keyboard uses, so an input's value and the form's submit path are the real
    ones. Focus still has to be set first — click the field, then type.
    """
    units = []
    for char in text:
        encoded = char.encode("utf-16-le")
        for index in range(0, len(encoded), 2):
            units.append(int.from_bytes(encoded[index:index + 2], "little"))
    for unit in units:
        user32.PostMessageW(hwnd, WM_CHAR, unit, 1)
        time.sleep(0.01)
    time.sleep(0.4)


def wheel_at(hwnd, x, y, notches):
    """Send `notches` wheel steps (positive = up/away) over a client point."""
    pointer_to(hwnd, x, y, settle=0.2)
    user32.mouse_event(MOUSEEVENTF_WHEEL, 0, 0, int(round(notches * 120)), 0)
    time.sleep(0.7)


def press_at(hwnd, x, y):
    """Hold the button down on x,y, then let go somewhere inert.

    Letting go over the element would fire its click (a card would open a page);
    releasing on the page padding cancels it, so a pressed-state screenshot
    leaves the app where it was.
    """
    pointer_to(hwnd, x, y, settle=0.2)
    user32.mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0)
    time.sleep(0.3)
    rows = grab(hwnd)
    pointer_park(hwnd)
    user32.mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0)
    time.sleep(0.2)
    return rows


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


def grab(hwnd):
    """The window's pixels as top-down RGB rows, at physical size."""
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

    rows = []
    for y in range(height):
        row = buffer.raw[y * width * 4:(y + 1) * width * 4]
        rgb = bytearray(width * 3)
        for x in range(width):
            b, g, r = row[x * 4], row[x * 4 + 1], row[x * 4 + 2]
            rgb[x * 3:x * 3 + 3] = bytes((r, g, b))
        rows.append(bytes(rgb))
    return width, height, rows


def diff(before, after, width, height):
    """How many pixels changed, where, and by how much.

    Rows that are byte-identical are skipped whole: a hover repaint touches one
    row of a table, not the window, so this stays fast enough for a 1.7 M-pixel
    image.
    """
    changed = 0
    total = 0
    left, top, right, bottom = width, height, -1, -1
    for y in range(height):
        row_before, row_after = before[y], after[y]
        if row_before == row_after:
            continue
        for x in range(width):
            i = x * 3
            delta = (abs(row_before[i] - row_after[i])
                     + abs(row_before[i + 1] - row_after[i + 1])
                     + abs(row_before[i + 2] - row_after[i + 2]))
            if delta <= PIXEL_EPSILON:
                continue
            changed += 1
            total += delta
            left, right = min(left, x), max(right, x)
            top, bottom = min(top, y), max(bottom, y)
    mean = (total / (changed * 3)) if changed else 0.0
    return changed, (left, top, right + 1, bottom + 1), mean


def write(out_path, width, height, rows, box=None, factor=1.0):
    if out_path.lower().endswith(".png"):
        if box is not None:
            rows, width, height = crop(rows, width, height, box)
        if factor != 1.0:
            width, height, rows = box_scale(rows, width, height, 1.0 / factor)
        write_png(out_path, width, height, rows)
        return width, height

    stride = (width * 3 + 3) & ~3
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


def find_window(target, pid, deadline):
    names = process_names()
    while True:
        for hwnd, window_pid, title in windows():
            exe = names.get(window_pid, "")
            if pid is not None:
                hit = window_pid == pid
            else:
                hit = target.lower() in exe.lower() or target.lower() in title.lower()
            if hit:
                return hwnd, window_pid, exe, title
        if time.time() >= deadline:
            print(f"no visible window matching {target!r}")
            return None
        time.sleep(0.2)


def main():
    if len(sys.argv) < 3:
        print(__doc__.strip())
        return 2
    target, out_path = sys.argv[1], sys.argv[2]
    rest = sys.argv[3:]
    pid = None
    box = None
    factor = 1.0
    hover = None
    click = None
    probe = None
    press = None
    shot_scale = None
    resize = None
    wheel = None
    typing = None
    pixels = []
    bitmap_pixels = []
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
        elif flag == "--hover":
            hover = tuple(int(part) for part in rest.pop(0).split(","))
        elif flag == "--click":
            click = tuple(int(part) for part in rest.pop(0).split(","))
        elif flag == "--probe":
            probe = tuple(int(part) for part in rest.pop(0).split(","))
        elif flag == "--press":
            press = tuple(int(part) for part in rest.pop(0).split(","))
        elif flag == "--from-shot":
            shot_scale = float(rest.pop(0))
        elif flag == "--resize":
            width, height = rest.pop(0).lower().split("x")
            resize = (int(width), int(height))
        elif flag == "--wheel":
            wheel = float(rest.pop(0))
        elif flag == "--type":
            typing = rest.pop(0)
        elif flag == "--pixel":
            pixels.append(tuple(int(part) for part in rest.pop(0).split(",")))
        elif flag == "--bitmap-pixel":
            bitmap_pixels.append(tuple(int(part) for part in rest.pop(0).split(",")))
        else:
            raise SystemExit(f"unknown option {flag}")

    found = find_window(target, pid, deadline)
    if found is None:
        return 1
    hwnd, window_pid, exe, title = found
    origin = non_client_origin(hwnd)
    dpi_scale = dpi_of(hwnd) / 96.0
    print(f"hwnd={hwnd} pid={window_pid} exe={exe} title={title!r} dpi={dpi_of(hwnd)}")
    print(f"client_origin={origin} dpi_scale={dpi_scale} shot_scale={shot_scale}")
    if resize is not None:
        got = resize_client(hwnd, *resize)
        origin = non_client_origin(hwnd)
        print(f"resized to {resize[0]}x{resize[1]} logical, client now "
              f"{got[0]:.0f}x{got[1]:.0f}")
    if shot_scale is not None:
        def to_client(point):
            """A pixel read off a `--from-shot K` shot -> client logical point."""
            shot_x, shot_y = point
            return (
                (shot_x / shot_scale - origin[0]) / dpi_scale,
                (shot_y / shot_scale - origin[1]) / dpi_scale,
            )

        read = {"hover": hover, "click": click, "probe": probe, "press": press}
        for name, point in read.items():
            if point is not None:
                client = to_client(point)
                print(f"{name}: shot {point} -> client ({client[0]:.1f}, {client[1]:.1f})")
        hover, click, probe, press = (
            to_client(read[name]) if read[name] is not None else None
            for name in ("hover", "click", "probe", "press")
        )
        if box is not None:
            box = tuple(int(round(part / shot_scale)) for part in box)
            print(f"crop in shot space -> bitmap {box}")

    width, height, rows = grab(hwnd)
    print(f"window={width}x{height}")

    points = [point for point in (click, hover, probe, press) if point is not None]
    if points:
        foreground = raise_window(hwnd)
        state = "foreground" if foreground == hwnd else f"NOT foreground ({describe(foreground)})"
        print(f"raised: {state}")
        for point in points:
            owner = window_at(hwnd, *point)
            if owner != hwnd:
                print(f"refusing to use point {point}: it belongs to {describe(owner)}, "
                      f"not to the window being captured")
                return 1

    if click is not None:
        click_at(hwnd, *click)
        width, height, rows = grab(hwnd)
        print(f"clicked={click}")

    if hover is not None:
        pointer_to(hwnd, *hover)
        width, height, rows = grab(hwnd)
        print(f"hovered={hover}")

    if typing is not None:
        type_text(hwnd, typing)
        width, height, rows = grab(hwnd)
        print(f"typed={typing!r}")

    if wheel is not None:
        spot = hover if hover is not None else (
            client_size(hwnd)[0] / 2, client_size(hwnd)[1] / 2)
        wheel_at(hwnd, *spot, wheel)
        width, height, rows = grab(hwnd)
        print(f"wheel={wheel} at {spot}")

    if probe is not None:
        pointer_park(hwnd)
        width, height, before = grab(hwnd)
        write(f"{out_path}.before.png", width, height, before)
        pointer_to(hwnd, *probe)
        width, height, after = grab(hwnd)
        write(f"{out_path}.after.png", width, height, after)
        changed, bounds, mean = diff(before, after, width, height)
        print(f"probe={probe} changed={changed} box={bounds} mean_delta={mean:.2f}")
        if shot_scale is not None:
            # The box comes out of the bitmap; report it in the space the shot was
            # read in, so "which row lit up" compares to the picture, not to maths.
            print("box in shot space=%s" % (
                tuple(int(round(part * shot_scale)) for part in bounds),))
        if changed == 0:
            print("hover changed nothing")

    if press is not None:
        width, height, rows = press_at(hwnd, press[0], press[1])
        write(f"{out_path}.pressed.png", width, height, rows)
        print(f"pressed={press}")

    if pixels or bitmap_pixels:
        width, height, rows = grab(hwnd)
        for x, y in pixels:
            bx = int(round(x * dpi_scale + origin[0]))
            by = int(round(y * dpi_scale + origin[1]))
            r, g, b = rows[min(by, height - 1)][min(bx, width - 1) * 3:][:3]
            print(f"pixel client ({x},{y}) -> bitmap ({bx},{by}) #{r:02x}{g:02x}{b:02x}")
        for bx, by in bitmap_pixels:
            r, g, b = rows[min(by, height - 1)][min(bx, width - 1) * 3:][:3]
            print(f"pixel bitmap ({bx},{by}) #{r:02x}{g:02x}{b:02x}")

    print("size=%dx%d" % write(out_path, width, height, rows, box, factor))
    print(f"saved={out_path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
