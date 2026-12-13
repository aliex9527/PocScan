//! POC 编辑器：编写、校验、入库。

use eframe::egui;
use egui::RichText;

use super::{card, muted, palette_of, App};

impl App {
    pub(super) fn page_editor(&mut self, ui: &mut egui::Ui) {
        let p = palette_of(ui);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("POC ID");
                ui.add(
                    egui::TextEdit::singleline(&mut self.editor_id)
                        .hint_text("留空则取 YAML 里的 id")
                        .desired_width(220.0),
                );
                if ui.button("从库加载").clicked() {
                    let id = self.editor_id.trim().to_string();
                    match self.store.get_template(&id) {
                        Some(t) => {
                            self.editor_text = t.yaml_text.clone();
                            self.editor_source = t.source_path.clone();
                            self.editor_msg = format!("已载入 {}（{} 个请求）", t.id, t.requests.len());
                            self.editor_ok = true;
                        }
                        None => {
                            self.editor_msg = format!("库里没有 id 为 {id} 的 POC");
                            self.editor_ok = false;
                        }
                    }
                }
                if ui.button("新建空白").clicked() {
                    self.editor_text = SAMPLE_TEMPLATE.to_string();
                    self.editor_msg.clear();
                }
                if ui.button("清空").clicked() {
                    self.editor_text.clear();
                    self.editor_msg.clear();
                }
            });
            ui.add_space(4.0);
            muted(ui, &format!("来源：{}", if self.editor_source.is_empty() { "（未指定）" } else { self.editor_source.as_str() }));
        });

        ui.add_space(8.0);
        let editor_height = (ui.available_height() - 120.0).max(240.0);
        let mut text = self.editor_text.clone();
        egui::ScrollArea::vertical()
            .id_salt("editor-scroll")
            .max_height(editor_height)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(24)
                        .code_editor(),
                );
            });
        self.editor_text = text;

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("校验").clicked() {
                let (ok, msg, line) = crate::model::validate_yaml(&self.editor_text);
                self.editor_ok = ok;
                self.editor_msg = match line {
                    Some(l) => format!("第 {l} 行：{msg}"),
                    None => msg,
                };
            }
            if ui.button("保存到库").clicked() {
                let fallback = self.editor_id.trim().to_string();
                let source = if self.editor_source.is_empty() {
                    "editor".to_string()
                } else {
                    self.editor_source.clone()
                };
                let parsed = crate::model::parse_template(&self.editor_text, &source);
                match parsed {
                    Ok(mut t) => {
                        if t.id.is_empty() && !fallback.is_empty() {
                            t.id = fallback;
                        }
                        let is_new = self.store.upsert_template(&t);
                        self.editor_id = t.id.clone();
                        self.editor_msg = format!(
                            "{} {}（{} 个请求，{} 个 matcher）",
                            if is_new { "已新增" } else { "已覆盖" },
                            t.id,
                            t.requests.len(),
                            t.matcher_count()
                        );
                        self.editor_ok = true;
                        self.refresh_library();
                    }
                    Err((msg, line)) => {
                        self.editor_ok = false;
                        self.editor_msg = match line {
                            Some(l) => format!("第 {l} 行：{msg}"),
                            None => msg,
                        };
                    }
                }
            }
            if ui.button("格式化 YAML").clicked() {
                match crate::model::parse_template(&self.editor_text, "editor") {
                    Ok(t) => {
                        self.editor_msg = format!("YAML 结构正常：{} 个请求", t.requests.len());
                        self.editor_ok = true;
                    }
                    Err((msg, _)) => {
                        self.editor_msg = msg;
                        self.editor_ok = false;
                    }
                }
            }
        });

        if !self.editor_msg.is_empty() {
            ui.add_space(4.0);
            let color = if self.editor_ok { p.success } else { p.danger };
            ui.label(RichText::new(&self.editor_msg).size(12.0).color(color));
        }
    }
}

const SAMPLE_TEMPLATE: &str = r#"id: demo-check

info:
  name: PocScan 自检样例
  author: pocscan
  severity: high
  description: 请求本地服务并检查关键字
  tags: demo,selfcheck

http:
  - method: GET
    path:
      - "{{BaseURL}}/"
    matchers-condition: and
    matchers:
      - type: status
        status:
          - 200
      - type: word
        part: body
        words:
          - "Welcome"
"#;
