//! 界面层：侧边导航 + 11 个页面，结构与原版一致。

mod about;
mod config;
mod editor;
mod library;
mod results;
mod scan;
mod settings;

use std::collections::HashSet;
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use eframe::egui;
use egui::{Color32, CornerRadius, RichText};

use crate::engine::{ScanEvent, ScanHit, ScanOptions, ScanSummary};
use crate::report::{PRODUCT, VERSION};
use crate::store::{PocStore, ResultRow, RunRow, TemplateRow};
use crate::theme::{self, ThemeMode};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Library,
    Editor,
    Scan,
    Results,
    Config,
    Settings,
    About,
}

impl Page {
    pub fn key(&self) -> &'static str {
        match self {
            Page::Library => "library",
            Page::Editor => "editor",
            Page::Scan => "scan",
            Page::Results => "results",
            Page::Config => "config",
            Page::Settings => "settings",
            Page::About => "about",
        }
    }
    pub fn title(&self) -> &'static str {
        match self {
            Page::Library => "POC 库",
            Page::Editor => "POC 编辑器",
            Page::Scan => "扫描任务",
            Page::Results => "扫描结果",
            Page::Config => "配置",
            Page::Settings => "设置",
            Page::About => "关于",
        }
    }
    pub fn desc(&self) -> &'static str {
        match self {
            Page::Library => "浏览、导入和管理本地 POC 模板",
            Page::Editor => "编写、校验和调试 POC 模板",
            Page::Scan => "选择目标与 POC 并发起扫描",
            Page::Results => "按任务查看命中详情并导出报告",
            Page::Config => "扫描参数（并发、超时、代理等）",
            Page::Settings => "外观、带外服务与数据管理",
            Page::About => "版本信息、能力清单与免责声明",
        }
    }
    pub fn all() -> Vec<Page> {
        vec![
            Page::Library,
            Page::Editor,
            Page::Scan,
            Page::Results,
            Page::Config,
            Page::Settings,
            Page::About,
        ]
    }
}

pub struct App {
    pub store: Arc<PocStore>,
    pub theme: ThemeMode,
    pub page: Page,

    // POC 库
    pub search: String,
    pub severity_filter: String,
    pub library_version: u64,
    pub library_rows: Vec<TemplateRow>,
    pub selected_ids: HashSet<String>,
    pub library_status: String,
    pub selected_template: Option<TemplateRow>,
    pub import_path: String,
    /// 后台导入任务的进度通道
    pub import_rx: Option<Receiver<ImportEvent>>,
    pub import_progress: (usize, usize),
    pub import_dir_label: String,

    // 编辑器
    pub editor_id: String,
    pub editor_text: String,
    pub editor_msg: String,
    pub editor_ok: bool,
    pub editor_source: String,

    // 扫描
    pub targets: String,
    pub opt: ScanOptions,
    pub scanning: bool,
    pub progress: (usize, usize),
    pub log: Vec<String>,
    pub live_hits: Vec<ScanHit>,
    pub rx: Option<Receiver<ScanEvent>>,
    pub cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub current_run: u64,
    pub summary: Option<ScanSummary>,
    pub scan_scope: ScanScope,

    // 结果
    pub runs: Vec<RunRow>,
    pub selected_run: Option<u64>,
    pub results: Vec<ResultRow>,
    pub selected_result: Option<usize>,
    pub results_version: u64,
    pub results_loaded: bool,
    /// 调试用：启动后自动开始一次扫描
    pub autostart: bool,

    // 设置
    pub oob_mode: String,
    pub oob_port: String,
    pub oob_base_url: String,
    pub oob_poll_url: String,
    pub data_dir_text: String,
    pub settings_msg: String,

    // 侧栏底部的公网地址
    pub public_ip: Option<String>,
    pub public_ip_failed: bool,
    pub public_ip_rx: Option<Receiver<Option<String>>>,
}

