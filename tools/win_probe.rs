//! 开发期 GUI 核对工具（替代原先的一组 Python 脚本），纯 Rust + Win32，零第三方依赖。
//!
//! ```text
//! win_probe shot     <out.png> [x y w h]          截整屏（虚拟屏幕）或指定区域
//! win_probe shotwin  <title> <out.png> [--focus]   截窗口客户区
//! win_probe rect     <title>                       打印客户区矩形与 DPI 缩放
//! win_probe focus    <title> [--max]               置顶（--max 最大化）
//! win_probe click    <x> <y>                       屏幕坐标点击
//! win_probe wclick   <title> <rx> <ry>             客户区相对坐标点击（SendInput 路径）
//! win_probe postclick<title> <rx> <ry>            向窗口投递鼠标消息（egui 下通常无效，仅兜底）
//! win_probe probe    <title> <rx> <ry> <out.png>   点击两次后截客户区（单进程，防坐标漂移）
//! win_probe hit      <x> <y>                       查屏幕上某点属于哪个窗口（调试用）
//! win_probe icon     <exe> <out.png>               导出 exe 的图标（大/小两档）
//! win_probe list                                   列出所有可见窗口标题（调试匹配用）
//! ```
//!
//! `title` 是窗口标题的匹配词，按「完全相同 > 以它开头 > 包含」的优先级挑窗口。

use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::thread::sleep;
use std::time::Duration;

type Hwnd = isize;
type Hdc = isize;
type Hbitmap = isize;
type Hicon = isize;

const SM_XVIRTUALSCREEN: i32 = 76;
const SM_YVIRTUALSCREEN: i32 = 77;
const SM_CXVIRTUALSCREEN: i32 = 78;
const SM_CYVIRTUALSCREEN: i32 = 79;
const LOGPIXELSX: i32 = 88;
const SRCCOPY: u32 = 0x00CC_0020;
const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;

#[repr(C)]
#[derive(Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Default)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels_per_meter: i32,
    y_pels_per_meter: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
#[derive(Default)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 3],
}

#[repr(C)]
#[derive(Default)]
struct IconInfo {
    is_icon: i32,
    x_hotspot: u32,
    y_hotspot: u32,
    mask: Hbitmap,
    color: Hbitmap,
}

#[repr(C)]
#[derive(Default)]
struct Bitmap {
    kind: i32,
    width: i32,
    height: i32,
    width_bytes: i32,
    planes: u16,
    bits_pixel: u16,
    bits: *mut c_void,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetDC(hwnd: Hwnd) -> Hdc;
    fn ReleaseDC(hwnd: Hwnd, hdc: Hdc) -> i32;
    fn EnumWindows(cb: extern "system" fn(Hwnd, isize) -> i32, lparam: isize) -> i32;
    fn GetWindowTextW(hwnd: Hwnd, buf: *mut u16, max: i32) -> i32;
    fn GetWindowTextLengthW(hwnd: Hwnd) -> i32;
    fn IsWindowVisible(hwnd: Hwnd) -> i32;
    fn GetForegroundWindow() -> Hwnd;
    fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
    fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    fn BringWindowToTop(hwnd: Hwnd) -> i32;
    fn ClientToScreen(hwnd: Hwnd, pt: *mut Point) -> i32;
    fn GetClientRect(hwnd: Hwnd, rc: *mut Rect) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn mouse_event(flags: u32, dx: i32, dy: i32, data: u32, extra: usize);
    fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn GetIconInfo(icon: Hicon, info: *mut IconInfo) -> i32;
    fn WindowFromPoint(pt: Point) -> Hwnd;
    fn GetAncestor(hwnd: Hwnd, flags: u32) -> Hwnd;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
    fn CreateCompatibleBitmap(hdc: Hdc, w: i32, h: i32) -> Hbitmap;
    fn SelectObject(hdc: Hdc, obj: Hbitmap) -> Hbitmap;
    fn BitBlt(dst: Hdc, x: i32, y: i32, w: i32, h: i32, src: Hdc, sx: i32, sy: i32, rop: u32) -> i32;
    fn GetDIBits(
        hdc: Hdc,
        bmp: Hbitmap,
        start: u32,
        lines: u32,
        bits: *mut c_void,
        info: *mut BitmapInfo,
        usage: u32,
    ) -> i32;
    fn DeleteObject(obj: Hbitmap) -> i32;
    fn DeleteDC(hdc: Hdc) -> i32;
    fn GetDeviceCaps(hdc: Hdc, index: i32) -> i32;
    fn GetObjectW(obj: Hbitmap, size: i32, out: *mut c_void) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ExtractIconExW(
        file: *const u16,
        index: i32,
        large: *mut Hicon,
        small: *mut Hicon,
        count: u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> isize;
    fn GetProcAddress(lib: isize, name: *const u8) -> *mut c_void;
}

// ---------------------------------------------------------------- 基础工具

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn dpi_aware() {
    // 2 = PROCESS_PER_MONITOR_DPI_AWARE，避免高 DPI 下截图被系统拉伸。
    // 这台机器的 mingw 没有 libshcore.a，所以 LoadLibrary + GetProcAddress 动态取。
    unsafe {
        let lib = LoadLibraryW(wide("shcore.dll").as_ptr());
        if lib == 0 {
            return;
        }
        let proc = GetProcAddress(lib, c"SetProcessDpiAwareness".as_ptr() as *const u8);
        if proc.is_null() {
            return;
        }
        let set: extern "system" fn(i32) -> i32 = std::mem::transmute(proc);
        set(2);
    }
}

extern "system" fn enum_cb(hwnd: Hwnd, lparam: isize) -> i32 {
    let out = unsafe { &mut *(lparam as *mut Vec<(Hwnd, String)>) };
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len > 0 {
        let mut buf = vec![0u16; (len + 1) as usize];
        let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1) };
        if n > 0 {
            buf.truncate(n as usize);
            let title = String::from_utf16_lossy(&buf);
            if unsafe { IsWindowVisible(hwnd) } != 0 {
                out.push((hwnd, title));
            }
        }
    }
    1
}

