"""单进程内完成：定位窗口 -> 点击 -> 截图，避免坐标漂移。"""
import ctypes, ctypes.wintypes as wt, sys, time, zlib, struct
try:
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
except Exception:
    pass
user32 = ctypes.windll.user32
gdi32 = ctypes.windll.gdi32

rx, ry, out = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
found = []
@ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
def enum_proc(hwnd, lparam):
    n = user32.GetWindowTextLengthW(hwnd)
    if n > 0:
        buf = ctypes.create_unicode_buffer(n + 1)
        user32.GetWindowTextW(hwnd, buf, n + 1)
        if "工具箱集合" in buf.value and user32.IsWindowVisible(hwnd):
            found.append(hwnd)
    return True
user32.EnumWindows(enum_proc, 0)
hwnd = found[0]
# 窗口已在前台就不要再 ShowWindow/SetForegroundWindow（会触发位置动画导致坐标漂移）
if user32.GetForegroundWindow() != hwnd:
    user32.ShowWindow(hwnd, 9)
    user32.SetForegroundWindow(hwnd)
    time.sleep(0.6)
time.sleep(0.2)
pt = wt.POINT(rx, ry)
user32.ClientToScreen(hwnd, ctypes.byref(pt))
x, y = pt.x, pt.y
print(f"click screen {x},{y}")
user32.SetCursorPos(x, y)
time.sleep(0.15)
for _ in range(2):
    user32.SetCursorPos(x, y)
    time.sleep(0.08)
    user32.mouse_event(0x0002, 0, 0, 0, 0)
    time.sleep(0.06)
    user32.mouse_event(0x0004, 0, 0, 0, 0)
    time.sleep(0.45)
time.sleep(1.0)

# 截图（客户区）
r = wt.RECT(); user32.GetClientRect(hwnd, ctypes.byref(r))
o = wt.POINT(0, 0); user32.ClientToScreen(hwnd, ctypes.byref(o))
w, h = r.right - r.left, r.bottom - r.top
print(f"client {o.x},{o.y} {w}x{h}")

hdc = user32.GetDC(0); mem = gdi32.CreateCompatibleDC(hdc)
bmp = gdi32.CreateCompatibleBitmap(hdc, w, h); gdi32.SelectObject(mem, bmp)
gdi32.BitBlt(mem, 0, 0, w, h, hdc, o.x, o.y, 0x00CC0020)

class BIH(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", wt.LONG), ("biHeight", wt.LONG),
                ("biPlanes", wt.WORD), ("biBitCount", wt.WORD), ("biCompression", wt.DWORD),
                ("biSizeImage", wt.DWORD), ("biXPelsPerMeter", wt.LONG), ("biYPelsPerMeter", wt.LONG),
                ("biClrUsed", wt.DWORD), ("biClrImportant", wt.DWORD)]
bi = BIH(); bi.biSize = ctypes.sizeof(BIH); bi.biWidth = w; bi.biHeight = -h
bi.biPlanes = 1; bi.biBitCount = 32; bi.biCompression = 0
buf = ctypes.create_string_buffer(w * h * 4)
gdi32.GetDIBits(mem, bmp, 0, h, buf, ctypes.byref(bi), 0)

raw = bytearray()
for yy in range(h):
    raw.append(0)
    row = buf[yy * w * 4:(yy + 1) * w * 4]
    for xx in range(w):
        b, g_, rr = row[xx*4], row[xx*4+1], row[xx*4+2]
        raw += bytes((rr, g_, b))
def chunk(t, d):
    c = t + d
    return struct.pack(">I", len(d)) + c + struct.pack(">I", zlib.crc32(c) & 0xffffffff)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) \
    + chunk(b"IDAT", zlib.compress(bytes(raw), 6)) + chunk(b"IEND", b"")
open(out, "wb").write(png)
user32.ReleaseDC(0, hdc)
print("saved", out)
