"""打印匹配窗口的物理像素矩形与系统 DPI 缩放。"""
import ctypes
import ctypes.wintypes as wt
import sys

user32 = ctypes.windll.user32
try:
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
except Exception:
    pass

title = sys.argv[1] if len(sys.argv) > 1 else "工具箱集合"
found = []


@ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
def enum_proc(hwnd, lparam):
    n = user32.GetWindowTextLengthW(hwnd)
    if n > 0:
        buf = ctypes.create_unicode_buffer(n + 1)
        user32.GetWindowTextW(hwnd, buf, n + 1)
        if title in buf.value and user32.IsWindowVisible(hwnd):
            found.append((hwnd, buf.value))
    return True


user32.EnumWindows(enum_proc, 0)
if not found:
    print("no window")
    raise SystemExit(1)
hwnd, name = found[0]
r = wt.RECT()
user32.GetClientRect(hwnd, ctypes.byref(r))
pt = wt.POINT(0, 0)
user32.ClientToScreen(hwnd, ctypes.byref(pt))
print(f"title={name}")
print(f"client_rect=({pt.x},{pt.y})+{r.right-r.left}x{r.bottom-r.top}")


class LOGFONT(ctypes.Structure):
    _fields_ = [("lfFaceName", wt.WCHAR * 32)]


gdi32 = ctypes.windll.gdi32
hdc = user32.GetDC(hwnd or 0)
LOGPIXELSX = 88
dpi = gdi32.GetDeviceCaps(hdc, LOGPIXELSX)
user32.ReleaseDC(hwnd, hdc)
print(f"dpi={dpi} scale={dpi/96:.2f}")