/// 后台导入事件。
pub enum ImportEvent {
    Progress(usize, usize),
    Done(Result<crate::model::DirScanPreview, String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ScanScope {
    AllRunnable,
    Selected,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, store: Arc<PocStore>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, ThemeMode::Dark);

        let mut opt = ScanOptions::default();
        let mut oob_mode = opt.oob_mode.clone();
        let mut oob_port = opt.oob_port.to_string();
        let mut oob_base_url = opt.oob_base_url.clone();
        let mut oob_poll_url = opt.oob_poll_url.clone();
        let mut theme_mode = ThemeMode::Dark;
        // 从设置表恢复上次的配置
        for (k, v) in store.all_settings() {
            match k.as_str() {
                "concurrency" => opt.concurrency = v.parse().unwrap_or(opt.concurrency),
                "host_concurrency" => {
                    opt.host_concurrency = v.parse().unwrap_or(opt.host_concurrency)
                }
                "rate_limit" => opt.rate_limit = v.parse().unwrap_or(opt.rate_limit),
                "timeout" => opt.timeout = v.parse().unwrap_or(opt.timeout),
                "retries" => opt.retries = v.parse().unwrap_or(opt.retries),
                "verify_ssl" => opt.verify_ssl = v == "1",
                "follow_redirects" => opt.follow_redirects = v == "1",
                "proxy" => opt.proxy = v,
                "expand_scheme" => opt.expand_scheme = v == "1",
                "cookie_reuse" => opt.cookie_reuse = v == "1",
                "stop_at_first_match" => opt.stop_at_first_match = v == "1",
                "oob_enabled" => opt.oob_enabled = v == "1",
                "oob_mode" => oob_mode = v,
                "oob_port" => oob_port = v,
                "oob_wait" => opt.oob_wait = v.parse().unwrap_or(opt.oob_wait),
                "oob_base_url" => oob_base_url = v,
                "oob_poll_url" => oob_poll_url = v,
                "theme" => {
                    theme_mode = if v == "light" { ThemeMode::Light } else { ThemeMode::Dark };
                }
                _ => {}
            }
        }
        if theme_mode == ThemeMode::Light {
            theme::apply(&cc.egui_ctx, ThemeMode::Light);
        }
        opt.oob_mode = oob_mode.clone();
        opt.oob_port = oob_port.parse().unwrap_or(crate::dnslog::DEFAULT_OOB_PORT);
        opt.oob_base_url = oob_base_url.clone();
        opt.oob_poll_url = oob_poll_url.clone();

        let library_version = store.template_version();
        let library_rows = store.list_templates("", None, 500);
        let runs = store.list_runs();

        let mut app = Self {
            store,
            theme: theme_mode,
            page: Page::Library,
            search: String::new(),
            severity_filter: String::new(),
            library_version,
            library_rows,
            selected_ids: HashSet::new(),
            library_status: String::new(),
            selected_template: None,
            import_path: String::new(),
            import_rx: None,
            import_progress: (0, 0),
            import_dir_label: String::new(),
            editor_id: String::new(),
            editor_text: String::new(),
            editor_msg: String::new(),
            editor_ok: false,
            editor_source: String::new(),
            targets: String::new(),
            opt,
            scanning: false,
            progress: (0, 0),
            log: Vec::new(),
            live_hits: Vec::new(),
            rx: None,
            cancel: None,
            current_run: 0,
            summary: None,
            scan_scope: ScanScope::AllRunnable,
            runs,
            selected_run: None,
            results: Vec::new(),
            selected_result: None,
            results_version: 0,
            results_loaded: false,
            autostart: false,
            oob_mode,
            oob_port,
            oob_base_url,
            oob_poll_url,
            data_dir_text: crate::store::default_data_dir().to_string_lossy().to_string(),
            settings_msg: String::new(),
            public_ip: None,
            public_ip_failed: false,
            public_ip_rx: None,
        };
        app.refresh_public_ip();
        // 调试用：POCSCAN_IMPORT_DIR=<目录> 启动即导入
        if let Ok(dir) = std::env::var("POCSCAN_IMPORT_DIR") {
            if !dir.trim().is_empty() {
                app.import_path = dir.clone();
                app.import_dir(dir.trim());
            }
        }
        app.autostart = std::env::var("POCSCAN_AUTOSCAN").map(|v| v == "1").unwrap_or(false);
        // 调试用：POCSCAN_THEME=light 强制浅色
        if let Ok(t) = std::env::var("POCSCAN_THEME") {
            let mode = if t.trim() == "light" {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            };
            app.theme = mode;
            theme::apply(&cc.egui_ctx, mode);
        }
        // 调试用：POCSCAN_TARGETS 预填扫描目标
        if let Ok(t) = std::env::var("POCSCAN_TARGETS") {
            app.targets = t;
        }
        // 调试用：POCSCAN_PAGE=about 可直接打开指定页面
        if let Ok(key) = std::env::var("POCSCAN_PAGE") {
            if let Some(page) = Page::all().into_iter().find(|p| p.key() == key.trim()) {
                app.page = page;
            }
        }
        app
    }

