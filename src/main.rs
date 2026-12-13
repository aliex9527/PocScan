//! PocScan（Rust 重写版）入口。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dnslog;
mod dsl;
mod engine;
mod http;
mod matchers;
mod model;
mod netinfo;
mod report;
mod selftest;
mod store;
mod theme;
mod ui;

use std::sync::Arc;

use eframe::egui;

fn load_icon() -> Option<egui::IconData> {
    const RAW: &[u8] = include_bytes!("../assets/icon_64.rgba");
    if RAW.len() != 64 * 64 * 4 {
        return None;
    }
    Some(egui::IconData {
        rgba: RAW.to_vec(),
        width: 64,
        height: 64,
    })
}

fn main() -> eframe::Result<()> {
    // 自检模式：PocScan.exe --selftest [port]
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--selftest") {
        let port = args
            .iter()
            .position(|a| a == "--selftest")
            .and_then(|i| args.get(i + 1))
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(18081);
        let code = selftest::run(port);
        std::process::exit(code);
    }

    if let Some(pos) = args.iter().position(|a| a == "--bench-import") {
        let dir = args.get(pos + 1).cloned().unwrap_or_default();
        let db = args.get(pos + 2).cloned();
        let code = selftest::bench_import(&dir, db.as_deref());
        std::process::exit(code);
    }

    let path = store::default_db_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let store = match store::PocStore::open(&path) {
        Ok(s) => Arc::new(s),
        Err(err) => {
            // 数据目录不可用时退回到临时路径，保证界面仍能启动
            let fallback = std::env::temp_dir().join("pocscan-rs.db");
            match store::PocStore::open(&fallback) {
                Ok(s) => Arc::new(s),
                Err(e2) => {
                    eprintln!("打开数据文件失败：{err} / {e2}");
                    return Ok(());
                }
            }
        }
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([980.0, 640.0])
        .with_title(ui::product_title());
    if let Some(icon) = load_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        &ui::product_title(),
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, store)))),
    )
}
