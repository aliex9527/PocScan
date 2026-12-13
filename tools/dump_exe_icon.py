"""从 exe 里取出图标并存成 PNG，用于肉眼核对。"""
import ctypes
import ctypes.wintypes as wt
import struct
import sys
import zlib

path = sys.argv[1]
out = sys.argv[2] if len(sys.argv) > 2 else "exe_icon.png"

shell32 = ctypes.WinDLL("shell32", use_last_error=True)
user32 = ctypes.windll.user32
gdi32 = ctypes.windll.gdi32


class ICONINFO(ctypes.Structure):
    _fields_ = [("fIcon", wt.BOOL), ("xHotspot", wt.DWORD), ("yHotspot", wt.DWORD),
                ("hbmMask", ctypes.c_void_p), ("hbmColor", ctypes.c_void_p)]


gdi32.GetObjectW.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p]
gdi32.GetDIBits.argtypes = [ctypes.c_void_p, ctypes.c_void_p, wt.UINT, wt.UINT,
                            ctypes.c_void_p, ctypes.c_void_p, wt.UINT]
gdi32.GetDIBits.restype = ctypes.c_int
user32.GetDC.argtypes = [ctypes.c_void_p]
user32.GetDC.restype = ctypes.c_void_p
user32.ReleaseDC.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
user32.GetIconInfo.argtypes = [ctypes.c_void_p, ctypes.POINTER(ICONINFO)]


class BIH(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", wt.LONG), ("biHeight", wt.LONG),
                ("biPlanes", wt.WORD), ("biBitCount", wt.WORD), ("biCompression", wt.DWORD),
                ("biSizeImage", wt.DWORD), ("biXPelsPerMeter", wt.LONG),
                ("biYPelsPerMeter", wt.LONG), ("biClrUsed", wt.DWORD), ("biClrImportant", wt.DWORD)]


class BI(ctypes.Structure):
    _fields_ = [("bmiHeader", BIH), ("bmiColors", wt.DWORD * 3)]


class BM(ctypes.Structure):
    _fields_ = [("bmType", wt.LONG), ("bmWidth", wt.LONG), ("bmHeight", wt.LONG),
                ("bmWidthBytes", wt.LONG), ("bmPlanes", wt.WORD), ("bmBitsPixel", wt.WORD),
                ("bmBits", ctypes.c_void_p)]


def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)


def save_png(rgba, w, h, name):
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        rows += rgba[y * w * 4:(y + 1) * w * 4]
    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(bytes(rows), 6))
    png += chunk(b"IEND", b"")
    open(name, "wb").write(png)


def grab(h, name):
    ii = ICONINFO()
    if not user32.GetIconInfo(h, ctypes.byref(ii)):
        print("GetIconInfo 失败")
        return
    hbm = ii.hbmColor or ii.hbmMask
    bm = BM()
    gdi32.GetObjectW(hbm, ctypes.sizeof(bm), ctypes.byref(bm))
    w, hh = bm.bmWidth, bm.bmHeight
    bi = BI()
    bi.bmiHeader.biSize = ctypes.sizeof(BIH)
    bi.bmiHeader.biWidth = w
    bi.bmiHeader.biHeight = -hh
    bi.bmiHeader.biPlanes = 1
    bi.bmiHeader.biBitCount = 32
    buf = ctypes.create_string_buffer(w * hh * 4)
    hdc = user32.GetDC(None)
    ok = gdi32.GetDIBits(hdc, hbm, 0, hh, buf, ctypes.byref(bi), 0)
    user32.ReleaseDC(None, hdc)
    if not ok:
        print("GetDIBits 失败")
        return
    raw = bytearray(buf.raw)
    for i in range(0, len(raw), 4):
        raw[i], raw[i + 2] = raw[i + 2], raw[i]
    save_png(bytes(raw), w, hh, name)
    print(f"{name}: {w}x{hh}")


large = ctypes.c_void_p()
small = ctypes.c_void_p()
n = shell32.ExtractIconExW(path, 0, ctypes.byref(large), ctypes.byref(small), 1)
print("ExtractIconEx:", n, "large:", hex(large.value or 0), "small:", hex(small.value or 0))
if large.value:
    grab(large, out)
if small.value:
    grab(small, out.replace(".png", "_small.png"))
