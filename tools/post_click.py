"""直接向窗口投递鼠标消息（客户端坐标），用于 SendInput 不生效的场合。"""
import ctypes
import ctypes.wintypes as wt
import sys
import time

x, y = int(sys.argv[1]), int(sys.argv[2])
user32 = ctypes.windll.user32

hwnds = []
HWND = wt.HWND
@ctypes.WINFUNCTYPE(wt.BOOL, HWND, wt.LPARAM)
def cb(hwnd, lparam):
    buf = ctypes.create_unicode_buffer(256)
    user32.GetWindowTextW(hwnd, buf, 256)
    if "工具箱集合" in buf.value and user32.IsWindowVisible(hwnd):
        hwnds.append(hwnd)
    return True

user32.EnumWindows(cb, 0)
if not hwnds:
    raise SystemExit("window not found")
hwnd = hwnds[0]

lparam = (y << 16) | (x & 0xFFFF)
user32.PostMessageW(hwnd, 0x0200, 0, lparam)          # WM_MOUSEMOVE
time.sleep(0.1)
user32.PostMessageW(hwnd, 0x0201, 1, lparam)          # WM_LBUTTONDOWN (MK_LBUTTON)
time.sleep(0.08)
user32.PostMessageW(hwnd, 0x0202, 0, lparam)          # WM_LBUTTONUP
print(f"posted click at client {x},{y} -> hwnd {hwnd}")
