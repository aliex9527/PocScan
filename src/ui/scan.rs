//! 扫描任务页：目标输入、范围选择、执行与实时日志。

use eframe::egui;
use egui::RichText;
use egui_extras::{Column, TableBuilder};

use super::{card, muted, palette_of, section_title, App, ScanScope};
use crate::report::severity_label;
use crate::theme::severity_color;

impl App {
    pub(super) fn page_scan(&mut self, ui: &mut egui::Ui) {
        let p = palette_of(ui);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                section_title(ui, "目标");
                muted(ui, "每行一个；不带协议时同时展开 https 与 http");
            });
            ui.add(
                egui::TextEdit::multiline(&mut self.targets)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("example.com\n192.168.1.10:8080\nhttps://target/path"),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("POC 范围");
                ui.selectable_value(&mut self.scan_scope, ScanScope::AllRunnable, "全部可执行");
                ui.selectable_value(&mut self.scan_scope, ScanScope::Selected, "仅勾选");
                ui.add_space(8.0);
                let scope_text = match self.scan_scope {
                    ScanScope::AllRunnable => format!("{} 个可执行 POC", self.store.runnable_count()),
                    ScanScope::Selected => format!("{} 个已勾选 POC", self.selected_ids.len()),
                };
                muted(ui, &scope_text);
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let start = ui.add_enabled(!self.scanning, egui::Button::new("开始扫描"));
                if start.clicked() {
                    self.start_scan();
                }
                if ui
                    .add_enabled(self.scanning, egui::Button::new("停止"))
                    .clicked()
                {
                    if let Some(flag) = &self.cancel {
                        flag.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    self.log.push("已请求停止，等待当前作业收尾".into());
                }
                ui.add_space(10.0);
                muted(
                    ui,
                    &format!(
                        "并发 {} · 限速 {}/s · 超时 {:.1}s · 重试 {} · 代理 {}",
                        self.opt.concurrency,
                        self.opt.rate_limit,
                        self.opt.timeout,
                        self.opt.retries,
                        if self.opt.proxy.is_empty() { "无" } else { self.opt.proxy.as_str() }
                    ),
                );
            });
            if self.scanning || self.progress.1 > 0 {
                let frac = if self.progress.1 == 0 {
                    0.0
                } else {
                    self.progress.0 as f32 / self.progress.1 as f32
                };
                ui.add_space(6.0);
                ui.add(
                    egui::ProgressBar::new(frac)
                        .text(format!("{}/{}", self.progress.0, self.progress.1))
                        .animate(self.scanning),
                );
            }
            if let Some(s) = &self.summary {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "完成：{} 次请求，{} 条命中，{} 个错误，耗时 {:.1}s（{:.1} req/s）",
                        s.request_count,
                        s.hit_count,
                        s.error_count,
                        s.elapsed,
                        s.requests_per_second()
                    ))
                    .size(12.0)
                    .color(p.success),
                );
            }
        });

        ui.add_space(8.0);
        ui.columns(2, |cols| {
            // 左：实时命中
            let hits = self.live_hits.clone();
            card(&mut cols[0], |ui| {
                section_title(ui, &format!("实时命中（{}）", hits.len()));
                let available = (ui.available_height() - 10.0).max(120.0);
                TableBuilder::new(ui)
                    .id_salt("live-hits")
                    .striped(true)
                    .column(Column::exact(58.0))
                    .column(Column::exact(52.0))
                    .column(Column::initial(150.0).at_least(90.0))
                    .column(Column::remainder())
                    .column(Column::exact(46.0))
                    .max_scroll_height(available)
                    .header(24.0, |mut header| {
                        for t in ["时间", "级别", "POC", "地址", "码"] {
                            header.col(|ui| {
                                ui.label(RichText::new(t).size(12.0).strong().color(p.text));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(22.0, hits.len(), |mut row| {
                            let h = &hits[row.index()];
                            row.col(|ui| {
                                ui.label(RichText::new(h.time_text()).size(11.0).color(p.muted));
                            });
                            row.col(|ui| {
                                ui.label(
                                    RichText::new(severity_label(&h.severity))
                                        .size(11.0)
                                        .color(severity_color(&h.severity, self.theme)),
                                );
                            });
                            row.col(|ui| {
                                let tags = if h.tags.trim().is_empty() {
                                    "标签：—".to_string()
                                } else {
                                    format!("标签：{}", h.tags)
                                };
                                ui.label(
                                    RichText::new(&h.template_id)
                                        .size(11.0)
                                        .color(p.accent),
                                )
                                .on_hover_text(format!(
                                    "{tags}\n第 {} 个请求命中（{}）\n{}",
                                    h.request_index + 1,
                                    h.matcher_name,
                                    h.detail
                                ));
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(&h.url).size(11.0));
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(h.status_code.to_string()).size(11.0));
                            });
                        });
                    });
            });

            // 右：日志
            card(&mut cols[1], |ui| {
                section_title(ui, "运行日志");
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - 10.0).max(120.0))
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.log {
                            ui.label(RichText::new(line).size(11.5).monospace());
                        }
                    });
            });
        });
    }
}