    /// 后台查一次公网地址（避免阻塞界面）。
    pub fn refresh_public_ip(&mut self) {
        if self.public_ip_rx.is_some() {
            return;
        }
        self.public_ip = None;
        self.public_ip_failed = false;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::netinfo::public_ipv4());
        });
        self.public_ip_rx = Some(rx);
    }

    fn drain_public_ip(&mut self) {
        let Some(rx) = self.public_ip_rx.take() else {
            return;
        };
        match rx.try_recv() {
            Ok(Some(ip)) => self.public_ip = Some(ip),
            Ok(None) => self.public_ip_failed = true,
            Err(std::sync::mpsc::TryRecvError::Empty) => self.public_ip_rx = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.public_ip_failed = true,
        }
    }

    fn save_settings(&self) {
        let s = &self.store;
        s.set_setting("concurrency", &self.opt.concurrency.to_string());
        s.set_setting("host_concurrency", &self.opt.host_concurrency.to_string());
        s.set_setting("rate_limit", &self.opt.rate_limit.to_string());
        s.set_setting("timeout", &self.opt.timeout.to_string());
        s.set_setting("retries", &self.opt.retries.to_string());
        s.set_setting("verify_ssl", if self.opt.verify_ssl { "1" } else { "0" });
        s.set_setting("follow_redirects", if self.opt.follow_redirects { "1" } else { "0" });
        s.set_setting("proxy", &self.opt.proxy);
        s.set_setting("expand_scheme", if self.opt.expand_scheme { "1" } else { "0" });
        s.set_setting("cookie_reuse", if self.opt.cookie_reuse { "1" } else { "0" });
        s.set_setting(
            "stop_at_first_match",
            if self.opt.stop_at_first_match { "1" } else { "0" },
        );
        s.set_setting("oob_enabled", if self.opt.oob_enabled { "1" } else { "0" });
        s.set_setting("oob_mode", &self.oob_mode);
        s.set_setting("oob_port", &self.oob_port);
        s.set_setting("oob_wait", &self.opt.oob_wait.to_string());
        s.set_setting("oob_base_url", &self.oob_base_url);
        s.set_setting("oob_poll_url", &self.oob_poll_url);
        s.set_setting(
            "theme",
            if self.theme == ThemeMode::Light { "light" } else { "dark" },
        );
    }

    fn refresh_library(&mut self) {
        let sev = if self.severity_filter.is_empty() {
            None
        } else {
            Some(self.severity_filter.as_str())
        };
        self.library_rows = self.store.list_templates(&self.search, sev, 500);
        self.library_version = self.store.template_version();
    }

    fn drain_scan_events(&mut self) {
        let mut finished = None;
        if let Some(rx) = self.rx.take() {
            let mut keep = true;
            loop {
                match rx.try_recv() {
                    Ok(ScanEvent::Started(total)) => {
                        self.progress = (0, total);
                    }
                    Ok(ScanEvent::Progress(done, total)) => {
                        self.progress = (done, total);
                    }
                    Ok(ScanEvent::Hit(hit)) => {
                        self.live_hits.push(*hit);
                    }
                    Ok(ScanEvent::Log(line)) => {
                        self.log.push(line);
                        if self.log.len() > 300 {
                            self.log.remove(0);
                        }
                    }
                    Ok(ScanEvent::Finished(summary)) => {
                        finished = Some(*summary);
                        keep = false;
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        keep = false;
                        break;
                    }
                }
            }
            if keep {
                self.rx = Some(rx);
            }
        }
        if let Some(summary) = finished {
            self.scanning = false;
            self.persist_scan(&summary);
            self.summary = Some(summary);
            self.runs = self.store.list_runs();
        }
    }

    /// 扫描结束后把命中写入结果库。
    fn persist_scan(&mut self, summary: &ScanSummary) {
        let run_id = if self.current_run == 0 {
            let run = RunRow {
                id: 0,
                name: format!("扫描 {}", chrono::Local::now().format("%m-%d %H:%M")),
                targets: self.targets.lines().take(5).collect::<Vec<_>>().join(", "),
                status: if summary.stopped { "已停止".into() } else { "已完成".into() },
                total: summary.total_jobs as i64,
                done: summary.finished_jobs as i64,
                hits: summary.hit_count as i64,
                requests: summary.request_count as i64,
                errors: summary.error_count as i64,
                elapsed: summary.elapsed,
                template_ids: String::new(),
                started_at: 0.0,
                finished_at: 0.0,
            };
            self.store.create_run(&run)
        } else {
            self.current_run
        };
        for hit in &self.live_hits {
            let row = ResultRow {
                id: 0,
                run_id,
                template_id: hit.template_id.clone(),
                template_name: hit.template_name.clone(),
                severity: hit.severity.clone(),
                target: hit.target.clone(),
                url: hit.url.clone(),
                matcher: hit.matcher_name.clone(),
                detail: hit.detail.clone(),
                status_code: hit.status_code,
                content_length: hit.content_length,
                elapsed_ms: hit.elapsed_ms,
                extracted: hit.extracted_text(),
                request_raw: hit.request_raw.clone(),
                response_raw: hit.response_raw.clone(),
                oob: hit.oob_records.join("\n"),
                created_at: hit.timestamp,
            };
            self.store.add_result(run_id, row);
        }
        self.selected_run = Some(run_id);
        self.results = self.store.list_results(Some(run_id));
        self.results_version += 1;
    }

    fn start_scan(&mut self) {
        if self.scanning {
            return;
        }
        let targets: Vec<String> = crate::engine::normalize_targets(
            &[self.targets.clone()],
            self.opt.expand_scheme,
        );
        if targets.is_empty() {
            self.log.push("没有可用的目标，扫描已取消".into());
            return;
        }
        let ids: Vec<String> = match self.scan_scope {
            ScanScope::Selected => self.selected_ids.iter().cloned().collect(),
            ScanScope::AllRunnable => self
                .store
                .list_templates("", None, usize::MAX)
                .into_iter()
                .filter(|r| r.runnable)
                .map(|r| r.id)
                .collect(),
        };
        if ids.is_empty() {
            self.log
                .push("没有选中的 POC（到「POC 库」勾选，或把范围切到「全部可执行」）".into());
            return;
        }
        let templates = self.store.templates_by_ids(&ids);
        if templates.is_empty() {
            self.log.push("所选 POC 均不可执行，扫描已取消".into());
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.opt.oob_mode = self.oob_mode.clone();
        self.opt.oob_port = self.oob_port.parse().unwrap_or(crate::dnslog::DEFAULT_OOB_PORT);
        self.opt.oob_base_url = self.oob_base_url.clone();
        self.opt.oob_poll_url = self.oob_poll_url.clone();

        let catcher = if self.opt.oob_enabled && self.oob_mode == "local" {
            match crate::dnslog::OutOfBandCatcher::start(self.opt.oob_port) {
                Ok(c) => Some(Arc::new(c)),
                Err(e) => {
                    self.log.push(e);
                    None
                }
            }
        } else {
            None
        };

        self.live_hits.clear();
        self.log.clear();
        self.summary = None;
        self.progress = (0, 0);
        self.scanning = true;
        self.rx = Some(rx);
        self.cancel = Some(cancel.clone());
        self.current_run = 0;
        let options = self.opt.clone();
        crate::engine::start_scan(targets, templates, options, catcher, tx, cancel);
    }
}