fn all_windows() -> Vec<(Hwnd, String)> {
    let mut found: Vec<(Hwnd, String)> = Vec::new();
    unsafe {
        EnumWindows(enum_cb, &mut found as *mut _ as isize);
    }
    found
}

/// 按「完全相同 > 以它开头 > 包含」打分，避免「PocScan」误命中浏览器标签页标题。
fn find_window(title: &str) -> Option<(Hwnd, String)> {
    let mut best: Option<(u8, Hwnd, String)> = None;
    for (hwnd, text) in all_windows() {
        let score = if text == title {
            3
        } else if text.starts_with(title) {
            2
        } else if text.contains(title) {
            1
        } else {
            0
        };
        if score > 0 && best.as_ref().map_or(true, |b| score > b.0) {
            best = Some((score, hwnd, text));
        }
    }
    best.map(|(_, hwnd, text)| (hwnd, text))
}

fn require_window(title: &str) -> (Hwnd, String) {
    match find_window(title) {
        Some(w) => w,
        None => {
            eprintln!("没找到标题包含「{title}」的可见窗口");
            std::process::exit(1);
        }
    }
}

// ---------------------------------------------------------------- PNG 输出

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = Vec::with_capacity(tag.len() + data.len());
    body.extend_from_slice(tag);
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

/// 写 8 位 RGBA PNG。IDAT 用「存储型 deflate 块」，无需压缩库。
fn save_png(path: &str, width: u32, height: u32, rgba: &[u8]) -> bool {
    let stride = width as usize * 4;
    if rgba.len() < stride * height as usize {
        eprintln!("像素数据长度不对：{} < {}", rgba.len(), stride * height as usize);
        return false;
    }
    // 每行前置过滤字节 0
    let mut scan = Vec::with_capacity((stride + 1) * height as usize);
    for y in 0..height as usize {
        scan.push(0u8);
        scan.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }

    // zlib：0x78 0x01 + 若干存储块 + adler32
    let mut zlib = Vec::with_capacity(scan.len() + scan.len() / 65535 * 5 + 16);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let mut rest = scan.as_slice();
    while !rest.is_empty() {
        let take = rest.len().min(65535);
        let last = (take == rest.len()) as u8;
        let len = take as u16;
        zlib.push(last);
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&rest[..take]);
        rest = &rest[take..];
    }
    zlib.extend_from_slice(&adler32(&scan).to_be_bytes());

    let mut out = Vec::with_capacity(zlib.len() + 128);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8bit / RGBA / deflate / 无过滤 / 无隔行
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &zlib);
    png_chunk(&mut out, b"IEND", &[]);

    match std::fs::write(path, &out) {
        Ok(()) => true,
        Err(err) => {
            eprintln!("写 {path} 失败：{err}");
            false
        }
    }
}

// ---------------------------------------------------------------- 抓屏

