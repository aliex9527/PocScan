"""在屏幕坐标处点击（纯 ctypes，SendInput 鼠标事件）。"""
import ctypes
import sys
import time

x, y = int(sys.argv[1]), int(sys.argv[2])
user32 = ctypes.windll.user32

user32.SetCursorPos(x, y)
time.sleep(0.15)
MOUSEEVENTF_LEFTDOWN = 0x0002
MOUSEEVENTF_LEFTUP = 0x0004
user32.mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0)
time.sleep(0.05)
user32.mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0)
print(f"clicked {x},{y}")
