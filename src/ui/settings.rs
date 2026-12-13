//! 设置页：外观、带外服务（DNSLog）与数据管理。

use eframe::egui;
use egui::RichText;

use super::{card, muted, palette_of, section_title, App};
use crate::dnslog::DEFAULT_OOB_PORT;
use crate::theme::ThemeMode;

impl App {
    pub(super) fn page_settings(&mut self, ui: &mut egui::Ui) {
        let p = palette_of(ui);
        let mut changed = false;

        card(ui, |ui| {
            section_title(ui, "外观");
            ui.horizontal(|ui| {
                ui.label("主题");
                for (mode, label) in [(ThemeMode::Dark, "深色"), (ThemeMode::Light, "浅色")] {
                    let active = self.theme == mode;
                    let text = if active {
                        RichText::new(label).size(13.0).color(p.accent)
                    } else {
                        RichText::new(label).size(13.0).color(p.muted)
                    };
                    if ui.selectable_label(active, text).clicked() && !active {
                        self.theme = mode;
                        crate::theme::apply(ui.ctx(), mode);
                        changed = true;
                    }
                }
            });
            muted(ui, "侧边栏右上角的按钮也能切换，选择会写入本地设置库。");
        });

        ui.add_space(8.0);

        card(ui, |ui| {
            section_title(ui, "带外服务（DNSLog）");
            muted(
                ui,
                "命中带外检测的 POC 时，把回连记录一并落到结果里。local 会在本机起一个监听端口，custom 走自建平台。",
            );
            ui.add_space(6.0);
            ui.checkbox(&mut self.opt.oob_enabled, "启用带外检测");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("模式");
                for (value, label) in [("local", "本机监听"), ("custom", "自建平台")] {
                    let active = self.oob_mode == value;
                    if ui.selectable_label(active, label).clicked() {
                        self.oob_mode = value.to_string();
                        changed = true;
                    }
                }
            });

            if self.oob_mode == "local" {
                egui::Grid::new("oob-local")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("监听端口");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.oob_port)
                                .desired_width(90.0)
                                .hint_text(DEFAULT_OOB_PORT.to_string()),
                        );
                        ui.end_row();

                        ui.label("等待回连（秒）");
                        ui.add(
                            egui::DragValue::new(&mut self.opt.oob_wait)
                                .speed(0.5)
                                .range(0.5..=60.0),
                        );
                        ui.end_row();
                    });
                ui.add_space(4.0);
                let addr = crate::dnslog::local_ip();
                muted(
                    ui,
                    &format!("当前回连地址：{addr}:{}", self.oob_port.trim()),
                );
            } else {
                egui::Grid::new("oob-custom")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("回连域名");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.oob_base_url)
                                .desired_width(340.0)
                                .hint_text("xxxx.dnslog.cn"),
                        );
                        ui.end_row();

                        ui.label("查询接口");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.oob_poll_url)
                                .desired_width(340.0)
                                .hint_text("http://xxxx.dnslog.cn/getrecords"),
                        );
                        ui.end_row();

                        ui.label("等待回连（秒）");
                        ui.add(
                            egui::DragValue::new(&mut self.opt.oob_wait)
                                .speed(0.5)
                                .range(0.5..=60.0),
                        );
                        ui.end_row();
                    });
                ui.add_space(4.0);
                muted(ui, "回连域名填一级域名，扫描时会在前面拼上随机子域；查询接口会带上子域作为参数。");
            }
        });

        ui.add_space(8.0);

        card(ui, |ui| {
            section_title(ui, "数据管理");
            egui::Grid::new("data-grid")
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    ui.label("数据目录");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.data_dir_text)
                                .desired_width(420.0)
                                .interactive(false),
                        );
                        if ui.button("打开").clicked() {
                            let dir = self.data_dir_text.clone();
                            let _ = std::process::Command::new("explorer").arg(dir).spawn();
                        }
                    });
                    ui.end_row();

                    ui.label("模板 / 结果");
                    muted(
                        ui,
                        &format!(
                            "{} 条模板（可执行 {}），{} 个任务",
                            self.store.count(),
                            self.store.runnable_count(),
                            self.runs.len()
                        ),
                    );
                    ui.end_row();
                });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("清空扫描结果").clicked() {
                    self.store.clear_results();
                    self.runs.clear();
                    self.results.clear();
                    self.selected_run = None;
                    self.selected_result = None;
                    self.results_version += 1;
                    self.settings_msg = "扫描结果已清空".into();
                }
                if ui.button("恢复默认配置").clicked() {
                    let oob_mode = self.oob_mode.clone();
                    let oob_port = self.oob_port.clone();
                    let oob_base = self.oob_base_url.clone();
                    let oob_poll = self.oob_poll_url.clone();
                    self.opt = crate::engine::ScanOptions::default();
                    self.oob_mode = oob_mode;
                    self.oob_port = oob_port;
                    self.oob_base_url = oob_base;
                    self.oob_poll_url = oob_poll;
                    changed = true;
                    self.settings_msg = "扫描参数已恢复默认".into();
                }
                if !self.settings_msg.is_empty() {
                    muted(ui, &self.settings_msg);
                }
            });
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("保存设置").clicked() {
                changed = true;
                self.settings_msg = "已保存".into();
            }
            muted(ui, "改动会立即生效，点保存可立刻写入本地设置库。");
        });

        if changed {
            self.opt.oob_mode = self.oob_mode.clone();
            self.opt.oob_port = self.oob_port.parse().unwrap_or(DEFAULT_OOB_PORT);
            self.opt.oob_base_url = self.oob_base_url.clone();
            self.opt.oob_poll_url = self.oob_poll_url.clone();
            self.save_settings();
        }
    }
}