/// 从屏幕坐标 (x, y) 抓 w×h，返回 RGBA 像素。
fn capture_screen(x: i32, y: i32, w: i32, h: i32) -> Option<(Vec<u8>, u32, u32)> {
    if w <= 0 || h <= 0 {
        eprintln!("抓取区域无效：{w}x{h}");
        return None;
    }
    unsafe {
        let screen = GetDC(0);
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp);
        BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY);

        let mut info = BitmapInfo::default();
        info.header.size = std::mem::size_of::<BitmapInfoHeader>() as u32;
        info.header.width = w;
        info.header.height = -h; // 负数 = 自上而下
        info.header.planes = 1;
        info.header.bit_count = 32;
        info.header.compression = 0;

        let mut buf = vec![0u8; (w * h * 4) as usize];
        let ok = GetDIBits(mem, bmp, 0, h as u32, buf.as_mut_ptr() as *mut c_void, &mut info, 0);

        SelectObject(mem, old);
        DeleteObject(bmp);
        DeleteDC(mem);
        ReleaseDC(0, screen);

        if ok == 0 {
            eprintln!("GetDIBits 失败");
            return None;
        }
        // BGRA -> RGBA，屏幕内容一律视为不透明
        let mut rgba = vec![0u8; buf.len()];
        for (src, dst) in buf.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = 255;
        }
        Some((rgba, w as u32, h as u32))
    }
}

fn client_origin(hwnd: Hwnd) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let mut rc = Rect::default();
        if GetClientRect(hwnd, &mut rc) == 0 {
            return None;
        }
        let mut pt = Point::default();
        if ClientToScreen(hwnd, &mut pt) == 0 {
            return None;
        }
        Some((pt.x, pt.y, rc.right - rc.left, rc.bottom - rc.top))
    }
}

// ---------------------------------------------------------------- 子命令

fn cmd_shot(args: &[String]) {
    let out = args.first().cloned().unwrap_or_else(|| "shot.png".into());
    let (mut x, mut y, mut w, mut h) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    if args.len() >= 5 {
        let nums: Vec<i32> = args[1..5].iter().filter_map(|v| v.parse().ok()).collect();
        if nums.len() == 4 {
            x = nums[0];
            y = nums[1];
            w = nums[2];
            h = nums[3];
        }
    }
    match capture_screen(x, y, w, h) {
        Some((rgba, uw, uh)) => {
            if save_png(&out, uw, uh, &rgba) {
                println!("saved {out} {uw}x{uh} @ ({x},{y})");
            }
        }
        None => std::process::exit(1),
    }
}

fn focus_window(hwnd: Hwnd, maximize: bool, force: bool) {
    unsafe {
        if !force && GetForegroundWindow() == hwnd {
            return;
        }
        ShowWindow(hwnd, if maximize { 3 } else { 9 }); // 3=MAXIMIZE 9=RESTORE
        SetForegroundWindow(hwnd);
        BringWindowToTop(hwnd);
    }
}

fn cmd_focus(args: &[String]) {
    let title = args.first().map(String::as_str).unwrap_or("PocScan");
    let maximize = args.iter().any(|a| a == "--max");
    let (hwnd, name) = require_window(title);
    println!("found: {name} hwnd={hwnd}");
    focus_window(hwnd, maximize, true);
    println!("ok");
}

fn cmd_rect(args: &[String]) {
    let title = args.first().map(String::as_str).unwrap_or("PocScan");
    let (hwnd, name) = require_window(title);
    let Some((x, y, w, h)) = client_origin(hwnd) else {
        eprintln!("取客户区失败");
        std::process::exit(1);
    };
    println!("title={name}");
    println!("client_rect=({x},{y})+{w}x{h}");
    unsafe {
        let hdc = GetDC(hwnd);
        let dpi = GetDeviceCaps(hdc, LOGPIXELSX);
        ReleaseDC(hwnd, hdc);
        println!("dpi={dpi} scale={:.2}", dpi as f32 / 96.0);
    }
}

fn click_at(x: i32, y: i32) {
    unsafe {
        SetCursorPos(x, y);
        sleep(Duration::from_millis(120));
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
        sleep(Duration::from_millis(60));
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
    }
}

fn cmd_click(args: &[String]) {
    if args.len() < 2 {
        eprintln!("用法：win_probe click <x> <y>");
        std::process::exit(2);
    }
    let x: i32 = args[0].parse().expect("x 不是整数");
    let y: i32 = args[1].parse().expect("y 不是整数");
    click_at(x, y);
    println!("clicked {x},{y}");
}

