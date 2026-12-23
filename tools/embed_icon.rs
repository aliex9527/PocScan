//! 把 ico 写进 exe 资源（纯 Rust 调 Win32 `UpdateResource`，不需要 Python / windres / rc.exe）。
//!
//! 用法：`target\release\embed_icon.exe target\release\PocScan.exe assets\app_icon.ico`
//!
//! ico 里每个条目写成一条 `RT_ICON`（id 从 1 递增），再写一条 `RT_GROUP_ICON`（id 1）把它们串起来，语言中性（0）。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

type Handle = *mut core::ffi::c_void;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const LANG_NEUTRAL: u16 = 0;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn BeginUpdateResourceW(file: *const u16, delete_existing: i32) -> Handle;
    fn UpdateResourceW(
        update: Handle,
        ty: *const u16,
        name: *const u16,
        lang: u16,
        data: *const u8,
        size: u32,
    ) -> i32;
    fn EndUpdateResourceW(update: Handle, discard: i32) -> i32;
    fn GetLastError() -> u32;
}

struct Entry {
    width: u8,
    height: u8,
    colors: u8,
    planes: u16,
    bits: u16,
    image: Vec<u8>,
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn u16_at(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

fn u32_at(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn read_ico(buf: &[u8]) -> Result<Vec<Entry>, String> {
    if buf.len() < 6 {
        return Err("ico 太短".into());
    }
    let (reserved, kind, count) = (u16_at(buf, 0), u16_at(buf, 2), u16_at(buf, 4));
    if reserved != 0 || kind != 1 || count == 0 {
        return Err(format!("不是合法的 ico 文件（reserved={reserved} type={kind} count={count}）"));
    }
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let off = 6 + i * 16;
        if off + 16 > buf.len() {
            return Err("ico 目录项被截断".into());
        }
        let size = u32_at(buf, off + 8) as usize;
        let start = u32_at(buf, off + 12) as usize;
        let end = start.checked_add(size).filter(|&e| e <= buf.len());
        let Some(end) = end else {
            return Err(format!("第 {} 个图标数据越界（{start}+{size}）", i + 1));
        };
        out.push(Entry {
            width: buf[off],
            height: buf[off + 1],
            colors: buf[off + 2],
            planes: u16_at(buf, off + 4),
            bits: u16_at(buf, off + 6),
            image: buf[start..end].to_vec(),
        });
    }
    Ok(out)
}

fn fail(update: Handle, msg: &str) -> ! {
    unsafe { EndUpdateResourceW(update, 1) };
    eprintln!("{msg}，GetLastError={}", unsafe { GetLastError() });
    std::process::exit(1);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("用法：embed_icon.exe <exe 路径> <ico 路径>");
        std::process::exit(2);
    }
    let (exe_path, ico_path) = (std::path::Path::new(&args[1]), std::path::Path::new(&args[2]));

    let ico = match std::fs::read(ico_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("读 {} 失败：{e}", ico_path.display());
            std::process::exit(1);
        }
    };
    let entries = match read_ico(&ico) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };

    let exe_wide = wide(exe_path.as_os_str());
    let handle = unsafe { BeginUpdateResourceW(exe_wide.as_ptr(), 0) };
    if handle.is_null() {
        eprintln!(
            "BeginUpdateResource 失败：{}，GetLastError={}",
            exe_path.display(),
            unsafe { GetLastError() }
        );
        std::process::exit(1);
    }

    for (idx, entry) in entries.iter().enumerate() {
        let id = (idx + 1) as u16;
        let ok = unsafe {
            UpdateResourceW(
                handle,
                RT_ICON as usize as *const u16,
                id as usize as *const u16,
                LANG_NEUTRAL,
                entry.image.as_ptr(),
                entry.image.len() as u32,
            )
        };
        if ok == 0 {
            fail(handle, &format!("写 RT_ICON {id}（{}×{}）失败", entry.width, entry.height));
        }
    }

    // GRPICONDIR + count 个 GRPICONDIRENTRY（14 字节，nID 对应上面的 RT_ICON id）
    let mut group = Vec::with_capacity(6 + entries.len() * 14);
    group.extend_from_slice(&0u16.to_le_bytes()); // reserved
    group.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    group.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (idx, entry) in entries.iter().enumerate() {
        group.extend_from_slice(&[
            entry.width,
            entry.height,
            entry.colors,
            0, // reserved
        ]);
        group.extend_from_slice(&entry.planes.to_le_bytes());
        group.extend_from_slice(&entry.bits.to_le_bytes());
        group.extend_from_slice(&(entry.image.len() as u32).to_le_bytes());
        group.extend_from_slice(&((idx + 1) as u16).to_le_bytes());
    }

    let ok = unsafe {
        UpdateResourceW(
            handle,
            RT_GROUP_ICON as usize as *const u16,
            1usize as *const u16,
            LANG_NEUTRAL,
            group.as_ptr(),
            group.len() as u32,
        )
    };
    if ok == 0 {
        fail(handle, "写 RT_GROUP_ICON 失败");
    }

    if unsafe { EndUpdateResourceW(handle, 0) } == 0 {
        eprintln!("EndUpdateResource 提交失败，GetLastError={}", unsafe { GetLastError() });
        std::process::exit(1);
    }

    let sizes: Vec<String> = entries
        .iter()
        .map(|e| {
            let w = if e.width == 0 { 256 } else { e.width as u32 };
            w.to_string()
        })
        .collect();
    println!(
        "已写入 {} 个图标尺寸（{}）到 {}",
        entries.len(),
        sizes.join("/"),
        exe_path.display()
    );
}
