"""按窗口客户区相对坐标点击（内部换算成屏幕坐标）。"""
import ctypes
import ctypes.wintypes as wt
import sys
import time

try:
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
except Exception:
    pass

title = "工具箱集合"
rx, ry = int(sys.argv[1]), int(sys.argv[2])
user32 = ctypes.windll.user32
found = []


@ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
def enum_proc(hwnd, lparam):
    n = user32.GetWindowTextLengthW(hwnd)
    if n > 0:
        buf = ctypes.create_unicode_buffer(n + 1)
        user32.GetWindowTextW(hwnd, buf, n + 1)
        if title in buf.value and user32.IsWindowVisible(hwnd):
            found.append(hwnd)
    return True


user32.EnumWindows(enum_proc, 0)
if not found:
    raise SystemExit("no window")
hwnd = found[0]
user32.ShowWindow(hwnd, 9)
user32.SetForegroundWindow(hwnd)
time.sleep(0.2)

pt = wt.POINT(rx, ry)
user32.ClientToScreen(hwnd, ctypes.byref(pt))
x, y = pt.x, pt.y
user32.SetCursorPos(x, y)
time.sleep(0.12)
user32.mouse_event(0x0002, 0, 0, 0, 0)
time.sleep(0.06)
user32.mouse_event(0x0004, 0, 0, 0, 0)
print(f"clicked client {rx},{ry} -> screen {x},{y}")