fn client_to_screen(hwnd: Hwnd, rx: i32, ry: i32) -> (i32, i32) {
    let mut pt = Point { x: rx, y: ry };
    unsafe {
        ClientToScreen(hwnd, &mut pt);
    }
    (pt.x, pt.y)
}

fn cmd_wclick(args: &[String]) {
    if args.len() < 3 {
        eprintln!("用法：win_probe wclick <title> <rx> <ry>");
        std::process::exit(2);
    }
    let (hwnd, _) = require_window(&args[0]);
    let rx: i32 = args[1].parse().expect("rx 不是整数");
    let ry: i32 = args[2].parse().expect("ry 不是整数");
    focus_window(hwnd, false, false);
    sleep(Duration::from_millis(200));
    let (x, y) = client_to_screen(hwnd, rx, ry);
    click_at(x, y);
    println!("clicked client {rx},{ry} -> screen {x},{y}");
}

fn cmd_postclick(args: &[String]) {
    if args.len() < 3 {
        eprintln!("用法：win_probe postclick <title> <rx> <ry>");
        std::process::exit(2);
    }
    let (hwnd, _) = require_window(&args[0]);
    let rx: i32 = args[1].parse().expect("rx 不是整数");
    let ry: i32 = args[2].parse().expect("ry 不是整数");
    let lparam = ((ry << 16) | (rx & 0xFFFF)) as isize;
    unsafe {
        PostMessageW(hwnd, WM_MOUSEMOVE, 0, lparam);
        sleep(Duration::from_millis(100));
        PostMessageW(hwnd, WM_LBUTTONDOWN, 1, lparam);
        sleep(Duration::from_millis(80));
        PostMessageW(hwnd, WM_LBUTTONUP, 0, lparam);
    }
    println!("posted click at client {rx},{ry} -> hwnd {hwnd}");
    println!("提示：egui/winit 不处理投递的鼠标消息，此命令在 PocScan 上通常无效，请改用 wclick / probe");
}

fn cmd_probe(args: &[String]) {
    if args.len() < 4 {
        eprintln!("用法：win_probe probe <title> <rx> <ry> <out.png>");
        std::process::exit(2);
    }
    let (hwnd, name) = require_window(&args[0]);
    let rx: i32 = args[1].parse().expect("rx 不是整数");
    let ry: i32 = args[2].parse().expect("ry 不是整数");
    let out = &args[3];

    // 已在前台就不再 ShowWindow/SetForegroundWindow，避免位置动画造成坐标漂移
    focus_window(hwnd, false, false);
    sleep(Duration::from_millis(200));

    let (x, y) = client_to_screen(hwnd, rx, ry);
    println!("click screen {x},{y}");
    for _ in 0..2 {
        click_at(x, y);
        sleep(Duration::from_millis(450));
    }
    sleep(Duration::from_millis(600));

    let Some((ox, oy, w, h)) = client_origin(hwnd) else {
        eprintln!("取客户区失败");
        std::process::exit(1);
    };
    println!("client {ox},{oy} {w}x{h} ({name})");
    match capture_screen(ox, oy, w, h) {
        Some((rgba, uw, uh)) => {
            if save_png(out, uw, uh, &rgba) {
                println!("saved {out} {uw}x{uh}");
            }
        }
        None => std::process::exit(1),
    }
}

fn cmd_hit(args: &[String]) {
    if args.len() < 2 {
        eprintln!("用法：win_probe hit <x> <y>");
        std::process::exit(2);
    }
    let x: i32 = args[0].parse().expect("x 不是整数");
    let y: i32 = args[1].parse().expect("y 不是整数");
    let pt = Point { x, y };
    let hit = unsafe { WindowFromPoint(pt) };
    let root = unsafe { GetAncestor(hit, 2) }; // GA_ROOT
    println!("foreground={} {}", unsafe { GetForegroundWindow() }, title_of(unsafe { GetForegroundWindow() }));
    println!("hit=({x},{y}) hwnd={hit} root={root} title={}", title_of(root));
}

fn title_of(hwnd: Hwnd) -> String {
    if hwnd == 0 {
        return String::new();
    }
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1) };
    buf.truncate(n.max(0) as usize);
    String::from_utf16_lossy(&buf)
}

fn cmd_list() {
    let mut windows = all_windows();
    windows.sort_by(|a, b| a.1.cmp(&b.1));
    println!("{} 个可见窗口：", windows.len());
    for (hwnd, title) in windows {
        println!("  {hwnd:>10}  {title}");
    }
}

