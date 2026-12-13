"""把指定标题的窗口置顶（并可最大化），方便截图检查。"""
import ctypes
import ctypes.wintypes as wt
import sys

user32 = ctypes.windll.user32

title = sys.argv[1] if len(sys.argv) > 1 else "工具箱集合"
want_max = "--max" in sys.argv

hwnds = []


@ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
def enum_proc(hwnd, lparam):
    n = user32.GetWindowTextLengthW(hwnd)
    if n > 0:
        buf = ctypes.create_unicode_buffer(n + 1)
        user32.GetWindowTextW(hwnd, buf, n + 1)
        if title in buf.value and user32.IsWindowVisible(hwnd):
            hwnds.append((hwnd, buf.value))
    return True


user32.EnumWindows(enum_proc, 0)
if not hwnds:
    print("no window matched")
    raise SystemExit(1)
hwnd, name = hwnds[0]
print(f"found: {name} hwnd={hwnd}")
user32.ShowWindow(hwnd, 3 if want_max else 9)  # 3=MAXIMIZE 9=SW_RESTORE
user32.SetForegroundWindow(hwnd)
user32.BringWindowToTop(hwnd)
print("ok")
