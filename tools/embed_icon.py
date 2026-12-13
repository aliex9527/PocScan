"""把 ico 写进 exe 资源（纯 ctypes 调 Win32 UpdateResource，不依赖 rc.exe/windres）。

用法：python tools/embed_icon.py target/release/PocScan.exe assets/app_icon.ico
"""
import ctypes
import ctypes.wintypes as wt
import struct
import sys

RT_ICON = 3
RT_GROUP_ICON = 14
LANG_NEUTRAL = 0


def read_ico(path):
    data = open(path, "rb").read()
    reserved, kind, count = struct.unpack_from("<HHH", data, 0)
    if reserved != 0 or kind != 1:
        raise SystemExit("不是合法的 ico 文件")
    entries = []
    for i in range(count):
        off = 6 + i * 16
        w, h, colors, res, planes, bits, size, offset = struct.unpack_from("<BBBBHHII", data, off)
        entries.append(
            dict(w=w, h=h, colors=colors, planes=planes, bits=bits, size=size,
                 image=data[offset: offset + size])
        )
    return entries


def main():
    exe, ico = sys.argv[1], sys.argv[2]
    entries = read_ico(ico)
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.BeginUpdateResourceW.restype = wt.HANDLE
    k32.BeginUpdateResourceW.argtypes = [wt.LPCWSTR, wt.BOOL]
    k32.UpdateResourceW.argtypes = [wt.HANDLE, wt.LPVOID, wt.LPVOID, wt.WORD, wt.LPVOID, wt.DWORD]
    k32.EndUpdateResourceW.argtypes = [wt.HANDLE, wt.BOOL]

    handle = k32.BeginUpdateResourceW(exe, False)
    if not handle:
        raise SystemExit(f"BeginUpdateResource 失败：{ctypes.get_last_error()}")

    for idx, e in enumerate(entries, start=1):
        buf = ctypes.create_string_buffer(e["image"], len(e["image"]))
        ok = k32.UpdateResourceW(handle, ctypes.c_void_p(RT_ICON), ctypes.c_void_p(idx),
                                 LANG_NEUTRAL, buf, len(e["image"]))
        if not ok:
            k32.EndUpdateResourceW(handle, True)
            raise SystemExit(f"写 RT_ICON {idx} 失败：{ctypes.get_last_error()}")

    group = struct.pack("<HHH", 0, 1, len(entries))
    for idx, e in enumerate(entries, start=1):
        group += struct.pack("<BBBBHHIH", e["w"], e["h"], e["colors"], 0,
                            e["planes"], e["bits"], e["size"], idx)
    buf = ctypes.create_string_buffer(group, len(group))
    ok = k32.UpdateResourceW(handle, ctypes.c_void_p(RT_GROUP_ICON), ctypes.c_void_p(1),
                             LANG_NEUTRAL, buf, len(group))
    if not ok:
        k32.EndUpdateResourceW(handle, True)
        raise SystemExit(f"写 RT_GROUP_ICON 失败：{ctypes.get_last_error()}")

    if not k32.EndUpdateResourceW(handle, False):
        raise SystemExit(f"EndUpdateResource 失败：{ctypes.get_last_error()}")
    print(f"已写入 {len(entries)} 个图标尺寸到 {exe}")


if __name__ == "__main__":
    main()
