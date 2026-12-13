//! 配置页：扫描参数。

use eframe::egui;

use super::{card, muted, palette_of, section_title, App};

impl App {
    pub(super) fn page_config(&mut self, ui: &mut egui::Ui) {
        let p = palette_of(ui);
        let mut headers_text = self
            .opt
            .global_headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("\n");

        card(ui, |ui| {
            section_title(ui, "并发与速率");
            egui::Grid::new("cfg-grid")
                .num_columns(2)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    ui.label("并发数");
                    ui.add(egui::DragValue::new(&mut self.opt.concurrency).range(1..=500));
                    ui.end_row();

                    ui.label("单主机并发（0 表示不限）");
                    ui.add(
                        egui::DragValue::new(&mut self.opt.host_concurrency)
                            .range(0..=64)
                            .speed(0.2),
                    );
                    ui.end_row();

                    ui.label("全局限速（次/秒，0 表示不限）");
                    ui.add(egui::DragValue::new(&mut self.opt.rate_limit).range(0..=5000));
                    ui.end_row();

                    ui.label("超时（秒）");
                    ui.add(egui::DragValue::new(&mut self.opt.timeout).speed(0.5).range(0.5..=120.0));
                    ui.end_row();

                    ui.label("失败重试次数");
                    ui.add(egui::DragValue::new(&mut self.opt.retries).range(0..=5));
                    ui.end_row();

                    ui.label("代理");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.opt.proxy)
                            .hint_text("http://127.0.0.1:8080 或 socks5://127.0.0.1:1080")
                            .desired_width(320.0),
                    );
                    ui.end_row();
                });

            ui.add_space(8.0);
            section_title(ui, "请求行为");
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.opt.follow_redirects, "跟随跳转");
                ui.add(egui::DragValue::new(&mut self.opt.max_redirects).range(1..=30).prefix("最多 "));
                ui.checkbox(&mut self.opt.verify_ssl, "校验 SSL 证书");
                ui.checkbox(&mut self.opt.expand_scheme, "无协议目标同时展开 https");
                ui.checkbox(&mut self.opt.cookie_reuse, "同会话复用 Cookie");
                ui.checkbox(&mut self.opt.stop_at_first_match, "命中即停");
            });

            ui.add_space(8.0);
            section_title(ui, "全局请求头");
            muted(ui, "每行一个 `Name: Value`，会叠加到所有请求上（模板里的同名头优先）");
            ui.add(
                egui::TextEdit::multiline(&mut headers_text)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("User-Agent: my-scanner/1.0"),
            );
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("保存配置").clicked() {
                self.opt.global_headers = headers_text
                    .lines()
                    .filter_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        let k = k.trim();
                        if k.is_empty() {
                            None
                        } else {
                            Some((k.to_string(), v.trim().to_string()))
                        }
                    })
                    .collect();
                self.save_settings();
            }
            muted(
                ui,
                &format!(
                    "当前：{} 并发 / 单主机 {}，{} 次/秒，超时 {:.1}s",
                    self.opt.concurrency,
                    if self.opt.host_concurrency == 0 {
                        "不限".to_string()
                    } else {
                        self.opt.host_concurrency.to_string()
                    },
                    self.opt.rate_limit,
                    self.opt.timeout
                ),
            );
        });
        let _ = p;
    }
}
