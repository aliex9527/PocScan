//! POC 库页：浏览、筛选、导入、删除。

use eframe::egui;
use egui::{RichText};
use egui_extras::{Column, TableBuilder};

use super::{badge, card, muted, palette_of, section_title, App, ScanScope};
use crate::theme;
use crate::report::severity_label;
use crate::theme::severity_color;

impl App {
    pub(super) fn page_library(&mut self, ui: &mut egui::Ui) {
        let p = palette_of(ui);
        let current_version = self.store.template_version();
        if current_version != self.library_version {
            self.refresh_library();
        }

        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("搜索");
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("ID / 名称 / 标签 / 作者 / 描述")
                        .desired_width(260.0),
                );
                if resp.changed() {
                    self.refresh_library();
                }
                ui.add_space(6.0);
                ui.label("级别");
                let mut choice = if self.severity_filter.is_empty() {
                    "全部".to_string()
                } else {
                    severity_label(&self.severity_filter).to_string()
                };
                egui::ComboBox::from_id_salt("lib-sev")
                    .selected_text(choice.clone())
                    .show_ui(ui, |ui| {
                        let mut options: Vec<(String, String)> =
                            vec![(String::new(), "全部".to_string())];
                        for sev in crate::model::SEVERITIES {
                            options.push((sev.to_string(), severity_label(sev).to_string()));
                        }
                        for (value, label) in &options {
                            if ui
                                .selectable_label(self.severity_filter == *value, label.as_str())
                                .clicked()
                            {
                                self.severity_filter = value.clone();
                                choice = label.clone();
                            }
                        }
                    });
                ui.add_space(6.0);
                if ui.button("刷新").clicked() {
                    self.refresh_library();
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                self.import_path_ui(ui);
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "库中共 {} 条，可执行 {} 条",
                        self.store.count(),
                        self.store.runnable_count()
                    ))
                    .size(12.0)
                    .color(p.muted),
                );
                if !self.selected_ids.is_empty() {
                    ui.label(
                        RichText::new(format!("已勾选 {} 条", self.selected_ids.len()))
                            .size(12.0)
                            .color(p.accent),
                    );
                }
                if !self.library_status.is_empty() {
                    ui.label(RichText::new(&self.library_status).size(12.0).color(p.warning));
                }
            });
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("导入文件夹到库").clicked() {
                let path = self.import_path.trim().to_string();
                self.import_dir(&path);
            }
            if ui.button("删除选中").clicked() {
                let ids: Vec<String> = self.selected_ids.iter().cloned().collect();
                self.store.delete_templates(&ids);
                self.selected_ids.clear();
                self.library_status = "已删除选中项".into();
                self.refresh_library();
            }
            if ui.button("清空库").clicked() {
                self.store.clear_templates();
                self.selected_ids.clear();
                self.library_status = "库已清空".into();
                self.refresh_library();
            }
            ui.add_space(8.0);
            ui.label("扫描范围");
            ui.selectable_value(&mut self.scan_scope, ScanScope::AllRunnable, "全部可执行");
            ui.selectable_value(&mut self.scan_scope, ScanScope::Selected, "仅勾选");
        });

        ui.add_space(8.0);
        let rows = self.library_rows.clone();
        let available = ui.available_height() - 6.0;
        let mut clicked: Option<String> = None;
        let mut toggle: Option<String> = None;

        TableBuilder::new(ui)
            .id_salt("lib-table")
            .striped(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(28.0))
            .column(Column::initial(260.0).at_least(150.0))
            .column(Column::initial(190.0).at_least(120.0))
            .column(Column::exact(70.0))
            .column(Column::exact(58.0))
            .column(Column::exact(58.0))
            .column(Column::exact(70.0))
            .column(Column::remainder())
            .max_scroll_height(available.max(160.0))
            .header(26.0, |mut header| {
                for title in ["", "POC ID", "名称", "级别", "请求", "匹配", "可执行", "更新时间"] {
                    header.col(|ui| {
                        ui.label(RichText::new(title).size(12.0).strong().color(p.text));
                    });
                }
            })
            .body(|body| {
                body.rows(24.0, rows.len(), |mut row| {
                    let idx = row.index();
                    let item = &rows[idx];
                    row.col(|ui| {
                        let mut checked = self.selected_ids.contains(&item.id);
                        if ui.checkbox(&mut checked, "").changed() {
                            toggle = Some(item.id.clone());
                        }
                    });
                    row.col(|ui| {
                        let resp = ui.add(
                            egui::Label::new(RichText::new(&item.id).size(12.0).color(p.accent))
                                .sense(egui::Sense::click()),
                        );
                        if resp.clicked() {
                            clicked = Some(item.id.clone());
                        }
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(&item.name).size(12.0));
                    });
                    row.col(|ui| {
                        badge(
                            ui,
                            severity_label(&item.severity),
                            severity_color(&item.severity, self.theme),
                        );
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(item.requests.to_string()).size(12.0));
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(item.matchers.to_string()).size(12.0));
                    });
                    row.col(|ui| {
                        let (text, color) = if item.runnable {
                            ("可执行", p.success)
                        } else {
                            ("不支持", p.warning)
                        };
                        ui.label(RichText::new(text).size(12.0).color(color));
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(item.updated_text()).size(11.0).color(p.muted));
                    });
                });
            });

        if let Some(id) = toggle {
            if self.selected_ids.contains(&id) {
                self.selected_ids.remove(&id);
            } else {
                self.selected_ids.insert(id);
            }
        }
        if let Some(id) = clicked {
            self.selected_template = self.library_rows.iter().find(|r| r.id == id).cloned();
        }

        if let Some(row) = self.selected_template.clone() {
            ui.add_space(6.0);
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&row.id).size(13.0).strong().color(p.text));
                    badge(
                        ui,
                        severity_label(&row.severity),
                        severity_color(&row.severity, self.theme),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("在编辑器中打开").clicked() {
                            if let Some(t) = self.store.get_template(&row.id) {
                                self.editor_text = t.yaml_text.clone();
                                self.editor_id = t.id.clone();
                                self.editor_source = t.source_path.clone();
                                self.editor_msg.clear();
                                self.page = super::Page::Editor;
                            }
                        }
                        if ui.button("删除").clicked() {
                            self.store.delete_template(&row.id);
                            self.selected_template = None;
                            self.refresh_library();
                        }
                    });
                });
                muted(ui, &format!("来源：{}", row.source));
                if !row.tags.is_empty() {
                    muted(ui, &format!("标签：{}", row.tags));
                }
                if !row.description.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(&row.description).size(12.0));
                }
            });
            let _ = section_title;
        }
    }

    fn import_path_ui(&mut self, ui: &mut egui::Ui) {
        ui.label("导入目录");
        ui.add(
            egui::TextEdit::singleline(&mut self.import_path)
                .hint_text("粘贴包含 .yaml / .yml 的目录，或把目录拖进窗口")
                .desired_width(360.0),
        );
    }

    /// 把目录里的 POC 导入库（按钮和调试入口共用）：解析放到后台线程，界面不卡。
    pub(super) fn import_dir(&mut self, path: &str) {
        let path = path.to_string();
        if path.is_empty() {
            self.library_status = "请先填写目录路径".into();
            return;
        }
        let dir = std::path::PathBuf::from(&path);
        if !dir.is_dir() {
            self.library_status = format!("目录不存在：{path}");
            return;
        }
        if self.import_rx.is_some() {
            self.library_status = "已有导入任务在跑，请等它结束".into();
            return;
        }
        let known = self.store.known_ids();
        let cache = self.store.file_cache();
        let (tx, rx) = std::sync::mpsc::channel();
        self.import_rx = Some(rx);
        self.import_progress = (0, 0);
        self.import_dir_label = path.clone();
        self.library_status = "正在扫描目录…".into();
        std::thread::spawn(move || {
            let result = crate::model::scan_dir_for_import_cached(
                &dir,
                &known,
                true,
                Some(&cache),
                |done, total| {
                    let _ = tx.send(super::ImportEvent::Progress(done, total));
                },
            );
            let _ = tx.send(super::ImportEvent::Done(result));
        });
    }

    /// 收后台导入任务的进度；结束后写库并刷新列表。
    pub(super) fn drain_import_events(&mut self) {
        let mut finished = None;
        let mut alive = false;
        if let Some(rx) = &self.import_rx {
            loop {
                match rx.try_recv() {
                    Ok(super::ImportEvent::Progress(done, total)) => {
                        self.import_progress = (done, total);
                        alive = true;
                    }
                    Ok(super::ImportEvent::Done(result)) => {
                        finished = Some(result);
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        alive = true;
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
            }
        }
        if let Some(result) = finished {
            self.import_rx = None;
            self.import_progress = (0, 0);
            match result {
                Ok(preview) => {
                    let started = std::time::Instant::now();
                    let (inserted, updated) = self.store.upsert_templates(&preview.templates);
                    self.store.save_file_cache(&preview.fingerprints);
                    let secs = started.elapsed().as_secs_f64();
                    let dir_name = std::path::Path::new(&preview.directory)
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| preview.directory.clone());
                    self.library_status = format!(
                        "目录 {dir_name}：共 {} 个文件，解析 {} 个（跳过未改动 {} 个），库中已存在 {} 个，入库 {} 条（新增 {}，覆盖 {}），批次内重复 {}，失败 {}，写入耗时 {:.1}s",
                        preview.yaml_files,
                        preview.total_parsed(),
                        preview.skipped_unchanged,
                        preview.duplicate_in_store,
                        preview.unique_count(),
                        inserted,
                        updated,
                        preview.duplicate_in_batch,
                        preview.failures.len(),
                        secs
                    );
                    if let Some((file, err)) = preview.failures.first() {
                        self.library_status
                            .push_str(&format!("；首个失败：{file} — {err}"));
                    }
                    self.refresh_library();
                }
                Err(e) => self.library_status = e,
            }
        } else if !alive && self.import_rx.is_some() {
            self.import_rx = None;
            self.library_status = "导入任务意外中断".into();
        }
    }

    /// 导入进行中的浮层（挡住交互，显示进度）。
    pub(super) fn import_overlay(&mut self, ctx: &egui::Context) {
        if self.import_rx.is_none() {
            return;
        }
        let _ = &mut self.import_progress;
        let (done, total) = self.import_progress;
        let p = theme::palette(self.theme);
        // Modal 需要一个稳定的 Id：这里沿用 egui 的 Id::new（0.39 起才改名，0.38 仍是稳定实现）
        #[allow(deprecated)]
        let modal_id = egui::Id::new("import-modal");
        egui::Modal::new(modal_id)
            .frame(
                egui::Frame::NONE
                    .fill(p.panel)
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(360.0);
                ui.label(RichText::new("正在导入 POC").size(14.0).strong().color(p.text));
                ui.set_min_width(320.0);
                if total == 0 {
                    ui.label(format!("扫描目录：{}", self.import_dir_label));
                    ui.add(egui::Spinner::new());
                } else {
                    let frac = done as f32 / total as f32;
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(format!("{done} / {total}"))
                            .desired_width(300.0),
                    );
                }
                ui.add_space(6.0);
                muted(ui, "解析完成后会自动入库，期间界面会保持打开。");
            });
    }
}