fn cmd_shotwin(args: &[String]) {
    if args.len() < 2 {
        eprintln!("用法：win_probe shotwin <title> <out.png> [--focus]");
        std::process::exit(2);
    }
    let (hwnd, _) = require_window(&args[0]);
    let out = &args[1];
    if args.iter().any(|a| a == "--focus") {
        focus_window(hwnd, false, true);
        sleep(Duration::from_millis(400));
    }
    let Some((x, y, w, h)) = client_origin(hwnd) else {
        eprintln!("取客户区失败");
        std::process::exit(1);
    };
    match capture_screen(x, y, w, h) {
        Some((rgba, uw, uh)) => {
            if save_png(out, uw, uh, &rgba) {
                println!("saved {out} {uw}x{uh} @ ({x},{y})");
            }
        }
        None => std::process::exit(1),
    }
}

/// 把图标句柄的位图取出来存 PNG；alpha 全 0 时按不透明处理。
fn save_icon(icon: Hicon, path: &str) {
    unsafe {
        let mut info = IconInfo::default();
        if GetIconInfo(icon, &mut info) == 0 {
            eprintln!("GetIconInfo 失败");
            return;
        }
        let bmp = if info.color != 0 { info.color } else { info.mask };
        let mut bm = Bitmap::default();
        GetObjectW(bmp, std::mem::size_of::<Bitmap>() as i32, &mut bm as *mut _ as *mut c_void);
        let (w, h) = (bm.width, bm.height);
        if w <= 0 || h <= 0 {
            eprintln!("位图尺寸无效：{w}x{h}");
            return;
        }

        let mut bi = BitmapInfo::default();
        bi.header.size = std::mem::size_of::<BitmapInfoHeader>() as u32;
        bi.header.width = w;
        bi.header.height = -h;
        bi.header.planes = 1;
        bi.header.bit_count = 32;

        let mut buf = vec![0u8; (w * h * 4) as usize];
        let screen = GetDC(0);
        let ok = GetDIBits(screen, bmp, 0, h as u32, buf.as_mut_ptr() as *mut c_void, &mut bi, 0);
        ReleaseDC(0, screen);
        if ok == 0 {
            eprintln!("GetDIBits 失败");
            return;
        }
        DeleteObject(bmp);
        if info.color != 0 && info.mask != 0 {
            DeleteObject(info.mask);
        }

        let opaque = buf.chunks_exact(4).all(|px| px[3] == 0);
        let mut rgba = vec![0u8; buf.len()];
        for (src, dst) in buf.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = if opaque { 255 } else { src[3] };
        }
        if save_png(path, w as u32, h as u32, &rgba) {
            println!("{path}: {w}x{h}");
        }
    }
}

fn cmd_icon(args: &[String]) {
    if args.len() < 2 {
        eprintln!("用法：win_probe icon <exe> <out.png>");
        std::process::exit(2);
    }
    let (exe, out) = (&args[0], &args[1]);
    let mut large: Hicon = 0;
    let mut small: Hicon = 0;
    let file = wide(exe);
    let n = unsafe { ExtractIconExW(file.as_ptr(), 0, &mut large, &mut small, 1) };
    println!("ExtractIconEx: {n} large={large:#x} small={small:#x}");
    if n == 0 {
        eprintln!("取不到图标（路径不对或文件没有图标资源）");
        std::process::exit(1);
    }
    if large != 0 {
        save_icon(large, out);
    }
    if small != 0 {
        let small_path = if out.to_lowercase().ends_with(".png") {
            format!("{}_small.png", &out[..out.len() - 4])
        } else {
            format!("{out}_small.png")
        };
        save_icon(small, &small_path);
    }
}

fn main() {
    dpi_aware();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        eprintln!(
            "用法：win_probe <shot|shotwin|rect|focus|click|wclick|postclick|probe|icon|list> ..."
        );
        std::process::exit(2);
    };
    let rest = &args[1..];
    match cmd.as_str() {
        "shot" => cmd_shot(rest),
        "shotwin" => cmd_shotwin(rest),
        "rect" => cmd_rect(rest),
        "focus" => cmd_focus(rest),
        "click" => cmd_click(rest),
        "wclick" => cmd_wclick(rest),
        "postclick" => cmd_postclick(rest),
        "probe" => cmd_probe(rest),
        "icon" => cmd_icon(rest),
        "list" => cmd_list(),
        "hit" => cmd_hit(rest),
        other => {
            eprintln!("未知子命令：{other}");
            std::process::exit(2);
        }
    }
}