pub fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(text)
            .size(13.0)
            .strong()
            .color(ui.visuals().text_color()),
    );
    ui.add_space(4.0);
}

pub fn muted(ui: &mut egui::Ui, text: &str) {
    let color = ui.visuals().weak_text_color();
    ui.label(RichText::new(text).size(12.0).color(color));
}

pub fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let p = palette_of(ui);
    egui::Frame::NONE
        .fill(p.panel)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            // 卡片按父级宽度撑满，避免内容少时挤在左边
            ui.set_min_width(ui.available_width());
            add(ui)
        });
}

pub fn palette_of(ui: &egui::Ui) -> theme::Palette {
    if ui.visuals().dark_mode {
        theme::DARK
    } else {
        theme::LIGHT
    }
}

pub fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let p = palette_of(ui);
    egui::Frame::NONE
        .fill(color.gamma_multiply(0.18))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.6)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(color));
        });
    let _ = p;
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.autostart && !self.scanning {
            self.start_scan();
            self.autostart = false;
        }
        self.drain_scan_events();
        self.drain_import_events();
        self.drain_public_ip();
        let ctx = root.ctx().clone();
        if self.scanning {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        // 后台导入期间必须持续出帧，否则收不到完成事件（egui 是按需重绘）
        if self.import_rx.is_some() || self.public_ip_rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let p = theme::palette(self.theme);

        egui::Panel::left("nav")
            .exact_size(216.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar)
                    .inner_margin(egui::Margin::symmetric(10, 12)),
            )
            .show(root, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(PRODUCT)
                            .size(17.0)
                            .strong()
                            .color(p.text),
                    );
                });
                muted(ui, &format!("v{VERSION}"));
                ui.add_space(10.0);
                for page in Page::all() {
                    ui.add_space(3.0);
                    let active = self.page == page;
                    let fill = if active { p.sidebar_active } else { Color32::TRANSPARENT };
                    let resp = egui::Frame::NONE
                        .fill(fill)
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let color = if active { p.text } else { p.muted };
                                ui.label(RichText::new(page.title()).size(13.0).color(color));
                            });
                        })
                        .response;
                    let resp = resp.interact(egui::Sense::click());
                    if resp.clicked() {
                        self.page = page;
                    }
                    if resp.hovered() && !active {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                }
                // 底部信息贴到侧栏最下方
                let need = if self.scanning { 130.0 } else { 112.0 };
                let rest = ui.available_height() - need;
                if rest > 0.0 {
                    ui.add_space(rest);
                }
                ui.separator();
                ui.add_space(5.0);
                egui::Grid::new("side-addr")
                    .num_columns(2)
                    .spacing([8.0, 5.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("本机 IP").size(11.0).color(p.muted));
                        ui.label(
                            RichText::new(crate::dnslog::local_ip())
                                .size(11.5)
                                .monospace()
                                .color(p.text),
                        );
                        ui.end_row();

                        ui.label(RichText::new("公网 IP").size(11.0).color(p.muted));
                        let (text, color) = match (&self.public_ip, self.public_ip_failed) {
                            (Some(ip), _) => (ip.clone(), p.text),
                            (None, true) => ("未获取到".to_string(), p.muted),
                            _ => ("查询中…".to_string(), p.muted),
                        };
                        let resp = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(text).size(11.5).monospace().color(color),
                                )
                                .sense(egui::Sense::click()),
                            )
                            .on_hover_text("点击重新查询");
                        if resp.clicked() {
                            self.refresh_public_ip();
                        }
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        ui.end_row();

                        ui.label(RichText::new("POC 库").size(11.0).color(p.muted));
                        ui.label(
                            RichText::new(format!("{} 条", self.store.count()))
                                .size(11.5)
                                .color(p.text),
                        );
                        ui.end_row();
                    });
                if self.scanning {
                    ui.add_space(3.0);
                    muted(ui, "扫描进行中…");
                }
            });

        egui::Panel::top("header")
            .frame(
                egui::Frame::NONE
                    .fill(p.window)
                    .inner_margin(egui::Margin::symmetric(18, 10)),
            )
            .show(root, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(self.page.title())
                                .size(18.0)
                                .strong()
                                .color(p.text),
                        );
                        muted(ui, self.page.desc());
                    });
                });
            });

        self.import_overlay(&ctx);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(p.window)
                    .inner_margin(egui::Margin::symmetric(18, 12)),
            )
            .show(root, |ui| match self.page {
                Page::Library => self.page_library(ui),
                Page::Editor => self.page_editor(ui),
                Page::Scan => self.page_scan(ui),
                Page::Results => self.page_results(ui),
                Page::Config => self.page_config(ui),
                Page::Settings => self.page_settings(ui),
                Page::About => self.page_about(ui),
            });
    }
}

pub fn product_title() -> String {
    format!("{PRODUCT}　v{VERSION}")
}
