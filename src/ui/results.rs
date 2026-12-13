//! 扫描结果页：按任务查看命中、看报文、导出报告。

use eframe::egui;
use egui::RichText;


use super::{card, muted, palette_of, App};
use crate::report::severity_label;
use crate::theme::{severity_color, status_color};

impl App {
    pub(super) fn page_results(&mut self, ui: &mut egui::Ui) {
        let p = palette_of(ui);
        // 首次进入默认停在本机最新的那次任务上
        if !self.results_loaded {
            self.runs = self.store.list_runs();
            if self.selected_run.is_none() {
                self.selected_run = self.runs.first().map(|r| r.id);
            }
            self.results = self.store.list_results(self.selected_run);
            if self.selected_result.is_none() && !self.results.is_empty() {
                self.selected_result = Some(0);
            }
            self.results_loaded = true;
        }
        let runs = self.runs.clone();

        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("任务");
                let current = self
                    .selected_run
                    .and_then(|id| runs.iter().find(|r| r.id == id).cloned())
                    .map(|r| format!("#{} {}", r.id, r.started_text()))
                    .unwrap_or_else(|| "全部结果".to_string());
                egui::ComboBox::from_id_salt("run-pick")
                    .selected_text(current)
                    .width(320.0)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(self.selected_run.is_none(), "全部结果").clicked() {
                            self.selected_run = None;
                            self.results = self.store.list_results(None);
                            self.selected_result = None;
                        }
                        for run in &runs {
                            let label = format!(
                                "#{} {} · {} 命中 · {}",
                                run.id,
                                run.started_text(),
                                run.hits,
                                run.status
                            );
                            let color = status_color(&run.status, self.theme);
                            if ui
                                .selectable_label(
                                    self.selected_run == Some(run.id),
                                    RichText::new(label).color(color),
                                )
                                .clicked()
                            {
                                self.selected_run = Some(run.id);
                                self.results = self.store.list_results(Some(run.id));
                                self.selected_result = None;
                            }
                        }
                    });
                ui.add_space(8.0);
                if ui.button("刷新").clicked() {
                    self.runs = self.store.list_runs();
                    self.results = self.store.list_results(self.selected_run);
                }
                ui.add_space(8.0);
                if ui.button("导出 CSV").clicked() {
                    self.export("csv");
                }
                if ui.button("导出 XLSX").clicked() {
                    self.export("xlsx");
                }
                if ui.button("导出 DOCX").clicked() {
                    self.export("docx");
                }
            });
            if let Some(run) = self.selected_run.and_then(|id| runs.iter().find(|r| r.id == id)) {
                muted(
                    ui,
                    &format!(
                        "目标：{}　作业 {}　请求 {}　命中 {}　错误 {}　耗时 {:.1}s",
                        run.targets, run.total, run.requests, run.hits, run.errors, run.elapsed
                    ),
                );
            }
        });

        ui.add_space(8.0);
        let results = self.results.clone();
        let total_w = ui.available_width();
        let total_h = ui.available_height();
        let left_w = (total_w * 0.43).max(380.0);
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, total_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| card(ui, |ui| {
                ui.label(
                    RichText::new(format!("命中列表（{}）", results.len()))
                        .size(13.0)
                        .strong()
                        .color(p.text),
                );
                ui.add_space(4.0);
                let mut clicked = None;
                let avail_h = ui.available_height();
                let cols_w = [72.0f32, 176.0, 0.0, 44.0];
                egui::ScrollArea::vertical()
                    .id_salt("results")
                    .auto_shrink([false, false])
                    .max_height((avail_h - 6.0).max(160.0))
                    .show(ui, |ui| {
                        egui::Grid::new("results-grid")
                            .num_columns(4)
                            .spacing([10.0, 2.0])
                            .show(ui, |ui| {
                                for t in ["严重级别", "POC", "命中地址", "码"] {
                                    ui.label(RichText::new(t).size(12.0).strong().color(p.text));
                                }
                                ui.end_row();
                                for i in 0..results.len() {
                                    let r = &results[i];
                                    let selected = self.selected_result == Some(i);
                                    // 选中行：POC 列加箭头、四列文字加重；未选中保持常态
                                    let mark = if selected { "> " } else { "  " };
                                    let texts: [RichText; 4] = [
                                        RichText::new(severity_label(&r.severity))
                                            .size(11.5)
                                            .color(severity_color(&r.severity, self.theme)),
                                        RichText::new(format!("{mark}{}", r.template_id))
                                            .size(11.5)
                                            .strong()
                                            .color(if selected { p.text } else { p.accent }),
                                        RichText::new(&r.url)
                                            .size(11.5)
                                            .color(if selected { p.text } else { p.muted }),
                                        RichText::new(r.status_code.to_string())
                                            .size(11.5)
                                            .color(if selected { p.text } else { p.muted }),
                                    ];
                                    for (c, text) in texts.into_iter().enumerate() {
                                        let w = if cols_w[c] > 0.0 {
                                            cols_w[c]
                                        } else {
                                            ui.available_width().max(140.0)
                                        };
                                        let resp = ui.add_sized(
                                            [w, 20.0],
                                            egui::Button::new(text)
                                                .frame(false)
                                                .wrap_mode(egui::TextWrapMode::Truncate),
                                        );
                                        if resp.clicked() {
                                            clicked = Some(i);
                                        }
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                if let Some(i) = clicked {
                    self.selected_result = Some(i);
                }
            }));

            ui.allocate_ui_with_layout(
                egui::vec2((total_w - left_w - 10.0).max(320.0), total_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| card(ui, |ui| {
                let picked = self
                    .selected_result
                    .and_then(|i| results.get(i))
                    .cloned();
                match picked {
                    None => {
                        muted(ui, "左侧选中一条结果查看请求 / 响应报文");
                    }
                    Some(r) => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&r.template_name).size(13.0).strong().color(p.text));
                            super::badge(
                                ui,
                                severity_label(&r.severity),
                                severity_color(&r.severity, self.theme),
                            );
                        });
                        muted(ui, &format!("{} · {} · {}ms", r.url, r.status_code, r.elapsed_ms as i64));
                        if !r.matcher.is_empty() {
                            muted(ui, &format!("触发：{}", r.matcher));
                        }
                        if !r.detail.is_empty() {
                            ui.label(
                                RichText::new(format!("证据：{}", r.detail))
                                    .size(12.0)
                                    .color(p.text),
                            );
                        }
                        if !r.oob.is_empty() {
                            for (i, line) in r.oob.lines().enumerate() {
                                let text = if i == 0 {
                                    format!("回连：{line}")
                                } else {
                                    format!("    {line}")
                                };
                                ui.label(
                                    RichText::new(text)
                                        .size(11.5)
                                        .monospace()
                                        .color(if i == 0 { p.warning } else { p.muted }),
                                );
                            }
                        }
                        if !r.extracted.is_empty() {
                            ui.label(RichText::new(format!("提取：{}", r.extracted)).size(12.0));
                        }
                        ui.add_space(4.0);
                        let pane_h = (ui.available_height() - 20.0).max(120.0);
                        ui.columns(2, |sub| {
                            sub[0].label(RichText::new("请求").size(12.0).strong().color(p.text));
                            egui::ScrollArea::vertical()
                                .id_salt("req-scroll")
                                .max_height(pane_h)
                                .show(&mut sub[0], |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut r.request_raw.as_str())
                                            .font(egui::TextStyle::Monospace)
                                            .interactive(false),
                                    );
                                });
                            sub[1].label(RichText::new("响应").size(12.0).strong().color(p.text));
                            let mut text = r.response_raw.clone();
                            egui::ScrollArea::vertical()
                                .id_salt("resp-scroll")
                                .max_height(pane_h)
                                .show(&mut sub[1], |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut text)
                                            .font(egui::TextStyle::Monospace)
                                            .interactive(false),
                                    );
                                });
                        });
                    }
                }
            }));
        });
    }

    fn export(&mut self, kind: &str) {
        let results = if self.selected_run.is_some() {
            self.results.clone()
        } else {
            self.store.list_results(None)
        };
        if results.is_empty() {
            self.log.push("没有可导出的结果".into());
            return;
        }
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let dir = crate::store::default_data_dir().join("reports");
        let title = format!(
            "{} 扫描结果",
            self.selected_run
                .map(|id| format!("任务 #{id}"))
                .unwrap_or_else(|| "全部".into())
        );
        let path = dir.join(format!("{title}-{stamp}.{kind}"));
        let outcome = match kind {
            "csv" => crate::report::export_csv(&path, &results),
            "xlsx" => crate::report::export_xlsx(&path, &results, &title),
            _ => crate::report::export_docx(&path, &results, &title, true),
        };
        match outcome {
            Ok(path) => self.log.push(format!("已导出：{path}")),
            Err(e) => self.log.push(format!("导出失败：{e}")),
        }
    }
}
